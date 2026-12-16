//! native in-game Weapon Wheel & HUD Chainsaw Icon Injection via Scaleform `RawImage`.
//!
//! Disassembly-verified against `game_scarlett_master.exe` (build 1.0.2.1, ImageBase `0x140000000`):
//! - `g_ItemDefDb` (`base + 0x0ABB_75A0`) owns a sorted `atBinaryMap<u32 item_hash, CItemUiMetadata>`
//!   at `db + 0x110` (`u16 count` at `db + 0x118`, entry stride `0x30`, metadata at `entry + 0x08`).
//! - `CItemUiMetadata + 0x18` (`entry + 0x20`) holds `atArray<CItemUiIconEntry> Textures`
//!   (`u16 count` at `entry + 0x28`, stride `0x18`: `+0x00` primary `u64 TiledTextureId`,
//!   `+0x08` secondary `u64 TiledTextureId`).
//! - Patching the active Chainsaw weapon spec's `CItemUiIconEntry` IDs in-place to our unique
//!   sentinel ID (`CHAINSAW_ICON_ID`) while saving the originals gives instant live ON/OFF &
//!   slot switching with zero Scaleform cache stale state and covers BOTH the Weapon Wheel and HUD!
//! - `FindTiledTexture` (`0x04F6_6960`) serves `CHAINSAW_ICON_ID` from its own 1-record tile store
//!   (`tile_store.rs`, copying format/page/file from `TEMPLATE_ICON_ID`) so script validation
//!   (`0x1444F7000`), `UIImage` sizing (`0x1415BE960`), and streaming-node eviction (`0x145074370` ->
//!   `0x1450E2130`) all key on `CHAINSAW_ICON_ID` cleanly without borrowing a stock icon's slot.
//! - `LoadTiledTextureImage` (`0x0403_7A10`) intercepts `CHAINSAW_ICON_ID` and returns a native
//!   `256x256` premultiplied RGBA8 `Scaleform::Render::RawImage` via `RawImage::Create` (`0x0455_94F0`).

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};

use crate::rva::{RVA_ITEM_DEF_DB_PTR, rd};
use crate::sdk::{self, is_valid_ptr};

pub const ICON_SIZE: u32 = 256;

/// Unique sentinel `u64` `TiledTextureId` for the Chainsaw Weapon Wheel & HUD icon.
pub const CHAINSAW_ICON_ID: u64 = 0xC4A1_5A00_0000_0001;

/// Fallback stock `256x256` BC7 Weapon Wheel melee icon ID verified in `ttdb_ui.ttpf` (`idx=460`).
/// Only used if a slot's `CItemUiIconEntry` somehow had a 0 original ID.
const FALLBACK_TEMPLATE_ICON_ID: u64 = 0x0C11_7225_2AB5_9C12;

/// Pre-baked `256x256` premultiplied RGBA8 bitmap generated from `assets/chainsaw_icon.png` (`262,144` bytes).
const CHAINSAW_ICON_RGBA: &[u8] = include_bytes!("../assets/chainsaw_icon_256.rgba");

// Verified RVAs (build 1.0.2.1).
const RVA_FIND_TILED_TEX: usize = 0x04F6_6960;
/// 5 bytes, 0 RIP-rel: `push rsi; sub rsp, 0x20` (stops strictly BEFORE `+0x05: mov rax, gs:[0x58]`,
/// which LARP rewrites during TLS patching!).
const ENTRY_FIND_TILED_TEX: &[u8] = &[0x56, 0x48, 0x83, 0xEC, 0x20];

const RVA_LOAD_TILED_IMAGE: usize = 0x0403_7A10;
/// 15 bytes, 0 RIP-rel: `push r14; push rsi; push rdi; push rbx; sub rsp, 0x58; mov rdi, rcx; mov rcx, r8`
const ENTRY_LOAD_TILED_IMAGE: &[u8] = &[
    0x41, 0x56, 0x56, 0x57, 0x53, 0x48, 0x83, 0xEC, 0x58, 0x48, 0x89, 0xCF, 0x4C, 0x89, 0xC1,
];

