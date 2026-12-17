//! Native Hairstyle, Hair Color, Fully Customizable Makeup, Gender-Isolated Lips,
//! Eyebrows, Eyelashes, Fingernails, Toenails, and Facial Hair browser for the
//! Safehouse Wardrobe `"Body Studio"` tab (`vi_body.dll`).
//!
//! - Dynamically walks the Xbox title's live `CatalogTree` (`[base + 0x0ABB_8E50]`) across ALL Salon,
//!   Barber, Creative Styles (`0xCDD0_2A5D`), and Manicure (`0x02BC_56B7`) roots.
//! - Dynamically walks the Xbox title's live `ItemDef` Swiss hash table (`[base + 0x0AB5_66C0]`, stride
//!   `0x58`, verified from `0x143E24460..0x143E24538`) to expose every loaded independent makeup,
//!   lip, brow, lash, fingernail, and toenail layer with strict female (`0x6D15_5A1B`) vs male
//!   (`0x1C2B_2213`) gender isolation.
//! - Resolves real valid variants directly from `ItemDef + 0x0C/+0x10` (walking `+0x04` parent),
//!   fixing both 1-piece `OutfitDef`s and non-`BASE_VARIANT` pieces so every option applies cleanly
//!   on BOTH the real player ped AND the Safehouse Wardrobe preview clone ped.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::mem::size_of;
use std::sync::Mutex;

use body_core::CharacterSlot;

use crate::body_details;
use crate::rva::{self, base, is_valid_ptr, rd};
use crate::wardrobe_naked::{self, Step, WornPiece};
use crate::wardrobe_studio;

// Verified 1.0.2.1 RVAs.
const RVA_CATALOG_TREE: usize = 0x0ABB_8E50;
const RVA_ITEM_STORE_PTR: usize = 0x0AB5_66C0;
const RVA_DISABLED_ITEMS_COUNT: usize = 0x0AB5_68FC;
const RVA_DISABLED_ITEMS_PTR: usize = 0x0AB5_6900;
const RVA_ITEM_DEF: usize = 0x0006_5FB0;
const RVA_VARIANT_VALID: usize = 0x03E4_7940;
const RVA_OUTFIT_DEF: usize = 0x03E4_79A0;
const RVA_SHOP_ITEM_META: usize = 0x01B6_04C0;
// Verified from `req_add` (`0x141D8E21B..0x141D8E25D`): returns restriction tag ptr whose `+0x08`
// token must appear in `[base + 0x078A_94E0]` (count at `[base + 0x078A_94DC]`) for `req_add` to succeed.
const RVA_GET_NUDE_TOKEN: usize = 0x03E4_9960;
const RVA_ALLOWED_TOKENS_COUNT: usize = 0x078A_94DC;
const RVA_ALLOWED_TOKENS_PTR: usize = 0x078A_94E0;

const CAT_WARDROBE_LUCIA: u32 = 0xD1F7_F979;
const CAT_WARDROBE_JASON: u32 = 0x5843_69CB;
const BASE_VARIANT: u32 = 0x44E2_1C90;

// Verified the Xbox title salon/barber/makeup/manicure `CatalogNode` hashes (`catalog_shop_sp.zmt.xml`).
const NODE_HAIRSTYLE: u32 = 0x30EB_82C6;
const NODE_HAIR_COLOR: u32 = 0x692E_CC91;
const NODE_CREATIVE_STYLES: u32 = 0xCDD0_2A5D;
const NODE_MAKEUP: u32 = 0x114C_7BD5;
const NODE_MANICURE: u32 = 0x02BC_56B7;
const NODE_FACIAL_HAIR: u32 = 0x509D_E9C8;
const NODE_FACIAL_HAIR_COLOR: u32 = 0x3F76_EDD7;
const NODE_SHAVES: u32 = 0x6683_B22B;

// Verified the Xbox title Tattoo Parlor `CatalogRoot` / `CatalogNode` hashes (`shops_v1.json`).
const NODE_TATTOO_1: u32 = 0x7073_4FA0;
const NODE_TATTOO_2: u32 = 0x2587_FED1;
const TATTOO_NODES: &[u32] = &[NODE_TATTOO_1, NODE_TATTOO_2];
const TATTOO_SHOP_ROOTS: &[u32] = &[
    0x3C36_0116, // Tattoo Parlor shop type #1
    0x5552_F91C, // Tattoo Parlor shop type #2
    0x8E25_C4FF, 0x3ADC_9E6A, 0x97B9_F4A0, 0xBE8B_C243, 0xD17A_6818, 0x0843_5CAA,
    0x2033_2F9A, 0x6E29_2177, 0x7BE2_2078, 0xBF30_4384, 0xE5CC_3AC5,
    0x7532_BDDA, 0x2431_B20B, 0x028B_F220, 0x1BA2_0ABA, 0x3F69_907C, 0x7E65_D03C,
    0x8E36_096E, 0xA095_AE2D, 0xBBC4_648A, 0xC57E_9CA8, 0xF2C5_528B,
];

// Verified the Xbox title Clothing Shop & Wardrobe `CatalogRoot` hashes (`shops_v1.json`) for real
// player-wearable Earrings (`SLOT_PIERCING_COMBO = 0x1B2A_E76C`) and Wardrobe-listed Piercings.
const CLOTHING_SHOP_ROOTS: &[u32] = &[
    CAT_WARDROBE_LUCIA,
    CAT_WARDROBE_JASON,
    0x9D28_EA9C, // Clothing Shop (Lucia)
    0x39C5_D33F, // Clothing Shop (Jason)
    0x817A_7937, // Clothing Shop #5
    0x3A7D_C748, // Clothing Shop #6
    0x78A1_6518, // Clothing Shop #7
];

// Verified extra styled non-multi Female Earrings (`0x1B2A_E76C`, audited from `shops_v1.json` —
// real drawables + tint palettes: studs, extra drops, extra hoops, extra colourways; zero NPC
// `piercingsmulti` combos and zero abstract parent templates).
const EXTRA_FEMALE_EARRINGS: &[u32] = &[
    0xF2B7_3A8D, // piercingsdangle_fr1_001
    0x8BCC_6FC8, // piercingsdrop_fr1_000
    0xC15C_17A3, // piercingsdrop_fr1_001
    0xCB14_B8D5, // piercingshoop_fr1_001
    0x93E4_4DEA, // piercingshoop_fr1_007
    0x2F4F_04C1, // piercingshoop_fr1_009
    0xFF72_B62F, // piercingshoop_fr1_009 (gold)
    0x4639_19C2, // piercingsstud_fr1_002
    0xEA7C_2020, // piercingsstud_fr1_002
    0x5D17_1207, // piercingsstud_fr1_011 (gold)
];

// Verified extra styled leaf piercings with real material presets not listed in Parlor #1
// (`shops_v1.json` audit): Female Nose Hoop 003 + Nose Stud 001, Male Earrings Hoops 002 + 003,
// Male Lip Hoop 000.
const EXTRA_FEMALE_NOSE: &[u32] = &[0x1AF0_7B93, 0xCC65_BA0E];
const EXTRA_MALE_EARRINGS: &[u32] = &[0x37BD_560C, 0x64DA_1894];
const EXTRA_MALE_LIP: &[u32] = &[0xBF4F_47CE];

const TAG_DECORATIONS: u32 = 0xD9F1_087B;
const TAG_VAL_TATTOO: u32 = 0x43D7_60CB; // joaat("tattoo")

const GROOMING_NODES: &[u32] = &[
    NODE_HAIRSTYLE,
    NODE_HAIR_COLOR,
    NODE_CREATIVE_STYLES,
    NODE_MAKEUP,
    NODE_MANICURE,
    NODE_FACIAL_HAIR,
    NODE_FACIAL_HAIR_COLOR,
    NODE_SHAVES,
];

// Verified the Xbox title `ItemDef` rig/gender, exclusion & overlay tag keys (`0x143E47B90`, `0x142777BB0`, `0x14278EF48`).
const TAG_KEY_RIG: u32 = 0x3A57_A0FC;
const TAG_RIG_FEMALE: u32 = 0x6D15_5A1B;
const TAG_RIG_MALE: u32 = 0x1C2B_2213;
const TAG_KEY_EXCLUSION: u32 = 0x002F_77D9;
const EXCLUDED_FLAG_VALUES: &[u32] = &[
    0x1868_C65D,
    0x43D7_60CB,
    0x7407_7CA0,
    0xB168_17F9,
    0xC3A3_9A9F,
];

// Verified grooming, makeup, lip, brow, lash & nail slot hashes (`db_all.pkl` + `names.json`).
const SLOT_HAIR: u32 = 0x864B_03AE;
const SLOT_HAIRCOLOR: u32 = 0x83BC_550A;
const SLOT_BEARD: u32 = 0x44D2_709F;
const SLOT_BEARDCOLOR: u32 = 0x435C_1AA9;
const SLOT_MAKEUP_FACEFULL: u32 = 0xD45C_C3CE;
const SLOT_MAKEUP_LIP_FINISH: u32 = 0xA9B1_6C2E;
const SLOT_MAKEUP_LIP_LINER: u32 = 0xA755_7DF9;
const SLOT_MAKEUP_LIPSTICK: u32 = 0x9F7C_E58F;
const SLOT_MAKEUP_EYESHADOW: u32 = 0x8CBF_FD53;
const SLOT_MAKEUP_EYELINER: u32 = 0x424F_80A0;
const SLOT_MAKEUP_BLUSH: u32 = 0x8397_3CBA;
const SLOT_MAKEUP_BROWS: u32 = 0x0242_A48F;
const SLOT_BROWS: u32 = 0x7C50_AD43;
const SLOT_BROWS_COLOR: u32 = 0xBC5D_1108;
const SLOT_MAKEUP_LASHES: u32 = 0x637B_C818;
const SLOT_LASHES: u32 = 0x83A6_64E7;
const SLOT_LASHES_COLOR: u32 = 0xBB5A_1E47;
const SLOT_MAKEUP_LASHES_COLOR: u32 = 0xB451_C220;
const SLOT_FINGERNAILS: u32 = 0xB7F3_ECA1;
const SLOT_TOENAILS: u32 = 0xC946_9A2B;
const SLOT_MAKEUP_LEGACY_1: u32 = 0x53A1_EC2C;
const SLOT_MAKEUP_LEGACY_2: u32 = 0xDE33_F3D3;
const SLOT_MAKEUP_LEGACY_3: u32 = 0xAD3E_B62B;

// Verified independent native Piercing, Teeth/Grills & Jason Body Hair `ItemDef` slot hashes
// (`shops_v1.json` + `packs.rpf`).
const SLOT_PIERCING_COMBO: u32 = 0x1B2A_E76C;       // joaat("piercings"): Earrings & multi combos
const SLOT_PIERCING_EARLOBES: u32 = 0xCC22_98F7;    // Earlobe hoops/studs/multi
const SLOT_PIERCING_UPPER_EAR_L: u32 = 0x3F69_BB8E; // Upper ear (left) helix/multi
const SLOT_PIERCING_UPPER_EAR_R: u32 = 0x93D0_787E; // Upper ear (right) helix/bars/hoops
const SLOT_PIERCING_NOSE: u32 = 0xDF1E_409B;        // Nose hoops/studs/multi
const SLOT_PIERCING_LIP: u32 = 0x0F32_7CC6;         // Lip hoops/multi
const SLOT_PIERCING_BROW_L: u32 = 0xC003_799B;      // Left eyebrow bars/hoops
const SLOT_PIERCING_BROW_R: u32 = 0x5C24_26FA;      // Right eyebrow bars/hoops
const SLOT_TEETH_GRILLS: u32 = 0xB1B1_9590;         // Teeth / Grills (female & male)
const SLOT_CHEST_HAIR: u32 = 0x7751_84B7;           // joaat("chesthair") — Jason 3D chest hair
const SLOT_LEG_HAIR: u32 = 0x904B_B7CE;             // joaat("leghair") — Jason 3D leg hair
const SLOT_FULL_BODY_HAIR: u32 = 0xA228_CC57;       // joaat("bodyhair") — Jason full body hair (male-only here)
const SLOT_SKINTONE: u32 = body_details::SLOT_SKINTONE; // native unisex CSkinTone wardrobe slot (123 retail shades)
const TAG_KEY_SKIN_TONE: u32 = 0x0D6D_E047;         // ItemDef tag key -> CSkinTone hash (`27a7a4ef`)

const MAKEUP_PRESET_SLOTS: &[u32] = &[
    SLOT_MAKEUP_FACEFULL,
    SLOT_MAKEUP_LIP_FINISH,
    SLOT_MAKEUP_LIP_LINER,
    SLOT_MAKEUP_LIPSTICK,
    SLOT_MAKEUP_EYESHADOW,
    SLOT_MAKEUP_EYELINER,
    SLOT_MAKEUP_BLUSH,
    SLOT_MAKEUP_LEGACY_1,
    SLOT_MAKEUP_LEGACY_2,
    SLOT_MAKEUP_LEGACY_3,
];

/// Exact 22 male NPC lip shades (`0x9F7C_E58F`) audited from all 36,073 assemblies in `packs.rpf`.
/// Strictly isolated to Jason (Male) so Jason gets ONLY male lips and zero female lipsticks.
const MALE_LIP_ITEMS: &[u32] = &[
    0x1651_5351,
    0x1743_8C7F,
    0x248D_E582,
    0x2504_CB69,
    0x304D_BED3,
    0x4A2F_CF42,
    0x5451_D059,
    0x6316_A464,
    0x6A61_E222,
    0x714E_40D3,
    0x8729_373F,
    0x87E4_882E,
    0xABBC_FE26,
    0xBB77_9357,
    0xBB8C_2008,
    0xBE38_DAA7,
    0xCB89_F549,
    0xCD4E_C2E1,
    0xCD4F_C38F,
    0xE3AC_EF9D,
    0xED6A_773C,
    0xF4C4_C7BA,
];

/// The 11 strictly male-only lip shades excluded from Female (Lucia / Mandy / Vicky) Lips.
const MALE_ONLY_LIP_ITEMS: &[u32] = &[
    0x1743_8C7F,
    0x2504_CB69,
    0x304D_BED3,
    0x4A2F_CF42,
    0x6316_A464,
    0x6A61_E222,
    0x714E_40D3,
    0x87E4_882E,
    0xBE38_DAA7,
    0xCB89_F549,
    0xF4C4_C7BA,
];

#[repr(C)]
struct CatalogRoot {
    hash: u32,
    _pad0: u32,
    kids: *mut *mut u8,
    num_kids: u16,
    cap_kids: u16,
    _pad1: u32,
    items: *mut [u8; 0x18],
    num_items: u16,
    cap_items: u16,
    _pad2: u32,
}

const _: () = assert!(size_of::<CatalogRoot>() == 0x28);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum GroomCategory {
    Hairstyle,
    HairColor,
    SkinTone,
    MakeupPreset,
    Eyeshadow,
    Eyeliner,
    FaceMakeup,
    Blush,
    Lips,
    LipGloss,
    LipLiner,
    Eyebrows,
    EyebrowColor,
    Eyelashes,
    EyelashColor,
    Fingernails,
    Toenails,
    FacialHair,
    FacialHairColor,
    Earrings,
    PiercingsUpperEarL,
    PiercingsUpperEarR,
    PiercingsNose,
    PiercingsLip,
    PiercingsBrowL,
    PiercingsBrowR,
    TeethGrills,
    ChestHair,
    LegHair,
    FullBodyHair,
    TattooHead,
    TattooLeftArm,
    TattooRightArm,
    TattooHands,
    TattooChest,
    TattooBack,
    TattooLeftLeg,
    TattooRightLeg,
}

const TATTOO_CATEGORIES: &[GroomCategory] = &[
    GroomCategory::TattooHead,
    GroomCategory::TattooLeftArm,
    GroomCategory::TattooRightArm,
    GroomCategory::TattooHands,
    GroomCategory::TattooChest,
    GroomCategory::TattooBack,
    GroomCategory::TattooLeftLeg,
    GroomCategory::TattooRightLeg,
];

#[inline]
pub const fn is_tattoo_category(cat: GroomCategory) -> bool {
    matches!(
        cat,
        GroomCategory::TattooHead
            | GroomCategory::TattooLeftArm
            | GroomCategory::TattooRightArm
            | GroomCategory::TattooHands
            | GroomCategory::TattooChest
            | GroomCategory::TattooBack
            | GroomCategory::TattooLeftLeg
            | GroomCategory::TattooRightLeg
    )
}

#[inline]
const fn tattoo_fallback_prefix(cat: GroomCategory) -> &'static str {
    match cat {
        GroomCategory::TattooHead => "Head Tattoo",
        GroomCategory::TattooLeftArm => "Left Arm Tattoo",
        GroomCategory::TattooRightArm => "Right Arm Tattoo",
        GroomCategory::TattooHands => "Hand Tattoo",
        GroomCategory::TattooChest => "Chest Tattoo",
        GroomCategory::TattooBack => "Back Tattoo",
        GroomCategory::TattooLeftLeg => "Left Leg Tattoo",
        GroomCategory::TattooRightLeg => "Right Leg Tattoo",
        _ => "Tattoo",
    }
}

const ALL_CATEGORIES: &[GroomCategory] = &[
    GroomCategory::Hairstyle,
    GroomCategory::HairColor,
    GroomCategory::SkinTone,
    GroomCategory::MakeupPreset,
    GroomCategory::Eyeshadow,
    GroomCategory::Eyeliner,
    GroomCategory::FaceMakeup,
    GroomCategory::Blush,
    GroomCategory::Lips,
    GroomCategory::LipGloss,
    GroomCategory::LipLiner,
    GroomCategory::Eyebrows,
    GroomCategory::EyebrowColor,
    GroomCategory::Eyelashes,
    GroomCategory::EyelashColor,
    GroomCategory::Fingernails,
    GroomCategory::Toenails,
    GroomCategory::FacialHair,
    GroomCategory::FacialHairColor,
    GroomCategory::Earrings,
    GroomCategory::PiercingsUpperEarL,
    GroomCategory::PiercingsUpperEarR,
    GroomCategory::PiercingsNose,
    GroomCategory::PiercingsLip,
    GroomCategory::PiercingsBrowL,
    GroomCategory::PiercingsBrowR,
    GroomCategory::TeethGrills,
    GroomCategory::ChestHair,
    GroomCategory::LegHair,
    GroomCategory::FullBodyHair,
    GroomCategory::TattooHead,
    GroomCategory::TattooLeftArm,
    GroomCategory::TattooRightArm,
    GroomCategory::TattooHands,
    GroomCategory::TattooChest,
    GroomCategory::TattooBack,
    GroomCategory::TattooLeftLeg,
    GroomCategory::TattooRightLeg,
];

#[derive(Clone, Debug)]
struct StyleOption {
    label: String,
    /// `0` means "None / Remove" (valid for optional makeup, lips, brows, lashes, nails, facial hair).
    item: u32,
    variant: u32,
    /// Resolved leaf `(item, variant, slot)` pieces applied atomically.
    leaf_pieces: Vec<(u32, u32, u32)>,
}

