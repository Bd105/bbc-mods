//! Self-contained x86-64 inline detour pool with safe cross-DLL `0xE9` / `FF 25` chaining.
//!
//! When `vi_body.dll` loads from `<larp_root>\mods\vi_body.dll` after `bin\bbc_mods.dll`
//! (e.g., VISF or BBC Mods), functions already hooked by VISF (`crSkeleton::PoseAndUpdateFused`,
//! `crSkeleton::Update`, `camManager::PropagateFrame`, `scrThread::UpdateAll`, `CTheText`)
//! start with `0xE9 <rel32>` or `FF 25 00 00 00 00 <abs64>`.
//! `detour_or_chain` cleanly chains our hook in front of the existing detour and returns the
//! previous hook target in `original`, so calling `original(...)` runs VISF first and lets
//! `vi_body` compose multiplicatively right after VISF finishes!

use std::ffi::c_void;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

use windows_sys::Win32::System::Diagnostics::Debug::FlushInstructionCache;
use windows_sys::Win32::System::Memory::{
    MEM_COMMIT, MEM_RESERVE, PAGE_EXECUTE_READ, PAGE_EXECUTE_READWRITE, PAGE_READWRITE,
    VirtualAlloc, VirtualProtect,
};
use windows_sys::Win32::System::Threading::GetCurrentProcess;

const JUMP: [u8; 6] = [0xFF, 0x25, 0, 0, 0, 0];
const JUMP_LEN: usize = JUMP.len() + 8;
const MAX_DISPLACED: usize = 20;
const SLOT: usize = (JUMP_LEN + MAX_DISPLACED + JUMP_LEN).next_multiple_of(16);
const PAGE: usize = 0x1000;
const REACH: usize = 0x6000_0000;

static PAGES: Mutex<Vec<(usize, usize)>> = Mutex::new(Vec::new());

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

fn alloc_slot(target: usize) -> Result<(usize, usize), String> {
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
    pages[index].1 = used + SLOT;
    Ok((page, page + used))
}

/// Places a 5-byte `jmp rel32` detour at `target`, OR safely chains onto an existing `E9 rel32`
/// or `FF 25 00 00 00 00 abs64` detour already installed by `bbc_mods.dll` / VISF.
///
/// # Safety
/// Must be called on the main thread during `bbc_mod_init` before the Xbox title executes its entry point.
pub unsafe fn detour_or_chain(
    target: usize,
    displaced: &[u8],
    rip_relative: &[usize],
    hook: usize,
    original: &AtomicUsize,
) -> Result<&'static str, String> {
    let len = displaced.len();
    if !(5..=MAX_DISPLACED).contains(&len) {
        return Err(format!("invalid detour length {len}"));
    }
    if let Some(&at) = rip_relative.iter().find(|&&at| at + 4 > len) {
        return Err(format!("rip_relative offset {at} out of bounds"));
    }

    let cur = unsafe { std::slice::from_raw_parts(target as *const u8, len) };

    // Case 1: Already hooked with a 5-byte `E9 rel32` (standard `larp_loader` / VISF / BBC Mods).
    if cur[0] == 0xE9 {
        let old_rel = i32::from_le_bytes([cur[1], cur[2], cur[3], cur[4]]);
        let prev_dest = (target + 5).wrapping_add_signed(old_rel as isize);
        let (page, relay) = alloc_slot(target)?;
        let mut stub = [0u8; JUMP_LEN];
        stub[0..6].copy_from_slice(&JUMP);
        stub[6..14].copy_from_slice(&(hook as u64).to_le_bytes());
        let new_rel = i32::try_from(relay as i64 - (target + 5) as i64)
            .map_err(|_| format!("relay {relay:#x} out of rel32 reach"))?;
        unsafe {
            let mut old = 0u32;
            if VirtualProtect(page as *const _, PAGE, PAGE_EXECUTE_READWRITE, &mut old) == 0 {
                return Err(format!("VirtualProtect(relay {page:#x}) failed"));
            }
            std::ptr::copy_nonoverlapping(stub.as_ptr(), relay as *mut u8, stub.len());
            VirtualProtect(page as *const _, PAGE, PAGE_EXECUTE_READ, &mut old);
            FlushInstructionCache(GetCurrentProcess(), relay as *const _, stub.len());

            original.store(prev_dest, Ordering::Release);

            if VirtualProtect(target as *const _, 5, PAGE_EXECUTE_READWRITE, &mut old) == 0 {
                return Err(format!("VirtualProtect(chain E9 {target:#x}) failed"));
            }
            std::ptr::copy_nonoverlapping(new_rel.to_le_bytes().as_ptr(), (target + 1) as *mut u8, 4);
            VirtualProtect(target as *const _, 5, old, &mut old);
            FlushInstructionCache(GetCurrentProcess(), target as *const _, 5);
        }
        return Ok("chained-e9");
    }

    // Case 2: Already hooked with a 14-byte `FF 25 00 00 00 00 <abs64>`.
    if len >= 14 && cur[0..6] == JUMP {
        let prev_dest = u64::from_le_bytes(cur[6..14].try_into().unwrap()) as usize;
        original.store(prev_dest, Ordering::Release);
        unsafe {
            let mut old = 0u32;
            if VirtualProtect((target + 6) as *const _, 8, PAGE_EXECUTE_READWRITE, &mut old) == 0 {
                return Err(format!("VirtualProtect(chain FF25 {target:#x}) failed"));
            }
            std::ptr::copy_nonoverlapping((hook as u64).to_le_bytes().as_ptr(), (target + 6) as *mut u8, 8);
            VirtualProtect((target + 6) as *const _, 8, old, &mut old);
            FlushInstructionCache(GetCurrentProcess(), target as *const _, 14);
        }
        return Ok("chained-ff25");
    }

    // Case 3: Pristine the Xbox title prologue -> verify exact entry bytes before placing fresh detour.
    if cur != displaced {
        return Err(format!(
            "entry bytes differ at {target:#x} (got {:02x?})",
            &cur[..cur.len().min(8)]
        ));
    }

    let (page, relay) = alloc_slot(target)?;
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
    Ok("fresh")
}
