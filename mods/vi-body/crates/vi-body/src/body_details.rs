//! native in-game GPU Skin Overlays (Cellulite, Stretchmarks, Tanlines) & 3D Body Hair Color/Length hooks.
//!
//! 100% native engine integration verified directly against `game_scarlett_master.exe` (1.0.2.1),
//! `skin_overlays.json`, `hair_tables.json`, and `packs.rpf`:
//! - `RVA_STREAM_SKIN_OV_BATCH` (`0x0278_AA20`): injects active Zone 1 (upper) / Zone 2 (lower)
//!   skin-overlay preset hashes into the game's streaming batch so all mask/normal textures load
//!   automatically without touching any game files.
//! - `RVA_COLLECT_SKIN_OVERLAYS` (`0x027B_EDF0`) + `RVA_BUILD_SKIN_OVERLAYS` (`0x027B_F6C0`) and
//!   alt path `RVA_COLLECT_SKIN_OVERLAYS_ALT` (`0x00FA_1350`) + `RVA_BUILD_SKIN_OVERLAYS_ALT`
//!   (`0x00FA_1B30`): appends active `(preset_hash, opacity_0_to_100)` pairs to the game's GPU skin
//!   overlay descriptor builder (`PS_DeferredPedTexturedNC`).
//! - `RVA_RESOLVE_STRAND_HAIR` (`0x053F_FD00`): overrides `color_set_hash` and `length_preset_hash`
//!   for native 3D pubic hair (`0x8C8F_5410` / `0xA228_CC57`) and armpit hair (`0x13CF_4B00`)
//!   with verified `hair_tables.json` `colour_sets` & `Shave_Bodyhair_001..003` hashes.

use std::cell::Cell;
use std::sync::atomic::{AtomicU32, AtomicU64, AtomicUsize, Ordering};

use body_core::{
    ArmpitHairStyle, BodyDetails, CharacterSlot, PubicHairStyle, StretchmarksStyle, TanlinesStyle,
};

use crate::detour;
use crate::rva::{self, base, is_valid_ptr, rd};
use crate::state;

// --- Verified native `skin_overlays.json` preset hashes ---
// Cellulite (zone=2, mode=6, tile=0 pure tangent-normal dimpling on thighs/butt/hips)
const OV_CELLULITE_FULL: u32 = 0xA4C3_F474;

// Stretchmarks (mode=6, tile=0 pure tangent-normal rippled lines)
const OV_STRETCH_HIPS_THIGHS: u32 = 0x4AEC_C0C7; // zone=2 outer thighs & hips
const OV_STRETCH_UPPER_HIPS: u32 = 0x891E_BD2A;  // zone=2 upper hip / glute side patches
const OV_STRETCH_UPPER_TORSO: u32 = 0xAD9C_3CA0; // zone=1 upper belly / torso

// Tanlines (mode=4 chromophore melanin/hemoglobin shifts, paired zone=1 upper + zone=2 lower)
const OV_TAN_BIKINI_UP: u32 = 0x0C03_6957;
const OV_TAN_HALTER_UP: u32 = 0xE78D_A06C;
const OV_TAN_TANK_UP: u32 = 0x9FF7_9141;
const OV_TAN_CROP_UP: u32 = 0x232E_8B0E;
const OV_TAN_SUNBURN_UP: u32 = 0x067A_92B8;

const OV_TAN_BIKINI_LO: u32 = 0x033A_DABF;
const OV_TAN_SHORTS_LO: u32 = 0xB450_62AE;
const OV_TAN_SUNBURN_LO: u32 = 0x0858_D3DA;

// Body Oil (mode=7 native skin-roughness overlay in `ped_standard_skin` / `ped_standard_head`).
// `0x9E0C_FF2E` (zone=1 upper) and `0x33C3_BE42` (zone=0 head) use material `0xAFE5_8A31` with
// retail `peds_loose.ttpf` mirror-gloss roughness map `0x37A5_9AD2_8D73_8CAD` (mean 0.028).
// `0x8542_9D5C` (zone=2 lower) uses `0x2CD2_D134_1598_A63E` (mean 0.180), which `hook_pack_mode7_overlays`
// upgrades to the live cached `0x37A5_9AD2_8D73_8CAD` handle for a seamless full-body sheen.
const OV_OIL_HEAD: u32 = 0x33C3_BE42;
const OV_OIL_UPPER: u32 = 0x9E0C_FF2E;
const OV_OIL_LOWER: u32 = 0x8542_9D5C;

// --- Verified native 3D strand body-hair wardrobe slots, items & shave-length presets ---
pub const SLOT_GENITALHAIR: u32 = 0x8C8F_5410;
pub const SLOT_BODYHAIR: u32 = 0xA228_CC57;
pub const SLOT_ARMPITHAIR: u32 = 0x13CF_4B00;

// Female (`fr1`) pubic & armpit hair items
pub const ITEM_FR1_PUBIC_LIGHT: u32 = 0x7E84_3F4D;   // genitalhairfull_fr1_003_curly_light_full (cat 0x8C8F5410)
pub const ITEM_FR1_PUBIC_NATURAL: u32 = 0x1058_A252; // bodyhairgenitals_fr1_000_curly_thick_full (cat 0xA228CC57)
pub const ITEM_FR1_PUBIC_ALT_NAT: u32 = 0x87F5_8D72; // bodyhairgenitals_fr1_000_curly_thick_full alt
pub const ITEM_FR1_PUBIC_FULL: u32 = 0x3ABE_D547;    // genitalhairfull_fr1_000_curly_thick_full (cat 0x8C8F5410)
pub const ITEM_FR1_ARMPIT: u32 = 0x86E0_5E94;        // armpithairfull_fr1_000_straight_regular_full (cat 0x13CF4B00)

// Male (`mr1`) pubic & armpit hair items
pub const ITEM_MR1_PUBIC_STOCK: u32 = 0x7697_8833;   // genitalhairfull_mr1_000_curly_thick_full (Jason stock)
pub const ITEM_MR1_PUBIC_LIGHT: u32 = 0xAB81_1A72;   // genitalhairfull_mr1_002_curly_regular_full
pub const ITEM_MR1_PUBIC_FULL: u32 = 0x5A0A_328B;    // genitalhairfull_mr1_000_curly_thick_full
pub const ITEM_MR1_ARMPIT_LIGHT: u32 = 0xE63D_C4EA;  // armpithairfull_mr1_001_straight_light_full
pub const ITEM_MR1_ARMPIT_REG: u32 = 0xC248_9EF6;    // armpithairfull_mr1_000_straight_regular_full
pub const ITEM_MR1_ARMPIT_THICK: u32 = 0x1AD1_D11A;  // armpithairfull_mr1_002_straight_thick_full

// Native `hair_tables.json` `length_presets` (`Shave_Bodyhair_001..002`), `lod_presets`, and matmap fallback.
const LEN_SHAVE_BODYHAIR_001: u32 = 0xF65A_C7C8; // shortest / stubble
const LEN_SHAVE_BODYHAIR_002: u32 = 0xA79C_2A4C; // medium / light

const LOD_BODYHAIR: u32 = 0xA228_CC57; // BodyHair (TargetThickness 0.25)
const LOD_BEARD: u32 = 0x44D2_709F;    // Beard (TargetThickness 0.50, DistanceCutoff 100)
const LOD_DEFAULT: u32 = 0xE4DF_46D5;  // Default (TargetThickness 1.50, DistanceCutoff 100)
const MATMAP_SHORT_LOWGLOSS: u32 = 0x5DA7_7A20; // verified matmap on Lucia's working pubic hair 0x1058a252
const FALLBACK_HAIR_COLOR: u32 = 0xCBD4_7BDB;   // Dark Brown fallback if head hair hasn't resolved yet

// Verified retail `CSkinTone` (`27a7a4ef`, wardrobe tag `0x0D6D_E047`) hashes from `data.rpf` / live logs.
// IMPORTANT: Never overwrite `[out_obj + 0x2D4]` (`CSkinTone`) on a ped — Mode 5 overlays (including
// areola/nipple pigmentation) evaluate against the ped's real `CSkinTone`, so replacing Vicky's
// `0xEFA5_445E` with Mandy's `0xC957_5610` turns her brown nipples red! Instead we read the ped's
// untouched `[melanin, melanin_blend, hemoglobin]` via `0x1427BE5E0` + `0x1427BE570` (`0x141922500`)
// and compute a calibrated Mode 4 `delta_chromo` that produces the exact same warm golden-bronze
// `skinalbedolut` ratio on top of each character's own skin tone while leaving nipples 100% untouched.
const SKIN_TONE_MANDY: u32 = 0xC957_5610;   // [0.115, 0.000, 0.130]
const SKIN_TONE_VICKY: u32 = 0xEFA5_445E;   // [0.169, 1.000, 0.002]
const SKIN_TONE_DEFAULT: u32 = 0xAC23_15DA; // [0.080, 0.000, 0.130] (engine fallback)

