//! Native Safehouse Wardrobe `OUTFITS → Naked` option (`vi_body.dll`).
//!
//! Injects a native `CatalogNode` (`TXT_OUTFIT_NAKED = 0xBEBE_60A0`, `"Naked"`) as a child of
//! the game's `NODE_OUTFITS` (`0x0EBA_FD9B`) inside `CAT_WARDROBE` (`0xD1F7_F979`) for all 4
//! characters (**Lucia, Mandy, Vicki, and Jason**).
//!
//! Stripping uses the exact verified 1.0.2.1 atomic clothing composer (`req_alloc -> req_init ->
//! req_attach -> req_remove* -> req_add* -> req_submit`) on the script thread under the recursive
//! natives lock (`0x140004B40` / `0x144D9DAB0`), removing ALL 42 clothing, underwear, footwear,
//! headwear, and accessory/jewelry slots while never touching head, hair, eyes, body, skin, nails,
//! piercings, tattoos, or body-shape parameters, and ensuring character-matched nude pieces
//! (`BASE_VARIANT = 0x44E2_1C90`).

use std::cell::Cell;
use std::collections::VecDeque;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering};

use body_core::CharacterSlot;

use crate::detour;
use crate::rva::{self, base, is_valid_ptr, rd};
use crate::wardrobe_studio::{
    self, SHOP_ROOT, current_script_ctx, read_safe, resolve_live_shop_root,
};

// Dedicated text hashes inside our `0xBEBE_9000..=0xBEBE_90FF` local text table.
pub const TXT_OUTFIT_NAKED: u32 = 0xBEBE_90A0;
pub const TXT_OUTFIT_NAKED_EQ: u32 = 0xBEBE_90A1;

// Verified 1.0.2.1 atomic clothing composer RVAs (`wardrobe.rs:38-63` & `1194-1285`).
const RVA_GET_PED_COMP: usize = 0x00FE_83B0;
const RVA_GET_PED_FLAGS: usize = 0x04EF_6280;
const RVA_GET_REQ_INFO: usize = 0x04E5_9150;
const RVA_REQ_ALLOC: usize = 0x01AD_8D40;
const RVA_REQ_INIT: usize = 0x01AA_B2B0;
const RVA_REQ_ATTACH: usize = 0x01AD_8A60;
const RVA_REQ_REMOVE: usize = 0x0277_7040;
const RVA_REQ_ADD: usize = 0x01D8_E120;
const RVA_REQ_SUBMIT: usize = 0x0279_93D0;
const RVA_CB1_INVOKE: usize = 0x0279_9230;
const RVA_CB1_COPY: usize = 0x0236_C450;
const RVA_CB2_INVOKE: usize = 0x0279_9220;
const RVA_CB2_COPY: usize = 0x013B_41F0;
const RVA_CB_NOOP: usize = 0x0000_4380;
const RVA_ITEM_DEF: usize = 0x0006_5FB0;
const RVA_CLOTH_LOCK: usize = 0x0789_5AB8;
const RVA_GET_NUDE_TOKEN: usize = 0x03E4_9960;
const RVA_WHITELIST_ADD: usize = 0x0277_6A40;
const GET_NUDE_TOKEN_ENTRY: &[u8] =
    &[0x56, 0x57, 0x53, 0x48, 0x83, 0xEC, 0x20, 0x89, 0xD6, 0x89, 0xCA, 0x44];
const WHITELIST_ADD_ENTRY: &[u8] =
    &[0x41, 0x57, 0x41, 0x56, 0x56, 0x57, 0x53, 0x48, 0x83, 0xEC, 0x20, 0x48];

const RVA_UI_REFRESH_FIELD: usize = 0x044D_1200;
const RVA_UI_REFRESH_OBJECT: usize = 0x044D_11D0;
const RVA_UI_LIST_CHANGED: usize = 0x044D_1230;

// Variant hash (`joaat("Base")`). Passing `0` fails silently inside `0x143E47940`.
pub(crate) const BASE_VARIANT: u32 = 0x44E2_1C90;

// Nude body overlay slots & character-matched pieces (verified in `wardrobe.rs`, `undress.rs`, `intimacy`).
const SLOT_BODYNIPPLES: u32 = 0x560B_FB65;
const SLOT_AREOLAS: u32 = 0x0458_B227;
const SLOT_FEMALE_GENITALS: u32 = 0xC8BC_4E01;
const SLOT_BODYHAIR_GENITALS: u32 = 0xA228_CC57;

const ITEM_LUCIA_NIPPLES: u32 = 0xC4A5_0FF5;
const ITEM_MANDY_NIPPLES: u32 = 0x768F_20FB;
const ITEM_VICKI_NIPPLES: u32 = 0xC4F3_ABEA;
const ITEM_VICKI_AREOLAS: u32 = 0xB6EB_5CA8;
const ITEM_VICKI_STAGE_SKIN: u32 = 0xCE4D_EE0E;
const ITEM_FR1_GENITALS: u32 = 0x5BA5_864B;
const ITEM_MANDY_GENITALS: u32 = 0x1EE1_EFB2;
const ITEM_VICKI_GENITALS: u32 = 0x0D0F_4C0D;
const ITEM_FR1_PUBIC_HAIR: u32 = 0x1058_A252;

#[inline]
fn is_non_protag_genitals_item(item: u32) -> bool {
    matches!(
        item,
        ITEM_MANDY_GENITALS
            | ITEM_VICKI_GENITALS
            | 0xCDA1_A082 // Deep Brown
            | 0x2B55_A578 // Olive Latina
            | 0xF4E0_C036 // Fair Asian
    )
}