#[derive(Default)]
struct GenderCatalog {
    lists: HashMap<GroomCategory, Vec<StyleOption>>,
}

impl GenderCatalog {
    fn list(&self, cat: GroomCategory) -> &[StyleOption] {
        self.lists.get(&cat).map(|v| v.as_slice()).unwrap_or(&[])
    }
    fn list_mut(&mut self, cat: GroomCategory) -> &mut Vec<StyleOption> {
        self.lists.entry(cat).or_default()
    }
}

#[derive(Clone, Debug)]
enum PendingGroomApply {
    SetOption {
        cat: GroomCategory,
        run_after_ms: u64,
    },
    RestoreCategory {
        cat: GroomCategory,
        run_after_ms: u64,
    },
    ApplySnapshot {
        pieces: Vec<(u32, u32, u32)>,
        face_only: bool,
        run_after_ms: u64,
    },
}

struct HairMakeupState {
    cached_sig: u64,
    had_text_ctx: bool,
    female: GenderCatalog,
    male: GenderCatalog,
    active_is_male: bool,
    indices: HashMap<GroomCategory, usize>,
    prepends: HashMap<GroomCategory, StyleOption>,
    /// Snapshot of grooming pieces worn when entering Body Studio (for single-row Reset).
    initial_worn: Vec<WornPiece>,
    /// Last submitted `(item_hashes, applied_at_ms)` per category so rapid scrolling removes
    /// in-flight async pieces cleanly and flags any piece that failed to commit.
    last_applied: HashMap<GroomCategory, (Vec<u32>, u64)>,
    /// Dynamically discovered `ItemDef` slot hashes and leaf item hashes per anatomical tattoo zone.
    /// Tracking per-zone leaf item hashes guarantees mix-and-match isolation even across shared
    /// boundary slots (e.g. `0xB249C93B` Left/Right Arm or `0x12926679` Head/Chest).
    tattoo_zone_slots: HashMap<GroomCategory, Vec<u32>>,
    tattoo_zone_items: HashMap<GroomCategory, HashSet<u32>>,
    pending: Option<PendingGroomApply>,
    retries: u8,
}

static STATE: Mutex<Option<HairMakeupState>> = Mutex::new(None);

fn with_state<R>(f: impl FnOnce(&mut HairMakeupState) -> R) -> R {
    let mut g = STATE.lock().unwrap_or_else(|e| e.into_inner());
    let st = g.get_or_insert_with(|| HairMakeupState {
        cached_sig: 0,
        had_text_ctx: false,
        female: GenderCatalog::default(),
        male: GenderCatalog::default(),
        active_is_male: false,
        indices: HashMap::new(),
        prepends: HashMap::new(),
        initial_worn: Vec::new(),
        last_applied: HashMap::new(),
        tattoo_zone_slots: HashMap::new(),
        tattoo_zone_items: HashMap::new(),
        pending: None,
        retries: 0,
    });
    f(st)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SalonGender {
    Female,
    Male,
    Unisex,
}

fn item_def_ptr(item: u32) -> Option<usize> {
    let b = base();
    if b == 0 || item == 0 {
        return None;
    }
    let f: extern "win64" fn(u8, u32) -> usize = unsafe { std::mem::transmute(b + RVA_ITEM_DEF) };
    let def = f(0, item);
    if is_valid_ptr(def) { Some(def) } else { None }
}

fn item_def_slot(item: u32) -> Option<u32> {
    let def = item_def_ptr(item)?;
    unsafe { rd::<u32>(def + 0x18) }
}

fn variant_valid(item: u32, variant: u32) -> bool {
    let b = base();
    if b == 0 || item == 0 || variant == 0 {
        return false;
    }
    let f: extern "win64" fn(u8, u32, u32) -> u8 =
        unsafe { std::mem::transmute(b + RVA_VARIANT_VALID) };
    f(0, item, variant) != 0
}

/// Reads all valid variant hashes directly from `ItemDef + 0x0C/+0x10` (stride `0xB8`), walking
/// `ItemDef + 0x04` (`parent_item`) up to depth 5 exactly like `RVA_VARIANT_VALID` (`0x143E47940`).
fn item_def_variants(mut item: u32) -> Vec<u32> {
    let mut out = Vec::new();
    for _ in 0..6 {
        let Some(def) = item_def_ptr(item) else {
            break;
        };
        let count = unsafe { rd::<i32>(def + 0x0C) }.unwrap_or(0);
        let ptr = unsafe { rd::<usize>(def + 0x10) }.unwrap_or(0);
        if count > 0 && is_valid_ptr(ptr) {
            for i in 0..(count as usize).min(64) {
                if let Some(vh) = unsafe { rd::<u32>(ptr + i * 0xB8) } {
                    if vh != 0 && !out.contains(&vh) {
                        out.push(vh);
                    }
                }
            }
            if !out.is_empty() {
                break;
            }
        }
        let parent = unsafe { rd::<u32>(def + 0x04) }.unwrap_or(0);
        if parent == 0 || parent == item {
            break;
        }
        item = parent;
    }
    out
}

/// Resolves a guaranteed-valid variant hash for `item`, NEVER falling back to garbage shop tags.
fn resolve_valid_variant(item: u32, preferred: u32) -> Option<u32> {
    if preferred != 0 && variant_valid(item, preferred) {
        return Some(preferred);
    }
    if variant_valid(item, BASE_VARIANT) {
        return Some(BASE_VARIANT);
    }
    item_def_variants(item).into_iter().next()
}

/// Reads the rig/gender flags `(has_female, has_male)` from `ItemDef + 0x30/+0x38` (sorted
/// `0x18`-byte tag entries, walking `+0x04` parent up to depth 5, verified at `0x143E46150`).
fn item_def_rig_flags(mut item: u32) -> (bool, bool) {
    for _ in 0..6 {
        let Some(def) = item_def_ptr(item) else {
            break;
        };
        let tag_count = unsafe { rd::<u16>(def + 0x38) }.unwrap_or(0) as usize;
        let tags_ptr = unsafe { rd::<usize>(def + 0x30) }.unwrap_or(0);
        if tag_count > 0 && tag_count <= 256 && is_valid_ptr(tags_ptr) {
            for i in 0..tag_count {
                let entry = tags_ptr + i * 0x18;
                let key = unsafe { rd::<u32>(entry) }.unwrap_or(0);
                if key == TAG_KEY_RIG {
                    let val_count = unsafe { rd::<u32>(entry + 0x0C) }.unwrap_or(0) as usize;
                    let vals_ptr = unsafe { rd::<usize>(entry + 0x10) }.unwrap_or(0);
                    if val_count > 0 && val_count <= 64 && is_valid_ptr(vals_ptr) {
                        let mut has_f = false;
                        let mut has_m = false;
                        for j in 0..val_count {
                            if let Some(v) = unsafe { rd::<u32>(vals_ptr + j * 4) } {
                                if v == TAG_RIG_FEMALE {
                                    has_f = true;
                                } else if v == TAG_RIG_MALE {
                                    has_m = true;
                                }
                            }
                        }
                        if has_f || has_m {
                            return (has_f, has_m);
                        }
                    }
                }
            }
        }
        let parent = unsafe { rd::<u32>(def + 0x04) }.unwrap_or(0);
        if parent == 0 || parent == item {
            break;
        }
        item = parent;
    }
    (false, false)
}

/// Reads the first non-zero `drawable_guid` from `ItemDef + 0x0C/+0x10` (stride `0xB8`,
/// `+0x08` = `u64 drawable_guid`, verified at `0x143E4AC3E`), walking `+0x04` parent up to depth 5.
fn item_def_drawable_guid(mut item: u32) -> u64 {
    for _ in 0..6 {
        let Some(def) = item_def_ptr(item) else {
            break;
        };
        let vc = unsafe { rd::<u16>(def + 0x0C) }.unwrap_or(0) as usize;
        let vp = unsafe { rd::<usize>(def + 0x10) }.unwrap_or(0);
        if vc > 0 && vc <= 64 && is_valid_ptr(vp) {
            for i in 0..vc {
                if let Some(dg) = unsafe { rd::<u64>(vp + i * 0xB8 + 0x08) } {
                    if dg != 0 {
                        return dg;
                    }
                }
            }
        }
        let parent = unsafe { rd::<u32>(def + 0x04) }.unwrap_or(0);
        if parent == 0 || parent == item {
            break;
        }
        item = parent;
    }
    0
}

/// Reads the first `TAG_KEY_SKIN_TONE` (`0x0D6D_E047`) `CSkinTone` hash from `ItemDef + 0x30/+0x38`
/// (walking `+0x04` parent up to depth 5).
fn item_def_skin_tone_hash(mut item: u32) -> Option<u32> {
    for _ in 0..6 {
        let def = item_def_ptr(item)?;
        let tag_count = unsafe { rd::<u16>(def + 0x38) }.unwrap_or(0) as usize;
        let tags_ptr = unsafe { rd::<usize>(def + 0x30) }.unwrap_or(0);
        if tag_count > 0 && tag_count <= 256 && is_valid_ptr(tags_ptr) {
            for i in 0..tag_count {
                let entry = tags_ptr + i * 0x18;
                let key = unsafe { rd::<u32>(entry) }.unwrap_or(0);
                if key == TAG_KEY_SKIN_TONE {
                    let val_count = unsafe { rd::<u32>(entry + 0x0C) }.unwrap_or(0) as usize;
                    let vals_ptr = unsafe { rd::<usize>(entry + 0x10) }.unwrap_or(0);
                    if val_count > 0 && val_count <= 64 && is_valid_ptr(vals_ptr) {
                        if let Some(v) = unsafe { rd::<u32>(vals_ptr) } {
                            if v != 0 {
                                return Some(v);
                            }
                        }
                    }
                }
            }
        }
        let parent = unsafe { rd::<u32>(def + 0x04) }.unwrap_or(0);
        if parent == 0 || parent == item {
            break;
        }
        item = parent;
    }
    None
}

/// Human-readable label for a native `CSkinTone` `[melanin, melanin_blend, hemoglobin]` triple
/// sorted from lightest porcelain (`mel 0.000`) to deepest rich ebony (`mel 0.442`).
fn classify_skin_tone_label(chromo: [f32; 3], idx_num: usize) -> String {
    let [mel, blend, hemo] = chromo;
    let tier = if mel < 0.045 {
        "Porcelain Fair"
    } else if mel < 0.100 {
        "Fair"
    } else if mel < 0.160 {
        "Light"
    } else if mel < 0.220 {
        "Medium"
    } else if mel < 0.285 {
        "Tan"
    } else if mel < 0.345 {
        "Bronze"
    } else if mel < 0.405 {
        "Brown"
    } else {
        "Deep Ebony"
    };
    let undertone = if hemo >= 0.17 {
        "Rosy"
    } else if blend >= 0.65 {
        if mel >= 0.34 { "Rich" } else { "Cool" }
    } else if blend >= 0.30 && hemo < 0.11 {
        "Olive"
    } else if blend < 0.20 && mel >= 0.16 && mel < 0.34 {
        "Golden"
    } else {
        "Warm"
    };
    format!("{tier} {undertone} #{idx_num}")
}

/// Reads the Xbox title's global disabled-item table (`[base + 0x0AB5_68FC]` count, `[base + 0x0AB5_6900]`
/// `u32` array, verified from `0x142777BD2..0x142777C02` inside `IsItemCompatible`).
fn load_disabled_items() -> HashSet<u32> {
    let mut set = HashSet::new();
    let b = base();
    if b == 0 {
        return set;
    }
    let count = unsafe { rd::<u32>(b + RVA_DISABLED_ITEMS_COUNT) }.unwrap_or(0) as usize;
    let ptr = unsafe { rd::<usize>(b + RVA_DISABLED_ITEMS_PTR) }.unwrap_or(0);
    if count == 0 || count > 65536 || !is_valid_ptr(ptr) {
        return set;
    }
    for i in 0..count {
        if let Some(id) = unsafe { rd::<u32>(ptr + i * 4) } {
            if id != 0 {
                set.insert(id);
            }
        }
    }
    set
}

fn collect_tag_table_values(tags_ptr: usize, tag_count: usize, key: u32, out: &mut Vec<u32>) {
    if tag_count == 0 || tag_count > 256 || !is_valid_ptr(tags_ptr) {
        return;
    }
    for i in 0..tag_count {
        let entry = tags_ptr + i * 0x18;
        if unsafe { rd::<u32>(entry) }.unwrap_or(0) == key {
            let vc = unsafe { rd::<u32>(entry + 0x0C) }.unwrap_or(0) as usize;
            let vp = unsafe { rd::<usize>(entry + 0x10) }.unwrap_or(0);
            if vc > 0 && vc <= 64 && is_valid_ptr(vp) {
                for j in 0..vc {
                    if let Some(v) = unsafe { rd::<u32>(vp + j * 4) } {
                        if !out.contains(&v) {
                            out.push(v);
                        }
                    }
                }
            }
        }
    }
}

/// Collects all tag values for `key` on `item` (walking `+0x04` parent chain AND matching `variant`
/// tags at `variant + 0xA8/+0xB0`, matching `0x142777C3F..0x142777D65` safely via `rd::<T>`).
fn item_tag_values(mut item: u32, variant: u32, key: u32) -> Vec<u32> {
    let mut out = Vec::new();
    for _ in 0..6 {
        let Some(def) = item_def_ptr(item) else {
            break;
        };
        let tc = unsafe { rd::<u16>(def + 0x38) }.unwrap_or(0) as usize;
        let tp = unsafe { rd::<usize>(def + 0x30) }.unwrap_or(0);
        collect_tag_table_values(tp, tc, key, &mut out);

        // Also check matching variant's tag table (`variant + 0xA8/+0xB0`, stride `0xB8`).
        if variant != 0 {
            let vcount = unsafe { rd::<i32>(def + 0x0C) }.unwrap_or(0);
            let vptr = unsafe { rd::<usize>(def + 0x10) }.unwrap_or(0);
            if vcount > 0 && is_valid_ptr(vptr) {
                for vi in 0..(vcount as usize).min(64) {
                    let vent = vptr + vi * 0xB8;
                    if unsafe { rd::<u32>(vent) }.unwrap_or(0) == variant {
                        let vtc = unsafe { rd::<u16>(vent + 0xB0) }.unwrap_or(0) as usize;
                        let vtp = unsafe { rd::<usize>(vent + 0xA8) }.unwrap_or(0);
                        collect_tag_table_values(vtp, vtc, key, &mut out);
                        break;
                    }
                }
            }
        }

        let parent = unsafe { rd::<u32>(def + 0x04) }.unwrap_or(0);
        if parent == 0 || parent == item {
            break;
        }
        item = parent;
    }
    out
}

/// Safe Rust equivalent of the Xbox title's `0x142777BB0` (`IsItemCompatible`) + `req_add` restriction
/// check (`0x141D8E21B..0x141D8E25D`): rejects items in `[base + 0x0AB5_68FC]`/`0x0AB5_6900`,
/// tagged with `0x002F_77D9` exclusion flags, or carrying a restriction token from `0x03E4_9960`
/// that is absent from `[base + 0x078A_94E0]`.
fn is_req_add_allowed(item: u32, variant: u32) -> bool {
    let b = base();
    if b == 0 || item == 0 || variant == 0 {
        return false;
    }
    let get_tok: extern "win64" fn(u32, u32, u8) -> usize =
        unsafe { std::mem::transmute(b + RVA_GET_NUDE_TOKEN) };
    let tag_ptr = get_tok(item, variant, 0);
    if !is_valid_ptr(tag_ptr) {
        return true;
    }
    // Verified from `req_add` disassembly (`0x141D8E22E..0x141D8E25D`): token is a 64-bit `u64`
    // at `[tag_ptr + 8]` compared against an 8-byte-stride `u64` array at `[base + 0x078A_94E0]`.
    let need_tok = unsafe { rd::<u64>(tag_ptr + 8) }.unwrap_or(0);
    if need_tok == 0 {
        return false;
    }
    let count = unsafe { rd::<u32>(b + RVA_ALLOWED_TOKENS_COUNT) }.unwrap_or(0) as usize;
    let ptr = unsafe { rd::<usize>(b + RVA_ALLOWED_TOKENS_PTR) }.unwrap_or(0);
    if count == 0 || count > 4096 || !is_valid_ptr(ptr) {
        return false;
    }
    for i in 0..count {
        if unsafe { rd::<u64>(ptr + i * 8) } == Some(need_tok) {
            return true;
        }
    }
    false
}

fn item_is_excluded(item: u32, variant: u32, disabled: &HashSet<u32>) -> bool {
    if disabled.contains(&item) {
        return true;
    }
    let flags = item_tag_values(item, variant, TAG_KEY_EXCLUSION);
    if flags.iter().any(|v| EXCLUDED_FLAG_VALUES.contains(v)) {
        return true;
    }
    !is_req_add_allowed(item, variant)
}

/// Tattoo-aware exclusion check: rejects disabled items, restriction-locked items, and non-tattoo
/// exclusion flags, while ALLOWING `TAG_VAL_TATTOO` (`0x43D7_60CB = joaat("tattoo")`).
fn item_is_excluded_tattoo(item: u32, variant: u32, disabled: &HashSet<u32>) -> bool {
    if disabled.contains(&item) {
        return true;
    }
    let flags = item_tag_values(item, variant, TAG_KEY_EXCLUSION);
    if flags
        .iter()
        .any(|&v| v != TAG_VAL_TATTOO && EXCLUDED_FLAG_VALUES.contains(&v))
    {
        return true;
    }
    !is_req_add_allowed(item, variant)
}

/// Classifies a tattoo `ItemDef` (or multi-piece tattoo) into one of the Xbox title's 8 anatomical zones
/// (`TattooHead`, `TattooLeftArm`, `TattooRightArm`, `TattooHands`, `TattooChest`, `TattooBack`,
/// `TattooLeftLeg`, `TattooRightLeg`) by inspecting its `0xD9F1_087B` (`decorationpresets`) tag
/// directly against the Xbox title's live `CPedDecoration` store (`body_details::lookup_retail_deco_zone`).
fn classify_tattoo_zone(leaves: &[(u32, u32, u32)]) -> Option<GroomCategory> {
    use body_details::DecoTattooZone;
    let mut head_hit = false;
    for &(it, var, _) in leaves {
        for dh in item_tag_values(it, var, TAG_DECORATIONS) {
            match body_details::lookup_retail_deco_zone(dh) {
                Some(DecoTattooZone::LeftArm) => return Some(GroomCategory::TattooLeftArm),
                Some(DecoTattooZone::RightArm) => return Some(GroomCategory::TattooRightArm),
                Some(DecoTattooZone::Hands) => return Some(GroomCategory::TattooHands),
                Some(DecoTattooZone::Chest) => return Some(GroomCategory::TattooChest),
                Some(DecoTattooZone::Back) => return Some(GroomCategory::TattooBack),
                Some(DecoTattooZone::LeftLeg) => return Some(GroomCategory::TattooLeftLeg),
                Some(DecoTattooZone::RightLeg) => return Some(GroomCategory::TattooRightLeg),
                Some(DecoTattooZone::Head) => head_hit = true,
                None => {}
            }
        }
    }
    if head_hit {
        Some(GroomCategory::TattooHead)
    } else {
        None
    }
}

fn find_tattoo_nodes(node_ptr: usize, depth: usize, out: &mut Vec<(u32, usize)>) {
    if !is_valid_ptr(node_ptr) || depth > 5 {
        return;
    }
    let Some(h) = (unsafe { rd::<u32>(node_ptr) }) else { return };
    if (h & 0xFFFF_F000) == 0xBEBE_9000 || h == 0xBEBE_3000 {
        return;
    }
    if TATTOO_NODES.contains(&h) {
        out.push((h, node_ptr));
        return;
    }
    let kids_ptr = unsafe { rd::<usize>(node_ptr + 0x18) }.unwrap_or(0);
    let num_kids = unsafe { rd::<u16>(node_ptr + 0x20) }.unwrap_or(0) as usize;
    if is_valid_ptr(kids_ptr) {
        for i in 0..num_kids.min(64) {
            if let Some(child) = unsafe { rd::<usize>(kids_ptr + i * 8) } {
                find_tattoo_nodes(child, depth + 1, out);
            }
        }
    }
}

fn outfit_children_rec(outfit_hash: u32, depth: usize, out: &mut Vec<(u32, u32, u32)>) {
    if depth > 4 || outfit_hash == 0 {
        return;
    }
    let b = base();
    if b == 0 {
        return;
    }
    let f: extern "win64" fn(u8, u32) -> usize = unsafe { std::mem::transmute(b + RVA_OUTFIT_DEF) };
    let def = f(0, outfit_hash);
    if !is_valid_ptr(def) {
        return;
    }
    let count = unsafe { rd::<u32>(def + 0x3C) }.unwrap_or(0).min(64) as usize;
    let ptr = unsafe { rd::<usize>(def + 0x40) }.unwrap_or(0);
    if count == 0 || !is_valid_ptr(ptr) {
        return;
    }
    for i in 0..count {
        if let Some([item, var]) = unsafe { rd::<[u32; 2]>(ptr + i * 8) } {
            if let Some(sl) = item_def_slot(item) {
                if let Some(v) = resolve_valid_variant(item, var) {
                    out.push((item, v, sl));
                }
            } else {
                outfit_children_rec(item, depth + 1, out);
            }
        }
    }
}

fn outfit_children(outfit_hash: u32) -> Option<Vec<(u32, u32, u32)>> {
    let mut out = Vec::new();
    outfit_children_rec(outfit_hash, 0, &mut out);
    if out.is_empty() { None } else { Some(out) }
}

/// Resolves an `ItemRef`'s `[u32; 6]` words into `(item_or_outfit, variant, leaf_pieces)`.
fn resolve_item_ref(w: &[u32; 6]) -> Option<(u32, u32, Vec<(u32, u32, u32)>)> {
    let pairs = [(w[0], w[1]), (w[1], w[2]), (w[1], w[0]), (w[2], w[3])];
    for (cand_item, cand_var) in pairs {
        if cand_item == 0 {
            continue;
        }
        if let Some(sl) = item_def_slot(cand_item) {
            if let Some(v) = resolve_valid_variant(cand_item, cand_var) {
                return Some((cand_item, v, vec![(cand_item, v, sl)]));
            }
        }
        if let Some(children) = outfit_children(cand_item) {
            let (_first_it, first_var, _) = children[0];
            let key_var = if children.len() == 1 { first_var } else { BASE_VARIANT };
            return Some((cand_item, key_var, children));
        }
    }
    None
}

fn sanitize_scaleform_label(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut in_angle = false;
    let mut in_tilde = false;
    for ch in raw.chars() {
        if ch == '<' {
            in_angle = true;
            continue;
        }
        if ch == '>' {
            in_angle = false;
            continue;
        }
        if ch == '~' {
            in_tilde = !in_tilde;
            continue;
        }
        if !in_angle && !in_tilde && !ch.is_control() {
            out.push(ch);
        }
    }
    let trimmed = out.split_whitespace().collect::<Vec<_>>().join(" ");
    if trimmed.chars().count() > 32 {
        let mut s: String = trimmed.chars().take(31).collect();
        s.push('.');
        s
    } else {
        trimmed
    }
}

fn lookup_shop_meta_label(key: u32) -> Option<String> {
    let b = base();
    if b == 0 || key == 0 {
        return None;
    }
    let f: extern "win64" fn(u32) -> usize =
        unsafe { std::mem::transmute(b + RVA_SHOP_ITEM_META) };
    let meta = f(key);
    if !is_valid_ptr(meta) {
        return None;
    }
    for off in (0usize..0x40).step_by(4) {
        if let Some(h) = unsafe { rd::<u32>(meta + off) } {
            if h < 0x1000 {
                continue;
            }
            if let Some(s) = wardrobe_studio::lookup_game_text(h) {
                let clean = sanitize_scaleform_label(&s);
                if !clean.is_empty() && clean.len() <= 32 {
                    return Some(clean);
                }
            }
        }
    }
    None
}

fn resolve_item_label(w: &[u32; 6], subcat_label: Option<&str>, fallback_prefix: &str, idx: usize) -> String {
    for &key in &[w[0], w[1]] {
        if let Some(s) = lookup_shop_meta_label(key) {
            return s;
        }
    }
    for &h in &[w[0], w[1], w[2], w[3]] {
        if let Some(s) = wardrobe_studio::lookup_game_text(h) {
            let clean = sanitize_scaleform_label(&s);
            if !clean.is_empty() {
                return clean;
            }
        }
    }
    if let Some(sub) = subcat_label {
        format!("{sub} #{idx}")
    } else {
        format!("{fallback_prefix} #{idx}")
    }
}

fn resolve_id_label(item: u32, fallback_prefix: &str, idx: usize) -> String {
    if let Some(s) = lookup_shop_meta_label(item) {
        return s;
    }
    if let Some(s) = wardrobe_studio::lookup_game_text(item) {
        let clean = sanitize_scaleform_label(&s);
        if !clean.is_empty() {
            return clean;
        }
    }
    if let Some(s) = piercing_style_label(item) {
        return s.to_string();
    }
    format!("{fallback_prefix} #{idx}")
}

fn find_grooming_nodes(node_ptr: usize, depth: usize, out: &mut Vec<(u32, usize)>) {
    if !is_valid_ptr(node_ptr) || depth > 5 {
        return;
    }
    let Some(h) = (unsafe { rd::<u32>(node_ptr) }) else { return };
    if (h & 0xFFFF_F000) == 0xBEBE_9000 || h == 0xBEBE_3000 {
        return;
    }
    if GROOMING_NODES.contains(&h) {
        out.push((h, node_ptr));
        return;
    }
    let kids_ptr = unsafe { rd::<usize>(node_ptr + 0x18) }.unwrap_or(0);
    let num_kids = unsafe { rd::<u16>(node_ptr + 0x20) }.unwrap_or(0) as usize;
    if is_valid_ptr(kids_ptr) {
        for i in 0..num_kids.min(64) {
            if let Some(child) = unsafe { rd::<usize>(kids_ptr + i * 8) } {
                find_grooming_nodes(child, depth + 1, out);
            }
        }
    }
}

fn collect_refs(node_ptr: usize, depth: usize, sub_hash: u32, out: &mut Vec<(u32, [u32; 6])>) {
    if !is_valid_ptr(node_ptr) || depth > 6 {
        return;
    }
    if let Some(h) = unsafe { rd::<u32>(node_ptr) } {
        if (h & 0xFFFF_F000) == 0xBEBE_9000 || h == 0xBEBE_3000 {
            return;
        }
    }
    let items_ptr = unsafe { rd::<usize>(node_ptr + 0x28) }.unwrap_or(0);
    let num_items = unsafe { rd::<u16>(node_ptr + 0x30) }.unwrap_or(0) as usize;
    if is_valid_ptr(items_ptr) && num_items > 0 {
        for i in 0..num_items.min(2048) {
            if let Some(raw) = unsafe { rd::<[u32; 6]>(items_ptr + i * 0x18) } {
                out.push((sub_hash, raw));
            }
        }
    }
    let kids_ptr = unsafe { rd::<usize>(node_ptr + 0x18) }.unwrap_or(0);
    let num_kids = unsafe { rd::<u16>(node_ptr + 0x20) }.unwrap_or(0) as usize;
    if is_valid_ptr(kids_ptr) && num_kids > 0 {
        for i in 0..num_kids.min(64) {
            if let Some(child) = unsafe { rd::<usize>(kids_ptr + i * 8) } {
                let ch = unsafe { rd::<u32>(child) }.unwrap_or(sub_hash);
                collect_refs(child, depth + 1, ch, out);
            }
        }
    }
}

/// Descriptive style name fallback for verified Earrings & Piercings when the Xbox title's text table
/// does not have a localized name for an item hash (audited directly from `shops_v1.json`).
fn piercing_style_label(item: u32) -> Option<&'static str> {
    Some(match item {
        // Female Clothing Shop Earrings (`0x1B2A_E76C`)
        0x4F4A_1246 => "Hoop A",
        0x6692_140D => "Hoop B",
        0x70C2_D513 => "Hoop C",
        0xCB14_B8D5 => "Hoop D",
        0x199D_5509 => "Large Hoop A",
        0x6851_E279 => "Large Hoop B",
        0x02D1_35CB => "Double Hoop A",
        0xCD71_CB0D => "Double Hoop B",
        0x93E4_4DEA => "Double Hoop C",
        0x2F4F_04C1 => "Thick Hoop A",
        0xFF72_B62F => "Thick Hoop B",
        0x1D51_92CC => "Drop A",
        0x8BCC_6FC8 => "Drop B",
        0xC15C_17A3 => "Drop C",
        0x1016_725B => "Long Drop A",
        0x2B39_3269 => "Long Drop B",
        0x206E_A7CB => "Dangle A",
        0x8553_65A0 => "Dangle B",
        0xF2B7_3A8D => "Dangle C",
        0x4639_19C2 => "Stud A",
        0xEA7C_2020 => "Stud B",
        0x5D17_1207 => "Gold Stud",
        // Female Parlor Earrings (`0xCC22_98F7`)
        0x5A71_FA8B => "Parlor Hoop",
        0x8FD3_FCC7 => "Multi Ear A",
        0xC972_3BD6 => "Multi Ear B",
        0x4936_04D5 => "Multi Ear C",
        0xD83C_8DE7 => "Multi Ear D",
        0x5FFF_B2A2 => "Multi Ear E",
        0x0DCF_C490 => "Multi Ear F",
        // Male Earrings (`0xCC22_98F7`)
        0xC6AA_C15F => "Hoop A",
        0x1106_EF81 => "Hoop B",
        0x37BD_560C => "Hoop C",
        0x64DA_1894 => "Hoop D",
        0x1C69_E1D1 => "Stud A",
        0x0DFB_4885 => "Stud B",
        // Nose Piercings (`0xDF1E_409B`)
        0xB31E_F9E1 => "Nose Hoop A",
        0x514D_4B1A => "Nose Hoop B",
        0x1AF0_7B93 => "Nose Hoop C",
        0xD3AE_FC5E => "Nose Hoop D",
        0x0E31_CC9F => "Nose Multi A",
        0xF7EB_8CB6 => "Nose Multi B",
        0xCC65_BA0E => "Nose Stud",
        0x01C2_6B79 => "Nose Hoop",
        0x76B9_075C => "Nose Multi",
        0x2BED_3F5A => "Nose Stud",
        // Lip Piercings (`0x0F32_7CC6`)
        0x1A6C_4856 => "Lip Hoop",
        0x81A6_3180 => "Lip Multi A",
        0xC92F_F404 => "Lip Multi B",
        0xBF4F_47CE => "Lip Hoop",
        // Eyebrow Piercings (`0xC003_799B` / `0x5C24_26FA`)
        0xF710_E223 | 0x906A_3109 | 0x1A21_2810 | 0x1CFB_2342 => "Brow Bar",
        0x1F6E_891F | 0xDBF3_62AB => "Brow Hoop",
        // Upper Ear / Helix (`0x3F69_BB8E` / `0x93D0_787E`)
        0x3F90_0803 => "Helix Multi A",
        0x51B4_0FB6 => "Helix Multi B",
        0xCB61_5D5F => "Helix Multi C",
        0x6954_65D5 => "Helix Stud A",
        0xEB67_89E5 => "Helix Stud B",
        0xF10F_3F43 => "Helix Hoop",
        0x8875_E24C => "Helix Multi A",
        0x2FED_94F6 => "Helix Multi B",
        0xD9A9_9157 | 0x86C2_D59B => "Helix Stud",
        0xC057_2A5D => "Helix Bar",
        _ => return None,
    })
}