// Per-character packed `BodyDetails` (57-bit lock-free atomic snapshot, index 0..3 = Mandy/Vicky/Lucia/Jason).
static DESIRED_PACKED: [AtomicU64; 4] = [
    AtomicU64::new(0),
    AtomicU64::new(0),
    AtomicU64::new(0),
    AtomicU64::new(0),
];
// Live observed `[out_obj + 0x2D4]` `CSkinTone` hash per slot (read-only capture for Lucia/Jason).
static LAST_SKIN_TONE: [AtomicU32; 4] = [
    AtomicU32::new(0),
    AtomicU32::new(0),
    AtomicU32::new(0),
    AtomicU32::new(0),
];
static HEAD_HAIR_COLOR: [AtomicU32; 4] = [
    AtomicU32::new(0),
    AtomicU32::new(0),
    AtomicU32::new(0),
    AtomicU32::new(0),
];
static HEAD_HAIR_MATMAP: [AtomicU32; 4] = [
    AtomicU32::new(0),
    AtomicU32::new(0),
    AtomicU32::new(0),
    AtomicU32::new(0),
];

static ORIG_STREAM_SKIN_OV_BATCH: AtomicUsize = AtomicUsize::new(0);
static ORIG_COLLECT_SKIN_OVERLAYS: AtomicUsize = AtomicUsize::new(0);
static ORIG_BUILD_SKIN_OVERLAYS: AtomicUsize = AtomicUsize::new(0);
static ORIG_COLLECT_SKIN_OVERLAYS_ALT: AtomicUsize = AtomicUsize::new(0);
static ORIG_BUILD_SKIN_OVERLAYS_ALT: AtomicUsize = AtomicUsize::new(0);
static ORIG_PACK_MODE4_OVERLAYS: AtomicUsize = AtomicUsize::new(0);
static ORIG_PACK_MODE7_OVERLAYS: AtomicUsize = AtomicUsize::new(0);
static ORIG_UPDATE_PED_SHADER_INSTANCE: AtomicUsize = AtomicUsize::new(0);
static ORIG_RESOLVE_STRAND_HAIR: AtomicUsize = AtomicUsize::new(0);

static LOG_SKINOV_STREAM_BUDGET: AtomicU32 = AtomicU32::new(12);
static LOG_SKINOV_BUILD_BUDGET: AtomicU32 = AtomicU32::new(24);
static LOG_SKINOV_TONE_BUDGET: [AtomicU32; 4] = [
    AtomicU32::new(4),
    AtomicU32::new(4),
    AtomicU32::new(4),
    AtomicU32::new(4),
];
static LOG_SKINOV_TAN_BUDGET: [AtomicU32; 4] = [
    AtomicU32::new(6),
    AtomicU32::new(6),
    AtomicU32::new(6),
    AtomicU32::new(6),
];
static LOG_SKINOV_OIL_BUDGET: [AtomicU32; 4] = [
    AtomicU32::new(6),
    AtomicU32::new(6),
    AtomicU32::new(6),
    AtomicU32::new(6),
];
static LOG_SWEAT_BUDGET: [AtomicU32; 4] = [
    AtomicU32::new(4),
    AtomicU32::new(4),
    AtomicU32::new(4),
    AtomicU32::new(4),
];
static LOG_PUBIC_BUDGET: AtomicU32 = AtomicU32::new(24);
static LOG_ARMPIT_BUDGET: AtomicU32 = AtomicU32::new(24);

thread_local! {
    /// Active `CharacterSlot` index (`0..=3`, or `u8::MAX` if untracked) while inside
    /// `CollectSkinOverlays` -> `BuildSkinOverlays`.
    static CURRENT_SKINOV_SLOT: Cell<u8> = const { Cell::new(u8::MAX) };
    /// Per-build live bindless handle of the retail mirror-gloss roughness map
    /// `0x37A5_9AD2_8D73_8CAD` (mean 0.028). Reset on every `CollectSkinOverlays` /
    /// `CollectSkinOverlaysAlt` entry so Zone 2 (`OV_OIL_LOWER`) shares Zone 0/1's
    /// guaranteed-resident handle without ever caching a stale handle across builds.
    static CURRENT_GLOSS_OIL_HANDLE: Cell<u32> = const { Cell::new(0) };
}

#[repr(C)]
struct SliceU32 {
    ptr: *const u32,
    len: u32,
    _pad: u32,
}

#[repr(C)]
struct AtArrU32 {
    cap: u32,
    count: u32,
    data: *const u32,
}

#[repr(C)]
struct AtArrI32 {
    cap: u32,
    count: u32,
    data: *const i32,
}

#[repr(C)]
struct HairResolveOut {
    color_set_hash: u32,     // +0x00
    matmap_hash: u32,        // +0x04
    cat_hash: u32,           // +0x08
    length_preset_hash: u32, // +0x0C
    parent_idx: u8,          // +0x10
    flag_11: u8,             // +0x11
    pad_12: u8,              // +0x12
    flags_13: u8,            // +0x13
}

#[inline]
fn slot_idx(slot: CharacterSlot) -> usize {
    match slot {
        CharacterSlot::Mandy => 0,
        CharacterSlot::Vicky => 1,
        CharacterSlot::Lucia => 2,
        CharacterSlot::Jason => 3,
    }
}

#[inline]
fn slot_from_idx(idx: u8) -> Option<CharacterSlot> {
    match idx {
        0 => Some(CharacterSlot::Mandy),
        1 => Some(CharacterSlot::Vicky),
        2 => Some(CharacterSlot::Lucia),
        3 => Some(CharacterSlot::Jason),
        _ => None,
    }
}

/// Refreshes the lock-free atomic `BodyDetails` snapshots from `state` on every script tick.
pub fn update_desired_details() {
    let enabled = state::is_enabled();
    for slot in CharacterSlot::ALL {
        let bits = if enabled {
            state::effective_preset(slot)
                .map(|p| p.details.pack_u64())
                .unwrap_or(0)
        } else {
            0
        };
        DESIRED_PACKED[slot_idx(slot)].store(bits, Ordering::Release);
    }
}

#[inline]
pub fn desired_details(slot: CharacterSlot) -> BodyDetails {
    BodyDetails::unpack_u64(DESIRED_PACKED[slot_idx(slot)].load(Ordering::Acquire))
}

#[inline]
pub fn is_body_hair_item(item: u32) -> bool {
    matches!(
        item,
        ITEM_FR1_PUBIC_LIGHT
            | ITEM_FR1_PUBIC_NATURAL
            | ITEM_FR1_PUBIC_ALT_NAT
            | ITEM_FR1_PUBIC_FULL
            | ITEM_FR1_ARMPIT
            | ITEM_MR1_PUBIC_STOCK
            | ITEM_MR1_PUBIC_LIGHT
            | ITEM_MR1_PUBIC_FULL
            | ITEM_MR1_ARMPIT_LIGHT
            | ITEM_MR1_ARMPIT_REG
            | ITEM_MR1_ARMPIT_THICK
    )
}

#[inline]
fn is_pubic_hair_item(item: u32) -> bool {
    matches!(
        item,
        ITEM_FR1_PUBIC_LIGHT
            | ITEM_FR1_PUBIC_NATURAL
            | ITEM_FR1_PUBIC_ALT_NAT
            | ITEM_FR1_PUBIC_FULL
            | ITEM_MR1_PUBIC_STOCK
            | ITEM_MR1_PUBIC_LIGHT
            | ITEM_MR1_PUBIC_FULL
    )
}

#[inline]
fn is_armpit_hair_item(item: u32) -> bool {
    matches!(
        item,
        ITEM_FR1_ARMPIT | ITEM_MR1_ARMPIT_LIGHT | ITEM_MR1_ARMPIT_REG | ITEM_MR1_ARMPIT_THICK
    )
}

/// Resolves the target native wardrobe item (if any) for a character's pubic hair style.
pub fn target_pubic_hair_item(slot: CharacterSlot, style: PubicHairStyle) -> Option<u32> {
    if slot.is_male() {
        match style {
            PubicHairStyle::Default | PubicHairStyle::Shaved => None,
            PubicHairStyle::Light => Some(ITEM_MR1_PUBIC_LIGHT),
            PubicHairStyle::Natural => Some(ITEM_MR1_PUBIC_STOCK),
            PubicHairStyle::FullBush => Some(ITEM_MR1_PUBIC_FULL),
        }
    } else {
        match style {
            PubicHairStyle::Default | PubicHairStyle::Shaved => None,
            PubicHairStyle::Light => Some(ITEM_FR1_PUBIC_LIGHT),
            PubicHairStyle::Natural => Some(ITEM_FR1_PUBIC_NATURAL),
            PubicHairStyle::FullBush => Some(ITEM_FR1_PUBIC_FULL),
        }
    }
}