const RVA_RAW_IMAGE_CREATE: usize = 0x0455_94F0;
/// 16 bytes: `push r15; push r14; push r13; push r12; push rsi; push rdi; push rbp; push rbx; sub rsp, 0x48`
const ENTRY_RAW_IMAGE_CREATE: &[u8] = &[
    0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53, 0x48, 0x83, 0xEC, 0x48,
];

/// Scaleform 4.x `Image_R8G8B8A8` format enum (`1` = 4 bytes/pixel premultiplied RGBA8).
const SF_IMAGE_R8G8B8A8: u32 = 1;

static BASE: AtomicUsize = AtomicUsize::new(0);
static ORIG_FIND_TILED_TEX: AtomicUsize = AtomicUsize::new(0);
static ORIG_LOAD_TILED_IMAGE: AtomicUsize = AtomicUsize::new(0);
static HOOKS_INSTALLED: AtomicBool = AtomicBool::new(false);
static HAVE_RAW_IMAGE_CREATE: AtomicBool = AtomicBool::new(false);
static TEMPLATE_ICON_ID: AtomicU64 = AtomicU64::new(FALLBACK_TEMPLATE_ICON_ID);
static SERVED_LOG_COUNT: AtomicUsize = AtomicUsize::new(0);

#[derive(Clone, Copy)]
struct PatchedIconSlot {
    entry_addr: usize,
    orig_primary: u64,
    orig_secondary: u64,
}

static PATCHED_SLOTS: Mutex<Vec<PatchedIconSlot>> = Mutex::new(Vec::new());

/// Installs the 2 Scaleform tiled-texture hooks (`FindTiledTexture` & `LoadTiledTextureImage`).
/// Delegates original-byte verification directly to `sdk::detour` so multiple plugins can chain cleanly.
pub fn install(base: usize) -> bool {
    BASE.store(base, Ordering::Release);

    if CHAINSAW_ICON_RGBA.len() != (ICON_SIZE as usize) * (ICON_SIZE as usize) * 4 {
        tracing::warn!(
            "chainsaw[icon]: embedded RGBA size mismatch ({} != {})",
            CHAINSAW_ICON_RGBA.len(),
            (ICON_SIZE as usize) * (ICON_SIZE as usize) * 4
        );
        return false;
    }

    let raw_ok = unsafe {
        std::slice::from_raw_parts(
            (base + RVA_RAW_IMAGE_CREATE) as *const u8,
            ENTRY_RAW_IMAGE_CREATE.len(),
        ) == ENTRY_RAW_IMAGE_CREATE
    };
    HAVE_RAW_IMAGE_CREATE.store(raw_ok, Ordering::Release);
    if !raw_ok {
        tracing::warn!("chainsaw[icon]: RawImage::Create prologue mismatch; custom wheel icon disabled");
        return false;
    }

    let ok_find = match sdk::install_or_chain(
        base + RVA_FIND_TILED_TEX,
        ENTRY_FIND_TILED_TEX,
        hook_find_tiled_tex as *const () as usize,
        &ORIG_FIND_TILED_TEX,
    ) {
        Ok(chained) => {
            if chained {
                tracing::info!("chainsaw[icon]: FindTiledTexture chained onto existing detour");
            }
            true
        }
        Err(e) => {
            tracing::warn!("chainsaw[icon]: FindTiledTexture hook failed: {e}");
            false
        }
    };

    let ok_load = match sdk::install_or_chain(
        base + RVA_LOAD_TILED_IMAGE,
        ENTRY_LOAD_TILED_IMAGE,
        hook_load_tiled_image as *const () as usize,
        &ORIG_LOAD_TILED_IMAGE,
    ) {
        Ok(chained) => {
            if chained {
                tracing::info!("chainsaw[icon]: LoadTiledTextureImage chained onto existing detour");
            }
            true
        }
        Err(e) => {
            tracing::warn!("chainsaw[icon]: LoadTiledTextureImage hook failed: {e}");
            false
        }
    };

    if !ok_find || !ok_load {
        tracing::warn!(
            "chainsaw[icon]: Scaleform icon hooks incomplete (find={ok_find}, load={ok_load})"
        );
        return false;
    }

    if !crate::tile_store::install(base) {
        tracing::warn!("chainsaw[icon]: tile store destructor hook missing; custom wheel icon disabled");
        return false;
    }

    HOOKS_INSTALLED.store(true, Ordering::Release);
    tracing::info!(
        "chainsaw[icon]: 2/2 native Scaleform 256x256 RawImage hooks + dedicated tile store placed (sentinel=0x{CHAINSAW_ICON_ID:016X})"
    );
    true
}