/// Maps a native piercing / earring / teeth-grill `ItemDef` slot hash to its `(GroomCategory, fallback_prefix)`.
#[inline]
fn piercing_or_grill_category(slot: u32) -> Option<(GroomCategory, &'static str)> {
    match slot {
        SLOT_PIERCING_COMBO | SLOT_PIERCING_EARLOBES => Some((GroomCategory::Earrings, "Earring")),
        SLOT_PIERCING_UPPER_EAR_L => Some((GroomCategory::PiercingsUpperEarL, "Upper Ear L")),
        SLOT_PIERCING_UPPER_EAR_R => Some((GroomCategory::PiercingsUpperEarR, "Upper Ear R")),
        SLOT_PIERCING_NOSE => Some((GroomCategory::PiercingsNose, "Nose")),
        SLOT_PIERCING_LIP => Some((GroomCategory::PiercingsLip, "Lip")),
        SLOT_PIERCING_BROW_L => Some((GroomCategory::PiercingsBrowL, "Brow L")),
        SLOT_PIERCING_BROW_R => Some((GroomCategory::PiercingsBrowR, "Brow R")),
        SLOT_TEETH_GRILLS => Some((GroomCategory::TeethGrills, "Grills")),
        _ => None,
    }
}

fn classify_salon(gnodes: &[(u32, usize)]) -> SalonGender {
    let has_female_node = gnodes
        .iter()
        .any(|&(h, _)| matches!(h, NODE_MAKEUP | NODE_MANICURE));
    let has_facial = gnodes
        .iter()
        .any(|&(h, _)| matches!(h, NODE_FACIAL_HAIR | NODE_FACIAL_HAIR_COLOR | NODE_SHAVES));
    if has_female_node && !has_facial {
        return SalonGender::Female;
    }
    if has_facial && !has_female_node {
        return SalonGender::Male;
    }
    if has_female_node && has_facial {
        return SalonGender::Unisex;
    }
    let mut saw_f = false;
    let mut saw_m = false;
    for &(_, ptr) in gnodes {
        let mut refs = Vec::new();
        collect_refs(ptr, 0, 0, &mut refs);
        for (_, w) in refs {
            if let Some((_, _, leaves)) = resolve_item_ref(&w) {
                for &(it, _, sl) in &leaves {
                    if MAKEUP_PRESET_SLOTS.contains(&sl) || sl == SLOT_FINGERNAILS {
                        saw_f = true;
                    } else if sl == SLOT_BEARD {
                        saw_m = true;
                    } else {
                        let (hf, hm) = item_def_rig_flags(it);
                        if hf && !hm {
                            saw_f = true;
                        } else if hm && !hf {
                            saw_m = true;
                        }
                    }
                }
            }
        }
    }
    match (saw_f, saw_m) {
        (true, false) => SalonGender::Female,
        (false, true) => SalonGender::Male,
        _ => SalonGender::Unisex,
    }
}

fn none_option(label: &str) -> StyleOption {
    StyleOption {
        label: label.to_string(),
        item: 0,
        variant: 0,
        leaf_pieces: Vec::new(),
    }
}

