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

use std::cell::{Cell, UnsafeCell};
use std::sync::atomic::{AtomicU32, AtomicU64, AtomicUsize, Ordering};
use std::sync::Mutex;

use body_core::{
    ArmpitHairStyle, BodyDetails, BodySkinShade, CharacterSlot, EyeColor, FacepaintMaskChannel,
    FacepaintStyle, HeadEthnicity, PubicHairStyle, StretchmarksStyle, TanlinesStyle,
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

// Verified retail dark-skin vulva overlay replacements (`skin_overlays.json`):
// Lucia's `0x5AC3_7A5F` and Mandy's `0x187E_3975` are Mode-6 vulva overlays with hardcoded
// light-peach HSV inks that stick out on Rich Brown / Deep Ebony skin; retail `0xDDD2_3F50`
// (`RGB 89,66,66`) and `0x775F_AC07` (`RGB 75,47,27` / `40,11,0`) match dark female skin cleanly.
// Note: Lucia's (`0x961F_56BD`) and Vicky's (`0x184A_1DB7`) native areola presets are NEVER
// replaced so original mask, tile, UV offset, size, and shape stay 100% intact; only negative
// `delta_melanin_blend` is clamped cleanly in `hook_pack_mode5_overlays`.
// On Mandy, stock & `Light` (`Caucasian`) keep `Mandy-Areola-Patcher` (`27d85c83d55837f1`) 100%
// untouched, while Mandy's other 5 custom shades inject the Xbox title's native `fr1` Mode-5 areola overlay
// `OV_AREOLA_FR1_NATIVE` (`0x961F_56BD`, assets in always-mounted `core_restofworld`) so Mandy has
// centered, skin-matched areolas on every ethnicity/shade too.
const OV_GENITAL_LUCIA_STOCK: u32 = 0x5AC3_7A5F;
const OV_GENITAL_MANDY_STOCK: u32 = 0x187E_3975;
const OV_GENITAL_RICH_BROWN: u32 = 0xDDD2_3F50;
const OV_GENITAL_DEEP_EBONY: u32 = 0x775F_AC07;
const OV_AREOLA_FR1_NATIVE: u32 = 0x961F_56BD;
const OV_MANDY_UPPER_PEACH: u32 = 0x98E8_CD3B;

// Native `CPedDecoration` (`0x378AD10C` `heads`) facepaint constants.
// Rendering facepaint as Layer 0 of `CPedDecoration` (`PS_DecorationBlend`) ensures ALL native
// makeup (eyeshadow, eyeliner, blush, foundation, lipstick, lip gloss, lip liner) composites
// cleanly ON TOP of all 15 facepaint styles with smooth cosmetic finishes (zero flour grain).
const DECO_CAT_HEADS: u32 = 0x378A_D10C;
const DECO_TAG_HASH: u32 = 0xD9F1_087B;
const RETAIL_HEAD_TEMPLATE_HASH: u32 = 0x3625_C4AC;
/// Verified Diffuse (`0x01`) + Material (`0x04`) channel mask: strict subset of retail `heads`
/// template `0x3625_C4AC` (`0x15`, `res=[512,0,512]`), so Diffuse RT0 and Material RT2 are
/// guaranteed present, Normal RT1 is never required, and random diffuse-only NPC decals (`0x01`)
/// can never strip our Glossy/WetGloss/Satin/Matte finish channel.
const FACEPAINT_CH_MASK: u32 = 0x05;
const FACEPAINT_DEC_HASH: [u32; 4] = [0xFA5E_0001, 0xFA5E_0002, 0xFA5E_0003, 0xFA5E_0004];
/// Magic sentinels written to `CPedDecorationLayer.const_extra[3]` (`+0x40` -> GPU `+0x44`),
/// recognized & cleared to `0` by `hook_render_decoration_blend` when patching exact linear RGB:
/// - `FACEPAINT_GPU_MAGIC_RED`: patches `colours[1]` (`+0x70/+0x74/+0x78`) for `BC4_UNORM` RED masks.
/// - `FACEPAINT_GPU_MAGIC_ALPHA`: patches `colours[0]` (`+0x60/+0x64/+0x68`) for `BC7` ALPHA masks.
const FACEPAINT_GPU_MAGIC_RED: u32 = 0xFA5E_C0DE;
const FACEPAINT_GPU_MAGIC_ALPHA: u32 = 0xFA5E_C0DA;
/// Smooth flat tangent-space normal `(0.5, 0.5, 1.0)` for `const_extra[0]` (`+0x34`).
const FACEPAINT_FLAT_NORMAL: u32 = 0x00FF_7F7F;
/// `CPedDecorationLayer.flags` bit 22 (`const_extra[1]` PBR finish).
/// Bit 10 (`0x0400` U-mirror) intentionally 0.
const FACEPAINT_FLAG_CONST_MATERIAL: u32 = 0x0040_0000;
const DECO_STRUCT_SIZE: usize = 0xE0;
const DECO_LAYER_SIZE: usize = 0x140;
const DECO_MAX_LAYERS: usize = 4;
const DECO_RING_PER_SLOT: usize = 16;

// --- Verified native 3D strand body-hair & head/eye/skintone wardrobe slots ---
pub const SLOT_GENITALHAIR: u32 = 0x8C8F_5410;
pub const SLOT_BODYHAIR: u32 = 0xA228_CC57;
pub const SLOT_ARMPITHAIR: u32 = 0x13CF_4B00;
pub const SLOT_BROWS: u32 = 0x7C50_AD43;
pub const SLOT_HEADS: u32 = 0x378A_D10C;
pub const SLOT_BODYUPPERS: u32 = 0x3817_131D;
pub const SLOT_BODYLOWERS: u32 = 0x4492_5BFD;
pub const SLOT_BODYNIPPLES: u32 = 0x560B_FB65;
pub const SLOT_FEMALE_GENITALS: u32 = 0xC8BC_4E01;
pub const SLOT_MALE_GENITALS: u32 = 0x2A7A_13A4;
pub const SLOT_EYES: u32 = 0xEA24_B45E;
pub const SLOT_SKINTONE: u32 = 0x2B7F_9BC8;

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

// Per-character packed `BodyDetails` (62-bit primary + 16-bit facepaint, index 0..3 = Mandy/Vicky/Lucia/Jason).
static DESIRED_PACKED: [AtomicU64; 4] = [
    AtomicU64::new(0),
    AtomicU64::new(0),
    AtomicU64::new(0),
    AtomicU64::new(0),
];
static DESIRED_FACEPAINT: [AtomicU32; 4] = [
    AtomicU32::new(0),
    AtomicU32::new(0),
    AtomicU32::new(0),
    AtomicU32::new(0),
];
static DESIRED_APPEARANCE: [AtomicU32; 4] = [
    AtomicU32::new(0),
    AtomicU32::new(0),
    AtomicU32::new(0),
    AtomicU32::new(0),
];
/// Explicit user-selected `CSkinTone` hash per slot (`0` = untouched stock tone). Used so
/// Mandy/Vicky tanlines dynamically re-calibrate when the user customizes Skin Tone.
static USER_SKIN_TONE: [AtomicU32; 4] = [
    AtomicU32::new(0),
    AtomicU32::new(0),
    AtomicU32::new(0),
    AtomicU32::new(0),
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
static ORIG_PACK_MODE5_OVERLAYS: AtomicUsize = AtomicUsize::new(0);
static ORIG_PACK_MODE7_OVERLAYS: AtomicUsize = AtomicUsize::new(0);
static ORIG_COLLECT_PED_DECORATIONS: AtomicUsize = AtomicUsize::new(0);
static ORIG_FIND_PED_DECORATION: AtomicUsize = AtomicUsize::new(0);
static ORIG_CAN_SKIP_DECO_BAKE: AtomicUsize = AtomicUsize::new(0);
static ORIG_PED_DECO_COMPOSE: AtomicUsize = AtomicUsize::new(0);
static ORIG_APPLY_PED_DECORATIONS: AtomicUsize = AtomicUsize::new(0);
static ORIG_GET_ITEM_TAG_HASHES: AtomicUsize = AtomicUsize::new(0);
static ORIG_ENQUEUE_DECO_BAKE: AtomicUsize = AtomicUsize::new(0);
static ORIG_UPDATE_DECO_JOBS: AtomicUsize = AtomicUsize::new(0);
static ORIG_RENDER_DECORATION_BLEND: AtomicUsize = AtomicUsize::new(0);
static ORIG_UPDATE_PED_SHADER_INSTANCE: AtomicUsize = AtomicUsize::new(0);
static ORIG_RESOLVE_STRAND_HAIR: AtomicUsize = AtomicUsize::new(0);
static ORIG_COMPOSE_VARIATION: AtomicUsize = AtomicUsize::new(0);
static ORIG_RESOLVE_PIECE_ASSETS: AtomicUsize = AtomicUsize::new(0);

static LOG_SKINOV_STREAM_BUDGET: AtomicU32 = AtomicU32::new(12);
static LOG_SKINOV_BUILD_BUDGET: AtomicU32 = AtomicU32::new(24);
static LOG_FACEPAINT_LIVE_HEAD_BUDGET: AtomicU32 = AtomicU32::new(6);
static LOG_FACEPAINT_COLLECT_BUDGET: AtomicU32 = AtomicU32::new(12);
static LOG_FACEPAINT_APPLY_BUDGET: AtomicU32 = AtomicU32::new(12);
static LOG_FACEPAINT_TAG_BUDGET: AtomicU32 = AtomicU32::new(12);
static LOG_FACEPAINT_DECO_BUDGET: AtomicU32 = AtomicU32::new(24);
static LOG_FACEPAINT_COMPOSE_BUDGET: AtomicU32 = AtomicU32::new(12);
static LOG_FACEPAINT_ENQUEUE_BUDGET: AtomicU32 = AtomicU32::new(16);
static LOG_FACEPAINT_UPDATE_BUDGET: AtomicU32 = AtomicU32::new(16);
static LOG_FACEPAINT_GPU_BUDGET: AtomicU32 = AtomicU32::new(24);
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
static LOG_SKINOV_MODE5_BUDGET: [AtomicU32; 4] = [
    AtomicU32::new(8),
    AtomicU32::new(8),
    AtomicU32::new(8),
    AtomicU32::new(8),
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
static LOG_BROWS_BUDGET: AtomicU32 = AtomicU32::new(24);
static LOG_APPEARANCE_BUDGET: AtomicU32 = AtomicU32::new(48);

thread_local! {
    /// Active `CharacterSlot` index (`0..=3`, or `u8::MAX` if untracked) while inside
    /// `CollectSkinOverlays` -> `BuildSkinOverlays`.
    static CURRENT_SKINOV_SLOT: Cell<u8> = const { Cell::new(u8::MAX) };
    /// Per-build live bindless handle of the retail mirror-gloss roughness map
    /// `0x37A5_9AD2_8D73_8CAD` (mean 0.028). Reset on every `CollectSkinOverlays` /
    /// `CollectSkinOverlaysAlt` entry so Zone 2 (`OV_OIL_LOWER`) shares Zone 0/1's
    /// guaranteed-resident handle without ever caching a stale handle across builds.
    static CURRENT_GLOSS_OIL_HANDLE: Cell<u32> = const { Cell::new(0) };
    /// Active `CharacterSlot` index (`0..=3`, or `u8::MAX` if untracked) while inside
    /// `ApplyPedDecorations` (`0x143745230`) -> `GetItemTagHashes` (`0x143E46150`).
    static CURRENT_DECO_APPLY_SLOT: Cell<u8> = const { Cell::new(u8::MAX) };
    /// Ensures we inject `FACEPAINT_DEC_HASH[si]` at most once per `ApplyPedDecorations` call.
    static CURRENT_DECO_APPLY_INJECTED: Cell<bool> = const { Cell::new(false) };
    /// Active `CharacterSlot` index (`0..=3`, or `u8::MAX` if untracked / ambient NPC) while
    /// inside `ComposeVariation` (`0x142791FA0`) -> `ResolvePieceAssets` (`0x142790680`).
    static CURRENT_RESOLVE_SLOT: Cell<u8> = const { Cell::new(u8::MAX) };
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
struct AtArrMutU32 {
    cap: u32,
    count: u32,
    data: *mut u32,
}

#[repr(C)]
struct AtArrMutF32 {
    cap: u32,
    count: u32,
    data: *mut f32,
}

#[repr(C)]
struct SlicePtr {
    ptr: *const usize,
    len: u32,
    _pad: u32,
}

#[repr(C)]
struct SliceF32 {
    ptr: *const f32,
    len: u32,
    _pad: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct DecoEntry16 {
    dec: usize,
    opacity: f32,
    pad: u32,
}

#[repr(C)]
struct DecoEntrySpan {
    ptr: *const DecoEntry16,
    count: u32,
    _pad: u32,
}

#[repr(C)]
struct AtArrSharedPtr {
    cap: u32,
    count: u32,
    data: *mut [usize; 2],
}

const _: () = assert!(std::mem::size_of::<DecoEntry16>() == 16);
const _: () = assert!(std::mem::size_of::<DecoEntrySpan>() == 16);

/// 16-byte aligned static storage for a synthetic `CPedDecoration` (`0xE0`) and its up to 4
/// `CPedDecorationLayer` (`0x140` each) records. Engine SIMD (`vmovaps`) reads `+0x20/+0x30`
/// of `CPedDecoration` and `+0xE0/+0xF0/+0x100` of `CPedDecorationLayer`, so 16-byte alignment
/// is mandatory.
#[repr(C, align(16))]
struct FacepaintDecoSlot {
    dec: [u8; DECO_STRUCT_SIZE],
    layers: [[u8; DECO_LAYER_SIZE]; DECO_MAX_LAYERS],
}

const _: () = assert!(std::mem::size_of::<FacepaintDecoSlot>() == DECO_STRUCT_SIZE + DECO_MAX_LAYERS * DECO_LAYER_SIZE);
const _: () = assert!(std::mem::align_of::<FacepaintDecoSlot>() >= 16);
const _: () = assert!(std::mem::offset_of!(FacepaintDecoSlot, dec) == 0);
const _: () = assert!(std::mem::offset_of!(FacepaintDecoSlot, layers) == DECO_STRUCT_SIZE);

struct FacepaintDecoPool(UnsafeCell<[[FacepaintDecoSlot; DECO_RING_PER_SLOT]; 4]>);
// SAFETY: Ring-slot writes are serialized by `FACEPAINT_POOL_META` and each update advances
// to a fresh ring slot so in-flight render jobs never race with active slider writes.
unsafe impl Sync for FacepaintDecoPool {}

static FACEPAINT_DECO_POOL: FacepaintDecoPool = FacepaintDecoPool(UnsafeCell::new(
    [const {
        [const {
            FacepaintDecoSlot {
                dec: [0u8; DECO_STRUCT_SIZE],
                layers: [[0u8; DECO_LAYER_SIZE]; DECO_MAX_LAYERS],
            }
        }; DECO_RING_PER_SLOT]
    }; 4],
));

struct FacepaintPoolMeta {
    template_ready: bool,
    template_dec: [u8; DECO_STRUCT_SIZE],
    template_layer: [u8; DECO_LAYER_SIZE],
    next_ring: [usize; 4],
    active_packed: [u32; 4],
    active_ch_mask: [u32; 4],
    active_f0c: [u32; 4],
    active_ptr: [usize; 4],
}

static FACEPAINT_POOL_META: Mutex<FacepaintPoolMeta> = Mutex::new(FacepaintPoolMeta {
    template_ready: false,
    template_dec: [0u8; DECO_STRUCT_SIZE],
    template_layer: [0u8; DECO_LAYER_SIZE],
    next_ring: [0; 4],
    active_packed: [0; 4],
    active_ch_mask: [0; 4],
    active_f0c: [0; 4],
    active_ptr: [0; 4],
});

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
        let (bits, fp_bits, app_bits) = if enabled {
            state::effective_preset(slot)
                .map(|p| {
                    (
                        p.details.pack_u64(),
                        p.details.pack_facepaint_u32(),
                        p.details.pack_appearance_u32(),
                    )
                })
                .unwrap_or((0, 0, 0))
        } else {
            (0, 0, 0)
        };
        let si = slot_idx(slot);
        DESIRED_PACKED[si].store(bits, Ordering::Release);
        DESIRED_FACEPAINT[si].store(fp_bits, Ordering::Release);
        DESIRED_APPEARANCE[si].store(app_bits, Ordering::Release);
    }
}

#[inline]
pub fn desired_details(slot: CharacterSlot) -> BodyDetails {
    let si = slot_idx(slot);
    BodyDetails::unpack_all(
        DESIRED_PACKED[si].load(Ordering::Acquire),
        DESIRED_FACEPAINT[si].load(Ordering::Acquire),
        DESIRED_APPEARANCE[si].load(Ordering::Acquire),
    )
}

/// Records an explicit user-selected `CSkinTone` hash for `slot` (`0` resets to stock tone)
/// so tanlines dynamically re-calibrate on all 4 characters including Mandy & Vicky.
pub fn set_user_skin_tone(slot: CharacterSlot, tone_hash: u32) {
    USER_SKIN_TONE[slot_idx(slot)].store(tone_hash, Ordering::Release);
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
/// the Xbox title's `CSkinTone` (`0x1427BE5E0`) and `CSkinBase` (`0x1427BE570`) tables, matching `0x141922500`.
pub(crate) fn read_live_skin_chromo(tone_hash: u32) -> Option<[f32; 3]> {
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
    let user_tone = USER_SKIN_TONE[slot_idx(slot)].load(Ordering::Acquire);
    let tone_hash = if user_tone != 0 {
        user_tone
    } else {
        match slot {
            // Mandy & Vicky share body meshes with ambient NPCs, so pin their proven character hashes
            // unless the user explicitly chose a custom Skin Tone in Body Studio.
            CharacterSlot::Mandy => SKIN_TONE_MANDY,
            CharacterSlot::Vicky => SKIN_TONE_VICKY,
            // Lucia & Jason wear protagonist-exclusive body meshes; read live captured `[out_obj + 0x2D4]`.
            CharacterSlot::Lucia | CharacterSlot::Jason => {
                let captured = LAST_SKIN_TONE[slot_idx(slot)].load(Ordering::Relaxed);
                if captured != 0 { captured } else { SKIN_TONE_DEFAULT }
            }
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
    if rva::LUCIA_BODYUPPERS.contains(&item) || item == 0xC4A5_0FF5 {
        return Some((CharacterSlot::Lucia, 1));
    }
    if rva::LUCIA_BODYLOWERS.contains(&item) || item == 0x5BA5_864B {
        return Some((CharacterSlot::Lucia, 2));
    }
    if item == 0x768F_20FB {
        return Some((CharacterSlot::Mandy, 1));
    }
    if item == 0x1EE1_EFB2 {
        return Some((CharacterSlot::Mandy, 2));
    }
    if item == 0xC4F3_ABEA {
        return Some((CharacterSlot::Vicky, 1));
    }
    if item == 0x0D0F_4C0D {
        return Some((CharacterSlot::Vicky, 2));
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
        let shade = details.effective_body_skin_shade();
        let mut extra = [(0u32, 0i32); 12];
        let mut extra_n = collect_active_overlays(details, zone, &mut extra);
        if zone == 1 && needs_mandy_native_areola_overlay(slot, shade) && extra_n < extra.len() {
            extra[extra_n] = (OV_AREOLA_FR1_NATIVE, 100);
            extra_n += 1;
        }
        if zone == 2 && extra_n < extra.len() {
            match shade {
                Some(BodySkinShade::RichBrown) => {
                    extra[extra_n] = (OV_GENITAL_RICH_BROWN, 100);
                    extra_n += 1;
                }
                Some(BodySkinShade::DeepEbony) => {
                    extra[extra_n] = (OV_GENITAL_DEEP_EBONY, 100);
                    extra_n += 1;
                }
                _ => {}
            }
        }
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

/// Returns `true` when Mandy has swapped off her patched stock `27d85c83d55837f1` Light skin onto
/// another custom `BodySkinShade`, so she receives the Xbox title's native `fr1` Mode-5 areola overlay
/// (`OV_AREOLA_FR1_NATIVE = 0x961F_56BD`). Never fires on stock Mandy, `Light` (`Caucasian`) Mandy,
/// Lucia, Vicky, or Jason.
#[inline]
fn needs_mandy_native_areola_overlay(slot: CharacterSlot, shade: Option<BodySkinShade>) -> bool {
    slot == CharacterSlot::Mandy
        && matches!(
            shade,
            Some(
                BodySkinShade::PorcelainFair
                    | BodySkinShade::WarmGolden
                    | BodySkinShade::OliveMedium
                    | BodySkinShade::RichBrown
                    | BodySkinShade::DeepEbony
            )
        )
}

/// Returns `true` for hardcoded light-peach overlays that must be suppressed on dark skin shades
/// (`RichBrown` / `DeepEbony`) because they have no dark equivalent (e.g. Mandy's Mode-6 collarbone
/// & cleavage freckle overlay `0x98E8_CD3B`, `RGB 195,104,76`).
#[inline]
fn should_suppress_overlay_for_shade(h: u32, shade: Option<BodySkinShade>) -> bool {
    h == OV_MANDY_UPPER_PEACH
        && matches!(shade, Some(BodySkinShade::RichBrown | BodySkinShade::DeepEbony))
}

/// Remaps hardcoded light-peach Mode-6 vulva overlays (`0x5AC3_7A5F` / `0x187E_3975`) to retail
/// dark-brown vulva overlays when `BodySkinShade` is `RichBrown` (`0xDDD2_3F50`) or `DeepEbony`
/// (`0x775F_AC07`). Areola presets are intentionally untouched here so their exact original mask,
/// tile, UV offset, and shape stay 100% intact.
#[inline]
fn remap_nude_overlay_hash(h: u32, shade: Option<BodySkinShade>) -> u32 {
    if matches!(h, OV_GENITAL_LUCIA_STOCK | OV_GENITAL_MANDY_STOCK) {
        match shade {
            Some(BodySkinShade::RichBrown) => return OV_GENITAL_RICH_BROWN,
            Some(BodySkinShade::DeepEbony) => return OV_GENITAL_DEEP_EBONY,
            _ => {}
        }
    }
    h
}

/// Calibrates a Mode-5 areola overlay's chromophore delta `[d_mel, d_blend, d_hem]` when a custom
/// skin shade/tone with `base_chromo[1] > 0.05` (`melanin_blend > 0`) is active, preventing
/// hardcoded negative `d_blend` (such as Lucia's `-2.0`) from slamming `melanin_blend` down to
/// `0.0` (bright orange pheomelanin) while keeping the exact original mask, tile, UV, and shape.
#[inline]
fn tune_mode5_delta_for_skin(delta: [f32; 3], base_chromo: [f32; 3]) -> Option<[f32; 3]> {
    if base_chromo[1] <= 0.05 || delta[1] >= -0.25 {
        return None;
    }
    let new_mel = delta[0].max(0.075);
    let new_hem = delta[2].min(0.20);
    Some([new_mel, 0.0, new_hem])
}

/// Shared helper to merge our active `(preset_hash, opacity_pct)` entries into the Xbox title's `AtArrU32`/`AtArrI32`,
/// also remapping incompatible light-peach vulva overlays on dark skin shades.
/// Preserves every original entry's opacity (defaulting to `100` if `preset_ops` was null/mismatched).
unsafe fn merge_overlay_arrays(
    presets: *const AtArrU32,
    preset_ops: *const AtArrI32,
    extra: &[(u32, i32)],
    shade: Option<BodySkinShade>,
    p_buf: &mut [u32; 144],
    o_buf: &mut [i32; 144],
) -> (usize, bool) {
    let mut len = 0usize;
    let mut remapped = false;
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
                let orig_h = p_src[i];
                if should_suppress_overlay_for_shade(orig_h, shade) {
                    remapped = true;
                    continue;
                }
                let mapped = remap_nude_overlay_hash(orig_h, shade);
                if mapped != orig_h {
                    remapped = true;
                }
                p_buf[len] = mapped;
                o_buf[len] = o_src.map_or(100, |s| s[i]);
                len += 1;
            }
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
    (len, remapped)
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
        let shade = details.effective_body_skin_shade();
        let mut extra = [(0u32, 0i32); 12];
        let mut extra_n = collect_active_overlays(details, 0, &mut extra);
        if needs_mandy_native_areola_overlay(slot, shade) && extra_n < extra.len() {
            extra[extra_n] = (OV_AREOLA_FR1_NATIVE, 100);
            extra_n += 1;
        }
        if extra_n > 0 || matches!(shade, Some(BodySkinShade::RichBrown | BodySkinShade::DeepEbony)) {
            let mut p_buf = [0u32; 144];
            let mut o_buf = [100i32; 144];
            let (len, remapped) = unsafe {
                merge_overlay_arrays(
                    presets,
                    preset_ops,
                    &extra[..extra_n],
                    shade,
                    &mut p_buf,
                    &mut o_buf,
                )
            };
            if extra_n > 0 || remapped {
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
                    let first_h = if extra_n > 0 { extra[0].0 } else { 0 };
                    let first_op = if extra_n > 0 { extra[0].1 } else { 0 };
                    tracing::info!(
                        "vi_body [skinov-build]: slot={} injected={extra_n} remapped={remapped} total_presets={len} first={first_h:#010x}@{first_op}%",
                        slot.display_name(),
                    );
                }
                unsafe { orig(groups, group_ops, &new_p, &new_o, a5, a6, out) };
                return;
            }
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
        let shade = details.effective_body_skin_shade();
        let mut extra = [(0u32, 0i32); 12];
        let mut extra_n = collect_active_overlays(details, 0, &mut extra);
        if needs_mandy_native_areola_overlay(slot, shade) && extra_n < extra.len() {
            extra[extra_n] = (OV_AREOLA_FR1_NATIVE, 100);
            extra_n += 1;
        }
        if extra_n > 0 || matches!(shade, Some(BodySkinShade::RichBrown | BodySkinShade::DeepEbony)) {
            let mut p_buf = [0u32; 144];
            let mut o_buf = [100i32; 144];
            let (len, remapped) = unsafe {
                merge_overlay_arrays(
                    presets,
                    preset_ops,
                    &extra[..extra_n],
                    shade,
                    &mut p_buf,
                    &mut o_buf,
                )
            };
            if extra_n > 0 || remapped {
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
                    let first_h = if extra_n > 0 { extra[0].0 } else { 0 };
                    let first_op = if extra_n > 0 { extra[0].1 } else { 0 };
                    tracing::info!(
                        "vi_body [skinov-build-alt]: slot={} injected={extra_n} remapped={remapped} total_presets={len} first={first_h:#010x}@{first_op}%",
                        slot.display_name(),
                    );
                }
                unsafe { orig(groups, group_ops, &new_p, &new_o, out) };
                return;
            }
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

// --- Hook 7: PackMode5Overlays (`0x00AD_25D0`) ---
// Verified against `0x140AD25D0..0x140AD284A`:
// Mode 5 packs `count = *(i32*)(builder + 0x9D0)` layers from `builder + 0x7D0` (stride `0x80`)
// into `0x5C`-byte (92-byte) GPU records at `out_buf + (offset_u16 as u16) + e * 0x5C`, with
// `delta_chromo = [d_mel, d_blend, d_hem]` at `[entry + 0x00..+0x0B]`.
// Keeps the character's exact original areola preset (`0x961F_56BD`, `0x184A_1DB7`, `0xF2B0_0C3C`,
// `game-mandy-areola`, etc.) 100% intact (exact mask, tile, UV offset, size, and shape) and ONLY
// clamps negative `delta_melanin_blend` when a custom skin shade/tone with `melanin_blend > 0.05`
// is active so areolae never blow out to neon orange.
unsafe extern "system" fn hook_pack_mode5_overlays(
    builder: usize,
    out_buf: *mut u8,
    offset_u16: u32,
    tex_table: usize,
) {
    let orig_addr = ORIG_PACK_MODE5_OVERLAYS.load(Ordering::Acquire);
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
    let si = slot_idx(slot);
    let details = desired_details(slot);
    let has_custom_tone = USER_SKIN_TONE[si].load(Ordering::Relaxed) != 0;
    if details.effective_body_skin_shade().is_none() && !has_custom_tone {
        return;
    }
    if !is_valid_ptr(builder) || out_buf.is_null() {
        return;
    }
    let count = unsafe { rd::<i32>(builder + 0x9D0) }.unwrap_or(0);
    if count <= 0 || count > 16 {
        return;
    }

    // Exact validity predicate verified at `0x140AD26B1..0x140AD26D3`.
    let mut written = 0usize;
    for i in 0..(count as usize) {
        let layer = builder + 0x7D0 + i * 0x80;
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

    let (tone_hash, base_chromo) = skin_base_chromo_for_slot(slot);
    if base_chromo[1] <= 0.05 {
        return;
    }

    let base_ptr = unsafe { out_buf.add((offset_u16 as u16) as usize) };
    for e in 0..written {
        let entry = unsafe { base_ptr.add(e * 0x5C) };
        let d0 = unsafe { (entry as *const f32).read_unaligned() };
        let d1 = unsafe { (entry.add(0x04) as *const f32).read_unaligned() };
        let d2 = unsafe { (entry.add(0x08) as *const f32).read_unaligned() };

        if let Some(rep) = tune_mode5_delta_for_skin([d0, d1, d2], base_chromo) {
            unsafe {
                (entry as *mut f32).write_unaligned(rep[0]);
                (entry.add(0x04) as *mut f32).write_unaligned(rep[1]);
                (entry.add(0x08) as *mut f32).write_unaligned(rep[2]);
            }
            if LOG_SKINOV_MODE5_BUDGET[si]
                .try_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_sub(1))
                .is_ok()
            {
                tracing::info!(
                    "vi_body [skinov-mode5-tune]: slot={} tone={tone_hash:#010x} base=[{:.3},{:.3},{:.3}] delta=[{d0:.3},{d1:.3},{d2:.3}]->[{:.3},{:.3},{:.3}]",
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

// =================================================================================================
// Native `CPedDecoration` (`0x378AD10C` `heads`) / `PS_DecorationBlend` Facepaint Pipeline
// =================================================================================================
// Verified against `game_scarlett_master.exe` (1.0.2.1) & `PS_DecorationBlend`:
// - Step A (`CPedDecoration` -> `PS_DecorationBlend`) bakes all `heads` layers into MRT0 (Albedo),
//   MRT1 (Normal), and MRT2 (Material [metallic, roughness, AO]).
// - By injecting Facepaint as Layer 0 of `heads`, ALL native makeup (eyeshadow, eyeliner, blush,
//   foundation, lipstick, lip gloss, lip liner) renders natively ON TOP of all 15 facepaint styles.
// - Smooth flat tangent-space normal (`const_extra[0] = 0x00FF_7F7F`) + user-selectable PBR finish
//   (`const_extra[1]`: Glossy / Wet Gloss / Satin / Matte) completely eliminate Mode 8 flour grain.

#[inline]
fn srgb_to_linear_u8(c: u8) -> u8 {
    let s = (c as f32) / 255.0;
    let lin = if s <= 0.04045 {
        s / 12.92
    } else {
        ((s + 0.055) / 1.055).powf(2.4)
    };
    (lin * 255.0).round().clamp(0.0, 255.0) as u8
}

#[inline]
fn pack_linear_rgb(srgb: [u8; 3]) -> u32 {
    let r = srgb_to_linear_u8(srgb[0]) as u32;
    let g = srgb_to_linear_u8(srgb[1]) as u32;
    let b = srgb_to_linear_u8(srgb[2]) as u32;
    (b << 16) | (g << 8) | r
}

#[inline]
fn facepaint_dec_hash_to_slot(hash: u32) -> Option<usize> {
    FACEPAINT_DEC_HASH.iter().position(|&h| h == hash)
}

#[inline]
fn is_our_facepaint_dec(ptr: usize) -> bool {
    let base_addr = FACEPAINT_DECO_POOL.0.get() as usize;
    let stride = std::mem::size_of::<FacepaintDecoSlot>();
    let total = stride * 4 * DECO_RING_PER_SLOT;
    ptr >= base_addr && ptr < base_addr + total && (ptr - base_addr) % stride == 0
}

#[inline]
fn read_le_u32(buf: &[u8], off: usize) -> u32 {
    u32::from_le_bytes([buf[off], buf[off + 1], buf[off + 2], buf[off + 3]])
}

#[inline]
fn write_le_u16(buf: &mut [u8], off: usize, v: u16) {
    buf[off..off + 2].copy_from_slice(&v.to_le_bytes());
}

#[inline]
fn write_le_u32(buf: &mut [u8], off: usize, v: u32) {
    buf[off..off + 4].copy_from_slice(&v.to_le_bytes());
}

#[inline]
fn write_le_u64(buf: &mut [u8], off: usize, v: u64) {
    buf[off..off + 8].copy_from_slice(&v.to_le_bytes());
}

#[inline]
fn write_le_f32(buf: &mut [u8], off: usize, v: f32) {
    buf[off..off + 4].copy_from_slice(&v.to_le_bytes());
}

/// Thread-safe read-only probe of the Xbox title's global texture store (`0x144F66960`).
/// Returns `(entry_ptr, first_u32)` so diagnostic logs immediately confirm whether
/// `CPedDecoration` streaming (`0x1425DBF90`) can resolve a `BC4_UNORM` mask hash.
fn lookup_texture_by_hash(hash: u64) -> (usize, u32) {
    let b = base();
    if b == 0 || hash == 0 {
        return (0, 0);
    }
    let f: unsafe extern "system" fn(u64) -> usize =
        unsafe { std::mem::transmute(b + rva::RVA_LOOKUP_TEXTURE_BY_HASH) };
    let ptr = unsafe { f(hash) };
    if is_valid_ptr(ptr) {
        let first = unsafe { rd::<u32>(ptr) }.unwrap_or(0);
        (ptr, first)
    } else {
        (ptr, 0)
    }
}

/// Strictly read-only diagnostic observer for retail `heads` (`0x378AD10C`) decorations returned
/// by `FindPedDecoration`. Never mutates our pinned `FACEPAINT_CH_MASK` (`0x05`) so random
/// diffuse-only NPC decals (`0x01`) cannot downgrade our Material finish channel.
fn observe_retail_head_deco(dec: usize) {
    if !is_valid_ptr(dec) || is_our_facepaint_dec(dec) {
        return;
    }
    if unsafe { rd::<u32>(dec + 0x6C) } != Some(DECO_CAT_HEADS) {
        return;
    }
    if LOG_FACEPAINT_LIVE_HEAD_BUDGET
        .try_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_sub(1))
        .is_ok()
    {
        let name = unsafe { rd::<u32>(dec + 0x04) }.unwrap_or(0);
        let ch_mask = unsafe { rd::<u32>(dec + 0x08) }.unwrap_or(0);
        let f0c = unsafe { rd::<u32>(dec + 0x0C) }.unwrap_or(0);
        let grp = unsafe { rd::<i32>(dec + 0x68) }.unwrap_or(-1);
        let r0 = unsafe { rd::<u16>(dec + 0x96) }.unwrap_or(0);
        let r1 = unsafe { rd::<u16>(dec + 0x98) }.unwrap_or(0);
        let r2 = unsafe { rd::<u16>(dec + 0x9A) }.unwrap_or(0);
        tracing::info!(
            "vi_body [facepaint-livehead]: retail heads dec={dec:#x} name={name:#010x} grp={grp} ch_mask={ch_mask:#x} f0c={f0c:#010x} res=[{r0},{r1},{r2}]"
        );
    }
}

fn ped_deco_store_arr_ptr() -> usize {
    let b = base();
    if b == 0 {
        return 0;
    }
    let store = unsafe { rd::<usize>(b + rva::RVA_PED_DECO_STORE_PTR) }.unwrap_or(0);
    if !is_valid_ptr(store) {
        return 0;
    }
    unsafe { rd::<usize>(store + 0x10) }.unwrap_or(0)
}

/// Exact anatomical tattoo zone derived from the Xbox title's live `CPedDecoration` struct (`+0x6C` cat,
/// `+0x0C` `record_uv`, `+0x20/+0x34/+0x40/+0x44` UV zone matrix, and `layers[0] + 0xDC` mode).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DecoTattooZone {
    Head,
    LeftArm,
    RightArm,
    Hands,
    Chest,
    Back,
    LeftLeg,
    RightLeg,
}

const DECO_CAT_UPPER_VAL: u32 = 0x3817_131D;
const DECO_CAT_LOWER_VAL: u32 = 0x4492_5BFD;

/// Pure geometric classifier matching the Xbox title's `hand_fr1` (`bodyuppers` UV1/UV2) and `feet_fr1`
/// (`bodylowers` UV1) meshes — verified with 0 mismatches across all 774 parlor `CPedDecoration`
/// records in `unnamed_1ae00000.pso`.
#[inline]
pub fn classify_deco_zone_fields(
    cat: u32,
    record_uv: u32,
    layer0_mode: u32,
    z00: f32,
    z11: f32,
    z20: f32,
    z21: f32,
) -> Option<DecoTattooZone> {
    let cu = if z00.is_finite() && z00.abs() > 1e-6 && z20.is_finite() {
        (0.5 - z20) / z00
    } else {
        0.5
    };
    let cv = if z11.is_finite() && z11.abs() > 1e-6 && z21.is_finite() {
        (0.5 - z21) / z11
    } else {
        0.5
    };
    match cat {
        DECO_CAT_HEADS => Some(DecoTattooZone::Head),
        DECO_CAT_LOWER_VAL => Some(if cu >= 0.5 {
            DecoTattooZone::LeftLeg
        } else {
            DecoTattooZone::RightLeg
        }),
        DECO_CAT_UPPER_VAL => {
            if record_uv == 2 {
                return Some(DecoTattooZone::Hands);
            }
            match layer0_mode {
                2 => Some(DecoTattooZone::Chest),
                3 => Some(DecoTattooZone::Back),
                4 | 5 => Some(if cu >= 0.5 {
                    DecoTattooZone::LeftArm
                } else {
                    DecoTattooZone::RightArm
                }),
                _ => {
                    if cv < 0.44 {
                        Some(if cu >= 0.5 {
                            DecoTattooZone::LeftArm
                        } else {
                            DecoTattooZone::RightArm
                        })
                    } else if cu >= 0.5 {
                        Some(DecoTattooZone::Back)
                    } else {
                        Some(DecoTattooZone::Chest)
                    }
                }
            }
        }
        _ => None,
    }
}

unsafe fn read_deco_zone(dec: usize) -> Option<DecoTattooZone> {
    if !is_valid_ptr(dec) {
        return None;
    }
    let cat = unsafe { rd::<u32>(dec + 0x6C) }?;
    let record_uv = unsafe { rd::<u32>(dec + 0x0C) }.unwrap_or(1);
    let z00 = unsafe { rd::<f32>(dec + 0x20) }.unwrap_or(1.0);
    let z11 = unsafe { rd::<f32>(dec + 0x34) }.unwrap_or(1.0);
    let z20 = unsafe { rd::<f32>(dec + 0x40) }.unwrap_or(0.0);
    let z21 = unsafe { rd::<f32>(dec + 0x44) }.unwrap_or(0.0);
    let lcnt = unsafe { rd::<u32>(dec + 0xA4) }.unwrap_or(0);
    let lptr = unsafe { rd::<usize>(dec + 0xA8) }.unwrap_or(0);
    let layer0_mode = if lcnt > 0 && is_valid_ptr(lptr) {
        unsafe { rd::<u32>(lptr + 0xDC) }.unwrap_or(0)
    } else {
        0
    };
    classify_deco_zone_fields(cat, record_uv, layer0_mode, z00, z11, z20, z21)
}

/// Read-only lookup of a retail `CPedDecoration` (or `CPedDecorationSet` member) anatomical
/// tattoo zone directly from the Xbox title's live `ped_deco_store` (`[base + 0x08F0_2DD8]`).
pub fn lookup_retail_deco_zone(deco_hash: u32) -> Option<DecoTattooZone> {
    let b = base();
    if b == 0 || deco_hash == 0 {
        return None;
    }
    let store = unsafe { rd::<usize>(b + rva::RVA_PED_DECO_STORE_PTR) }.unwrap_or(0);
    if !is_valid_ptr(store) {
        return None;
    }
    let orig_find = ORIG_FIND_PED_DECORATION.load(Ordering::Acquire);
    let find_fn: unsafe extern "system" fn(u32, usize, u32) -> usize = if orig_find != 0 {
        unsafe { std::mem::transmute(orig_find) }
    } else {
        unsafe { std::mem::transmute(b + rva::RVA_FIND_PED_DECORATION) }
    };
    let count = unsafe { rd::<u32>(store + 0x0C) }.unwrap_or(0);
    let arr = unsafe { rd::<usize>(store + 0x10) }.unwrap_or(0);
    if count > 0 && is_valid_ptr(arr) {
        let dec = unsafe { find_fn(count, arr, deco_hash) };
        if let Some(z) = unsafe { read_deco_zone(dec) } {
            return Some(z);
        }
    }
    // Check `CPedDecorationSet` table (`[store + 0x1C]` count, `[store + 0x20]` arr, `0x1425DC970`)
    // for multi-piece tattoo sets.
    let set_count = unsafe { rd::<u32>(store + 0x1C) }.unwrap_or(0);
    let set_arr = unsafe { rd::<usize>(store + 0x20) }.unwrap_or(0);
    if set_count > 0 && is_valid_ptr(set_arr) && count > 0 && is_valid_ptr(arr) {
        let find_set: unsafe extern "system" fn(u32, usize, u32) -> usize =
            unsafe { std::mem::transmute(b + 0x025D_C970) };
        let set_ptr = unsafe { find_set(set_count, set_arr, deco_hash) };
        if is_valid_ptr(set_ptr) {
            let m_cnt = unsafe { rd::<u32>(set_ptr + 0x0C) }.unwrap_or(0).min(16) as usize;
            let m_ptr = unsafe { rd::<usize>(set_ptr + 0x10) }.unwrap_or(0);
            if m_cnt > 0 && is_valid_ptr(m_ptr) {
                let mut found_head = false;
                for i in 0..m_cnt {
                    let mh = unsafe { rd::<u32>(m_ptr + i * 4) }.unwrap_or(0);
                    if mh == 0 {
                        continue;
                    }
                    let dec = unsafe { find_fn(count, arr, mh) };
                    if let Some(z) = unsafe { read_deco_zone(dec) } {
                        if z != DecoTattooZone::Head {
                            return Some(z);
                        }
                        found_head = true;
                    }
                }
                if found_head {
                    return Some(DecoTattooZone::Head);
                }
            }
        }
    }
    None
}

/// Read-only lookup of a retail `CPedDecoration` (or `CPedDecorationSet` member) category hash
/// (`0x378A_D10C` Head, `0x3817_131D` Upper Body, `0x4492_5BFD` Lower Body) directly from the Xbox title's
/// live `ped_deco_store` (`[base + 0x08F0_2DD8]`, verified at `0x143743846..0x143743895`).
#[allow(dead_code)]
pub fn lookup_retail_deco_category(deco_hash: u32) -> Option<u32> {
    let b = base();
    if b == 0 || deco_hash == 0 {
        return None;
    }
    let store = unsafe { rd::<usize>(b + rva::RVA_PED_DECO_STORE_PTR) }.unwrap_or(0);
    if !is_valid_ptr(store) {
        return None;
    }
    let orig_find = ORIG_FIND_PED_DECORATION.load(Ordering::Acquire);
    let find_fn: unsafe extern "system" fn(u32, usize, u32) -> usize = if orig_find != 0 {
        unsafe { std::mem::transmute(orig_find) }
    } else {
        unsafe { std::mem::transmute(b + rva::RVA_FIND_PED_DECORATION) }
    };
    let count = unsafe { rd::<u32>(store + 0x0C) }.unwrap_or(0);
    let arr = unsafe { rd::<usize>(store + 0x10) }.unwrap_or(0);
    if count > 0 && is_valid_ptr(arr) {
        let dec = unsafe { find_fn(count, arr, deco_hash) };
        if is_valid_ptr(dec) {
            return unsafe { rd::<u32>(dec + 0x6C) };
        }
    }
    // Check `CPedDecorationSet` table (`[store + 0x1C]` count, `[store + 0x20]` arr, `0x1425DC970`)
    // for multi-zone tattoo sets (e.g., upper+head neck/chest combos).
    let set_count = unsafe { rd::<u32>(store + 0x1C) }.unwrap_or(0);
    let set_arr = unsafe { rd::<usize>(store + 0x20) }.unwrap_or(0);
    if set_count > 0 && is_valid_ptr(set_arr) && count > 0 && is_valid_ptr(arr) {
        let find_set: unsafe extern "system" fn(u32, usize, u32) -> usize =
            unsafe { std::mem::transmute(b + 0x025D_C970) };
        let set_ptr = unsafe { find_set(set_count, set_arr, deco_hash) };
        if is_valid_ptr(set_ptr) {
            let m_cnt = unsafe { rd::<u32>(set_ptr + 0x0C) }.unwrap_or(0).min(16) as usize;
            let m_ptr = unsafe { rd::<usize>(set_ptr + 0x10) }.unwrap_or(0);
            if m_cnt > 0 && is_valid_ptr(m_ptr) {
                // Prefer Upper (0x3817_131D) / Lower (0x4492_5BFD) / Head (0x378A_D10C)
                let mut found_head = false;
                for i in 0..m_cnt {
                    let mh = unsafe { rd::<u32>(m_ptr + i * 4) }.unwrap_or(0);
                    if mh == 0 {
                        continue;
                    }
                    let dec = unsafe { find_fn(count, arr, mh) };
                    if is_valid_ptr(dec) {
                        match unsafe { rd::<u32>(dec + 0x6C) } {
                            Some(cat @ (0x3817_131D | 0x4492_5BFD)) => return Some(cat),
                            Some(0x378A_D10C) => found_head = true,
                            _ => {}
                        }
                    }
                }
                if found_head {
                    return Some(0x378A_D10C);
                }
            }
        }
    }
    None
}

fn find_retail_head_template(count: u32, arr: usize) -> Option<(usize, usize)> {
    if count == 0 || !is_valid_ptr(arr) {
        return None;
    }
    let n = (count as usize).min(16384);
    let mut fallback: Option<(usize, usize)> = None;
    for i in 0..n {
        let dec = arr + i * DECO_STRUCT_SIZE;
        let name = unsafe { rd::<u32>(dec + 0x04) }.unwrap_or(0);
        let cat = unsafe { rd::<u32>(dec + 0x6C) }.unwrap_or(0);
        if cat != DECO_CAT_HEADS {
            continue;
        }
        let lcnt = unsafe { rd::<u32>(dec + 0xA4) }.unwrap_or(0);
        let lptr = unsafe { rd::<usize>(dec + 0xA8) }.unwrap_or(0);
        if lcnt == 0 || !is_valid_ptr(lptr) {
            continue;
        }
        let extra_a = unsafe { rd::<u64>(dec + 0x70) }.unwrap_or(1);
        let extra_b = unsafe { rd::<u64>(dec + 0x78) }.unwrap_or(1);
        let extra_c = unsafe { rd::<u64>(dec + 0x80) }.unwrap_or(1);
        let extra_d = unsafe { rd::<u64>(dec + 0x88) }.unwrap_or(1);
        if extra_a != 0 || extra_b != 0 || extra_c != 0 || extra_d != 0 {
            continue;
        }
        if name == RETAIL_HEAD_TEMPLATE_HASH {
            return Some((dec, lptr));
        }
        if fallback.is_none() && unsafe { rd::<i32>(dec + 0x68) }.unwrap_or(-1) == 2 {
            fallback = Some((dec, lptr));
        }
    }
    fallback
}

/// Nudges bit-exact identity `[1.0, 1.0, 0.0, 0.0]` to `[1.00001, 1.0, 0.0, 0.0]` so `grp == 2`
/// single-layer facepaint never hits `SubmitPedDecorations`'s identity shortcut (`0x140FEAE25`)
/// that bypasses `EnqueueDecoBake` -> `RenderDecorationBlend`.
#[inline]
fn non_identity_facepaint_uv(uv: [f32; 4]) -> [f32; 4] {
    let [su, sv, tu, tv] = uv;
    if su == 1.0 && sv == 1.0 && tu == 0.0 && tv == 0.0 {
        [1.00001, sv, tu, tv]
    } else {
        uv
    }
}

fn prepare_facepaint_dec(si: usize, store_count: u32, store_arr: usize) -> usize {
    let Some(slot) = slot_from_idx(si as u8) else {
        return 0;
    };
    let details = desired_details(slot);
    let fp_packed = details.pack_facepaint_u32();
    if fp_packed == 0 || details.facepaint_style == FacepaintStyle::Off {
        return 0;
    }
    let layer_specs = details.facepaint_style.layers();
    if layer_specs.is_empty() || layer_specs.len() > DECO_MAX_LAYERS {
        return 0;
    }

    let (dec_addr, built_info) = {
        let mut meta = FACEPAINT_POOL_META
            .lock()
            .unwrap_or_else(|e| e.into_inner());

        if !meta.template_ready {
            let Some((tmpl_dec, tmpl_layer)) = find_retail_head_template(store_count, store_arr) else {
                return 0;
            };
            unsafe {
                std::ptr::copy_nonoverlapping(
                    tmpl_dec as *const u8,
                    meta.template_dec.as_mut_ptr(),
                    DECO_STRUCT_SIZE,
                );
                std::ptr::copy_nonoverlapping(
                    tmpl_layer as *const u8,
                    meta.template_layer.as_mut_ptr(),
                    DECO_LAYER_SIZE,
                );
            }
            meta.template_ready = true;
            let t_ch = read_le_u32(&meta.template_dec, 0x08);
            let t_0c = read_le_u32(&meta.template_dec, 0x0C);
            tracing::info!(
                "vi_body [facepaint-deco]: cloned retail heads template dec={tmpl_dec:#x} layer={tmpl_layer:#x} ch_mask={t_ch:#x} f0c={t_0c:#010x}"
            );
        }

        let eff_ch_mask = FACEPAINT_CH_MASK;
        let eff_f0c = read_le_u32(&meta.template_dec, 0x0C);

        if meta.active_packed[si] == fp_packed
            && meta.active_ch_mask[si] == eff_ch_mask
            && meta.active_f0c[si] == eff_f0c
            && meta.active_ptr[si] != 0
        {
            return meta.active_ptr[si];
        }

        let ring_idx = meta.next_ring[si];
        meta.next_ring[si] = (ring_idx + 1) % DECO_RING_PER_SLOT;

        let slot_ptr: *mut FacepaintDecoSlot = unsafe {
            &mut (*FACEPAINT_DECO_POOL.0.get())[si][ring_idx] as *mut FacepaintDecoSlot
        };
        let dec_addr = slot_ptr as usize;
        let layers_addr = unsafe { (&(*slot_ptr).layers) as *const _ as usize };
        let n_layers = layer_specs.len();
        let custom_rgb = details.facepaint_color.rgb();
        let ce1_finish = details.facepaint_finish.const_extra_1();
        let fp_op = details.facepaint_opacity.clamp(0.0, 1.0);
        let layer_flags = FACEPAINT_FLAG_CONST_MATERIAL;
        let res_arr: [u16; 5] = [1024, 0, 512, 0, 0];

        unsafe {
            let dst = &mut *slot_ptr;
            dst.dec.copy_from_slice(&meta.template_dec);
            write_le_u32(&mut dst.dec, 0x04, FACEPAINT_DEC_HASH[si]);
            write_le_u32(&mut dst.dec, 0x08, eff_ch_mask);
            write_le_u32(&mut dst.dec, 0x0C, eff_f0c);
            // Explicitly zero under-skin tattoo ink bleed (`f54 = 0.0`) and place Facepaint in
            // `grp = 2` (the Xbox title's native Makeup/Cosmetics `heads` group, matching retail template
            // `0x3625c4ac`), NOT `grp = 0` (Head Tattoos, `f54 = 0.75..1.00`). Otherwise
            // `MergePedDecorations` (`0x140EFAD30`) merges Facepaint with any equipped Head Tattoo
            // and runs `vmaxss f54`, sinking the entire Facepaint under the skin and dimming it!
            write_le_u32(&mut dst.dec, 0x54, 0.0f32.to_bits());
            write_le_u32(&mut dst.dec, 0x68, 2);
            write_le_u32(&mut dst.dec, 0x6C, DECO_CAT_HEADS);
            write_le_u64(&mut dst.dec, 0x70, 0);
            write_le_u64(&mut dst.dec, 0x78, 0);
            write_le_u64(&mut dst.dec, 0x80, 0);
            write_le_u64(&mut dst.dec, 0x88, 0);
            for c in 0..5 {
                write_le_u16(&mut dst.dec, 0x96 + c * 2, res_arr[c]);
            }
            write_le_u32(&mut dst.dec, 0xA0, n_layers as u32);
            write_le_u32(&mut dst.dec, 0xA4, n_layers as u32);
            write_le_u64(&mut dst.dec, 0xA8, layers_addr as u64);
            // Unique cache UID for RT cache (`0x140C8E750`): invalidates cleanly on any slider or
            // live-head metadata update without colliding with bits 0..27 (`fp_packed`) or `0xFA5E`.
            let base_uid = 0xFA5E_0000_0000_0000u64
                | ((si as u64) << 44)
                | (((eff_ch_mask & 0x1F) as u64) << 36)
                | (fp_packed as u64);
            let f0c_mix = ((eff_f0c as u64).wrapping_mul(0x9E37_79B9) & 0x000F_FFFF) << 28;
            let cache_uid = base_uid ^ f0c_mix;
            write_le_u64(&mut dst.dec, 0xC0, cache_uid);

            for (li, spec) in layer_specs.iter().enumerate() {
                let lbuf = &mut dst.layers[li];
                lbuf.copy_from_slice(&meta.template_layer);
                write_le_u64(lbuf, 0x00, 0);
                write_le_u64(lbuf, 0x08, spec.mask_hash); // textures[0] = BC4_UNORM head mask
                write_le_u64(lbuf, 0x10, 0);
                write_le_u64(lbuf, 0x18, 0);
                write_le_u64(lbuf, 0x20, 0);
                write_le_u64(lbuf, 0x28, 0);
                write_le_u32(lbuf, 0x30, 0); // const_diffuse = 0
                write_le_u32(lbuf, 0x34, FACEPAINT_FLAT_NORMAL); // const_extra[0] = smooth normal
                write_le_u32(lbuf, 0x38, ce1_finish); // const_extra[1] = Glossy/WetGloss/Satin/Matte

                let srgb = match custom_rgb {
                    Some([r, g, b]) => [
                        ((r as f32) * spec.custom_scale).round().clamp(0.0, 255.0) as u8,
                        ((g as f32) * spec.custom_scale).round().clamp(0.0, 255.0) as u8,
                        ((b as f32) * spec.custom_scale).round().clamp(0.0, 255.0) as u8,
                    ],
                    None => spec.default_srgb,
                };
                let lin_rgb = pack_linear_rgb(srgb);
                let gpu_magic = match spec.mask_channel {
                    FacepaintMaskChannel::Alpha => FACEPAINT_GPU_MAGIC_ALPHA,
                    FacepaintMaskChannel::Red => FACEPAINT_GPU_MAGIC_RED,
                };
                // Payload carried verbatim by `0x140231D72`/`0x140231DB7` to GPU layer `+0x34`/`+0x44`,
                // consumed & zeroed to 0 by `hook_render_decoration_blend` before GPU execution.
                write_le_u32(lbuf, 0x3C, lin_rgb);
                write_le_u32(lbuf, 0x40, gpu_magic);
                match spec.mask_channel {
                    FacepaintMaskChannel::Alpha => {
                        write_le_u32(lbuf, 0x44, 0xFF00_0000);
                        write_le_u32(lbuf, 0x48, 0);
                        write_le_u32(lbuf, 0x4C, 0);
                    }
                    FacepaintMaskChannel::Red => {
                        write_le_u32(lbuf, 0x44, 0);
                        write_le_u32(lbuf, 0x48, 0xFF00_0000);
                        write_le_u32(lbuf, 0x4C, 0);
                    }
                }

                write_le_u32(lbuf, 0xD0, layer_flags);
                // Bake opacity directly into layer (+0xD4) so unsorted `ops` in `0x141F8F780`
                // can never zero out facepaint; Compose/Enqueue force our external weight to 1.0.
                write_le_f32(lbuf, 0xD4, fp_op);
                write_le_f32(lbuf, 0xD8, 1.0); // saturation

                // Row-vector 3x4 UV transform at +0xE0..+0x110 (`vmovaps` 16-byte aligned),
                // transposed by `UpdateDecoJobs` (`0x140231F92..0x140232038`) into GPU `+0xA0..+0xC0`:
                //   u' = su * u + tu,  v' = sv * v + tv,  w = 1.0
                // Note: `SubmitPedDecorations` (`0x140FEAD73..0x140FEAE25`) and `ApplyPedDecorations`
                // (`0x143745675..0x1437456DF`) bypass `CanSkipDecoBake` + `EnqueueDecoBake` +
                // `RenderDecorationBlend` when `grp == 2`, `deco_count == 1`, `layer_count == 1`,
                // and `uv_mat` is bit-exact identity — which leaves `colours[0]` unpatched
                // (`0xFF00_0000` solid black!) on saves with 0 retail makeup. Using
                // `non_identity_facepaint_uv` nudges bit-exact identity `su = 1.0` to `1.00001`
                // (0.01 texel across 1024px) so ALL 15 styles always route through
                // `EnqueueDecoBake` -> `RenderDecorationBlend`.
                let [su, sv, tu, tv] = non_identity_facepaint_uv(spec.uv_transform);
                let uv_mat: [f32; 12] = [
                    su,  0.0, 0.0, 0.0,
                    0.0, sv,  0.0, 0.0,
                    tu,  tv,  1.0, 0.0,
                ];
                for (k, &v) in uv_mat.iter().enumerate() {
                    write_le_f32(lbuf, 0xE0 + k * 4, v);
                }
                // Clear cached template runtime handles (+0x120..+0x134) so `0x1425DBF90` resolves
                // `spec.mask_hash` cleanly through native streaming.
                for k in 0..5 {
                    write_le_u32(lbuf, 0x120 + k * 4, 0);
                }
            }
        }

        meta.active_packed[si] = fp_packed;
        meta.active_ch_mask[si] = eff_ch_mask;
        meta.active_f0c[si] = eff_f0c;
        meta.active_ptr[si] = dec_addr;

        (
            dec_addr,
            (n_layers, ring_idx, eff_ch_mask, eff_f0c, layer_flags, res_arr, fp_op),
        )
    };

    // Probe texture store OUTSIDE `FACEPAINT_POOL_META` lock so no mutex is ever held across game calls.
    if LOG_FACEPAINT_DECO_BUDGET
        .try_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_sub(1))
        .is_ok()
    {
        let (n_layers, ring_idx, eff_ch_mask, eff_f0c, layer_flags, res_arr, fp_op) = built_info;
        let tex0_hash = layer_specs[0].mask_hash;
        let (tex0_ptr, tex0_u32) = lookup_texture_by_hash(tex0_hash);
        tracing::info!(
            "vi_body [facepaint-deco]: built slot={} style={:?} color={:?} finish={:?} op={fp_op:.2} layers={n_layers} ring={ring_idx} ptr={dec_addr:#x} ch_mask={eff_ch_mask:#x} f0c={eff_f0c:#010x} lflags={layer_flags:#x} res=[{},{},{}] tex0={tex0_hash:#018x} lookup={tex0_ptr:#x}({tex0_u32:#x})",
            slot.display_name(),
            details.facepaint_style,
            details.facepaint_color,
            details.facepaint_finish,
            res_arr[0],
            res_arr[1],
            res_arr[2],
        );
    }

    dec_addr
}

// --- Hook 10: CollectPedDecorations (`0x0278_EF10`) ---
unsafe extern "system" fn hook_collect_ped_decorations(
    dec_hashes: *mut AtArrMutU32,
    dec_opacities: *mut AtArrMutF32,
    flag: u32,
    item_hash: u32,
    variant: u32,
) {
    let orig_addr = ORIG_COLLECT_PED_DECORATIONS.load(Ordering::Acquire);
    if orig_addr == 0 {
        return;
    }
    let orig: unsafe extern "system" fn(*mut AtArrMutU32, *mut AtArrMutF32, u32, u32, u32) =
        unsafe { std::mem::transmute(orig_addr) };

    unsafe { orig(dec_hashes, dec_opacities, flag, item_hash, variant) };

    let Some((slot, zone)) = classify_body_item(item_hash) else {
        return;
    };
    if zone != 1 {
        return;
    }
    let details = desired_details(slot);
    if details.facepaint_style == FacepaintStyle::Off || details.facepaint_opacity < 0.005 {
        return;
    }
    if dec_hashes.is_null() || dec_opacities.is_null() {
        return;
    }
    let fp_hash = FACEPAINT_DEC_HASH[slot_idx(slot)];

    unsafe {
        let h_cap = (*dec_hashes).cap as usize;
        let h_cnt = (*dec_hashes).count as usize;
        let h_data = (*dec_hashes).data;
        let o_cap = (*dec_opacities).cap as usize;
        let o_cnt = (*dec_opacities).count as usize;
        let o_data = (*dec_opacities).data;
        if h_cnt != o_cnt || !is_valid_ptr(h_data as usize) || !is_valid_ptr(o_data as usize) {
            return;
        }
        let existing = std::slice::from_raw_parts(h_data, h_cnt);
        if existing.contains(&fp_hash) {
            return;
        }
        if h_cnt < h_cap && o_cnt < o_cap {
            *h_data.add(h_cnt) = fp_hash;
            (*dec_hashes).count = (h_cnt + 1) as u32;
            // External weight is 1.0 because `details.facepaint_opacity` is baked into `layer +0xD4`.
            *o_data.add(o_cnt) = 1.0f32;
            (*dec_opacities).count = (o_cnt + 1) as u32;
            if LOG_FACEPAINT_COLLECT_BUDGET
                .try_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_sub(1))
                .is_ok()
            {
                tracing::info!(
                    "vi_body [facepaint-collect]: slot={} injected={fp_hash:#010x} cnt={}->{}/cap={h_cap}",
                    slot.display_name(),
                    h_cnt,
                    h_cnt + 1
                );
            }
        }
    }
}

// --- Hook 11: FindPedDecoration (`0x025D_C910`) ---
unsafe extern "system" fn hook_find_ped_decoration(
    count: u32,
    arr: usize,
    hash: u32,
) -> usize {
    if let Some(si) = facepaint_dec_hash_to_slot(hash) {
        let store_arr = ped_deco_store_arr_ptr();
        if store_arr == 0 || arr == store_arr {
            let ptr = prepare_facepaint_dec(si, count, arr);
            if ptr != 0 {
                return ptr;
            }
        }
    }
    let orig_addr = ORIG_FIND_PED_DECORATION.load(Ordering::Acquire);
    if orig_addr == 0 {
        return 0;
    }
    let orig: unsafe extern "system" fn(u32, usize, u32) -> usize =
        unsafe { std::mem::transmute(orig_addr) };
    let res = unsafe { orig(count, arr, hash) };
    if res != 0 {
        observe_retail_head_deco(res);
    }
    res
}

// --- Hook 12: CanSkipDecoBake (`0x00C8_E6B0`) ---
unsafe extern "system" fn hook_can_skip_deco_bake(dec: usize) -> u8 {
    if is_our_facepaint_dec(dec) {
        return 0;
    }
    let orig_addr = ORIG_CAN_SKIP_DECO_BAKE.load(Ordering::Acquire);
    if orig_addr == 0 {
        return 0;
    }
    let orig: unsafe extern "system" fn(usize) -> u8 = unsafe { std::mem::transmute(orig_addr) };
    unsafe { orig(dec) }
}

// --- Hook 13: PedDecoCompose (`0x00C8_E2D0`) ---
// Rotates our Facepaint `CPedDecoration` to the FIRST slot of the `heads` (`0x378AD10C`) group
// in `ped_comp + 0x120` while forcing its external opacity weight to `1.0f32` (since opacity is
// baked into `layer +0xD4`) and preserving exact relative order of all native makeup layers.
unsafe extern "system" fn hook_ped_deco_compose(
    mgr: usize,
    out_list: usize,
    decs: *const SlicePtr,
    ops: *const SliceF32,
    a5: u32,
) {
    let orig_addr = ORIG_PED_DECO_COMPOSE.load(Ordering::Acquire);
    if orig_addr == 0 {
        return;
    }
    let orig: unsafe extern "system" fn(usize, usize, *const SlicePtr, *const SliceF32, u32) =
        unsafe { std::mem::transmute(orig_addr) };

    if !decs.is_null() && !ops.is_null() {
        let d_len = unsafe { (*decs).len as usize };
        let o_len = unsafe { (*ops).len as usize };
        let d_ptr = unsafe { (*decs).ptr };
        let o_ptr = unsafe { (*ops).ptr };
        if d_len >= 1
            && d_len <= 32
            && d_len == o_len
            && is_valid_ptr(d_ptr as usize)
            && is_valid_ptr(o_ptr as usize)
        {
            let d_slice = unsafe { std::slice::from_raw_parts(d_ptr, d_len) };
            if let Some(fp_idx) = d_slice.iter().position(|&p| is_our_facepaint_dec(p)) {
                // `PedDecoCompose` (`0x140C8E330`) batches *contiguous* runs of matching
                // `(cat +0x6C, grp +0x68)`. Group all `DECO_CAT_HEADS` entries so:
                //   1. Non-head decorations keep their original relative order.
                //   2. Head `grp != 2` entries (e.g. `grp = 0` Head Tattoos, `f54 = 0.75..1.0`)
                //      stay isolated in their own run.
                //   3. All Head `grp == 2` entries form ONE contiguous run with our Facepaint
                //      strictly at Layer 0 (opacity 1.0) followed by all retail makeup in order.
                let o_slice = unsafe { std::slice::from_raw_parts(o_ptr, o_len) };
                let mut local_decs = [0usize; 32];
                let mut local_ops = [0.0f32; 32];
                let mut out_n = 0usize;
                let fp_dec = d_slice[fp_idx];

                // 1. Non-head decorations
                for i in 0..d_len {
                    if i == fp_idx {
                        continue;
                    }
                    if unsafe { rd::<u32>(d_slice[i] + 0x6C) } != Some(DECO_CAT_HEADS) {
                        local_decs[out_n] = d_slice[i];
                        local_ops[out_n] = o_slice[i];
                        out_n += 1;
                    }
                }
                // 2. Head non-makeup decorations (e.g. Head Tattoos, grp=0)
                for i in 0..d_len {
                    if i == fp_idx {
                        continue;
                    }
                    let cat = unsafe { rd::<u32>(d_slice[i] + 0x6C) };
                    let grp = unsafe { rd::<i32>(d_slice[i] + 0x68) };
                    if cat == Some(DECO_CAT_HEADS) && grp != Some(2) {
                        local_decs[out_n] = d_slice[i];
                        local_ops[out_n] = o_slice[i];
                        out_n += 1;
                    }
                }
                // 3. Head makeup batch (`grp == 2`): Facepaint strictly first, then retail makeup
                let fp_out_idx = out_n;
                local_decs[out_n] = fp_dec;
                local_ops[out_n] = 1.0f32;
                out_n += 1;
                for i in 0..d_len {
                    if i == fp_idx {
                        continue;
                    }
                    let cat = unsafe { rd::<u32>(d_slice[i] + 0x6C) };
                    let grp = unsafe { rd::<i32>(d_slice[i] + 0x68) };
                    if cat == Some(DECO_CAT_HEADS) && grp == Some(2) {
                        local_decs[out_n] = d_slice[i];
                        local_ops[out_n] = o_slice[i];
                        out_n += 1;
                    }
                }

                if LOG_FACEPAINT_COMPOSE_BUDGET
                    .try_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_sub(1))
                    .is_ok()
                {
                    tracing::info!(
                        "vi_body [facepaint-compose]: d_len={d_len} out_n={out_n} fp_idx={fp_idx}->fp_out={fp_out_idx} fp={fp_dec:#x}"
                    );
                }

                let new_decs = SlicePtr {
                    ptr: local_decs.as_ptr(),
                    len: out_n as u32,
                    _pad: 0,
                };
                let new_ops = SliceF32 {
                    ptr: local_ops.as_ptr(),
                    len: out_n as u32,
                    _pad: 0,
                };
                unsafe { orig(mgr, out_list, &new_decs, &new_ops, a5) };
                return;
            }
        }
    }

    unsafe { orig(mgr, out_list, decs, ops, a5) };
}

// --- Hook 13b: ApplyPedDecorations (`0x0374_5230`) ---
// Actual ped decoration render compositor (loops `ped_var` worn pieces, reads `0xD9F1087B` tags
// via `GetItemTagHashes`, resolves `CPedDecoration*` via `0x1437437D0` -> `FindPedDecoration`,
// allocates `ped_deco_rt_comp` even with 0 retail makeup, and calls `SubmitPedDecorations` ->
// `EnqueueDecoBake` -> `UpdateDecoJobs` -> `RenderDecorationBlend`).
unsafe extern "system" fn hook_apply_ped_decorations(
    comp_ctx: usize,
    ped_var: usize,
    flag: u32,
) {
    let orig_addr = ORIG_APPLY_PED_DECORATIONS.load(Ordering::Acquire);
    if orig_addr == 0 {
        return;
    }
    let orig: unsafe extern "system" fn(usize, usize, u32) =
        unsafe { std::mem::transmute(orig_addr) };

    let prev_slot = CURRENT_DECO_APPLY_SLOT.with(|c| c.get());
    let prev_inj = CURRENT_DECO_APPLY_INJECTED.with(|c| c.get());

    if let Some(slot) = identify_slot_from_ped_var(ped_var) {
        let details = desired_details(slot);
        if details.facepaint_style != FacepaintStyle::Off && details.facepaint_opacity >= 0.005 {
            CURRENT_DECO_APPLY_SLOT.with(|c| c.set(slot_idx(slot) as u8));
            CURRENT_DECO_APPLY_INJECTED.with(|c| c.set(false));
            if LOG_FACEPAINT_APPLY_BUDGET
                .try_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_sub(1))
                .is_ok()
            {
                tracing::info!(
                    "vi_body [facepaint-apply]: slot={} ped_var={ped_var:#x} flag={flag}",
                    slot.display_name()
                );
            }
        } else {
            CURRENT_DECO_APPLY_SLOT.with(|c| c.set(u8::MAX));
            CURRENT_DECO_APPLY_INJECTED.with(|c| c.set(false));
        }
    } else {
        CURRENT_DECO_APPLY_SLOT.with(|c| c.set(u8::MAX));
        CURRENT_DECO_APPLY_INJECTED.with(|c| c.set(false));
    }

    unsafe { orig(comp_ctx, ped_var, flag) };

    CURRENT_DECO_APPLY_SLOT.with(|c| c.set(prev_slot));
    CURRENT_DECO_APPLY_INJECTED.with(|c| c.set(prev_inj));
}

// --- Hook 13c: GetItemTagHashes (`0x03E4_6150`) ---
// Called inside `ApplyPedDecorations` (`0x1437453F2`) for each worn piece with `tag_hash == 0xD9F1087B`.
// Injects `FACEPAINT_DEC_HASH[si]` once per ped onto that character's body piece so the Xbox title natively
// submits our facepaint through `0x1437437D0` -> `SubmitPedDecorations` -> `EnqueueDecoBake` -> GPU!
unsafe extern "system" fn hook_get_item_tag_hashes(
    tbl_idx: u32,
    item_hash: u32,
    tag_hash: u32,
    out_hashes: *mut AtArrMutU32,
) -> u8 {
    let orig_addr = ORIG_GET_ITEM_TAG_HASHES.load(Ordering::Acquire);
    if orig_addr == 0 {
        return 0;
    }
    let orig: unsafe extern "system" fn(u32, u32, u32, *mut AtArrMutU32) -> u8 =
        unsafe { std::mem::transmute(orig_addr) };

    let ret = unsafe { orig(tbl_idx, item_hash, tag_hash, out_hashes) };

    if tag_hash != DECO_TAG_HASH || out_hashes.is_null() {
        return ret;
    }
    let cur_idx = CURRENT_DECO_APPLY_SLOT.with(|c| c.get());
    let Some(slot) = slot_from_idx(cur_idx) else {
        return ret;
    };
    if CURRENT_DECO_APPLY_INJECTED.with(|c| c.get()) {
        return ret;
    }
    let Some((item_slot, _zone)) = classify_body_item(item_hash) else {
        return ret;
    };
    if item_slot != slot {
        return ret;
    }

    let fp_hash = FACEPAINT_DEC_HASH[cur_idx as usize];
    unsafe {
        let cap = (*out_hashes).cap as usize;
        let cnt = (*out_hashes).count as usize;
        let data = (*out_hashes).data;
        if !is_valid_ptr(data as usize) || cnt >= cap {
            return ret;
        }
        let existing = std::slice::from_raw_parts(data, cnt);
        if !existing.contains(&fp_hash) {
            *data.add(cnt) = fp_hash;
            (*out_hashes).count = (cnt + 1) as u32;
        }
        CURRENT_DECO_APPLY_INJECTED.with(|c| c.set(true));
        if LOG_FACEPAINT_TAG_BUDGET
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_sub(1))
            .is_ok()
        {
            tracing::info!(
                "vi_body [facepaint-tag]: slot={} item={item_hash:#010x} injected={fp_hash:#010x} cnt={}->{}/cap={cap} orig_ret={ret}",
                slot.display_name(),
                cnt,
                cnt + 1
            );
        }
    }
    1
}

/// Rotates the first matching facepaint entry to index `0` in `entries[..len]` while preserving
/// exact relative order of all retail makeup entries and forcing `entries[0].opacity = 1.0`.
fn reorder_bake_entries_layer0(entries: &mut [DecoEntry16]) -> Option<usize> {
    let fp_idx = entries.iter().position(|e| is_our_facepaint_dec(e.dec))?;
    if fp_idx > 0 {
        let fp = entries[fp_idx];
        for k in (0..fp_idx).rev() {
            entries[k + 1] = entries[k];
        }
        entries[0] = fp;
    }
    entries[0].opacity = 1.0f32;
    Some(fp_idx)
}

// --- Hook 14: EnqueueDecoBake (`0x025D_A200`) ---
// Single caller in binary (`0x140FEBAFA`): pushes `0x158`-byte bake requests into `[mgr + 0x08]`.
// Guarantees our Facepaint `CPedDecoration` is Layer 0 (`index 0`) in BOTH `decs_span` (`r8`,
// copied into `[req + 0x118]` for multi-deco merge `0x140EFAD30`) AND `streamed_list` (`a10`,
// copied into `[req + 0x10]`), with external opacity forced to `1.0f32`.
unsafe extern "system" fn hook_enqueue_deco_bake(
    mgr: usize,
    uid_ptr: usize,
    decs_span: *const DecoEntrySpan,
    target_sp: usize,
    a5: usize,
    a6: usize,
    a7: usize,
    a8: usize,
    a9: usize,
    a10: usize,
) {
    let orig_addr = ORIG_ENQUEUE_DECO_BAKE.load(Ordering::Acquire);
    if orig_addr == 0 {
        return;
    }
    let orig: unsafe extern "system" fn(
        usize,
        usize,
        *const DecoEntrySpan,
        usize,
        usize,
        usize,
        usize,
        usize,
        usize,
        usize,
    ) = unsafe { std::mem::transmute(orig_addr) };

    if !decs_span.is_null() {
        let count = unsafe { (*decs_span).count as usize };
        let ptr = unsafe { (*decs_span).ptr };
        if count >= 1 && count <= 32 && is_valid_ptr(ptr as usize) {
            let slice = unsafe { std::slice::from_raw_parts(ptr, count) };
            if slice.iter().any(|e| is_our_facepaint_dec(e.dec)) {
                let mut local = [DecoEntry16 {
                    dec: 0,
                    opacity: 0.0,
                    pad: 0,
                }; 32];
                local[..count].copy_from_slice(slice);
                let fp_idx = reorder_bake_entries_layer0(&mut local[..count]).unwrap_or(0);

                // Keep `streamed_list` (`a10`, `AtArrSharedPtr` of `[ptr, ctrl_block]`) in exact
                // lockstep at index 0 so `0x1425DA3A1` matches without inserting a duplicate!
                let mut stream_idx: isize = -1;
                if is_valid_ptr(a10) {
                    let s_arr = a10 as *mut AtArrSharedPtr;
                    let s_cnt = unsafe { (*s_arr).count as usize };
                    let s_data = unsafe { (*s_arr).data };
                    if s_cnt >= 1 && s_cnt <= 32 && is_valid_ptr(s_data as usize) {
                        let s_slice = unsafe { std::slice::from_raw_parts_mut(s_data, s_cnt) };
                        if let Some(si) = s_slice.iter().position(|e| is_our_facepaint_dec(e[0])) {
                            stream_idx = si as isize;
                            if si > 0 {
                                let fp_sp = s_slice[si];
                                for k in (0..si).rev() {
                                    s_slice[k + 1] = s_slice[k];
                                }
                                s_slice[0] = fp_sp;
                            }
                        }
                    }
                }

                if LOG_FACEPAINT_ENQUEUE_BUDGET
                    .try_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_sub(1))
                    .is_ok()
                {
                    let fp_dec = local[0].dec;
                    let fp_ch = unsafe { rd::<u32>(fp_dec + 0x08) }.unwrap_or(0);
                    let fp_0c = unsafe { rd::<u32>(fp_dec + 0x0C) }.unwrap_or(0);
                    let (oth_ch, oth_0c) = if count >= 2 && is_valid_ptr(local[1].dec) {
                        (
                            unsafe { rd::<u32>(local[1].dec + 0x08) }.unwrap_or(0),
                            unsafe { rd::<u32>(local[1].dec + 0x0C) }.unwrap_or(0),
                        )
                    } else {
                        (0, 0)
                    };
                    let target_ptr = if is_valid_ptr(target_sp) {
                        unsafe { rd::<usize>(target_sp) }.unwrap_or(0)
                    } else {
                        0
                    };
                    tracing::info!(
                        "vi_body [facepaint-enqueue]: n={count} fp_idx={fp_idx}->0 stream_idx={stream_idx} fp_ch={fp_ch:#x} fp_0c={fp_0c:#010x} oth_ch={oth_ch:#x} oth_0c={oth_0c:#010x} target={target_ptr:#x}"
                    );
                }

                let new_span = DecoEntrySpan {
                    ptr: local.as_ptr(),
                    count: count as u32,
                    _pad: 0,
                };
                unsafe { orig(mgr, uid_ptr, &new_span, target_sp, a5, a6, a7, a8, a9, a10) };
                return;
            }
        }
    }

    unsafe { orig(mgr, uid_ptr, decs_span, target_sp, a5, a6, a7, a8, a9, a10) };
}

fn find_fp_in_mgr_requests(mgr: usize) -> Option<(usize, u32, usize, bool, u32, u32, u16, usize)> {
    if !is_valid_ptr(mgr) {
        return None;
    }
    let req_cnt = unsafe { rd::<u32>(mgr + 0x04) }.unwrap_or(0) as usize;
    if req_cnt == 0 || req_cnt > 128 {
        return None;
    }
    let req_arr = unsafe { rd::<usize>(mgr + 0x08) }.unwrap_or(0);
    if !is_valid_ptr(req_arr) {
        return None;
    }
    for ri in 0..req_cnt {
        let req = req_arr + ri * 0x158;
        let n_decs = unsafe { rd::<u32>(req + 0x0C) }.unwrap_or(0);
        if n_decs == 0 || n_decs > 32 {
            continue;
        }
        let decs_ptr = unsafe { rd::<usize>(req + 0x10) }.unwrap_or(0);
        if !is_valid_ptr(decs_ptr) {
            continue;
        }
        for di in 0..(n_decs as usize) {
            let dp = unsafe { rd::<usize>(decs_ptr + di * 16) }.unwrap_or(0);
            if is_our_facepaint_dec(dp) {
                let dec0 = unsafe { rd::<usize>(decs_ptr) }.unwrap_or(0);
                let dec0_is_fp = dec0 == dp;
                let dec0_ch = if is_valid_ptr(dec0) {
                    unsafe { rd::<u32>(dec0 + 0x08) }.unwrap_or(0)
                } else {
                    0
                };
                let tex0_h = unsafe { rd::<u32>(dp + DECO_STRUCT_SIZE + 0x120) }.unwrap_or(0);
                let res0 = unsafe { rd::<u16>(req + 0x144) }.unwrap_or(0);
                let target = unsafe { rd::<usize>(req + 0x128) }.unwrap_or(0);
                return Some((ri, n_decs, dp, dec0_is_fp, dec0_ch, tex0_h, res0, target));
            }
        }
    }
    None
}

fn deco_mgr_bucket_counts(mgr: usize) -> [u32; 5] {
    const BUCKETS: [usize; 5] = [0x30, 0x40, 0x50, 0x60, 0x70];
    let mut out = [0u32; 5];
    if !is_valid_ptr(mgr) {
        return out;
    }
    for (i, &off) in BUCKETS.iter().enumerate() {
        out[i] = unsafe { rd::<u32>(mgr + off + 0x04) }.unwrap_or(0);
    }
    out
}

// --- Hook 15: UpdateDecoJobs (`0x0023_1120`) ---
// Read-only diagnostic wrapper around `UpdateDecoJobs(mgr)`: logs before/after state ONLY when a
// pending `0x158`-byte bake request contains our Facepaint `CPedDecoration*`, proving immediately
// whether texture streaming (`0x1425DBF90`), RT validation (`0x14023159A`), and GPU job emission
// succeeded or stalled!
unsafe extern "system" fn hook_update_deco_jobs(mgr: usize) {
    let orig_addr = ORIG_UPDATE_DECO_JOBS.load(Ordering::Acquire);
    if orig_addr == 0 {
        return;
    }
    let orig: unsafe extern "system" fn(usize) = unsafe { std::mem::transmute(orig_addr) };

    let before = find_fp_in_mgr_requests(mgr);
    let b_before = if before.is_some() {
        deco_mgr_bucket_counts(mgr)
    } else {
        [0; 5]
    };

    unsafe { orig(mgr) };

    if let Some((ri, n_decs, fp_dec, dec0_is_fp, dec0_ch, tex0_before, res0, target)) = before {
        if LOG_FACEPAINT_UPDATE_BUDGET
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_sub(1))
            .is_ok()
        {
            let still_pending = find_fp_in_mgr_requests(mgr).is_some();
            let tex0_after = unsafe { rd::<u32>(fp_dec + DECO_STRUCT_SIZE + 0x120) }.unwrap_or(0);
            let b_after = deco_mgr_bucket_counts(mgr);
            tracing::info!(
                "vi_body [facepaint-update]: req={ri} n_decs={n_decs} dec0_fp={dec0_is_fp} dec0_ch={dec0_ch:#x} res0={res0} target={target:#x} tex0_h={tex0_before:#x}->{tex0_after:#x} still_pending={still_pending} buckets={b_before:?}->{b_after:?}"
            );
        }
    }
}

// --- Hook 16: RenderDecorationBlend (`0x0152_98E0`) ---
// Patches exact linear RGB into `colours[1]` (`+0x70/+0x74/+0x78`) of our Facepaint GPU layers
// (bypassing `0x140231120`'s HSVA-to-RGB + `0.1f` low-colour scaling) and zeroes the temporary
// `const_extra[2..3]` (`+0x34/+0x44`) payload fields before GPU dispatch.
unsafe extern "system" fn hook_render_decoration_blend(mgr: usize) {
    let orig_addr = ORIG_RENDER_DECORATION_BLEND.load(Ordering::Acquire);
    if orig_addr == 0 {
        return;
    }
    let orig: unsafe extern "system" fn(usize) = unsafe { std::mem::transmute(orig_addr) };

    if is_valid_ptr(mgr) {
        const BUCKET_OFFS: [usize; 5] = [0x30, 0x40, 0x50, 0x60, 0x70];
        for &boff in &BUCKET_OFFS {
            let job_count = unsafe { rd::<u32>(mgr + boff + 0x04) }.unwrap_or(0) as usize;
            if job_count == 0 || job_count > 512 {
                continue;
            }
            let jobs_ptr = unsafe { rd::<usize>(mgr + boff + 0x08) }.unwrap_or(0);
            if !is_valid_ptr(jobs_ptr) {
                continue;
            }
            for ji in 0..job_count {
                let job = jobs_ptr + ji * 0x110;
                if unsafe { rd::<u8>(job + 0xD8) }.unwrap_or(1) != 0 {
                    continue;
                }
                let mut layer_count = unsafe { rd::<u32>(job + 0xA4) }.unwrap_or(0) as usize;
                if layer_count == 0 {
                    layer_count = unsafe { rd::<u32>(job + 0x10) }.unwrap_or(0) as usize;
                }
                if layer_count == 0 || layer_count > 64 {
                    continue;
                }
                let layers_ptr = unsafe { rd::<usize>(job + 0xA8) }.unwrap_or(0);
                if !is_valid_ptr(layers_ptr) {
                    continue;
                }
                for li in 0..layer_count {
                    let gl = layers_ptr + li * 0x130;
                    let magic = unsafe { rd::<u32>(gl + 0x44) }.unwrap_or(0);
                    let is_alpha = match magic {
                        FACEPAINT_GPU_MAGIC_ALPHA => true,
                        FACEPAINT_GPU_MAGIC_RED => false,
                        _ => continue,
                    };
                    let lin_rgb = unsafe { rd::<u32>(gl + 0x34) }.unwrap_or(0) & 0x00FF_FFFF;
                    unsafe {
                        let p = gl as *mut u8;
                        // Clear temporary magic & RGB payload in const_extra[2..3].
                        (p.add(0x34) as *mut u32).write_unaligned(0);
                        (p.add(0x44) as *mut u32).write_unaligned(0);
                        if is_alpha {
                            // Set colours[0] (+0x60..+0x6F): BC7 ALPHA-channel (`tex.a`) tint in linear RGB.
                            (p.add(0x60) as *mut u32).write_unaligned(lin_rgb);
                            (p.add(0x64) as *mut u32).write_unaligned(lin_rgb | 0xFF00_0000);
                            (p.add(0x68) as *mut u32).write_unaligned(lin_rgb);
                            (p.add(0x6C) as *mut u32).write_unaligned(0);
                            // Disable colours[1] (+0x70..+0x7F).
                            (p.add(0x70) as *mut u32).write_unaligned(0);
                            (p.add(0x74) as *mut u32).write_unaligned(0);
                            (p.add(0x78) as *mut u32).write_unaligned(0);
                            (p.add(0x7C) as *mut u32).write_unaligned(0);
                        } else {
                            // Disable colours[0] (+0x60..+0x6F).
                            (p.add(0x60) as *mut u32).write_unaligned(0);
                            (p.add(0x64) as *mut u32).write_unaligned(0);
                            (p.add(0x68) as *mut u32).write_unaligned(0);
                            (p.add(0x6C) as *mut u32).write_unaligned(0);
                            // Set colours[1] (+0x70..+0x7F): BC4 RED-channel (`tex.r`) tint in linear RGB.
                            (p.add(0x70) as *mut u32).write_unaligned(lin_rgb);
                            (p.add(0x74) as *mut u32).write_unaligned(lin_rgb | 0xFF00_0000);
                            (p.add(0x78) as *mut u32).write_unaligned(lin_rgb);
                            (p.add(0x7C) as *mut u32).write_unaligned(0);
                        }
                        // Disable colours[2] (+0x80..+0x8F).
                        (p.add(0x80) as *mut u32).write_unaligned(0);
                        (p.add(0x84) as *mut u32).write_unaligned(0);
                        (p.add(0x88) as *mut u32).write_unaligned(0);
                        (p.add(0x8C) as *mut u32).write_unaligned(0);
                    }
                    if LOG_FACEPAINT_GPU_BUDGET
                        .try_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_sub(1))
                        .is_ok()
                    {
                        let ce1 = unsafe { rd::<u32>(gl + 0x24) }.unwrap_or(0);
                        let fl = unsafe { rd::<u32>(gl + 0x50) }.unwrap_or(0);
                        let ch = if is_alpha { 'A' } else { 'R' };
                        tracing::info!(
                            "vi_body [facepaint-gpu]: patched layer[{li}/{layer_count}] ch={ch} lin_rgb={lin_rgb:#08x} ce1={ce1:#010x} flags={fl:#010x}"
                        );
                    }
                }
            }
        }
    }

    unsafe { orig(mgr) };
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
    let is_brows = !is_armpit && (piece_cat == SLOT_BROWS || orig_cat == SLOT_BROWS);
    let is_pubic = !is_armpit
        && !is_brows
        && (piece_cat == SLOT_GENITALHAIR
            || is_pubic_hair_item(item_hash)
            || (!slot.is_male() && (piece_cat == SLOT_BODYHAIR || orig_cat == SLOT_BODYHAIR)));

    // Cache the character's live head-hair color/matmap so `"Match Head Hair"` on armpit/pubic
    // items always resolves to a real color set even if the Xbox title's default lookup returns 0!
    if !is_pubic && !is_armpit && !is_brows {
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

    let want_color = if is_brows {
        details.eyebrow_color.color_set_hash()
    } else if is_pubic {
        details.pubic_hair_color.color_set_hash()
    } else {
        details.armpit_hair_color.color_set_hash()
    };

    // For eyebrows, `MatchHead` (`want_color == 0`) leaves the Xbox title's native brow color intact.
    if is_brows && want_color == 0 {
        return;
    }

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

    let budget = if is_brows {
        &LOG_BROWS_BUDGET
    } else if is_pubic {
        &LOG_PUBIC_BUDGET
    } else {
        &LOG_ARMPIT_BUDGET
    };
    if budget
        .try_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_sub(1))
        .is_ok()
    {
        tracing::info!(
            "vi_body [bodyhair]: slot={} kind={} item={item_hash:#010x} piece_cat={piece_cat:#010x} asset={has_asset} lod={orig_cat:#010x}->{final_cat:#010x} color={orig_color:#010x}->{final_color:#010x} matmap={orig_matmap:#010x}->{final_matmap:#010x} len={orig_len:#010x}->{final_len:#010x} f11={f11} f13={f13:#x}",
            slot.display_name(),
            if is_brows {
                "brows"
            } else if is_pubic {
                "pubic"
            } else {
                "armpit"
            }
        );
    }
}

/// Identifies `CharacterSlot` directly from the `compose_var` (`[ped_comp + 0x78]`) passed to
/// `ComposeVariation` (`0x142791FA0`), verified from `0x142792E46..0x142792F57`:
/// - `+0x114`: `u32` worn item count
/// - `+0x118`: `*const Entry24` array (`0x18` stride; `+0x00` = `u32 item_hash`, `+0x08` = `u32 variant_hash`)
fn identify_slot_from_compose_var(compose_var: usize) -> Option<CharacterSlot> {
    if !is_valid_ptr(compose_var) {
        return None;
    }
    let count = unsafe { rd::<u32>(compose_var + 0x114) }?;
    let n = (count as usize).min(400);
    if n == 0 {
        return None;
    }
    let arr = unsafe { rd::<usize>(compose_var + 0x118) }?;
    if !is_valid_ptr(arr) {
        return None;
    }
    let mut fallback: Option<CharacterSlot> = None;
    for i in 0..n {
        let Some(item_hash) = (unsafe { rd::<u32>(arr + i * 0x18) }) else {
            break;
        };
        if let Some((slot, _)) = classify_body_item(item_hash) {
            if matches!(slot, CharacterSlot::Mandy | CharacterSlot::Vicky) {
                return Some(slot);
            }
            fallback = Some(slot);
        }
    }
    fallback
}

/// Resolves the `ItemDef` slot hash (`[def + 0x18]`) for `item_hash` via `RVA_ITEM_DEF_LOOKUP`.
fn item_slot_of(item_hash: u32) -> Option<u32> {
    if item_hash == 0 {
        return None;
    }
    let b = base();
    if b == 0 {
        return None;
    }
    let item_def: extern "win64" fn(u32, u32) -> usize =
        unsafe { std::mem::transmute(b + rva::RVA_ITEM_DEF_LOOKUP) };
    let def = item_def(0, item_hash);
    if !is_valid_ptr(def) {
        return None;
    }
    unsafe { rd::<u32>(def + 0x18) }
}

// --- Hook 15: ComposeVariation (`0x0279_1FA0`) ---
// Captures the active player `CharacterSlot` on thread-local before `ResolvePieceAssets` runs
// so ambient NPCs sharing generic eye/head item hashes are never affected.
unsafe extern "win64" fn hook_compose_variation(compose_var: usize) {
    let orig_addr = ORIG_COMPOSE_VARIATION.load(Ordering::Acquire);
    if orig_addr == 0 {
        return;
    }
    let orig: unsafe extern "win64" fn(usize) = unsafe { std::mem::transmute(orig_addr) };
    let slot_byte = identify_slot_from_compose_var(compose_var)
        .map(|s| slot_idx(s) as u8)
        .unwrap_or(u8::MAX);
    let prev = CURRENT_RESOLVE_SLOT.with(|c| {
        let p = c.get();
        c.set(slot_byte);
        p
    });
    unsafe { orig(compose_var) };
    CURRENT_RESOLVE_SLOT.with(|c| c.set(prev));
}

// --- Hook 16: ResolvePieceAssets (`0x0279_0680`) ---
// Sole caller of `ResolveTex` (`0x14257FF60`). Temporarily substitutes `piece_desc + 0x18` (albedo)
// and `+0x20` (normal) for `SLOT_EYES` (`EyeColor`) and `SLOT_HEADS` (`HeadEthnicity`) ONLY for
// the tracked player slot, restoring `piece_desc` immediately and retrying original hashes if needed.
unsafe extern "win64" fn hook_resolve_piece_assets(
    piece_desc: usize,
    out_resolved: usize,
    out_flex: usize,
    tbl_idx: u32,
    bodytype_tag: u32,
) -> u8 {
    let orig_addr = ORIG_RESOLVE_PIECE_ASSETS.load(Ordering::Acquire);
    if orig_addr == 0 {
        return 0;
    }
    let orig: unsafe extern "win64" fn(usize, usize, usize, u32, u32) -> u8 =
        unsafe { std::mem::transmute(orig_addr) };

    let cur_idx = CURRENT_RESOLVE_SLOT.with(|c| c.get());
    let Some(slot) = slot_from_idx(cur_idx) else {
        return unsafe { orig(piece_desc, out_resolved, out_flex, tbl_idx, bodytype_tag) };
    };
    let details = desired_details(slot);
    if matches!(details.eye_color, EyeColor::Default)
        && matches!(details.head_ethnicity, HeadEthnicity::Default)
        && details.effective_body_skin_shade().is_none()
    {
        return unsafe { orig(piece_desc, out_resolved, out_flex, tbl_idx, bodytype_tag) };
    }
    if !is_valid_ptr(piece_desc) || !is_valid_ptr(out_resolved) {
        return unsafe { orig(piece_desc, out_resolved, out_flex, tbl_idx, bodytype_tag) };
    }

    // Verified from `LookupPieceDesc` (`0x143E4AB30` at `0x143E4AB40..0x143E4ABB6`):
    // - `+0x3C`: `variant_hash` (`0x44E2_1C90` = `"Base"`)
    // - `+0x50`: `item_hash`
    // - `+0x54`: `slot_hash` (`[ItemDef + 0x18]`, e.g. `SLOT_HEADS = 0x378A_D10C`, `SLOT_EYES = 0xEA24_B45E`)
    let item_hash = unsafe { rd::<u32>(piece_desc + 0x50) }.unwrap_or(0);
    let raw_slot = unsafe { rd::<u32>(piece_desc + 0x54) }.unwrap_or(0);
    let item_slot = if raw_slot != 0 {
        Some(raw_slot)
    } else {
        item_slot_of(item_hash)
    };

    if item_slot == Some(SLOT_EYES) && !matches!(details.eye_color, EyeColor::Default) {
        let new_alb = details.eye_color.albedo_hash();
        if new_alb != 0 {
            let alb_ptr = (piece_desc + 0x18) as *mut u64;
            let orig_alb = unsafe { std::ptr::read_unaligned(alb_ptr) };
            unsafe { std::ptr::write_unaligned(alb_ptr, new_alb) };
            let ok = unsafe { orig(piece_desc, out_resolved, out_flex, tbl_idx, bodytype_tag) };
            unsafe { std::ptr::write_unaligned(alb_ptr, orig_alb) };
            if ok != 0 {
                if LOG_APPEARANCE_BUDGET
                    .try_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_sub(1))
                    .is_ok()
                {
                    let out_alb = unsafe { rd::<usize>(out_resolved + 0x10) }.unwrap_or(0);
                    tracing::info!(
                        "vi_body [appearance]: slot={} kind=eyes eye={} item={item_hash:#010x} alb={orig_alb:#018x}->{new_alb:#018x} out_alb={out_alb:#x}",
                        slot.display_name(),
                        details.eye_color.label()
                    );
                }
                return ok;
            }
            tracing::warn!(
                "vi_body [appearance]: slot={} eyes override {} ({new_alb:#018x}) returned 0 on item={item_hash:#010x}; falling back to orig {orig_alb:#018x}",
                slot.display_name(),
                details.eye_color.label()
            );
            return unsafe { orig(piece_desc, out_resolved, out_flex, tbl_idx, bodytype_tag) };
        }
    }

    if item_slot == Some(SLOT_HEADS) && !matches!(details.head_ethnicity, HeadEthnicity::Default) {
        if let Some((new_alb, new_nrm)) = details.head_ethnicity.textures(slot.is_male()) {
            let alb_ptr = (piece_desc + 0x18) as *mut u64;
            let nrm_ptr = (piece_desc + 0x20) as *mut u64;
            let orig_alb = unsafe { std::ptr::read_unaligned(alb_ptr) };
            let orig_nrm = unsafe { std::ptr::read_unaligned(nrm_ptr) };
            unsafe {
                std::ptr::write_unaligned(alb_ptr, new_alb);
                if new_nrm != 0 {
                    std::ptr::write_unaligned(nrm_ptr, new_nrm);
                }
            }
            let mut ok = unsafe { orig(piece_desc, out_resolved, out_flex, tbl_idx, bodytype_tag) };
            let mut out_nrm = unsafe { rd::<usize>(out_resolved + 0x18) }.unwrap_or(0);
            if ok != 0 && orig_nrm != 0 && out_nrm == 0 {
                // Keep original normal if override normal didn't resolve in asset table.
                unsafe { std::ptr::write_unaligned(nrm_ptr, orig_nrm) };
                ok = unsafe { orig(piece_desc, out_resolved, out_flex, tbl_idx, bodytype_tag) };
                out_nrm = unsafe { rd::<usize>(out_resolved + 0x18) }.unwrap_or(0);
            }
            unsafe {
                std::ptr::write_unaligned(alb_ptr, orig_alb);
                std::ptr::write_unaligned(nrm_ptr, orig_nrm);
            }
            if ok != 0 {
                if LOG_APPEARANCE_BUDGET
                    .try_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_sub(1))
                    .is_ok()
                {
                    let out_alb = unsafe { rd::<usize>(out_resolved + 0x10) }.unwrap_or(0);
                    tracing::info!(
                        "vi_body [appearance]: slot={} kind=head eth={} item={item_hash:#010x} alb={orig_alb:#018x}->{new_alb:#018x} nrm={orig_nrm:#018x}->{new_nrm:#018x} out=({out_alb:#x},{out_nrm:#x})",
                        slot.display_name(),
                        details.head_ethnicity.label()
                    );
                }
                return ok;
            }
            tracing::warn!(
                "vi_body [appearance]: slot={} head ethnicity {} ({new_alb:#018x}) returned 0 on item={item_hash:#010x}; falling back to orig {orig_alb:#018x}",
                slot.display_name(),
                details.head_ethnicity.label()
            );
            return unsafe { orig(piece_desc, out_resolved, out_flex, tbl_idx, bodytype_tag) };
        }
    }

    if matches!(
        item_slot,
        Some(SLOT_BODYUPPERS)
            | Some(SLOT_BODYLOWERS)
            | Some(SLOT_BODYNIPPLES)
            | Some(SLOT_FEMALE_GENITALS)
            | Some(SLOT_MALE_GENITALS)
    ) {
        if let Some(shade) = details.effective_body_skin_shade() {
            let mandy_keep_patched_light =
                slot == CharacterSlot::Mandy && shade == BodySkinShade::Light;
            let (kind, pair) = match item_slot {
                Some(SLOT_BODYUPPERS) => (
                    "body_upper",
                    if mandy_keep_patched_light {
                        // Preserve Mandy's `Mandy-Areola-Patcher` diffuse (`27d85c83d55837f1`) on Light/Caucasian.
                        None
                    } else {
                        shade.upper_albedo(slot.is_male())
                    },
                ),
                Some(SLOT_BODYNIPPLES) => (
                    "body_nipples",
                    if mandy_keep_patched_light {
                        None
                    } else {
                        shade.upper_albedo(slot.is_male())
                    },
                ),
                Some(SLOT_BODYLOWERS) => ("body_lower", shade.lower_albedo(slot.is_male())),
                Some(SLOT_FEMALE_GENITALS) => ("female_genitals", shade.lower_albedo(slot.is_male())),
                Some(SLOT_MALE_GENITALS) if slot.is_male() => (
                    "male_genitals",
                    shade.male_genitals_albedo().map(|h| (h, h)),
                ),
                _ => ("body", None),
            };
            if let Some((alias_alb, canon_alb)) = pair {
                let alb_ptr = (piece_desc + 0x18) as *mut u64;
                let orig_alb = unsafe { std::ptr::read_unaligned(alb_ptr) };
                if orig_alb != 0 {
                    // Swap ONLY the albedo texture (preserving the character's original body normal
                    // & spec/material maps, muscle definition, tattoos, and skin overlays).
                    // Try the retail wardrobe alias hash first, falling back to the canonical
                    // `ttdb_peds` hash if the runtime asset table stores the canonical key.
                    let mut chosen = alias_alb;
                    unsafe { std::ptr::write_unaligned(alb_ptr, chosen) };
                    let mut ok =
                        unsafe { orig(piece_desc, out_resolved, out_flex, tbl_idx, bodytype_tag) };
                    let mut out_alb = unsafe { rd::<usize>(out_resolved + 0x10) }.unwrap_or(0);
                    if (ok == 0 || out_alb == 0) && canon_alb != alias_alb {
                        chosen = canon_alb;
                        unsafe { std::ptr::write_unaligned(alb_ptr, chosen) };
                        ok = unsafe {
                            orig(piece_desc, out_resolved, out_flex, tbl_idx, bodytype_tag)
                        };
                        out_alb = unsafe { rd::<usize>(out_resolved + 0x10) }.unwrap_or(0);
                    }
                    unsafe { std::ptr::write_unaligned(alb_ptr, orig_alb) };
                    if ok != 0 && out_alb != 0 {
                        if LOG_APPEARANCE_BUDGET
                            .try_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_sub(1))
                            .is_ok()
                        {
                            tracing::info!(
                                "vi_body [appearance]: slot={} kind={kind} shade={} item={item_hash:#010x} alb={orig_alb:#018x}->{chosen:#018x} out_alb={out_alb:#x}",
                                slot.display_name(),
                                shade.label()
                            );
                        }
                        return ok;
                    }
                    tracing::warn!(
                        "vi_body [appearance]: slot={} {kind} shade {} ({alias_alb:#018x}/{canon_alb:#018x}) failed (ok={ok}, out_alb={out_alb:#x}) on item={item_hash:#010x}; falling back to orig {orig_alb:#018x}",
                        slot.display_name(),
                        shade.label()
                    );
                    return unsafe {
                        orig(piece_desc, out_resolved, out_flex, tbl_idx, bodytype_tag)
                    };
                }
            }
        }
    }

    unsafe { orig(piece_desc, out_resolved, out_flex, tbl_idx, bodytype_tag) }
}

