//! Self-contained x86-64 inline detour & title TLS index provider for standalone `bbc_mods.dll`.
//!
//! Mirrors `larp-loader::detour` + `larp-loader::title_tls_index` with zero dependency on the
//! LARP binary or workspace so `bbc_mods.dll` runs on any stock upstream LARP release.

use std::ffi::c_void;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

use windows_sys::Win32::System::Diagnostics::Debug::FlushInstructionCache;
use windows_sys::Win32::System::Memory::{
    MEM_COMMIT, MEM_RESERVE, MEMORY_BASIC_INFORMATION, PAGE_EXECUTE, PAGE_EXECUTE_READ,
    PAGE_EXECUTE_READWRITE, PAGE_EXECUTE_WRITECOPY, PAGE_READWRITE, VirtualAlloc, VirtualProtect,
    VirtualQuery,
};
use windows_sys::Win32::System::Threading::GetCurrentProcess;

const JUMP: [u8; 6] = [0xFF, 0x25, 0, 0, 0, 0];
const JUMP_LEN: usize = JUMP.len() + 8;
const MAX_DISPLACED: usize = 19;
const SLOT: usize = (JUMP_LEN + MAX_DISPLACED + JUMP_LEN).next_multiple_of(16);
const PAGE: usize = 0x1000;
const REACH: usize = 0x6000_0000;

struct InstalledDetour {
    target: usize,
    orig_bytes: Vec<u8>,
    relay: usize,
    current_hook: usize,
}

static PAGES: Mutex<Vec<(usize, usize)>> = Mutex::new(Vec::new());
static DETOURS: Mutex<Vec<InstalledDetour>> = Mutex::new(Vec::new());

fn is_committed_exec(addr: usize, len: usize) -> bool {
    const EXEC_MASK: u32 =
        PAGE_EXECUTE | PAGE_EXECUTE_READ | PAGE_EXECUTE_READWRITE | PAGE_EXECUTE_WRITECOPY;
    let Some(end) = addr.checked_add(len) else {
        return false;
    };
    if addr < 0x10000 {
        return false;
    }
    let mut mbi = std::mem::MaybeUninit::<MEMORY_BASIC_INFORMATION>::zeroed();
    let got = unsafe {
        VirtualQuery(
            addr as *const c_void,
            mbi.as_mut_ptr(),
            std::mem::size_of::<MEMORY_BASIC_INFORMATION>(),
        )
    };
    if got == 0 {
        return false;
    }
    let mbi = unsafe { mbi.assume_init() };
    let region_end = (mbi.BaseAddress as usize).saturating_add(mbi.RegionSize);
    mbi.State == MEM_COMMIT && (mbi.Protect & EXEC_MASK) != 0 && region_end >= end
}

/// Checks whether `target` already begins with an external `E9 rel32` detour placed by the host
/// runner (such as LarpCity v1.4+'s `larp_loader::detour` on `0x0375_D280`):
/// - `target[0] == 0xE9`, targeting committed executable `prev_relay`,
/// - `prev_relay[0..6] == FF 25 00 00 00 00` with an executable 64-bit target at `+6..+14`,
/// - `prev_relay[14..19]` matches the non-RIP-relative prefix of `displaced[..5]`.
///
/// Returns `Some(prev_relay)` when verified so we can chain cleanly ahead of the host hook
/// without mutating the host's own relay page.
unsafe fn verify_external_e9_relay(
    target: usize,
    displaced: &[u8],
    rip_relative: &[usize],
) -> Option<usize> {
    let cur = unsafe { std::slice::from_raw_parts(target as *const u8, 5) };
    if cur[0] != 0xE9 {
        return None;
    }
    let old_rel = i32::from_le_bytes([cur[1], cur[2], cur[3], cur[4]]);
    let prev_relay = (target + 5).wrapping_add_signed(old_rel as isize);
    if !is_committed_exec(prev_relay, JUMP_LEN + 5) {
        return None;
    }
    let hdr = unsafe { std::slice::from_raw_parts(prev_relay as *const u8, JUMP_LEN + 5) };
    if hdr[0..JUMP.len()] != JUMP {
        return None;
    }
    let host_hook = u64::from_le_bytes(hdr[JUMP.len()..JUMP_LEN].try_into().ok()?) as usize;
    if !is_committed_exec(host_hook, 1) {
        return None;
    }
    for i in 0..5 {
        if rip_relative.iter().any(|&at| i >= at && i < at + 4) {
            continue;
        }
        if hdr[JUMP_LEN + i] != displaced[i] {
            return None;
        }
    }
    Some(prev_relay)
}

