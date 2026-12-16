//! native in-game Safehouse Wardrobe launcher via `scrVM::InvokeScriptFunction` (`0x03DE_1F10`).
//!
//! Verified offline against `game_scarlett_master.exe` (1.0.2.1) and `story000_script.rpf`:
//! - Permanent freeroam script `5b5eeffe` (`tid=7`) instantiates one live Safehouse Wardrobe
//!   controller (`08d17348` class `type=0x1bff`, implementing `IWardrobe` `type=0x4513`) via
//!   `08d17348:0x78ec40` and stores it at `[WorldServices + 0x80]`.
//! - `WorldServices` lives in `5b5eeffe`'s per-thread static `08d17348:0x4868`, returned directly
//!   by the 2-instruction getter `08d17348:0x001d0b` (`enter args=1; ldsfld.u64.w 0x4868; ret.1`).
//! - Opening the real Safehouse Wardrobe (`08d17348:0x7b2780`):
//!   1. `08d17348:0x65ccb5(wardrobe, 1)` — `IWardrobe::RequestAssets(true)`
//!   2. `08d17348:0x167c57(wardrobe, 2, Anchor48, 0)` — `IWardrobe::Open`
//!      with `Anchor48` populated from the player's current feet position & heading and `extra = 0`
//!      (verified in `08d17348:0x8986b6`: `null` automatically loads the active protagonist's native
//!      wardrobe catalog — Lucia/Mandy/Vicki or Jason — and runs Rockstar's full Safehouse Wardrobe
//!      UI, camera, animations, save persistence, `Mandy and Vicki`, and `Body Studio` natively).

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering};

use crate::rva::{
    ENTRY_ALLOC_SCRIPT_OBJECT, ENTRY_GET_ENTITY_HEADING, ENTRY_GET_PED_CAPSULE_H,
    ENTRY_GET_ROOM_OR_CHAR_HASH, ENTRY_IS_PED_JASON, ENTRY_VM_INVOKE_FN, RVA_ALLOC_SCRIPT_OBJECT,
    RVA_GET_ENTITY_HEADING, RVA_GET_PED_CAPSULE_H, RVA_GET_ROOM_OR_CHAR_HASH, RVA_IS_PED_JASON,
    RVA_VM_INVOKE_FN, Vec3, base, check_bytes, entity_world_pos, is_valid_ptr, log, now_ms, rd,
};

const SCRIPT_FREEROAM_MAIN: u32 = 0x5B5E_EFFE;
const MODULE_WARDROBE_LIB: u32 = 0x08D1_7348;
/// Interface type ID for `IWardrobe` (`08d17348:0x7b292b: callvirt.s type=0x4513 slot=0`).
const IFACE_IWARDROBE: u32 = 0x4513;
/// Class type ID for the Safehouse Wardrobe catalog loader (`08d17348:0x8551a4: newobj type=0xd79`).
const TYPE_CATALOG_LOADER: u32 = 0x0D79;

/// Every RAGE 9 heap script object begins with an 8-byte `scrClass*` header at `+0x00`
/// (verified in `scrVM::Run` opcode `0x3e` @ `0x143de5770`: `mov rcx, [rcx + rdx + 8]`).
const SCRIPT_OBJ_HEADER_SIZE: usize = 8;
/// Raw offset of `WorldServices` field `+0x80` (`IWardrobe` singleton) = `0x80 + 8`.
const RAW_OFF_WORLD_SERVICES_WARDROBE: usize = 0x80 + SCRIPT_OBJ_HEADER_SIZE;
/// Raw offset of `type=0x1bff` field `+0x18` (active/start flags) = `0x18 + 8`.
const RAW_OFF_WARDROBE_FLAGS: usize = 0x18 + SCRIPT_OBJ_HEADER_SIZE;
/// Raw offset of `type=0x1bff` field `+0x98` (protagonist inventory/profile ref) = `0x98 + 8`.
const RAW_OFF_WARDROBE_PROTAG_INV: usize = 0x98 + SCRIPT_OBJ_HEADER_SIZE;
/// Raw offset of `type=0x1bff` field `+0xB0` (catalog manager ref) = `0xB0 + 8`.
const RAW_OFF_WARDROBE_CATALOG_MGR: usize = 0xB0 + SCRIPT_OBJ_HEADER_SIZE;
/// Raw offset of `type=0x1bff` field `+0x140` (`type=0xd79` catalog loader ref, GC-rooted) = `0x140 + 8`.
const RAW_OFF_WARDROBE_CATALOG: usize = 0x140 + SCRIPT_OBJ_HEADER_SIZE;
/// Raw offset of `type=0x1bff` field `+0x150` (`bool m_ownsCatalog`; `0` = keep cached across opens!) = `0x150 + 8`.
const RAW_OFF_WARDROBE_OWNS_CATALOG: usize = 0x150 + SCRIPT_OBJ_HEADER_SIZE;
/// Raw offset of `type=0xd79` field `+0x00` (protagonist inventory ref) = `0x00 + 8`.
const RAW_OFF_CAT_PROTAG_INV: usize = 0x00 + SCRIPT_OBJ_HEADER_SIZE;
/// Raw offset of `type=0xd79` field `+0x08` (catalog hash `u32`) = `0x08 + 8`.
const RAW_OFF_CAT_HASH: usize = 0x08 + SCRIPT_OBJ_HEADER_SIZE;
/// Raw offset of `type=0xd79` field `+0x3C` (status flags: bit 0 = ready, bit 1 = loading) = `0x3C + 8`.
const RAW_OFF_CAT_FLAGS: usize = 0x3C + SCRIPT_OBJ_HEADER_SIZE;

