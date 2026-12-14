//! Dedicated tiled-texture store for the Chainsaw Weapon Wheel & HUD icon (build 1.0.2.1).
//!
//! Why a dedicated store is mandatory:
//! - When the UI requests a tiled texture by `u64` ID (`0x143E42300`), the engine allocates a
//!   streaming node from pool `[0x1498D26A0]`, inserts `(tiled_id -> node)` into its SwissTable
//!   (`0x1498D26C8`), and packs `(store_idx + 1, slot_idx)` into `node + 4` (`0x14513FF10`).
//! - When that node is later evicted and freed (`0x145074180` -> `0x145074370`), the engine does
//!   NOT store `tiled_id` on the node: it recovers the SwissTable key via `0x1450E2130(record)`
//!   which reads `store.ids[(record - store.records) / 8]`.
//! - Borrowing a stock icon's record directly from `FindTiledTexture` made `0x145074370` erase the
//!   stock ID instead of `CHAINSAW_ICON_ID`, leaving `(CHAINSAW_ICON_ID -> freed_node)` dangling in
//!   the SwissTable while the node returned to the pool free list and got reused by unrelated
//!   textures — corrupting streaming queue `0` (`0x1498D26A8`) and crashing at `0x143E439B4`
//!   (`read 0x4`).
//!
//! Registering our own 1-record store with `store.ids[0] = CHAINSAW_ICON_ID` (copying the stock
//! template record's format descriptor, page index, and file handle — while guarding
//! `RVA_DESTROY_STORE` so unload never closes the borrowed stock file handle) satisfies the engine's
//! invariant completely.

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use crate::sdk::{self, is_valid_ptr, safe_read, safe_read_bytes};

const RVA_STORE_COUNT: usize = 0x0929_CF18;
const RVA_STORE_TABLE: usize = 0x0929_CF20;
/// Indexed by `store_idx + 1`.
const RVA_STORE_RECORDS: usize = 0x098D_4B40;
const RVA_STORE_LOCK: usize = 0x001B_2B80;
const RVA_STORE_UNLOCK: usize = 0x001B_2B90;
const RVA_GAME_ALLOC: usize = 0x04F9_7130;
const RVA_DESTROY_STORE: usize = 0x03BD_DC10;
/// `push rsi; sub rsp, 0x20` then `mov rdx, [rcx + 8]`.
const ENTRY_DESTROY_STORE: &[u8] = &[0x56, 0x48, 0x83, 0xEC, 0x20];
const ENTRY_DESTROY_STORE_NEXT: &[u8] = &[0x48, 0x8B, 0x51, 0x08];
const MAX_STORES: u32 = 0xFF;
const STORE_SIZE: usize = 0x38;
const OUR_NAME_HASH: u32 = 0xC4A1_5A01;

static BASE: AtomicUsize = AtomicUsize::new(0);
static ORIG_DESTROY_STORE: AtomicUsize = AtomicUsize::new(0);
/// Our registered store (`0` = not registered).
static STORE: AtomicUsize = AtomicUsize::new(0);
static REG_LOCK: Mutex<()> = Mutex::new(());
static HOOKED: AtomicBool = AtomicBool::new(false);

/// Hooks the store destructor (chaining cleanly with `custom_radio.dll` in any load order) so an
/// unload of our store never closes the template store's file handle. Call once.
pub fn install(base: usize) -> bool {
    BASE.store(base, Ordering::Release);
    let at = base + RVA_DESTROY_STORE;
    let mut next_bytes = [0u8; 4];
    if !safe_read_bytes(at + 5, &mut next_bytes) || next_bytes != ENTRY_DESTROY_STORE_NEXT {
        tracing::warn!("chainsaw[tile_store]: destructor post-prologue bytes differ");
        HOOKED.store(false, Ordering::Release);
        return false;
    }

    let ok = match sdk::install_or_chain(
        at,
        ENTRY_DESTROY_STORE,
        hook_destroy_store as *const () as usize,
        &ORIG_DESTROY_STORE,
    ) {
        Ok(chained) => {
            if chained {
                tracing::info!(
                    "chainsaw[tile_store]: destructor hook chained onto existing detour"
                );
            }
            true
        }
        Err(e) => {
            tracing::warn!("chainsaw[tile_store]: destructor hook failed: {e}");
            false
        }
    };
    HOOKED.store(ok, Ordering::Release);
    tracing::info!("chainsaw[tile_store]: destructor hook placed = {ok}");
    ok
}