/// Resolves the target native wardrobe item (if any) for a character's armpit hair style.
pub fn target_armpit_hair_item(slot: CharacterSlot, style: ArmpitHairStyle) -> Option<u32> {
    if slot.is_male() {
        match style {
            ArmpitHairStyle::Default | ArmpitHairStyle::Shaved => None,
            ArmpitHairStyle::Stubble | ArmpitHairStyle::Light => Some(ITEM_MR1_ARMPIT_LIGHT),
            ArmpitHairStyle::Regular => Some(ITEM_MR1_ARMPIT_REG),
            ArmpitHairStyle::Thick => Some(ITEM_MR1_ARMPIT_THICK),
        }
    } else {
        match style {
            ArmpitHairStyle::Default | ArmpitHairStyle::Shaved => None,
            ArmpitHairStyle::Stubble
            | ArmpitHairStyle::Light
            | ArmpitHairStyle::Regular
            | ArmpitHairStyle::Thick => Some(ITEM_FR1_ARMPIT),
        }
    }
}

/// Resolves optional `Shave_Bodyhair_001..003` length preset hash for armpit hair density scaling.
/// NOTE: `Regular` and `Thick` intentionally leave `length_preset_hash = 0` (full native unshaved
/// strands!) because `Shave_Bodyhair_001..003` are shave-trim masks that shorten/clear strands.
fn target_armpit_length_hash(slot: CharacterSlot, style: ArmpitHairStyle) -> u32 {
    if slot.is_male() {
        match style {
            ArmpitHairStyle::Stubble => LEN_SHAVE_BODYHAIR_001,
            _ => 0,
        }
    } else {
        match style {
            ArmpitHairStyle::Stubble => LEN_SHAVE_BODYHAIR_001,
            ArmpitHairStyle::Light => LEN_SHAVE_BODYHAIR_002,
            ArmpitHairStyle::Regular | ArmpitHairStyle::Thick => 0,
            _ => 0,
        }
    }
}

/// Resolves `lod_presets` thickness category for armpit hair styles so `0x13CF_4B00` (which the game's
/// `0x1453FFD41` category switch leaves unset!) renders with clear, style-appropriate strand thickness.
fn target_armpit_lod_hash(style: ArmpitHairStyle) -> u32 {
    match style {
        ArmpitHairStyle::Default | ArmpitHairStyle::Shaved => 0,
        ArmpitHairStyle::Stubble | ArmpitHairStyle::Light => LOD_BODYHAIR,
        ArmpitHairStyle::Regular => LOD_BEARD,
        ArmpitHairStyle::Thick => LOD_DEFAULT,
    }
}

/// Reads the live runtime `[melanin, melanin_blend, hemoglobin]` triple for `tone_hash` from
/// the game's `CSkinTone` (`0x1427BE5E0`) and `CSkinBase` (`0x1427BE570`) tables, matching `0x141922500`.
fn read_live_skin_chromo(tone_hash: u32) -> Option<[f32; 3]> {
    let b = base();
    if b == 0 || tone_hash == 0 {
        return None;
    }
    let lookup_tone: unsafe extern "system" fn(u32) -> usize =
        unsafe { std::mem::transmute(b + rva::RVA_LOOKUP_SKIN_TONE_RECORD) };
    let lookup_base: unsafe extern "system" fn(u32) -> usize =
        unsafe { std::mem::transmute(b + rva::RVA_LOOKUP_SKIN_BASE_RECORD) };
    let tone_ptr = unsafe { lookup_tone(tone_hash) };
    if !is_valid_ptr(tone_ptr) {
        return None;
    }
    let base_id = unsafe { rd::<u32>(tone_ptr + 0x20) }?;
    let base_ptr = unsafe { lookup_base(base_id) };
    if !is_valid_ptr(base_ptr) {
        return None;
    }
    let b_mel = unsafe { rd::<f32>(base_ptr + 0x28) }?;
    let b_blend = unsafe { rd::<f32>(base_ptr + 0x2C) }?;
    let b_hemo = unsafe { rd::<f32>(base_ptr + 0x30) }?;
    let d_mel = unsafe { rd::<f32>(tone_ptr + 0x24) }?;
    let d_blend = unsafe { rd::<f32>(tone_ptr + 0x28) }?;
    let d_hemo = unsafe { rd::<f32>(tone_ptr + 0x2C) }?;
    if !b_mel.is_finite()
        || !b_blend.is_finite()
        || !b_hemo.is_finite()
        || !d_mel.is_finite()
        || !d_blend.is_finite()
        || !d_hemo.is_finite()
    {
        return None;
    }
    Some([
        (b_mel + d_mel).clamp(0.0, 1.0),
        (b_blend + d_blend).clamp(0.0, 1.0),
        (b_hemo + d_hemo).clamp(0.0, 1.0),
    ])
}

/// Resolves the character's untouched runtime `(tone_hash, [melanin, melanin_blend, hemoglobin])`.
fn skin_base_chromo_for_slot(slot: CharacterSlot) -> (u32, [f32; 3]) {
    let tone_hash = match slot {
        // Mandy & Vicky share body meshes with ambient NPCs, so pin their proven character hashes.
        CharacterSlot::Mandy => SKIN_TONE_MANDY,
        CharacterSlot::Vicky => SKIN_TONE_VICKY,
        // Lucia & Jason wear protagonist-exclusive body meshes; read live captured `[out_obj + 0x2D4]`.
        CharacterSlot::Lucia | CharacterSlot::Jason => {
            let captured = LAST_SKIN_TONE[slot_idx(slot)].load(Ordering::Relaxed);
            if captured != 0 { captured } else { SKIN_TONE_DEFAULT }
        }
    };
    let fallback = match slot {
        CharacterSlot::Mandy => [0.115, 0.000, 0.130],
        CharacterSlot::Vicky => [0.169, 1.000, 0.002],
        CharacterSlot::Lucia | CharacterSlot::Jason => [0.080, 0.000, 0.130],
    };
    (tone_hash, read_live_skin_chromo(tone_hash).unwrap_or(fallback))
}

/// Calibrated Mode 4 tanline chromophore delta `[d_melanin, d_melanin_blend, d_hemoglobin]` solved
/// directly against retail `skinalbedolut` (`32x16x16`) for the ped's untouched `base_chromo`.
/// - Mandy (`[0.115, 0.000, 0.130]`) -> `[+0.070,  0.000, +0.015]` -> ratio `[0.759, 0.622, 0.521]` (R/B = 1.46)
/// - Vicky (`[0.169, 1.000, 0.002]`) -> `[+0.082, -1.000, +0.080]` -> ratio `[0.764, 0.621, 0.520]` (R/B = 1.47)
/// - Any mid-blend Lucia/Jason tone  -> pulls eumelanin `blend` to `0.0` so tanlines are always warm
///   golden-bronze while leaving `[out_obj + 0x2D4]` (and Mode 5 nipples/areolae) 100% untouched!
fn tanline_delta_for_base(base: [f32; 3]) -> [f32; 3] {
    let [mel, blend, hemo] = base;
    let d_blend = -blend;
    let d_mel = (0.070 + 0.012 * blend - ((mel - 0.20).max(0.0) * 0.12)).clamp(0.045, 0.085);
    let d_hemo = (0.082 - hemo).clamp(0.015, 0.080);
    [d_mel, d_blend, d_hemo]
}

/// Calibrated Mode 4 sunburn chromophore delta solved against retail `skinalbedolut` for `base_chromo`.
fn sunburn_delta_for_base(base: [f32; 3]) -> [f32; 3] {
    let [_mel, blend, hemo] = base;
    let d_blend = -0.80 * blend;
    let d_mel = 0.030 * blend;
    let d_hemo = (0.30 + 0.15 * blend + (0.10 - hemo).max(0.0) * 0.5).clamp(0.28, 0.48);
    [d_mel, d_blend, d_hemo]
}