const FN_GET_WORLD_SERVICES: u32 = 0x0000_1D0B; // enter args=1; ldsfld.u64.w 0x4868; ret.1
const FN_GET_WARDROBE_CATALOG_HASH: u32 = 0x0048_0894; // enter args=1; (is_jason: u32) -> u32 catalog_hash
const FN_WARDROBE_REQUEST_ASSETS: u32 = 0x0065_CCB5; // enter args=2; IWardrobe::RequestAssets(this, bool) -> bool
const FN_WARDROBE_OPEN: u32 = 0x0016_7C57; // enter args=9; IWardrobe::Open(this, flags, Anchor48, extra) -> Task*
const FN_CATALOG_CTOR: u32 = 0x0085_F28C; // enter args=7; CatalogLoader::ctor(this, inv, hash, mgr, 0, 0, 0)
const FN_CATALOG_LOAD: u32 = 0x0085_F4AE; // enter args=2; CatalogLoader::LoadAsync(this, cancel_tok=0) -> Task*

/// TLS offset holding the currently executing `scrVMContext*` (`0x143de2048`).
const TLS_ACTIVE_VM_CTX_OFF: usize = 0x1478;

static TLS_INDEX: AtomicU32 = AtomicU32::new(u32::MAX);
static CACHED_PROG_08D17348: AtomicUsize = AtomicUsize::new(0);
static CACHED_CLASS_0D79: AtomicUsize = AtomicUsize::new(0);
static ACTIVE_WARDROBE_OBJ: AtomicUsize = AtomicUsize::new(0);
static PENDING_OPEN: AtomicBool = AtomicBool::new(false);
static PENDING_PREWARM: AtomicBool = AtomicBool::new(false);
static PENDING_PREWARM_IS_JASON: AtomicBool = AtomicBool::new(true);
static LAST_PREWARM_CHECK_MS: AtomicU64 = AtomicU64::new(0);
static FIRST_VALID_PED_MS: AtomicU64 = AtomicU64::new(0);
static PENDING_DEADLINE_MS: AtomicU64 = AtomicU64::new(0);
static SESSION_WAS_SEEN_ACTIVE: AtomicBool = AtomicBool::new(false);
static OPEN_SENT_AT_MS: AtomicU64 = AtomicU64::new(0);
static INACTIVE_SINCE_MS: AtomicU64 = AtomicU64::new(0);

#[derive(Clone, Copy, Default)]
pub struct OpenParams {
    pub feet_pos: Vec3,
    pub heading: f32,
    pub room_or_char_hash: u32,
    pub is_jason: bool,
}

static PENDING_PARAMS: Mutex<OpenParams> = Mutex::new(OpenParams {
    feet_pos: Vec3::ZERO,
    heading: 0.0,
    room_or_char_hash: 0,
    is_jason: true,
});

#[repr(C)]
struct ScriptFnDesc {
    code_offset: u32,
    _pad: u32,
    program: usize,
}

pub fn set_tls_index(tls_index: u32) {
    TLS_INDEX.store(tls_index, Ordering::Release);
}

#[inline]
pub fn has_pending_work() -> bool {
    PENDING_OPEN.load(Ordering::Acquire) || PENDING_PREWARM.load(Ordering::Acquire)
}

fn is_ped_jason_locked(b: usize, ped: usize) -> Option<bool> {
    if b == 0 || !is_valid_ptr(ped) || !check_bytes(b + RVA_IS_PED_JASON, ENTRY_IS_PED_JASON) {
        return None;
    }
    let f: unsafe extern "win64" fn(usize) -> u8 =
        unsafe { core::mem::transmute(b + RVA_IS_PED_JASON) };
    Some(unsafe { f(ped) } != 0)
}

