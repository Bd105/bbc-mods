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
    /// Address of the 8-byte absolute hook pointer cell in the active jump stub
    /// (`relay + 6` for near `FF 25` relays, `target + 6` for in-place `FF 25`,
    /// or `target + 2` for in-place `48 B8 <imm64> FF E0`).
    hook_ptr_addr: usize,
    flush_addr: usize,
    flush_len: usize,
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

enum ExternalDetour {
    /// 5-byte `E9 rel32` at `target` jumping to committed executable `prev_dest`
    /// (covers `larp_loader::detour` relays, already-chained `FF 25` stubs, MinHook/Retours
    /// trampolines, and `larp_loader::callhook` entry thunks).
    Rel32 { prev_dest: usize },
    /// 14-byte `FF 25 00 00 00 00 <u64>` absolute indirect jump at `target`.
    AbsFf25 { prev_dest: usize },
    /// 12-byte `48 B8 <u64> FF E0` (`mov rax, imm64; jmp rax`) at `target`.
    AbsMovRaxJmp { prev_dest: usize },
}

/// Detects an already-installed external detour at `target` so `bbc_mods.dll` can chain cleanly
/// ahead of it without mutating the host's own trampoline/relay page.
///
/// Only called AFTER verifying `target` does not start with the unhooked `displaced` prologue.
unsafe fn detect_external_detour(target: usize) -> Option<ExternalDetour> {
    if !is_committed_exec(target, 5) {
        return None;
    }
    let cur5 = unsafe { std::slice::from_raw_parts(target as *const u8, 5) };
    if cur5[0] == 0xE9 {
        let old_rel = i32::from_le_bytes([cur5[1], cur5[2], cur5[3], cur5[4]]);
        let prev_dest = (target + 5).wrapping_add_signed(old_rel as isize);
        if prev_dest == target || !is_committed_exec(prev_dest, 1) {
            return None;
        }
        // Extra sanity check when `prev_dest` is itself a `FF 25 00 00 00 00 <u64>` relay:
        // make sure the indirect target inside the relay is also committed executable.
        if is_committed_exec(prev_dest, JUMP_LEN) {
            let hdr = unsafe { std::slice::from_raw_parts(prev_dest as *const u8, JUMP_LEN) };
            if hdr[0..JUMP.len()] == JUMP {
                let inner = u64::from_le_bytes(hdr[JUMP.len()..JUMP_LEN].try_into().ok()?) as usize;
                if inner == prev_dest || !is_committed_exec(inner, 1) {
                    return None;
                }
            }
        }
        return Some(ExternalDetour::Rel32 { prev_dest });
    }
    if cur5[0] == 0xFF && cur5[1] == 0x25 && is_committed_exec(target, JUMP_LEN) {
        let cur14 = unsafe { std::slice::from_raw_parts(target as *const u8, JUMP_LEN) };
        if cur14[0..JUMP.len()] == JUMP {
            let prev_dest = u64::from_le_bytes(cur14[JUMP.len()..JUMP_LEN].try_into().ok()?) as usize;
            if prev_dest != target && is_committed_exec(prev_dest, 1) {
                return Some(ExternalDetour::AbsFf25 { prev_dest });
            }
        }
    }
    if cur5[0] == 0x48 && cur5[1] == 0xB8 && is_committed_exec(target, 12) {
        let cur12 = unsafe { std::slice::from_raw_parts(target as *const u8, 12) };
        if cur12[10] == 0xFF && cur12[11] == 0xE0 {
            let prev_dest = u64::from_le_bytes(cur12[2..10].try_into().ok()?) as usize;
            if prev_dest != target && is_committed_exec(prev_dest, 1) {
                return Some(ExternalDetour::AbsMovRaxJmp { prev_dest });
            }
        }
    }
    None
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
    // detoured `target` with matching original bytes, redirect the existing stub's hook pointer
    // (`hook_ptr_addr`) to the new `hook` and hand the previous hook back in `original`.
    let mut detours = DETOURS.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(existing) = detours.iter_mut().find(|d| d.target == target) {
        let min_len = existing.orig_bytes.len().min(len);
        if existing.orig_bytes[..min_len] != displaced[..min_len] {
            return Err(format!("chained detour bytes differ at {target:#x}"));
        }
        let prev_hook = existing.current_hook;
        let ptr_addr = existing.hook_ptr_addr;
        unsafe {
            let mut old = 0u32;
            if VirtualProtect(ptr_addr as *const _, 8, PAGE_EXECUTE_READWRITE, &mut old) == 0 {
                return Err(format!("VirtualProtect(chain relay {ptr_addr:#x}) failed"));
            }
            std::ptr::copy_nonoverlapping((hook as u64).to_le_bytes().as_ptr(), ptr_addr as *mut u8, 8);
            VirtualProtect(ptr_addr as *const _, 8, old, &mut old);
            FlushInstructionCache(GetCurrentProcess(), existing.flush_addr as *const _, existing.flush_len);
        }
        existing.current_hook = hook;
        original.store(prev_hook, Ordering::Release);
        return Ok(());
    }

    // If `target` no longer holds the unhooked `displaced` bytes, check whether an external host
    // or earlier loader already installed a standard detour (`E9 rel32`, `FF 25 00 00 00 00 <u64>`,
    // or `48 B8 <u64> FF E0`) and chain cleanly ahead of it without touching its own trampoline.
    if unsafe { std::slice::from_raw_parts(target as *const u8, len) } != displaced {
        match unsafe { detect_external_detour(target) } {
            Some(ExternalDetour::Rel32 { prev_dest }) => {
                let mut pages = PAGES.lock().unwrap_or_else(|e| e.into_inner());
                let serves = |&(page, used): &(usize, usize)| {
                    page.abs_diff(target) <= REACH && used + SLOT <= PAGE
                };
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

                    original.store(prev_dest, Ordering::Release);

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
                    hook_ptr_addr: relay + JUMP.len(),
                    flush_addr: relay,
                    flush_len: JUMP_LEN,
                    current_hook: hook,
                });
                return Ok(());
            }
            Some(ExternalDetour::AbsFf25 { prev_dest }) => {
                let ptr_addr = target + JUMP.len();
                unsafe {
                    original.store(prev_dest, Ordering::Release);
                    let mut old = 0u32;
                    if VirtualProtect(ptr_addr as *const _, 8, PAGE_EXECUTE_READWRITE, &mut old) == 0 {
                        return Err(format!("VirtualProtect(chain FF25 target {ptr_addr:#x}) failed"));
                    }
                    std::ptr::copy_nonoverlapping((hook as u64).to_le_bytes().as_ptr(), ptr_addr as *mut u8, 8);
                    VirtualProtect(ptr_addr as *const _, 8, old, &mut old);
                    FlushInstructionCache(GetCurrentProcess(), target as *const _, JUMP_LEN);
                }
                detours.push(InstalledDetour {
                    target,
                    orig_bytes: displaced.to_vec(),
                    hook_ptr_addr: ptr_addr,
                    flush_addr: target,
                    flush_len: JUMP_LEN,
                    current_hook: hook,
                });
                return Ok(());
            }
            Some(ExternalDetour::AbsMovRaxJmp { prev_dest }) => {
                let ptr_addr = target + 2;
                unsafe {
                    original.store(prev_dest, Ordering::Release);
                    let mut old = 0u32;
                    if VirtualProtect(ptr_addr as *const _, 8, PAGE_EXECUTE_READWRITE, &mut old) == 0 {
                        return Err(format!("VirtualProtect(chain MOVRAX target {ptr_addr:#x}) failed"));
                    }
                    std::ptr::copy_nonoverlapping((hook as u64).to_le_bytes().as_ptr(), ptr_addr as *mut u8, 8);
                    VirtualProtect(ptr_addr as *const _, 8, old, &mut old);
                    FlushInstructionCache(GetCurrentProcess(), target as *const _, 12);
                }
                detours.push(InstalledDetour {
                    target,
                    orig_bytes: displaced.to_vec(),
                    hook_ptr_addr: ptr_addr,
                    flush_addr: target,
                    flush_len: 12,
                    current_hook: hook,
                });
                return Ok(());
            }
            None => return Err(format!("entry bytes differ at {target:#x}")),
        }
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
        hook_ptr_addr: relay + JUMP.len(),
        flush_addr: relay,
        flush_len: JUMP_LEN,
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

    static FF25_HOST_ORIG: AtomicUsize = AtomicUsize::new(0);
    static FF25_MOD_A_ORIG: AtomicUsize = AtomicUsize::new(0);
    static FF25_MOD_B_ORIG: AtomicUsize = AtomicUsize::new(0);

    unsafe extern "win64" fn ff25_host_hook(x: i32) -> i32 {
        let orig: unsafe extern "win64" fn(i32) -> i32 =
            unsafe { std::mem::transmute(FF25_HOST_ORIG.load(Ordering::Acquire)) };
        unsafe { orig(x + 10) }
    }

    unsafe extern "win64" fn ff25_mod_a_hook(x: i32) -> i32 {
        let orig: unsafe extern "win64" fn(i32) -> i32 =
            unsafe { std::mem::transmute(FF25_MOD_A_ORIG.load(Ordering::Acquire)) };
        unsafe { orig(x + 2) }
    }

    unsafe extern "win64" fn ff25_mod_b_hook(x: i32) -> i32 {
        let orig: unsafe extern "win64" fn(i32) -> i32 =
            unsafe { std::mem::transmute(FF25_MOD_B_ORIG.load(Ordering::Acquire)) };
        unsafe { orig(x * 3) }
    }

    #[test]
    fn chains_cleanly_onto_external_ff25_and_movrax_detours() {
        // Original function: `lea eax, [rcx + 5]; 11x nop; ret` (15 bytes).
        let orig_code: [u8; 15] = [
            0x8D, 0x41, 0x05, 0x90, 0x90, 0x90, 0x90, 0x90, 0x90, 0x90, 0x90, 0x90, 0x90, 0x90, 0xC3,
        ];
        let page = unsafe {
            VirtualAlloc(std::ptr::null(), PAGE, MEM_COMMIT | MEM_RESERVE, PAGE_EXECUTE_READWRITE)
        };
        assert!(!page.is_null());
        unsafe {
            // Host trampoline for original code at +0x300.
            let orig_tramp = page as usize + 0x300;
            std::ptr::copy_nonoverlapping(orig_code.as_ptr(), orig_tramp as *mut u8, orig_code.len());
            FF25_HOST_ORIG.store(orig_tramp, Ordering::Release);

            // 1) Direct 14-byte `FF 25 00 00 00 00 <u64>` at +0x000.
            let t_ff25 = page as usize;
            let mut stub14 = [0u8; 14];
            stub14[0..6].copy_from_slice(&JUMP);
            stub14[6..14].copy_from_slice(&(ff25_host_hook as *const () as u64).to_le_bytes());
            std::ptr::copy_nonoverlapping(stub14.as_ptr(), t_ff25 as *mut u8, stub14.len());
            FlushInstructionCache(GetCurrentProcess(), page, PAGE);

            detour(t_ff25, &orig_code[..12], &[], ff25_mod_a_hook as *const () as usize, &FF25_MOD_A_ORIG)
                .expect("should chain onto external 14-byte FF25 jump");
            detour(t_ff25, &orig_code[..12], &[], ff25_mod_b_hook as *const () as usize, &FF25_MOD_B_ORIG)
                .expect("should chain second mod onto external FF25 jump");
            let f1: unsafe extern "win64" fn(i32) -> i32 = std::mem::transmute(t_ff25);
            // f1(2): mod_b(2)->6 -> mod_a(6)->8 -> host(8)->18 -> orig(18)=23
            assert_eq!(f1(2), 23);

            // 2) Direct 12-byte `48 B8 <u64> FF E0` at +0x100.
            let t_mov = page as usize + 0x100;
            let mut stub12 = [0u8; 12];
            stub12[0] = 0x48;
            stub12[1] = 0xB8;
            stub12[2..10].copy_from_slice(&(ff25_host_hook as *const () as u64).to_le_bytes());
            stub12[10] = 0xFF;
            stub12[11] = 0xE0;
            std::ptr::copy_nonoverlapping(stub12.as_ptr(), t_mov as *mut u8, stub12.len());
            FlushInstructionCache(GetCurrentProcess(), page, PAGE);

            detour(t_mov, &orig_code[..12], &[], ff25_mod_a_hook as *const () as usize, &FF25_MOD_A_ORIG)
                .expect("should chain onto external 12-byte mov rax; jmp rax");
            detour(t_mov, &orig_code[..12], &[], ff25_mod_b_hook as *const () as usize, &FF25_MOD_B_ORIG)
                .expect("should chain second mod onto external mov rax; jmp rax");
            let f2: unsafe extern "win64" fn(i32) -> i32 = std::mem::transmute(t_mov);
            assert_eq!(f2(4), 29); // ((4*3)+2)+10+5 = 29

            // 3) Garbage non-detour bytes at +0x200 must still be rejected.
            let t_bad = page as usize + 0x200;
            let bad = [0x55u8; 12];
            std::ptr::copy_nonoverlapping(bad.as_ptr(), t_bad as *mut u8, bad.len());
            assert!(detour(t_bad, &orig_code[..12], &[], ff25_mod_a_hook as *const () as usize, &FF25_MOD_A_ORIG).is_err());
        }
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