/// Classifies a worn body piece hash into `(CharacterSlot, zone)` where `zone = 1` (upper) or `2` (lower).
fn classify_body_item(item: u32) -> Option<(CharacterSlot, u8)> {
    if item == rva::MANDY_BODYUPPERS {
        return Some((CharacterSlot::Mandy, 1));
    }
    if item == rva::MANDY_BODYLOWERS {
        return Some((CharacterSlot::Mandy, 2));
    }
    if item == rva::VICKI_BODYUPPERS {
        return Some((CharacterSlot::Vicky, 1));
    }
    if item == rva::VICKI_BODYLOWERS {
        return Some((CharacterSlot::Vicky, 2));
    }
    if rva::LUCIA_BODYUPPERS.contains(&item) {
        return Some((CharacterSlot::Lucia, 1));
    }
    if rva::LUCIA_BODYLOWERS.contains(&item) {
        return Some((CharacterSlot::Lucia, 2));
    }
    if rva::JASON_BODYUPPERS.contains(&item) {
        return Some((CharacterSlot::Jason, 1));
    }
    if rva::JASON_BODYLOWERS.contains(&item) {
        return Some((CharacterSlot::Jason, 2));
    }
    None
}

/// Identifies `CharacterSlot` directly from the `CPedVariation` / request object passed to
/// `CollectSkinOverlays` (`0x1427BEDF0`) and `CollectSkinOverlaysAlt` (`0x140FA1350`).
///
/// Verified against `0x140FA1680`:
/// - Primary worn pieces live at `+0x98` (count) and `+0xA0 + (i/3)*8` (3-per-page `0x28`-stride
///   entries with `item_ptr` at `+0x08` and `item_hash: u32` at `*item_ptr`).
/// - Secondary kit/outfit overrides live at `+0x1FC` (count) and `+0x200` (array of `item_ptr`).
fn identify_slot_from_ped_var(ped_var: usize) -> Option<CharacterSlot> {
    if !is_valid_ptr(ped_var) {
        return None;
    }
    let mut fallback: Option<CharacterSlot> = None;

    // 1. Primary worn pieces (`+0x98` count, `+0xA0` pages)
    if let Some(count) = unsafe { rd::<u32>(ped_var + 0x98) } {
        let n = count.min(400) as usize;
        for i in 0..n {
            let Some(page) = (unsafe { rd::<usize>(ped_var + 0xA0 + (i / 3) * 8) }) else { break };
            let Some(entry_ptr) = (unsafe { rd::<usize>(page + (i % 3) * 0x28 + 8) }) else { continue };
            let Some(item_hash) = (unsafe { rd::<u32>(entry_ptr) }) else { continue };
            if let Some((slot, _)) = classify_body_item(item_hash) {
                if matches!(slot, CharacterSlot::Mandy | CharacterSlot::Vicky) {
                    return Some(slot);
                }
                fallback = Some(slot);
            }
        }
    }
    if fallback.is_some() {
        return fallback;
    }

    // 2. Secondary outfit/kit overrides (`+0x1FC` count, `+0x200` ptr array)
    if let Some(count) = unsafe { rd::<u32>(ped_var + 0x1FC) } {
        let n = count.min(256) as usize;
        if n > 0 {
            if let Some(arr) = unsafe { rd::<usize>(ped_var + 0x200) } {
                if is_valid_ptr(arr) {
                    for i in 0..n {
                        let Some(entry_ptr) = (unsafe { rd::<usize>(arr + i * 8) }) else { continue };
                        let Some(item_hash) = (unsafe { rd::<u32>(entry_ptr) }) else { continue };
                        if let Some((slot, _)) = classify_body_item(item_hash) {
                            if matches!(slot, CharacterSlot::Mandy | CharacterSlot::Vicky) {
                                return Some(slot);
                            }
                            fallback = Some(slot);
                        }
                    }
                }
            }
        }
    }
    fallback
}

/// Collects active `(preset_hash, opacity_0_to_100)` skin overlays for `details`.
/// `zone_filter`: `0` = all zones (for GPU builder), `1` = Zone 1 upper only, `2` = Zone 2 lower only.
fn collect_active_overlays(details: BodyDetails, zone_filter: u8, out: &mut [(u32, i32); 12]) -> usize {
    let mut n = 0usize;
    let mut push = |hash: u32, pct: i32| {
        if pct > 0 && n < out.len() {
            out[n] = (hash, pct.clamp(1, 100));
            n += 1;
        }
    };

    // 1. Cellulite (Zone 2: thighs + butt + hips)
    let cell_pct = (details.cellulite.clamp(0.0, 1.0) * 100.0).round() as i32;
    if cell_pct > 0 && (zone_filter == 0 || zone_filter == 2) {
        push(OV_CELLULITE_FULL, cell_pct);
    }

    // 2. Stretchmarks (Zone 2 hips/thighs/butt + optional Zone 1 belly/torso)
    let sm_pct = (details.stretchmarks.clamp(0.0, 1.0) * 100.0).round() as i32;
    if sm_pct > 0 {
        match details.stretchmarks_style {
            StretchmarksStyle::Off => {}
            StretchmarksStyle::HipsThighs => {
                if zone_filter == 0 || zone_filter == 2 {
                    push(OV_STRETCH_HIPS_THIGHS, sm_pct);
                }
            }
            StretchmarksStyle::HipsButt => {
                if zone_filter == 0 || zone_filter == 2 {
                    push(OV_STRETCH_HIPS_THIGHS, sm_pct);
                    push(OV_STRETCH_UPPER_HIPS, sm_pct);
                }
            }
            StretchmarksStyle::FullBody => {
                if zone_filter == 0 || zone_filter == 2 {
                    push(OV_STRETCH_HIPS_THIGHS, sm_pct);
                    push(OV_STRETCH_UPPER_HIPS, sm_pct);
                }
                if zone_filter == 0 || zone_filter == 1 {
                    push(OV_STRETCH_UPPER_TORSO, sm_pct);
                }
            }
        }
    }

    // 3. Tanlines (Zone 1 upper + Zone 2 lower)
    let tan_pct = (details.tanlines.clamp(0.0, 1.0) * 100.0).round() as i32;
    if tan_pct > 0 {
        let pair = match details.tanlines_style {
            TanlinesStyle::Off => None,
            TanlinesStyle::Bikini => Some((OV_TAN_BIKINI_UP, OV_TAN_BIKINI_LO)),
            TanlinesStyle::HalterBikini => Some((OV_TAN_HALTER_UP, OV_TAN_BIKINI_LO)),
            TanlinesStyle::TankShorts => Some((OV_TAN_TANK_UP, OV_TAN_SHORTS_LO)),
            TanlinesStyle::CropBikini => Some((OV_TAN_CROP_UP, OV_TAN_BIKINI_LO)),
            TanlinesStyle::SunburnBikini => Some((OV_TAN_SUNBURN_UP, OV_TAN_SUNBURN_LO)),
        };
        if let Some((up, lo)) = pair {
            if zone_filter == 0 || zone_filter == 1 {
                push(up, tan_pct);
            }
            if zone_filter == 0 || zone_filter == 2 {
                push(lo, tan_pct);
            }
        }
    }

    // 4. Body Oil (Mode 7 glossy skin-roughness film: Upper + Lower full strength, Head/Neck 55%
    //    for a seamless neck transition without an overly shiny face).
    let oil_pct = (details.body_oil.clamp(0.0, 1.0) * 100.0).round() as i32;
    if oil_pct > 0 {
        let head_oil_pct = ((oil_pct * 55) / 100).max(1);
        if zone_filter == 0 || zone_filter == 1 {
            push(OV_OIL_UPPER, oil_pct);
            push(OV_OIL_HEAD, head_oil_pct);
        }
        if zone_filter == 0 || zone_filter == 2 {
            push(OV_OIL_LOWER, oil_pct);
        }
    }

    n
}

// --- Hook 1: StreamSkinOverlayBatch (`0x0278_AA20`) ---
unsafe extern "system" fn hook_stream_skin_ov_batch(
    a1: usize,
    item_hash: u32,
    presets: *const SliceU32,
    groups: *const SliceU32,
    a5: usize,
    a6: usize,
    a7: usize,
) {
    let orig_addr = ORIG_STREAM_SKIN_OV_BATCH.load(Ordering::Acquire);
    if orig_addr == 0 {
        return;
    }
    let orig: unsafe extern "system" fn(
        usize,
        u32,
        *const SliceU32,
        *const SliceU32,
        usize,
        usize,
        usize,
    ) = unsafe { std::mem::transmute(orig_addr) };

    if let Some((slot, zone)) = classify_body_item(item_hash) {
        let details = desired_details(slot);
        let mut extra = [(0u32, 0i32); 12];
        let extra_n = collect_active_overlays(details, zone, &mut extra);
        if extra_n > 0 {
            let mut buf = [0u32; 144];
            let mut len = 0usize;
            if !presets.is_null() {
                let s = unsafe { &*presets };
                if !s.ptr.is_null() && s.len > 0 {
                    let take = (s.len as usize).min(128);
                    let src = unsafe { std::slice::from_raw_parts(s.ptr, take) };
                    buf[..take].copy_from_slice(src);
                    len = take;
                }
            }
            for &(h, _) in &extra[..extra_n] {
                if len < buf.len() && !buf[..len].contains(&h) {
                    buf[len] = h;
                    len += 1;
                }
            }
            let new_slice = SliceU32 {
                ptr: buf.as_ptr(),
                len: len as u32,
                _pad: 0,
            };
            if LOG_SKINOV_STREAM_BUDGET
                .try_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_sub(1))
                .is_ok()
            {
                tracing::info!(
                    "vi_body [skinov-stream]: slot={} item={item_hash:#010x} zone={zone} added={extra_n} total={len}",
                    slot.display_name()
                );
            }
            unsafe { orig(a1, item_hash, &new_slice, groups, a5, a6, a7) };
            return;
        }
    }

    unsafe { orig(a1, item_hash, presets, groups, a5, a6, a7) };
}