/// Binary-searches `g_ItemDefDb + 0x110` (`atBinaryMap<u32 item_hash, CItemUiMetadata>`, stride `0x30`)
/// and returns the entry address (`entry + 0x00 = u32 key`, `entry + 0x20 = Textures*`, `entry + 0x28 = u16 count`).
fn find_item_ui_metadata_entry(db: usize, target_hash: u32) -> Option<usize> {
    if !is_valid_ptr(db) || target_hash == 0 {
        return None;
    }
    let arr = rd::<usize>(db + 0x110)?;
    let count = rd::<u16>(db + 0x118)? as usize;
    if !is_valid_ptr(arr) || count == 0 || count > 65_535 {
        return None;
    }

    let mut lo = 0usize;
    let mut hi = count;
    while lo < hi {
        let mid = lo + (hi - lo) / 2;
        let entry = arr + mid * 0x30;
        let key = rd::<u32>(entry)?;
        if key < target_hash {
            lo = mid + 1;
        } else if key > target_hash {
            hi = mid;
        } else {
            return Some(entry);
        }
    }
    None
}

/// Restores any previously patched `CItemUiIconEntry` pointers back to their original stock texture IDs.
pub fn restore_all_icons() {
    let Ok(mut patched) = PATCHED_SLOTS.lock() else { return };
    for slot in patched.drain(..) {
        if is_valid_ptr(slot.entry_addr) {
            unsafe {
                std::ptr::write_unaligned(slot.entry_addr as *mut u64, slot.orig_primary);
                std::ptr::write_unaligned((slot.entry_addr + 0x08) as *mut u64, slot.orig_secondary);
            }
        }
    }
}