fn alloc_near(target: usize) -> Result<usize, String> {
    const GRANULE: usize = 0x1_0000;
    let above = target.next_multiple_of(GRANULE);
    for k in 0..(1usize << 14) {
        for hint in [
            target.checked_sub(GRANULE + k * GRANULE),
            Some(above + k * GRANULE),
        ] {
            let Some(hint) = hint else { continue };
            let p = unsafe {
                VirtualAlloc(
                    hint as *const c_void,
                    PAGE,
                    MEM_COMMIT | MEM_RESERVE,
                    PAGE_READWRITE,
                )
            };
            if !p.is_null() {
                return Ok(p as usize);
            }
        }
    }
    Err(format!("no free executable page near {target:#x}"))
}

/// Places a 5-byte `jmp rel32` detour at `target`, verifying `displaced` bytes first and
/// adjusting any RIP-relative 32-bit displacements listed in `rip_relative`.
///
/// # Safety
/// Same contract as `larp_loader::detour`: called before the title starts executing.
pub unsafe fn detour(
    target: usize,
    displaced: &[u8],
    rip_relative: &[usize],
    hook: usize,
    original: &AtomicUsize,
) -> Result<(), String> {
    let len = displaced.len();
    if !(5..=MAX_DISPLACED).contains(&len) {
        return Err(format!("invalid detour length {len}"));
    }
    if let Some(&at) = rip_relative.iter().find(|&&at| at + 4 > len) {
        return Err(format!("rip_relative offset {at} out of bounds"));
    }

    // Support chaining multiple mods / plugins on the same target address: if another mod already
    // detoured `target` with matching original bytes, redirect the existing relay's jump target
    // (`relay + 6`) to the new `hook` and hand the previous hook back in `original`.
    let mut detours = DETOURS.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(existing) = detours.iter_mut().find(|d| d.target == target) {
        let min_len = existing.orig_bytes.len().min(len);
        if existing.orig_bytes[..min_len] != displaced[..min_len] {
            return Err(format!("chained detour bytes differ at {target:#x}"));
        }
        let prev_hook = existing.current_hook;
        let ptr_addr = existing.relay + JUMP.len();
        unsafe {
            let mut old = 0u32;
            if VirtualProtect(ptr_addr as *const _, 8, PAGE_EXECUTE_READWRITE, &mut old) == 0 {
                return Err(format!("VirtualProtect(chain relay {ptr_addr:#x}) failed"));
            }
            std::ptr::copy_nonoverlapping((hook as u64).to_le_bytes().as_ptr(), ptr_addr as *mut u8, 8);
            VirtualProtect(ptr_addr as *const _, 8, old, &mut old);
            FlushInstructionCache(GetCurrentProcess(), existing.relay as *const _, JUMP_LEN);
        }
        existing.current_hook = hook;
        original.store(prev_hook, Ordering::Release);
        return Ok(());
    }

    // Support chaining cleanly onto an external host detour already placed at `target` (e.g.,
    // LarpCity v1.4+'s `larp_loader::detour` on `0x0375_D280` for its native "Settings PC" label):
    // allocate our own near `FF 25` relay, hand the host's relay back in `original`, retarget
    // `target`'s 4-byte `E9` displacement to our relay, and register `target` in `DETOURS` so
    // further plugins (`bbc_sdk_detour` / `vi_body`) chain cleanly on top too.
    if let Some(prev_relay) = unsafe { verify_external_e9_relay(target, displaced, rip_relative) } {
        let mut pages = PAGES.lock().unwrap_or_else(|e| e.into_inner());
        let serves = |&(page, used): &(usize, usize)| page.abs_diff(target) <= REACH && used + SLOT <= PAGE;
        let index = match pages.iter().position(serves) {
            Some(i) => i,
            None => {
                let page = alloc_near(target)?;
                pages.push((page, 0));
                pages.len() - 1
            }
        };
        let (page, used) = pages[index];
        let relay = page + used;
        let new_rel = i32::try_from(relay as i64 - (target + 5) as i64)
            .map_err(|_| format!("chained relay {relay:#x} out of rel32 reach"))?;

        let mut stub = [0u8; JUMP_LEN];
        stub[0..JUMP.len()].copy_from_slice(&JUMP);
        stub[JUMP.len()..JUMP_LEN].copy_from_slice(&(hook as u64).to_le_bytes());

        unsafe {
            let mut old = 0u32;
            if VirtualProtect(page as *const _, PAGE, PAGE_EXECUTE_READWRITE, &mut old) == 0 {
                return Err(format!("VirtualProtect(chain relay {page:#x}) failed"));
            }
            std::ptr::copy_nonoverlapping(stub.as_ptr(), relay as *mut u8, stub.len());
            VirtualProtect(page as *const _, PAGE, PAGE_EXECUTE_READ, &mut old);
            FlushInstructionCache(GetCurrentProcess(), relay as *const _, stub.len());
            pages[index].1 = used + SLOT;

            original.store(prev_relay, Ordering::Release);

            if VirtualProtect(target as *const _, 5, PAGE_EXECUTE_READWRITE, &mut old) == 0 {
                return Err(format!("VirtualProtect(chain E9 target {target:#x}) failed"));
            }
            std::ptr::copy_nonoverlapping(new_rel.to_le_bytes().as_ptr(), (target + 1) as *mut u8, 4);
            VirtualProtect(target as *const _, 5, old, &mut old);
            FlushInstructionCache(GetCurrentProcess(), target as *const _, 5);
        }
        detours.push(InstalledDetour {
            target,
            orig_bytes: displaced.to_vec(),
            relay,
            current_hook: hook,
        });
        return Ok(());
    }

    if unsafe { std::slice::from_raw_parts(target as *const u8, len) } != displaced {
        return Err(format!("entry bytes differ at {target:#x}"));
    }

    let mut pages = PAGES.lock().unwrap_or_else(|e| e.into_inner());
    let serves = |&(page, used): &(usize, usize)| page.abs_diff(target) <= REACH && used + SLOT <= PAGE;
    let index = match pages.iter().position(serves) {
        Some(i) => i,
        None => {
            let page = alloc_near(target)?;
            pages.push((page, 0));
            pages.len() - 1
        }
    };
    let (page, used) = pages[index];
    let relay = page + used;
    let copy = relay + JUMP_LEN;

    let mut code = Vec::with_capacity(SLOT);
    code.extend_from_slice(&JUMP);
    code.extend_from_slice(&(hook as u64).to_le_bytes());
    code.extend_from_slice(displaced);
    for &at in rip_relative {
        let field = JUMP_LEN + at;
        let old = i32::from_le_bytes(code[field..field + 4].try_into().unwrap());
        let aimed = (target + at + 4).wrapping_add_signed(old as isize);
        let new = i32::try_from(aimed as i64 - (copy + at + 4) as i64)
            .map_err(|_| format!("RIP target {aimed:#x} out of rel32 reach"))?;
        code[field..field + 4].copy_from_slice(&new.to_le_bytes());
    }
    code.extend_from_slice(&JUMP);
    code.extend_from_slice(&((target + len) as u64).to_le_bytes());
    let jump = i32::try_from(relay as i64 - (target + 5) as i64)
        .map_err(|_| format!("relay {relay:#x} out of rel32 reach"))?;

    unsafe {
        let mut old = 0u32;
        if VirtualProtect(page as *const _, PAGE, PAGE_EXECUTE_READWRITE, &mut old) == 0 {
            return Err(format!("VirtualProtect(relay {page:#x}) failed"));
        }
        std::ptr::copy_nonoverlapping(code.as_ptr(), relay as *mut u8, code.len());
        VirtualProtect(page as *const _, PAGE, PAGE_EXECUTE_READ, &mut old);
        FlushInstructionCache(GetCurrentProcess(), relay as *const _, code.len());
        pages[index].1 = used + SLOT;
        original.store(copy, Ordering::Release);

        if VirtualProtect(target as *const _, len, PAGE_EXECUTE_READWRITE, &mut old) == 0 {
            return Err(format!("VirtualProtect(target {target:#x}) failed"));
        }
        let entry = std::slice::from_raw_parts_mut(target as *mut u8, len);
        entry[0] = 0xE9;
        entry[1..5].copy_from_slice(&jump.to_le_bytes());
        entry[5..].fill(0xCC);
        VirtualProtect(target as *const _, len, old, &mut old);
        FlushInstructionCache(GetCurrentProcess(), target as *const _, len);
    }
    detours.push(InstalledDetour {
        target,
        orig_bytes: displaced.to_vec(),
        relay,
        current_hook: hook,
    });
    Ok(())
}