/// All 42 verified clothing, underwear, footwear, headwear, and wearable accessory/jewelry slots
/// (`wardrobe.rs:258-301`). NEVER includes head, hair, eyes, skin, body, nails, piercings, nipples,
/// genitals, or body-shape parameters.
pub(crate) const FULL_NAKED_STRIP: &[u32] = &[
    0xB717_4333, // T-Shirts
    0x3F50_F104, // Tank Tops
    0x1B3E_549C, // Shirts
    0x70D4_BE6A, // Hoodies
    0xB82D_0DBA, // Jackets
    0xAC64_1C9A, // Tops / Outerwear
    0x690F_FEE0, // Tops / Outerwear
    0x96B7_9275, // Tops / Outerwear
    0xE067_789F, // Dress
    0xAC82_AD6B, // Fullbody / Tops
    0xA292_6F9B, // Dresses
    0x8024_7D56, // Jumpsuits
    0xA90A_E93C, // Overalls
    0xBCFE_AD6C, // Rompers
    0xF2A8_5059, // Bodysuits
    0xE06D_30CE, // Coats
    0x485E_E834, // Vests
    0x1F46_FAEE, // Sweaters
    0x1D4C_528A, // Pants
    0x9173_11A8, // Shorts
    0xA0E3_AB7F, // Skirts
    0xD7C6_BADD, // Shoes
    0x777E_C6EF, // Boots
    0x7B42_0F92, // Socks
    0xA997_270C, // Bras
    0x3459_6CE1, // Basetops
    0xB26E_035D, // Lingerie
    0x1FA3_2872, // Swimsuit
    0x768B_C00A, // Undies
    0x4E34_7DC1, // Basebottoms
    0x284F_1925, // Necklaces
    0xE42F_A6F7, // Bracelets
    0x7FE8_4E9E, // Watches
    0xD49A_5421, // Shades
    0xB8F8_D0AE, // Bandanas
    0x7939_AA29, // Rings
    0xB448_9362, // Tapes / Pasties
    0x9925_C067, // Hats
    0x2A22_B906, // Scarves
    0xA6D1_34C6, // Belts
    0xEABE_0032, // Gloves
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct WornPiece {
    pub(crate) item: u32,
    pub(crate) variant: u32,
    pub(crate) slot: u32,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Step {
    pub(crate) item: u32,
    pub(crate) variant: u32,
    pub(crate) add: bool,
}

#[derive(Clone, Copy, Debug)]
struct LiveNakedRow {
    row_idx: usize,
    total_rows: usize,
    addr: usize,
    expected_hdr: u64,
    word_mask: u64,
    list_obj: usize,
    list_field: usize,
}

#[derive(Clone, Copy, Debug)]
enum PendingOp {
    StripAll { retries: u8, run_after_ms: u64, label: &'static str },
    RestoreSnapshot { retries: u8, run_after_ms: u64 },
}

struct NakedState {
    outfits_session_marked: bool,
    outfits_visible_at_ms: u64,
    user_navigated_outfits: bool,
    hovering_native_outfit: bool,
    focused_idx: usize,
    last_select_ms: u64,
    last_watchdog_ms: u64,
    previewing_naked: bool,
    committed_naked: bool,
    live_row: Option<LiveNakedRow>,
    pre_preview_worn: Vec<WornPiece>,
    queue: VecDeque<PendingOp>,
    post_exit_checks: Vec<u64>,
    need_label_refresh: bool,
}

static STATE: Mutex<NakedState> = Mutex::new(NakedState {
    outfits_session_marked: false,
    outfits_visible_at_ms: 0,
    user_navigated_outfits: false,
    hovering_native_outfit: false,
    focused_idx: 0,
    last_select_ms: 0,
    last_watchdog_ms: 0,
    previewing_naked: false,
    committed_naked: false,
    live_row: None,
    pre_preview_worn: Vec::new(),
    queue: VecDeque::new(),
    post_exit_checks: Vec::new(),
    need_label_refresh: false,
});

static NEED_DISCOVER: AtomicBool = AtomicBool::new(false);
static LAST_DISCOVER_MS: AtomicU64 = AtomicU64::new(0);
static DESIRED_HASH: AtomicU32 = AtomicU32::new(TXT_OUTFIT_NAKED);
static TAB_BAR_VISIBLE: AtomicBool = AtomicBool::new(true);

// Main-thread streaming-safe hook (`0x140C4CE10`) for standalone nude pack preloading.
static ORIG_EVERY_FRAME_STREAM: AtomicUsize = AtomicUsize::new(0);
static PRELOAD_PENDING: AtomicBool = AtomicBool::new(false);
static PRELOAD_JOB: Mutex<Option<(usize, CharacterSlot)>> = Mutex::new(None);
static LAST_PRELOADED_KEY: AtomicU64 = AtomicU64::new(u64::MAX);
static LAST_PRELOADED_MS: AtomicU64 = AtomicU64::new(0);

#[inline]
fn slot_tag(slot: CharacterSlot) -> u64 {
    match slot {
        CharacterSlot::Lucia => 1,
        CharacterSlot::Mandy => 2,
        CharacterSlot::Vicky => 3,
        CharacterSlot::Jason => 4,
    }
}

thread_local! {
    static IN_STREAM_HOOK: Cell<bool> = const { Cell::new(false) };
}

pub fn install_stream_hook(base: usize) {
    match unsafe {
        detour::detour_or_chain(
            base + rva::RVA_EVERY_FRAME_STREAM,
            rva::ENTRY_EVERY_FRAME_STREAM,
            rva::RIP_REL_EVERY_FRAME_STREAM,
            hook_every_frame_stream as *const () as usize,
            &ORIG_EVERY_FRAME_STREAM,
        )
    } {
        Ok(mode) => tracing::info!("vi_body [naked]: EveryFrameStream hook placed ({mode})"),
        Err(e) => tracing::warn!("vi_body [naked]: EveryFrameStream hook failed: {e}"),
    }
}

extern "win64" fn hook_every_frame_stream() {
    if PRELOAD_PENDING.load(Ordering::Acquire) {
        let entered = IN_STREAM_HOOK.with(|f| {
            if f.get() {
                false
            } else {
                f.set(true);
                true
            }
        });
        if entered {
            if PRELOAD_PENDING.swap(false, Ordering::AcqRel) {
                let job = PRELOAD_JOB.lock().ok().and_then(|mut g| g.take());
                if let Some((ped, slot)) = job {
                    if is_valid_ptr(ped) && !matches!(slot, CharacterSlot::Jason) {
                        let model_num = rva::ped_model_number(ped).unwrap_or(u32::MAX);
                        let key = ((model_num as u64) << 8) | slot_tag(slot);
                        let now = crate::now_ms();
                        let prev_key = LAST_PRELOADED_KEY.load(Ordering::Acquire);
                        let prev_ms = LAST_PRELOADED_MS.load(Ordering::Acquire);
                        let recently_done = model_num != u32::MAX
                            && prev_key == key
                            && now.saturating_sub(prev_ms) < 10_000;
                        if !recently_done {
                            LAST_PRELOADED_KEY.store(key, Ordering::Release);
                            LAST_PRELOADED_MS.store(now, Ordering::Release);
                            rva::preload_female_nude_packs(ped, slot);
                        }
                    }
                }
            }
            IN_STREAM_HOOK.with(|f| f.set(false));
        }
    }
    crate::obody_naked::on_every_frame_stream();

    let orig_addr = ORIG_EVERY_FRAME_STREAM.load(Ordering::Acquire);
    if orig_addr != 0 {
        let orig: extern "win64" fn() = unsafe { std::mem::transmute(orig_addr) };
        orig();
    }
}

/// Schedules standalone nude pack streaming for the active female player character on the
/// main-thread streaming-safe window (`0x140C4CE10`). Safe to call from any thread.
fn request_preload_for_ped(ped: usize, slot: CharacterSlot) {
    if !is_valid_ptr(ped) || matches!(slot, CharacterSlot::Jason) {
        return;
    }
    if let Ok(mut g) = PRELOAD_JOB.lock() {
        *g = Some((ped, slot));
        PRELOAD_PENDING.store(true, Ordering::Release);
    }
}

fn request_preload_for_player() {
    if let Some(pp) = rva::local_player_ped() {
        if let Some(slot) = rva::identify_ped(pp) {
            request_preload_for_ped(pp, slot);
        }
    }
}

/// Registers an item's `0x92f4b557` genitals token in the game's global whitelist (`0x1478a94e0`,
/// checked by `req_add` at `0x141d8e224..0x141d8e25d`). Rockstar's `0x142773ff0` only whitelists
/// Jason (`0x7d49e472`/`0x76978833`) and Lucia (`0x5ba5864b`/`0x1058a252`/`0xc4a50ff5`), so
/// `req_add` silently rejects Mandy's `0x1ee1_efb2` and Vicki's `0x0d0f_4c0d` unless whitelisted.
unsafe fn whitelist_nude_token_locked(b: usize, item: u32, variant: u32) {
    unsafe {
        if std::slice::from_raw_parts((b + RVA_GET_NUDE_TOKEN) as *const u8, GET_NUDE_TOKEN_ENTRY.len())
            != GET_NUDE_TOKEN_ENTRY
            || std::slice::from_raw_parts((b + RVA_WHITELIST_ADD) as *const u8, WHITELIST_ADD_ENTRY.len())
                != WHITELIST_ADD_ENTRY
        {
            return;
        }
        let item_def: extern "win64" fn(u32, u32) -> usize = std::mem::transmute(b + RVA_ITEM_DEF);
        let get_token: extern "win64" fn(u32, u32, u32) -> usize =
            std::mem::transmute(b + RVA_GET_NUDE_TOKEN);
        let whitelist_add: extern "win64" fn(u64) = std::mem::transmute(b + RVA_WHITELIST_ADD);
        let lock: extern "win64" fn(usize) = std::mem::transmute(b + rva::RVA_LOCK);
        let unlock: extern "win64" fn(usize) = std::mem::transmute(b + rva::RVA_UNLOCK);

        let def = item_def(0, item);
        if def < 0x1_0000 {
            return;
        }
        let id = rd::<u32>(def).unwrap_or(item);
        let tag = get_token(id, variant, 0);
        if tag < 0x1_0000 {
            return;
        }
        let token = rd::<u64>(tag + 8).unwrap_or(0);
        if token == 0 {
            return;
        }
        lock(b + RVA_CLOTH_LOCK);
        whitelist_add(token);
        unlock(b + RVA_CLOTH_LOCK);
        tracing::info!(
            "vi_body [naked]: whitelisted nude token {token:#018x} for item {item:#010x}/{variant:#010x}"
        );
    }
}

pub fn set_tab_bar_visible(vis: bool) {
    TAB_BAR_VISIBLE.store(vis, Ordering::Release);
}

pub fn init_labels() {
    wardrobe_studio::set_local_label(TXT_OUTFIT_NAKED, "Naked");
    wardrobe_studio::set_local_label(TXT_OUTFIT_NAKED_EQ, "Naked [Equipped]");
}

#[inline]
fn is_naked_hash(h: u32) -> bool {
    h == TXT_OUTFIT_NAKED || h == TXT_OUTFIT_NAKED_EQ
}

pub(crate) fn item_def_exists(item: u32) -> bool {
    let b = base();
    if b == 0 {
        return false;
    }
    let def = unsafe {
        let f: extern "win64" fn(u8, u32) -> usize = std::mem::transmute(b + RVA_ITEM_DEF);
        f(0, item)
    };
    def != 0
}

/// Returns all clothing/accessory item hashes currently worn by `ped` (used by `wardrobe_studio`
/// to guarantee `Body Studio` and `OUTFITS -> Naked` always carry owned `ItemRef`s for the active
/// protagonist — both Jason and Lucia — in any chapter or save).
pub(crate) fn worn_item_hashes(ped: usize) -> Vec<u32> {
    worn(ped).into_iter().map(|p| p.item).collect()
}

pub(crate) fn worn_pieces(ped: usize) -> Vec<WornPiece> {
    worn(ped)
}

pub(crate) fn apply_pieces_locked(ped: usize, steps: &[Step]) -> Result<(), u8> {
    if steps.is_empty() {
        return Ok(());
    }
    let b = base();
    if b == 0 || !is_valid_ptr(ped) {
        return Err(1);
    }
    if current_script_ctx() == 0 || !wardrobe_studio::have_natives_unlock() {
        return Err(0);
    }
    unsafe {
        let lock: extern "win64" fn(usize) = std::mem::transmute(b + rva::RVA_LOCK);
        let unlock: extern "win64" fn(usize) = std::mem::transmute(b + rva::RVA_UNLOCK);
        lock(b + rva::RVA_NATIVES_LOCK);
        let r = put_pieces_atomic(ped, steps);
        unlock(b + rva::RVA_NATIVES_LOCK);
        r
    }
}

/// Reads every currently worn piece from a ped's `CPedVariation` component (`+0x160` count, `+0x168` pages).
fn worn(ped: usize) -> Vec<WornPiece> {
    let b = base();
    let mut out = Vec::new();
    if b == 0 || !is_valid_ptr(ped) {
        return out;
    }
    let Some(handle) = (unsafe { rd::<u32>(ped + rva::ENT_HANDLE_OFF) }) else {
        return out;
    };
    if (handle & 0x3E_0000) != 0x6_0000 {
        return out;
    }
    let (Some(mul), Some(table), Some(pool)) = (
        unsafe { rd::<u32>(b + rva::RVA_COMP_MUL) },
        unsafe { rd::<usize>(b + rva::RVA_COMP_TABLE) },
        unsafe { rd::<usize>(b + rva::RVA_COMP_POOL) },
    ) else {
        return out;
    };
    let idx = ((handle & 0x1_FFFF).wrapping_mul(mul)).wrapping_add(7) as usize;
    let Some(e) = (unsafe { rd::<u16>(table + idx * 2) }).filter(|&e| e != 0xFFFF) else {
        return out;
    };
    let (Some(stride), Some(first)) = (
        unsafe { rd::<u64>(pool + 0x78) },
        unsafe { rd::<u64>(pool + 0x70) },
    ) else {
        return out;
    };
    let v = (e as u64).wrapping_mul(stride).wrapping_add(first) as usize;
    if !is_valid_ptr(v) {
        return out;
    }
    let count = unsafe { rd::<u32>(v + 0x160) }.unwrap_or(0).min(400) as usize;
    for i in 0..count {
        let Some(page) = (unsafe { rd::<usize>(v + 0x168 + (i / 3) * 8) }) else {
            break;
        };
        let Some(item) = (unsafe { rd::<usize>(page + (i % 3) * 0x28 + 8) }) else {
            continue;
        };
        if let Some(w) = unsafe { rd::<[u32; 4]>(item) } {
            out.push(WornPiece {
                item: w[0],
                variant: w[1],
                slot: w[3],
            });
        }
    }
    out
}

/// Applies removals and additions in ONE atomic game clothing request (verified 1.0.2.1 sequence).
/// Must be called on a script thread while holding `RVA_NATIVES_LOCK`.
fn put_pieces_atomic(ped: usize, steps: &[Step]) -> Result<(), u8> {
    if steps.is_empty() {
        return Ok(());
    }
    let b = base();
    if b == 0 || !is_valid_ptr(ped) {
        return Err(1);
    }
    let Some(ped_handle) = (unsafe { rd::<u32>(ped + rva::ENT_HANDLE_OFF) }) else {
        return Err(1);
    };
    unsafe {
        let get_comp: extern "win64" fn(u32) -> usize = std::mem::transmute(b + RVA_GET_PED_COMP);
        let comp = get_comp(ped_handle);
        if comp < 0x1_0000 {
            return Err(2);
        }
        let get_flags: extern "win64" fn(u32) -> usize = std::mem::transmute(b + RVA_GET_PED_FLAGS);
        let fl = get_flags(ped_handle);
        if fl >= 0x1_0000 {
            let b94 = rd::<u8>(fl + 0x94).unwrap_or(0);
            let b120 = rd::<u8>(fl + 0x120).unwrap_or(0);
            if (b94 & 0x80) != 0 || (b120 & 0x80) != 0 {
                return Err(3);
            }
        }
        let get_info: extern "win64" fn(u32) -> usize = std::mem::transmute(b + RVA_GET_REQ_INFO);
        let info = get_info(ped_handle);
        if info < 0x1_0000 {
            return Err(5);
        }
        let req_flags = rd::<u8>(info + 0x2A).unwrap_or(0);

        let pool = rd::<usize>(b + rva::RVA_PED_POOL).unwrap_or(0);
        if pool < 0x1_0000 {
            return Err(6);
        }
        let (Some(pool_base), Some(pool_stride), Some(pool_flags)) = (
            rd::<usize>(pool),
            rd::<u32>(pool + 0x08),
            rd::<usize>(pool + 0x28),
        ) else {
            return Err(6);
        };
        if pool_stride == 0 || ped < pool_base || pool_flags < 0x1_0000 {
            return Err(6);
        }
        let idx = (ped - pool_base) / (pool_stride as usize);
        let Some(slot_word) = rd::<u32>(pool_flags + idx * 4) else {
            return Err(6);
        };
        let guid = (slot_word & 0x07FE_0000) | ((idx as u32) & 0x1_FFFF);

        let req_alloc: extern "win64" fn(*mut u32, *mut [u8; 24], u8) =
            std::mem::transmute(b + RVA_REQ_ALLOC);
        let req_init: extern "win64" fn(u32) = std::mem::transmute(b + RVA_REQ_INIT);
        let req_attach: extern "win64" fn(usize, u32) = std::mem::transmute(b + RVA_REQ_ATTACH);
        let req_remove: extern "win64" fn(u32, u32) = std::mem::transmute(b + RVA_REQ_REMOVE);
        let req_add: extern "win64" fn(*const [u32; 2], u32, u32, u32) -> u8 =
            std::mem::transmute(b + RVA_REQ_ADD);
        let req_submit: extern "win64" fn(u32, u8, *const [usize; 4], *const [usize; 4]) =
            std::mem::transmute(b + RVA_REQ_SUBMIT);

        let mut req_id = 0xFFFF_FFFFu32;
        let mut tmp = [0u8; 24];
        req_alloc(&mut req_id, &mut tmp, req_flags);
        if (req_id as u16) == 0xFFFF {
            return Err(7);
        }
        req_init(req_id);
        req_attach(ped, req_id);
        let removed_in_batch: Vec<u32> = steps.iter().filter(|s| !s.add).map(|s| s.item).collect();
        let pre_worn = worn(ped);
        for s in steps.iter().filter(|s| !s.add) {
            req_remove(s.item, req_id);
        }
        for s in steps.iter().filter(|s| s.add) {
            if is_non_protag_genitals_item(s.item) || crate::body_details::is_body_hair_item(s.item) {
                whitelist_nude_token_locked(b, s.item, s.variant);
            }
            let pair = [s.item, s.variant];
            let mut ok = req_add(&pair, req_id, 0, 0);
            if ok == 0 {
                // `req_add` returns 0 when the piece is already worn with the same variant and
                // was not removed (e.g. `refresh_body_normals_on_ped` re-submitting body pieces).
                let already_same = !removed_in_batch.contains(&s.item)
                    && pre_worn
                        .iter()
                        .any(|w| w.item == s.item && (w.variant == s.variant || w.variant == 0));
                if !already_same {
                    // Retry once after checking if the piece carried a gated `0x92F4B557` token.
                    whitelist_nude_token_locked(b, s.item, s.variant);
                    ok = req_add(&pair, req_id, 0, 0);
                    if ok == 0 {
                        tracing::warn!(
                            "vi_body [composer]: req_add rejected item={:#010x} var={:#010x}",
                            s.item,
                            s.variant
                        );
                    }
                }
            }
        }

        let ctx1: [u32; 2] = [guid, req_id];
        let ctx2: u32 = req_id;
        let cb1: [usize; 4] = [
            ctx1.as_ptr() as usize,
            b + RVA_CB1_INVOKE,
            b + RVA_CB1_COPY,
            b + RVA_CB_NOOP,
        ];
        let cb2: [usize; 4] = [
            (&ctx2 as *const u32) as usize,
            b + RVA_CB2_INVOKE,
            b + RVA_CB2_COPY,
            b + RVA_CB_NOOP,
        ];
        crate::obody_naked::register_our_cloth_req(ped, req_id, crate::now_ms());
        req_submit(req_id, 1, &cb1, &cb2);
        Ok(())
    }
}

/// Triggers a clean composer refresh on a ped's currently worn body upper/lower piece so
/// `0x142790680` / `0x143E495E0` (`LookupFlex31266`) re-binds updated bodytype normal & cavity
/// textures immediately live without touching worn clothing or naked state.
/// Must be called on the game script thread (`hook_scr_update_all`).
#[allow(dead_code)]
pub fn refresh_body_normals_on_ped(ped: usize, slot: CharacterSlot) -> Result<bool, u8> {
    let b = base();
    if b == 0 || !is_valid_ptr(ped) {
        return Err(1);
    }
    if current_script_ctx() == 0 || !wardrobe_studio::have_natives_unlock() {
        return Err(0);
    }
    let cur = worn(ped);
    if cur.is_empty() {
        return Ok(false);
    }
    let is_body_piece = |item: u32| -> bool {
        match slot {
            CharacterSlot::Lucia => {
                rva::LUCIA_BODYUPPERS.contains(&item) || rva::LUCIA_BODYLOWERS.contains(&item)
            }
            CharacterSlot::Mandy => item == rva::MANDY_BODYUPPERS || item == rva::MANDY_BODYLOWERS,
            CharacterSlot::Vicky => item == rva::VICKI_BODYUPPERS || item == rva::VICKI_BODYLOWERS,
            CharacterSlot::Jason => {
                rva::JASON_BODYUPPERS.contains(&item) || rva::JASON_BODYLOWERS.contains(&item)
            }
        }
    };
    let mut steps: Vec<Step> = Vec::with_capacity(2);
    for p in &cur {
        if is_body_piece(p.item) && !steps.iter().any(|s| s.item == p.item) {
            steps.push(Step {
                item: p.item,
                variant: if p.variant != 0 { p.variant } else { BASE_VARIANT },
                add: true,
            });
        }
    }
    if steps.is_empty() {
        return Ok(false);
    }
    let res = unsafe {
        let lock: extern "win64" fn(usize) = std::mem::transmute(b + rva::RVA_LOCK);
        let unlock: extern "win64" fn(usize) = std::mem::transmute(b + rva::RVA_UNLOCK);
        lock(b + rva::RVA_NATIVES_LOCK);
        let r = put_pieces_atomic(ped, &steps);
        unlock(b + rva::RVA_NATIVES_LOCK);
        r
    };
    res.map(|()| true)
}

/// Synchronizes native 3D pubic/armpit hair pieces AND/OR triggers a composer refresh for
/// live GPU skin overlays (Cellulite, Stretchmarks, Tanlines) and body-hair colors/lengths
/// in ONE atomic clothing composer request on the script thread.
pub fn sync_body_details_on_ped(
    ped: usize,
    slot: CharacterSlot,
    details: body_core::BodyDetails,
    refresh_skin: bool,
    refresh_hair: bool,
    refresh_appearance: bool,
) -> Result<bool, u8> {
    use body_core::{ArmpitHairStyle, PubicHairStyle};
    use crate::body_details::{
        SLOT_ARMPITHAIR, SLOT_BODYHAIR, SLOT_GENITALHAIR, target_armpit_hair_item,
        target_pubic_hair_item,
    };

    let b = base();
    if b == 0 || !is_valid_ptr(ped) {
        return Err(1);
    }
    if current_script_ctx() == 0 || !wardrobe_studio::have_natives_unlock() {
        return Err(0);
    }
    let cur = worn(ped);
    if cur.is_empty() {
        return Err(4);
    }

    let mut steps: Vec<Step> = Vec::with_capacity(8);

    let is_pubic_piece = |p: &WornPiece| -> bool {
        p.slot == SLOT_GENITALHAIR
            || (!slot.is_male() && p.slot == SLOT_BODYHAIR)
            || matches!(
                p.item,
                crate::body_details::ITEM_FR1_PUBIC_LIGHT
                    | crate::body_details::ITEM_FR1_PUBIC_NATURAL
                    | crate::body_details::ITEM_FR1_PUBIC_ALT_NAT
                    | crate::body_details::ITEM_FR1_PUBIC_FULL
                    | crate::body_details::ITEM_MR1_PUBIC_STOCK
                    | crate::body_details::ITEM_MR1_PUBIC_LIGHT
                    | crate::body_details::ITEM_MR1_PUBIC_FULL
            )
    };
    match details.pubic_hair_style {
        PubicHairStyle::Default => {
            if refresh_hair {
                for p in cur.iter().filter(|p| is_pubic_piece(p)) {
                    if !steps.iter().any(|s| s.item == p.item && s.add) {
                        steps.push(Step {
                            item: p.item,
                            variant: if p.variant != 0 { p.variant } else { BASE_VARIANT },
                            add: true,
                        });
                    }
                }
            }
        }
        PubicHairStyle::Shaved => {
            for p in cur.iter().filter(|p| is_pubic_piece(p)) {
                steps.push(Step {
                    item: p.item,
                    variant: p.variant,
                    add: false,
                });
            }
        }
        style => {
            if let Some(mut want) = target_pubic_hair_item(slot, style) {
                if !item_def_exists(want)
                    && !slot.is_male()
                    && want == crate::body_details::ITEM_FR1_PUBIC_FULL
                    && item_def_exists(crate::body_details::ITEM_FR1_PUBIC_NATURAL)
                {
                    want = crate::body_details::ITEM_FR1_PUBIC_NATURAL;
                }
                if item_def_exists(want) {
                    let already = cur.iter().any(|p| p.item == want);
                    for p in cur.iter().filter(|p| is_pubic_piece(p) && p.item != want) {
                        steps.push(Step {
                            item: p.item,
                            variant: p.variant,
                            add: false,
                        });
                    }
                    if !already || refresh_hair {
                        steps.push(Step {
                            item: want,
                            variant: BASE_VARIANT,
                            add: true,
                        });
                    }
                } else {
                    tracing::warn!(
                        "vi_body [bodyhair]: pubic item {want:#010x} (style={style:?}) not loaded in item_def yet"
                    );
                    if refresh_hair {
                        for p in cur.iter().filter(|p| is_pubic_piece(p)) {
                            if !steps.iter().any(|s| s.item == p.item && s.add) {
                                steps.push(Step {
                                    item: p.item,
                                    variant: if p.variant != 0 { p.variant } else { BASE_VARIANT },
                                    add: true,
                                });
                            }
                        }
                    }
                }
            }
        }
    }

    let is_armpit_piece = |p: &WornPiece| -> bool {
        p.slot == SLOT_ARMPITHAIR
            || matches!(
                p.item,
                crate::body_details::ITEM_FR1_ARMPIT
                    | crate::body_details::ITEM_MR1_ARMPIT_LIGHT
                    | crate::body_details::ITEM_MR1_ARMPIT_REG
                    | crate::body_details::ITEM_MR1_ARMPIT_THICK
            )
    };
    match details.armpit_hair_style {
        ArmpitHairStyle::Default => {
            if refresh_hair {
                for p in cur.iter().filter(|p| is_armpit_piece(p)) {
                    if !steps.iter().any(|s| s.item == p.item && s.add) {
                        steps.push(Step {
                            item: p.item,
                            variant: if p.variant != 0 { p.variant } else { BASE_VARIANT },
                            add: true,
                        });
                    }
                }
            }
        }
        ArmpitHairStyle::Shaved => {
            for p in cur.iter().filter(|p| is_armpit_piece(p)) {
                steps.push(Step {
                    item: p.item,
                    variant: p.variant,
                    add: false,
                });
            }
        }
        style => {
            if let Some(want) = target_armpit_hair_item(slot, style) {
                if item_def_exists(want) {
                    let already = cur.iter().any(|p| p.item == want);
                    for p in cur.iter().filter(|p| is_armpit_piece(p) && p.item != want) {
                        steps.push(Step {
                            item: p.item,
                            variant: p.variant,
                            add: false,
                        });
                    }
                    if !already || refresh_hair {
                        steps.push(Step {
                            item: want,
                            variant: BASE_VARIANT,
                            add: true,
                        });
                    }
                } else {
                    tracing::warn!(
                        "vi_body [bodyhair]: armpit item {want:#010x} (style={style:?}) not loaded in item_def yet"
                    );
                }
            }
        }
    }

    // Also re-submit worn 3D strand eyebrows (`SLOT_BROWS = 0x7C50_AD43`) when hair details
    // changed so `ResolveStrandHair` immediately re-evaluates `details.eyebrow_color`!
    if refresh_hair {
        const SLOT_BROWS: u32 = 0x7C50_AD43;
        for p in cur.iter().filter(|p| p.slot == SLOT_BROWS) {
            if !steps.iter().any(|s| s.item == p.item && s.add) {
                steps.push(Step {
                    item: p.item,
                    variant: if p.variant != 0 { p.variant } else { BASE_VARIANT },
                    add: true,
                });
            }
        }
    }

    if refresh_skin {
        let is_body_piece = |item: u32| -> bool {
            match slot {
                CharacterSlot::Lucia => {
                    rva::LUCIA_BODYUPPERS.contains(&item) || rva::LUCIA_BODYLOWERS.contains(&item)
                }
                CharacterSlot::Mandy => item == rva::MANDY_BODYUPPERS || item == rva::MANDY_BODYLOWERS,
                CharacterSlot::Vicky => item == rva::VICKI_BODYUPPERS || item == rva::VICKI_BODYLOWERS,
                CharacterSlot::Jason => {
                    rva::JASON_BODYUPPERS.contains(&item) || rva::JASON_BODYLOWERS.contains(&item)
                }
            }
        };
        for p in &cur {
            if is_body_piece(p.item) && !steps.iter().any(|s| s.item == p.item && s.add) {
                steps.push(Step {
                    item: p.item,
                    variant: if p.variant != 0 { p.variant } else { BASE_VARIANT },
                    add: true,
                });
            }
        }
    }

    // Re-submit worn head (`SLOT_HEADS`), eyes (`SLOT_EYES`), body skin (`SLOT_BODYUPPERS` /
    // `SLOT_BODYLOWERS`), and nude anatomy patches (`SLOT_BODYNIPPLES` / `SLOT_FEMALE_GENITALS` /
    // `SLOT_MALE_GENITALS`) when `HeadEthnicity`, `BodySkinShade`, or `EyeColor` changed so
    // `ComposeVariation` -> `ResolvePieceAssets` -> `BuildSkinOverlays` immediately resolves all
    // matching textures and color-calibrates face + neck + full nude body together.
    if refresh_appearance {
        for p in cur.iter().filter(|p| {
            p.slot == crate::body_details::SLOT_HEADS
                || p.slot == crate::body_details::SLOT_EYES
                || p.slot == crate::body_details::SLOT_BODYUPPERS
                || p.slot == crate::body_details::SLOT_BODYLOWERS
                || p.slot == crate::body_details::SLOT_BODYNIPPLES
                || p.slot == crate::body_details::SLOT_FEMALE_GENITALS
                || p.slot == crate::body_details::SLOT_MALE_GENITALS
        }) {
            if !steps.iter().any(|s| s.item == p.item && s.add) {
                steps.push(Step {
                    item: p.item,
                    variant: if p.variant != 0 { p.variant } else { BASE_VARIANT },
                    add: true,
                });
            }
        }
    }

    if steps.is_empty() {
        return Ok(false);
    }

    let res = unsafe {
        let lock: extern "win64" fn(usize) = std::mem::transmute(b + rva::RVA_LOCK);
        let unlock: extern "win64" fn(usize) = std::mem::transmute(b + rva::RVA_UNLOCK);
        lock(b + rva::RVA_NATIVES_LOCK);
        let r = put_pieces_atomic(ped, &steps);
        unlock(b + rva::RVA_NATIVES_LOCK);
        r
    };
    res.map(|()| true)
}

/// Returns the player ped AND any same-character Wardrobe preview/clone ped within 25 m.
pub(crate) fn target_peds_for_player() -> Vec<(usize, CharacterSlot)> {
    let mut out = Vec::new();
    let Some(pp) = rva::local_player_ped() else {
        return out;
    };
    let Some(player_slot) = rva::identify_ped(pp) else {
        return out;
    };
    let player_pos = rva::entity_world_pos(pp);
    out.push((pp, player_slot));

    rva::for_each_tracked_ped(|ped, pos, slot| {
        if ped == pp || slot != player_slot {
            return;
        }
        let near = player_pos.is_none_or(|p0| p0.dist(pos) <= 100.0);
        if near && !out.iter().any(|&(p, _)| p == ped) {
            out.push((ped, slot));
        }
    });
    out
}

/// Builds the exact atomic step list to make `ped` 100% naked (all 42 clothing/underwear/footwear/
/// headwear/accessory slots stripped + character-matched nude pieces ensured & upgraded once streamed).
/// Returns `(steps, waiting_for_stream)`.
fn build_strip_steps(ped: usize, slot: CharacterSlot) -> (Vec<Step>, bool) {
    let cur = worn(ped);
    let mut steps = Vec::new();
    let mut waiting_for_stream = false;
    for p in &cur {
        if FULL_NAKED_STRIP.contains(&p.slot) {
            steps.push(Step {
                item: p.item,
                variant: p.variant,
                add: false,
            });
        }
    }

    let mut ensure = |slot_h: u32, primary: u32, fallback: Option<u32>| {
        if item_def_exists(primary) {
            if cur.iter().any(|p| p.slot == slot_h && p.item == primary) {
                return;
            }
            for p in cur.iter().filter(|p| p.slot == slot_h && p.item != primary) {
                steps.push(Step {
                    item: p.item,
                    variant: p.variant,
                    add: false,
                });
            }
            steps.push(Step {
                item: primary,
                variant: BASE_VARIANT,
                add: true,
            });
        } else {
            waiting_for_stream = true;
            if cur.iter().any(|p| p.slot == slot_h) {
                return;
            }
            if let Some(fb) = fallback {
                if item_def_exists(fb) {
                    steps.push(Step {
                        item: fb,
                        variant: BASE_VARIANT,
                        add: true,
                    });
                }
            }
        }
    };

    let pubic_pref = crate::body_details::desired_details(slot).pubic_hair_style;
    let allow_default_pubic = matches!(
        pubic_pref,
        body_core::PubicHairStyle::Default | body_core::PubicHairStyle::Natural
    );
    match slot {
        CharacterSlot::Lucia => {
            ensure(SLOT_BODYNIPPLES, ITEM_LUCIA_NIPPLES, None);
            ensure(SLOT_FEMALE_GENITALS, ITEM_FR1_GENITALS, None);
            if allow_default_pubic {
                ensure(SLOT_BODYHAIR_GENITALS, ITEM_FR1_PUBIC_HAIR, None);
            }
        }
        CharacterSlot::Mandy => {
            ensure(SLOT_BODYNIPPLES, ITEM_MANDY_NIPPLES, Some(ITEM_LUCIA_NIPPLES));
            ensure(SLOT_FEMALE_GENITALS, ITEM_MANDY_GENITALS, Some(ITEM_FR1_GENITALS));
            if allow_default_pubic {
                ensure(SLOT_BODYHAIR_GENITALS, ITEM_FR1_PUBIC_HAIR, None);
            }
        }
        CharacterSlot::Vicky => {
            ensure(SLOT_BODYNIPPLES, ITEM_VICKI_NIPPLES, Some(ITEM_LUCIA_NIPPLES));
            ensure(SLOT_AREOLAS, ITEM_VICKI_AREOLAS, None);
            ensure(SLOT_FEMALE_GENITALS, ITEM_VICKI_GENITALS, Some(ITEM_FR1_GENITALS));
            if allow_default_pubic {
                ensure(SLOT_BODYHAIR_GENITALS, ITEM_FR1_PUBIC_HAIR, None);
            }
            drop(ensure);
            if !cur.iter().any(|p| p.item == ITEM_VICKI_STAGE_SKIN) {
                if item_def_exists(ITEM_VICKI_STAGE_SKIN) {
                    steps.push(Step {
                        item: ITEM_VICKI_STAGE_SKIN,
                        variant: BASE_VARIANT,
                        add: true,
                    });
                } else {
                    waiting_for_stream = true;
                }
            }
        }
        CharacterSlot::Jason => {
            // Jason's native male nude body/genitals are already underneath once all 42 clothing/
            // accessory slots are removed.
        }
    }

    (steps, waiting_for_stream)
}

/// Scans `elem` (64-256 bytes safely via `ReadProcessMemory`) for `TXT_OUTFIT_NAKED` / `TXT_OUTFIT_NAKED_EQ`.
fn match_naked_elem(elem: usize) -> Option<(u64, u64)> {
    if !is_valid_ptr(elem) {
        return None;
    }
    let mut words = [0u32; 64];
    let n_words = if let Some(w64) = read_safe::<[u32; 64]>(elem) {
        words = w64;
        64
    } else if let Some(w16) = read_safe::<[u32; 16]>(elem) {
        words[..16].copy_from_slice(&w16);
        16
    } else {
        return None;
    };
    let mut mask = 0u64;
    for wi in 0..n_words {
        if is_naked_hash(words[wi]) {
            mask |= 1u64 << wi;
        }
    }
    if mask == 0 {
        return None;
    }
    let hdr = read_safe::<u64>(elem)?;
    Some((hdr, mask))
}

/// Walks `SHOP_ROOT`'s live GC `CategoryList` -> `Category` -> `ItemSource` lists (read-only via
/// `ReadProcessMemory`) to locate the exact live row index of our injected `Naked` option inside `OUTFITS`.
fn find_naked_in_list(list_ptr: usize, list_field: usize, depth: u8, budget: &mut usize) -> Option<LiveNakedRow> {
    if depth > 3 || *budget == 0 || !(0x1_0000_0000..0x7FFF_FFFF_FFFF).contains(&list_ptr) {
        return None;
    }
    *budget -= 1;

    // Layout A (measured live on `SHOP_ROOT` GC `List<T>`): `{ +0x08 elems_ptr, +0x10 cnt, +0x14 cap }`.
    if let (Some(ep), Some(cnt), Some(cap)) = (
        read_safe::<usize>(list_ptr + 0x08),
        read_safe::<u32>(list_ptr + 0x10),
        read_safe::<u32>(list_ptr + 0x14),
    ) {
        if (0x1_0000_0000..0x7FFF_FFFF_FFFF).contains(&ep) && cnt >= 1 && cnt <= 128 && cap >= cnt && cap <= 256 {
            let n = (cnt as usize).min(128);
            let has_arr_hdr = read_safe::<u32>(ep + 0x08).is_some_and(|x| x >= cnt && x <= 256)
                && read_safe::<u32>(ep + 0x0C).is_some_and(|c| c >= cnt && c <= 256);
            let candidates: &[usize] = if has_arr_hdr { &[ep + 0x28, ep] } else { &[ep, ep + 0x28] };
            for &data_base in candidates {
                // Pass 1: direct check of elements `0..n` (hits `ItemSource` rows immediately).
                for k in 0..n {
                    if let Some(elem) = read_safe::<usize>(data_base + k * 8) {
                        if (0x1_0000_0000..0x7FFF_FFFF_FFFF).contains(&elem) {
                            if let Some((hdr, mask)) = match_naked_elem(elem) {
                                return Some(LiveNakedRow {
                                    row_idx: k,
                                    total_rows: n,
                                    addr: elem,
                                    expected_hdr: hdr,
                                    word_mask: mask,
                                    list_obj: list_ptr,
                                    list_field,
                                });
                            }
                        }
                    }
                }
                // Pass 2: recurse into nested wrapper/Category objects (e.g. `CategoryList -> Category[0] -> ItemSource`).
                if depth < 2 {
                    for k in 0..n {
                        if *budget == 0 {
                            break;
                        }
                        if let Some(elem) = read_safe::<usize>(data_base + k * 8) {
                            if (0x1_0000_0000..0x7FFF_FFFF_FFFF).contains(&elem) {
                                if let Some(qs) = read_safe::<[usize; 12]>(elem) {
                                    for qi in 1..qs.len() {
                                        if *budget == 0 {
                                            break;
                                        }
                                        let q = qs[qi];
                                        if (0x1_0000_0000..0x7FFF_FFFF_FFFF).contains(&q) {
                                            if let Some(hit) = find_naked_in_list(q, elem + qi * 8, depth + 1, budget) {
                                                return Some(hit);
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    // Layout B: Native script array `{ +0x08 cnt, +0x0C cap, +0x28 elems[] }`.
    if let (Some(cnt), Some(cap)) = (read_safe::<u32>(list_ptr + 0x08), read_safe::<u32>(list_ptr + 0x0C)) {
        if cnt >= 1 && cnt <= 128 && cap >= cnt && cap <= 256 {
            let n = (cnt as usize).min(128);
            for k in 0..n {
                if let Some(elem) = read_safe::<usize>(list_ptr + 0x28 + k * 8) {
                    if (0x1_0000_0000..0x7FFF_FFFF_FFFF).contains(&elem) {
                        if let Some((hdr, mask)) = match_naked_elem(elem) {
                            return Some(LiveNakedRow {
                                row_idx: k,
                                total_rows: n,
                                addr: elem,
                                expected_hdr: hdr,
                                word_mask: mask,
                                list_obj: list_ptr,
                                list_field,
                            });
                        }
                    }
                }
            }
        }
    }

    // Fallback: scan first 8 qwords of `list_ptr` for nested array/element pointers.
    if depth < 2 {
        if let Some(qs) = read_safe::<[usize; 8]>(list_ptr) {
            for qi in 1..qs.len() {
                if *budget == 0 {
                    break;
                }
                let q = qs[qi];
                if (0x1_0000_0000..0x7FFF_FFFF_FFFF).contains(&q) {
                    if let Some(hit) = find_naked_in_list(q, list_ptr + qi * 8, depth + 1, budget) {
                        return Some(hit);
                    }
                }
            }
        }
    }

    None
}

fn scan_shop_root_for_naked(ctx_hint: usize) -> Option<LiveNakedRow> {
    let (_, live_root, _) = resolve_live_shop_root(ctx_hint)?;
    if !(0x1_0000_0000..0x7FFF_FFFF_FFFF).contains(&live_root) {
        return None;
    }
    let mut budget = 4096usize;
    for off in (0..0xC00).step_by(8) {
        if budget == 0 {
            break;
        }
        let field_addr = live_root + off;
        let Some(p) = read_safe::<usize>(field_addr) else { continue };
        if !(0x1_0000_0000..0x7FFF_FFFF_FFFF).contains(&p) {
            continue;
        }
        if let Some(hit) = find_naked_in_list(p, field_addr, 0, &mut budget) {
            return Some(hit);
        }
    }
    None
}

/// Checks whether a cached `LiveNakedRow` is still the live active row on screen (prevents false
/// triggers if the player drilled into a sub-list such as `Saved Outfits` where row indices reuse).
fn verify_or_rediscover_live_row(cached: Option<LiveNakedRow>) -> Option<LiveNakedRow> {
    if let Some(row) = cached {
        if read_safe::<u64>(row.addr) == Some(row.expected_hdr) {
            // Confirm at least one masked word still holds our Naked hash AND `list_obj` still points to `row.addr`.
            let hash_ok = (0..64).any(|wi| {
                (row.word_mask & (1u64 << wi)) != 0
                    && read_safe::<u32>(row.addr + wi * 4).is_some_and(is_naked_hash)
            });
            if hash_ok {
                // Also verify `list_field` still points to `list_obj` (if player entered Saved Outfits,
                // `ItemSource` either swaps its list or replaces its elements).
                if read_safe::<usize>(row.list_field) == Some(row.list_obj) {
                    if let (Some(ep), Some(cnt)) = (
                        read_safe::<usize>(row.list_obj + 0x08),
                        read_safe::<u32>(row.list_obj + 0x10),
                    ) {
                        if (row.row_idx as u32) < cnt {
                            let has_hdr = read_safe::<u32>(ep + 0x08).is_some_and(|x| x >= cnt && x <= 256)
                                && read_safe::<u32>(ep + 0x0C).is_some_and(|c| c >= cnt && c <= 256);
                            let base_p = if has_hdr { ep + 0x28 } else { ep };
                            if read_safe::<usize>(base_p + row.row_idx * 8) == Some(row.addr) {
                                return Some(row);
                            }
                        }
                    }
                }
            }
        }
    }
    // Cached row moved or list changed: do a fast read-only scan of the current live `SHOP_ROOT`.
    let fresh = scan_shop_root_for_naked(current_script_ctx());
    if let Ok(mut st) = STATE.lock() {
        let changed = fresh.is_some() && st.live_row.map(|r| r.row_idx) != fresh.map(|r| r.row_idx);
        st.live_row = fresh;
        if changed {
            if let Some(hit) = fresh {
                tracing::info!(
                    "vi_body [naked]: located 'Naked' row in Outfits at index {}/{} (elem={:#x}, list={:#x})",
                    hit.row_idx,
                    hit.total_rows,
                    hit.addr,
                    hit.list_obj,
                );
            }
        }
    }
    fresh
}

pub fn on_wardrobe_preloaded() {
    TAB_BAR_VISIBLE.store(true, Ordering::Release);
    if let Ok(mut st) = STATE.lock() {
        st.outfits_session_marked = false;
        st.live_row = None;
        st.previewing_naked = false;
        st.user_navigated_outfits = false;
        st.hovering_native_outfit = false;
        st.focused_idx = 0;
        st.pre_preview_worn.clear();
    }
    NEED_DISCOVER.store(true, Ordering::Release);
}

pub fn on_outfits_visible(now_ms: u64) {
    let still_clothed = rva::local_player_ped()
        .map(|pp| worn(pp).iter().any(|p| FULL_NAKED_STRIP.contains(&p.slot)))
        .unwrap_or(false);
    let mut should_discover = false;
    if let Ok(mut st) = STATE.lock() {
        if !st.outfits_session_marked {
            st.outfits_session_marked = true;
            st.outfits_visible_at_ms = now_ms;
            st.user_navigated_outfits = false;
            st.hovering_native_outfit = false;
            st.live_row = None;
            if st.committed_naked && still_clothed {
                st.committed_naked = false;
                DESIRED_HASH.store(TXT_OUTFIT_NAKED, Ordering::Release);
            }
            should_discover = true;
        }
    }
    if should_discover {
        NEED_DISCOVER.store(true, Ordering::Release);
        request_preload_for_player();
    }
}

pub fn on_body_tab_entered(now_ms: u64) {
    if let Ok(mut st) = STATE.lock() {
        st.hovering_native_outfit = false;
        if st.committed_naked {
            // the game's Wardrobe script (and tab switches across Mandy & Vicki) re-apply the last
            // native outfit when changing tabs; immediately strip back to Naked on Body Studio!
            st.queue.retain(|op| !matches!(op, PendingOp::StripAll { .. }));
            st.queue.push_back(PendingOp::StripAll {
                retries: 0,
                run_after_ms: now_ms.saturating_add(50),
                label: "body-tab-keep",
            });
            st.queue.push_back(PendingOp::StripAll {
                retries: 0,
                run_after_ms: now_ms.saturating_add(280),
                label: "body-tab-verify",
            });
            st.queue.push_back(PendingOp::StripAll {
                retries: 0,
                run_after_ms: now_ms.saturating_add(650),
                label: "body-tab-verify2",
            });
        }
    }
}

pub fn on_tab_changed(new_tab: u32, now_ms: u64) {
    TAB_BAR_VISIBLE.store(true, Ordering::Release);
    let mut restore_needed = false;
    if let Ok(mut st) = STATE.lock() {
        st.hovering_native_outfit = false;
        if new_tab == 0 {
            st.outfits_session_marked = true;
            st.outfits_visible_at_ms = now_ms;
            st.user_navigated_outfits = false;
            st.live_row = None;
            if st.committed_naked {
                st.queue.push_back(PendingOp::StripAll {
                    retries: 0,
                    run_after_ms: now_ms.saturating_add(120),
                    label: "outfits-tab-keep",
                });
            }
            NEED_DISCOVER.store(true, Ordering::Release);
        } else {
            st.outfits_session_marked = false;
            st.live_row = None;
            if st.previewing_naked && !st.committed_naked {
                st.previewing_naked = false;
                restore_needed = !st.pre_preview_worn.is_empty();
            }
            if restore_needed {
                st.queue.clear();
                st.queue.push_back(PendingOp::RestoreSnapshot {
                    retries: 0,
                    run_after_ms: now_ms,
                });
            }
        }
    }
}

pub fn on_other_clothing_selected() {
    let was_committed = if let Ok(mut st) = STATE.lock() {
        let prev = st.committed_naked;
        st.committed_naked = false;
        st.previewing_naked = false;
        st.pre_preview_worn.clear();
        st.post_exit_checks.clear();
        st.queue.retain(|op| !matches!(op, PendingOp::StripAll { .. }));
        if prev {
            st.need_label_refresh = true;
        }
        prev
    } else {
        false
    };
    if was_committed {
        DESIRED_HASH.store(TXT_OUTFIT_NAKED, Ordering::Release);
        tracing::info!("vi_body [naked]: cleared committed Naked state (other clothing equipped)");
    }
}

pub fn on_non_wardrobe_catalog() {
    TAB_BAR_VISIBLE.store(false, Ordering::Release);
    NEED_DISCOVER.store(false, Ordering::Release);
    if let Ok(mut st) = STATE.lock() {
        st.outfits_session_marked = false;
        st.live_row = None;
        st.user_navigated_outfits = false;
        st.hovering_native_outfit = false;
        st.previewing_naked = false;
        st.pre_preview_worn.clear();
        st.post_exit_checks.clear();
        st.queue.retain(|op| !matches!(op, PendingOp::StripAll { .. }));
    }
}

pub fn on_wardrobe_exit(now_ms: u64) {
    if let Ok(mut st) = STATE.lock() {
        st.outfits_session_marked = false;
        st.live_row = None;
        st.user_navigated_outfits = false;
        if st.committed_naked {
            st.previewing_naked = false;
            st.pre_preview_worn.clear();
            // Guard against the game's Wardrobe-exit script re-applying the last native outfit.
            st.post_exit_checks = vec![
                now_ms.saturating_add(150),
                now_ms.saturating_add(450),
                now_ms.saturating_add(900),
                now_ms.saturating_add(1600),
                now_ms.saturating_add(2600),
                now_ms.saturating_add(3800),
            ];
            tracing::info!("vi_body [naked]: Wardrobe exited while Naked equipped; post-exit keep-naked guard armed");
        } else if st.previewing_naked {
            st.previewing_naked = false;
            if !st.pre_preview_worn.is_empty() {
                st.queue.clear();
                st.queue.push_back(PendingOp::RestoreSnapshot {
                    retries: 0,
                    run_after_ms: now_ms.saturating_add(80),
                });
            }
        }
    }
    NEED_DISCOVER.store(false, Ordering::Release);
}

pub fn on_outfits_back_or_exit(is_exit: bool, now_ms: u64) {
    if is_exit {
        on_wardrobe_exit(now_ms);
        return;
    }
    // Pressing Back from top-level OUTFITS exits Wardrobe; pressing Back from Saved Outfits
    // returns to OUTFITS. Either way, restore uncommitted preview OR arm keep-naked verification.
    if let Ok(mut st) = STATE.lock() {
        if st.committed_naked {
            st.post_exit_checks = vec![
                now_ms.saturating_add(150),
                now_ms.saturating_add(450),
                now_ms.saturating_add(900),
                now_ms.saturating_add(1600),
                now_ms.saturating_add(2600),
                now_ms.saturating_add(3800),
            ];
        } else if st.previewing_naked {
            st.previewing_naked = false;
            if !st.pre_preview_worn.is_empty() {
                st.queue.clear();
                st.queue.push_back(PendingOp::RestoreSnapshot {
                    retries: 0,
                    run_after_ms: now_ms.saturating_add(80),
                });
            }
        }
    }
}

pub fn on_outfits_focus(idx: usize, now_ms: u64) {
    if !TAB_BAR_VISIBLE.load(Ordering::Acquire) {
        // Inside a submenu (e.g. Saved Outfits): never hijack submenu row indices.
        return;
    }
    let cached = STATE.lock().ok().and_then(|s| s.live_row);
    let live = verify_or_rediscover_live_row(cached);

    let mut st = STATE.lock().unwrap_or_else(|e| e.into_inner());
    st.focused_idx = idx;

    let Some(row) = live else {
        // Not currently on the top-level OUTFITS list (e.g. inside Saved Outfits).
        return;
    };

    // Guard against auto-stripping on frame 0 if the Xbox title places `Naked` at index 0 on Wardrobe open.
    let initial_open_grace =
        idx == 0 && !st.user_navigated_outfits && now_ms.saturating_sub(st.outfits_visible_at_ms) < 400;
    if idx != 0 || now_ms.saturating_sub(st.outfits_visible_at_ms) >= 400 {
        st.user_navigated_outfits = true;
    }

    if idx == row.row_idx {
        st.hovering_native_outfit = false;
        if initial_open_grace {
            return;
        }
        if !st.previewing_naked && !st.committed_naked {
            if let Some(pp) = rva::local_player_ped() {
                st.pre_preview_worn = worn(pp)
                    .into_iter()
                    .filter(|p| FULL_NAKED_STRIP.contains(&p.slot))
                    .collect();
            }
        }
        st.previewing_naked = true;
        st.queue.clear();
        st.queue.push_back(PendingOp::StripAll {
            retries: 0,
            run_after_ms: now_ms,
            label: "preview",
        });
    } else {
        // Moving focus to any native outfit lets the game's own native outfit preview take over.
        st.hovering_native_outfit = true;
        if st.previewing_naked {
            st.previewing_naked = false;
            st.queue.retain(|op| !matches!(op, PendingOp::StripAll { .. }));
        }
    }
}

/// Handles Select (`A` / `Enter` / click) on Tab `0` (`OUTFITS`).
/// Returns `true` ONLY when the player selected our `Naked` row (so caller swallows the event and
/// stays on `OUTFITS` instead of drilling into a fake sub-menu).
pub fn on_outfits_select(ev_idx: Option<usize>, now_ms: u64) -> bool {
    if !TAB_BAR_VISIBLE.load(Ordering::Acquire) {
        // Inside a submenu (e.g. Saved Outfits): selecting a saved outfit clears Naked and passes through.
        on_other_clothing_selected();
        return false;
    }
    let cached = STATE.lock().ok().and_then(|s| s.live_row);
    let live = verify_or_rediscover_live_row(cached);

    let mut st = STATE.lock().unwrap_or_else(|e| e.into_inner());
    let idx = ev_idx.filter(|&i| i < 128).unwrap_or(st.focused_idx);

    let is_naked = live.is_some_and(|r| idx == r.row_idx);
    if !is_naked {
        // Player selected a native outfit (or Saved Outfits): clear committed Naked state and pass through!
        if st.committed_naked {
            st.committed_naked = false;
            st.need_label_refresh = true;
            DESIRED_HASH.store(TXT_OUTFIT_NAKED, Ordering::Release);
        }
        st.previewing_naked = false;
        st.pre_preview_worn.clear();
        st.post_exit_checks.clear();
        st.queue.retain(|op| !matches!(op, PendingOp::StripAll { .. }));
        return false;
    }

    // Debounce: the Xbox title fires both `EV_ITEM_SELECTED` and `EV_SCREEN_HOTKEY(Select)` on one press.
    if now_ms.saturating_sub(st.last_select_ms) < 180 {
        return true;
    }
    st.last_select_ms = now_ms;
    st.committed_naked = true;
    st.hovering_native_outfit = false;
    st.previewing_naked = false;
    st.pre_preview_worn.clear();
    st.post_exit_checks.clear();
    st.queue.clear();
    st.queue.push_back(PendingOp::StripAll {
        retries: 0,
        run_after_ms: now_ms,
        label: "equip",
    });
    st.queue.push_back(PendingOp::StripAll {
        retries: 0,
        run_after_ms: now_ms.saturating_add(350),
        label: "equip-verify",
    });
    DESIRED_HASH.store(TXT_OUTFIT_NAKED_EQ, Ordering::Release);
    st.need_label_refresh = true;
    tracing::info!("vi_body [naked]: player equipped 'Naked' from Wardrobe -> OUTFITS (idx={idx})");
    true
}

/// Patches the live `Naked` row's hash between `TXT_OUTFIT_NAKED` (`"Naked"`) and
/// `TXT_OUTFIT_NAKED_EQ` (`"Naked [Equipped]"`) and pushes a live UI refresh under the natives lock.
fn refresh_naked_row_label_locked(b: usize, row: LiveNakedRow) {
    let want_h = DESIRED_HASH.load(Ordering::Acquire);
    if read_safe::<u64>(row.addr) != Some(row.expected_hdr) {
        return;
    }
    let mut wrote = false;
    for wi in 0..64 {
        if (row.word_mask & (1u64 << wi)) == 0 {
            continue;
        }
        let field_addr = row.addr + wi * 4;
        if let Some(cur) = read_safe::<u32>(field_addr) {
            if is_naked_hash(cur) && cur != want_h {
                unsafe { (field_addr as *mut u32).write_unaligned(want_h) };
                if wardrobe_studio::have_refresh_field() {
                    unsafe {
                        let f: extern "win64" fn(u32, usize) =
                            std::mem::transmute(b + RVA_UI_REFRESH_FIELD);
                        f(SHOP_ROOT, field_addr);
                    }
                }
                wrote = true;
            }
        }
    }
    if wrote {
        if wardrobe_studio::have_refresh_object() {
            unsafe {
                let f: extern "win64" fn(u32, usize) =
                    std::mem::transmute(b + RVA_UI_REFRESH_OBJECT);
                f(SHOP_ROOT, row.addr);
            }
        }
        if wardrobe_studio::have_list_changed() && is_valid_ptr(row.list_obj) {
            unsafe {
                let f: extern "win64" fn(u32, usize, u32) =
                    std::mem::transmute(b + RVA_UI_LIST_CHANGED);
                f(SHOP_ROOT, row.list_obj, row.row_idx as u32);
            }
        }
    }
}

/// Script-thread 60 Hz tick (called from `wardrobe_studio::tick` inside `scrThread::UpdateAll`).
pub fn tick(now_ms: u64, in_wardrobe: bool, cur_tab: u32, on_body_tab: bool) {
    let b = base();
    if b == 0 {
        return;
    }

    // 1. Lazily discover the exact live row index of `Naked` while Wardrobe Tab 0 (`OUTFITS`) is open.
    if in_wardrobe && cur_tab == 0 {
        let need_scan = NEED_DISCOVER.load(Ordering::Acquire)
            || STATE.try_lock().is_ok_and(|s| s.live_row.is_none());
        if need_scan && now_ms.saturating_sub(LAST_DISCOVER_MS.load(Ordering::Relaxed)) >= 120 {
            LAST_DISCOVER_MS.store(now_ms, Ordering::Release);
            let ctx = current_script_ctx();
            if ctx != 0 {
                if let Some(hit) = scan_shop_root_for_naked(ctx) {
                    NEED_DISCOVER.store(false, Ordering::Release);
                    if let Ok(mut st) = STATE.lock() {
                        let first_time = st.live_row.map(|r| r.row_idx) != Some(hit.row_idx);
                        st.live_row = Some(hit);
                        if st.committed_naked {
                            DESIRED_HASH.store(TXT_OUTFIT_NAKED_EQ, Ordering::Release);
                            st.need_label_refresh = true;
                        }
                        if first_time {
                            tracing::info!(
                                "vi_body [naked]: located 'Naked' row in Outfits at index {}/{} (elem={:#x}, list={:#x})",
                                hit.row_idx,
                                hit.total_rows,
                                hit.addr,
                                hit.list_obj,
                            );
                        }
                    }
                }
            }
        }
    }

    // 2. Keep-naked watchdog while in `BODY STUDIO` (or on `OUTFITS` while not previewing a native
    //    outfit) + promote any due post-Wardrobe-exit verification pass.
    let (due_op, label_row, snapshot_for_restore) = {
        let Ok(mut st) = STATE.lock() else { return };

        if st.committed_naked && !st.post_exit_checks.is_empty() {
            if let Some(pos) = st.post_exit_checks.iter().position(|&t| now_ms >= t) {
                st.post_exit_checks.remove(pos);
                st.queue.push_back(PendingOp::StripAll {
                    retries: 0,
                    run_after_ms: now_ms,
                    label: "post-exit",
                });
            }
        }

        let enforce_in_wardrobe = st.committed_naked
            && in_wardrobe
            && (on_body_tab || (cur_tab == 0 && !st.hovering_native_outfit));
        if enforce_in_wardrobe
            && st.queue.is_empty()
            && now_ms.saturating_sub(st.last_watchdog_ms) >= 180
        {
            st.last_watchdog_ms = now_ms;
            let targets = target_peds_for_player();
            let any_clothed = targets
                .iter()
                .any(|&(ped, _)| worn(ped).iter().any(|p| FULL_NAKED_STRIP.contains(&p.slot)));
            if any_clothed {
                st.queue.push_back(PendingOp::StripAll {
                    retries: 0,
                    run_after_ms: now_ms,
                    label: if on_body_tab { "body-tab-watchdog" } else { "outfits-watchdog" },
                });
            }
        }

        let op = match st.queue.front().copied() {
            Some(PendingOp::StripAll { run_after_ms, .. }) if now_ms >= run_after_ms => st.queue.pop_front(),
            Some(PendingOp::RestoreSnapshot { run_after_ms, .. }) if now_ms >= run_after_ms => st.queue.pop_front(),
            _ => None,
        };
        let snap = if matches!(op, Some(PendingOp::RestoreSnapshot { .. })) {
            Some(st.pre_preview_worn.clone())
        } else {
            None
        };
        let lbl_row = if st.need_label_refresh && in_wardrobe && cur_tab == 0 {
            st.need_label_refresh = false;
            st.live_row
        } else {
            None
        };
        (op, lbl_row, snap)
    };

    if due_op.is_none() && label_row.is_none() {
        return;
    }
    if current_script_ctx() == 0 || !wardrobe_studio::have_natives_unlock() {
        // Put the op back so it runs once the script context is live.
        if let Some(op) = due_op {
            if let Ok(mut st) = STATE.lock() {
                st.queue.push_front(op);
            }
        }
        return;
    }

    // 3. Execute atomic strip/restore and/or live row label refresh under the recursive natives lock.
    let mut requeue: Option<PendingOp> = None;
    let mut clear_snapshot = false;

    unsafe {
        let lock: extern "win64" fn(usize) = std::mem::transmute(b + rva::RVA_LOCK);
        let unlock: extern "win64" fn(usize) = std::mem::transmute(b + rva::RVA_UNLOCK);
        lock(b + rva::RVA_NATIVES_LOCK);

        if let Some(row) = label_row {
            wardrobe_studio::set_in_our_refresh(true);
            refresh_naked_row_label_locked(b, row);
            wardrobe_studio::set_in_our_refresh(false);
        }

        match due_op {
            Some(PendingOp::StripAll { retries, label, .. }) => {
                let targets = target_peds_for_player();
                let mut busy = false;
                let mut waiting_stream = false;
                let mut applied_peds = 0usize;
                let mut total_steps = 0usize;
                for (ped, slot) in targets {
                    let (steps, need_stream) = build_strip_steps(ped, slot);
                    if need_stream {
                        waiting_stream = true;
                        request_preload_for_ped(ped, slot);
                    }
                    if steps.is_empty() {
                        continue;
                    }
                    match put_pieces_atomic(ped, &steps) {
                        Ok(()) => {
                            applied_peds += 1;
                            total_steps += steps.len();
                        }
                        Err(3) => {
                            busy = true;
                        }
                        Err(code) => {
                            tracing::warn!(
                                "vi_body [naked]: put_pieces_atomic({label}) failed on ped={ped:#x} slot={:?} err={code}",
                                slot
                            );
                        }
                    }
                }
                if applied_peds > 0 {
                    tracing::info!(
                        "vi_body [naked]: {label} stripped {total_steps} piece step(s) across {applied_peds} ped(s)"
                    );
                }
                if (busy || waiting_stream) && retries < 16 {
                    requeue = Some(PendingOp::StripAll {
                        retries: retries + 1,
                        run_after_ms: now_ms.saturating_add(if busy { 75 } else { 180 }),
                        label,
                    });
                }
            }
            Some(PendingOp::RestoreSnapshot { retries, .. }) => {
                if let Some(ref snap) = snapshot_for_restore {
                    let targets = target_peds_for_player();
                    let mut busy = false;
                    let mut restored = 0usize;
                    for (ped, _) in targets {
                        let cur = worn(ped);
                        let mut steps = Vec::new();
                        for p in snap {
                            if !cur.iter().any(|c| c.item == p.item && c.slot == p.slot)
                                && item_def_exists(p.item)
                            {
                                steps.push(Step {
                                    item: p.item,
                                    variant: if p.variant != 0 { p.variant } else { BASE_VARIANT },
                                    add: true,
                                });
                            }
                        }
                        if steps.is_empty() {
                            continue;
                        }
                        match put_pieces_atomic(ped, &steps) {
                            Ok(()) => restored += 1,
                            Err(3) => busy = true,
                            Err(code) => {
                                tracing::warn!(
                                    "vi_body [naked]: restore snapshot failed on ped={ped:#x} err={code}"
                                );
                            }
                        }
                    }
                    if restored > 0 {
                        tracing::info!(
                            "vi_body [naked]: restored pre-preview outfit ({} piece(s)) on {restored} ped(s)",
                            snap.len()
                        );
                    }
                    if busy && retries < 14 {
                        requeue = Some(PendingOp::RestoreSnapshot {
                            retries: retries + 1,
                            run_after_ms: now_ms.saturating_add(75),
                        });
                    } else {
                        clear_snapshot = true;
                    }
                }
            }
            None => {}
        }

        unlock(b + rva::RVA_NATIVES_LOCK);
    }

    if requeue.is_some() || clear_snapshot {
        if let Ok(mut st) = STATE.lock() {
            if clear_snapshot {
                st.pre_preview_worn.clear();
            }
            if let Some(op) = requeue {
                let allow = match op {
                    PendingOp::StripAll { .. } => st.previewing_naked || st.committed_naked,
                    PendingOp::RestoreSnapshot { .. } => true,
                };
                if allow {
                    st.queue.push_front(op);
                }
            }
        }
    }
}