/// Schedules a lightweight background pre-warm (`RequestAssets` + `type=0xd79` catalog loader)
/// once the player has settled in freeroam, matching Rockstar's safehouse preloader (`08d17348:0x855125`)
/// so opening the Car Trunk Wardrobe is instant instead of waiting ~5s for catalog loading.
pub fn maybe_queue_prewarm_locked(ped: usize) {
    if PENDING_OPEN.load(Ordering::Acquire) || PENDING_PREWARM.load(Ordering::Acquire) {
        return;
    }
    let now = now_ms();
    let first = FIRST_VALID_PED_MS.load(Ordering::Acquire);
    if first == 0 {
        FIRST_VALID_PED_MS.store(now, Ordering::Release);
        return;
    }
    // Wait 4 seconds after initial load so save-load & Body Studio / Mandy Wardrobe catalog hooks settle first.
    if now.saturating_sub(first) < 4000 {
        return;
    }
    let prev = LAST_PREWARM_CHECK_MS.load(Ordering::Relaxed);
    if now.saturating_sub(prev) < 2500 {
        return;
    }
    LAST_PREWARM_CHECK_MS.store(now, Ordering::Relaxed);

    let b = base();
    let Some(is_jason) = is_ped_jason_locked(b, ped) else {
        return;
    };
    PENDING_PREWARM_IS_JASON.store(is_jason, Ordering::Release);
    PENDING_PREWARM.store(true, Ordering::Release);
}

/// Captures the player's current feet position, heading, and room/character hash while
/// `RVA_NATIVES_LOCK` is held, and queues opening Rockstar's native Safehouse Wardrobe on the
/// next `5b5eeffe` post-unlock boundary.
pub fn queue_open_locked(ped: usize) -> bool {
    let b = base();
    if b == 0 || !is_valid_ptr(ped) {
        return false;
    }
    let Some(mut pos) = entity_world_pos(ped) else {
        log("wardrobe: player ped world position unavailable");
        return false;
    };

    // Match `08d17348:0x7b27cb..0x7b280d`: `feet_z = pos.z - (ped_capsule_height / 2.0)`.
    let capsule_h = if check_bytes(b + RVA_GET_PED_CAPSULE_H, ENTRY_GET_PED_CAPSULE_H) {
        let f: unsafe extern "win64" fn(usize) -> f32 =
            unsafe { core::mem::transmute(b + RVA_GET_PED_CAPSULE_H) };
        let h = unsafe { f(ped) };
        if h.is_finite() && (0.2..=4.0).contains(&h) { h } else { 1.8 }
    } else {
        1.8
    };
    pos.z -= capsule_h * 0.5;

    let heading = if check_bytes(b + RVA_GET_ENTITY_HEADING, ENTRY_GET_ENTITY_HEADING) {
        let f: unsafe extern "win64" fn(usize) -> f32 =
            unsafe { core::mem::transmute(b + RVA_GET_ENTITY_HEADING) };
        let h = unsafe { f(ped) };
        if h.is_finite() { h } else { 0.0 }
    } else {
        0.0
    };

    let room_or_char_hash = if check_bytes(b + RVA_GET_ROOM_OR_CHAR_HASH, ENTRY_GET_ROOM_OR_CHAR_HASH) {
        let f: unsafe extern "win64" fn(u8) -> u32 =
            unsafe { core::mem::transmute(b + RVA_GET_ROOM_OR_CHAR_HASH) };
        unsafe { f(0) }
    } else {
        0
    };

    let is_jason = is_ped_jason_locked(b, ped).unwrap_or(true);

    if let Ok(mut guard) = PENDING_PARAMS.lock() {
        *guard = OpenParams {
            feet_pos: pos,
            heading,
            room_or_char_hash,
            is_jason,
        };
    }
    PENDING_DEADLINE_MS.store(now_ms().saturating_add(2500), Ordering::Release);
    PENDING_OPEN.store(true, Ordering::Release);
    log(&format!(
        "wardrobe: queued native Safehouse Wardrobe open at feet=({:.2},{:.2},{:.2}) hdg={:.1} val18={:#010x} protag={}",
        pos.x,
        pos.y,
        pos.z,
        heading,
        room_or_char_hash,
        if is_jason { "Jason" } else { "Lucia" }
    ));
    true
}

/// Returns `true` while our triggered Safehouse Wardrobe session is opening or active.
/// Automatically resets once Rockstar's `type=0x1bff` controller finishes and clears its flags.
pub fn is_session_active() -> bool {
    if PENDING_OPEN.load(Ordering::Acquire) {
        return true;
    }
    let obj = ACTIVE_WARDROBE_OBJ.load(Ordering::Acquire);
    if !is_valid_ptr(obj) {
        return false;
    }
    let flags = rd::<u32>(obj + RAW_OFF_WARDROBE_FLAGS).unwrap_or(0);
    // Bit 0 (0x1) = start requested, Bit 2 (0x4) = active (`08d17348:0x5ad52` / `0x5aae3`).
    if (flags & 0x5) != 0 {
        SESSION_WAS_SEEN_ACTIVE.store(true, Ordering::Release);
        INACTIVE_SINCE_MS.store(0, Ordering::Release);
        return true;
    }
    let now = now_ms();
    let elapsed = now.saturating_sub(OPEN_SENT_AT_MS.load(Ordering::Acquire));
    if !SESSION_WAS_SEEN_ACTIVE.load(Ordering::Acquire) && elapsed < 1200 {
        return true;
    }
    // Debounce exit for 250 ms so an internal transition between bit 0 and bit 2 never flickers the prompt.
    let since = INACTIVE_SINCE_MS.load(Ordering::Acquire);
    if since == 0 {
        INACTIVE_SINCE_MS.store(now, Ordering::Release);
        return true;
    }
    if now.saturating_sub(since) < 250 {
        return true;
    }
    ACTIVE_WARDROBE_OBJ.store(0, Ordering::Release);
    SESSION_WAS_SEEN_ACTIVE.store(false, Ordering::Release);
    INACTIVE_SINCE_MS.store(0, Ordering::Release);
    log(&format!("wardrobe: native Safehouse Wardrobe session ended (flags={flags:#x})"));
    false
}