// --- Hook 2: CollectSkinOverlays (`0x027B_EDF0`) ---
unsafe extern "system" fn hook_collect_skin_overlays(out_ped_data: usize, rdx: usize, ped_var: usize) {
    let orig_addr = ORIG_COLLECT_SKIN_OVERLAYS.load(Ordering::Acquire);
    if orig_addr == 0 {
        return;
    }
    let orig: unsafe extern "system" fn(usize, usize, usize) =
        unsafe { std::mem::transmute(orig_addr) };

    let identified = identify_slot_from_ped_var(ped_var);
    let next_slot = identified.map(|s| slot_idx(s) as u8).unwrap_or(u8::MAX);
    let prev = CURRENT_SKINOV_SLOT.with(|c| {
        let p = c.get();
        c.set(next_slot);
        p
    });
    let prev_gloss = CURRENT_GLOSS_OIL_HANDLE.with(|c| {
        let p = c.get();
        c.set(0);
        p
    });
    unsafe { orig(out_ped_data, rdx, ped_var) };
    CURRENT_GLOSS_OIL_HANDLE.with(|c| c.set(prev_gloss));
    CURRENT_SKINOV_SLOT.with(|c| c.set(prev));
}

// --- Hook 4: CollectSkinOverlaysAlt (`0x00FA_1350`) ---
// Called at `0x1427BCB2A` immediately after `ApplySkinTone` (`0x1407C6C60` at `0x1427BCB1F`) with the
// exact same `CPedVariationResult` (`out_obj`) and `ped_var`. `ApplySkinTone` writes the ped's
// `0x0D6D_E047` `CSkinTone` hash into `[out_obj + 0x2D4]`, which `UpdatePedRenderState` (`0x1435B5866`)
// resolves via `LookupSkinToneIndex` (`0x1427BE610`, hash map `0x14A9D61E0`) into `[ped_render_ext + 0x184]`
// to select the GPU `skinalbedolut` base chromophore for Mode 4/5 overlays.
unsafe extern "system" fn hook_collect_skin_overlays_alt(out_obj: usize, ped_var: usize) {
    let orig_addr = ORIG_COLLECT_SKIN_OVERLAYS_ALT.load(Ordering::Acquire);
    if orig_addr == 0 {
        return;
    }
    let orig: unsafe extern "system" fn(usize, usize) = unsafe { std::mem::transmute(orig_addr) };

    let identified = identify_slot_from_ped_var(ped_var);
    let next_slot = identified.map(|s| slot_idx(s) as u8).unwrap_or(u8::MAX);
    let prev = CURRENT_SKINOV_SLOT.with(|c| {
        let p = c.get();
        c.set(next_slot);
        p
    });
    let prev_gloss = CURRENT_GLOSS_OIL_HANDLE.with(|c| {
        let p = c.get();
        c.set(0);
        p
    });
    unsafe { orig(out_obj, ped_var) };

    // Read-only capture of `[out_obj + 0x2D4]` (`CSkinTone` hash written by `ApplySkinTone`
    // `0x1407C6C60`). We NEVER overwrite `[out_obj + 0x2D4]` so Mode 5 overlays (nipples/areolae,
    // freckles, blush) stay 100% original; `hook_pack_mode4_overlays` calibrates only the Mode 4
    // tanline/sunburn delta against this exact untouched base chromophore.
    if let Some(slot) = identified {
        if is_valid_ptr(out_obj) {
            let cur_tone = unsafe { rd::<u32>(out_obj + 0x2D4) }.unwrap_or(0);
            let si = slot_idx(slot);
            if cur_tone != 0 {
                LAST_SKIN_TONE[si].store(cur_tone, Ordering::Relaxed);
            }
            let details = desired_details(slot);
            if details.tanlines > 0.0 && !matches!(details.tanlines_style, TanlinesStyle::Off) {
                if LOG_SKINOV_TONE_BUDGET[si]
                    .try_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_sub(1))
                    .is_ok()
                {
                    let chromo = read_live_skin_chromo(cur_tone);
                    tracing::info!(
                        "vi_body [skinov-tone]: slot={} tone={cur_tone:#010x} (preserved) chromo={chromo:?}",
                        slot.display_name()
                    );
                }
            }
        }
    }

    CURRENT_GLOSS_OIL_HANDLE.with(|c| c.set(prev_gloss));
    CURRENT_SKINOV_SLOT.with(|c| c.set(prev));
}

/// Shared helper to merge our active `(preset_hash, opacity_pct)` entries into the game's `AtArrU32`/`AtArrI32`.
/// Preserves every original entry's opacity (defaulting to `100` if `preset_ops` was null/mismatched).
unsafe fn merge_overlay_arrays(
    presets: *const AtArrU32,
    preset_ops: *const AtArrI32,
    extra: &[(u32, i32)],
    p_buf: &mut [u32; 144],
    o_buf: &mut [i32; 144],
) -> usize {
    let mut len = 0usize;
    if !presets.is_null() {
        let pa = unsafe { &*presets };
        if !pa.data.is_null() && pa.count > 0 {
            let take = (pa.count as usize).min(128);
            let p_src = unsafe { std::slice::from_raw_parts(pa.data, take) };
            let has_ops = if !preset_ops.is_null() {
                let oa = unsafe { &*preset_ops };
                !oa.data.is_null() && oa.count == pa.count
            } else {
                false
            };
            let o_src = if has_ops {
                let oa = unsafe { &*preset_ops };
                Some(unsafe { std::slice::from_raw_parts(oa.data, take) })
            } else {
                None
            };
            for i in 0..take {
                p_buf[i] = p_src[i];
                o_buf[i] = o_src.map_or(100, |s| s[i]);
            }
            len = take;
        }
    }
    for &(h, pct) in extra {
        if let Some(pos) = p_buf[..len].iter().position(|&x| x == h) {
            o_buf[pos] = pct;
        } else if len < p_buf.len() {
            p_buf[len] = h;
            o_buf[len] = pct;
            len += 1;
        }
    }
    len
}

// --- Hook 3: BuildSkinOverlays (`0x027B_F6C0`) ---
unsafe extern "system" fn hook_build_skin_overlays(
    groups: *const AtArrU32,
    group_ops: *const AtArrI32,
    presets: *const AtArrU32,
    preset_ops: *const AtArrI32,
    a5: usize,
    a6: usize,
    out: usize,
) {
    let orig_addr = ORIG_BUILD_SKIN_OVERLAYS.load(Ordering::Acquire);
    if orig_addr == 0 {
        return;
    }
    let orig: unsafe extern "system" fn(
        *const AtArrU32,
        *const AtArrI32,
        *const AtArrU32,
        *const AtArrI32,
        usize,
        usize,
        usize,
    ) = unsafe { std::mem::transmute(orig_addr) };

    let cur_idx = CURRENT_SKINOV_SLOT.with(|c| c.get());
    if let Some(slot) = slot_from_idx(cur_idx) {
        let details = desired_details(slot);
        let mut extra = [(0u32, 0i32); 12];
        let extra_n = collect_active_overlays(details, 0, &mut extra);
        if extra_n > 0 {
            let mut p_buf = [0u32; 144];
            let mut o_buf = [100i32; 144];
            let len = unsafe {
                merge_overlay_arrays(presets, preset_ops, &extra[..extra_n], &mut p_buf, &mut o_buf)
            };
            let new_p = AtArrU32 {
                cap: p_buf.len() as u32,
                count: len as u32,
                data: p_buf.as_ptr(),
            };
            let new_o = AtArrI32 {
                cap: o_buf.len() as u32,
                count: len as u32,
                data: o_buf.as_ptr(),
            };
            if LOG_SKINOV_BUILD_BUDGET
                .try_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_sub(1))
                .is_ok()
            {
                tracing::info!(
                    "vi_body [skinov-build]: slot={} injected={extra_n} total_presets={len} first={:#010x}@{}%",
                    slot.display_name(),
                    extra[0].0,
                    extra[0].1
                );
            }
            unsafe { orig(groups, group_ops, &new_p, &new_o, a5, a6, out) };
            return;
        }
    }

    unsafe { orig(groups, group_ops, presets, preset_ops, a5, a6, out) };
}