/// Synchronizes `g_ItemDefDb + 0x110` so the active Chainsaw `WEAPONSPEC_*` hash(es) point to
/// `CHAINSAW_ICON_ID` when enabled (and immediately restore stock icons when disabled or switched).
/// Returns `true` if `g_ItemDefDb` was ready and at least one `CItemUiIconEntry` was patched (or
/// if `enabled == false` and restore succeeded).
pub fn sync_weapon_icon(enabled: bool, candidate_hashes: &[u32]) -> bool {
    restore_all_icons();
    if !enabled {
        return true;
    }
    if !HOOKS_INSTALLED.load(Ordering::Acquire) {
        return false;
    }
    let base = BASE.load(Ordering::Acquire);
    if base == 0 {
        return false;
    }
    let Some(db) = rd::<usize>(base + RVA_ITEM_DEF_DB_PTR).filter(|&p| is_valid_ptr(p)) else {
        return false;
    };
    let count = rd::<u16>(db + 0x118).unwrap_or(0);
    if count == 0 {
        return false;
    }

    let Ok(mut patched) = PATCHED_SLOTS.lock() else { return false };
    let mut patched_any = false;

    for &item_hash in candidate_hashes {
        if item_hash == 0 {
            continue;
        }
        let Some(entry) = find_item_ui_metadata_entry(db, item_hash) else {
            continue;
        };
        let Some(tex_ptr) = rd::<usize>(entry + 0x20).filter(|&p| is_valid_ptr(p)) else {
            continue;
        };
        let tex_cnt = rd::<u16>(entry + 0x28).unwrap_or(0) as usize;
        if tex_cnt == 0 || tex_cnt > 64 {
            continue;
        }

        for i in 0..tex_cnt {
            let e = tex_ptr + i * 0x18;
            if !is_valid_ptr(e) {
                continue;
            }
            let Some(orig_primary) = rd::<u64>(e) else { continue };
            let Some(orig_secondary) = rd::<u64>(e + 0x08) else { continue };
            if orig_primary == 0 && orig_secondary == 0 {
                continue;
            }
            if orig_primary == CHAINSAW_ICON_ID {
                patched_any = true;
                continue;
            }

            // Capture the real stock `256x256` Weapon Wheel icon ID as template for FindTiledTexture
            if orig_primary != 0 {
                TEMPLATE_ICON_ID.store(orig_primary, Ordering::Release);
            } else if orig_secondary != 0 {
                TEMPLATE_ICON_ID.store(orig_secondary, Ordering::Release);
            }

            patched.push(PatchedIconSlot {
                entry_addr: e,
                orig_primary,
                orig_secondary,
            });
            unsafe {
                if orig_primary != 0 {
                    std::ptr::write_unaligned(e as *mut u64, CHAINSAW_ICON_ID);
                }
                if orig_secondary != 0 {
                    std::ptr::write_unaligned((e + 0x08) as *mut u64, CHAINSAW_ICON_ID);
                }
            }
            patched_any = true;
            tracing::info!(
                "chainsaw[icon]: bound custom 256x256 icon to item=0x{item_hash:08X} tex[{i}/{tex_cnt}] (orig=0x{orig_primary:016X}/0x{orig_secondary:016X} -> 0x{CHAINSAW_ICON_ID:016X})"
            );
        }
    }

    if !patched_any {
        tracing::warn!(
            "chainsaw[icon]: no g_ItemDefDb+0x110 UI metadata hit for hashes={candidate_hashes:X?} (db_count={count})"
        );
    }
    patched_any
}

unsafe extern "win64" fn hook_find_tiled_tex(tiled_id: u64) -> usize {
    type Orig = unsafe extern "win64" fn(u64) -> usize;
    let orig: Orig = unsafe { std::mem::transmute(ORIG_FIND_TILED_TEX.load(Ordering::Acquire)) };
    if tiled_id != CHAINSAW_ICON_ID {
        return unsafe { orig(tiled_id) };
    }
    // Never hand out a stock weapon record directly: `0x145074370` erases streaming nodes using
    // `store.ids[slot]`, so sharing a stock record leaves `CHAINSAW_ICON_ID` dangling in the
    // streaming SwissTable after eviction and corrupts queue 0 (`0x143E439B4`). Instead, copy the
    // stock template's format/page/file into our own 1-record tile store (`tile_store.rs`).
    let tpl = TEMPLATE_ICON_ID.load(Ordering::Acquire);
    let tpl_id = if tpl != 0 { tpl } else { FALLBACK_TEMPLATE_ICON_ID };
    let template = unsafe { orig(tpl_id) };
    crate::tile_store::record_for(CHAINSAW_ICON_ID, template)
}