/// Enumerates all live `ItemDef` entries in the Xbox title's Swiss hash table (`[base + 0x0AB5_66C0]`,
/// verified at `0x143E24460..0x143E24538`) to populate independent, gender-isolated makeup,
/// lip, brow, lash, fingernail, and toenail options.
fn populate_from_item_store(
    fem: &mut GenderCatalog,
    mal: &mut GenderCatalog,
    seen: &mut HashSet<(bool, GroomCategory, u32, u32)>,
    tattoo_zone_slots: &mut HashMap<GroomCategory, Vec<u32>>,
    tattoo_zone_items: &mut HashMap<GroomCategory, HashSet<u32>>,
    had_parlor_tattoos: bool,
) {
    let b = base();
    if b == 0 {
        return;
    }
    let Some(store) = (unsafe { rd::<usize>(b + RVA_ITEM_STORE_PTR) }).filter(|&p| is_valid_ptr(p))
    else {
        return;
    };
    if unsafe { rd::<u8>(store + 0x28) }.unwrap_or(0) != 1 {
        return;
    }
    let values_ptr = unsafe { rd::<usize>(store + 0x10) }.unwrap_or(0);
    let num_groups = unsafe { rd::<u32>(store + 0x18) }.unwrap_or(0) as usize;
    let groups_ptr = unsafe { rd::<usize>(store + 0x20) }.unwrap_or(0);
    if !is_valid_ptr(values_ptr) || !is_valid_ptr(groups_ptr) || num_groups == 0 || num_groups > 65536
    {
        return;
    }

    // Collect `(slot, id)` first so we can sort deterministically by `id` before labeling.
    let disabled_items = load_disabled_items();
    let mut filt_excl = 0usize;
    let mut filt_rig = 0usize;

    let mut bucket: HashMap<u32, Vec<u32>> = HashMap::new();
    let target_slots: &[u32] = &[
        SLOT_MAKEUP_EYESHADOW,
        SLOT_MAKEUP_EYELINER,
        SLOT_MAKEUP_FACEFULL,
        SLOT_MAKEUP_BLUSH,
        SLOT_MAKEUP_LIPSTICK,
        SLOT_MAKEUP_LIP_FINISH,
        SLOT_MAKEUP_LIP_LINER,
        SLOT_MAKEUP_BROWS,
        SLOT_BROWS,
        SLOT_BROWS_COLOR,
        SLOT_MAKEUP_LASHES,
        SLOT_LASHES,
        SLOT_LASHES_COLOR,
        SLOT_MAKEUP_LASHES_COLOR,
        SLOT_FINGERNAILS,
        SLOT_TOENAILS,
        SLOT_CHEST_HAIR,
        SLOT_LEG_HAIR,
        SLOT_FULL_BODY_HAIR,
        SLOT_SKINTONE,
        SLOT_HAIR,
    ];
    let mut tattoo_candidates: Vec<(u32, u32)> = Vec::new();

    let mut total_scanned = 0usize;
    for g in 0..num_groups {
        let grp = groups_ptr + g * 0xD0;
        let Some(ctrl) = (unsafe { rd::<[u8; 16]>(grp) }) else {
            break;
        };
        for (lane, &c) in ctrl.iter().enumerate() {
            if c >= 0x80 {
                continue; // empty (0x80) or deleted (0xFE) Swiss ctrl byte
            }
            let slot_ptr = grp + 0x10 + lane * 12;
            let Some([_key, val_idx]) = (unsafe { rd::<[u32; 2]>(slot_ptr) }) else {
                continue;
            };
            if val_idx > 250_000 {
                continue;
            }
            let def = values_ptr + (val_idx as usize) * 0x58;
            let Some(id) = (unsafe { rd::<u32>(def) }) else {
                continue;
            };
            let Some(sl) = (unsafe { rd::<u32>(def + 0x18) }) else {
                continue;
            };
            total_scanned += 1;
            if id != 0 && target_slots.contains(&sl) {
                bucket.entry(sl).or_default().push(id);
            } else if id != 0 && sl != 0 {
                // Capture any retail tattoo `ItemDef` carrying tag `TAG_VAL_TATTOO` (`0x43D7_60CB`)
                // so tattoos remain browsable even when a parlor root isn't resident in `CatalogTree`.
                let tc = unsafe { rd::<u16>(def + 0x38) }.unwrap_or(0) as usize;
                let tp = unsafe { rd::<usize>(def + 0x30) }.unwrap_or(0);
                if tc > 0 && tc <= 256 && is_valid_ptr(tp) {
                    let mut ex = Vec::new();
                    collect_tag_table_values(tp, tc, TAG_KEY_EXCLUSION, &mut ex);
                    if ex.contains(&TAG_VAL_TATTOO) {
                        tattoo_candidates.push((id, sl));
                    }
                }
            }
        }
    }

    for ids in bucket.values_mut() {
        ids.sort_unstable();
        ids.dedup();
    }

    let push_opt = |cat_map: &mut GenderCatalog,
                    seen: &mut HashSet<(bool, GroomCategory, u32, u32)>,
                    is_m: bool,
                    cat: GroomCategory,
                    item: u32,
                    var: u32,
                    sl: u32,
                    prefix: &str,
                    extra_label: Option<&str>| {
        if !seen.insert((is_m, cat, item, var)) {
            return;
        }
        let v = cat_map.list_mut(cat);
        let idx_num = v.len(); // index 0 is "None", so first real item is #1
        let mut label = resolve_id_label(item, prefix, idx_num);
        if let Some(ex) = extra_label {
            if !label.contains(ex) {
                label = format!("{label} {ex}");
            }
        }
        v.push(StyleOption {
            label,
            item,
            variant: var,
            leaf_pieces: vec![(item, var, sl)],
        });
    };

    // 1. Female-only independent makeup layers (Eyeshadow, Eyeliner, FaceMakeup, Blush, LipLiner)
    for &(sl, cat, prefix) in &[
        (SLOT_MAKEUP_EYESHADOW, GroomCategory::Eyeshadow, "Shadow"),
        (SLOT_MAKEUP_EYELINER, GroomCategory::Eyeliner, "Liner"),
        (SLOT_MAKEUP_FACEFULL, GroomCategory::FaceMakeup, "Face"),
        (SLOT_MAKEUP_BLUSH, GroomCategory::Blush, "Blush"),
        (SLOT_MAKEUP_LIP_LINER, GroomCategory::LipLiner, "Lip Liner"),
    ] {
        if let Some(ids) = bucket.get(&sl) {
            for &id in ids {
                let Some(var) = resolve_valid_variant(id, BASE_VARIANT) else {
                    continue;
                };
                if item_is_excluded(id, var, &disabled_items) {
                    filt_excl += 1;
                    continue;
                }
                let (hf, hm) = item_def_rig_flags(id);
                if hm && !hf {
                    filt_rig += 1;
                    continue;
                }
                push_opt(fem, seen, false, cat, id, var, sl, prefix, None);
            }
        }
    }

    // 2. Lip Gloss / Finish (`0xA9B1_6C2E`, Female-only — expand all 5 variants per finish!)
    if let Some(ids) = bucket.get(&SLOT_MAKEUP_LIP_FINISH) {
        let finish_names = ["Matte", "Satin", "Sheen", "Gloss", "High Gloss"];
        for (i_idx, &id) in ids.iter().enumerate() {
            let vars = item_def_variants(id);
            for (v_idx, var) in vars.into_iter().enumerate() {
                if item_is_excluded(id, var, &disabled_items) {
                    filt_excl += 1;
                    continue;
                }
                let tag = finish_names.get(v_idx).copied().unwrap_or("Finish");
                let lbl = format!("Style {} - {tag}", i_idx + 1);
                if seen.insert((false, GroomCategory::LipGloss, id, var)) {
                    fem.list_mut(GroomCategory::LipGloss).push(StyleOption {
                        label: lbl,
                        item: id,
                        variant: var,
                        leaf_pieces: vec![(id, var, SLOT_MAKEUP_LIP_FINISH)],
                    });
                }
            }
        }
    }

    // 3. Lips (`0x9F7C_E58F`) — STRICTLY GENDER-ISOLATED!
    // Female (Lucia / Mandy / Vicky) gets female lip shades ONLY (excluding male-only lip IDs).
    // Male (Jason) gets ONLY the 22 verified male NPC lip shades (zero female lipsticks!).
    if let Some(ids) = bucket.get(&SLOT_MAKEUP_LIPSTICK) {
        for &id in ids {
            let Some(var) = resolve_valid_variant(id, BASE_VARIANT) else {
                continue;
            };
            if item_is_excluded(id, var, &disabled_items) {
                filt_excl += 1;
                continue;
            }
            if MALE_LIP_ITEMS.contains(&id) {
                push_opt(
                    mal,
                    seen,
                    true,
                    GroomCategory::Lips,
                    id,
                    var,
                    SLOT_MAKEUP_LIPSTICK,
                    "Male Lips",
                    None,
                );
            }
            if !MALE_ONLY_LIP_ITEMS.contains(&id) {
                push_opt(
                    fem,
                    seen,
                    false,
                    GroomCategory::Lips,
                    id,
                    var,
                    SLOT_MAKEUP_LIPSTICK,
                    "Lip Shade",
                    None,
                );
            }
        }
    }

    // 4. Eyebrows — Gender-isolated via `ItemDef` rig tag `0x3A57_A0FC`!
    if let Some(ids) = bucket.get(&SLOT_MAKEUP_BROWS) {
        for &id in ids {
            if let Some(var) = resolve_valid_variant(id, BASE_VARIANT) {
                if item_is_excluded(id, var, &disabled_items) {
                    filt_excl += 1;
                    continue;
                }
                push_opt(
                    fem,
                    seen,
                    false,
                    GroomCategory::Eyebrows,
                    id,
                    var,
                    SLOT_MAKEUP_BROWS,
                    "Makeup Brow",
                    None,
                );
            }
        }
    }
    if let Some(ids) = bucket.get(&SLOT_BROWS) {
        for &id in ids {
            let Some(var) = resolve_valid_variant(id, BASE_VARIANT) else {
                continue;
            };
            if item_is_excluded(id, var, &disabled_items) {
                filt_excl += 1;
                continue;
            }
            let (hf, hm) = item_def_rig_flags(id);
            if hf && !hm {
                push_opt(
                    fem,
                    seen,
                    false,
                    GroomCategory::Eyebrows,
                    id,
                    var,
                    SLOT_BROWS,
                    "Brow",
                    None,
                );
            } else if hm && !hf {
                push_opt(
                    mal,
                    seen,
                    true,
                    GroomCategory::Eyebrows,
                    id,
                    var,
                    SLOT_BROWS,
                    "Brow",
                    None,
                );
            }
        }
    }

    // 5. Eyebrow Color (`0xBC5D_1108`, both Female & Male)
    if let Some(ids) = bucket.get(&SLOT_BROWS_COLOR) {
        for &id in ids {
            if let Some(var) = resolve_valid_variant(id, BASE_VARIANT) {
                if item_is_excluded(id, var, &disabled_items) {
                    filt_excl += 1;
                    continue;
                }
                push_opt(
                    fem,
                    seen,
                    false,
                    GroomCategory::EyebrowColor,
                    id,
                    var,
                    SLOT_BROWS_COLOR,
                    "Brow Tone",
                    None,
                );
                push_opt(
                    mal,
                    seen,
                    true,
                    GroomCategory::EyebrowColor,
                    id,
                    var,
                    SLOT_BROWS_COLOR,
                    "Brow Tone",
                    None,
                );
            }
        }
    }

    // 6. Eyelashes — Gender-isolated via `ItemDef` rig tag `0x3A57_A0FC`!
    if let Some(ids) = bucket.get(&SLOT_MAKEUP_LASHES) {
        for &id in ids {
            if let Some(var) = resolve_valid_variant(id, BASE_VARIANT) {
                if item_is_excluded(id, var, &disabled_items) {
                    filt_excl += 1;
                    continue;
                }
                push_opt(
                    fem,
                    seen,
                    false,
                    GroomCategory::Eyelashes,
                    id,
                    var,
                    SLOT_MAKEUP_LASHES,
                    "Makeup Lash",
                    None,
                );
            }
        }
    }
    if let Some(ids) = bucket.get(&SLOT_LASHES) {
        for &id in ids {
            let Some(var) = resolve_valid_variant(id, BASE_VARIANT) else {
                continue;
            };
            if item_is_excluded(id, var, &disabled_items) {
                filt_excl += 1;
                continue;
            }
            let (hf, hm) = item_def_rig_flags(id);
            if hf && !hm {
                push_opt(
                    fem,
                    seen,
                    false,
                    GroomCategory::Eyelashes,
                    id,
                    var,
                    SLOT_LASHES,
                    "Lashes",
                    None,
                );
            } else if hm && !hf {
                push_opt(
                    mal,
                    seen,
                    true,
                    GroomCategory::Eyelashes,
                    id,
                    var,
                    SLOT_LASHES,
                    "Lashes",
                    None,
                );
            }
        }
    }

    // 7. Eyelash Color (Female)
    for &sl in &[SLOT_LASHES_COLOR, SLOT_MAKEUP_LASHES_COLOR] {
        if let Some(ids) = bucket.get(&sl) {
            for &id in ids {
                if let Some(var) = resolve_valid_variant(id, BASE_VARIANT) {
                    if item_is_excluded(id, var, &disabled_items) {
                        filt_excl += 1;
                        continue;
                    }
                    push_opt(
                        fem,
                        seen,
                        false,
                        GroomCategory::EyelashColor,
                        id,
                        var,
                        sl,
                        "Lash Tone",
                        None,
                    );
                }
            }
        }
    }

    // 8. Fingernails (`0xB7F3_ECA1`) — supplements the 91 named Salon Manicure looks with any
    //    additional loaded gender-isolated nail styles (female vs male)!
    if let Some(ids) = bucket.get(&SLOT_FINGERNAILS) {
        for &id in ids {
            let Some(var) = resolve_valid_variant(id, BASE_VARIANT) else {
                continue;
            };
            if item_is_excluded(id, var, &disabled_items) {
                filt_excl += 1;
                continue;
            }
            let (hf, hm) = item_def_rig_flags(id);
            if hf && !hm {
                // Skip if this exact leaf piece is already represented in a Salon Manicure preset.
                let already = fem
                    .list(GroomCategory::Fingernails)
                    .iter()
                    .any(|o| o.leaf_pieces.iter().any(|&(it, _, _)| it == id));
                if !already {
                    push_opt(
                        fem,
                        seen,
                        false,
                        GroomCategory::Fingernails,
                        id,
                        var,
                        SLOT_FINGERNAILS,
                        "Nails",
                        None,
                    );
                }
            } else if hm && !hf {
                push_opt(
                    mal,
                    seen,
                    true,
                    GroomCategory::Fingernails,
                    id,
                    var,
                    SLOT_FINGERNAILS,
                    "Nails",
                    None,
                );
            }
        }
    }

    // 9. Toenails (`0xC946_9A2B`) — Gender-isolated via `ItemDef` rig tag `0x3A57_A0FC`!
    if let Some(ids) = bucket.get(&SLOT_TOENAILS) {
        for &id in ids {
            let Some(var) = resolve_valid_variant(id, BASE_VARIANT) else {
                continue;
            };
            if item_is_excluded(id, var, &disabled_items) {
                filt_excl += 1;
                continue;
            }
            let (hf, hm) = item_def_rig_flags(id);
            if hf && !hm {
                push_opt(
                    fem,
                    seen,
                    false,
                    GroomCategory::Toenails,
                    id,
                    var,
                    SLOT_TOENAILS,
                    "Toenails",
                    None,
                );
            } else if hm && !hf {
                push_opt(
                    mal,
                    seen,
                    true,
                    GroomCategory::Toenails,
                    id,
                    var,
                    SLOT_TOENAILS,
                    "Toenails",
                    None,
                );
            }
        }
    }

    // 10. Supplement Clothing Shop Earrings & Parlor Piercings ONLY with verified extra styled
    //     leaf items (zero abstract parent templates, zero NPC `piercingsmulti` combos, zero
    //     no-drawable entries). Official shop/parlor items are populated directly from the Xbox title's
    //     live `CatalogTree` roots in `ensure_catalog_loaded` above.
    for &(is_m, cat, want_slot, prefix, ids) in &[
        (false, GroomCategory::Earrings, SLOT_PIERCING_COMBO, "Earring", EXTRA_FEMALE_EARRINGS),
        (false, GroomCategory::PiercingsNose, SLOT_PIERCING_NOSE, "Nose", EXTRA_FEMALE_NOSE),
        (true, GroomCategory::Earrings, SLOT_PIERCING_EARLOBES, "Earring", EXTRA_MALE_EARRINGS),
        (true, GroomCategory::PiercingsLip, SLOT_PIERCING_LIP, "Lip", EXTRA_MALE_LIP),
    ] {
        for &id in ids {
            let Some(sl) = item_def_slot(id) else {
                continue;
            };
            if sl != want_slot {
                continue;
            }
            let Some(var) = resolve_valid_variant(id, BASE_VARIANT) else {
                continue;
            };
            if item_is_excluded(id, var, &disabled_items) {
                filt_excl += 1;
                continue;
            }
            if is_m {
                push_opt(mal, seen, true, cat, id, var, sl, prefix, None);
            } else {
                push_opt(fem, seen, false, cat, id, var, sl, prefix, None);
            }
        }
    }

    // 11. Jason Male-only 3D Strand Body Hair (Chest, Leg, Full Body — strictly `hm && !hf` so
    //     Lucia's pubic hair `0xA228_CC57` stays completely untouched!).
    for &(sl, cat, prefix) in &[
        (SLOT_CHEST_HAIR, GroomCategory::ChestHair, "Chest Hair"),
        (SLOT_LEG_HAIR, GroomCategory::LegHair, "Leg Hair"),
        (SLOT_FULL_BODY_HAIR, GroomCategory::FullBodyHair, "Body Hair"),
    ] {
        if let Some(ids) = bucket.get(&sl) {
            for &id in ids {
                let Some(var) = resolve_valid_variant(id, BASE_VARIANT) else {
                    continue;
                };
                if item_is_excluded(id, var, &disabled_items) {
                    filt_excl += 1;
                    continue;
                }
                let (hf, hm) = item_def_rig_flags(id);
                if hm && !hf {
                    push_opt(mal, seen, true, cat, id, var, sl, prefix, None);
                }
            }
        }
    }

    // 11b. Unisex Native Skin Tone (`SLOT_SKINTONE = 0x2B7F_9BC8`, all 123 retail `CSkinTone`
    //      shades sorted smoothly from Porcelain Fair -> Light -> Olive -> Tan -> Bronze -> Brown
    //      -> Deep Ebony using the Xbox title's live `CSkinTone`/`CSkinBase` chromophore tables!).
    if let Some(ids) = bucket.get(&SLOT_SKINTONE) {
        let mut tones: Vec<([f32; 3], u32, u32)> = Vec::with_capacity(ids.len());
        for &id in ids {
            let Some(var) = resolve_valid_variant(id, BASE_VARIANT) else {
                continue;
            };
            if item_is_excluded(id, var, &disabled_items) {
                filt_excl += 1;
                continue;
            }
            let chromo = item_def_skin_tone_hash(id)
                .and_then(body_details::read_live_skin_chromo)
                .unwrap_or([0.134, 0.5, 0.102]);
            tones.push((chromo, id, var));
        }
        tones.sort_by(|a, b| {
            a.0[0]
                .total_cmp(&b.0[0])
                .then_with(|| a.0[1].total_cmp(&b.0[1]))
                .then_with(|| a.0[2].total_cmp(&b.0[2]))
                .then_with(|| a.1.cmp(&b.1))
        });
        for (chromo, id, var) in tones {
            let fem_idx = fem.list(GroomCategory::SkinTone).len();
            let fem_label = classify_skin_tone_label(chromo, fem_idx);
            if seen.insert((false, GroomCategory::SkinTone, id, var)) {
                fem.list_mut(GroomCategory::SkinTone).push(StyleOption {
                    label: fem_label,
                    item: id,
                    variant: var,
                    leaf_pieces: vec![(id, var, SLOT_SKINTONE)],
                });
            }
            let mal_idx = mal.list(GroomCategory::SkinTone).len();
            let mal_label = classify_skin_tone_label(chromo, mal_idx);
            if seen.insert((true, GroomCategory::SkinTone, id, var)) {
                mal.list_mut(GroomCategory::SkinTone).push(StyleOption {
                    label: mal_label,
                    item: id,
                    variant: var,
                    leaf_pieces: vec![(id, var, SLOT_SKINTONE)],
                });
            }
        }
    }

    // 11c. Gender-locked NPC & story-character hairstyles (`SLOT_HAIR = 0x864B_03AE`) appended
    //      right after the named Salon/Barber hairstyles! Strictly isolated via `TAG_KEY_RIG`
    //      (`hf && !hm` Female ONLY, `hm && !hf` Male ONLY), skipping abstract parent templates,
    //      disabled/excluded items, and duplicate 3D hair meshes (`drawable_guid`).
    if let Some(ids) = bucket.get(&SLOT_HAIR) {
        let mut hair_parents: HashSet<u32> = HashSet::new();
        for &id in ids {
            if let Some(def) = item_def_ptr(id) {
                let par = unsafe { rd::<u32>(def + 0x04) }.unwrap_or(0);
                if par != 0 && par != id {
                    hair_parents.insert(par);
                }
            }
        }
        let mut seen_drw_f: HashSet<u64> = HashSet::new();
        let mut seen_item_f: HashSet<u32> = HashSet::new();
        for opt in fem.list(GroomCategory::Hairstyle) {
            if opt.item != 0 {
                seen_item_f.insert(opt.item);
                let dg = item_def_drawable_guid(opt.item);
                if dg != 0 {
                    seen_drw_f.insert(dg);
                }
            }
            for &(it, _, _) in &opt.leaf_pieces {
                if it != 0 {
                    seen_item_f.insert(it);
                    let dg = item_def_drawable_guid(it);
                    if dg != 0 {
                        seen_drw_f.insert(dg);
                    }
                }
            }
        }
        let mut seen_drw_m: HashSet<u64> = HashSet::new();
        let mut seen_item_m: HashSet<u32> = HashSet::new();
        for opt in mal.list(GroomCategory::Hairstyle) {
            if opt.item != 0 {
                seen_item_m.insert(opt.item);
                let dg = item_def_drawable_guid(opt.item);
                if dg != 0 {
                    seen_drw_m.insert(dg);
                }
            }
            for &(it, _, _) in &opt.leaf_pieces {
                if it != 0 {
                    seen_item_m.insert(it);
                    let dg = item_def_drawable_guid(it);
                    if dg != 0 {
                        seen_drw_m.insert(dg);
                    }
                }
            }
        }
        let mut npc_f_added = 0usize;
        let mut npc_m_added = 0usize;
        for &id in ids {
            if hair_parents.contains(&id) {
                continue;
            }
            let Some(var) = resolve_valid_variant(id, BASE_VARIANT) else {
                continue;
            };
            if item_is_excluded(id, var, &disabled_items) {
                filt_excl += 1;
                continue;
            }
            let dg = item_def_drawable_guid(id);
            if dg == 0 {
                continue;
            }
            let (hf, hm) = item_def_rig_flags(id);
            if hf && !hm {
                if seen_item_f.contains(&id) || !seen_drw_f.insert(dg) {
                    continue;
                }
                seen_item_f.insert(id);
                push_opt(
                    fem,
                    seen,
                    false,
                    GroomCategory::Hairstyle,
                    id,
                    var,
                    SLOT_HAIR,
                    "NPC Hair",
                    None,
                );
                npc_f_added += 1;
            } else if hm && !hf {
                if seen_item_m.contains(&id) || !seen_drw_m.insert(dg) {
                    continue;
                }
                seen_item_m.insert(id);
                push_opt(
                    mal,
                    seen,
                    true,
                    GroomCategory::Hairstyle,
                    id,
                    var,
                    SLOT_HAIR,
                    "NPC Hair",
                    None,
                );
                npc_m_added += 1;
            }
        }
        tracing::info!(
            "vi_body [hair_makeup]: unlocked gender-locked NPC hairstyles (+{npc_f_added} female, +{npc_m_added} male unique drawables)"
        );
    }

    // 12. Fallback Tattoo scan from ItemStore ONLY if no Tattoo Parlor `CatalogTree` root was
    //     resident (when Parlor roots ARE loaded, we keep 100% player-wearable Parlor tattoos
    //     instead of dumping 700+ NPC-only / story tattoos!).
    if !had_parlor_tattoos {
        tattoo_candidates.sort_unstable();
        tattoo_candidates.dedup();
        for (id, sl) in tattoo_candidates {
            let Some(var) = resolve_valid_variant(id, BASE_VARIANT) else {
                continue;
            };
            if item_is_excluded_tattoo(id, var, &disabled_items) {
                continue;
            }
            let leaves = [(id, var, sl)];
            let Some(cat) = classify_tattoo_zone(&leaves) else {
                continue;
            };
            let slot_vec = tattoo_zone_slots.entry(cat).or_default();
            if sl != 0 && !slot_vec.contains(&sl) {
                slot_vec.push(sl);
            }
            tattoo_zone_items.entry(cat).or_default().insert(id);
            let prefix = tattoo_fallback_prefix(cat);
            let (hf, hm) = item_def_rig_flags(id);
            if hf && !hm {
                push_opt(fem, seen, false, cat, id, var, sl, prefix, None);
            } else if hm && !hf {
                push_opt(mal, seen, true, cat, id, var, sl, prefix, None);
            } else {
                push_opt(fem, seen, false, cat, id, var, sl, prefix, None);
                push_opt(mal, seen, true, cat, id, var, sl, prefix, None);
            }
        }
    }

    tracing::info!(
        "vi_body [hair_makeup]: Swiss ItemStore scanned {total_scanned} defs ({num_groups} groups, disabled_tbl={}, filtered: excl={filt_excl} rig={filt_rig})",
        disabled_items.len(),
    );
}