/// Reads the current thread's `gs:[0x58]` TLS array pointer.
#[inline]
unsafe fn read_tls_array() -> usize {
    let ptr: usize;
    unsafe {
        core::arch::asm!(
            "mov {0}, gs:[0x58]",
            out(reg) ptr,
            options(nostack, readonly, preserves_flags),
        );
    }
    ptr
}

/// Returns the active `scrVMContext*` if the current thread is executing script `5b5eeffe` (`tid=7`).
fn current_5b5eeffe_vm_ctx() -> Option<usize> {
    let tls_arr = unsafe { read_tls_array() };
    if !is_valid_ptr(tls_arr) {
        return None;
    }
    let idx = TLS_INDEX.load(Ordering::Acquire);
    let candidates: [usize; 2] = if idx != u32::MAX && idx != 0 {
        [idx as usize, 0]
    } else {
        [0, usize::MAX]
    };

    for slot in candidates {
        if slot == usize::MAX {
            continue;
        }
        let Some(tls_block) = rd::<usize>(tls_arr + slot * 8).filter(|&p| is_valid_ptr(p)) else {
            continue;
        };
        let Some(vm_ctx) = rd::<usize>(tls_block + TLS_ACTIVE_VM_CTX_OFF).filter(|&p| is_valid_ptr(p)) else {
            continue;
        };
        let Some(scr_thread) = rd::<usize>(vm_ctx + 0x08).filter(|&p| is_valid_ptr(p)) else {
            continue;
        };
        if rd::<u32>(scr_thread + 0x2B8) == Some(SCRIPT_FREEROAM_MAIN) {
            return Some(vm_ctx);
        }
    }
    None
}

/// Resolves the loaded `scrProgram*` for shared library module `0x08D1_7348` from the current VM frame.
fn find_program_08d17348(vm_ctx: usize) -> Option<usize> {
    let cached = CACHED_PROG_08D17348.load(Ordering::Acquire);
    if is_valid_ptr(cached) && rd::<u32>(cached + 0x10) == Some(MODULE_WARDROBE_LIB) {
        return Some(cached);
    }

    let frame = rd::<usize>(vm_ctx + 0x48).filter(|&p| is_valid_ptr(p))?;
    let cur_prog = rd::<usize>(frame + 0x08).filter(|&p| is_valid_ptr(p))?;
    if rd::<u32>(cur_prog + 0x10) == Some(MODULE_WARDROBE_LIB) {
        CACHED_PROG_08D17348.store(cur_prog, Ordering::Release);
        return Some(cur_prog);
    }

    let mod_count = rd::<u32>(cur_prog + 0x140).unwrap_or(0).min(64) as usize;
    let mod_arr = rd::<usize>(cur_prog + 0x148).filter(|&p| is_valid_ptr(p))?;
    for i in 0..mod_count {
        let Some(mod_prog) = rd::<usize>(mod_arr + i * 0x18).filter(|&p| is_valid_ptr(p)) else {
            continue;
        };
        if rd::<u32>(mod_prog + 0x10) == Some(MODULE_WARDROBE_LIB) {
            CACHED_PROG_08D17348.store(mod_prog, Ordering::Release);
            return Some(mod_prog);
        }
    }
    None
}