unsafe extern "win64" fn hook_destroy_store(store: usize) {
    if store != 0 && STORE.compare_exchange(store, 0, Ordering::AcqRel, Ordering::Acquire).is_ok() {
        // The file handle belongs to the template store: never close it when ours unloads.
        unsafe { ((store + 8) as *mut u64).write_volatile(u64::MAX) };
        tracing::info!("chainsaw[tile_store]: our store {store:#x} unloaded with the title's");
    }
    let orig_addr = ORIG_DESTROY_STORE.load(Ordering::Acquire);
    if orig_addr != 0 {
        type Orig = unsafe extern "win64" fn(usize);
        let orig: Orig = unsafe { std::mem::transmute(orig_addr) };
        unsafe { orig(store) };
    }
}

fn store_at(base: usize, i: u32) -> usize {
    safe_read::<usize>(base + RVA_STORE_TABLE + i as usize * 8).unwrap_or(0)
}

fn still_registered(base: usize, store: usize) -> bool {
    let n = safe_read::<u32>(base + RVA_STORE_COUNT).unwrap_or(0).min(MAX_STORES);
    (0..n).rev().any(|i| store_at(base, i) == store)
}

/// Returns our dedicated record pointer for `icon_id`, registering our 1-record tile store first
/// if needed (`template` = a stock 256x256 icon record returned by the title's `FindTiledTexture`).
/// Must run on a title thread (game heap + store lock use its TLS).
pub fn record_for(icon_id: u64, template: usize) -> usize {
    let base = BASE.load(Ordering::Acquire);
    if base == 0 || !HOOKED.load(Ordering::Acquire) || !is_valid_ptr(template) {
        return 0;
    }
    let mut store = STORE.load(Ordering::Acquire);
    if store == 0 || !still_registered(base, store) {
        let _guard = REG_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        store = STORE.load(Ordering::Acquire);
        if store == 0 || !still_registered(base, store) {
            STORE.store(0, Ordering::Release);
            store = unsafe { register(base, icon_id, template) };
            if store == 0 {
                return 0;
            }
        }
    }
    safe_read::<usize>(store).filter(|&p| is_valid_ptr(p)).unwrap_or(0)
}

