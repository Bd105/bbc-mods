//! Ported from the Protagonist Swap mod alpha 1.4 (github.com/Sweet-Victory/protagonist-swap-mod, commit 7340045,
//! GPL-3.0-or-later; its hooks from Darner's callhook by TrustNo1 and contributors, GPL-3.0-or-later) for ELEVEN's
//! own character-swap menu (12-07). Reviewed line by line before the port: no network, no processes, no registry.
//! Small hooks in the game's code, ported from Darner's `darner_loader::callhook` (GPL-3.0-or-later,
//! by TrustNo1 and Darner's contributors): a `call rel32` redirected to a thunk, or a function
//! entry turned into a jump to one. The thunk saves every volatile register, the flags and
//! xmm0-5, calls a routine of ours with a pointer to the saved general registers ([`Regs`]),
//! restores everything, runs the bytes it replaced and jumps on to the original code.
//!
//! Here (larp-mods) the code is written before any game thread runs, as Darner does ([`write_all`]).

use std::ffi::c_void;

#[repr(C)]
#[allow(non_snake_case)]
struct MEMORY_BASIC_INFORMATION {
    BaseAddress: *mut c_void,
    AllocationBase: *mut c_void,
    AllocationProtect: u32,
    PartitionId: u16,
    RegionSize: usize,
    State: u32,
    Protect: u32,
    Type: u32,
}
const MEM_COMMIT: u32 = 0x1000;
const MEM_RESERVE: u32 = 0x2000;
const MEM_FREE: u32 = 0x1_0000;
const PAGE_READWRITE: u32 = 0x04;
const PAGE_EXECUTE_READ: u32 = 0x20;
const PAGE_EXECUTE_READWRITE: u32 = 0x40;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn VirtualQuery(address: *const c_void, info: *mut MEMORY_BASIC_INFORMATION, size: usize) -> usize;
    fn VirtualAlloc(address: *const c_void, size: usize, kind: u32, protect: u32) -> *mut c_void;
    fn VirtualProtect(address: *const c_void, size: usize, protect: u32, old: *mut u32) -> i32;
    fn FlushInstructionCache(process: isize, address: *const c_void, size: usize) -> i32;
    fn GetCurrentProcess() -> isize;
}

/// The general registers as the thunk saved them, lowest address first; `ret` is the return
/// address on the stack.
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct Regs {
    pub r11: u64,
    pub r10: u64,
    pub r9: u64,
    pub r8: u64,
    pub rdx: u64,
    pub rcx: u64,
    pub rax: u64,
    pub flags: u64,
    pub ret: u64,
}

/// Called before the hooked code, with the saved registers.
pub type Before = unsafe extern "C" fn(*mut Regs);

/// Whether `code` (5 bytes at address `site`) is `call target`.
pub fn is_call_to(code: &[u8], site: usize, target: usize) -> bool {
    code.len() >= 5
        && code[0] == 0xE8
        && (site as i64 + 5 + i64::from(i32::from_le_bytes([code[1], code[2], code[3], code[4]]))) as usize == target
}

/// The thunk: saves, calls `before`, restores, runs `replaced`, jumps to `resume`.
fn before_thunk(before: usize, replaced: &[u8], resume: usize) -> Vec<u8> {
    let mut c = vec![0x9C, 0x50, 0x51, 0x52, 0x41, 0x50, 0x41, 0x51, 0x41, 0x52, 0x41, 0x53];
    c.extend([0x48, 0x81, 0xEC, 0x88, 0, 0, 0]); // sub rsp, 0x88
    for x in 0..6u8 {
        c.extend([0xF3, 0x0F, 0x7F, 0x44 | x << 3, 0x24, 0x20 + 0x10 * x]); // movdqu [rsp+..], xmmN
    }
    c.extend([0x48, 0x8D, 0x8C, 0x24, 0x88, 0, 0, 0]); // lea rcx, [rsp+0x88]: the saved registers
    c.extend([0x48, 0xB8]);
    c.extend((before as u64).to_le_bytes()); // mov rax, before
    c.extend([0xFF, 0xD0]); // call rax
    for x in 0..6u8 {
        c.extend([0xF3, 0x0F, 0x6F, 0x44 | x << 3, 0x24, 0x20 + 0x10 * x]); // movdqu xmmN, [rsp+..]
    }
    c.extend([0x48, 0x81, 0xC4, 0x88, 0, 0, 0]); // add rsp, 0x88
    c.extend([0x41, 0x5B, 0x41, 0x5A, 0x41, 0x59, 0x41, 0x58, 0x5A, 0x59, 0x58, 0x9D]);
    c.extend(replaced);
    c.extend([0xFF, 0x25, 0, 0, 0, 0]); // jmp [rip]
    c.extend((resume as u64).to_le_bytes());
    c
}