/// Installs all verified Stage 2 skin-overlay, sweat, strand-hair, and head/eye asset hooks.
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
            rva::RVA_PACK_MODE5_OVERLAYS,
            rva::ENTRY_PACK_MODE5_OVERLAYS,
            hook_pack_mode5_overlays as *const () as usize,
            &ORIG_PACK_MODE5_OVERLAYS,
            "PackMode5Overlays",
        ),
        (
            rva::RVA_PACK_MODE7_OVERLAYS,
            rva::ENTRY_PACK_MODE7_OVERLAYS,
            hook_pack_mode7_overlays as *const () as usize,
            &ORIG_PACK_MODE7_OVERLAYS,
            "PackMode7Overlays",
        ),
        (
            rva::RVA_COLLECT_PED_DECORATIONS,
            rva::ENTRY_COLLECT_PED_DECORATIONS,
            hook_collect_ped_decorations as *const () as usize,
            &ORIG_COLLECT_PED_DECORATIONS,
            "CollectPedDecorations",
        ),
        (
            rva::RVA_FIND_PED_DECORATION,
            rva::ENTRY_FIND_PED_DECORATION,
            hook_find_ped_decoration as *const () as usize,
            &ORIG_FIND_PED_DECORATION,
            "FindPedDecoration",
        ),
        (
            rva::RVA_CAN_SKIP_DECO_BAKE,
            rva::ENTRY_CAN_SKIP_DECO_BAKE,
            hook_can_skip_deco_bake as *const () as usize,
            &ORIG_CAN_SKIP_DECO_BAKE,
            "CanSkipDecoBake",
        ),
        (
            rva::RVA_PED_DECO_COMPOSE,
            rva::ENTRY_PED_DECO_COMPOSE,
            hook_ped_deco_compose as *const () as usize,
            &ORIG_PED_DECO_COMPOSE,
            "PedDecoCompose",
        ),
        (
            rva::RVA_APPLY_PED_DECORATIONS,
            rva::ENTRY_APPLY_PED_DECORATIONS,
            hook_apply_ped_decorations as *const () as usize,
            &ORIG_APPLY_PED_DECORATIONS,
            "ApplyPedDecorations",
        ),
        (
            rva::RVA_GET_ITEM_TAG_HASHES,
            rva::ENTRY_GET_ITEM_TAG_HASHES,
            hook_get_item_tag_hashes as *const () as usize,
            &ORIG_GET_ITEM_TAG_HASHES,
            "GetItemTagHashes",
        ),
        (
            rva::RVA_ENQUEUE_DECO_BAKE,
            rva::ENTRY_ENQUEUE_DECO_BAKE,
            hook_enqueue_deco_bake as *const () as usize,
            &ORIG_ENQUEUE_DECO_BAKE,
            "EnqueueDecoBake",
        ),
        (
            rva::RVA_UPDATE_DECO_JOBS,
            rva::ENTRY_UPDATE_DECO_JOBS,
            hook_update_deco_jobs as *const () as usize,
            &ORIG_UPDATE_DECO_JOBS,
            "UpdateDecoJobs",
        ),
        (
            rva::RVA_RENDER_DECORATION_BLEND,
            rva::ENTRY_RENDER_DECORATION_BLEND,
            hook_render_decoration_blend as *const () as usize,
            &ORIG_RENDER_DECORATION_BLEND,
            "RenderDecorationBlend",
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
        (
            rva::RVA_COMPOSE_VARIATION,
            rva::ENTRY_COMPOSE_VARIATION,
            hook_compose_variation as *const () as usize,
            &ORIG_COMPOSE_VARIATION,
            "ComposeVariation",
        ),
        (
            rva::RVA_RESOLVE_PIECE_ASSETS,
            rva::ENTRY_RESOLVE_PIECE_ASSETS,
            hook_resolve_piece_assets as *const () as usize,
            &ORIG_RESOLVE_PIECE_ASSETS,
            "ResolvePieceAssets",
        ),
    ];

    for &(off, entry, target, slot, name) in hooks {
        match unsafe { detour::detour_or_chain(base + off, entry, &[], target, slot) } {
            Ok(mode) => tracing::info!("vi_body [details]: {name} hook placed ({mode})"),
            Err(e) => tracing::warn!("vi_body [details]: {name} hook failed: {e}"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn facepaint_deco_pool_alignment_and_bounds() {
        let base_addr = FACEPAINT_DECO_POOL.0.get() as usize;
        assert_eq!(base_addr % 16, 0, "pool base must be 16-byte aligned");
        assert!(!is_our_facepaint_dec(0));
        assert!(!is_our_facepaint_dec(base_addr.saturating_sub(16)));
        assert!(!is_our_facepaint_dec(base_addr + 8));

        for si in 0..4 {
            for ri in 0..DECO_RING_PER_SLOT {
                let slot_ptr = unsafe { &(*FACEPAINT_DECO_POOL.0.get())[si][ri] as *const _ as usize };
                assert_eq!(slot_ptr % 16, 0, "dec[{si}][{ri}] must be 16-byte aligned");
                assert!(is_our_facepaint_dec(slot_ptr));
                for li in 0..DECO_MAX_LAYERS {
                    let l_ptr = unsafe { &(*FACEPAINT_DECO_POOL.0.get())[si][ri].layers[li] as *const _ as usize };
                    assert_eq!(l_ptr % 16, 0, "layer[{si}][{ri}][{li}] must be 16-byte aligned");
                    assert!(!is_our_facepaint_dec(l_ptr));
                }
            }
        }
        let end_addr = base_addr + 4 * DECO_RING_PER_SLOT * std::mem::size_of::<FacepaintDecoSlot>();
        assert!(!is_our_facepaint_dec(end_addr));
    }

    #[test]
    fn facepaint_srgb_to_linear_conversion() {
        assert_eq!(srgb_to_linear_u8(0), 0);
        assert_eq!(srgb_to_linear_u8(255), 255);
        // Mid-sRGB 128 (~0.502) -> linear ~0.216 -> ~55
        let mid = srgb_to_linear_u8(128);
        assert!((53..=57).contains(&mid), "unexpected linear mid={mid}");
        // White [250, 250, 250] stays bright white
        let white = pack_linear_rgb([250, 250, 250]);
        assert_eq!(white & 0xFF, (white >> 8) & 0xFF);
        assert_eq!(white & 0xFF, (white >> 16) & 0xFF);
        assert!((white & 0xFF) >= 240);
        // R sits in low byte, G in byte 1, B in byte 2
        let pure_red = pack_linear_rgb([255, 0, 0]);
        assert_eq!(pure_red, 0x0000_00FF);
        let pure_green = pack_linear_rgb([0, 255, 0]);
        assert_eq!(pure_green, 0x0000_FF00);
        let pure_blue = pack_linear_rgb([0, 0, 255]);
        assert_eq!(pure_blue, 0x00FF_0000);
    }

    #[test]
    fn facepaint_enqueue_reorder_moves_to_layer0_and_forces_weight_one() {
        let fp = unsafe { &(*FACEPAINT_DECO_POOL.0.get())[2][0] as *const _ as usize };
        let mut entries = [
            DecoEntry16 { dec: 0x1000, opacity: 0.75, pad: 0 },
            DecoEntry16 { dec: 0x2000, opacity: 0.50, pad: 0 },
            DecoEntry16 { dec: fp, opacity: 0.0, pad: 0 },
            DecoEntry16 { dec: 0x3000, opacity: 1.0, pad: 0 },
        ];
        assert_eq!(reorder_bake_entries_layer0(&mut entries), Some(2));
        assert_eq!(entries[0].dec, fp);
        assert!((entries[0].opacity - 1.0).abs() < 1e-6);
        assert_eq!(entries[1].dec, 0x1000);
        assert!((entries[1].opacity - 0.75).abs() < 1e-6);
        assert_eq!(entries[2].dec, 0x2000);
        assert!((entries[2].opacity - 0.50).abs() < 1e-6);
        assert_eq!(entries[3].dec, 0x3000);
        assert!((entries[3].opacity - 1.0).abs() < 1e-6);
    }

    #[test]
    fn facepaint_styles_have_valid_uv_transforms_and_channels() {
        for style in FacepaintStyle::ALL {
            let layers = style.layers();
            if style == FacepaintStyle::Off {
                assert!(layers.is_empty());
                continue;
            }
            assert!(!layers.is_empty() && layers.len() <= DECO_MAX_LAYERS);
            for l in layers {
                assert_ne!(l.mask_hash, 0);
                let [su, sv, tu, tv] = l.uv_transform;
                assert!(su.is_finite() && su > 0.5 && su < 2.0, "{style:?}: su={su}");
                assert!(sv.is_finite() && sv > 0.5 && sv < 2.0, "{style:?}: sv={sv}");
                assert!(tu.is_finite() && tv.is_finite());
                // Face center (0.5, 0.42) must stay well inside [0.1, 0.9]
                let u_mid = su * 0.5 + tu;
                let v_mid = sv * 0.42 + tv;
                assert!((0.40..=0.60).contains(&u_mid), "{style:?}: u_mid={u_mid}");
                assert!((0.35..=0.60).contains(&v_mid), "{style:?}: v_mid={v_mid}");
            }
        }
        // Full-face styles use native `heads` UV0 BC7 Alpha masks; pattern styles use UV0->UV1 BC4 Red masks.
        assert_eq!(FacepaintStyle::FullFaceLipSafe.layers()[0].mask_channel, FacepaintMaskChannel::Alpha);
        assert_eq!(FacepaintStyle::FullFaceSmeared.layers()[0].mask_channel, FacepaintMaskChannel::Alpha);
        assert_eq!(FacepaintStyle::FullFaceMask.layers()[0].mask_channel, FacepaintMaskChannel::Alpha);
        assert_eq!(FacepaintStyle::WarPaint.layers()[0].mask_channel, FacepaintMaskChannel::Red);
        assert_ne!(FACEPAINT_GPU_MAGIC_RED, FACEPAINT_GPU_MAGIC_ALPHA);
        // Identity UV must be nudged off bit-exact 1.0 so `0x140FEADAA` always routes to GPU bake.
        let id = non_identity_facepaint_uv([1.0, 1.0, 0.0, 0.0]);
        assert_ne!(id[0], 1.0);
        assert!((id[0] - 1.0).abs() < 1e-4);
        assert_eq!(non_identity_facepaint_uv([1.15, 1.15, -0.075, -0.05]), [1.15, 1.15, -0.075, -0.05]);
    }

    #[test]
    fn deco_zone_classifier_matches_verified_pso_records() {
        // 0x0066b7d9: Left Arm (cat=BODY_UPPER, rec_uv=1, mode=4, cu=0.850, cv=0.024)
        assert_eq!(
            classify_deco_zone_fields(DECO_CAT_UPPER_VAL, 1, 4, 25.0679, 16.9363, -20.8046, 0.0967),
            Some(DecoTattooZone::LeftArm)
        );
        // Right Arm (mode=4, cu=0.25, cv=0.20 -> z00=10, z20=-2.0)
        assert_eq!(
            classify_deco_zone_fields(DECO_CAT_UPPER_VAL, 1, 4, 10.0, 10.0, -2.0, -1.5),
            Some(DecoTattooZone::RightArm)
        );
        // 0x09e26722: Hands / Fingers (cat=BODY_UPPER, rec_uv=2, mode=2)
        assert_eq!(
            classify_deco_zone_fields(DECO_CAT_UPPER_VAL, 2, 2, 3.9527, 3.9527, -1.474, -0.0832),
            Some(DecoTattooZone::Hands)
        );
        // Chest (mode=2, rec_uv=1)
        assert_eq!(
            classify_deco_zone_fields(DECO_CAT_UPPER_VAL, 1, 2, 4.0, 4.0, -0.8, -2.1),
            Some(DecoTattooZone::Chest)
        );
        // 0x00a01761: Back (cat=BODY_UPPER, rec_uv=1, mode=3)
        assert_eq!(
            classify_deco_zone_fields(DECO_CAT_UPPER_VAL, 1, 3, 2.3991, 2.0622, -1.3801, -0.8742),
            Some(DecoTattooZone::Back)
        );
        // Left & Right Leg (cat=BODY_LOWER)
        assert_eq!(
            classify_deco_zone_fields(DECO_CAT_LOWER_VAL, 1, 4, 4.0, 4.0, -2.5, -1.0),
            Some(DecoTattooZone::LeftLeg)
        );
        assert_eq!(
            classify_deco_zone_fields(DECO_CAT_LOWER_VAL, 1, 4, 4.0, 4.0, -0.5, -1.0),
            Some(DecoTattooZone::RightLeg)
        );
        // Head / Neck
        assert_eq!(
            classify_deco_zone_fields(DECO_CAT_HEADS, 1, 2, 1.0, 1.0, 0.0, 0.0),
            Some(DecoTattooZone::Head)
        );
    }

    #[test]
    fn nude_overlay_remap_and_mode5_areola_clamp() {
        // Stock and light/medium shades keep Lucia's seamless vulva overlay unchanged.
        assert_eq!(remap_nude_overlay_hash(OV_GENITAL_LUCIA_STOCK, None), OV_GENITAL_LUCIA_STOCK);
        assert_eq!(
            remap_nude_overlay_hash(OV_GENITAL_LUCIA_STOCK, Some(BodySkinShade::OliveMedium)),
            OV_GENITAL_LUCIA_STOCK
        );
        // RichBrown & DeepEbony remap light-peach vulva overlays to retail dark brown.
        assert_eq!(
            remap_nude_overlay_hash(OV_GENITAL_LUCIA_STOCK, Some(BodySkinShade::RichBrown)),
            OV_GENITAL_RICH_BROWN
        );
        assert_eq!(
            remap_nude_overlay_hash(OV_GENITAL_LUCIA_STOCK, Some(BodySkinShade::DeepEbony)),
            OV_GENITAL_DEEP_EBONY
        );
        // Areola presets are NEVER swapped in BuildSkinOverlays.
        assert_eq!(remap_nude_overlay_hash(0x961F_56BD, Some(BodySkinShade::RichBrown)), 0x961F_56BD);

        // Female `BodySkinShade::Light` must NEVER point at Mandy's patched `27d85c83d55837f1`
        // so Lucia & Vicky never get double areolas while Mandy keeps her patched skin intact.
        assert_ne!(
            BodySkinShade::Light.upper_albedo(false),
            Some((0xD707_1F8B_A24E_3738, 0x27D8_5C83_D558_37F1))
        );
        assert_eq!(
            BodySkinShade::Light.upper_albedo(false),
            Some((0xD226_1FF5_75ED_0C50, 0xD226_1FF5_75ED_0C50))
        );

        // Mandy gets native `fr1` Mode-5 areola overlay ONLY when off stock & Light/Caucasian.
        assert!(!needs_mandy_native_areola_overlay(CharacterSlot::Mandy, None));
        assert!(!needs_mandy_native_areola_overlay(CharacterSlot::Mandy, Some(BodySkinShade::Light)));
        assert!(needs_mandy_native_areola_overlay(CharacterSlot::Mandy, Some(BodySkinShade::PorcelainFair)));
        assert!(needs_mandy_native_areola_overlay(CharacterSlot::Mandy, Some(BodySkinShade::WarmGolden)));
        assert!(needs_mandy_native_areola_overlay(CharacterSlot::Mandy, Some(BodySkinShade::OliveMedium)));
        assert!(needs_mandy_native_areola_overlay(CharacterSlot::Mandy, Some(BodySkinShade::RichBrown)));
        assert!(needs_mandy_native_areola_overlay(CharacterSlot::Mandy, Some(BodySkinShade::DeepEbony)));
        assert!(!needs_mandy_native_areola_overlay(CharacterSlot::Lucia, Some(BodySkinShade::RichBrown)));
        assert!(!needs_mandy_native_areola_overlay(CharacterSlot::Vicky, Some(BodySkinShade::RichBrown)));
        assert!(!needs_mandy_native_areola_overlay(CharacterSlot::Jason, Some(BodySkinShade::RichBrown)));

        // Mandy's hardcoded light-peach collarbone overlay is suppressed ONLY on dark shades.
        assert!(!should_suppress_overlay_for_shade(OV_MANDY_UPPER_PEACH, None));
        assert!(!should_suppress_overlay_for_shade(OV_MANDY_UPPER_PEACH, Some(BodySkinShade::Light)));
        assert!(should_suppress_overlay_for_shade(OV_MANDY_UPPER_PEACH, Some(BodySkinShade::RichBrown)));
        assert!(should_suppress_overlay_for_shade(OV_MANDY_UPPER_PEACH, Some(BodySkinShade::DeepEbony)));
        assert!(!should_suppress_overlay_for_shade(OV_AREOLA_FR1_NATIVE, Some(BodySkinShade::DeepEbony)));

        // Mode 5 delta clamp leaves stock blend=0 and neutral-blend (Mandy) areolae untouched.
        assert_eq!(tune_mode5_delta_for_skin([0.025, -2.0, 0.3], [0.080, 0.0, 0.130]), None);
        assert_eq!(tune_mode5_delta_for_skin([0.157, 0.0, 0.0], [0.431, 1.0, 0.100]), None);
        // On non-zero melanin_blend tones (Olive/African), clamps -2.0 blend to 0.0 cleanly.
        assert_eq!(
            tune_mode5_delta_for_skin([0.025, -2.0, 0.3], [0.431, 1.0, 0.100]),
            Some([0.075, 0.0, 0.20])
        );
        assert_eq!(
            tune_mode5_delta_for_skin([0.132, -2.0, 0.5], [0.312, 0.486, 0.100]),
            Some([0.132, 0.0, 0.20])
        );
    }
}