// --- Hook 5: BuildSkinOverlaysAlt (`0x00FA_1B30`) ---
unsafe extern "system" fn hook_build_skin_overlays_alt(
    groups: *const AtArrU32,
    group_ops: *const AtArrI32,
    presets: *const AtArrU32,
    preset_ops: *const AtArrI32,
    out: usize,
) {
    let orig_addr = ORIG_BUILD_SKIN_OVERLAYS_ALT.load(Ordering::Acquire);
    if orig_addr == 0 {
        return;
    }
    let orig: unsafe extern "system" fn(
        *const AtArrU32,
        *const AtArrI32,
        *const AtArrU32,
        *const AtArrI32,
        usize,
    ) = unsafe { std::mem::transmute(orig_addr) };

    let cur_idx = CURRENT_SKINOV_SLOT.with(|c| c.get());
    if let Some(slot) = slot_from_idx(cur_idx) {
        let details = desired_details(slot);
        let mut extra = [(0u32, 0i32); 12];
        let extra_n = collect_active_overlays(details, 0, &mut extra);
        if extra_n > 0 {
            let mut p_buf = [0u32; 144];
            let mut o_buf = [100i32; 144];
            let len = unsafe {
                merge_overlay_arrays(presets, preset_ops, &extra[..extra_n], &mut p_buf, &mut o_buf)
            };
            let new_p = AtArrU32 {
                cap: p_buf.len() as u32,
                count: len as u32,
                data: p_buf.as_ptr(),
            };
            let new_o = AtArrI32 {
                cap: o_buf.len() as u32,
                count: len as u32,
                data: o_buf.as_ptr(),
            };
            if LOG_SKINOV_BUILD_BUDGET
                .try_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_sub(1))
                .is_ok()
            {
                tracing::info!(
                    "vi_body [skinov-build-alt]: slot={} injected={extra_n} total_presets={len} first={:#010x}@{}%",
                    slot.display_name(),
                    extra[0].0,
                    extra[0].1
                );
            }
            unsafe { orig(groups, group_ops, &new_p, &new_o, out) };
            return;
        }
    }

    unsafe { orig(groups, group_ops, presets, preset_ops, out) };
}

// --- Hook 6: PackMode4Overlays (`0x00AD_13A0`) ---
// Patches the game's hardcoded `[+0.19, -2.0, 0.0]` tanline chromophore delta inside the per-ped
// Mode 4 GPU constant buffer so tanlines & sunburn respect Mandy, Lucia, Vicky, and Jason's real
// skintone and natural melanin_blend undertone instead of slamming every character to dark orange-brown.
unsafe extern "system" fn hook_pack_mode4_overlays(
    builder: usize,
    out_buf: *mut u8,
    offset_u16: u32,
    tex_table: usize,
) {
    let orig_addr = ORIG_PACK_MODE4_OVERLAYS.load(Ordering::Acquire);
    if orig_addr == 0 {
        return;
    }
    let orig: unsafe extern "system" fn(usize, *mut u8, u32, usize) =
        unsafe { std::mem::transmute(orig_addr) };

    unsafe { orig(builder, out_buf, offset_u16, tex_table) };

    let cur_idx = CURRENT_SKINOV_SLOT.with(|c| c.get());
    let Some(slot) = slot_from_idx(cur_idx) else {
        return;
    };
    let details = desired_details(slot);
    if details.tanlines <= 0.0 || matches!(details.tanlines_style, TanlinesStyle::Off) {
        return;
    }
    if !is_valid_ptr(builder) || out_buf.is_null() {
        return;
    }
    let count = unsafe { rd::<i32>(builder + 0x7C0) }.unwrap_or(0);
    if count <= 0 || count > 16 {
        return;
    }

    // Count packed Mode 4 entries using the exact validity predicate in `0x140AD13EB..0x140AD1409`.
    let mut written = 0usize;
    for i in 0..(count as usize) {
        let layer = builder + 0x640 + i * 0x80;
        let enabled = unsafe { rd::<u8>(layer + 0x75) }.unwrap_or(0);
        if enabled != 1 {
            continue;
        }
        let Some(mat_ref) = (unsafe { rd::<usize>(layer + 0x60) }) else {
            continue;
        };
        if !is_valid_ptr(mat_ref) {
            continue;
        }
        let Some(tile_mat) = (unsafe { rd::<usize>(mat_ref + 0x40) }) else {
            continue;
        };
        if !is_valid_ptr(tile_mat) {
            continue;
        }
        written += 1;
    }
    if written == 0 {
        return;
    }

    let base_ptr = unsafe { out_buf.add((offset_u16 as u16) as usize) };
    let (tone_hash, base_chromo) = skin_base_chromo_for_slot(slot);
    let tan_d = tanline_delta_for_base(base_chromo);
    let burn_d = sunburn_delta_for_base(base_chromo);
    let si = slot_idx(slot);

    for e in 0..written {
        let entry = unsafe { base_ptr.add(e * 32) };
        let d0 = unsafe { (entry.add(0x04) as *const f32).read_unaligned() };
        let d1 = unsafe { (entry.add(0x08) as *const f32).read_unaligned() };
        let d2 = unsafe { (entry.add(0x0C) as *const f32).read_unaligned() };

        let replacement = if (d0 - 0.19).abs() < 0.025 && d1 < -1.0 {
            Some(("tan", tan_d))
        } else if d0.abs() < 0.01 && (d2 - 0.48).abs() < 0.03 {
            Some(("sunburn", burn_d))
        } else {
            None
        };

        if let Some((kind, rep)) = replacement {
            unsafe {
                (entry.add(0x04) as *mut f32).write_unaligned(rep[0]);
                (entry.add(0x08) as *mut f32).write_unaligned(rep[1]);
                (entry.add(0x0C) as *mut f32).write_unaligned(rep[2]);
            }
            if LOG_SKINOV_TAN_BUDGET[si]
                .try_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_sub(1))
                .is_ok()
            {
                tracing::info!(
                    "vi_body [skinov-tan-tune]: slot={} tone={tone_hash:#010x} base=[{:.3},{:.3},{:.3}] kind={kind} delta=[{d0:.3},{d1:.3},{d2:.3}]->[{:.3},{:.3},{:.3}]",
                    slot.display_name(),
                    base_chromo[0],
                    base_chromo[1],
                    base_chromo[2],
                    rep[0],
                    rep[1],
                    rep[2]
                );
            }
        }
    }
}