fn ensure_catalog_loaded(st: &mut HairMakeupState) {
    let b = base();
    if b == 0 {
        return;
    }
    let Some(tree) = (unsafe { rd::<usize>(b + RVA_CATALOG_TREE) }).filter(|&p| is_valid_ptr(p))
    else {
        return;
    };
    let Some(roots_ptr) = (unsafe { rd::<usize>(tree + 0x10) }).filter(|&p| is_valid_ptr(p)) else {
        return;
    };
    let num_roots = unsafe { rd::<u16>(tree + 0x18) }.unwrap_or(0) as usize;
    if num_roots == 0 || num_roots > 4096 {
        return;
    }
    let sig = ((roots_ptr as u64) << 16) ^ (num_roots as u64);
    let has_txt = wardrobe_studio::has_text_ctx();
    if st.cached_sig == sig && (st.had_text_ctx || !has_txt) {
        return;
    }

    let mut fem = GenderCatalog::default();
    let mut mal = GenderCatalog::default();

    // Prepend "None" / "Default" on every optional/mix-and-match layer so players can clear any
    // single layer independently!
    for &(cat, lbl) in &[
        (GroomCategory::SkinTone, "Default"),
        (GroomCategory::MakeupPreset, "None"),
        (GroomCategory::Eyeshadow, "None"),
        (GroomCategory::Eyeliner, "None"),
        (GroomCategory::FaceMakeup, "None"),
        (GroomCategory::Blush, "None"),
        (GroomCategory::Lips, "None"),
        (GroomCategory::LipGloss, "None"),
        (GroomCategory::LipLiner, "None"),
        (GroomCategory::Eyebrows, "Default"),
        (GroomCategory::EyebrowColor, "Default"),
        (GroomCategory::Eyelashes, "Default"),
        (GroomCategory::EyelashColor, "Default"),
        (GroomCategory::Fingernails, "Natural"),
        (GroomCategory::Toenails, "Natural"),
        (GroomCategory::Earrings, "None"),
        (GroomCategory::PiercingsUpperEarL, "None"),
        (GroomCategory::PiercingsUpperEarR, "None"),
        (GroomCategory::PiercingsNose, "None"),
        (GroomCategory::PiercingsLip, "None"),
        (GroomCategory::PiercingsBrowL, "None"),
        (GroomCategory::PiercingsBrowR, "None"),
        (GroomCategory::TeethGrills, "None"),
        (GroomCategory::TattooHead, "None"),
        (GroomCategory::TattooLeftArm, "None"),
        (GroomCategory::TattooRightArm, "None"),
        (GroomCategory::TattooHands, "None"),
        (GroomCategory::TattooChest, "None"),
        (GroomCategory::TattooBack, "None"),
        (GroomCategory::TattooLeftLeg, "None"),
        (GroomCategory::TattooRightLeg, "None"),
    ] {
        fem.list_mut(cat).push(none_option(lbl));
    }
    for &(cat, lbl) in &[
        (GroomCategory::SkinTone, "Default"),
        (GroomCategory::FacialHair, "Clean Shaven"),
        (GroomCategory::Lips, "Default"),
        (GroomCategory::Eyebrows, "Default"),
        (GroomCategory::EyebrowColor, "Default"),
        (GroomCategory::Eyelashes, "Default"),
        (GroomCategory::Fingernails, "Natural"),
        (GroomCategory::Toenails, "Natural"),
        (GroomCategory::Earrings, "None"),
        (GroomCategory::PiercingsUpperEarR, "None"),
        (GroomCategory::PiercingsNose, "None"),
        (GroomCategory::PiercingsLip, "None"),
        (GroomCategory::PiercingsBrowL, "None"),
        (GroomCategory::PiercingsBrowR, "None"),
        (GroomCategory::TeethGrills, "None"),
        (GroomCategory::ChestHair, "None"),
        (GroomCategory::LegHair, "None"),
        (GroomCategory::FullBodyHair, "None"),
        (GroomCategory::TattooHead, "None"),
        (GroomCategory::TattooLeftArm, "None"),
        (GroomCategory::TattooRightArm, "None"),
        (GroomCategory::TattooHands, "None"),
        (GroomCategory::TattooChest, "None"),
        (GroomCategory::TattooBack, "None"),
        (GroomCategory::TattooLeftLeg, "None"),
        (GroomCategory::TattooRightLeg, "None"),
    ] {
        mal.list_mut(cat).push(none_option(lbl));
    }

    let mut seen: HashSet<(bool, GroomCategory, u32, u32)> = HashSet::new();
    let mut subcat_names: HashMap<u32, String> = HashMap::new();
    let disabled_items = load_disabled_items();
    let mut salon_roots = 0usize;
    let mut tattoo_roots = 0usize;
    let mut clothing_roots = 0usize;
    let mut tattoo_zone_slots: HashMap<GroomCategory, Vec<u32>> = HashMap::new();
    let mut tattoo_zone_items: HashMap<GroomCategory, HashSet<u32>> = HashMap::new();

    // Helper: collect direct `CatalogRoot.items` + recursive `kids` refs from a root.
    let collect_root_refs = |r_ptr: usize| -> Vec<(u32, [u32; 6])> {
        let mut refs = Vec::new();
        let root_items = unsafe { rd::<usize>(r_ptr + 0x18) }.unwrap_or(0);
        let num_root_items = unsafe { rd::<u16>(r_ptr + 0x20) }.unwrap_or(0) as usize;
        if is_valid_ptr(root_items) && num_root_items > 0 {
            for j in 0..num_root_items.min(2048) {
                if let Some(raw) = unsafe { rd::<[u32; 6]>(root_items + j * 0x18) } {
                    refs.push((0, raw));
                }
            }
        }
        let kids_ptr = unsafe { rd::<usize>(r_ptr + 0x08) }.unwrap_or(0);
        let num_kids = unsafe { rd::<u16>(r_ptr + 0x10) }.unwrap_or(0) as usize;
        if is_valid_ptr(kids_ptr) {
            for k in 0..num_kids.min(64) {
                if let Some(child) = unsafe { rd::<usize>(kids_ptr + k * 8) } {
                    let ch = unsafe { rd::<u32>(child) }.unwrap_or(0);
                    collect_refs(child, 0, ch, &mut refs);
                }
            }
        }
        refs
    };

    for i in 0..num_roots {
        let r_ptr = roots_ptr + i * size_of::<CatalogRoot>();
        let Some(root_hash) = (unsafe { rd::<u32>(r_ptr) }) else {
            continue;
        };
        let is_wardrobe_root = root_hash == CAT_WARDROBE_LUCIA || root_hash == CAT_WARDROBE_JASON;
        let is_clothing_root = CLOTHING_SHOP_ROOTS.contains(&root_hash);
        let is_tattoo_root = TATTOO_SHOP_ROOTS.contains(&root_hash);

        // 1. Clothing Shop & Wardrobe roots: extract official player-wearable Earrings
        //    (`0x1B2A_E76C` — hoops/drops/dangles ONLY, zero NPC `piercingsmulti`) plus any
        //    Wardrobe-listed Piercings/Grills with Rockstar's real localized names.
        if is_clothing_root {
            clothing_roots += 1;
            let refs = collect_root_refs(r_ptr);
            for (sub_h, w) in refs {
                let Some((item, var, leaves)) = resolve_item_ref(&w) else {
                    continue;
                };
                let Some(&(_, _, first_sl)) = leaves.first() else {
                    continue;
                };
                let Some((cat, prefix)) = piercing_or_grill_category(first_sl) else {
                    continue;
                };
                if leaves.iter().any(|&(it, v, _)| item_is_excluded(it, v, &disabled_items)) {
                    continue;
                }
                let (mut saw_f, mut saw_m) = (false, false);
                for &(it, _, _) in &leaves {
                    let (hf, hm) = item_def_rig_flags(it);
                    saw_f |= hf;
                    saw_m |= hm;
                }
                // Clothing Shop Earrings (`0x1B2A_E76C`) are female-only (male earrings live in
                // `0xCC22_98F7`, merged into the same unified `Earrings` row).
                let targets: &[bool] = if first_sl == SLOT_PIERCING_COMBO {
                    if saw_f || root_hash == CAT_WARDROBE_LUCIA { &[false] } else { &[] }
                } else {
                    match (saw_f, saw_m) {
                        (true, false) => &[false],
                        (false, true) => &[true],
                        (true, true) => &[false, true],
                        (false, false) => match root_hash {
                            CAT_WARDROBE_LUCIA | 0x9D28_EA9C => &[false],
                            CAT_WARDROBE_JASON | 0x39C5_D33F => &[true],
                            _ => &[],
                        },
                    }
                };
                let sub_label = if sub_h != 0 && cat != GroomCategory::Earrings {
                    subcat_names
                        .entry(sub_h)
                        .or_insert_with(|| {
                            wardrobe_studio::lookup_game_text(sub_h)
                                .map(|s| sanitize_scaleform_label(&s))
                                .unwrap_or_default()
                        })
                        .clone()
                } else {
                    String::new()
                };
                let sub_opt = if sub_label.is_empty() { None } else { Some(sub_label.as_str()) };
                for &is_m in targets {
                    if !seen.insert((is_m, cat, item, var)) {
                        continue;
                    }
                    let target_vec = if is_m { mal.list_mut(cat) } else { fem.list_mut(cat) };
                    let idx_num = target_vec.len();
                    let label = lookup_shop_meta_label(item)
                        .or_else(|| {
                            piercing_style_label(item)
                                .or_else(|| piercing_style_label(leaves[0].0))
                                .map(str::to_string)
                        })
                        .unwrap_or_else(|| resolve_item_label(&w, sub_opt, prefix, idx_num));
                    target_vec.push(StyleOption {
                        label,
                        item,
                        variant: var,
                        leaf_pieces: leaves.clone(),
                    });
                }
            }
        }

        if is_wardrobe_root {
            continue;
        }
        let kids_ptr = unsafe { rd::<usize>(r_ptr + 0x08) }.unwrap_or(0);
        let num_kids = unsafe { rd::<u16>(r_ptr + 0x10) }.unwrap_or(0) as usize;
        let mut gnodes = Vec::new();
        let mut tnodes = Vec::new();
        if is_valid_ptr(kids_ptr) && num_kids > 0 {
            for k in 0..num_kids.min(64) {
                if let Some(child) = unsafe { rd::<usize>(kids_ptr + k * 8) } {
                    find_grooming_nodes(child, 0, &mut gnodes);
                    if is_tattoo_root {
                        let ch = unsafe { rd::<u32>(child) }.unwrap_or(0);
                        tnodes.push((ch, child));
                    } else {
                        find_tattoo_nodes(child, 0, &mut tnodes);
                    }
                }
            }
        }
        // 2. Tattoo & Piercing Parlor roots: extract ALL 7 individual Parlor Piercing slots,
        //    Teeth/Grills (`0xB1B1_9590`), AND player-wearable Parlor Tattoos with real names!
        if !tnodes.is_empty() || is_tattoo_root {
            tattoo_roots += 1;
            let refs = if is_tattoo_root {
                collect_root_refs(r_ptr)
            } else {
                let mut acc = Vec::new();
                for &(_, node_ptr) in &tnodes {
                    collect_refs(node_ptr, 0, 0, &mut acc);
                }
                acc
            };
            for (sub_h, w) in refs {
                let Some((item, var, leaves)) = resolve_item_ref(&w) else {
                    continue;
                };
                if leaves.is_empty() {
                    continue;
                }
                // First check if this Parlor entry is an independent Piercing, Earring, or Teeth/Grills item!
                // Parlor Earrings (`0xCC22_98F7`) merge directly into unified `Earrings`, while
                // `0x1B2A_E76C` is skipped here so NPC `piercingsmulti` combos can never leak in.
                if let Some((cat, prefix)) = piercing_or_grill_category(leaves[0].2) {
                    if leaves[0].2 != SLOT_PIERCING_COMBO
                        && !leaves
                            .iter()
                            .any(|&(it, v, _)| item_is_excluded(it, v, &disabled_items))
                    {
                        let (mut saw_f, mut saw_m) = (false, false);
                        for &(it, _, _) in &leaves {
                            let (hf, hm) = item_def_rig_flags(it);
                            saw_f |= hf;
                            saw_m |= hm;
                        }
                        let targets: &[bool] = match (saw_f, saw_m) {
                            (true, false) => &[false],
                            (false, true) => &[true],
                            (true, true) => &[false, true],
                            (false, false) => match root_hash {
                                0x3C36_0116 => &[false],
                                0x5552_F91C => &[true],
                                _ => &[],
                            },
                        };
                        let sub_label = if sub_h != 0 && cat != GroomCategory::Earrings {
                            subcat_names
                                .entry(sub_h)
                                .or_insert_with(|| {
                                    wardrobe_studio::lookup_game_text(sub_h)
                                        .map(|s| sanitize_scaleform_label(&s))
                                        .unwrap_or_default()
                                })
                                .clone()
                        } else {
                            String::new()
                        };
                        let sub_opt = if sub_label.is_empty() { None } else { Some(sub_label.as_str()) };
                        for &is_m in targets {
                            if !seen.insert((is_m, cat, item, var)) {
                                continue;
                            }
                            let target_vec = if is_m { mal.list_mut(cat) } else { fem.list_mut(cat) };
                            let idx_num = target_vec.len();
                            let label = lookup_shop_meta_label(item)
                                .or_else(|| piercing_style_label(item).map(str::to_string))
                                .unwrap_or_else(|| resolve_item_label(&w, sub_opt, prefix, idx_num));
                            target_vec.push(StyleOption {
                                label,
                                item,
                                variant: var,
                                leaf_pieces: leaves.clone(),
                            });
                        }
                    }
                    continue;
                }

                // Otherwise classify as a Parlor Tattoo into one of the 8 anatomical zones.
                if leaves
                    .iter()
                    .any(|&(it, v, _)| item_is_excluded_tattoo(it, v, &disabled_items))
                {
                    continue;
                }
                let Some(cat) = classify_tattoo_zone(&leaves) else {
                    continue;
                };
                let slot_vec = tattoo_zone_slots.entry(cat).or_default();
                let item_set = tattoo_zone_items.entry(cat).or_default();
                item_set.insert(item);
                for &(it, _, sl) in &leaves {
                    if it != 0 {
                        item_set.insert(it);
                    }
                    if sl != 0 && !slot_vec.contains(&sl) {
                        slot_vec.push(sl);
                    }
                }
                let (mut saw_f, mut saw_m) = (false, false);
                for &(it, _, _) in &leaves {
                    let (hf, hm) = item_def_rig_flags(it);
                    saw_f |= hf;
                    saw_m |= hm;
                }
                let targets: &[bool] = match (saw_f, saw_m) {
                    (true, false) => &[false],
                    (false, true) => &[true],
                    _ => &[false, true],
                };
                let sub_label = if sub_h != 0 {
                    subcat_names
                        .entry(sub_h)
                        .or_insert_with(|| {
                            wardrobe_studio::lookup_game_text(sub_h)
                                .map(|s| sanitize_scaleform_label(&s))
                                .unwrap_or_default()
                        })
                        .clone()
                } else {
                    String::new()
                };
                let sub_opt = if sub_label.is_empty() { None } else { Some(sub_label.as_str()) };
                let prefix = tattoo_fallback_prefix(cat);
                for &is_m in targets {
                    if !seen.insert((is_m, cat, item, var)) {
                        continue;
                    }
                    let target_vec = if is_m { mal.list_mut(cat) } else { fem.list_mut(cat) };
                    let idx_num = target_vec.len();
                    let label = resolve_item_label(&w, sub_opt, prefix, idx_num);
                    target_vec.push(StyleOption {
                        label,
                        item,
                        variant: var,
                        leaf_pieces: leaves.clone(),
                    });
                }
            }
        }
        if gnodes.is_empty() {
            continue;
        }
        salon_roots += 1;
        let gender = classify_salon(&gnodes);

        for &(cat_node, node_ptr) in &gnodes {
            let cat = match cat_node {
                NODE_HAIRSTYLE | NODE_CREATIVE_STYLES => GroomCategory::Hairstyle,
                NODE_HAIR_COLOR => GroomCategory::HairColor,
                NODE_MAKEUP => GroomCategory::MakeupPreset,
                NODE_MANICURE => GroomCategory::Fingernails,
                NODE_FACIAL_HAIR | NODE_SHAVES => GroomCategory::FacialHair,
                NODE_FACIAL_HAIR_COLOR => GroomCategory::FacialHairColor,
                _ => continue,
            };
            let targets: &[bool] = match cat {
                GroomCategory::MakeupPreset | GroomCategory::Fingernails => &[false],
                GroomCategory::FacialHair | GroomCategory::FacialHairColor => &[true],
                GroomCategory::Hairstyle | GroomCategory::HairColor => match gender {
                    SalonGender::Female => &[false],
                    SalonGender::Male => &[true],
                    SalonGender::Unisex => &[false, true],
                },
                _ => continue,
            };

            let mut refs = Vec::new();
            collect_refs(node_ptr, 0, 0, &mut refs);
            for (sub_h, w) in refs {
                let Some((item, var, leaves)) = resolve_item_ref(&w) else {
                    continue;
                };
                let slot_ok = match cat {
                    GroomCategory::Hairstyle => leaves.iter().any(|&(_, _, sl)| sl == SLOT_HAIR),
                    GroomCategory::HairColor => {
                        leaves.iter().any(|&(_, _, sl)| sl == SLOT_HAIRCOLOR)
                    }
                    GroomCategory::MakeupPreset => !leaves.is_empty(),
                    GroomCategory::Fingernails => {
                        leaves.iter().any(|&(_, _, sl)| sl == SLOT_FINGERNAILS)
                    }
                    GroomCategory::FacialHair => leaves.iter().any(|&(_, _, sl)| sl == SLOT_BEARD),
                    GroomCategory::FacialHairColor => !leaves.is_empty(),
                    _ => false,
                };
                if !slot_ok {
                    continue;
                }
                if leaves.iter().any(|&(it, v, _)| item_is_excluded(it, v, &disabled_items)) {
                    continue;
                }

                let sub_label = if sub_h != 0 {
                    subcat_names
                        .entry(sub_h)
                        .or_insert_with(|| {
                            wardrobe_studio::lookup_game_text(sub_h)
                                .map(|s| sanitize_scaleform_label(&s))
                                .unwrap_or_default()
                        })
                        .clone()
                } else {
                    String::new()
                };
                let sub_opt = if sub_label.is_empty() {
                    None
                } else {
                    Some(sub_label.as_str())
                };

                for &is_m in targets {
                    if !seen.insert((is_m, cat, item, var)) {
                        continue;
                    }
                    let target_vec = if is_m {
                        mal.list_mut(cat)
                    } else {
                        fem.list_mut(cat)
                    };
                    let prefix = match cat {
                        GroomCategory::Hairstyle => "Style",
                        GroomCategory::HairColor => "Color",
                        GroomCategory::MakeupPreset => "Makeup",
                        GroomCategory::Fingernails => "Manicure",
                        GroomCategory::FacialHair => "Beard",
                        GroomCategory::FacialHairColor => "Tone",
                        _ => "Option",
                    };
                    let idx_num = target_vec.len() + 1;
                    let label = resolve_item_label(&w, sub_opt, prefix, idx_num);
                    target_vec.push(StyleOption {
                        label,
                        item,
                        variant: var,
                        leaf_pieces: leaves.clone(),
                    });
                }
            }
        }
    }

    let had_parlor_tattoos = TATTOO_CATEGORIES
        .iter()
        .any(|&c| fem.list(c).len() > 1 || mal.list(c).len() > 1);
    // Now enrich with every live gender-isolated independent makeup, lip, brow, lash, nail,
    // toenail, verified extra earrings/piercings & Jason body-hair from the Xbox title's Swiss table!
    populate_from_item_store(
        &mut fem,
        &mut mal,
        &mut seen,
        &mut tattoo_zone_slots,
        &mut tattoo_zone_items,
        had_parlor_tattoos,
    );

    st.cached_sig = sig;
    st.had_text_ctx = has_txt;
    st.female = fem;
    st.male = mal;
    st.tattoo_zone_slots = tattoo_zone_slots;
    st.tattoo_zone_items = tattoo_zone_items;
    tracing::info!(
        "vi_body [hair_makeup]: {salon_roots} salon + {tattoo_roots} parlor + {clothing_roots} clothing roots + ItemStore -> F(skin={}, hair={}, col={}, mkp={}, shadow={}, liner={}, face={}, blush={}, lips={}, gloss={}, lipliner={}, brows={}, bcol={}, lashes={}, lcol={}, nails={}, toes={}, ear={}, prc={}/{}/{}/{}/{}/{}, grills={}, tat=H{}/LA{}/RA{}/Hn{}/Ch{}/Bk{}/LL{}/RL{}) M(skin={}, hair={}, col={}, facial={}, fcol={}, lips={}, brows={}, bcol={}, lashes={}, nails={}, toes={}, ear={}, prc={}/{}/{}/{}/{}, grills={}, bh={}/{}/{}, tat=H{}/LA{}/RA{}/Hn{}/Ch{}/Bk{}/LL{}/RL{})",
        st.female.list(GroomCategory::SkinTone).len(),
        st.female.list(GroomCategory::Hairstyle).len(),
        st.female.list(GroomCategory::HairColor).len(),
        st.female.list(GroomCategory::MakeupPreset).len(),
        st.female.list(GroomCategory::Eyeshadow).len(),
        st.female.list(GroomCategory::Eyeliner).len(),
        st.female.list(GroomCategory::FaceMakeup).len(),
        st.female.list(GroomCategory::Blush).len(),
        st.female.list(GroomCategory::Lips).len(),
        st.female.list(GroomCategory::LipGloss).len(),
        st.female.list(GroomCategory::LipLiner).len(),
        st.female.list(GroomCategory::Eyebrows).len(),
        st.female.list(GroomCategory::EyebrowColor).len(),
        st.female.list(GroomCategory::Eyelashes).len(),
        st.female.list(GroomCategory::EyelashColor).len(),
        st.female.list(GroomCategory::Fingernails).len(),
        st.female.list(GroomCategory::Toenails).len(),
        st.female.list(GroomCategory::Earrings).len(),
        st.female.list(GroomCategory::PiercingsNose).len(),
        st.female.list(GroomCategory::PiercingsLip).len(),
        st.female.list(GroomCategory::PiercingsBrowL).len(),
        st.female.list(GroomCategory::PiercingsBrowR).len(),
        st.female.list(GroomCategory::PiercingsUpperEarL).len(),
        st.female.list(GroomCategory::PiercingsUpperEarR).len(),
        st.female.list(GroomCategory::TeethGrills).len(),
        st.female.list(GroomCategory::TattooHead).len(),
        st.female.list(GroomCategory::TattooLeftArm).len(),
        st.female.list(GroomCategory::TattooRightArm).len(),
        st.female.list(GroomCategory::TattooHands).len(),
        st.female.list(GroomCategory::TattooChest).len(),
        st.female.list(GroomCategory::TattooBack).len(),
        st.female.list(GroomCategory::TattooLeftLeg).len(),
        st.female.list(GroomCategory::TattooRightLeg).len(),
        st.male.list(GroomCategory::SkinTone).len(),
        st.male.list(GroomCategory::Hairstyle).len(),
        st.male.list(GroomCategory::HairColor).len(),
        st.male.list(GroomCategory::FacialHair).len(),
        st.male.list(GroomCategory::FacialHairColor).len(),
        st.male.list(GroomCategory::Lips).len(),
        st.male.list(GroomCategory::Eyebrows).len(),
        st.male.list(GroomCategory::EyebrowColor).len(),
        st.male.list(GroomCategory::Eyelashes).len(),
        st.male.list(GroomCategory::Fingernails).len(),
        st.male.list(GroomCategory::Toenails).len(),
        st.male.list(GroomCategory::Earrings).len(),
        st.male.list(GroomCategory::PiercingsNose).len(),
        st.male.list(GroomCategory::PiercingsLip).len(),
        st.male.list(GroomCategory::PiercingsBrowL).len(),
        st.male.list(GroomCategory::PiercingsBrowR).len(),
        st.male.list(GroomCategory::PiercingsUpperEarR).len(),
        st.male.list(GroomCategory::TeethGrills).len(),
        st.male.list(GroomCategory::ChestHair).len(),
        st.male.list(GroomCategory::LegHair).len(),
        st.male.list(GroomCategory::FullBodyHair).len(),
        st.male.list(GroomCategory::TattooHead).len(),
        st.male.list(GroomCategory::TattooLeftArm).len(),
        st.male.list(GroomCategory::TattooRightArm).len(),
        st.male.list(GroomCategory::TattooHands).len(),
        st.male.list(GroomCategory::TattooChest).len(),
        st.male.list(GroomCategory::TattooBack).len(),
        st.male.list(GroomCategory::TattooLeftLeg).len(),
        st.male.list(GroomCategory::TattooRightLeg).len(),
    );
}