unsafe fn create_scaleform_raw_image(tex_mgr: usize, rgba: &[u8]) -> usize {
    let base = BASE.load(Ordering::Acquire);
    if base == 0 || !HAVE_RAW_IMAGE_CREATE.load(Ordering::Acquire) {
        return 0;
    }
    type RawImageCreate = unsafe extern "win64" fn(
        format: u32,
        mip_levels: u32,
        size: *const [u32; 2],
        use_flags: u32,
        pheap: usize,
        pupdate_sync: usize,
    ) -> usize;

    let create: RawImageCreate = unsafe { std::mem::transmute(base + RVA_RAW_IMAGE_CREATE) };
    let size = [ICON_SIZE, ICON_SIZE];
    // `use_flags = 0` (standard static UI bitmap), `pheap = 0` (Scaleform GlobalHeap).
    let raw_img = unsafe { create(SF_IMAGE_R8G8B8A8, 1, &size, 0, 0, tex_mgr) };
    if !is_valid_ptr(raw_img) {
        return 0;
    }

    // Verified layout from `0x144559669..0x144559684`:
    //   `pPlanes = *(usize*)(raw_img + 0x38)`
    //   `pPlanes[0]`: +0x00 u32 width, +0x04 u32 height, +0x08 usize pitch, +0x10 usize data_size, +0x18 *mut u8 pData
    let Some(planes) = rd::<usize>(raw_img + 0x38).filter(|&p| is_valid_ptr(p)) else {
        return 0;
    };
    let w = rd::<u32>(planes).unwrap_or(0);
    let h = rd::<u32>(planes + 4).unwrap_or(0);
    let pitch = rd::<usize>(planes + 8).unwrap_or(0);
    let data_size = rd::<usize>(planes + 0x10).unwrap_or(0);
    let dst_ptr = rd::<usize>(planes + 0x18).unwrap_or(0);

    let row_bytes = (ICON_SIZE as usize) * 4;
    if w != ICON_SIZE
        || h != ICON_SIZE
        || pitch < row_bytes
        || data_size < pitch * (ICON_SIZE as usize)
        || !is_valid_ptr(dst_ptr)
    {
        tracing::warn!(
            "chainsaw[icon]: unexpected RawImage plane (w={w}, h={h}, pitch={pitch}, sz={data_size}, ptr={dst_ptr:#x})"
        );
        return 0;
    }

    for y in 0..(ICON_SIZE as usize) {
        let src = unsafe { rgba.as_ptr().add(y * row_bytes) };
        let dst = (dst_ptr + y * pitch) as *mut u8;
        unsafe { std::ptr::copy_nonoverlapping(src, dst, row_bytes) };
    }
    raw_img
}

unsafe extern "win64" fn hook_load_tiled_image(
    image_creator: usize,
    info: usize,
    tiled_id: u64,
    rect: *const [f32; 4],
) -> usize {
    if tiled_id == CHAINSAW_ICON_ID && is_valid_ptr(image_creator) {
        let tex_mgr = rd::<usize>(image_creator + 0x18).unwrap_or(0);
        if is_valid_ptr(tex_mgr) {
            let img = unsafe { create_scaleform_raw_image(tex_mgr, CHAINSAW_ICON_RGBA) };
            if img != 0 {
                if SERVED_LOG_COUNT.fetch_add(1, Ordering::Relaxed) < 10 {
                    tracing::info!(
                        "chainsaw[icon]: served native 256x256 Chainsaw Scaleform RawImage ({img:#x})"
                    );
                }
                return img;
            }
        }
        // Fallback cleanly to stock template icon if RawImage creation ever fails
        let tpl = TEMPLATE_ICON_ID.load(Ordering::Acquire);
        if tpl != 0 {
            type Orig = unsafe extern "win64" fn(usize, usize, u64, *const [f32; 4]) -> usize;
            let orig: Orig =
                unsafe { std::mem::transmute(ORIG_LOAD_TILED_IMAGE.load(Ordering::Acquire)) };
            return unsafe { orig(image_creator, info, tpl, rect) };
        }
    }

    type Orig = unsafe extern "win64" fn(usize, usize, u64, *const [f32; 4]) -> usize;
    let orig: Orig = unsafe { std::mem::transmute(ORIG_LOAD_TILED_IMAGE.load(Ordering::Acquire)) };
    unsafe { orig(image_creator, info, tiled_id, rect) }
}