/// Safely invokes a RAGE 9 script bytecode function on `vm_ctx` via `scrVM::InvokeScriptFunction` (`0x03DE_1F10`).
///
/// MUST be called on `vm_ctx`'s own script thread with `RVA_NATIVES_LOCK` **NOT** held.
/// Preserves `[vm_ctx + 0x90]` (VM stack pointer, offset by `+0x40` so any in-flight `opcode 0x8b`
/// native return buffer at `orig_sp` is never touched) and `[vm_ctx + 0x10]` (VM state byte).
unsafe fn invoke_script_fn(
    b: usize,
    vm_ctx: usize,
    program: usize,
    code_offset: u32,
    args: &[u64],
    ret_out: &mut [u64],
) -> bool {
    if !check_bytes(b + RVA_VM_INVOKE_FN, ENTRY_VM_INVOKE_FN) {
        log("wardrobe: scrVM::InvokeScriptFunction prologue mismatch");
        return false;
    }
    let Some(orig_sp) = rd::<usize>(vm_ctx + 0x90).filter(|&p| is_valid_ptr(p)) else {
        return false;
    };
    let Some(orig_state) = rd::<u8>(vm_ctx + 0x10) else {
        return false;
    };
    if orig_state != 1 {
        log(&format!("wardrobe: skipping script invoke while vm_ctx state={orig_state} (!= 1)"));
        return false;
    }
    // Match `0x143de1fe5..0x143de1ff3` frame-stack capacity check so `int3` can never fire.
    let (Some(frame), Some(frame_end)) = (
        rd::<usize>(vm_ctx + 0x48).filter(|&p| is_valid_ptr(p)),
        rd::<usize>(vm_ctx + 0x58).filter(|&p| is_valid_ptr(p)),
    ) else {
        return false;
    };
    if frame.saturating_add(0x70) >= frame_end {
        log(&format!("wardrobe: script frame stack nearly full ({frame:#x} / {frame_end:#x})"));
        return false;
    }

    let invoke: unsafe extern "win64" fn(usize, *const ScriptFnDesc, u32, *const u64, *mut u64, u32) =
        unsafe { core::mem::transmute(b + RVA_VM_INVOKE_FN) };
    let desc = ScriptFnDesc {
        code_offset,
        _pad: 0,
        program,
    };

    let post_state;
    unsafe {
        // Reserve 64 bytes above `orig_sp` so an outer `opcode 0x8b` native's return slots at `orig_sp` stay intact.
        ((vm_ctx + 0x90) as *mut usize).write(orig_sp + 0x40);
        ((vm_ctx + 0x10) as *mut u8).write(1);

        invoke(
            vm_ctx,
            &desc,
            args.len() as u32,
            args.as_ptr(),
            ret_out.as_mut_ptr(),
            ret_out.len() as u32,
        );

        post_state = ((vm_ctx + 0x10) as *const u8).read();
        ((vm_ctx + 0x90) as *mut usize).write(orig_sp);
        ((vm_ctx + 0x10) as *mut u8).write(orig_state);
    }
    if post_state != 2 {
        log(&format!(
            "wardrobe: script fn {code_offset:#x} returned with unexpected vm state={post_state} (expected 2)"
        ));
        return false;
    }
    true
}

/// Verifies that `obj` is a valid heap script object in `prog_08d17348` implementing `IFACE_IWARDROBE` (`0x4513`),
/// using the exact `scrClass` layout verified in `0x1453f3510..0x1453f3550`.
fn verify_iwardrobe_object(obj: usize, prog_08d17348: usize) -> bool {
    let Some(cls) = rd::<usize>(obj).filter(|&p| is_valid_ptr(p)) else {
        return false;
    };
    if rd::<usize>(cls + 0x50) != Some(prog_08d17348) {
        return false;
    }
    let iface_count = rd::<u16>(cls + 0x80).unwrap_or(0).min(128) as usize;
    let Some(iface_arr) = rd::<usize>(cls + 0x60).filter(|&p| is_valid_ptr(p)) else {
        return false;
    };
    for i in 0..iface_count {
        if rd::<u32>(iface_arr + i * 8) == Some(IFACE_IWARDROBE) {
            return true;
        }
    }
    false
}

/// Resolves `scrClass*` for `TYPE_CATALOG_LOADER` (`0x0d79`) in `prog_08d17348`,
/// matching `scrVM::Run` opcode `0x97` (`newobj`) @ `0x143de4096..0x143de410b`.
fn find_catalog_loader_class(prog_08d17348: usize) -> Option<usize> {
    let cached = CACHED_CLASS_0D79.load(Ordering::Acquire);
    if is_valid_ptr(cached) && rd::<usize>(cached + 0x50) == Some(prog_08d17348) {
        return Some(cached);
    }

    let mod_count = rd::<u32>(prog_08d17348 + 0x144).unwrap_or(0).min(128) as usize;
    let mod_arr = rd::<usize>(prog_08d17348 + 0x148).filter(|&p| is_valid_ptr(p))?;
    for i in 0..mod_count {
        let entry = mod_arr + i * 0x18;
        let base_id = rd::<u32>(entry + 0x10)?;
        let end_id = rd::<u32>(entry + 0x14)?;
        if base_id <= TYPE_CATALOG_LOADER && TYPE_CATALOG_LOADER < end_id {
            let sub_prog = rd::<usize>(entry).filter(|&p| is_valid_ptr(p))?;
            let classes_arr = rd::<usize>(sub_prog + 0x30).filter(|&p| is_valid_ptr(p))?;
            let local_idx = (TYPE_CATALOG_LOADER - base_id) as usize;
            let cls = classes_arr + local_idx * 0x88;
            if is_valid_ptr(cls)
                && rd::<i32>(cls + 0x6C).unwrap_or(-1) >= 0
                && rd::<usize>(cls + 0x50) == Some(sub_prog)
            {
                CACHED_CLASS_0D79.store(cls, Ordering::Release);
                return Some(cls);
            }
        }
    }
    None
}