unsafe fn register(base: usize, icon_id: u64, template: usize) -> usize {
    type Alloc = unsafe extern "win64" fn(usize) -> usize;
    type Lock = unsafe extern "win64" fn();
    let alloc: Alloc = unsafe { std::mem::transmute(base + RVA_GAME_ALLOC) };
    let lock: Lock = unsafe { std::mem::transmute(base + RVA_STORE_LOCK) };
    let unlock: Lock = unsafe { std::mem::transmute(base + RVA_STORE_UNLOCK) };

    let Some(t_rec) = safe_read::<u64>(template) else {
        return 0;
    };
    let t_idx = ((t_rec >> 32) & 0xFF) as u32;
    let t_store = store_at(base, t_idx);
    if !is_valid_ptr(t_store) {
        tracing::warn!("chainsaw[tile_store]: template store #{t_idx} pointer invalid ({t_store:#x})");
        return 0;
    }
    let (Some(t_recs), Some(t_file), Some(t_pages)) = (
        safe_read::<usize>(t_store).filter(|&p| is_valid_ptr(p)),
        safe_read::<u64>(t_store + 8),
        safe_read::<usize>(t_store + 0x18).filter(|&p| is_valid_ptr(p)),
    ) else {
        tracing::warn!("chainsaw[tile_store]: template record {template:#x} has unreadable store #{t_idx}");
        return 0;
    };
    if template < t_recs || (template - t_recs) % 8 != 0 {
        tracing::warn!("chainsaw[tile_store]: template record {template:#x} misaligned vs recs {t_recs:#x}");
        return 0;
    }
    let t_slot = (template - t_recs) / 8;
    let page = safe_read::<u64>(t_pages + (t_slot / 3) * 8)
        .map_or(0, |w| (w >> ((t_slot % 3) * 21)) & 0x1F_FFFF);

    let store = unsafe { alloc(STORE_SIZE) };
    let recs = unsafe { alloc(8) };
    let id_arr = unsafe { alloc(8) };
    let pages = unsafe { alloc(8) };
    if !is_valid_ptr(store) || !is_valid_ptr(recs) || !is_valid_ptr(id_arr) || !is_valid_ptr(pages) {
        tracing::warn!("chainsaw[tile_store]: game heap allocation failed");
        return 0;
    }
    unsafe {
        std::ptr::write_bytes(store as *mut u8, 0, STORE_SIZE);
    }

    unsafe { lock() };
    let count = safe_read::<u32>(base + RVA_STORE_COUNT).unwrap_or(MAX_STORES);
    if count >= MAX_STORES {
        unsafe { unlock() };
        tracing::warn!("chainsaw[tile_store]: title store table full ({count})");
        return 0;
    }

    // Copy format descriptor + flags from template, assign our store index, clear texture slot word (bits 48..63 = 0).
    let rec = (t_rec & 0x0000_FF00_FFFF_FFFF) | ((count as u64) << 32);
    unsafe {
        (recs as *mut u64).write(rec);
        (id_arr as *mut u64).write(icon_id);
        (pages as *mut u64).write(page);

        (store as *mut usize).write(recs);
        ((store + 8) as *mut u64).write(t_file);
        ((store + 0x10) as *mut usize).write(id_arr);
        ((store + 0x18) as *mut usize).write(pages);
        ((store + 0x20) as *mut u32).write(1);
        ((store + 0x24) as *mut u32).write(OUR_NAME_HASH);
        ((store + 0x30) as *mut u8).write(1);

        ((base + RVA_STORE_RECORDS + (count as usize + 1) * 8) as *mut usize).write(recs);
        ((base + RVA_STORE_TABLE + count as usize * 8) as *mut usize).write(store);
        std::sync::atomic::fence(Ordering::Release);
        ((base + RVA_STORE_COUNT) as *mut u32).write_volatile(count + 1);
        unlock();
    }
    STORE.store(store, Ordering::Release);
    tracing::info!(
        "chainsaw[tile_store]: registered store #{count} at {store:#x} (1 record at {recs:#x}, id={icon_id:#018x}, template={t_rec:#018x} from store #{t_idx} slot {t_slot}, page {page:#x})"
    );
    store
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packed_record_clears_slot_and_sets_store_index() {
        // Real stock template record observed in live logs (`0x68d2_0000_0000_0010`, store #0, slot 0x68d2).
        let t_rec: u64 = 0x68D2_0000_0000_0010;
        let count: u32 = 58;
        let rec = (t_rec & 0x0000_FF00_FFFF_FFFF) | ((count as u64) << 32);
        assert_eq!(rec >> 48, 0, "texture slot word must start at 0");
        assert_eq!((rec >> 32) & 0xFF, count as u64, "byte 4 must hold our store index");
        assert_eq!(rec & 0xFFF, t_rec & 0xFFF, "format descriptor must match template");
    }

    #[test]
    fn name_hash_distinct_from_custom_radio() {
        assert_ne!(OUR_NAME_HASH, 0xBEBE_5D0F);
    }
}