/// Redirects a single 5-byte `E8 rel32` call instruction at `target` (verifying `old` first) to
/// `hook` via a 14-byte near `jmp [rip+0]` relay allocated within ±1.5 GiB of `target`, so `hook`
/// may reside anywhere in the 64-bit address space (including a relocated `bbc_mods.dll`).
///
/// # Safety
/// Same contract as `detour`: `target` is a direct `call rel32` in mapped code, called before
/// title threads execute.
pub unsafe fn call_site(target: usize, old: &[u8; 5], hook: usize) -> Result<(), String> {
    if old[0] != 0xE8 {
        return Err(format!("call_site expected E8 opcode at {target:#x}"));
    }
    if unsafe { std::slice::from_raw_parts(target as *const u8, 5) } != old {
        return Err(format!("call_site bytes differ at {target:#x}"));
    }

    let mut pages = PAGES.lock().unwrap_or_else(|e| e.into_inner());
    let serves = |&(page, used): &(usize, usize)| page.abs_diff(target) <= REACH && used + SLOT <= PAGE;
    let index = match pages.iter().position(serves) {
        Some(i) => i,
        None => {
            let page = alloc_near(target)?;
            pages.push((page, 0));
            pages.len() - 1
        }
    };
    let (page, used) = pages[index];
    let relay = page + used;

    let mut code = Vec::with_capacity(JUMP_LEN);
    code.extend_from_slice(&JUMP);
    code.extend_from_slice(&(hook as u64).to_le_bytes());

    let rel = i32::try_from(relay as i64 - (target + 5) as i64)
        .map_err(|_| format!("call_site relay {relay:#x} out of rel32 reach"))?;

    unsafe {
        let mut prev = 0u32;
        if VirtualProtect(page as *const _, PAGE, PAGE_EXECUTE_READWRITE, &mut prev) == 0 {
            return Err(format!("VirtualProtect(call_site relay {page:#x}) failed"));
        }
        std::ptr::copy_nonoverlapping(code.as_ptr(), relay as *mut u8, code.len());
        VirtualProtect(page as *const _, PAGE, PAGE_EXECUTE_READ, &mut prev);
        FlushInstructionCache(GetCurrentProcess(), relay as *const _, code.len());
        pages[index].1 = used + SLOT;

        if VirtualProtect(target as *const _, 5, PAGE_EXECUTE_READWRITE, &mut prev) == 0 {
            return Err(format!("VirtualProtect(call_site target {target:#x}) failed"));
        }
        let slot = std::slice::from_raw_parts_mut(target as *mut u8, 5);
        slot[0] = 0xE8;
        slot[1..5].copy_from_slice(&rel.to_le_bytes());
        VirtualProtect(target as *const _, 5, prev, &mut prev);
        FlushInstructionCache(GetCurrentProcess(), target as *const _, 5);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicI32;

    static ORIG_A: AtomicUsize = AtomicUsize::new(0);
    static ORIG_B: AtomicUsize = AtomicUsize::new(0);
    static TRACE: AtomicI32 = AtomicI32::new(0);

    unsafe extern "win64" fn hook_a(x: i32) -> i32 {
        TRACE.fetch_add(10, Ordering::Relaxed);
        let orig: unsafe extern "win64" fn(i32) -> i32 =
            unsafe { std::mem::transmute(ORIG_A.load(Ordering::Acquire)) };
        unsafe { orig(x + 1) }
    }

    unsafe extern "win64" fn hook_b(x: i32) -> i32 {
        TRACE.fetch_add(100, Ordering::Relaxed);
        let orig: unsafe extern "win64" fn(i32) -> i32 =
            unsafe { std::mem::transmute(ORIG_B.load(Ordering::Acquire)) };
        unsafe { orig(x * 2) }
    }

    unsafe extern "win64" fn call_site_hook(a: i32, b: i32, c: i32, d: i32, e: i32, f: i32) -> i32 {
        a + b * 2 + c * 3 + d * 4 + e * 5 + f * 6
    }

    #[test]
    fn chained_detours_run_both_hooks_and_original() {
        // Synthetic target function on an executable page:
        //   8D 41 05   lea eax, [rcx + 5]
        //   90 90      nop; nop
        //   C3         ret
        let code: [u8; 6] = [0x8D, 0x41, 0x05, 0x90, 0x90, 0xC3];
        let page = unsafe { VirtualAlloc(std::ptr::null(), PAGE, MEM_COMMIT | MEM_RESERVE, PAGE_EXECUTE_READWRITE) };
        assert!(!page.is_null());
        unsafe {
            std::ptr::copy_nonoverlapping(code.as_ptr(), page as *mut u8, code.len());
            FlushInstructionCache(GetCurrentProcess(), page, code.len());
            detour(page as usize, &code[..5], &[], hook_a as *const () as usize, &ORIG_A).unwrap();
            detour(page as usize, &code[..5], &[], hook_b as *const () as usize, &ORIG_B).unwrap();
            let f: unsafe extern "win64" fn(i32) -> i32 = std::mem::transmute(page);
            // hook_b(3) -> hook_a(6) -> orig(7) = 12
            assert_eq!(f(3), 12);
        }
        assert_eq!(TRACE.load(Ordering::Relaxed), 110);
    }

    static EXT_HOST_ORIG: AtomicUsize = AtomicUsize::new(0);
    static EXT_MOD_A_ORIG: AtomicUsize = AtomicUsize::new(0);
    static EXT_MOD_B_ORIG: AtomicUsize = AtomicUsize::new(0);
    static EXT_TRACE: AtomicI32 = AtomicI32::new(0);

    unsafe extern "win64" fn ext_host_hook(x: i32) -> i32 {
        EXT_TRACE.fetch_add(1, Ordering::Relaxed);
        let orig: unsafe extern "win64" fn(i32) -> i32 =
            unsafe { std::mem::transmute(EXT_HOST_ORIG.load(Ordering::Acquire)) };
        unsafe { orig(x + 10) }
    }

    unsafe extern "win64" fn ext_mod_a_hook(x: i32) -> i32 {
        EXT_TRACE.fetch_add(20, Ordering::Relaxed);
        let orig: unsafe extern "win64" fn(i32) -> i32 =
            unsafe { std::mem::transmute(EXT_MOD_A_ORIG.load(Ordering::Acquire)) };
        unsafe { orig(x + 2) }
    }

    unsafe extern "win64" fn ext_mod_b_hook(x: i32) -> i32 {
        EXT_TRACE.fetch_add(300, Ordering::Relaxed);
        let orig: unsafe extern "win64" fn(i32) -> i32 =
            unsafe { std::mem::transmute(EXT_MOD_B_ORIG.load(Ordering::Acquire)) };
        unsafe { orig(x * 3) }
    }

    #[test]
    fn chains_cleanly_onto_external_host_e9_ff25_detour() {
        // Simulates LarpCity v1.4+'s `larp_loader::detour` placing a 7-byte detour on a
        // 12-byte prologue before `bbc_mods.dll` runs, then two BBC mods detouring the same
        // target with the full 12-byte displaced slice.
        //   8D 41 05          lea eax, [rcx + 5]
        //   90 90 90 90       4x nop  (host displaces these 7 bytes)
        //   90 90 90 90 90    5x nop  (remaining 5 bytes of 12-byte prologue)
        //   C3                ret
        let code: [u8; 13] = [
            0x8D, 0x41, 0x05, 0x90, 0x90, 0x90, 0x90,
            0x90, 0x90, 0x90, 0x90, 0x90,
            0xC3,
        ];
        let page = unsafe {
            VirtualAlloc(std::ptr::null(), PAGE, MEM_COMMIT | MEM_RESERVE, PAGE_EXECUTE_READWRITE)
        };
        assert!(!page.is_null());
        unsafe {
            let target = page as usize;
            let host_relay = target + 0x100;
            std::ptr::copy_nonoverlapping(code.as_ptr(), target as *mut u8, code.len());

            // Build external host relay (`FF 25 <ext_host_hook>`, 7 displaced bytes, `FF 25 <target+7>`).
            let mut relay_code = Vec::new();
            relay_code.extend_from_slice(&JUMP);
            relay_code.extend_from_slice(&(ext_host_hook as *const () as u64).to_le_bytes());
            relay_code.extend_from_slice(&code[..7]);
            relay_code.extend_from_slice(&JUMP);
            relay_code.extend_from_slice(&((target + 7) as u64).to_le_bytes());
            std::ptr::copy_nonoverlapping(relay_code.as_ptr(), host_relay as *mut u8, relay_code.len());
            EXT_HOST_ORIG.store(host_relay + JUMP_LEN, Ordering::Release);

            // Patch `target` just like `larpcity/larp`'s `detour`: `E9 rel32` + `CC CC`.
            let rel = i32::try_from(host_relay as i64 - (target + 5) as i64).unwrap();
            let entry = std::slice::from_raw_parts_mut(target as *mut u8, 7);
            entry[0] = 0xE9;
            entry[1..5].copy_from_slice(&rel.to_le_bytes());
            entry[5..7].fill(0xCC);
            FlushInstructionCache(GetCurrentProcess(), page, PAGE);

            // First BBC mod chains onto the external host detour (passing 12-byte prologue).
            detour(target, &code[..12], &[], ext_mod_a_hook as *const () as usize, &EXT_MOD_A_ORIG)
                .expect("should chain onto external host E9->FF25 detour");
            // Second BBC mod / plugin chains onto the first BBC mod via DETOURS.
            detour(target, &code[..12], &[], ext_mod_b_hook as *const () as usize, &EXT_MOD_B_ORIG)
                .expect("should chain second mod onto external-chained detour");

            let f: unsafe extern "win64" fn(i32) -> i32 = std::mem::transmute(target);
            // f(2): mod_b(2) -> mod_a(6) -> host(8) -> orig(18) = 23
            assert_eq!(f(2), 23);
        }
        assert_eq!(EXT_TRACE.load(Ordering::Relaxed), 321);
    }

    #[test]
    fn call_site_redirects_six_arg_call_via_near_relay() {
        // Synthetic caller:
        //   sub rsp, 0x38
        //   mov dword ptr [rsp+0x20], 5
        //   mov dword ptr [rsp+0x28], 6
        //   mov ecx, 1; mov edx, 2; mov r8d, 3; mov r9d, 4
        //   call +0x00000005  (E8 05 00 00 00 -> jumps to dummy ret at +5)
        //   add rsp, 0x38
        //   ret
        //   xor eax, eax; ret
        let full: [u8; 55] = [
            0x48, 0x83, 0xEC, 0x38,                         // sub rsp, 0x38
            0xC7, 0x44, 0x24, 0x20, 0x05, 0x00, 0x00, 0x00, // mov [rsp+0x20], 5
            0xC7, 0x44, 0x24, 0x28, 0x06, 0x00, 0x00, 0x00, // mov [rsp+0x28], 6
            0xB9, 0x01, 0x00, 0x00, 0x00,                   // mov ecx, 1
            0xBA, 0x02, 0x00, 0x00, 0x00,                   // mov edx, 2
            0x41, 0xB8, 0x03, 0x00, 0x00, 0x00,             // mov r8d, 3
            0x41, 0xB9, 0x04, 0x00, 0x00, 0x00,             // mov r9d, 4
            0xE8, 0x05, 0x00, 0x00, 0x00,                   // call dummy (+5 -> off 52)
            0x48, 0x83, 0xC4, 0x38,                         // add rsp, 0x38
            0xC3,                                           // ret
            0x31, 0xC0, 0xC3,                               // dummy: xor eax, eax; ret
        ];
        let page = unsafe { VirtualAlloc(std::ptr::null(), PAGE, MEM_COMMIT | MEM_RESERVE, PAGE_EXECUTE_READWRITE) };
        assert!(!page.is_null());
        unsafe {
            std::ptr::copy_nonoverlapping(full.as_ptr(), page as *mut u8, full.len());
            FlushInstructionCache(GetCurrentProcess(), page, full.len());
            let f: unsafe extern "win64" fn() -> i32 = std::mem::transmute(page);
            assert_eq!(f(), 0);
            call_site(page as usize + 42, &[0xE8, 0x05, 0x00, 0x00, 0x00], call_site_hook as *const () as usize).unwrap();
            // 1 + 4 + 9 + 16 + 25 + 36 = 91
            assert_eq!(f(), 91);
        }
    }
}