// --- Hook 8: PackMode7Overlays (`0x00AD_1D90`) ---
// Verified against `0x140AD1D90..0x140AD2185` and `PS_DeferredPedTexturedNC` (lines 3987..4045):
// Mode 7 writes one 48-byte (`0x30`) skin-roughness overlay record at `out_buf + (offset_packed >> 16)`:
//   +0x00 u32 mask_handle  (0 -> uniform 1.0 full-skin coverage)
//   +0x04 u32 tile_handle  (0 -> uniform 1.0 continuous oil film, no blotches)
//   +0x08 u32 rough_handle (`5b750db6` target roughness map, e.g. `0x37A5_9AD2_8D73_8CAD` mean 0.028)
//   +0x0C f32 opacity      (`0.0..=1.0` lerp weight toward target roughness)
//   +0x28 f32 tile_scale   (`1.0`)
//   +0x2C f32 mask_scale   (`1.0`)
// Affects ONLY `ped_standard_skin` / `ped_standard_head` (never clothes, hair, or skin albedo).
unsafe extern "system" fn hook_pack_mode7_overlays(
    builder: usize,
    out_buf: *mut u8,
    offset_packed: u32,
    tex_table: usize,
) {
    let orig_addr = ORIG_PACK_MODE7_OVERLAYS.load(Ordering::Acquire);
    if orig_addr == 0 {
        return;
    }
    let orig: unsafe extern "system" fn(usize, *mut u8, u32, usize) =
        unsafe { std::mem::transmute(orig_addr) };

    unsafe { orig(builder, out_buf, offset_packed, tex_table) };

    let cur_idx = CURRENT_SKINOV_SLOT.with(|c| c.get());
    let Some(slot) = slot_from_idx(cur_idx) else {
        return;
    };
    let details = desired_details(slot);
    if details.body_oil < 0.005 {
        return;
    }
    if !is_valid_ptr(builder) || out_buf.is_null() {
        return;
    }
    let count = unsafe { rd::<i32>(builder + 0xC70) }.unwrap_or(0);
    // `builder + 0xBF0 .. builder + 0xC70` holds 1 Mode 7 slot (`0x80` bytes).
    if count <= 0 || count > 1 {
        return;
    }

    // Walk Mode 7 layer slots (`builder + 0xBF0`, stride `0x80`) using the exact validity predicate
    // at `0x140AD1EC7..0x140AD1EE5` to read the winning (last) layer's exact opacity (`+0x6C`).
    let mut last_valid_op: Option<f32> = None;
    for i in 0..(count as usize) {
        let layer = builder + 0xBF0 + i * 0x80;
        let enabled = unsafe { rd::<u8>(layer + 0x75) }.unwrap_or(0);
        if enabled != 1 {
            continue;
        }
        let Some(mat_ref) = (unsafe { rd::<usize>(layer + 0x60) }) else {
            continue;
        };
        if !is_valid_ptr(mat_ref) {
            continue;
        }
        let Some(tile_mat) = (unsafe { rd::<usize>(mat_ref + 0x40) }) else {
            continue;
        };
        if !is_valid_ptr(tile_mat) {
            continue;
        }
        if let Some(op) = unsafe { rd::<f32>(layer + 0x6C) } {
            if op.is_finite() {
                last_valid_op = Some(op.clamp(0.0, 1.0));
            }
        }
    }
    let Some(layer_op) = last_valid_op else {
        return;
    };

    let byte_off = (offset_packed >> 16) as usize;
    let entry = unsafe { out_buf.add(byte_off) };
    let orig_tile_h = unsafe { (entry.add(0x04) as *const u32).read_unaligned() };
    let orig_rough_h = unsafe { (entry.add(0x08) as *const u32).read_unaligned() };

    // `OV_OIL_UPPER` (`0x9E0C_FF2E`) and `OV_OIL_HEAD` (`0x33C3_BE42`) carry `tile_h != 0` and
    // resolve the retail `0x37A5_9AD2_8D73_8CAD` (mean 0.028) mirror-gloss roughness texture.
    // Capture its live bindless handle for the current build so `OV_OIL_LOWER` (`tile_h == 0`)
    // gets the identical finish without ever caching a stale handle across builds!
    if orig_tile_h != 0 && orig_rough_h != 0 {
        CURRENT_GLOSS_OIL_HANDLE.with(|c| c.set(orig_rough_h));
    }
    let cached_gloss = CURRENT_GLOSS_OIL_HANDLE.with(|c| c.get());
    let final_rough_h = if cached_gloss != 0 {
        cached_gloss
    } else {
        orig_rough_h
    };
    if final_rough_h == 0 {
        return;
    }

    let op = if layer_op > 0.0 {
        layer_op
    } else {
        details.body_oil.clamp(0.0, 1.0)
    };
    unsafe {
        (entry.add(0x00) as *mut u32).write_unaligned(0);
        (entry.add(0x04) as *mut u32).write_unaligned(0);
        (entry.add(0x08) as *mut u32).write_unaligned(final_rough_h);
        (entry.add(0x0C) as *mut f32).write_unaligned(op);
        if orig_tile_h == 0 && cached_gloss != 0 {
            // Match `OV_OIL_UPPER`/`OV_OIL_HEAD` UV tiling (`[12.0, 12.0]`) so `0x37A5_9AD2_8D73_8CAD`
            // has identical micro-gloss density across both Upper and Lower Body.
            (entry.add(0x10) as *mut f32).write_unaligned(12.0f32);
            (entry.add(0x14) as *mut f32).write_unaligned(12.0f32);
        }
        (entry.add(0x28) as *mut f32).write_unaligned(1.0f32);
        (entry.add(0x2C) as *mut f32).write_unaligned(1.0f32);
    }

    let si = slot_idx(slot);
    if LOG_SKINOV_OIL_BUDGET[si]
        .try_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_sub(1))
        .is_ok()
    {
        tracing::info!(
            "vi_body [skinov-oil]: slot={} count={count} off={byte_off:#x} rough={orig_rough_h:#x}->{final_rough_h:#x} tile={orig_tile_h:#x}->0 op={op:.2}",
            slot.display_name()
        );
    }
}

// --- Hook 9: UpdatePedShaderInstance (`0x050B_59F0`) ---
// Per-frame updater of the game's `3b316b01` GPU ped shader instance record (`owner + 0x20`).
// `owner + 0x8C` (`buf + 0x6C`) holds native ped sweat (`0.0..=1.0`), which drives:
// - `MS_PedTransformPreSkinD` vertex-masked sweat (`attr0.z`) & global sweat (`attr0.w`)
// - `PS_DeferredPedTexturedNC` Mode 9 anatomical sweat zones (`cb_243ebef2`, automatically bound
//   per zone by `0x144E2FE72`: Head `0x12344CC7`, Upper `0xB1120E8A`, Lower `0xF2A28DAC`),
//   pore-smoothing (`1 - min(0.8, v34)`), and `mrt2.w` glistening sweat clearcoat sheen.
// At `body_sweat == 0%` we touch nothing, so natural gameplay sweat & drying resume immediately.
unsafe extern "system" fn hook_update_ped_shader_instance(owner: usize, ped: usize) -> usize {
    let orig_addr = ORIG_UPDATE_PED_SHADER_INSTANCE.load(Ordering::Acquire);
    if orig_addr == 0 {
        return 0;
    }
    let orig: unsafe extern "system" fn(usize, usize) -> usize =
        unsafe { std::mem::transmute(orig_addr) };

    let ret = unsafe { orig(owner, ped) };

    if !is_valid_ptr(owner) || !is_valid_ptr(ped) {
        return ret;
    }
    let Some(slot) = rva::identify_ped(ped) else {
        return ret;
    };
    let is_player = rva::local_player_ped() == Some(ped);
    if !is_player && !state::apply_to_npcs() {
        return ret;
    }

    let sweat = desired_details(slot).body_sweat.clamp(0.0, 1.0);
    if sweat < 0.005 {
        return ret;
    }

    let Some(cur) = (unsafe { rd::<f32>(owner + 0x8C) }) else {
        return ret;
    };
    let want = if cur.is_finite() { cur.max(sweat) } else { sweat };
    if (want - cur).abs() > 1e-4 {
        unsafe { ((owner + 0x8C) as *mut f32).write_unaligned(want) };
        let b = base();
        if b != 0 {
            let mark_dirty: unsafe extern "system" fn(usize) =
                unsafe { std::mem::transmute(b + rva::RVA_MARK_INSTANCE_BUF_DIRTY) };
            unsafe { mark_dirty(owner) };
        }
        let si = slot_idx(slot);
        if LOG_SWEAT_BUDGET[si]
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_sub(1))
            .is_ok()
        {
            tracing::info!(
                "vi_body [sweat]: slot={} player={is_player} owner={owner:#x} sweat={cur:.2}->{want:.2}",
                slot.display_name()
            );
        }
    }

    ret
}