/// Checks if `[wardrobe_obj + 0x140 + 8]` already holds a valid `type=0xd79` catalog loader
/// matching the active protagonist's `(protag_inv, cat_hash)`.
fn find_matching_preloaded_catalog(
    wardrobe_obj: usize,
    prog_08d17348: usize,
    protag_inv: usize,
    cat_hash: u32,
) -> Option<usize> {
    let cls_0d79 = find_catalog_loader_class(prog_08d17348)?;
    let cat = rd::<usize>(wardrobe_obj + RAW_OFF_WARDROBE_CATALOG).filter(|&p| is_valid_ptr(p))?;
    if rd::<usize>(cat) != Some(cls_0d79) {
        return None;
    }
    if rd::<usize>(cat + RAW_OFF_CAT_PROTAG_INV) != Some(protag_inv) {
        return None;
    }
    if rd::<u32>(cat + RAW_OFF_CAT_HASH) != Some(cat_hash) {
        return None;
    }
    Some(cat)
}

/// Resolves the live `WorldServices*` and verified `IWardrobe` singleton (`type=0x1bff`).
fn resolve_wardrobe_singleton(b: usize, vm_ctx: usize, prog_08d17348: usize) -> Option<(usize, usize)> {
    let mut ws_ret = [0u64; 1];
    if !unsafe { invoke_script_fn(b, vm_ctx, prog_08d17348, FN_GET_WORLD_SERVICES, &[0u64], &mut ws_ret) } {
        return None;
    }
    let world_services = ws_ret[0] as usize;
    if !is_valid_ptr(world_services) {
        return None;
    }
    let wardrobe_obj =
        rd::<usize>(world_services + RAW_OFF_WORLD_SERVICES_WARDROBE).filter(|&p| is_valid_ptr(p))?;
    if !verify_iwardrobe_object(wardrobe_obj, prog_08d17348) {
        return None;
    }
    Some((world_services, wardrobe_obj))
}

/// Calls `08d17348:0x480894(is_jason)` to resolve the active protagonist's native wardrobe catalog hash.
fn resolve_catalog_hash(b: usize, vm_ctx: usize, prog_08d17348: usize, is_jason: bool) -> Option<u32> {
    let mut hash_ret = [0u64; 1];
    let ok = unsafe {
        invoke_script_fn(
            b,
            vm_ctx,
            prog_08d17348,
            FN_GET_WARDROBE_CATALOG_HASH,
            &[u64::from(is_jason)],
            &mut hash_ret,
        )
    };
    if !ok {
        return None;
    }
    let h = hash_ret[0] as u32;
    (h != 0).then_some(h)
}