fn base_options<'a>(st: &'a HairMakeupState, cat: GroomCategory) -> &'a [StyleOption] {
    if st.active_is_male {
        st.male.list(cat)
    } else {
        st.female.list(cat)
    }
}

fn prepend_opt(st: &HairMakeupState, cat: GroomCategory) -> Option<&StyleOption> {
    st.prepends.get(&cat)
}

fn total_options(st: &HairMakeupState, cat: GroomCategory) -> usize {
    base_options(st, cat).len() + usize::from(prepend_opt(st, cat).is_some())
}

fn get_option(st: &HairMakeupState, cat: GroomCategory, idx: usize) -> Option<&StyleOption> {
    if let Some(pre) = prepend_opt(st, cat) {
        if idx == 0 {
            return Some(pre);
        }
        base_options(st, cat).get(idx - 1)
    } else {
        base_options(st, cat).get(idx)
    }
}

fn idx_val(st: &HairMakeupState, cat: GroomCategory) -> usize {
    st.indices.get(&cat).copied().unwrap_or(0)
}

fn set_idx(st: &mut HairMakeupState, cat: GroomCategory, val: usize) {
    st.indices.insert(cat, val);
}

fn sync_single_slot(st: &mut HairMakeupState, cat: GroomCategory, worn: &[WornPiece], slots: &[u32], prepend_if_missing: bool) {
    if let Some(p) = worn.iter().find(|p| slots.contains(&p.slot)) {
        let p_var = if p.variant != 0 { p.variant } else { BASE_VARIANT };
        let opts = base_options(st, cat);
        // Prefer exact `(item, variant)` match (important for LipGloss with 5 variants per item!),
        // falling back to item match.
        let pos = opts
            .iter()
            .position(|o| {
                (o.item == p.item && o.variant == p_var)
                    || o.leaf_pieces.iter().any(|&(it, v, _)| it == p.item && v == p_var)
            })
            .or_else(|| {
                opts.iter().position(|o| {
                    o.item == p.item || o.leaf_pieces.iter().any(|&(it, _, _)| it == p.item)
                })
            });
        if let Some(idx) = pos {
            set_idx(st, cat, idx);
        } else if prepend_if_missing {
            let lbl = wardrobe_studio::lookup_game_text(p.item)
                .map(|s| sanitize_scaleform_label(&s))
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| "Current".to_string());
            st.prepends.insert(
                cat,
                StyleOption {
                    label: lbl,
                    item: p.item,
                    variant: p_var,
                    leaf_pieces: vec![(p.item, p_var, p.slot)],
                },
            );
            set_idx(st, cat, 0);
        } else {
            set_idx(st, cat, 0);
        }
    } else {
        set_idx(st, cat, 0);
    }
}

fn sync_tattoo_zone(st: &mut HairMakeupState, cat: GroomCategory, worn: &[WornPiece]) {
    let opts = base_options(st, cat);
    let mut matched = None;
    for p in worn {
        if p.item == 0 {
            continue;
        }
        let p_var = if p.variant != 0 { p.variant } else { BASE_VARIANT };
        if let Some(pos) = opts.iter().position(|o| {
            o.item != 0
                && ((o.item == p.item && o.variant == p_var)
                    || o.leaf_pieces.iter().any(|&(it, v, _)| it == p.item && v == p_var))
        }) {
            matched = Some(pos);
            break;
        }
        if let Some(pos) = opts.iter().position(|o| {
            o.item != 0
                && (o.item == p.item || o.leaf_pieces.iter().any(|&(it, _, _)| it == p.item))
        }) {
            matched = Some(pos);
            break;
        }
    }
    set_idx(st, cat, matched.unwrap_or(0));
}

fn sync_all_from_worn(st: &mut HairMakeupState, worn: &[WornPiece], allow_prepends: bool) {
    if allow_prepends {
        st.prepends.clear();
    }
    sync_single_slot(st, GroomCategory::Hairstyle, worn, &[SLOT_HAIR], allow_prepends);
    sync_single_slot(st, GroomCategory::HairColor, worn, &[SLOT_HAIRCOLOR], allow_prepends);
    sync_single_slot(st, GroomCategory::Eyeshadow, worn, &[SLOT_MAKEUP_EYESHADOW], false);
    sync_single_slot(st, GroomCategory::Eyeliner, worn, &[SLOT_MAKEUP_EYELINER], false);
    sync_single_slot(st, GroomCategory::FaceMakeup, worn, &[SLOT_MAKEUP_FACEFULL], false);
    sync_single_slot(st, GroomCategory::Blush, worn, &[SLOT_MAKEUP_BLUSH], false);
    sync_single_slot(st, GroomCategory::Lips, worn, &[SLOT_MAKEUP_LIPSTICK], false);
    sync_single_slot(st, GroomCategory::LipGloss, worn, &[SLOT_MAKEUP_LIP_FINISH], false);
    sync_single_slot(st, GroomCategory::LipLiner, worn, &[SLOT_MAKEUP_LIP_LINER], false);
    sync_single_slot(st, GroomCategory::Eyebrows, worn, &[SLOT_MAKEUP_BROWS, SLOT_BROWS], false);
    sync_single_slot(st, GroomCategory::EyebrowColor, worn, &[SLOT_BROWS_COLOR], false);
    sync_single_slot(st, GroomCategory::Eyelashes, worn, &[SLOT_MAKEUP_LASHES, SLOT_LASHES], false);
    sync_single_slot(
        st,
        GroomCategory::EyelashColor,
        worn,
        &[SLOT_LASHES_COLOR, SLOT_MAKEUP_LASHES_COLOR],
        false,
    );
    sync_single_slot(st, GroomCategory::Fingernails, worn, &[SLOT_FINGERNAILS], false);
    sync_single_slot(st, GroomCategory::Toenails, worn, &[SLOT_TOENAILS], false);
    sync_single_slot(st, GroomCategory::FacialHair, worn, &[SLOT_BEARD], allow_prepends);
    sync_single_slot(
        st,
        GroomCategory::FacialHairColor,
        worn,
        &[SLOT_BEARDCOLOR, SLOT_HAIRCOLOR],
        false,
    );
    sync_single_slot(
        st,
        GroomCategory::Earrings,
        worn,
        &[SLOT_PIERCING_COMBO, SLOT_PIERCING_EARLOBES],
        false,
    );
    sync_single_slot(st, GroomCategory::PiercingsUpperEarL, worn, &[SLOT_PIERCING_UPPER_EAR_L], false);
    sync_single_slot(st, GroomCategory::PiercingsUpperEarR, worn, &[SLOT_PIERCING_UPPER_EAR_R], false);
    sync_single_slot(st, GroomCategory::PiercingsNose, worn, &[SLOT_PIERCING_NOSE], false);
    sync_single_slot(st, GroomCategory::PiercingsLip, worn, &[SLOT_PIERCING_LIP], false);
    sync_single_slot(st, GroomCategory::PiercingsBrowL, worn, &[SLOT_PIERCING_BROW_L], false);
    sync_single_slot(st, GroomCategory::PiercingsBrowR, worn, &[SLOT_PIERCING_BROW_R], false);
    sync_single_slot(st, GroomCategory::TeethGrills, worn, &[SLOT_TEETH_GRILLS], false);
    sync_single_slot(st, GroomCategory::SkinTone, worn, &[SLOT_SKINTONE], false);
    if st.active_is_male {
        sync_single_slot(st, GroomCategory::ChestHair, worn, &[SLOT_CHEST_HAIR], false);
        sync_single_slot(st, GroomCategory::LegHair, worn, &[SLOT_LEG_HAIR], false);
        sync_single_slot(st, GroomCategory::FullBodyHair, worn, &[SLOT_FULL_BODY_HAIR], false);
    }
    for &tcat in TATTOO_CATEGORIES {
        sync_tattoo_zone(st, tcat, worn);
    }

    // Match full Makeup Preset (Female)
    let worn_makeup: Vec<(u32, u32, u32)> = worn
        .iter()
        .filter(|p| MAKEUP_PRESET_SLOTS.contains(&p.slot))
        .map(|p| (p.item, if p.variant != 0 { p.variant } else { BASE_VARIANT }, p.slot))
        .collect();
    if worn_makeup.is_empty() {
        set_idx(st, GroomCategory::MakeupPreset, 0);
    } else if let Some(pos) = base_options(st, GroomCategory::MakeupPreset).iter().position(|o| {
        o.item != 0
            && !o.leaf_pieces.is_empty()
            && worn_makeup
                .iter()
                .all(|&(it, _, _)| o.leaf_pieces.iter().any(|&(oi, _, _)| oi == it))
    }) {
        set_idx(st, GroomCategory::MakeupPreset, pos);
    } else if allow_prepends {
        st.prepends.insert(
            GroomCategory::MakeupPreset,
            StyleOption {
                label: "Custom".to_string(),
                item: worn_makeup[0].0,
                variant: worn_makeup[0].1,
                leaf_pieces: worn_makeup,
            },
        );
        set_idx(st, GroomCategory::MakeupPreset, 0);
    } else {
        set_idx(st, GroomCategory::MakeupPreset, 0);
    }
}