// --- Hook 7: ResolveStrandHair (`0x053F_FD00`) ---
unsafe extern "system" fn hook_resolve_strand_hair(
    strand_list: usize,
    idx: i32,
    ped: usize,
    var_data: usize,
    out_params: *mut HairResolveOut,
) {
    let orig_addr = ORIG_RESOLVE_STRAND_HAIR.load(Ordering::Acquire);
    if orig_addr == 0 {
        return;
    }
    let orig: unsafe extern "system" fn(usize, i32, usize, usize, *mut HairResolveOut) =
        unsafe { std::mem::transmute(orig_addr) };

    // Always let the Xbox title resolve matmap, category, parent index, and defaults first.
    unsafe { orig(strand_list, idx, ped, var_data, out_params) };

    if out_params.is_null() || idx < 0 || !is_valid_ptr(strand_list) || !is_valid_ptr(ped) {
        return;
    }
    let Some(slot) = rva::identify_ped(ped) else {
        return;
    };

    let count = unsafe { rd::<i32>(strand_list + 0x1C) }.unwrap_or(0);
    let entries = unsafe { rd::<usize>(strand_list + 0x20) }.unwrap_or(0);
    if idx >= count || !is_valid_ptr(entries) {
        return;
    }
    let entry = entries + (idx as usize) * 0x110;
    let item_hash = unsafe { rd::<u32>(entry + 0x10) }.unwrap_or(0);
    let piece_cat = unsafe { rd::<u32>(entry + 0x1C) }.unwrap_or(0);
    let has_asset = unsafe { rd::<usize>(entry + 0x58) }.unwrap_or(0) != 0;

    let orig_color = unsafe { (*out_params).color_set_hash };
    let orig_matmap = unsafe { (*out_params).matmap_hash };
    let orig_cat = unsafe { (*out_params).cat_hash };
    let orig_len = unsafe { (*out_params).length_preset_hash };

    let is_armpit = piece_cat == SLOT_ARMPITHAIR || is_armpit_hair_item(item_hash);
    let is_pubic = !is_armpit
        && (piece_cat == SLOT_GENITALHAIR
            || is_pubic_hair_item(item_hash)
            || (!slot.is_male() && (piece_cat == SLOT_BODYHAIR || orig_cat == SLOT_BODYHAIR)));

    // Cache the character's live head-hair color/matmap so `"Match Head Hair"` on armpit/pubic
    // items always resolves to a real color set even if the game's default lookup returns 0!
    if !is_pubic && !is_armpit {
        let si = slot_idx(slot);
        if orig_color != 0 {
            HEAD_HAIR_COLOR[si].store(orig_color, Ordering::Relaxed);
        }
        if orig_matmap != 0 {
            HEAD_HAIR_MATMAP[si].store(orig_matmap, Ordering::Relaxed);
        }
        return;
    }

    let details = desired_details(slot);
    if details.body_hair_sig() == 0 {
        return;
    }

    let want_color = if is_pubic {
        details.pubic_hair_color.color_set_hash()
    } else {
        details.armpit_hair_color.color_set_hash()
    };

    let b = base();
    if b != 0 {
        let validate_color: unsafe extern "system" fn(u32) -> usize =
            unsafe { std::mem::transmute(b + rva::RVA_VALIDATE_HAIR_COLOR) };
        let validate_matmap: unsafe extern "system" fn(u32) -> usize =
            unsafe { std::mem::transmute(b + rva::RVA_VALIDATE_HAIR_MATMAP) };

        // 1. Color set: apply explicit user choice, or if MatchHead left `color_set_hash == 0`
        //    (common on `0x86E0_5E94` armpit hair on player_one!), inherit cached head-hair color.
        if want_color != 0 {
            if unsafe { validate_color(want_color) } != 0 {
                unsafe { (*out_params).color_set_hash = want_color };
            }
        } else if orig_color == 0 {
            let cached = HEAD_HAIR_COLOR[slot_idx(slot)].load(Ordering::Relaxed);
            let fallback = if cached != 0 { cached } else { FALLBACK_HAIR_COLOR };
            if unsafe { validate_color(fallback) } != 0 {
                unsafe { (*out_params).color_set_hash = fallback };
            }
        }

        // 2. Material map: ensure armpit hair never renders with `matmap_hash == 0`.
        if is_armpit && orig_matmap == 0 {
            let mm = if unsafe { validate_matmap(MATMAP_SHORT_LOWGLOSS) } != 0 {
                MATMAP_SHORT_LOWGLOSS
            } else {
                let cached = HEAD_HAIR_MATMAP[slot_idx(slot)].load(Ordering::Relaxed);
                if cached != 0 && unsafe { validate_matmap(cached) } != 0 {
                    cached
                } else {
                    0
                }
            };
            if mm != 0 {
                unsafe { (*out_params).matmap_hash = mm };
            }
        }
    }

    // 3. Armpit LOD thickness category & shave-length preset:
    //    `0x1453FFD41` only sets `out_params->cat_hash` for BodyHair/Lashes/Brows/Beard and skips
    //    `0x13CF_4B00` (ArmpitHair). Setting verified `lod_presets` (`BodyHair`/`Beard`/`Default`)
    //    scales strand thickness cleanly from subtle stubble/light up to thick visible armpit hair!
    if is_armpit {
        let want_lod = target_armpit_lod_hash(details.armpit_hair_style);
        if want_lod != 0 {
            unsafe { (*out_params).cat_hash = want_lod };
        } else if orig_cat == 0 {
            unsafe { (*out_params).cat_hash = LOD_BODYHAIR };
        }
        let want_len = target_armpit_length_hash(slot, details.armpit_hair_style);
        match details.armpit_hair_style {
            ArmpitHairStyle::Stubble | ArmpitHairStyle::Light if want_len != 0 => {
                unsafe { (*out_params).length_preset_hash = want_len };
            }
            ArmpitHairStyle::Regular | ArmpitHairStyle::Thick => {
                // Explicitly clear any default shave trim map so strands render at full length!
                unsafe { (*out_params).length_preset_hash = 0 };
            }
            _ => {}
        }
    }

    let final_color = unsafe { (*out_params).color_set_hash };
    let final_matmap = unsafe { (*out_params).matmap_hash };
    let final_cat = unsafe { (*out_params).cat_hash };
    let final_len = unsafe { (*out_params).length_preset_hash };
    let f11 = unsafe { (*out_params).flag_11 };
    let f13 = unsafe { (*out_params).flags_13 };

    let budget = if is_pubic { &LOG_PUBIC_BUDGET } else { &LOG_ARMPIT_BUDGET };
    if budget
        .try_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_sub(1))
        .is_ok()
    {
        tracing::info!(
            "vi_body [bodyhair]: slot={} kind={} item={item_hash:#010x} piece_cat={piece_cat:#010x} asset={has_asset} lod={orig_cat:#010x}->{final_cat:#010x} color={orig_color:#010x}->{final_color:#010x} matmap={orig_matmap:#010x}->{final_matmap:#010x} len={orig_len:#010x}->{final_len:#010x} f11={f11} f13={f13:#x}",
            slot.display_name(),
            if is_pubic { "pubic" } else { "armpit" }
        );
    }
}

/// Installs all 9 verified Stage 2 skin-overlay, sweat, & strand-hair hooks.
pub fn install(base: usize) {
    let hooks: &[(usize, &[u8], usize, &AtomicUsize, &str)] = &[
        (
            rva::RVA_STREAM_SKIN_OV_BATCH,
            rva::ENTRY_STREAM_SKIN_OV_BATCH,
            hook_stream_skin_ov_batch as *const () as usize,
            &ORIG_STREAM_SKIN_OV_BATCH,
            "StreamSkinOvBatch",
        ),
        (
            rva::RVA_COLLECT_SKIN_OVERLAYS,
            rva::ENTRY_COLLECT_SKIN_OVERLAYS,
            hook_collect_skin_overlays as *const () as usize,
            &ORIG_COLLECT_SKIN_OVERLAYS,
            "CollectSkinOverlays",
        ),
        (
            rva::RVA_BUILD_SKIN_OVERLAYS,
            rva::ENTRY_BUILD_SKIN_OVERLAYS,
            hook_build_skin_overlays as *const () as usize,
            &ORIG_BUILD_SKIN_OVERLAYS,
            "BuildSkinOverlays",
        ),
        (
            rva::RVA_COLLECT_SKIN_OVERLAYS_ALT,
            rva::ENTRY_COLLECT_SKIN_OVERLAYS_ALT,
            hook_collect_skin_overlays_alt as *const () as usize,
            &ORIG_COLLECT_SKIN_OVERLAYS_ALT,
            "CollectSkinOverlaysAlt",
        ),
        (
            rva::RVA_BUILD_SKIN_OVERLAYS_ALT,
            rva::ENTRY_BUILD_SKIN_OVERLAYS_ALT,
            hook_build_skin_overlays_alt as *const () as usize,
            &ORIG_BUILD_SKIN_OVERLAYS_ALT,
            "BuildSkinOverlaysAlt",
        ),
        (
            rva::RVA_PACK_MODE4_OVERLAYS,
            rva::ENTRY_PACK_MODE4_OVERLAYS,
            hook_pack_mode4_overlays as *const () as usize,
            &ORIG_PACK_MODE4_OVERLAYS,
            "PackMode4Overlays",
        ),
        (
            rva::RVA_PACK_MODE7_OVERLAYS,
            rva::ENTRY_PACK_MODE7_OVERLAYS,
            hook_pack_mode7_overlays as *const () as usize,
            &ORIG_PACK_MODE7_OVERLAYS,
            "PackMode7Overlays",
        ),
        (
            rva::RVA_UPDATE_PED_SHADER_INSTANCE,
            rva::ENTRY_UPDATE_PED_SHADER_INSTANCE,
            hook_update_ped_shader_instance as *const () as usize,
            &ORIG_UPDATE_PED_SHADER_INSTANCE,
            "UpdatePedShaderInstance",
        ),
        (
            rva::RVA_RESOLVE_STRAND_HAIR,
            rva::ENTRY_RESOLVE_STRAND_HAIR,
            hook_resolve_strand_hair as *const () as usize,
            &ORIG_RESOLVE_STRAND_HAIR,
            "ResolveStrandHair",
        ),
    ];

    for &(off, entry, target, slot, name) in hooks {
        match unsafe { detour::detour_or_chain(base + off, entry, &[], target, slot) } {
            Ok(mode) => tracing::info!("vi_body [details]: {name} hook placed ({mode})"),
            Err(e) => tracing::warn!("vi_body [details]: {name} hook failed: {e}"),
        }
    }
}