/// A fresh 64 KiB allocation within rel32 reach of `near_to`, read-write.
fn alloc_near(near_to: usize) -> Result<*mut u8, String> {
    const GRANULE: usize = 0x1_0000;
    const REACH: usize = 0x7000_0000;
    let low = near_to.saturating_sub(REACH).max(0x1_0000);
    let high = near_to.saturating_add(REACH);
    // Downward from the target first, then upward.
    for upward in [false, true] {
        let mut at = (near_to & !(GRANULE - 1)).wrapping_sub(if upward { 0 } else { GRANULE });
        loop {
            if (!upward && at < low) || (upward && at > high) {
                break;
            }
            let mut info: MEMORY_BASIC_INFORMATION = unsafe { std::mem::zeroed() };
            // SAFETY: a query of our own address space.
            if unsafe { VirtualQuery(at as *const c_void, &mut info, std::mem::size_of::<MEMORY_BASIC_INFORMATION>()) } == 0 {
                break;
            }
            if info.State == MEM_FREE {
                let start = (info.BaseAddress as usize + GRANULE - 1) & !(GRANULE - 1);
                let end = info.BaseAddress as usize + info.RegionSize;
                let try_at = if upward { start } else { (end - GRANULE) & !(GRANULE - 1) };
                if try_at >= start && try_at + GRANULE <= end {
                    // SAFETY: an allocation at a free address of our process.
                    let p = unsafe { VirtualAlloc(try_at as *const c_void, GRANULE, MEM_RESERVE | MEM_COMMIT, PAGE_READWRITE) };
                    if !p.is_null() {
                        return Ok(p.cast());
                    }
                }
            }
            at = if upward {
                info.BaseAddress as usize + info.RegionSize
            } else {
                let start = if info.State == MEM_FREE || info.AllocationBase.is_null() {
                    info.BaseAddress as usize
                } else {
                    info.AllocationBase as usize
                };
                if start < low + GRANULE {
                    break;
                }
                (start - GRANULE) & !(GRANULE - 1)
            };
        }
    }
    Err(format!("no free memory within reach of {near_to:#x}"))
}

/// Our code on a fresh page near `near_to`, made executable.
fn place(near_to: usize, code: &[u8]) -> Result<usize, String> {
    let page = alloc_near(near_to)?;
    // SAFETY: a fresh writable allocation of ours, 64 KiB.
    unsafe { std::ptr::copy_nonoverlapping(code.as_ptr(), page, code.len()) };
    let mut old = 0;
    // SAFETY: our page.
    if unsafe { VirtualProtect(page as _, 4096, PAGE_EXECUTE_READ, &mut old) } == 0 {
        return Err("VirtualProtect(thunk) failed".into());
    }
    Ok(page as usize)
}

fn rel32(from_end: usize, to: usize) -> Result<[u8; 4], String> {
    i32::try_from(to as i64 - from_end as i64).map(i32::to_le_bytes).map_err(|_| "thunk out of rel32 reach".to_string())
}

/// A change to the game's code: `new` over `expected` at `at`.
pub struct Patch {
    pub at: usize,
    pub expected: Vec<u8>,
    pub new: Vec<u8>,
    pub what: &'static str,
}