/// Pre-streams `IWardrobe::RequestAssets(true)` and pre-loads the active protagonist's `type=0xd79`
/// wardrobe catalog into `[wardrobe_obj + 0x140 + 8]` (GC-rooted, `m_ownsCatalog = 0`) in the
/// background, matching Rockstar's safehouse preloader (`08d17348:0x855125`).
fn run_prewarm_post_unlock(b: usize, vm_ctx: usize, prog_08d17348: usize) {
    let Some((_ws, wardrobe_obj)) = resolve_wardrobe_singleton(b, vm_ctx, prog_08d17348) else {
        return;
    };
    let flags = rd::<u32>(wardrobe_obj + RAW_OFF_WARDROBE_FLAGS).unwrap_or(0);
    if (flags & 0x5) != 0 {
        return;
    }

    // 1. Pre-request wardrobe camera, animations & UI assets (idempotent in `08d17348:0x65ccb5`).
    let mut req_ret = [0u64; 1];
    let _ = unsafe {
        invoke_script_fn(
            b,
            vm_ctx,
            prog_08d17348,
            FN_WARDROBE_REQUEST_ASSETS,
            &[wardrobe_obj as u64, 1u64],
            &mut req_ret,
        )
    };

    // 2. Check if `[wardrobe_obj + 0x140 + 8]` already has a valid `type=0xd79` for this protagonist.
    let is_jason = PENDING_PREWARM_IS_JASON.load(Ordering::Acquire);
    let Some(cat_hash) = resolve_catalog_hash(b, vm_ctx, prog_08d17348, is_jason) else {
        return;
    };
    let Some(protag_inv) = rd::<usize>(wardrobe_obj + RAW_OFF_WARDROBE_PROTAG_INV).filter(|&p| is_valid_ptr(p)) else {
        return;
    };
    let Some(catalog_mgr) = rd::<usize>(wardrobe_obj + RAW_OFF_WARDROBE_CATALOG_MGR).filter(|&p| is_valid_ptr(p)) else {
        return;
    };
    if find_matching_preloaded_catalog(wardrobe_obj, prog_08d17348, protag_inv, cat_hash).is_some() {
        return;
    }

    if !check_bytes(b + RVA_ALLOC_SCRIPT_OBJECT, ENTRY_ALLOC_SCRIPT_OBJECT) {
        log("wardrobe: prewarm skipped (AllocScriptObject prologue mismatch)");
        return;
    }
    let Some(cls_0d79) = find_catalog_loader_class(prog_08d17348) else {
        log("wardrobe: prewarm skipped (type=0xd79 scrClass not found)");
        return;
    };

    // 3. Allocate GC-managed `type=0xd79` directly into `[wardrobe_obj + 0x140 + 8]` via
    //    `AllocScriptObject(0x1407CD470)` — performs both allocation and GC card-table write barrier.
    let alloc_obj: unsafe extern "win64" fn(*mut usize, usize) =
        unsafe { core::mem::transmute(b + RVA_ALLOC_SCRIPT_OBJECT) };
    let slot_ptr = (wardrobe_obj + RAW_OFF_WARDROBE_CATALOG) as *mut usize;
    unsafe {
        alloc_obj(slot_ptr, cls_0d79);
        // Mark `m_ownsCatalog = 0` so `08d17348:0x898af2` (`OnExit`) preserves this cached catalog across opens!
        ((wardrobe_obj + RAW_OFF_WARDROBE_OWNS_CATALOG) as *mut u8).write(0);
    }
    let Some(cat_obj) = rd::<usize>(wardrobe_obj + RAW_OFF_WARDROBE_CATALOG).filter(|&p| is_valid_ptr(p)) else {
        return;
    };

    // 4. Construct `type=0xd79` (`08d17348:0x85f28c`) & kick off background async load (`08d17348:0x85f4ae`).
    let ctor_args: [u64; 7] = [
        cat_obj as u64,
        protag_inv as u64,
        cat_hash as u64,
        catalog_mgr as u64,
        0,
        0,
        0,
    ];
    let mut empty_ret: [u64; 0] = [];
    if !unsafe { invoke_script_fn(b, vm_ctx, prog_08d17348, FN_CATALOG_CTOR, &ctor_args, &mut empty_ret) } {
        unsafe { slot_ptr.write(0) };
        return;
    }
    let mut task_ret = [0u64; 1];
    if !unsafe {
        invoke_script_fn(
            b,
            vm_ctx,
            prog_08d17348,
            FN_CATALOG_LOAD,
            &[cat_obj as u64, 0u64],
            &mut task_ret,
        )
    } {
        unsafe { slot_ptr.write(0) };
        return;
    }
    let cat_flags = rd::<u32>(cat_obj + RAW_OFF_CAT_FLAGS).unwrap_or(0);
    log(&format!(
        "wardrobe: pre-warmed native catalog in background for {} (cat={cat_obj:#x}, hash={cat_hash:#010x}, flags={cat_flags:#x}, task={:#x})",
        if is_jason { "Jason" } else { "Lucia" },
        task_ret[0]
    ));
}

/// Packs `Anchor48` (`0x30` bytes = 6 × `u64` stack slots) matching `08d17348:0x7b286b..0x7b28ae`.
fn pack_anchor48(p: &OpenParams) -> [u64; 6] {
    let mut raw = [0u8; 48];
    raw[0x00..0x04].copy_from_slice(&p.feet_pos.x.to_le_bytes());
    raw[0x04..0x08].copy_from_slice(&p.feet_pos.y.to_le_bytes());
    raw[0x08..0x0C].copy_from_slice(&p.feet_pos.z.to_le_bytes());
    raw[0x0C..0x10].copy_from_slice(&0.0f32.to_le_bytes());
    raw[0x10..0x14].copy_from_slice(&p.heading.to_le_bytes());
    // `const.2 | (1 << 6)` = `0x42` (`08d17348:0x7b283b..0x7b2848`); `0x167c57` also ORs `(1 << 7)`.
    raw[0x14..0x18].copy_from_slice(&0x0000_0042u32.to_le_bytes());
    raw[0x18..0x1C].copy_from_slice(&p.room_or_char_hash.to_le_bytes());
    // `+0x1C..+0x2F` stay `0` (verified in `08d17348:0x76e57f` & `0x76e736`: uses default wardrobe camera preset `0x9681ded9`).

    let mut slots = [0u64; 6];
    for i in 0..6 {
        slots[i] = u64::from_le_bytes(raw[i * 8..(i + 1) * 8].try_into().unwrap());
    }
    slots
}