/// Called when the player enters the native Wardrobe `"Body Studio"` tab.
pub fn on_enter_body_tab(slot: CharacterSlot) {
    let worn = rva::local_player_ped()
        .map(wardrobe_naked::worn_pieces)
        .unwrap_or_default();

    with_state(|st| {
        ensure_catalog_loaded(st);
        st.active_is_male = slot.is_male();
        st.initial_worn = worn.clone();
        st.last_applied.clear();
        st.pending = None;
        st.retries = 0;
        for &cat in ALL_CATEGORIES {
            st.indices.insert(cat, 0);
        }
        sync_all_from_worn(st, &worn, true);
    });
}

pub fn format_label(cat: GroomCategory) -> String {
    let prefix = match cat {
        GroomCategory::Hairstyle => "Hairstyle",
        GroomCategory::HairColor => "Hair Color",
        GroomCategory::SkinTone => "Skin Tone",
        GroomCategory::MakeupPreset => "Makeup Preset",
        GroomCategory::Eyeshadow => "Eyeshadow",
        GroomCategory::Eyeliner => "Eyeliner",
        GroomCategory::FaceMakeup => "Face Makeup",
        GroomCategory::Blush => "Blush",
        GroomCategory::Lips => "Lips",
        GroomCategory::LipGloss => "Lip Gloss",
        GroomCategory::LipLiner => "Lip Liner",
        GroomCategory::Eyebrows => "Eyebrows",
        GroomCategory::EyebrowColor => "Eyebrow Color",
        GroomCategory::Eyelashes => "Eyelashes",
        GroomCategory::EyelashColor => "Eyelash Color",
        GroomCategory::Fingernails => "Fingernails",
        GroomCategory::Toenails => "Toenails",
        GroomCategory::FacialHair => "Facial Hair",
        GroomCategory::FacialHairColor => "Facial Hair Color",
        GroomCategory::Earrings => "Earrings",
        GroomCategory::PiercingsUpperEarL => "Upper Ear (Left)",
        GroomCategory::PiercingsUpperEarR => "Upper Ear (Right)",
        GroomCategory::PiercingsNose => "Nose Piercing",
        GroomCategory::PiercingsLip => "Lip Piercing",
        GroomCategory::PiercingsBrowL => "Eyebrow Piercing (L)",
        GroomCategory::PiercingsBrowR => "Eyebrow Piercing (R)",
        GroomCategory::TeethGrills => "Teeth / Grills",
        GroomCategory::ChestHair => "Chest Hair",
        GroomCategory::LegHair => "Leg Hair",
        GroomCategory::FullBodyHair => "Full Body Hair",
        GroomCategory::TattooHead => "Head / Neck Tattoo",
        GroomCategory::TattooLeftArm => "Left Arm Tattoo",
        GroomCategory::TattooRightArm => "Right Arm Tattoo",
        GroomCategory::TattooHands => "Hand / Finger Tattoo",
        GroomCategory::TattooChest => "Chest / Stomach Tattoo",
        GroomCategory::TattooBack => "Back Tattoo",
        GroomCategory::TattooLeftLeg => "Left Leg Tattoo",
        GroomCategory::TattooRightLeg => "Right Leg Tattoo",
    };
    with_state(|st| {
        let count = total_options(st, cat);
        if count == 0 {
            return format!("{prefix}: Loading...");
        }
        let idx = idx_val(st, cat).min(count - 1);
        let name = get_option(st, cat, idx)
            .map(|o| o.label.as_str())
            .unwrap_or("Default");
        format!("{prefix}: {name} ({}/{count})", idx + 1)
    })
}

pub fn step(cat: GroomCategory, dir: f32, now_ms: u64) {
    with_state(|st| {
        ensure_catalog_loaded(st);
        let count = total_options(st, cat);
        if count <= 1 {
            return;
        }
        let delta = if dir >= 0.0 { 1isize } else { -1isize };
        let cur = idx_val(st, cat) as isize;
        let next = (cur + delta).rem_euclid(count as isize) as usize;
        set_idx(st, cat, next);
        st.retries = 0;
        st.pending = Some(PendingGroomApply::SetOption {
            cat,
            run_after_ms: now_ms.saturating_add(75),
        });
    });
}

pub fn reset_category(cat: GroomCategory, now_ms: u64) {
    with_state(|st| {
        st.retries = 0;
        st.pending = Some(PendingGroomApply::RestoreCategory {
            cat,
            run_after_ms: now_ms,
        });
    });
}

/// Selects a specific native `SLOT_SKINTONE` (`0x2B7F_9BC8`) item hash (or `0` for `"Default"`)
/// so changing `Ethnicity / Race` automatically applies a natural matching whole-body skin tone
/// while keeping the `Skin Tone` row in sync and freely adjustable afterward.
pub fn select_skin_tone_item(item_hash: u32, now_ms: u64) {
    with_state(|st| {
        ensure_catalog_loaded(st);
        let opts = base_options(st, GroomCategory::SkinTone);
        if opts.is_empty() {
            return;
        }
        let target_idx = if item_hash == 0 {
            0
        } else if let Some(pos) = opts.iter().position(|o| o.item == item_hash) {
            pos
        } else {
            return;
        };
        set_idx(st, GroomCategory::SkinTone, target_idx);
        st.retries = 0;
        st.pending = Some(PendingGroomApply::SetOption {
            cat: GroomCategory::SkinTone,
            run_after_ms: now_ms.saturating_add(50),
        });
    });
}

/// Each independent category clears ONLY its own single slot(s), so Eyeshadow, Eyeliner,
/// FaceMakeup, Blush, Lips, LipGloss, LipLiner, Eyebrows, Eyelashes, Fingernails, and Toenails
/// can be mixed and matched freely without ever clobbering one another!
fn target_slots_for_category(cat: GroomCategory) -> &'static [u32] {
    match cat {
        GroomCategory::Hairstyle => &[SLOT_HAIR],
        GroomCategory::HairColor => &[SLOT_HAIRCOLOR],
        GroomCategory::SkinTone => &[SLOT_SKINTONE],
        GroomCategory::MakeupPreset => MAKEUP_PRESET_SLOTS,
        GroomCategory::Eyeshadow => &[SLOT_MAKEUP_EYESHADOW],
        GroomCategory::Eyeliner => &[SLOT_MAKEUP_EYELINER],
        GroomCategory::FaceMakeup => &[SLOT_MAKEUP_FACEFULL],
        GroomCategory::Blush => &[SLOT_MAKEUP_BLUSH],
        GroomCategory::Lips => &[SLOT_MAKEUP_LIPSTICK],
        GroomCategory::LipGloss => &[SLOT_MAKEUP_LIP_FINISH],
        GroomCategory::LipLiner => &[SLOT_MAKEUP_LIP_LINER],
        GroomCategory::Eyebrows => &[SLOT_MAKEUP_BROWS, SLOT_BROWS],
        GroomCategory::EyebrowColor => &[SLOT_BROWS_COLOR],
        GroomCategory::Eyelashes => &[SLOT_MAKEUP_LASHES, SLOT_LASHES],
        GroomCategory::EyelashColor => &[SLOT_LASHES_COLOR, SLOT_MAKEUP_LASHES_COLOR],
        GroomCategory::Fingernails => &[SLOT_FINGERNAILS],
        GroomCategory::Toenails => &[SLOT_TOENAILS],
        GroomCategory::FacialHair => &[SLOT_BEARD],
        GroomCategory::FacialHairColor => &[],
        GroomCategory::Earrings => &[SLOT_PIERCING_COMBO, SLOT_PIERCING_EARLOBES],
        GroomCategory::PiercingsUpperEarL => &[SLOT_PIERCING_UPPER_EAR_L],
        GroomCategory::PiercingsUpperEarR => &[SLOT_PIERCING_UPPER_EAR_R],
        GroomCategory::PiercingsNose => &[SLOT_PIERCING_NOSE],
        GroomCategory::PiercingsLip => &[SLOT_PIERCING_LIP],
        GroomCategory::PiercingsBrowL => &[SLOT_PIERCING_BROW_L],
        GroomCategory::PiercingsBrowR => &[SLOT_PIERCING_BROW_R],
        GroomCategory::TeethGrills => &[SLOT_TEETH_GRILLS],
        GroomCategory::ChestHair => &[SLOT_CHEST_HAIR],
        GroomCategory::LegHair => &[SLOT_LEG_HAIR],
        GroomCategory::FullBodyHair => &[SLOT_FULL_BODY_HAIR],
        GroomCategory::TattooHead
        | GroomCategory::TattooLeftArm
        | GroomCategory::TattooRightArm
        | GroomCategory::TattooHands
        | GroomCategory::TattooChest
        | GroomCategory::TattooBack
        | GroomCategory::TattooLeftLeg
        | GroomCategory::TattooRightLeg => &[],
    }
}

const ALL_GROOMING_SLOTS: &[u32] = &[
    SLOT_HAIR,
    SLOT_HAIRCOLOR,
    SLOT_BEARD,
    SLOT_BEARDCOLOR,
    SLOT_MAKEUP_FACEFULL,
    SLOT_MAKEUP_LIP_FINISH,
    SLOT_MAKEUP_LIP_LINER,
    SLOT_MAKEUP_LIPSTICK,
    SLOT_MAKEUP_EYESHADOW,
    SLOT_MAKEUP_EYELINER,
    SLOT_MAKEUP_BLUSH,
    SLOT_MAKEUP_BROWS,
    SLOT_BROWS,
    SLOT_BROWS_COLOR,
    SLOT_MAKEUP_LASHES,
    SLOT_LASHES,
    SLOT_LASHES_COLOR,
    SLOT_MAKEUP_LASHES_COLOR,
    SLOT_FINGERNAILS,
    SLOT_TOENAILS,
    SLOT_MAKEUP_LEGACY_1,
    SLOT_MAKEUP_LEGACY_2,
    SLOT_MAKEUP_LEGACY_3,
    SLOT_PIERCING_COMBO,
    SLOT_PIERCING_EARLOBES,
    SLOT_PIERCING_UPPER_EAR_L,
    SLOT_PIERCING_UPPER_EAR_R,
    SLOT_PIERCING_NOSE,
    SLOT_PIERCING_LIP,
    SLOT_PIERCING_BROW_L,
    SLOT_PIERCING_BROW_R,
    SLOT_TEETH_GRILLS,
    SLOT_SKINTONE,
    SLOT_CHEST_HAIR,
    SLOT_LEG_HAIR,
];

const FACE_GROOMING_SLOTS: &[u32] = &[
    SLOT_HAIR,
    SLOT_HAIRCOLOR,
    SLOT_SKINTONE,
    SLOT_BEARD,
    SLOT_BEARDCOLOR,
    SLOT_MAKEUP_FACEFULL,
    SLOT_MAKEUP_LIP_FINISH,
    SLOT_MAKEUP_LIP_LINER,
    SLOT_MAKEUP_LIPSTICK,
    SLOT_MAKEUP_EYESHADOW,
    SLOT_MAKEUP_EYELINER,
    SLOT_MAKEUP_BLUSH,
    SLOT_MAKEUP_BROWS,
    SLOT_BROWS,
    SLOT_BROWS_COLOR,
    SLOT_MAKEUP_LASHES,
    SLOT_LASHES,
    SLOT_LASHES_COLOR,
    SLOT_MAKEUP_LASHES_COLOR,
    SLOT_FINGERNAILS,
    SLOT_TOENAILS,
    SLOT_MAKEUP_LEGACY_1,
    SLOT_MAKEUP_LEGACY_2,
    SLOT_MAKEUP_LEGACY_3,
    SLOT_PIERCING_COMBO,
    SLOT_PIERCING_EARLOBES,
    SLOT_PIERCING_UPPER_EAR_L,
    SLOT_PIERCING_UPPER_EAR_R,
    SLOT_PIERCING_NOSE,
    SLOT_PIERCING_LIP,
    SLOT_PIERCING_BROW_L,
    SLOT_PIERCING_BROW_R,
    SLOT_TEETH_GRILLS,
];

fn is_saved_grooming_slot(slot: u32, is_male: bool, tattoo_slots: &[u32]) -> bool {
    ALL_GROOMING_SLOTS.contains(&slot)
        || (is_male && slot == SLOT_FULL_BODY_HAIR)
        || tattoo_slots.contains(&slot)
}

fn is_saved_face_grooming_piece(slot: u32, item: u32, head_tattoo_items: &HashSet<u32>) -> bool {
    FACE_GROOMING_SLOTS.contains(&slot) || (item != 0 && head_tattoo_items.contains(&item))
}

fn head_tattoo_items() -> HashSet<u32> {
    with_state(|st| {
        st.tattoo_zone_items
            .get(&GroomCategory::TattooHead)
            .cloned()
            .unwrap_or_default()
    })
}

fn all_dynamic_tattoo_slots() -> Vec<u32> {
    with_state(|st| {
        let mut v = Vec::new();
        for slots in st.tattoo_zone_slots.values() {
            for &sl in slots {
                if !v.contains(&sl) {
                    v.push(sl);
                }
            }
        }
        v
    })
}

fn parse_hex_u32(s: &str) -> Option<u32> {
    let t = s.trim();
    let hex = t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")).unwrap_or(t);
    u32::from_str_radix(hex, 16).ok()
}

/// Captures the active protagonist's currently worn grooming pieces (hair, hair color, makeup,
/// lips, brows, lashes, nails, piercings, grills, tattoos, facial & male body hair) for storage
/// inside a custom `BodyPreset`.
#[allow(dead_code)]
pub fn capture_current_grooming() -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    let Some(ped) = rva::local_player_ped() else {
        return out;
    };
    let is_male = rva::identify_ped(ped).map(|s| s.is_male()).unwrap_or(false);
    let tat_slots = all_dynamic_tattoo_slots();
    let worn = wardrobe_naked::worn_pieces(ped);
    for p in worn {
        if is_saved_grooming_slot(p.slot, is_male, &tat_slots) && p.item != 0 {
            let var = if p.variant != 0 { p.variant } else { BASE_VARIANT };
            out.insert(format!("{:#010x}", p.slot), format!("{:#010x}:{var:#010x}", p.item));
        }
    }
    out
}

/// Captures the active protagonist's currently worn head/face grooming pieces (hair, hair color,
/// facial hair, makeup, lips, brows, lashes, nails, earrings, face/ear piercings, teeth grills,
/// and head tattoos — intentionally excluding body tattoos & chest/leg hair) for storage inside
/// an independent `FacePreset`.
pub fn capture_current_face_grooming() -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    let Some(ped) = rva::local_player_ped() else {
        return out;
    };
    let head_tats = head_tattoo_items();
    let worn = wardrobe_naked::worn_pieces(ped);
    for p in worn {
        if is_saved_face_grooming_piece(p.slot, p.item, &head_tats) && p.item != 0 {
            let var = if p.variant != 0 { p.variant } else { BASE_VARIANT };
            out.insert(format!("{:#010x}", p.slot), format!("{:#010x}:{var:#010x}", p.item));
        }
    }
    out
}

/// Queues an atomic apply of a saved `FacePreset.grooming` snapshot onto both the player ped and
/// the Safehouse Wardrobe preview clone ped without stripping upper/lower body tattoos or body hair.
pub fn apply_saved_face_grooming(saved: &BTreeMap<String, String>, now_ms: u64) {
    if saved.is_empty() {
        return;
    }
    let head_tats = head_tattoo_items();
    let mut pieces = Vec::new();
    for (k, v) in saved {
        let Some(slot) = parse_hex_u32(k) else { continue };
        let mut parts = v.split(':');
        let Some(item) = parts.next().and_then(parse_hex_u32) else {
            continue;
        };
        if !is_saved_face_grooming_piece(slot, item, &head_tats) {
            continue;
        }
        let var = parts
            .next()
            .and_then(parse_hex_u32)
            .filter(|&x| x != 0)
            .unwrap_or(BASE_VARIANT);
        if item != 0 {
            pieces.push((item, var, slot));
        }
    }
    if pieces.is_empty() {
        return;
    }
    with_state(|st| {
        st.retries = 0;
        st.pending = Some(PendingGroomApply::ApplySnapshot {
            pieces,
            face_only: true,
            run_after_ms: now_ms,
        });
    });
}

/// Queues an atomic apply of a saved `BodyPreset.grooming` snapshot onto both the player ped and
/// the Safehouse Wardrobe preview clone ped.
#[allow(dead_code)]
pub fn apply_saved_grooming(saved: &BTreeMap<String, String>, now_ms: u64) {
    if saved.is_empty() {
        return;
    }
    let is_male = rva::local_player_ped()
        .and_then(rva::identify_ped)
        .map(|s| s.is_male())
        .unwrap_or(false);
    let tat_slots = all_dynamic_tattoo_slots();
    let mut pieces = Vec::new();
    for (k, v) in saved {
        let Some(slot) = parse_hex_u32(k) else { continue };
        if !is_saved_grooming_slot(slot, is_male, &tat_slots) {
            continue;
        }
        let mut parts = v.split(':');
        let Some(item) = parts.next().and_then(parse_hex_u32) else {
            continue;
        };
        let var = parts
            .next()
            .and_then(parse_hex_u32)
            .filter(|&x| x != 0)
            .unwrap_or(BASE_VARIANT);
        if item != 0 {
            pieces.push((item, var, slot));
        }
    }
    if pieces.is_empty() {
        return;
    }
    with_state(|st| {
        st.retries = 0;
        st.pending = Some(PendingGroomApply::ApplySnapshot {
            pieces,
            face_only: false,
            run_after_ms: now_ms,
        });
    });
}