/// The patch that redirects the `call target` at `site` to a thunk running `before`. With
/// `skippable`, `before` may leave the call out: it sets `Regs::rax` to 0 for the call to be made,
/// or to the value the caller is to see in its place.
pub fn redirect_call(site: usize, target: usize, before: Before, skippable: bool, what: &'static str) -> Result<Patch, String> {
    let mut found = [0u8; 5];
    if !super::mem::bytes(site, &mut found) || !is_call_to(&found, site, target) {
        return Err(format!("{what}: bytes at {site:#x} are {found:02x?}, not a call to {target:#x}"));
    }
    let mut code = before_thunk(before as usize, &[], target);
    if skippable {
        let at = code.len() - 14;
        code.splice(at..at, [0x48, 0x85, 0xC0, 0x74, 0x01, 0xC3]); // test rax, rax; jz +1; ret
    }
    let thunk = place(site, &code)?;
    let mut call = vec![0xE8];
    call.extend(rel32(site + 5, thunk)?);
    Ok(Patch { at: site, expected: found.to_vec(), new: call, what })
}

/// The patch that turns the entry `entry`, whose first bytes must be `prologue` (whole,
/// position-independent instructions, at least 5 bytes), into a jump to a thunk running `before`.
pub fn hook_entry(entry: usize, prologue: &[u8], before: Before, what: &'static str) -> Result<Patch, String> {
    hook_entry_inner(entry, prologue, before, false, what)
}

/// Like [`hook_entry`], but `before` may skip the original function altogether by setting
/// `Regs::rax` to a non-zero value (0 runs the original prologue and resumes normally).
pub fn hook_entry_skippable(entry: usize, prologue: &[u8], before: Before, what: &'static str) -> Result<Patch, String> {
    hook_entry_inner(entry, prologue, before, true, what)
}

fn hook_entry_inner(entry: usize, prologue: &[u8], before: Before, skippable: bool, what: &'static str) -> Result<Patch, String> {
    let mut found = vec![0u8; prologue.len()];
    if !super::mem::bytes(entry, &mut found) || found != prologue {
        return Err(format!("{what}: bytes at {entry:#x} are {found:02x?}, expected {prologue:02x?}"));
    }
    let mut code = before_thunk(before as usize, prologue, entry + prologue.len());
    if skippable {
        let at = code.len() - prologue.len() - 14;
        code.splice(at..at, [0x48, 0x85, 0xC0, 0x74, 0x01, 0xC3]); // test rax, rax; jz +1; ret
    }
    let thunk = place(entry, &code)?;
    let mut jump = vec![0xE9];
    jump.extend(rel32(entry + 5, thunk)?);
    jump.resize(prologue.len(), 0x90);
    Ok(Patch { at: entry, expected: prologue.to_vec(), new: jump, what })
}

/// Writes the patches. Our mods install before the title runs (crates/larp-mods all.rs, from run.rs), so no game
/// thread can be inside these bytes yet: the original's suspend-every-thread writer is not needed here.
pub fn write_all(patches: &[Patch]) -> Result<(), String> {
    for p in patches {
        // SAFETY: the game's mapped code, before any of its threads runs.
        unsafe { write_code(p) }?;
    }
    Ok(())
}

/// Writes one patch if the bytes are still the expected ones.
unsafe fn write_code(p: &Patch) -> Result<(), String> {
    let here = unsafe { std::slice::from_raw_parts(p.at as *const u8, p.expected.len()) };
    if here != p.expected.as_slice() {
        return Err(format!("{}: the bytes at {:#x} changed before they were written", p.what, p.at));
    }
    let mut old = 0;
    // SAFETY: the game's code range of this patch.
    if unsafe { VirtualProtect(p.at as _, p.new.len(), PAGE_EXECUTE_READWRITE, &mut old) } == 0 {
        return Err(format!("{}: VirtualProtect failed", p.what));
    }
    // SAFETY: writable now; no game thread runs yet.
    unsafe {
        std::ptr::copy_nonoverlapping(p.new.as_ptr(), p.at as *mut u8, p.new.len());
        VirtualProtect(p.at as _, p.new.len(), old, &mut old);
        FlushInstructionCache(GetCurrentProcess(), p.at as _, p.new.len());
    }
    Ok(())
}