/// Called right **after** `orig_unlock(RVA_NATIVES_LOCK)` releases the natives lock.
/// When the current thread is `5b5eeffe`, handles pending background pre-warm OR invokes Rockstar's
/// real Safehouse Wardrobe controller (`IWardrobe::RequestAssets` + `IWardrobe::Open`).
pub fn try_dispatch_post_unlock() {
    let want_open = PENDING_OPEN.load(Ordering::Acquire);
    let want_prewarm = PENDING_PREWARM.load(Ordering::Acquire);
    if !want_open && !want_prewarm {
        return;
    }
    if want_open && now_ms() > PENDING_DEADLINE_MS.load(Ordering::Acquire) {
        PENDING_OPEN.store(false, Ordering::Release);
        log("wardrobe: timed out waiting for 5b5eeffe script thread");
        return;
    }

    let Some(vm_ctx) = current_5b5eeffe_vm_ctx() else {
        return;
    };
    let b = base();
    if b == 0 {
        return;
    }
    let Some(prog_08d17348) = find_program_08d17348(vm_ctx) else {
        return;
    };

    // Prioritize open over pre-warm.
    if !want_open {
        if PENDING_PREWARM
            .compare_exchange(true, false, Ordering::AcqRel, Ordering::Acquire)
            .is_ok()
        {
            run_prewarm_post_unlock(b, vm_ctx, prog_08d17348);
        }
        return;
    }

    // Consume pending open once we're actually on `5b5eeffe` with `prog_08d17348` resolved.
    if PENDING_OPEN
        .compare_exchange(true, false, Ordering::AcqRel, Ordering::Acquire)
        .is_err()
    {
        return;
    }
    PENDING_PREWARM.store(false, Ordering::Release);

    let params = PENDING_PARAMS.lock().map(|g| *g).unwrap_or_default();

    // 1. Resolve `WorldServices*` and `[WorldServices + 0x80 + 8]` = live `IWardrobe` singleton (`type=0x1bff`).
    let Some((world_services, wardrobe_obj)) = resolve_wardrobe_singleton(b, vm_ctx, prog_08d17348) else {
        log("wardrobe: failed to resolve verified IWardrobe singleton");
        return;
    };
    let flags_before = rd::<u32>(wardrobe_obj + RAW_OFF_WARDROBE_FLAGS).unwrap_or(0);
    if (flags_before & 0x5) != 0 {
        log(&format!(
            "wardrobe: Safehouse Wardrobe singleton {wardrobe_obj:#x} already active (flags={flags_before:#x})"
        ));
        ACTIVE_WARDROBE_OBJ.store(wardrobe_obj, Ordering::Release);
        return;
    }

    // 2. Call `08d17348:0x65ccb5(wardrobe_obj, 1)` (`IWardrobe::RequestAssets(true)`).
    let mut req_ret = [0u64; 1];
    let ok_req = unsafe {
        invoke_script_fn(
            b,
            vm_ctx,
            prog_08d17348,
            FN_WARDROBE_REQUEST_ASSETS,
            &[wardrobe_obj as u64, 1u64],
            &mut req_ret,
        )
    };
    if !ok_req {
        return;
    }

    // 3. Reuse our pre-loaded `type=0xd79` catalog if it matches the active protagonist (instant open!),
    //    otherwise pass `0` so `08d17348:0x8986b6` builds it on demand as fallback.
    let preloaded_cat = (|| {
        let protag_inv = rd::<usize>(wardrobe_obj + RAW_OFF_WARDROBE_PROTAG_INV).filter(|&p| is_valid_ptr(p))?;
        let cat_hash = resolve_catalog_hash(b, vm_ctx, prog_08d17348, params.is_jason)?;
        find_matching_preloaded_catalog(wardrobe_obj, prog_08d17348, protag_inv, cat_hash)
    })()
    .unwrap_or(0);
    let cat_flags = if preloaded_cat != 0 {
        rd::<u32>(preloaded_cat + RAW_OFF_CAT_FLAGS).unwrap_or(0)
    } else {
        0
    };

    // 4. Call `08d17348:0x167c57(wardrobe_obj, 2, Anchor48, preloaded_cat)` (`IWardrobe::Open`).
    let anchor = pack_anchor48(&params);
    let open_args: [u64; 9] = [
        wardrobe_obj as u64,
        2u64, // Safehouse Wardrobe mode (`08d17348:0x7b28b1: const.2`), current player (`bit 0 = 0`)
        anchor[0],
        anchor[1],
        anchor[2],
        anchor[3],
        anchor[4],
        anchor[5],
        preloaded_cat as u64,
    ];
    let mut open_ret = [0u64; 1];
    let ok_open = unsafe {
        invoke_script_fn(
            b,
            vm_ctx,
            prog_08d17348,
            FN_WARDROBE_OPEN,
            &open_args,
            &mut open_ret,
        )
    };
    if !ok_open {
        return;
    }

    let flags_after = rd::<u32>(wardrobe_obj + RAW_OFF_WARDROBE_FLAGS).unwrap_or(0);
    ACTIVE_WARDROBE_OBJ.store(wardrobe_obj, Ordering::Release);
    SESSION_WAS_SEEN_ACTIVE.store((flags_after & 0x5) != 0, Ordering::Release);
    OPEN_SENT_AT_MS.store(now_ms(), Ordering::Release);
    INACTIVE_SINCE_MS.store(0, Ordering::Release);
    log(&format!(
        "wardrobe: launched NATIVE Safehouse Wardrobe! prog={prog_08d17348:#x} ws={world_services:#x} obj={wardrobe_obj:#x} req_ret={} preloaded_cat={preloaded_cat:#x} (cat_flags={cat_flags:#x}) task={:#x} flags={flags_before:#x}->{flags_after:#x}",
        req_ret[0], open_ret[0]
    ));
}