/// Script-thread tick: executes queued atomic grooming changes safely under `RVA_NATIVES_LOCK`
/// on BOTH the real player ped AND the Safehouse Wardrobe preview clone ped.
pub fn tick(now_ms: u64) {
    let snapshot_job = with_state(|st| match &st.pending {
        Some(PendingGroomApply::ApplySnapshot {
            pieces,
            face_only,
            run_after_ms,
        }) if now_ms >= *run_after_ms => Some((pieces.clone(), *face_only)),
        _ => None,
    });
    if let Some((pieces, face_only)) = snapshot_job {
        let targets = wardrobe_naked::target_peds_for_player();
        if targets.is_empty() {
            with_state(|st| st.pending = None);
            return;
        }
        let mut applied_peds = 0usize;
        let mut any_err: Option<u8> = None;
        let head_tat_items = if face_only { head_tattoo_items() } else { HashSet::new() };
        let all_tat_slots = if face_only { Vec::new() } else { all_dynamic_tattoo_slots() };
        for (ped, slot) in &targets {
            let is_male = slot.is_male();
            let cur = wardrobe_naked::worn_pieces(*ped);
            let mut steps = Vec::new();
            let mut removed = HashSet::new();
            // Clear existing grooming pieces whose slot differs or whose item/variant differs.
            for p in &cur {
                let in_scope = if face_only {
                    is_saved_face_grooming_piece(p.slot, p.item, &head_tat_items)
                } else {
                    is_saved_grooming_slot(p.slot, is_male, &all_tat_slots)
                };
                if !in_scope {
                    continue;
                }
                let p_var = if p.variant != 0 { p.variant } else { BASE_VARIANT };
                let keep = pieces
                    .iter()
                    .any(|&(it, v, sl)| sl == p.slot && it == p.item && v == p_var);
                if !keep && removed.insert(p.item) {
                    steps.push(Step {
                        item: p.item,
                        variant: p.variant,
                        add: false,
                    });
                }
            }
            for &(it, var, sl) in &pieces {
                let v = resolve_valid_variant(it, var).unwrap_or(BASE_VARIANT);
                let already = cur.iter().any(|p| {
                    p.slot == sl
                        && p.item == it
                        && (if p.variant != 0 { p.variant } else { BASE_VARIANT }) == v
                });
                if !already || matches!(sl, SLOT_HAIR | SLOT_BROWS | SLOT_LASHES | SLOT_BEARD) {
                    steps.push(Step {
                        item: it,
                        variant: v,
                        add: true,
                    });
                }
            }
            // If the snapshot doesn't specify a custom Skin Tone, restore any stock `SLOT_SKINTONE`
            // worn when entering Body Studio (e.g. Mandy/Vicky's base tone) and clear the override.
            let snap_skin_item = pieces
                .iter()
                .find(|&&(_, _, sl)| sl == SLOT_SKINTONE)
                .map(|&(it, _, _)| it);
            if snap_skin_item.is_none() {
                let orig_skin: Vec<WornPiece> = with_state(|st| {
                    st.initial_worn
                        .iter()
                        .copied()
                        .filter(|w| w.slot == SLOT_SKINTONE)
                        .collect()
                });
                for p in orig_skin {
                    let v = resolve_valid_variant(p.item, p.variant).unwrap_or(BASE_VARIANT);
                    steps.push(Step {
                        item: p.item,
                        variant: v,
                        add: true,
                    });
                }
            }
            if let Some((_, sl_char)) = targets.first() {
                let tone_h = snap_skin_item.and_then(item_def_skin_tone_hash).unwrap_or(0);
                body_details::set_user_skin_tone(*sl_char, tone_h);
            }
            if steps.is_empty() {
                applied_peds += 1;
                continue;
            }
            match wardrobe_naked::apply_pieces_locked(*ped, &steps) {
                Ok(()) => applied_peds += 1,
                Err(code) => any_err = Some(code),
            }
        }
        if let Some(code) = any_err {
            with_state(|st| {
                st.retries += 1;
                if st.retries >= 5 {
                    tracing::warn!("vi_body [hair_makeup]: failed applying saved grooming snapshot (err={code})");
                    st.pending = None;
                    st.retries = 0;
                } else if let Some(PendingGroomApply::ApplySnapshot { run_after_ms, .. }) = &mut st.pending {
                    *run_after_ms = now_ms.saturating_add(160);
                }
            });
        } else {
            let mut merged_worn: Vec<WornPiece> = pieces
                .iter()
                .map(|&(item, variant, slot)| WornPiece { item, variant, slot })
                .collect();
            // Preserve live non-face pieces (Arm/Hand/Chest/Back/Leg tattoos & body hair) in UI sync
            // when loading a Face Preset so body tattoo sliders keep showing what's worn.
            if face_only {
                if let Some((ped, _)) = targets.first() {
                    for p in wardrobe_naked::worn_pieces(*ped) {
                        if !is_saved_face_grooming_piece(p.slot, p.item, &head_tat_items)
                            && !merged_worn.iter().any(|m| m.item == p.item && m.slot == p.slot)
                        {
                            merged_worn.push(p);
                        }
                    }
                }
            }
            with_state(|st| {
                sync_all_from_worn(st, &merged_worn, false);
                st.pending = None;
                st.retries = 0;
            });
            tracing::info!(
                "vi_body [hair_makeup]: applied saved grooming snapshot ({} piece(s)) on {applied_peds}/{} ped(s)",
                pieces.len(),
                targets.len()
            );
            wardrobe_studio::refresh_all_labels(now_ms);
        }
        return;
    }

    let job = with_state(|st| match st.pending {
        Some(PendingGroomApply::SetOption { cat, run_after_ms }) if now_ms >= run_after_ms => {
            let opt = get_option(st, cat, idx_val(st, cat)).cloned();
            let orig_strand: Vec<WornPiece> = match cat {
                GroomCategory::Eyebrows => st
                    .initial_worn
                    .iter()
                    .copied()
                    .filter(|w| w.slot == SLOT_BROWS)
                    .collect(),
                GroomCategory::Eyelashes => st
                    .initial_worn
                    .iter()
                    .copied()
                    .filter(|w| w.slot == SLOT_LASHES)
                    .collect(),
                GroomCategory::SkinTone => st
                    .initial_worn
                    .iter()
                    .copied()
                    .filter(|w| w.slot == SLOT_SKINTONE)
                    .collect(),
                _ => Vec::new(),
            };
            Some((cat, opt, None, orig_strand))
        }
        Some(PendingGroomApply::RestoreCategory { cat, run_after_ms }) if now_ms >= run_after_ms => {
            let orig: Vec<WornPiece> = if is_tattoo_category(cat) {
                let zone_items = st.tattoo_zone_items.get(&cat);
                st.initial_worn
                    .iter()
                    .copied()
                    .filter(|w| zone_items.is_some_and(|set| set.contains(&w.item)))
                    .collect()
            } else {
                let slots = target_slots_for_category(cat);
                st.initial_worn
                    .iter()
                    .copied()
                    .filter(|w| slots.contains(&w.slot))
                    .collect()
            };
            Some((cat, None, Some(orig), Vec::new()))
        }
        _ => None,
    });
    let Some((cat, opt_opt, restore_opt, orig_strand)) = job else {
        return;
    };
    let targets = wardrobe_naked::target_peds_for_player();
    if targets.is_empty() {
        with_state(|st| st.pending = None);
        return;
    }

    let clear_slots = target_slots_for_category(cat);
    let mut slots_to_clear: Vec<u32> = if matches!(cat, GroomCategory::Eyebrows | GroomCategory::Eyelashes) {
        // Never wipe 3D strand eyebrows (`SLOT_BROWS`) when selecting a flat brow-makeup tint
        // (`SLOT_MAKEUP_BROWS`), or vice versa — only replace the slot(s) owned by the chosen option!
        if let Some(opt) = &opt_opt {
            if opt.item != 0 && !opt.leaf_pieces.is_empty() {
                opt.leaf_pieces.iter().map(|&(_, _, sl)| sl).collect()
            } else {
                clear_slots.to_vec()
            }
        } else {
            clear_slots.to_vec()
        }
    } else {
        clear_slots.to_vec()
    };
    // For anatomical tattoo zones, clear ONLY worn items belonging to THAT specific zone's
    // catalog (never wiping other zones that share a boundary `ItemDef` slot hash!).
    let tattoo_items_to_clear: HashSet<u32> = if is_tattoo_category(cat) {
        with_state(|st| st.tattoo_zone_items.get(&cat).cloned().unwrap_or_default())
    } else {
        HashSet::new()
    };
    if cat == GroomCategory::MakeupPreset {
        with_state(|st| {
            for o in st.female.list(GroomCategory::MakeupPreset) {
                for &(_, _, sl) in &o.leaf_pieces {
                    if !slots_to_clear.contains(&sl) {
                        slots_to_clear.push(sl);
                    }
                }
            }
        });
    }
    if let Some(opt) = &opt_opt {
        for &(_, _, sl) in &opt.leaf_pieces {
            if !slots_to_clear.contains(&sl) {
                slots_to_clear.push(sl);
            }
        }
    }

    let prev_applied = with_state(|st| st.last_applied.get(&cat).cloned());
    let mut applied_peds = 0usize;
    let mut total_steps = 0usize;
    let mut any_err: Option<u8> = None;
    let mut prev_missing_logged = false;

    for (ped, char_slot) in &targets {
        if cat == GroomCategory::SkinTone {
            let tone_h = opt_opt
                .as_ref()
                .filter(|o| o.item != 0)
                .and_then(|o| item_def_skin_tone_hash(o.item))
                .unwrap_or(0);
            body_details::set_user_skin_tone(*char_slot, tone_h);
        }
        let cur = wardrobe_naked::worn_pieces(*ped);
        let mut steps: Vec<Step> = Vec::new();
        let mut removed_items: HashSet<u32> = HashSet::new();

        if let Some((prev_ids, prev_ms)) = &prev_applied {
            if !prev_missing_logged && now_ms.saturating_sub(*prev_ms) >= 300 {
                for &pit in prev_ids {
                    if pit != 0 && !cur.iter().any(|p| p.item == pit) {
                        tracing::warn!(
                            "vi_body [hair_makeup]: previous {cat:?} item {pit:#010x} was NOT present in CPedVariation after {}ms",
                            now_ms.saturating_sub(*prev_ms)
                        );
                        prev_missing_logged = true;
                    }
                }
            }
        }

        if let Some(opt) = &opt_opt {
            for p in &cur {
                let matches_zone = if is_tattoo_category(cat) {
                    tattoo_items_to_clear.contains(&p.item) || slots_to_clear.contains(&p.slot)
                } else {
                    slots_to_clear.contains(&p.slot)
                };
                if matches_zone && removed_items.insert(p.item) {
                    steps.push(Step {
                        item: p.item,
                        variant: p.variant,
                        add: false,
                    });
                }
            }
            // Also remove any previous in-flight item for this category if rapid scrolling fired
            // before the prior async compose finished committing into `CPedVariation`.
            if let Some((prev_ids, _)) = &prev_applied {
                for &pit in prev_ids {
                    if pit != 0
                        && !opt.leaf_pieces.iter().any(|&(it, _, _)| it == pit)
                        && removed_items.insert(pit)
                    {
                        steps.push(Step {
                            item: pit,
                            variant: BASE_VARIANT,
                            add: false,
                        });
                    }
                }
            }
            if opt.item != 0 {
                // CRITICAL FIX: use `!opt.leaf_pieces.is_empty()` (NOT `len() > 1`) so 1-piece
                // `OutfitDef`s always submit their resolved leaf `(item, valid_variant)` instead
                // of the `OutfitDef` hash + shop tag!
                if !opt.leaf_pieces.is_empty() {
                    for &(it, var, _) in &opt.leaf_pieces {
                        let v = resolve_valid_variant(it, var).unwrap_or(BASE_VARIANT);
                        steps.push(Step {
                            item: it,
                            variant: v,
                            add: true,
                        });
                    }
                } else if let Some(v) = resolve_valid_variant(opt.item, opt.variant) {
                    steps.push(Step {
                        item: opt.item,
                        variant: v,
                        add: true,
                    });
                }
                // When changing strand-hair color categories, re-submit the currently worn parent
                // strand piece in the same atomic batch so strand-hair shaders re-evaluate the dye
                // LUT immediately!
                let companion_slot = match cat {
                    GroomCategory::HairColor => Some(SLOT_HAIR),
                    GroomCategory::EyebrowColor => Some(SLOT_BROWS),
                    GroomCategory::EyelashColor => Some(SLOT_LASHES),
                    GroomCategory::FacialHairColor => Some(SLOT_BEARD),
                    _ => None,
                };
                if let Some(c_slot) = companion_slot {
                    if let Some(piece) = cur.iter().find(|p| p.slot == c_slot) {
                        let pv = if piece.variant != 0 {
                            piece.variant
                        } else {
                            BASE_VARIANT
                        };
                        steps.push(Step {
                            item: piece.item,
                            variant: pv,
                            add: true,
                        });
                    }
                }
            } else if matches!(
                cat,
                GroomCategory::Eyebrows | GroomCategory::Eyelashes | GroomCategory::SkinTone
            ) {
                // Selecting "Default" on Eyebrows / Eyelashes / SkinTone restores the character's
                // original stock piece from `initial_worn` instead of leaving the slot bare!
                for p in &orig_strand {
                    let v = resolve_valid_variant(p.item, p.variant).unwrap_or(BASE_VARIANT);
                    steps.push(Step {
                        item: p.item,
                        variant: v,
                        add: true,
                    });
                }
            }
        } else if let Some(orig_pieces) = &restore_opt {
            for p in &cur {
                let matches_zone = if is_tattoo_category(cat) {
                    tattoo_items_to_clear.contains(&p.item)
                } else {
                    clear_slots.contains(&p.slot)
                };
                if matches_zone && removed_items.insert(p.item) {
                    steps.push(Step {
                        item: p.item,
                        variant: p.variant,
                        add: false,
                    });
                }
            }
            for p in orig_pieces {
                let v = resolve_valid_variant(p.item, p.variant).unwrap_or(BASE_VARIANT);
                steps.push(Step {
                    item: p.item,
                    variant: v,
                    add: true,
                });
            }
        }

        if steps.is_empty() {
            continue;
        }
        match wardrobe_naked::apply_pieces_locked(*ped, &steps) {
            Ok(()) => {
                applied_peds += 1;
                total_steps += steps.len();
            }
            Err(code) => {
                any_err = Some(code);
            }
        }
    }

    if let Some(code) = any_err {
        with_state(|st| {
            st.retries += 1;
            if st.retries >= 5 {
                tracing::warn!(
                    "vi_body [hair_makeup]: failed applying {cat:?} on >=1 ped after 5 tries (applied={applied_peds}/{}, err={code})",
                    targets.len()
                );
                st.pending = None;
                st.retries = 0;
            } else if let Some(p) = &mut st.pending {
                match p {
                    PendingGroomApply::SetOption { run_after_ms, .. }
                    | PendingGroomApply::RestoreCategory { run_after_ms, .. }
                    | PendingGroomApply::ApplySnapshot { run_after_ms, .. } => {
                        *run_after_ms = now_ms.saturating_add(160);
                    }
                }
            }
        });
    } else {
        if applied_peds > 0 {
            let lbl = opt_opt
                .as_ref()
                .map(|o| o.label.as_str())
                .unwrap_or("Restored");
            let leaves_dbg: String = opt_opt
                .as_ref()
                .map(|o| {
                    o.leaf_pieces
                        .iter()
                        .map(|&(it, v, sl)| format!("{it:#x}:{v:#x}@{sl:#x}"))
                        .collect::<Vec<_>>()
                        .join(",")
                })
                .unwrap_or_default();
            tracing::info!(
                "vi_body [hair_makeup]: applied {cat:?} '{lbl}' [{leaves_dbg}] on {applied_peds}/{} ped(s) ({total_steps} steps)",
                targets.len()
            );
            // If a full MakeupPreset was applied, resync individual makeup sliders directly from
            // the applied `leaf_pieces` (since `RVA_REQ_SUBMIT` commits asynchronously ~1-2 frames
            // later) and refresh Wardrobe labels!
            if cat == GroomCategory::MakeupPreset {
                let applied_worn: Vec<WornPiece> = opt_opt
                    .as_ref()
                    .map(|o| {
                        o.leaf_pieces
                            .iter()
                            .map(|&(item, variant, slot)| WornPiece { item, variant, slot })
                            .collect()
                    })
                    .unwrap_or_default();
                with_state(|st| {
                    sync_single_slot(st, GroomCategory::Eyeshadow, &applied_worn, &[SLOT_MAKEUP_EYESHADOW], false);
                    sync_single_slot(st, GroomCategory::Eyeliner, &applied_worn, &[SLOT_MAKEUP_EYELINER], false);
                    sync_single_slot(st, GroomCategory::FaceMakeup, &applied_worn, &[SLOT_MAKEUP_FACEFULL], false);
                    sync_single_slot(st, GroomCategory::Blush, &applied_worn, &[SLOT_MAKEUP_BLUSH], false);
                    sync_single_slot(st, GroomCategory::Lips, &applied_worn, &[SLOT_MAKEUP_LIPSTICK], false);
                    sync_single_slot(st, GroomCategory::LipGloss, &applied_worn, &[SLOT_MAKEUP_LIP_FINISH], false);
                    sync_single_slot(st, GroomCategory::LipLiner, &applied_worn, &[SLOT_MAKEUP_LIP_LINER], false);
                });
                wardrobe_studio::refresh_all_labels(now_ms);
            }
        }
        with_state(|st| {
            let new_ids: Vec<u32> = if let Some(opt) = &opt_opt {
                if opt.item == 0 {
                    Vec::new()
                } else if !opt.leaf_pieces.is_empty() {
                    opt.leaf_pieces.iter().map(|&(it, _, _)| it).collect()
                } else {
                    vec![opt.item]
                }
            } else if let Some(orig) = &restore_opt {
                orig.iter().map(|p| p.item).collect()
            } else {
                Vec::new()
            };
            st.last_applied.insert(cat, (new_ids, now_ms));
            st.pending = None;
            st.retries = 0;
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn male_and_female_lips_are_strictly_isolated() {
        // Every male-only lip hash must be in MALE_LIP_ITEMS and excluded from Female.
        for &h in MALE_ONLY_LIP_ITEMS {
            assert!(
                MALE_LIP_ITEMS.contains(&h),
                "male-only lip {h:#x} must be included in MALE_LIP_ITEMS"
            );
        }
        assert_eq!(MALE_LIP_ITEMS.len(), 22);
        assert_eq!(MALE_ONLY_LIP_ITEMS.len(), 11);
    }

    #[test]
    fn independent_makeup_and_nail_slots_never_overlap() {
        let independent = [
            GroomCategory::Eyeshadow,
            GroomCategory::Eyeliner,
            GroomCategory::FaceMakeup,
            GroomCategory::Blush,
            GroomCategory::Lips,
            GroomCategory::LipGloss,
            GroomCategory::LipLiner,
            GroomCategory::Eyebrows,
            GroomCategory::EyebrowColor,
            GroomCategory::Eyelashes,
            GroomCategory::EyelashColor,
            GroomCategory::Fingernails,
            GroomCategory::Toenails,
            GroomCategory::Earrings,
            GroomCategory::PiercingsUpperEarL,
            GroomCategory::PiercingsUpperEarR,
            GroomCategory::PiercingsNose,
            GroomCategory::PiercingsLip,
            GroomCategory::PiercingsBrowL,
            GroomCategory::PiercingsBrowR,
            GroomCategory::TeethGrills,
            GroomCategory::ChestHair,
            GroomCategory::LegHair,
            GroomCategory::FullBodyHair,
        ];
        let mut seen = HashSet::new();
        for cat in independent {
            let slots = target_slots_for_category(cat);
            assert!(!slots.is_empty(), "{cat:?} must own at least one slot");
            for &sl in slots {
                assert!(
                    seen.insert(sl),
                    "slot {sl:#x} overlapped across independent categories ({cat:?})"
                );
            }
        }
    }
}
