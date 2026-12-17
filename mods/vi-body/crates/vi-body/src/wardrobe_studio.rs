//! 100% native in-game Safehouse Wardrobe `"Body Studio"` Tab (`SHOP_MENU`, `0x4CE0_2008`).
//!
//! Injects a native `"Body Studio"` tab (`0xBEBE_6000`, disjoint from `wardrobe.rs`'s `0xBEBE_3000`/`4000`)
//! into the game's actual Safehouse Wardrobe (`NODE_WARDROBE = 0x8B4A_FEEF`, `CAT_WARDROBE = 0xD1F7_F979`)
//! for **Mandy, Vicky, Lucia, AND Jason**.
//!
//! While standing in front of the game's real Wardrobe camera (with native 360° character rotation,
//! native inspect zoom, real lighting, real skin, and real clothes/nude state):
//! - Up/Down (D-Pad / Arrows / Mouse): focus any body slider or preset row.
//! - Left/Right (`ADJUST_STEPPER` / `Cycle` / D-Pad Left-Right / Arrow Left-Right): scrub the
//!   focused body slider smoothly LIVE on the real 3D character model!
//! - Select (`A` / `Enter`): step forward / load preset / Save & Auto-Load Preset / Reset.
//! - Option (`X`) / ExtraOption: quick Save Preset or Reset focused slider to Stock.
//! - Backing out without saving cleanly restores the character's previous committed body.

use std::ffi::{CStr, c_char, c_void};
use std::mem::size_of;
use std::sync::{Mutex, OnceLock};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering};

use body_core::{
    ArmpitHairStyle, BodyGender, BodyPreset, BodySkinShade, CharacterSlot, EyeColor,
    FacePreset, FacepaintColor, FacepaintFinish, FacepaintStyle, HairColorChoice, HeadEthnicity,
    LipShapePreset, NormalTier, PubicHairStyle, StretchmarksStyle, TanlinesStyle,
};
use windows_sys::Win32::System::Diagnostics::Debug::ReadProcessMemory;
use windows_sys::Win32::System::Threading::{GetCurrentProcess, GetCurrentProcessId};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, VK_BACK, VK_ESCAPE, VK_LEFT, VK_OEM_MINUS, VK_RETURN, VK_RIGHT, VK_SHIFT,
    VK_SPACE,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};

use crate::detour;
use crate::face_lips;
use crate::hair_makeup::{self, GroomCategory};
use crate::rva::{self, base, is_valid_ptr, rd};
use crate::state;
use crate::wardrobe_cam::{self, ZoomZone};
use crate::wardrobe_naked;

// Verified the Xbox title (1.0.2.1) Wardrobe / SHOP_MENU RVAs & prologues (proven live in `wardrobe.rs` & `undress.rs`).
const RVA_CATALOG_TREE: usize = 0x0ABB_8E50;
const RVA_CAT_FIND_ROOT: usize = 0x05EB_BD30;
const RVA_CAT_SUBCATS: usize = 0x03E9_B500;
const RVA_UI_PUSH_EVENT: usize = 0x01B9_6760;
const RVA_UI_MGR_PTR: usize = 0x09E2_4DA8;
const RVA_UI_EVENT: usize = 0x056B_6B10;
const RVA_UI_REPLY: usize = 0x0230_C540;
const RVA_UI_LIST_CHANGED: usize = 0x044D_1230;
const RVA_UI_LIST_ADD: usize = 0x044D_13A0;
const RVA_UI_LIST_REFRESH: usize = 0x044D_14C0;
const RVA_UI_REFRESH_FIELD: usize = 0x044D_1200;
const RVA_UI_REFRESH_OBJECT: usize = 0x044D_11D0;
const RVA_NATIVES_LOCK_FN: usize = 0x0000_4B40;
const RVA_NATIVES_UNLOCK_FN: usize = 0x04D9_DAB0;
const RVA_NATIVES_LOCK_OBJ: usize = 0x0AAD_44E0;

const SUBCATS_ENTRY: &[u8] = &[0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54];
const PUSH_EVENT_ENTRY: &[u8] = &[0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54];
const UI_EVENT_ENTRY: &[u8] = &[0x41, 0x56, 0x56, 0x57, 0x53];
const UI_REPLY_ENTRY: &[u8] = &[0x56, 0x57, 0x53, 0x48, 0x83, 0xEC, 0x40];
const UI_LIST_CHANGED_ENTRY: &[u8] = &[0x41, 0x56, 0x56, 0x57, 0x55];
const UI_LIST_OP_ENTRY: &[u8] = &[0x41, 0x56, 0x56, 0x57, 0x53];
const UI_REFRESH_ENTRY: &[u8] = &[0x56, 0x57, 0x48, 0x83, 0xEC, 0x28, 0x48, 0x89];
const NATIVES_UNLOCK_ENTRY: &[u8] = &[0x48, 0x8B, 0x01, 0xFF, 0x49, 0x10];

/// Case-kept joaat("shop_controller_menu"): the live UI data root for Wardrobes and clothing shops.
pub(crate) const SHOP_ROOT: u32 = 0x37A2_5411;

// Catalog & SHOP_MENU hashes (verified live from `CatalogTree` `[base + 0x0ABB_8E50]`).
// the Xbox title maintains separate Safehouse Wardrobe `CatalogRoot`s for Lucia and Jason:
//   - `0xD1F7_F979`: Lucia / Mandy / Vicki full Safehouse Wardrobe (`NODE_WARDROBE`, 6 base tabs)
//   - `0x5843_69CB`: Jason full Safehouse Wardrobe (`NODE_WARDROBE`, 6 base tabs, 5 visible)
const CAT_WARDROBE_LUCIA: u32 = 0xD1F7_F979;
const CAT_WARDROBE_JASON: u32 = 0x5843_69CB;
const NODE_WARDROBE: u32 = 0x8B4A_FEEF;
const NODE_OUTFITS: u32 = 0x0EBA_FD9B;
const NODE_ONE_PIECES: u32 = 0xA907_7E07;
const NODE_TOPS: u32 = 0xF037_FB2C;

#[inline]
const fn is_wardrobe_catalog(catalog: u32) -> bool {
    matches!(catalog, CAT_WARDROBE_LUCIA | CAT_WARDROBE_JASON)
}

#[inline]
const fn is_non_wardrobe_catalog_active(last_catalog: u32) -> bool {
    last_catalog != 0 && !is_wardrobe_catalog(last_catalog)
}

const CHAN_SHOP_MENU: u32 = 0x4CE0_2008;
const EV_ITEM_FOCUSED: u32 = 0x9847_50E7;
const EV_ITEM_SELECTED: u32 = 0xB841_988C;
const EV_SCREEN_HOTKEY: u32 = 0x7344_6E9B;
const EV_HOTKEY_ACTION: u32 = 0x3710_4AFD;
const EV_TAB_NEXT: u32 = 0x29EB_385C;
const EV_TAB_PREV: u32 = 0xD4E9_057D;
const TAB_GROUP_ID: u32 = 0x26D9_6F23;

// Hotkey parameter hashes (`MV_ShopMenu` `97aa8dd6b1276ed5.zmt` & `bf357f28c0c511f5.zmt`):
const HK_SELECT_LO: u32 = 0xAE6E_6837;
const HK_SELECT_KEPT: u32 = 0x8D53_25BC;
const HK_BACK_LO: u32 = 0x32CE_DAF3;
const HK_BACK_KEPT: u32 = 0xD27D_430A;
const HK_EXIT_LO: u32 = 0x728E_4B44;
const HK_EXIT_KEPT: u32 = 0x7D8F_BFBA;

const fn joaat_lower(s: &[u8]) -> u32 {
    let mut h = 0u32;
    let mut i = 0;
    while i < s.len() {
        let mut b = s[i];
        if b >= b'A' && b <= b'Z' {
            b += 32;
        }
        h = h.wrapping_add(b as u32);
        h = h.wrapping_add(h << 10);
        h ^= h >> 6;
        i += 1;
    }
    h = h.wrapping_add(h << 3);
    h ^= h >> 11;
    h.wrapping_add(h << 15)
}

const fn joaat_raw(s: &[u8]) -> u32 {
    let mut h = 0u32;
    let mut i = 0;
    while i < s.len() {
        h = h.wrapping_add(s[i] as u32);
        h = h.wrapping_add(h << 10);
        h ^= h >> 6;
        i += 1;
    }
    h = h.wrapping_add(h << 3);
    h ^= h >> 11;
    h.wrapping_add(h << 15)
}

const HK_ADJUST_STEPPER_LO: u32 = joaat_lower(b"ADJUST_STEPPER");
const HK_ADJUST_STEPPER_RAW: u32 = joaat_raw(b"ADJUST_STEPPER");
const HK_CYCLE_LO: u32 = joaat_lower(b"Cycle");
const HK_CYCLE_RAW: u32 = joaat_raw(b"Cycle");
const HK_OPTION_LO: u32 = joaat_lower(b"OptionButtonPressed");
const HK_OPTION_RAW: u32 = joaat_raw(b"OptionButtonPressed");
const HK_EXTRA_OPT_LO: u32 = joaat_lower(b"ExtraOptionButtonPressed");
const HK_EXTRA_OPT_RAW: u32 = joaat_raw(b"ExtraOptionButtonPressed");

// Disjoint custom label/node hash range inside `0xBEBE_9000..=0xBEBE_97FF`
// (strictly disjoint from VISF Pester's `0xBEBE_6000..=0xBEBE_64FF`, custom-radio's `0xBEBE_7000..`,
// and lucia_emotes' `0xBEBE_8000..`):
// - `0xBEBE_9000`: Body Studio tab node; `0xBEBE_90A0..0xBEBE_90A1`: OUTFITS -> Naked
// - `0xBEBE_9100..=0xBEBE_93FF`: VI OBody native `generic_dynamic_list` floating window
// - `0xBEBE_9400..=0xBEBE_94FF`: Body Studio row ping-pong bank A (up to 256 rows)
// - `0xBEBE_9500..=0xBEBE_95FF`: Body Studio row ping-pong bank B (up to 256 rows)
const TXT_TAB_BODY: u32 = 0xBEBE_9000;
const TXT_ROW_BASE_A: u32 = 0xBEBE_9400;
const TXT_ROW_BASE_B: u32 = 0xBEBE_9500;

#[repr(C)]
struct CatalogNode {
    hash: u32,
    meta: [u8; 13],
    _pad0: [u8; 7],
    kids: *mut *mut CatalogNode,
    num_kids: u16,
    cap_kids: u16,
    _pad1: u32,
    items: *mut u8,
    num_items: u16,
    cap_items: u16,
    _pad2: u32,
}

const _: () = assert!(size_of::<CatalogNode>() == 0x38);

#[derive(Clone, Copy, Debug)]
enum WardrobeRowKind {
    PresetCycle,
    SaveNewPreset,
    SaveCurrentPreset,
    RenamePreset,
    FacePresetCycle,
    SaveNewFacePreset,
    SaveCurrentFacePreset,
    RenameFacePreset,
    DeleteFacePreset,
    Groom(GroomCategory),
    HeadEthnicity,
    BodySkinShade,
    EyeColor,
    FacepaintStyle,
    FacepaintColor,
    FacepaintFinish,
    FacepaintOpacity,
    EyebrowColor,
    LipPreset,
    LipFullness,
    LipUpper,
    LipLower,
    LipWidth,
    LipCorners,
    Morph(&'static str, &'static str),
    BreastBone,
    ButtBone,
    WaistBone,
    ThighBone,
    CalfBone,
    PenisLength,
    PenisGirth,
    PenisHead,
    ScrotumSize,
    NormalTier,
    Cellulite,
    StretchmarksStyle,
    Stretchmarks,
    TanlinesStyle,
    Tanlines,
    BodySweat,
    BodyOil,
    PubicHairStyle,
    PubicHairColor,
    ArmpitHairStyle,
    ArmpitHairColor,
    Uncapped,
    DeleteCustomPreset,
    ResetAll,
}

/// Female Wardrobe Body Studio rows (Lucia, Mandy, Vicky — zero male anatomy sliders).
const FEMALE_ROWS: &[WardrobeRowKind] = &[
    WardrobeRowKind::PresetCycle,
    WardrobeRowKind::SaveNewPreset,
    WardrobeRowKind::SaveCurrentPreset,
    WardrobeRowKind::RenamePreset,
    WardrobeRowKind::FacePresetCycle,
    WardrobeRowKind::SaveNewFacePreset,
    WardrobeRowKind::SaveCurrentFacePreset,
    WardrobeRowKind::RenameFacePreset,
    WardrobeRowKind::DeleteFacePreset,
    WardrobeRowKind::HeadEthnicity,
    WardrobeRowKind::BodySkinShade,
    WardrobeRowKind::Groom(GroomCategory::SkinTone),
    WardrobeRowKind::EyeColor,
    WardrobeRowKind::Groom(GroomCategory::Hairstyle),
    WardrobeRowKind::Groom(GroomCategory::HairColor),
    WardrobeRowKind::Groom(GroomCategory::MakeupPreset),
    WardrobeRowKind::Groom(GroomCategory::Eyeshadow),
    WardrobeRowKind::Groom(GroomCategory::Eyeliner),
    WardrobeRowKind::Groom(GroomCategory::FaceMakeup),
    WardrobeRowKind::Groom(GroomCategory::Blush),
    WardrobeRowKind::FacepaintStyle,
    WardrobeRowKind::FacepaintColor,
    WardrobeRowKind::FacepaintFinish,
    WardrobeRowKind::FacepaintOpacity,
    WardrobeRowKind::Groom(GroomCategory::Lips),
    WardrobeRowKind::Groom(GroomCategory::LipGloss),
    WardrobeRowKind::Groom(GroomCategory::LipLiner),
    WardrobeRowKind::LipPreset,
    WardrobeRowKind::LipFullness,
    WardrobeRowKind::LipUpper,
    WardrobeRowKind::LipLower,
    WardrobeRowKind::LipWidth,
    WardrobeRowKind::LipCorners,
    WardrobeRowKind::Groom(GroomCategory::Eyebrows),
    WardrobeRowKind::EyebrowColor,
    WardrobeRowKind::Groom(GroomCategory::Eyelashes),
    WardrobeRowKind::Groom(GroomCategory::EyelashColor),
    WardrobeRowKind::Groom(GroomCategory::Fingernails),
    WardrobeRowKind::Groom(GroomCategory::Toenails),
    WardrobeRowKind::Groom(GroomCategory::PiercingsNose),
    WardrobeRowKind::Groom(GroomCategory::PiercingsLip),
    WardrobeRowKind::Groom(GroomCategory::PiercingsBrowL),
    WardrobeRowKind::Groom(GroomCategory::PiercingsBrowR),
    WardrobeRowKind::Groom(GroomCategory::Earrings),
    WardrobeRowKind::Groom(GroomCategory::PiercingsUpperEarL),
    WardrobeRowKind::Groom(GroomCategory::PiercingsUpperEarR),
    WardrobeRowKind::Groom(GroomCategory::TeethGrills),
    WardrobeRowKind::Groom(GroomCategory::TattooHead),
    WardrobeRowKind::Groom(GroomCategory::TattooLeftArm),
    WardrobeRowKind::Groom(GroomCategory::TattooRightArm),
    WardrobeRowKind::Groom(GroomCategory::TattooHands),
    WardrobeRowKind::Groom(GroomCategory::TattooChest),
    WardrobeRowKind::Groom(GroomCategory::TattooBack),
    WardrobeRowKind::Groom(GroomCategory::TattooLeftLeg),
    WardrobeRowKind::Groom(GroomCategory::TattooRightLeg),
    WardrobeRowKind::Morph("gcbreasts", "Breasts"),
    WardrobeRowKind::Morph("gcbreastheight", "Breast Height"),
    WardrobeRowKind::Morph("gcbreastspacing", "Breast Space"),
    WardrobeRowKind::Morph("gccleavage", "Cleavage"),
    WardrobeRowKind::Morph("gcplasticbreasts", "Breast Round"),
    WardrobeRowKind::Morph("gcbutt", "Butt Size"),
    WardrobeRowKind::Morph("gchipwidth", "Hip Width"),
    WardrobeRowKind::Morph("gchipheight", "Hip Height"),
    WardrobeRowKind::Morph("gcweightbelly", "Waist / Belly"),
    WardrobeRowKind::Morph("gcweightmuffin", "Love Handles"),
    WardrobeRowKind::Morph("gcweighthip", "Hip Fullness"),
    WardrobeRowKind::Morph("gcweightthigh", "Thigh Fullness"),
    WardrobeRowKind::Morph("gcweightcalf", "Calf Fullness"),
    WardrobeRowKind::Morph("gcweightbutt", "Butt Softness"),
    WardrobeRowKind::Morph("gcweightchest", "Chest Fullness"),
    WardrobeRowKind::Morph("gcmusclebelly", "Abs Muscle"),
    WardrobeRowKind::Morph("gcmusclemuffin", "Obliques Muscle"),
    WardrobeRowKind::Morph("gcmusclebutt", "Glutes Muscle"),
    WardrobeRowKind::Morph("gcmusclethigh", "Thigh / Quad Muscle"),
    WardrobeRowKind::Morph("gcmusclecalf", "Calf Muscle"),
    WardrobeRowKind::Morph("gcmusclechest", "Chest Muscle"),
    WardrobeRowKind::Morph("gcmuscleshoulder", "Shoulders Muscle"),
    WardrobeRowKind::Morph("gcweightshoulder", "Shoulder Width"),
    WardrobeRowKind::Morph("gcmuscleback", "Back / Lats Muscle"),
    WardrobeRowKind::Morph("gcweightback", "Back Fullness"),
    WardrobeRowKind::Morph("gcmuscleneck", "Neck / Traps"),
    WardrobeRowKind::Morph("gcmuscleupperarm", "Upper Arm Muscle"),
    WardrobeRowKind::Morph("gcweightupperarm", "Upper Arm Fullness"),
    WardrobeRowKind::Morph("gcmuscleforearm", "Forearms Muscle"),
    WardrobeRowKind::Morph("gcweightforearm", "Forearm Fullness"),
    WardrobeRowKind::BreastBone,
    WardrobeRowKind::ButtBone,
    WardrobeRowKind::WaistBone,
    WardrobeRowKind::ThighBone,
    WardrobeRowKind::CalfBone,
    WardrobeRowKind::NormalTier,
    WardrobeRowKind::Cellulite,
    WardrobeRowKind::StretchmarksStyle,
    WardrobeRowKind::Stretchmarks,
    WardrobeRowKind::TanlinesStyle,
    WardrobeRowKind::Tanlines,
    WardrobeRowKind::BodySweat,
    WardrobeRowKind::BodyOil,
    WardrobeRowKind::PubicHairStyle,
    WardrobeRowKind::PubicHairColor,
    WardrobeRowKind::ArmpitHairStyle,
    WardrobeRowKind::ArmpitHairColor,
    WardrobeRowKind::Uncapped,
    WardrobeRowKind::DeleteCustomPreset,
    WardrobeRowKind::ResetAll,
];

/// Male Wardrobe Body Studio rows (Jason — male musculature + anatomy, zero female breast/makeup sliders).
const MALE_ROWS: &[WardrobeRowKind] = &[
    WardrobeRowKind::PresetCycle,
    WardrobeRowKind::SaveNewPreset,
    WardrobeRowKind::SaveCurrentPreset,
    WardrobeRowKind::RenamePreset,
    WardrobeRowKind::FacePresetCycle,
    WardrobeRowKind::SaveNewFacePreset,
    WardrobeRowKind::SaveCurrentFacePreset,
    WardrobeRowKind::RenameFacePreset,
    WardrobeRowKind::DeleteFacePreset,
    WardrobeRowKind::HeadEthnicity,
    WardrobeRowKind::BodySkinShade,
    WardrobeRowKind::Groom(GroomCategory::SkinTone),
    WardrobeRowKind::EyeColor,
    WardrobeRowKind::Groom(GroomCategory::Hairstyle),
    WardrobeRowKind::Groom(GroomCategory::HairColor),
    WardrobeRowKind::Groom(GroomCategory::FacialHair),
    WardrobeRowKind::Groom(GroomCategory::FacialHairColor),
    WardrobeRowKind::FacepaintStyle,
    WardrobeRowKind::FacepaintColor,
    WardrobeRowKind::FacepaintFinish,
    WardrobeRowKind::FacepaintOpacity,
    WardrobeRowKind::Groom(GroomCategory::Lips),
    WardrobeRowKind::LipPreset,
    WardrobeRowKind::LipFullness,
    WardrobeRowKind::LipUpper,
    WardrobeRowKind::LipLower,
    WardrobeRowKind::LipWidth,
    WardrobeRowKind::LipCorners,
    WardrobeRowKind::Groom(GroomCategory::Eyebrows),
    WardrobeRowKind::EyebrowColor,
    WardrobeRowKind::Groom(GroomCategory::Eyelashes),
    WardrobeRowKind::Groom(GroomCategory::Fingernails),
    WardrobeRowKind::Groom(GroomCategory::Toenails),
    WardrobeRowKind::Groom(GroomCategory::PiercingsNose),
    WardrobeRowKind::Groom(GroomCategory::PiercingsLip),
    WardrobeRowKind::Groom(GroomCategory::PiercingsBrowL),
    WardrobeRowKind::Groom(GroomCategory::PiercingsBrowR),
    WardrobeRowKind::Groom(GroomCategory::Earrings),
    WardrobeRowKind::Groom(GroomCategory::PiercingsUpperEarR),
    WardrobeRowKind::Groom(GroomCategory::TeethGrills),
    WardrobeRowKind::Groom(GroomCategory::TattooHead),
    WardrobeRowKind::Groom(GroomCategory::TattooLeftArm),
    WardrobeRowKind::Groom(GroomCategory::TattooRightArm),
    WardrobeRowKind::Groom(GroomCategory::TattooHands),
    WardrobeRowKind::Groom(GroomCategory::TattooChest),
    WardrobeRowKind::Groom(GroomCategory::TattooBack),
    WardrobeRowKind::Groom(GroomCategory::TattooLeftLeg),
    WardrobeRowKind::Groom(GroomCategory::TattooRightLeg),
    WardrobeRowKind::Morph("gcmusclechest", "Pecs / Chest Muscle"),
    WardrobeRowKind::Morph("gcweightchest", "Chest Fullness"),
    WardrobeRowKind::Morph("gcmuscleshoulder", "Shoulders Muscle"),
    WardrobeRowKind::Morph("gcweightshoulder", "Shoulder Width"),
    WardrobeRowKind::Morph("gcmuscleback", "Back / Lats Muscle"),
    WardrobeRowKind::Morph("gcweightback", "Back Fullness"),
    WardrobeRowKind::Morph("gcmuscleneck", "Neck / Traps"),
    WardrobeRowKind::Morph("gcmuscleupperarm", "Upper Arm Muscle"),
    WardrobeRowKind::Morph("gcmusclebiceps", "Biceps Peak"),
    WardrobeRowKind::Morph("gcmuscletriceps", "Triceps"),
    WardrobeRowKind::Morph("gcmuscleforearm", "Forearms"),
    WardrobeRowKind::Morph("gcmusclebelly", "Abs / Core"),
    WardrobeRowKind::Morph("gcmusclemuffin", "Obliques"),
    WardrobeRowKind::Morph("gcweightbelly", "Belly / Waist"),
    WardrobeRowKind::Morph("gcweightmuffin", "Love Handles"),
    WardrobeRowKind::Morph("gcmusclebutt", "Glutes Muscle"),
    WardrobeRowKind::Morph("gcbutt", "Butt Shape"),
    WardrobeRowKind::Morph("gchipwidth", "Hip Width"),
    WardrobeRowKind::Morph("gcmusclethigh", "Thigh / Quad Muscle"),
    WardrobeRowKind::Morph("gcweightthigh", "Thigh Fullness"),
    WardrobeRowKind::Morph("gcweightcalf", "Calf Fullness"),
    WardrobeRowKind::Morph("gcmusclecalf", "Calf Muscle"),
    WardrobeRowKind::WaistBone,
    WardrobeRowKind::ThighBone,
    WardrobeRowKind::CalfBone,
    WardrobeRowKind::PenisLength,
    WardrobeRowKind::PenisGirth,
    WardrobeRowKind::PenisHead,
    WardrobeRowKind::ScrotumSize,
    WardrobeRowKind::NormalTier,
    WardrobeRowKind::Cellulite,
    WardrobeRowKind::StretchmarksStyle,
    WardrobeRowKind::Stretchmarks,
    WardrobeRowKind::TanlinesStyle,
    WardrobeRowKind::Tanlines,
    WardrobeRowKind::BodySweat,
    WardrobeRowKind::BodyOil,
    WardrobeRowKind::PubicHairStyle,
    WardrobeRowKind::PubicHairColor,
    WardrobeRowKind::ArmpitHairStyle,
    WardrobeRowKind::ArmpitHairColor,
    WardrobeRowKind::Groom(GroomCategory::ChestHair),
    WardrobeRowKind::Groom(GroomCategory::LegHair),
    WardrobeRowKind::Groom(GroomCategory::FullBodyHair),
    WardrobeRowKind::Uncapped,
    WardrobeRowKind::DeleteCustomPreset,
    WardrobeRowKind::ResetAll,
];

#[inline]
const fn rows_for_slot(slot: CharacterSlot) -> &'static [WardrobeRowKind] {
    if slot.is_male() { MALE_ROWS } else { FEMALE_ROWS }
}

#[derive(Clone, Copy)]
struct RootInjection {
    injected: bool,
    wardrobe_node: usize,
    tab_node: usize,
    naked_node: usize,
    child_nodes_ptr: usize,
    child_nodes_len: usize,
    pool_worn_hits: usize,
    pool_retry_worn_len: usize,
    raw_body_tab_idx: u32,
    raw_total_tabs: u32,
}

impl RootInjection {
    const fn empty() -> Self {
        Self {
            injected: false,
            wardrobe_node: 0,
            tab_node: 0,
            naked_node: 0,
            child_nodes_ptr: 0,
            child_nodes_len: 0,
            pool_worn_hits: 0,
            pool_retry_worn_len: usize::MAX,
            raw_body_tab_idx: u32::MAX,
            raw_total_tabs: 0,
        }
    }
}

struct TreeState {
    lucia: RootInjection,
    jason: RootInjection,
    body_tab_idx: u32,
    total_tabs: u32,
}

struct SessionState {
    in_wardrobe: bool,
    tab_bar_visible: bool,
    on_body_tab: bool,
    cur_tab: u32,
    focused_idx: usize,
    active_slot: CharacterSlot,
    preset_cycle_idx: usize,
    selected_slug: Option<String>,
    modified_sliders: bool,
    face_preset_cycle_idx: usize,
    selected_face_slug: Option<String>,
    selected_face_name: Option<String>,
    modified_face_sliders: bool,
    dirty_session: bool,
    prev_lr: u8,
    hold_started_ms: u64,
    last_step_ms: u64,
    last_select_ms: u64,
    last_tab_switch_ms: u64,
    wardrobe_opened_ms: u64,
    body_tab_entered_ms: u64,
    last_stale_check_ms: u64,
    non_body_checks: u8,
    wardrobe_gone_checks: u8,
    saved_notice_until: u64,
    saved_notice_is_new: bool,
    saved_notice_is_face: bool,
    saved_notice_text: Option<String>,
    notice_was_active: bool,
    pending_delete_slug: Option<String>,
    pending_delete_face_slug: Option<String>,
}

static ORIG_SUBCATS: AtomicUsize = AtomicUsize::new(0);
static ORIG_PUSH_EVENT: AtomicUsize = AtomicUsize::new(0);
static TREE: Mutex<TreeState> = Mutex::new(TreeState {
    lucia: RootInjection::empty(),
    jason: RootInjection::empty(),
    body_tab_idx: u32::MAX,
    total_tabs: 0,
});
static LAST_CATLIST_SIG: AtomicU64 = AtomicU64::new(u64::MAX);

// Live `shop_item` object tracking + ping-pong hash state for instant 60 FPS row label updates!
const MAX_ROWS: usize = 128;
const LABEL_TEXT_WORD_MASK: u64 = 1u64 << 10; // +0x28: Scaleform `shop_item.LabelText` hash field
const _: () = assert!(FEMALE_ROWS.len() <= MAX_ROWS);
const _: () = assert!(MALE_ROWS.len() <= MAX_ROWS);
const _: () = assert!(TXT_ROW_BASE_A + (MAX_ROWS as u32) <= TXT_ROW_BASE_B);
const _: () = assert!(TXT_ROW_BASE_B + (MAX_ROWS as u32) <= 0xBEBE_97FF);

static LAST_BODY_LIST_SEEN_MS: AtomicU64 = AtomicU64::new(0);
static NAMING_ACTIVE: AtomicBool = AtomicBool::new(false);
static NAMING: Mutex<Option<NamingState>> = Mutex::new(None);

const NAMING_CHARSET: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789 -_";
const NAMING_MAX_LEN: usize = 28;

#[derive(Clone, Debug, PartialEq, Eq)]
enum NamingKind {
    SaveNew,
    Rename { old_slug: String },
    SaveNewFace,
    RenameFace { old_slug: String },
}

#[derive(Clone, Debug)]
struct NamingState {
    kind: NamingKind,
    buf: String,
    pad_char_idx: usize,
    pad_picking: bool,
    started_ms: u64,
    last_pad_repeat_ms: u64,
    last_blink_bucket: u64,
    prev_keys: [bool; 64],
    prev_pad_buttons: u16,
}

#[derive(Clone, Copy)]
struct LiveShopItem {
    root_hash: u32,
    is_object: bool,
    addr: usize,
    expected_hdr: u64,
    word_mask: u64,
    list_obj: usize,
    list_index: u32,
}

// Dedicated 2048-slot local text buffer for `0xBEBE_9000..=0xBEBE_97FF` served directly via
// our own chained `RVA_TEXT_LOOKUP` (`0x0375_D280`) hook:
// - `0xBEBE_9000..=0xBEBE_90FF`: Body Studio tab & Naked option
// - `0xBEBE_9100..=0xBEBE_93FF`: VI OBody native `generic_dynamic_list` floating preset window
// - `0xBEBE_9400..=0xBEBE_95FF`: Safehouse Wardrobe Body Studio rows (ping-pong banks A & B)
// Completely avoids overflowing `bbc_mods.dll`'s 64-slot shared `DynRing`.
const LOCAL_TEXT_SLOTS: usize = 2048;
const LOCAL_TEXT_LEN: usize = 128;
const LOCAL_TEXT_MASK: u32 = 0xFFFF_F800;
const LOCAL_TEXT_SLOT_MASK: u32 = 0x07FF;
static ORIG_TEXT_LOOKUP: AtomicUsize = AtomicUsize::new(0);
static LOCAL_TEXT_TABLE: OnceLock<usize> = OnceLock::new();
static LOCAL_TEXT_WRITE_LOCK: Mutex<()> = Mutex::new(());
static LOCAL_TEXT_READY: [AtomicBool; LOCAL_TEXT_SLOTS] = [const { AtomicBool::new(false) }; LOCAL_TEXT_SLOTS];

fn local_text_base() -> *mut [u8; LOCAL_TEXT_LEN] {
    *LOCAL_TEXT_TABLE.get_or_init(|| {
        let leaked: &'static mut [[u8; LOCAL_TEXT_LEN]] =
            Box::leak(vec![[0u8; LOCAL_TEXT_LEN]; LOCAL_TEXT_SLOTS].into_boxed_slice());
        leaked.as_mut_ptr() as usize
    }) as *mut [u8; LOCAL_TEXT_LEN]
}

pub(crate) fn set_local_label(hash: u32, text: &str) {
    if (hash & LOCAL_TEXT_MASK) != TXT_TAB_BODY {
        return;
    }
    let slot = (hash & LOCAL_TEXT_SLOT_MASK) as usize;
    let _g = LOCAL_TEXT_WRITE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let cleaned: String = text.chars().filter(|&c| c != '\0').collect();
    let mut end = cleaned.len().min(LOCAL_TEXT_LEN - 1);
    while end > 0 && !cleaned.is_char_boundary(end) {
        end -= 1;
    }
    let bytes = &cleaned.as_bytes()[..end];
    unsafe {
        let buf = &mut *local_text_base().add(slot);
        buf[..bytes.len()].copy_from_slice(bytes);
        buf[bytes.len()] = 0;
    }
    LOCAL_TEXT_READY[slot].store(true, Ordering::Release);
}

static LOGGED_TEXT_ROW0: AtomicBool = AtomicBool::new(false);
static LOGGED_TEXT_PINGPONG: AtomicBool = AtomicBool::new(false);

const RVA_TEXT_DEFAULT_HANDLE: usize = 0x0AB4_44D8;

pub(crate) fn has_text_ctx() -> bool {
    let b = base();
    b != 0
        && unsafe { rd::<u32>(b + RVA_TEXT_DEFAULT_HANDLE) }.unwrap_or(0) != 0
        && is_valid_ptr(ORIG_TEXT_LOOKUP.load(Ordering::Acquire))
}

pub(crate) fn lookup_game_text(hash: u32) -> Option<String> {
    if hash == 0 {
        return None;
    }
    let b = base();
    if b == 0 || unsafe { rd::<u32>(b + RVA_TEXT_DEFAULT_HANDLE) }.unwrap_or(0) == 0 {
        return None;
    }
    let orig = ORIG_TEXT_LOOKUP.load(Ordering::Acquire);
    if !is_valid_ptr(orig) {
        return None;
    }
    // Pass a fresh stack-local invalid `TextTableHandle` so `0x1437580D0` safely loads the live
    // global default table handle from `[base + 0x0AB4_44D8]` (never caching a caller stack ptr!).
    let mut handle: [u32; 2] = [0, u32::MAX];
    let f: unsafe extern "system" fn(*mut c_void, u32, u32) -> *const c_char =
        unsafe { std::mem::transmute(orig) };
    let ptr = unsafe { f(handle.as_mut_ptr() as *mut c_void, hash, 0) };
    if !is_valid_ptr(ptr as usize) {
        return None;
    }
    let s = unsafe { CStr::from_ptr(ptr) }.to_string_lossy().trim().to_string();
    if s.is_empty() || s == "NULL" { None } else { Some(s) }
}

unsafe extern "system" fn hook_text_lookup(ctx: *mut c_void, hash: u32, flag: u32) -> *const c_char {
    if (hash & LOCAL_TEXT_MASK) == TXT_TAB_BODY {
        if (hash == TXT_ROW_BASE_A || hash == TXT_ROW_BASE_B)
            && !LOGGED_TEXT_ROW0.swap(true, Ordering::AcqRel)
        {
            tracing::info!(
                "vi_body [text_lookup]: resolved row[0] hash={hash:#010x} (in_wardrobe={}, ctx={:#x})",
                IN_WARDROBE.load(Ordering::Relaxed),
                current_script_ctx(),
            );
        }
        if hash >= TXT_ROW_BASE_B
            && hash < TXT_ROW_BASE_B + MAX_ROWS as u32
            && !LOGGED_TEXT_PINGPONG.swap(true, Ordering::AcqRel)
        {
            tracing::info!(
                "vi_body [text_lookup]: LIVE REFETCH hit ping-pong row[{}] hash={hash:#010x}",
                hash - TXT_ROW_BASE_B,
            );
        }
        let slot = (hash & LOCAL_TEXT_SLOT_MASK) as usize;
        if LOCAL_TEXT_READY[slot].load(Ordering::Acquire) {
            return unsafe { local_text_base().add(slot) as *const c_char };
        }
    }
    let orig = ORIG_TEXT_LOOKUP.load(Ordering::Acquire);
    if orig != 0 {
        let f: unsafe extern "system" fn(*mut c_void, u32, u32) -> *const c_char =
            unsafe { std::mem::transmute(orig) };
        return unsafe { f(ctx, hash, flag) };
    }
    std::ptr::null()
}

static HAVE_REFRESH_FIELD: AtomicBool = AtomicBool::new(false);
static HAVE_REFRESH_OBJECT: AtomicBool = AtomicBool::new(false);
static HAVE_LIST_CHANGED: AtomicBool = AtomicBool::new(false);
static HAVE_NATIVES_UNLOCK: AtomicBool = AtomicBool::new(false);

pub(crate) fn have_refresh_field() -> bool {
    HAVE_REFRESH_FIELD.load(Ordering::Relaxed)
}
pub(crate) fn have_refresh_object() -> bool {
    HAVE_REFRESH_OBJECT.load(Ordering::Relaxed)
}
pub(crate) fn have_list_changed() -> bool {
    HAVE_LIST_CHANGED.load(Ordering::Relaxed)
}
pub(crate) fn have_natives_unlock() -> bool {
    HAVE_NATIVES_UNLOCK.load(Ordering::Relaxed)
}
pub(crate) fn set_in_our_refresh(v: bool) {
    IN_OUR_REFRESH.with(|f| f.set(v));
}
static IN_WARDROBE: AtomicBool = AtomicBool::new(false);
static LAST_CATALOG: AtomicU32 = AtomicU32::new(0);
static SHOP_CTX: AtomicUsize = AtomicUsize::new(0);
static RESCAN_AFTER_MS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
static LAST_RESCAN_MS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
static NEED_SHOP_REDRAW: AtomicBool = AtomicBool::new(false);
static LOGGED_FIRST_ROW: AtomicBool = AtomicBool::new(false);
static LOGGED_RESCAN_SUMMARY: AtomicBool = AtomicBool::new(false);
static LOGGED_LIVE_REDRAW: AtomicBool = AtomicBool::new(false);
static LOGGED_RESCAN_DUMP: AtomicBool = AtomicBool::new(false);
static LOGGED_REDRAW_CTX: AtomicBool = AtomicBool::new(false);
static LIVE_LIST_OBJ: AtomicUsize = AtomicUsize::new(0);
static LIVE_LIST_FIELD: AtomicUsize = AtomicUsize::new(0);
static LIVE_LIST_ROOT_OFF: AtomicUsize = AtomicUsize::new(usize::MAX);
static PROBE_EVENT_BUDGET: AtomicU32 = AtomicU32::new(6);
static PROBE_REPLY_BUDGET: AtomicU32 = AtomicU32::new(6);
static PROBE_LIST_BUDGET: AtomicU32 = AtomicU32::new(10);
static LOG_INTERACT_BUDGET: AtomicU32 = AtomicU32::new(32);
static PENDING_TOAST: Mutex<Option<(String, String)>> = Mutex::new(None);

fn queue_toast(title: impl Into<String>, body: impl Into<String>) {
    if let Ok(mut g) = PENDING_TOAST.lock() {
        *g = Some((title.into(), body.into()));
    }
}

static ROW_HASH: [AtomicU32; MAX_ROWS] = [const { AtomicU32::new(0) }; MAX_ROWS];
static ROW_DIRTY: [AtomicBool; MAX_ROWS] = [const { AtomicBool::new(false) }; MAX_ROWS];
static LIVE_ITEMS: Mutex<[LiveShopItem; MAX_ROWS]> = Mutex::new(
    [LiveShopItem {
        root_hash: 0,
        is_object: false,
        addr: 0,
        expected_hdr: 0,
        word_mask: 0,
        list_obj: 0,
        list_index: u32::MAX,
    }; MAX_ROWS],
);
static LAST_ROW_TEXT: Mutex<Vec<String>> = Mutex::new(Vec::new());

thread_local! {
    static IN_OUR_REFRESH: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static IN_FLUSH_REDRAW: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

#[unsafe(no_mangle)]
static VI_BODY_ORIG_UI_EVENT: AtomicUsize = AtomicUsize::new(0);
#[unsafe(no_mangle)]
static VI_BODY_ORIG_UI_REPLY: AtomicUsize = AtomicUsize::new(0);
#[unsafe(no_mangle)]
static VI_BODY_ORIG_LIST_CHANGED: AtomicUsize = AtomicUsize::new(0);
#[unsafe(no_mangle)]
static VI_BODY_ORIG_LIST_ADD: AtomicUsize = AtomicUsize::new(0);
#[unsafe(no_mangle)]
static VI_BODY_ORIG_LIST_REFRESH: AtomicUsize = AtomicUsize::new(0);

unsafe extern "C" {
    fn vi_body_ui_event_stub();
    fn vi_body_ui_reply_stub();
    fn vi_body_list_changed_stub();
    fn vi_body_list_add_stub();
    fn vi_body_list_refresh_stub();
}

std::arch::global_asm!(
    ".p2align 4",
    ".globl vi_body_ui_event_stub",
    "vi_body_ui_event_stub:",
    "push rcx", "push rdx", "push r8", "push r9", "push rax", "push r10", "push r11",
    "sub rsp, 0x60",
    "movups [rsp + 0x20], xmm0", "movups [rsp + 0x30], xmm1",
    "movups [rsp + 0x40], xmm2", "movups [rsp + 0x50], xmm3",
    "mov rcx, rdx",
    "mov rdx, r8",
    "call {event_cb}",
    "movups xmm0, [rsp + 0x20]", "movups xmm1, [rsp + 0x30]",
    "movups xmm2, [rsp + 0x40]", "movups xmm3, [rsp + 0x50]",
    "add rsp, 0x60",
    "pop r11", "pop r10", "pop rax", "pop r9", "pop r8", "pop rdx", "pop rcx",
    "jmp qword ptr [rip + VI_BODY_ORIG_UI_EVENT]",

    ".p2align 4",
    ".globl vi_body_ui_reply_stub",
    "vi_body_ui_reply_stub:",
    "push rcx", "push rdx", "push r8", "push r9", "push rax", "push r10", "push r11",
    "sub rsp, 0x60",
    "movups [rsp + 0x20], xmm0", "movups [rsp + 0x30], xmm1",
    "movups [rsp + 0x40], xmm2", "movups [rsp + 0x50], xmm3",
    "mov rcx, rdx",
    "mov rdx, r8",
    "call {reply_cb}",
    "movups xmm0, [rsp + 0x20]", "movups xmm1, [rsp + 0x30]",
    "movups xmm2, [rsp + 0x40]", "movups xmm3, [rsp + 0x50]",
    "add rsp, 0x60",
    "pop r11", "pop r10", "pop rax", "pop r9", "pop r8", "pop rdx", "pop rcx",
    "jmp qword ptr [rip + VI_BODY_ORIG_UI_REPLY]",

    ".p2align 4",
    ".globl vi_body_list_changed_stub",
    "vi_body_list_changed_stub:",
    "push rcx", "push rdx", "push r8", "push r9", "push rax", "push r10", "push r11",
    "sub rsp, 0x60",
    "movups [rsp + 0x20], xmm0", "movups [rsp + 0x30], xmm1",
    "movups [rsp + 0x40], xmm2", "movups [rsp + 0x50], xmm3",
    "mov r9d, 5",
    "call {list_cb}",
    "movups xmm0, [rsp + 0x20]", "movups xmm1, [rsp + 0x30]",
    "movups xmm2, [rsp + 0x40]", "movups xmm3, [rsp + 0x50]",
    "add rsp, 0x60",
    "pop r11", "pop r10", "pop rax", "pop r9", "pop r8", "pop rdx", "pop rcx",
    "jmp qword ptr [rip + VI_BODY_ORIG_LIST_CHANGED]",

    ".p2align 4",
    ".globl vi_body_list_add_stub",
    "vi_body_list_add_stub:",
    "push rcx", "push rdx", "push r8", "push r9", "push rax", "push r10", "push r11",
    "sub rsp, 0x60",
    "movups [rsp + 0x20], xmm0", "movups [rsp + 0x30], xmm1",
    "movups [rsp + 0x40], xmm2", "movups [rsp + 0x50], xmm3",
    "xor r8d, r8d",
    "mov r9d, 1",
    "call {list_cb}",
    "movups xmm0, [rsp + 0x20]", "movups xmm1, [rsp + 0x30]",
    "movups xmm2, [rsp + 0x40]", "movups xmm3, [rsp + 0x50]",
    "add rsp, 0x60",
    "pop r11", "pop r10", "pop rax", "pop r9", "pop r8", "pop rdx", "pop rcx",
    "jmp qword ptr [rip + VI_BODY_ORIG_LIST_ADD]",

    ".p2align 4",
    ".globl vi_body_list_refresh_stub",
    "vi_body_list_refresh_stub:",
    "push rcx", "push rdx", "push r8", "push r9", "push rax", "push r10", "push r11",
    "sub rsp, 0x60",
    "movups [rsp + 0x20], xmm0", "movups [rsp + 0x30], xmm1",
    "movups [rsp + 0x40], xmm2", "movups [rsp + 0x50], xmm3",
    "xor r8d, r8d",
    "mov r9d, 2",
    "call {list_cb}",
    "movups xmm0, [rsp + 0x20]", "movups xmm1, [rsp + 0x30]",
    "movups xmm2, [rsp + 0x40]", "movups xmm3, [rsp + 0x50]",
    "add rsp, 0x60",
    "pop r11", "pop r10", "pop rax", "pop r9", "pop r8", "pop rdx", "pop rcx",
    "jmp qword ptr [rip + VI_BODY_ORIG_LIST_REFRESH]",

    event_cb = sym on_ui_event_cb,
    reply_cb = sym on_ui_reply_cb,
    list_cb = sym on_ui_list_cb,
);

pub(crate) fn read_safe<T: Copy>(at: usize) -> Option<T> {
    if !is_valid_ptr(at) {
        return None;
    }
    let mut v = core::mem::MaybeUninit::<T>::zeroed();
    let mut got = 0usize;
    let ok = unsafe {
        ReadProcessMemory(
            GetCurrentProcess(),
            at as *const core::ffi::c_void,
            v.as_mut_ptr() as *mut core::ffi::c_void,
            size_of::<T>(),
            &mut got,
        )
    };
    (ok != 0 && got == size_of::<T>()).then(|| unsafe { v.assume_init() })
}

pub(crate) fn current_script_ctx() -> usize {
    let idx = rva::TLS_INDEX.load(Ordering::Acquire);
    if idx == u32::MAX {
        return 0;
    }
    let tls_arr: usize;
    unsafe {
        std::arch::asm!("mov {}, qword ptr gs:[0x58]", out(reg) tls_arr, options(nostack, readonly, preserves_flags));
    }
    if tls_arr == 0 {
        return 0;
    }
    let tb = read_safe::<usize>(tls_arr + (idx as usize) * 8).unwrap_or(0);
    if tb == 0 {
        0
    } else {
        read_safe::<usize>(tb + 0x1470).unwrap_or(0)
    }
}

#[inline]
fn row_index_for_hash(h: u32) -> Option<usize> {
    let n = MAX_ROWS as u32;
    if h >= TXT_ROW_BASE_A && h < TXT_ROW_BASE_A + n {
        Some((h - TXT_ROW_BASE_A) as usize)
    } else if h >= TXT_ROW_BASE_B && h < TXT_ROW_BASE_B + n {
        Some((h - TXT_ROW_BASE_B) as usize)
    } else {
        None
    }
}

#[inline]
fn current_row_hash(i: usize) -> u32 {
    let h = ROW_HASH[i].load(Ordering::Acquire);
    if h != 0 { h } else { TXT_ROW_BASE_A + i as u32 }
}

#[inline]
fn empty_live_item() -> LiveShopItem {
    LiveShopItem {
        root_hash: 0,
        is_object: false,
        addr: 0,
        expected_hdr: 0,
        word_mask: 0,
        list_obj: 0,
        list_index: u32::MAX,
    }
}

fn clear_live_items() {
    LIVE_LIST_OBJ.store(0, Ordering::Release);
    LIVE_LIST_FIELD.store(0, Ordering::Release);
    LIVE_LIST_ROOT_OFF.store(usize::MAX, Ordering::Release);
    if let Ok(mut items) = LIVE_ITEMS.try_lock() {
        for it in items.iter_mut() {
            *it = empty_live_item();
        }
    }
}

#[inline]
fn has_valid_live_list_for_ctx(ctx_hint: usize) -> bool {
    let list_obj = LIVE_LIST_OBJ.load(Ordering::Acquire);
    let root_off = LIVE_LIST_ROOT_OFF.load(Ordering::Acquire);
    if list_obj == 0 || root_off == usize::MAX {
        return false;
    }
    if let Some((_, live_root, _)) = resolve_live_shop_root(ctx_hint) {
        if (0x1_0000_0000..0x7FFF_FFFF_FFFF).contains(&live_root) {
            return read_safe::<usize>(live_root + root_off) == Some(list_obj);
        }
    }
    let list_field = LIVE_LIST_FIELD.load(Ordering::Acquire);
    list_field != 0 && read_safe::<usize>(list_field) == Some(list_obj)
}

#[inline]
fn has_valid_live_list() -> bool {
    has_valid_live_list_for_ctx(0)
}

#[inline]
fn item_quality(it: LiveShopItem) -> u8 {
    if it.addr == 0 || it.word_mask == 0 {
        return 0;
    }
    let has_list = is_valid_ptr(it.list_obj) && it.list_index != u32::MAX;
    let has_label_off = (it.word_mask & LABEL_TEXT_WORD_MASK) != 0;
    match (has_list, has_label_off) {
        (true, true) => 4,
        (true, false) => 2,
        (false, true) => 3,
        (false, false) => 1,
    }
}

/// Pure read-only inspection of a candidate `shop_item` struct for any of our unique Body Studio
/// row hashes (`0xBEBE_6010..0xBEBE_6070`). Never mutates global `LIVE_ITEMS`.
fn inspect_shop_item_obj(
    root_hash: u32,
    addr: usize,
    list_obj: usize,
    list_index: u32,
) -> Option<(usize, LiveShopItem)> {
    if !is_valid_ptr(addr) {
        return None;
    }
    let mut words = [0u32; 64];
    let n_words = if let Some(w64) = read_safe::<[u32; 64]>(addr) {
        words = w64;
        64
    } else if let Some(w16) = read_safe::<[u32; 16]>(addr) {
        words[..16].copy_from_slice(&w16);
        16
    } else {
        return None;
    };

    let mut matched_row: Option<usize> = None;
    let mut word_mask: u64 = 0;
    for wi in 0..n_words {
        if let Some(ri) = row_index_for_hash(words[wi]) {
            match matched_row {
                None => {
                    matched_row = Some(ri);
                    word_mask |= 1u64 << wi;
                }
                Some(prev) if prev == ri => {
                    word_mask |= 1u64 << wi;
                }
                _ => {}
            }
        }
    }
    let ri = matched_row?;
    let hdr = read_safe::<u64>(addr)?;
    Some((
        ri,
        LiveShopItem {
            root_hash,
            is_object: true,
            addr,
            expected_hdr: hdr,
            word_mask,
            list_obj,
            list_index,
        },
    ))
}

/// Pure read-only walk of a single GC script `List<T>` or native script array to collect its
/// matching Body Studio rows without mutating global `LIVE_ITEMS`.
fn collect_script_list_rows(
    root_hash: u32,
    list_ptr: usize,
    depth: u8,
    budget: &mut usize,
    out: &mut [LiveShopItem; MAX_ROWS],
) -> usize {
    if depth > 3 || *budget == 0 || !(0x1_0000_0000..0x7FFF_FFFF_FFFF).contains(&list_ptr) {
        return 0;
    }
    *budget -= 1;
    let mut hits = 0usize;
    let record = |out: &mut [LiveShopItem; MAX_ROWS], ri: usize, cand: LiveShopItem| {
        if item_quality(cand) >= item_quality(out[ri]) {
            out[ri] = cand;
        }
    };

    // Layout A (MEASURED LIVE on `SHOP_ROOT`'s `ItemSource` & `CategoryList`):
    // `{ +0x00: type_qword, +0x08: elems_ptr, +0x10: count: u32, +0x14: cap: u32 }`.
    if let (Some(elems_ptr), Some(cnt), Some(cap)) = (
        read_safe::<usize>(list_ptr + 0x08),
        read_safe::<u32>(list_ptr + 0x10),
        read_safe::<u32>(list_ptr + 0x14),
    ) {
        if (0x1_0000_0000..0x7FFF_FFFF_FFFF).contains(&elems_ptr)
            && cnt >= 1
            && cnt <= 256
            && cap >= cnt
            && cap <= 512
        {
            let n = (cnt as usize).min(MAX_ROWS);
            let has_arr_hdr = read_safe::<u32>(elems_ptr + 0x08).is_some_and(|x| x >= cnt && x <= 512)
                && read_safe::<u32>(elems_ptr + 0x0C).is_some_and(|c| c >= cnt && c <= 512);
            let candidates: &[usize] = if has_arr_hdr {
                &[elems_ptr + 0x28, elems_ptr]
            } else {
                &[elems_ptr, elems_ptr + 0x28]
            };
            for &data_base in candidates {
                let mut base_hits = 0usize;
                for k in 0..n {
                    if let Some(elem) = read_safe::<usize>(data_base + k * 8) {
                        if (0x1_0000_0000..0x7FFF_FFFF_FFFF).contains(&elem) {
                            if let Some((ri, item)) = inspect_shop_item_obj(root_hash, elem, list_ptr, k as u32) {
                                record(out, ri, item);
                                base_hits += 1;
                            }
                        }
                    }
                }
                if base_hits > 0 {
                    hits += base_hits;
                    return hits;
                }
                if depth < 2 {
                    for k in 0..n {
                        if *budget == 0 {
                            break;
                        }
                        if let Some(elem) = read_safe::<usize>(data_base + k * 8) {
                            if (0x1_0000_0000..0x7FFF_FFFF_FFFF).contains(&elem) {
                                if let Some(qs) = read_safe::<[usize; 12]>(elem) {
                                    for &q in &qs[1..] {
                                        if *budget == 0 {
                                            break;
                                        }
                                        if (0x1_0000_0000..0x7FFF_FFFF_FFFF).contains(&q) {
                                            if let Some((ri, item)) =
                                                inspect_shop_item_obj(root_hash, q, list_ptr, k as u32)
                                            {
                                                record(out, ri, item);
                                                base_hits += 1;
                                            } else {
                                                base_hits += collect_script_list_rows(
                                                    root_hash,
                                                    q,
                                                    depth + 1,
                                                    budget,
                                                    out,
                                                );
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
                if base_hits > 0 {
                    hits += base_hits;
                    return hits;
                }
            }
        }
    }

    // Layout B: Native script array `{ desc, count: u32, cap: u32, ..., elems at +0x28 }`.
    if let (Some(cnt), Some(cap)) = (read_safe::<u32>(list_ptr + 0x08), read_safe::<u32>(list_ptr + 0x0C)) {
        if cnt >= 1 && cnt <= 256 && cap >= cnt && cap <= 512 {
            let n = (cnt as usize).min(MAX_ROWS);
            for k in 0..n {
                if let Some(elem) = read_safe::<usize>(list_ptr + 0x28 + k * 8) {
                    if (0x1_0000_0000..0x7FFF_FFFF_FFFF).contains(&elem) {
                        if let Some((ri, item)) = inspect_shop_item_obj(root_hash, elem, list_ptr, k as u32) {
                            record(out, ri, item);
                            hits += 1;
                        } else if let Some(inner) = read_safe::<usize>(elem + 0x08) {
                            if (0x1_0000_0000..0x7FFF_FFFF_FFFF).contains(&inner) {
                                if let Some((ri, item)) =
                                    inspect_shop_item_obj(root_hash, inner, list_ptr, k as u32)
                                {
                                    record(out, ri, item);
                                    hits += 1;
                                }
                            }
                        }
                    }
                }
            }
            if hits > 0 {
                return hits;
            }
        }
    }

    // Fallback: scan first 8 qwords of `list_ptr` for nested array/element pointers.
    if depth < 2 {
        if let Some(qs) = read_safe::<[usize; 8]>(list_ptr) {
            for &q in &qs[1..] {
                if *budget == 0 {
                    break;
                }
                if (0x1_0000_0000..0x7FFF_FFFF_FFFF).contains(&q) {
                    if let Some((ri, item)) = inspect_shop_item_obj(root_hash, q, list_ptr, u32::MAX) {
                        record(out, ri, item);
                        hits += 1;
                    } else {
                        hits += collect_script_list_rows(root_hash, q, depth + 1, budget, out);
                    }
                }
            }
        }
    }
    hits
}

/// Scans a candidate script UI object or field address for any of our unique Body Studio row
/// hashes (`0xBEBE_6010..0xBEBE_6070`) and records its live address + owning `ItemSource` list/index.
fn scan_and_capture(
    is_object: bool,
    root_hash: u32,
    addr: usize,
    allow_write: bool,
    list_obj: usize,
    list_index: u32,
) -> bool {
    if !is_valid_ptr(addr) {
        return false;
    }
    // Once we have locked onto the live primary `ItemSource` list from `SHOP_ROOT`, never let
    // unrelated `UI_EVENT`/`UI_REPLY`/secondary-list callbacks overwrite `LIVE_ITEMS`!
    if has_valid_live_list() {
        let primary = LIVE_LIST_OBJ.load(Ordering::Acquire);
        if list_obj != primary {
            return false;
        }
    }
    // 1. Direct field match (`RVA_UI_EVENT` pointing right at a `u32` label hash field).
    if !is_object {
        if let Some(w0) = read_safe::<u32>(addr) {
            if let Some(ri) = row_index_for_hash(w0) {
                let ctx = current_script_ctx();
                if ctx != 0 {
                    SHOP_CTX.store(ctx, Ordering::Release);
                }
                let neighbor = read_safe::<u32>(addr + 4).unwrap_or(0) as u64;
                let cand = LiveShopItem {
                    root_hash,
                    is_object: false,
                    addr,
                    expected_hdr: neighbor,
                    word_mask: 1,
                    list_obj,
                    list_index,
                };
                if let Ok(mut items) = LIVE_ITEMS.try_lock() {
                    let prev = items[ri];
                    let prev_live = prev.addr != 0
                        && (!prev.is_object || read_safe::<u64>(prev.addr) == Some(prev.expected_hdr));
                    if !prev_live || item_quality(cand) >= item_quality(prev) {
                        items[ri] = cand;
                    }
                }
                if allow_write {
                    let want_h = current_row_hash(ri);
                    if w0 != want_h {
                        unsafe { (addr as *mut u32).write_unaligned(want_h) };
                    }
                }
                if !LOGGED_FIRST_ROW.swap(true, Ordering::AcqRel) {
                    tracing::info!(
                        "vi_body: captured live Wardrobe field row[{ri}] root={root_hash:#010x} at {addr:#x} (ctx={ctx:#x})"
                    );
                }
                return true;
            }
        }
    }

    // 2. Object / struct scan via pure `inspect_shop_item_obj`.
    let Some((ri, cand)) = inspect_shop_item_obj(root_hash, addr, list_obj, list_index) else {
        return false;
    };
    let ctx = current_script_ctx();
    if ctx != 0 {
        SHOP_CTX.store(ctx, Ordering::Release);
    }
    if let Ok(mut items) = LIVE_ITEMS.try_lock() {
        let prev = items[ri];
        let prev_live = prev.addr != 0
            && (!prev.is_object || read_safe::<u64>(prev.addr) == Some(prev.expected_hdr));
        if !prev_live || item_quality(cand) >= item_quality(prev) {
            items[ri] = cand;
        }
    }
    if allow_write {
        let want_h = current_row_hash(ri);
        for wi in 0..64 {
            if (cand.word_mask & (1u64 << wi)) != 0 {
                let fa = addr + wi * 4;
                if read_safe::<u32>(fa).is_some_and(|cur| cur != want_h && row_index_for_hash(cur) == Some(ri)) {
                    unsafe { (fa as *mut u32).write_unaligned(want_h) };
                }
            }
        }
    }
    if !LOGGED_FIRST_ROW.swap(true, Ordering::AcqRel) {
        tracing::info!(
            "vi_body: captured live Wardrobe obj row[{ri}] root={root_hash:#010x} at {addr:#x} (mask={:#x}, list={list_obj:#x}[{list_index}], ctx={ctx:#x})",
            cand.word_mask
        );
    }
    true
}

/// Walks a GC script `List<T>` object (`{+0x00 type, +0x08 elems_ptr, +0x10 count: u32, +0x14 cap: u32}`,
/// measured live on `SHOP_ROOT`'s `CategoryList`) or native script array (`{+0x08 count, +0x0C cap, +0x28 elems[]}`)
/// safely via `ReadProcessMemory` to locate live `shop_item` row objects and their exact `ItemSource` indices.
fn scan_script_list(root_hash: u32, list_ptr: usize, depth: u8, budget: &mut usize, allow_write: bool) -> usize {
    if depth > 3 || *budget == 0 || !(0x1_0000_0000..0x7FFF_FFFF_FFFF).contains(&list_ptr) {
        return 0;
    }
    *budget -= 1;
    let mut hits = 0usize;

    // Layout A (MEASURED LIVE on `SHOP_ROOT`'s `cat_list`):
    // `{ +0x00: type_qword, +0x08: elems_ptr, +0x10: count: u32, +0x14: cap: u32 }`.
    if let (Some(elems_ptr), Some(cnt), Some(cap)) = (
        read_safe::<usize>(list_ptr + 0x08),
        read_safe::<u32>(list_ptr + 0x10),
        read_safe::<u32>(list_ptr + 0x14),
    ) {
        if (0x1_0000_0000..0x7FFF_FFFF_FFFF).contains(&elems_ptr)
            && cnt >= 1
            && cnt <= 256
            && cap >= cnt
            && cap <= 512
        {
            let n = (cnt as usize).min(MAX_ROWS);
            let has_arr_hdr = read_safe::<u32>(elems_ptr + 0x08).is_some_and(|x| x >= cnt && x <= 512)
                && read_safe::<u32>(elems_ptr + 0x0C).is_some_and(|c| c >= cnt && c <= 512);
            let candidates: &[usize] = if has_arr_hdr {
                &[elems_ptr + 0x28, elems_ptr]
            } else {
                &[elems_ptr, elems_ptr + 0x28]
            };
            for &data_base in candidates {
                let mut base_hits = 0usize;
                // Pass 1: fast direct check of all `0..n` list elements (captures all 33/33 `shop_item`
                // rows immediately without burning scan budget on non-row pointers).
                for k in 0..n {
                    if let Some(elem) = read_safe::<usize>(data_base + k * 8) {
                        if (0x1_0000_0000..0x7FFF_FFFF_FFFF).contains(&elem)
                            && scan_and_capture(true, root_hash, elem, allow_write, list_ptr, k as u32)
                        {
                            base_hits += 1;
                        }
                    }
                }
                if base_hits > 0 {
                    hits += base_hits;
                    return hits;
                }
                // Pass 2: recurse into nested wrapper/category objects only if direct pass found 0 rows.
                if depth < 2 {
                    for k in 0..n {
                        if *budget == 0 {
                            break;
                        }
                        if let Some(elem) = read_safe::<usize>(data_base + k * 8) {
                            if (0x1_0000_0000..0x7FFF_FFFF_FFFF).contains(&elem) {
                                if let Some(qs) = read_safe::<[usize; 12]>(elem) {
                                    for &q in &qs[1..] {
                                        if *budget == 0 {
                                            break;
                                        }
                                        if (0x1_0000_0000..0x7FFF_FFFF_FFFF).contains(&q) {
                                            if scan_and_capture(true, root_hash, q, allow_write, list_ptr, k as u32) {
                                                base_hits += 1;
                                            } else {
                                                base_hits += scan_script_list(root_hash, q, depth + 1, budget, allow_write);
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
                if base_hits > 0 {
                    hits += base_hits;
                    return hits;
                }
            }
        }
    }

    // Layout B: Native script array `{ desc, count: u32, cap: u32, ..., elems at +0x28 }`.
    if let (Some(cnt), Some(cap)) = (read_safe::<u32>(list_ptr + 0x08), read_safe::<u32>(list_ptr + 0x0C)) {
        if cnt >= 1 && cnt <= 256 && cap >= cnt && cap <= 512 {
            let n = (cnt as usize).min(MAX_ROWS);
            for k in 0..n {
                if let Some(elem) = read_safe::<usize>(list_ptr + 0x28 + k * 8) {
                    if (0x1_0000_0000..0x7FFF_FFFF_FFFF).contains(&elem) {
                        if scan_and_capture(true, root_hash, elem, allow_write, list_ptr, k as u32) {
                            hits += 1;
                        } else if let Some(inner) = read_safe::<usize>(elem + 0x08) {
                            if (0x1_0000_0000..0x7FFF_FFFF_FFFF).contains(&inner)
                                && scan_and_capture(true, root_hash, inner, allow_write, list_ptr, k as u32)
                            {
                                hits += 1;
                            }
                        }
                    }
                }
            }
            if hits > 0 {
                return hits;
            }
        }
    }

    // Fallback: scan first 8 qwords of `list_ptr` for nested array/element pointers.
    if depth < 2 {
        if let Some(qs) = read_safe::<[usize; 8]>(list_ptr) {
            for &q in &qs[1..] {
                if *budget == 0 {
                    break;
                }
                if (0x1_0000_0000..0x7FFF_FFFF_FFFF).contains(&q) {
                    if scan_and_capture(true, root_hash, q, allow_write, list_ptr, u32::MAX) {
                        hits += 1;
                    } else {
                        hits += scan_script_list(root_hash, q, depth + 1, budget, allow_write);
                    }
                }
            }
        }
    }
    hits
}

/// Captures `SHOP_ROOT` list updates from `0x044D_1230` (op=5), `0x044D_13A0` (op=1), and `0x044D_14C0` (op=2).
extern "C" fn on_ui_list_cb(root_hash: u32, list_obj: usize, index: u32, op: u32) {
    if IN_OUR_REFRESH.with(|f| f.get()) || !IN_WARDROBE.load(Ordering::Relaxed) {
        return;
    }
    if root_hash == 0 || !is_valid_ptr(list_obj) {
        return;
    }
    if root_hash == SHOP_ROOT {
        let ctx = current_script_ctx();
        if ctx != 0 {
            SHOP_CTX.store(ctx, Ordering::Release);
        }
    }
    let mut budget = 160usize;
    let found = scan_script_list(root_hash, list_obj, 0, &mut budget, true);
    if found >= 4 {
        if root_hash == SHOP_ROOT {
            LAST_BODY_LIST_SEEN_MS.store(crate::now_ms(), Ordering::Release);
        }
        tracing::info!(
            "vi_body: captured {found} live Wardrobe row(s) via UI list op={op} root={root_hash:#010x} list={list_obj:#x}"
        );
        return;
    }
    if root_hash == SHOP_ROOT
        && !LOGGED_FIRST_ROW.load(Ordering::Relaxed)
        && PROBE_LIST_BUDGET
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_sub(1))
            .is_ok()
    {
        let q = read_safe::<[u64; 6]>(list_obj).unwrap_or([0; 6]);
        tracing::info!(
            "vi_body [probe ui_list op={op} idx={index}]: list={list_obj:#x} q=[{:x} {:x} {:x} {:x} {:x} {:x}]",
            q[0], q[1], q[2], q[3], q[4], q[5]
        );
    }
}

/// Looks up `SHOP_ROOT` (`0x37A2_5411`) directly in the game's global UI binding manager
/// (`[base + 0x09E2_4DA8]`, verified from `0x140787A40` / `0x140787B50` / `0x1456B6C80`),
/// reads the GC-tracked handle at `binding + 0x4C0` (`ScriptRootNode + 0x4C8`, verified from
/// `0x141CB7F30` & `0x1459D443C`), and resolves its **current live GC address** via
/// `0x141541024..0x14154104C` using `ReadProcessMemory` exclusively.
/// Immune to GC heap compaction / object movement!
pub(crate) fn resolve_live_shop_root(ctx_hint: usize) -> Option<(usize, usize, u32)> {
    let b = base();
    if b == 0 {
        return None;
    }
    let ui_mgr = read_safe::<usize>(b + RVA_UI_MGR_PTR)?;
    if !is_valid_ptr(ui_mgr) {
        return None;
    }
    let num_groups = read_safe::<u32>(ui_mgr + 0x18)? as usize;
    let table = read_safe::<usize>(ui_mgr + 0x20)?;
    if num_groups == 0 || num_groups > 1024 || !is_valid_ptr(table) {
        return None;
    }
    let mut binding = 0usize;
    for g in 0..num_groups {
        let group = table + g * 0x190;
        let Some(ctrl) = read_safe::<[u8; 16]>(group) else {
            break;
        };
        for s in 0..16 {
            if (ctrl[s] & 0x80) == 0 {
                let entry = group + 0x10 + s * 0x18;
                if read_safe::<u32>(entry) == Some(SHOP_ROOT) {
                    binding = read_safe::<usize>(entry + 0x08).unwrap_or(0);
                    break;
                }
            }
        }
        if binding != 0 {
            break;
        }
    }
    if !is_valid_ptr(binding) {
        return None;
    }
    let gc_handle = read_safe::<u32>(binding + 0x4C0)?;
    if (gc_handle & 0x8000_0000) == 0 {
        return None;
    }
    let ctx = if ctx_hint != 0 {
        ctx_hint
    } else {
        let sc = SHOP_CTX.load(Ordering::Acquire);
        if sc != 0 { sc } else { current_script_ctx() }
    };
    if !is_valid_ptr(ctx) {
        return Some((binding, 0, gc_handle));
    }
    let kind = (gc_handle & 0x0F) as usize;
    let idx = ((gc_handle >> 4) & 0xFFFF) as usize;
    let tbl_off = 0x1590 + kind * 0x40;
    let table_ptr = read_safe::<usize>(ctx + tbl_off)?;
    let stride = read_safe::<u32>(ctx + tbl_off + 0x0C)? as usize;
    if !is_valid_ptr(table_ptr) || stride == 0 || stride > 64 {
        return Some((binding, 0, gc_handle));
    }
    let raw = read_safe::<u64>(table_ptr + idx * stride)?;
    let live_root = (raw & 0x00FF_FFFF_FFFF_FFFF) as usize;
    Some((binding, live_root, gc_handle))
}

/// Resolves the **current live GC address** of `SHOP_ROOT` (`shop_controller_menu`) directly from
/// the game's global UI binding table (`RVA_UI_MGR_PTR`), scores each candidate list independently,
/// and commits **only** the winning primary `ItemSource` list (`mask & 0x400` at `+0x28`) into
/// `LIVE_ITEMS`. 100% read-only (`ReadProcessMemory`, never mutates `LIVE_ITEMS` mid-walk).
fn rescan_shop_root_for_rows(ctx_hint: usize, trigger_redraw: bool) -> usize {
    let resolved = resolve_live_shop_root(ctx_hint);
    let (binding, live_root, gc_handle) = resolved.unwrap_or((0, 0, 0));
    let active_len = SESSION
        .try_lock()
        .map(|s| rows_for_slot(s.active_slot).len())
        .unwrap_or(FEMALE_ROWS.len());
    let mut found = 0usize;
    let mut budget = 4096usize;
    let mut best_score = 0usize;
    let mut best_unique = 0usize;
    let mut best_label_hits = 0usize;
    let mut best_list_obj = 0usize;
    let mut best_list_field = 0usize;
    let mut best_list_off = usize::MAX;
    let mut best_rows = [empty_live_item(); MAX_ROWS];

    if (0x1_0000_0000..0x7FFF_FFFF_FFFF).contains(&live_root) {
        // Walk every pointer-sized field of `live_root` (`+0x00 .. +0xC00`).
        for off in (0..0xC00).step_by(8) {
            if budget == 0 {
                break;
            }
            let field_addr = live_root + off;
            if let Some(p) = read_safe::<usize>(field_addr) {
                if (0x1_0000_0000..0x7FFF_FFFF_FFFF).contains(&p) {
                    let mut cand = [empty_live_item(); MAX_ROWS];
                    // Only inspect actual script lists (`ItemSource`), NEVER single cached
                    // `LastFocusedItem` / preview pointers on `SHOP_ROOT` (which stay stale after
                    // switching back to OUTFITS or other clothing tabs!).
                    let sub_hits = collect_script_list_rows(SHOP_ROOT, p, 0, &mut budget, &mut cand);
                    if sub_hits >= 4 {
                        found += sub_hits;
                        let mut unique = 0usize;
                        let mut list_hits = 0usize;
                        let mut label_list_hits = 0usize;
                        for it in &cand {
                            if it.addr != 0 {
                                unique += 1;
                                if is_valid_ptr(it.list_obj) && it.list_index != u32::MAX {
                                    list_hits += 1;
                                    if (it.word_mask & LABEL_TEXT_WORD_MASK) != 0 {
                                        label_list_hits += 1;
                                    }
                                }
                            }
                        }
                        if list_hits >= 4 && unique >= 4 {
                            let score = label_list_hits * 10_000 + list_hits * 100 + unique;
                            if score > best_score {
                                best_score = score;
                                best_unique = unique;
                                best_label_hits = label_list_hits;
                                best_list_obj = p;
                                best_list_field = field_addr;
                                best_list_off = off;
                                best_rows = cand;
                            }
                            if label_list_hits >= active_len {
                                break;
                            }
                        }
                    }
                }
            }
        }
    }

    if best_list_obj != 0 && best_unique >= 4 {
        LAST_BODY_LIST_SEEN_MS.store(crate::now_ms(), Ordering::Release);
        if let Ok(mut items) = LIVE_ITEMS.try_lock() {
            *items = best_rows;
        }
        LIVE_LIST_OBJ.store(best_list_obj, Ordering::Release);
        LIVE_LIST_FIELD.store(best_list_field, Ordering::Release);
        LIVE_LIST_ROOT_OFF.store(best_list_off, Ordering::Release);
    }

    if best_list_obj != 0 && best_unique >= 4 {
        if !LOGGED_RESCAN_SUMMARY.swap(true, Ordering::AcqRel) {
            tracing::info!(
                "vi_body: live SHOP_ROOT={live_root:#x} (binding={binding:#x}, handle={gc_handle:#x}) -> captured {best_unique}/{active_len} live row(s) (label_0x28={best_label_hits}, hits={found}, ItemSource={best_list_obj:#x} at field={best_list_field:#x})"
            );
        }
        if trigger_redraw {
            NEED_SHOP_REDRAW.store(true, Ordering::Release);
        }
    } else if !LOGGED_RESCAN_DUMP.swap(true, Ordering::AcqRel) {
        let mut diag = format!(
            "binding={binding:#x} handle={gc_handle:#x} live_root={live_root:#x} shop_ctx={:#x}",
            SHOP_CTX.load(Ordering::Relaxed)
        );
        if (0x1_0000_0000..0x7FFF_FFFF_FFFF).contains(&live_root) {
            let mut lists = Vec::new();
            for off in (0..0xC00).step_by(8) {
                if let Some(p) = read_safe::<usize>(live_root + off) {
                    if (0x1_0000_0000..0x7FFF_FFFF_FFFF).contains(&p) {
                        if let (Some(ep), Some(c), Some(cap)) = (
                            read_safe::<usize>(p + 0x08),
                            read_safe::<u32>(p + 0x10),
                            read_safe::<u32>(p + 0x14),
                        ) {
                            if (0x1_0000_0000..0x7FFF_FFFF_FFFF).contains(&ep)
                                && c >= 1
                                && c <= 256
                                && cap >= c
                                && cap <= 512
                            {
                                let first_el = read_safe::<usize>(ep + 0x28)
                                    .filter(|x| (0x1_0000_0000..0x7FFF_FFFF_FFFF).contains(x))
                                    .or_else(|| read_safe::<usize>(ep))
                                    .unwrap_or(0);
                                let fw = read_safe::<[u32; 8]>(first_el).unwrap_or([0; 8]);
                                lists.push(format!(
                                    "+{off:#x}:{p:#x}(c={c},ep={ep:#x},e0={first_el:#x}:[{:08x},{:08x},{:08x},{:08x},{:08x},{:08x}])",
                                    fw[0], fw[1], fw[2], fw[3], fw[4], fw[5]
                                ));
                            }
                        }
                    }
                }
            }
            diag.push_str(&format!(" live_lists={lists:?}"));
        }
        tracing::info!("vi_body [live rescan diag]: {diag}");
    }
    if best_list_obj != 0 && best_unique >= 4 {
        best_unique
    } else {
        0
    }
}

/// Authoritative ground-truth check: returns `true` iff the Xbox title's live `SHOP_ROOT` currently
/// displays our Body Studio `ItemSource` list (`>= 4` live `0xBEBE_6400..0xBEBE_65FF` rows).
/// Never matches a single stale `LastFocusedItem` pointer so OUTFITS/clothing tabs are never hijacked.
fn live_shop_root_shows_body_studio(ctx_hint: usize) -> bool {
    if has_valid_live_list_for_ctx(ctx_hint) {
        if let Ok(items) = LIVE_ITEMS.try_lock() {
            let mut valid_rows = 0usize;
            for (i, it) in items.iter().enumerate() {
                if it.addr != 0
                    && it.is_object
                    && is_valid_ptr(it.list_obj)
                    && it.list_index != u32::MAX
                    && read_safe::<u64>(it.addr) == Some(it.expected_hdr)
                {
                    let mut matched = false;
                    for wi in 0..64 {
                        if (it.word_mask & (1u64 << wi)) != 0
                            && read_safe::<u32>(it.addr + wi * 4).and_then(row_index_for_hash) == Some(i)
                        {
                            matched = true;
                            break;
                        }
                    }
                    if matched {
                        valid_rows += 1;
                        if valid_rows >= 4 {
                            return true;
                        }
                    }
                }
            }
        }
    }
    rescan_shop_root_for_rows(ctx_hint, false) >= 4
}

/// Computes the exact visible tab bar index of `"Body Studio"` from the live `CategoryList`
/// visible tab count and the number of visible tabs following `TXT_TAB_BODY` in `wn.kids`.
/// - Jason (`0x5843_69CB`): 0 trailing tabs -> `vis_count - 1` (e.g. `6 - 1 = 5`).
/// - Lucia (`0xD1F7_F979`) with Mandy & Vicki ON: 1 trailing tab -> `vis_count - 2` (e.g. `8 - 2 = 6`).
/// - Lucia (`0xD1F7_F979`) with Mandy & Vicki OFF: 0 trailing tabs -> `vis_count - 1` (e.g. `7 - 1 = 6`).
#[inline]
fn compute_visible_body_tab_idx(vis_count: u32, trailing_after_body: u32) -> u32 {
    if vis_count > trailing_after_body {
        vis_count - 1 - trailing_after_body
    } else {
        u32::MAX
    }
}

/// Checks whether a live `CategoryList` (`fwuiDynamicList`, measured live as
/// `{ +0x00: type_qword, +0x08: elems_ptr, +0x10: count: u32, +0x14: cap: u32 }`) contains a
/// specific tab hash (e.g. `TXT_TAB_BODY = 0xBEBE_6000`), distinguishing the Safehouse Wardrobe
/// from Barber Shops, Hair Salons, Clothing Stores, and Tattoo Parlors.
fn cat_list_contains_hash(cat_list: usize, target_hash: u32) -> bool {
    let Some(cl) = read_safe::<[u64; 4]>(cat_list) else {
        return false;
    };
    let elems_ptr = cl[1] as usize;
    let cnt = (cl[2] & 0xFFFF_FFFF) as usize;
    let cap = ((cl[2] >> 32) & 0xFFFF_FFFF) as usize;
    if !(2..=16).contains(&cnt)
        || cap < cnt
        || cap > 512
        || !(0x1_0000_0000..0x7FFF_FFFF_FFFF).contains(&elems_ptr)
    {
        return false;
    }
    let has_arr_hdr = read_safe::<u32>(elems_ptr + 0x08).is_some_and(|x| (x as usize) >= cnt && x <= 512)
        && read_safe::<u32>(elems_ptr + 0x0C).is_some_and(|c| (c as usize) >= cnt && c <= 512);
    let bases: [usize; 2] = if has_arr_hdr {
        [elems_ptr + 0x28, elems_ptr]
    } else {
        [elems_ptr, elems_ptr + 0x28]
    };
    for data_base in bases {
        for k in 0..cnt {
            if let Some(elem) = read_safe::<usize>(data_base + k * 8) {
                if (0x1_0000_0000..0x7FFF_FFFF_FFFF).contains(&elem) {
                    if let Some(dws) = read_safe::<[u32; 64]>(elem) {
                        if dws.contains(&target_hash) {
                            return true;
                        }
                    } else if let Some(dws) = read_safe::<[u32; 32]>(elem) {
                        if dws.contains(&target_hash) {
                            return true;
                        }
                    }
                    if let Some(qs) = read_safe::<[usize; 8]>(elem) {
                        for &q in &qs[1..] {
                            if (0x1_0000_0000..0x7FFF_FFFF_FFFF).contains(&q) {
                                if let Some(dws) = read_safe::<[u32; 32]>(q) {
                                    if dws.contains(&target_hash) {
                                        return true;
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
    false
}

/// Captures live Wardrobe row fields & `CategoryList`/`ItemSource` pointers from `RVA_UI_EVENT`
/// (`0x056B_6B10`, field refresh).
extern "C" fn on_ui_event_cb(rdx: usize, r8: usize) {
    if IN_OUR_REFRESH.with(|f| f.get()) {
        return;
    }
    let Some(root_hash) = read_safe::<u32>(rdx) else {
        return;
    };
    if root_hash == 0 {
        return;
    }
    let mut in_w = IN_WARDROBE.load(Ordering::Relaxed);
    if in_w && scan_and_capture(false, root_hash, r8, true, 0, u32::MAX) {
        return;
    }
    if root_hash != SHOP_ROOT {
        return;
    }
    // Detect `StartCategoryIndex / CategoryListVisible / CategoryList` block (`wardrobe.rs:1817-1823`).
    // Sync the exact visible tab bar count & deterministic `Body Studio` visible tab index!
    if let Some(w) = read_safe::<[u32; 4]>(r8) {
        let tab_idx = w[0];
        let vis = (w[1] & 0xFF) as u8;
        let en = ((w[1] >> 8) & 0xFF) as u8;
        let cat_list = (w[2] as usize) | ((w[3] as usize) << 32);
        if tab_idx < 32 && vis <= 1 && en <= 1 && (0x1_0000_0000..0x7FFF_FFFF_FFFF).contains(&cat_list) {
            if let Some(cl) = read_safe::<[u64; 4]>(cat_list) {
                let vis_count = (cl[2] & 0xFFFF_FFFF) as usize;
                if vis_count == 0 {
                    // Backing out of a nested clothing subcategory (e.g. Tops / Accessories) emits
                    // a transient `vis=0, vis_count=0` CategoryList while `SHOP_ROOT` is still
                    // alive! Mark tab bar hidden, and ONLY clear `in_wardrobe` when `SHOP_ROOT`
                    // itself is actually gone (menu truly closed).
                    wardrobe_naked::set_tab_bar_visible(false);
                    if let Ok(mut s) = SESSION.try_lock() {
                        s.tab_bar_visible = false;
                    }
                    let shop_still_live =
                        resolve_live_shop_root(0).is_some_and(|(_, r, _)| is_valid_ptr(r));
                    if !shop_still_live && in_w && !SESSION.try_lock().is_ok_and(|s| s.on_body_tab) {
                        IN_WARDROBE.store(false, Ordering::Release);
                        if let Ok(mut s) = SESSION.try_lock() {
                            s.in_wardrobe = false;
                        }
                    }
                    return;
                }
                if (1..=16).contains(&vis_count) {
                    let last_cat = LAST_CATALOG.load(Ordering::Acquire);
                    let non_wardrobe_cat = is_non_wardrobe_catalog_active(last_cat);
                    let session_in_w = SESSION.try_lock().is_ok_and(|s| s.in_wardrobe);
                    let mut active_in_w = !non_wardrobe_cat && (in_w || session_in_w);
                    // Self-heal if `in_wardrobe` ever drifted false while the live Safehouse
                    // Wardrobe tab bar (literally containing our `TXT_TAB_BODY` tab) is onscreen.
                    if !active_in_w && vis == 1 && (2..=16).contains(&vis_count) {
                        let cur_slot = active_player_slot();
                        let tree_injected = TREE
                            .try_lock()
                            .is_ok_and(|t| if cur_slot.is_male() { t.jason.injected } else { t.lucia.injected });
                        if tree_injected && cat_list_contains_hash(cat_list, TXT_TAB_BODY) {
                            active_in_w = true;
                            LAST_CATALOG.store(
                                if cur_slot.is_male() { CAT_WARDROBE_JASON } else { CAT_WARDROBE_LUCIA },
                                Ordering::Release,
                            );
                            tracing::info!(
                                "vi_body [self-heal]: restored in_wardrobe from live CategoryList (tab={tab_idx} vis_count={vis_count})"
                            );
                        }
                    }
                    if non_wardrobe_cat && !active_in_w {
                        return;
                    }
                    if active_in_w {
                        let cur_slot = active_player_slot();
                        if !in_w {
                            IN_WARDROBE.store(true, Ordering::Release);
                            in_w = true;
                            if let Ok(mut s) = SESSION.try_lock() {
                                s.in_wardrobe = true;
                                s.tab_bar_visible = vis != 0;
                                s.wardrobe_gone_checks = 0;
                                if !s.on_body_tab {
                                    s.active_slot = cur_slot;
                                    if tab_idx < vis_count as u32 {
                                        s.cur_tab = tab_idx;
                                    }
                                }
                            }
                            refresh_all_labels(crate::now_ms());
                        } else if let Ok(mut s) = SESSION.try_lock() {
                            s.tab_bar_visible = vis != 0;
                            s.wardrobe_gone_checks = 0;
                            if !s.on_body_tab {
                                if s.active_slot != cur_slot {
                                    s.active_slot = cur_slot;
                                }
                                if vis == 1 && tab_idx < vis_count as u32 {
                                    s.cur_tab = tab_idx;
                                }
                            }
                        }
                        let (resolved_body_idx, trailing) = if let Ok(t) = TREE.try_lock() {
                            let r = if cur_slot.is_male() { &t.jason } else { &t.lucia };
                            if r.injected && vis_count >= 2 && r.raw_body_tab_idx != u32::MAX {
                                // Read live `wn.num_kids` to know if another tab (e.g. Mandy & Vicki)
                                // sits after `TXT_TAB_BODY` right now!
                                let live_num_kids = if is_valid_ptr(r.wardrobe_node) {
                                    read_safe::<u16>(r.wardrobe_node + 0x20)
                                        .map(u32::from)
                                        .unwrap_or(r.raw_total_tabs)
                                } else {
                                    r.raw_total_tabs
                                };
                                let tr = live_num_kids.saturating_sub(r.raw_body_tab_idx + 1);
                                (compute_visible_body_tab_idx(vis_count as u32, tr), tr)
                            } else {
                                (u32::MAX, 0)
                            }
                        } else {
                            (u32::MAX, 0)
                        };
                        let sig = ((vis_count as u64) << 32)
                            | ((trailing as u64) << 16)
                            | (resolved_body_idx as u64 & 0xFFFF);
                        if LAST_CATLIST_SIG.swap(sig, Ordering::AcqRel) != sig {
                            tracing::info!(
                                "vi_body: live CategoryList slot={} vis_count={vis_count} body_tab_idx={resolved_body_idx} trailing={trailing}",
                                cur_slot.display_name(),
                            );
                        }
                        if let Ok(mut t) = TREE.try_lock() {
                            t.total_tabs = vis_count as u32;
                            t.body_tab_idx = resolved_body_idx;
                        }
                    }
                }
            }
            if !in_w {
                return;
            }
            let ctx = current_script_ctx();
            if ctx != 0 {
                SHOP_CTX.store(ctx, Ordering::Release);
            }
            wardrobe_naked::set_tab_bar_visible(vis != 0);
            if tab_idx == 0 && vis == 1 {
                wardrobe_naked::on_outfits_visible(crate::now_ms());
            }
            let mut budget = 160usize;
            let mut found = scan_script_list(root_hash, cat_list, 0, &mut budget, true);
            if found == 0 {
                if let Some(win) = read_safe::<[usize; 16]>(r8.saturating_sub(0x20)) {
                    for &p in &win {
                        if budget == 0 {
                            break;
                        }
                        if p != cat_list && (0x1_0000_0000..0x7FFF_FFFF_FFFF).contains(&p) {
                            found += scan_script_list(root_hash, p, 0, &mut budget, true);
                        }
                    }
                }
            }
            if found > 0 {
                LAST_BODY_LIST_SEEN_MS.store(crate::now_ms(), Ordering::Release);
            }
            if found == 0
                && !LOGGED_FIRST_ROW.load(Ordering::Relaxed)
                && PROBE_EVENT_BUDGET
                    .try_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_sub(1))
                    .is_ok()
            {
                let cl = read_safe::<[u64; 6]>(cat_list).unwrap_or([0; 6]);
                tracing::info!(
                    "vi_body [probe ui_event SHOP_ROOT cat_list]: r8={r8:#x} tab={tab_idx} vis={vis} en={en} cat_list={cat_list:#x} cl=[{:x} {:x} {:x} {:x} {:x} {:x}] ctx={ctx:#x}",
                    cl[0], cl[1], cl[2], cl[3], cl[4], cl[5]
                );
            }
            return;
        }
    }
    if !in_w {
        return;
    }
    let ctx = current_script_ctx();
    if ctx != 0 {
        SHOP_CTX.store(ctx, Ordering::Release);
    }
    // Check if `r8` itself holds a pointer to a GC script list or row object.
    if let Some(ptr) = read_safe::<usize>(r8) {
        if (0x1_0000_0000..0x7FFF_FFFF_FFFF).contains(&ptr) {
            let mut budget = 64usize;
            if scan_and_capture(true, root_hash, ptr, true, 0, u32::MAX)
                || scan_script_list(root_hash, ptr, 0, &mut budget, true) > 0
            {
                LAST_BODY_LIST_SEEN_MS.store(crate::now_ms(), Ordering::Release);
                return;
            }
        }
    }
    if !LOGGED_FIRST_ROW.load(Ordering::Relaxed)
        && PROBE_EVENT_BUDGET
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_sub(1))
            .is_ok()
    {
        let w = read_safe::<[u32; 8]>(r8).unwrap_or([0; 8]);
        tracing::info!(
            "vi_body [probe ui_event SHOP_ROOT]: r8={r8:#x} ctx={ctx:#x} w0..8=[{:08x} {:08x} {:08x} {:08x} {:08x} {:08x} {:08x} {:08x}]",
            w[0], w[1], w[2], w[3], w[4], w[5], w[6], w[7]
        );
    }
}

/// Captures live `shop_item` GC objects from `RVA_UI_REPLY` (`0x0230_C540`, whole-object refresh).
extern "C" fn on_ui_reply_cb(rdx: usize, r8: usize) {
    if IN_OUR_REFRESH.with(|f| f.get()) || !IN_WARDROBE.load(Ordering::Relaxed) {
        return;
    }
    let Some(root_hash) = read_safe::<u32>(rdx) else {
        return;
    };
    if root_hash == 0 {
        return;
    }
    if scan_and_capture(true, root_hash, r8, true, 0, u32::MAX) {
        return;
    }
    if root_hash == SHOP_ROOT
        && !LOGGED_FIRST_ROW.load(Ordering::Relaxed)
        && PROBE_REPLY_BUDGET
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_sub(1))
            .is_ok()
    {
        let ctx = current_script_ctx();
        let w = read_safe::<[u32; 12]>(r8).unwrap_or([0; 12]);
        tracing::info!(
            "vi_body [probe ui_reply SHOP_ROOT]: r8={r8:#x} ctx={ctx:#x} w0..12=[{:08x} {:08x} {:08x} {:08x} {:08x} {:08x} {:08x} {:08x} {:08x} {:08x} {:08x} {:08x}]",
            w[0], w[1], w[2], w[3], w[4], w[5], w[6], w[7], w[8], w[9], w[10], w[11]
        );
    }
}

/// Runs directly inside `wardrobe_studio::tick()` (`scrThread::UpdateAll`, proven live script
/// thread with GC context `ctx != 0`) under the recursive natives lock (`0x140004B40`/`0x144D9DAB0`)
/// to patch each dirty `shop_item`'s ping-pong `LabelText` hash (`+0x28`) and push live updates to
/// Scaleform via `RVA_UI_REFRESH_FIELD` (`0x1444D1200`), `RVA_UI_REFRESH_OBJECT` (`0x1444D11D0`),
/// and `RVA_UI_LIST_CHANGED` (`0x1444D1230`, `CollectionChanged op=5 ItemChanged`).
fn flush_live_shop_redraw() {
    if IN_FLUSH_REDRAW.with(|f| f.get()) || !NEED_SHOP_REDRAW.load(Ordering::Acquire) {
        return;
    }
    let cur_ctx = current_script_ctx();
    if cur_ctx == 0 {
        return;
    }
    let b = base();
    if b == 0 || !HAVE_NATIVES_UNLOCK.load(Ordering::Relaxed) {
        return;
    }
    let can_field = HAVE_REFRESH_FIELD.load(Ordering::Relaxed);
    let can_obj = HAVE_REFRESH_OBJECT.load(Ordering::Relaxed);
    let can_list = HAVE_LIST_CHANGED.load(Ordering::Relaxed);
    if !can_field && !can_obj && !can_list {
        NEED_SHOP_REDRAW.store(false, Ordering::Release);
        return;
    }

    let Ok(items_copy) = LIVE_ITEMS.try_lock().map(|g| *g) else {
        return;
    };
    let latest_texts = LAST_ROW_TEXT
        .try_lock()
        .map(|g| g.clone())
        .unwrap_or_default();
    NEED_SHOP_REDRAW.store(false, Ordering::Release);
    if !IN_WARDROBE.load(Ordering::Relaxed) {
        return;
    }

    let mut refreshed = 0usize;
    let mut list_notified = 0usize;
    let mut any_dirty = false;
    let mut any_unwritten = false;
    let captured_count;
    IN_FLUSH_REDRAW.with(|f| f.set(true));
    IN_OUR_REFRESH.with(|f| f.set(true));
    unsafe {
        let lock: extern "win64" fn(usize) = std::mem::transmute(b + RVA_NATIVES_LOCK_FN);
        let unlock: extern "win64" fn(usize) = std::mem::transmute(b + RVA_NATIVES_UNLOCK_FN);
        lock(b + RVA_NATIVES_LOCK_OBJ);

        // Re-resolve live GC `shop_item` addresses right under the natives lock if the owning
        // `ItemSource` list moved/changed OR any dirty row wasn't captured with a valid `list_obj` yet!
        let list_stale = !has_valid_live_list_for_ctx(cur_ctx);
        let need_fresh_scan = list_stale
            || (0..MAX_ROWS).any(|i| {
                if !ROW_DIRTY[i].load(Ordering::Acquire) {
                    return false;
                }
                any_dirty = true;
                let item = items_copy[i];
                item.addr == 0
                    || !is_valid_ptr(item.list_obj)
                    || item.list_index == u32::MAX
                    || (item.is_object
                        && (read_safe::<u64>(item.addr) != Some(item.expected_hdr)
                            || !(0..64).any(|wi| {
                                (item.word_mask & (1u64 << wi)) != 0
                                    && read_safe::<u32>(item.addr + wi * 4)
                                        .and_then(row_index_for_hash)
                                        == Some(i)
                            })))
                    || (!item.is_object
                        && read_safe::<u32>(item.addr).and_then(row_index_for_hash) != Some(i))
            });
        let active_items = if need_fresh_scan {
            let now = crate::now_ms();
            let prev_ms = LAST_RESCAN_MS.load(Ordering::Relaxed);
            if now.saturating_sub(prev_ms) >= 60 {
                LAST_RESCAN_MS.store(now, Ordering::Relaxed);
                let _ = rescan_shop_root_for_rows(cur_ctx, false);
            }
            LIVE_ITEMS.try_lock().map(|g| *g).unwrap_or(items_copy)
        } else {
            items_copy
        };
        captured_count = active_items.iter().filter(|it| it.addr != 0).count();

        for i in 0..MAX_ROWS {
            if !ROW_DIRTY[i].load(Ordering::Acquire) {
                continue;
            }
            any_dirty = true;
            let item = active_items[i];
            if item.addr == 0 || item.word_mask == 0 || item.root_hash == 0 {
                any_unwritten = true;
                continue;
            }
            let ha = TXT_ROW_BASE_A + i as u32;
            let hb = TXT_ROW_BASE_B + i as u32;
            let mut wrote_any = false;
            if item.is_object {
                if read_safe::<u64>(item.addr) != Some(item.expected_hdr) {
                    any_unwritten = true;
                    continue;
                }
                let mut cur_field_h = None;
                for wi in 0..64 {
                    if (item.word_mask & (1u64 << wi)) == 0 {
                        continue;
                    }
                    if let Some(h) = read_safe::<u32>(item.addr + wi * 4) {
                        if row_index_for_hash(h) == Some(i) {
                            cur_field_h = Some(h);
                            break;
                        }
                    }
                }
                let Some(cur_h) = cur_field_h else {
                    any_unwritten = true;
                    continue;
                };
                let new_h = if cur_h == ha { hb } else { ha };
                if let Some(lbl) = latest_texts.get(i) {
                    if !lbl.is_empty() {
                        set_local_label(new_h, lbl);
                        if new_h != ha {
                            set_local_label(ha, lbl);
                        }
                    }
                }
                ROW_HASH[i].store(new_h, Ordering::Release);

                for wi in 0..64 {
                    if (item.word_mask & (1u64 << wi)) == 0 {
                        continue;
                    }
                    let field_addr = item.addr + wi * 4;
                    if read_safe::<u32>(field_addr).and_then(row_index_for_hash) == Some(i) {
                        (field_addr as *mut u32).write_unaligned(new_h);
                        if can_field {
                            let f: extern "win64" fn(u32, usize) =
                                std::mem::transmute(b + RVA_UI_REFRESH_FIELD);
                            f(item.root_hash, field_addr);
                        }
                        wrote_any = true;
                    }
                }
                if wrote_any && can_obj {
                    let f: extern "win64" fn(u32, usize) =
                        std::mem::transmute(b + RVA_UI_REFRESH_OBJECT);
                    f(item.root_hash, item.addr);
                }
            } else {
                let cur_h = read_safe::<u32>(item.addr);
                let ok_hash = cur_h.and_then(row_index_for_hash) == Some(i);
                let ok_nbr = read_safe::<u32>(item.addr + 4) == Some(item.expected_hdr as u32);
                if ok_hash && ok_nbr {
                    let new_h = if cur_h == Some(ha) { hb } else { ha };
                    if let Some(lbl) = latest_texts.get(i) {
                        if !lbl.is_empty() {
                            set_local_label(new_h, lbl);
                            if new_h != ha {
                                set_local_label(ha, lbl);
                            }
                        }
                    }
                    ROW_HASH[i].store(new_h, Ordering::Release);
                    (item.addr as *mut u32).write_unaligned(new_h);
                    if can_field {
                        let f: extern "win64" fn(u32, usize) =
                            std::mem::transmute(b + RVA_UI_REFRESH_FIELD);
                        f(item.root_hash, item.addr);
                    }
                    wrote_any = true;
                }
            }
            if wrote_any {
                ROW_DIRTY[i].store(false, Ordering::Release);
                refreshed += 1;
                if can_list && is_valid_ptr(item.list_obj) && item.list_index != u32::MAX {
                    let f: extern "win64" fn(u32, usize, u32) =
                        std::mem::transmute(b + RVA_UI_LIST_CHANGED);
                    f(item.root_hash, item.list_obj, item.list_index);
                    list_notified += 1;
                }
            } else {
                any_unwritten = true;
            }
        }
        // IMPORTANT: Do NOT call `RVA_UI_REFRESH_FIELD(SHOP_ROOT, list_field)` or
        // `RVA_UI_REFRESH_OBJECT(SHOP_ROOT, list_obj)` on the whole `ItemSource` list!
        // Whole-list invalidation forces Scaleform to rebind the entire list and snaps
        // highlight/selection back to Row 0 (`Preset`) on every slider adjustment.
        // Per-row `RVA_UI_REFRESH_FIELD` + `RVA_UI_REFRESH_OBJECT` + `RVA_UI_LIST_CHANGED(index)`
        // updates ONLY the dirty row in-place while preserving selection & scroll position.
        unlock(b + RVA_NATIVES_LOCK_OBJ);
    }
    IN_OUR_REFRESH.with(|f| f.set(false));
    IN_FLUSH_REDRAW.with(|f| f.set(false));

    if any_unwritten && IN_WARDROBE.load(Ordering::Relaxed) {
        NEED_SHOP_REDRAW.store(true, Ordering::Release);
    }

    if any_dirty && !LOGGED_REDRAW_CTX.swap(true, Ordering::AcqRel) {
        tracing::info!(
            "vi_body [redraw ctx]: cur_ctx={cur_ctx:#x} shop_ctx={:#x} captured={captured_count}/{MAX_ROWS} refreshed={refreshed} list_changed={list_notified}",
            SHOP_CTX.load(Ordering::Relaxed),
        );
    }
    if refreshed > 0 && !LOGGED_LIVE_REDRAW.swap(true, Ordering::AcqRel) {
        tracing::info!(
            "vi_body: live-refreshed {refreshed} Wardrobe Body Studio row label(s) in-place (list_changed={list_notified})"
        );
    }
}
static SESSION: Mutex<SessionState> = Mutex::new(SessionState {
    in_wardrobe: false,
    tab_bar_visible: true,
    on_body_tab: false,
    cur_tab: 0,
    focused_idx: 0,
    active_slot: CharacterSlot::Lucia,
    preset_cycle_idx: 0,
    selected_slug: None,
    modified_sliders: false,
    face_preset_cycle_idx: 0,
    selected_face_slug: None,
    selected_face_name: None,
    modified_face_sliders: false,
    dirty_session: false,
    prev_lr: 0,
    hold_started_ms: 0,
    last_step_ms: 0,
    last_select_ms: 0,
    last_tab_switch_ms: 0,
    wardrobe_opened_ms: 0,
    body_tab_entered_ms: 0,
    last_stale_check_ms: 0,
    non_body_checks: 0,
    wardrobe_gone_checks: 0,
    saved_notice_until: 0,
    saved_notice_is_new: false,
    saved_notice_is_face: false,
    saved_notice_text: None,
    notice_was_active: false,
    pending_delete_slug: None,
    pending_delete_face_slug: None,
});

// XInput polling solely for Left/Right smooth D-Pad slider scrubbing while on our active Wardrobe tab.
#[repr(C)]
#[derive(Clone, Copy, Default)]
struct XInputGamepad {
    buttons: u16,
    left_trigger: u8,
    right_trigger: u8,
    thumb_lx: i16,
    thumb_ly: i16,
    thumb_rx: i16,
    thumb_ry: i16,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct XInputState {
    packet: u32,
    gamepad: XInputGamepad,
}

type FnXInputGetState = unsafe extern "system" fn(u32, *mut XInputState) -> u32;
static XINPUT_GET_STATE: AtomicUsize = AtomicUsize::new(0);

fn is_game_window_focused() -> bool {
    unsafe {
        let fg = GetForegroundWindow();
        if fg.is_null() {
            return true;
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(fg, &mut pid);
        pid == 0 || pid == GetCurrentProcessId()
    }
}

fn get_xinput_fn() -> Option<FnXInputGetState> {
    let mut f_ptr = XINPUT_GET_STATE.load(Ordering::Acquire);
    if f_ptr == 0 {
        unsafe {
            for dll in [
                b"xinput1_4.dll\0".as_slice(),
                b"xinput1_3.dll\0".as_slice(),
                b"xinput9_1_0.dll\0".as_slice(),
            ] {
                let h = windows_sys::Win32::System::LibraryLoader::GetModuleHandleA(dll.as_ptr());
                if !h.is_null() {
                    if let Some(p) = windows_sys::Win32::System::LibraryLoader::GetProcAddress(
                        h,
                        b"XInputGetState\0".as_ptr(),
                    ) {
                        f_ptr = p as usize;
                        XINPUT_GET_STATE.store(f_ptr, Ordering::Release);
                        break;
                    }
                }
            }
        }
    }
    if f_ptr != 0 {
        Some(unsafe { std::mem::transmute::<usize, FnXInputGetState>(f_ptr) })
    } else {
        None
    }
}

fn poll_xinput_gamepad() -> Option<XInputGamepad> {
    let f = get_xinput_fn()?;
    for user_idx in 0..4u32 {
        let mut st = XInputState::default();
        if unsafe { f(user_idx, &mut st) } == 0 {
            return Some(st.gamepad);
        }
    }
    None
}

/// Ordered virtual-key table polled during inline native Preset Naming mode (41 entries <= 64).
const NAMING_VKS: &[i32] = &[
    0x41, 0x42, 0x43, 0x44, 0x45, 0x46, 0x47, 0x48, 0x49, 0x4A, 0x4B, 0x4C, 0x4D,
    0x4E, 0x4F, 0x50, 0x51, 0x52, 0x53, 0x54, 0x55, 0x56, 0x57, 0x58, 0x59, 0x5A,
    0x30, 0x31, 0x32, 0x33, 0x34, 0x35, 0x36, 0x37, 0x38, 0x39,
    VK_SPACE as i32,
    VK_OEM_MINUS as i32,
    VK_BACK as i32,
    VK_RETURN as i32,
    VK_ESCAPE as i32,
];

fn snapshot_naming_keys() -> [bool; 64] {
    let mut keys = [false; 64];
    if !is_game_window_focused() {
        return keys;
    }
    for (i, &vk) in NAMING_VKS.iter().enumerate() {
        keys[i] = unsafe { (GetAsyncKeyState(vk) as u16 & 0x8000) != 0 };
    }
    keys
}

fn start_naming_mode(kind: NamingKind, initial: String, now_ms: u64) {
    let prev_keys = snapshot_naming_keys();
    let prev_pad_buttons = poll_xinput_gamepad().map(|g| g.buttons).unwrap_or(0);
    if let Ok(mut g) = NAMING.lock() {
        *g = Some(NamingState {
            kind,
            buf: initial.chars().take(NAMING_MAX_LEN).collect(),
            pad_char_idx: 0,
            pad_picking: false,
            started_ms: now_ms,
            last_pad_repeat_ms: now_ms,
            last_blink_bucket: now_ms / 450,
            prev_keys,
            prev_pad_buttons,
        });
    }
    NAMING_ACTIVE.store(true, Ordering::Release);
    refresh_all_labels(now_ms);
}

fn cancel_naming_mode(now_ms: u64) {
    let was_active = NAMING_ACTIVE.swap(false, Ordering::AcqRel);
    if let Ok(mut g) = NAMING.lock() {
        *g = None;
    }
    if was_active {
        if let Ok(mut s) = SESSION.lock() {
            s.last_select_ms = now_ms;
        }
        refresh_all_labels(now_ms);
    }
}

fn poll_slider_lr() -> (bool, bool, bool) {
    const VK_A: i32 = 0x41;
    const VK_D: i32 = 0x44;
    let focused_win = is_game_window_focused();
    let kb_l = focused_win
        && unsafe {
            ((GetAsyncKeyState(VK_LEFT as i32) as u16 & 0x8000) != 0)
                || ((GetAsyncKeyState(VK_A) as u16 & 0x8000) != 0)
        };
    let kb_r = focused_win
        && unsafe {
            ((GetAsyncKeyState(VK_RIGHT as i32) as u16 & 0x8000) != 0)
                || ((GetAsyncKeyState(VK_D) as u16 & 0x8000) != 0)
        };
    let kb_fine = focused_win
        && unsafe { (GetAsyncKeyState(VK_SHIFT as i32) as u16 & 0x8000) != 0 };
    let mut pad_l = false;
    let mut pad_r = false;
    let mut pad_fine = false;
    if let Some(gp) = poll_xinput_gamepad() {
        let lx = i32::from(gp.thumb_lx);
        let ly = i32::from(gp.thumb_ly);
        // Require clearly horizontal stick deflection so scrolling Up/Down never misfires Left/Right.
        let horiz_stick = lx.abs() > 16_000 && lx.abs() * 2 > ly.abs() * 3;
        pad_l = (gp.buttons & 0x0004) != 0 || (horiz_stick && lx < 0);
        pad_r = (gp.buttons & 0x0008) != 0 || (horiz_stick && lx > 0);
        pad_fine = gp.left_trigger > 80;
    }
    let l = kb_l || pad_l;
    let r = kb_r || pad_r;
    if l && r {
        (false, false, kb_fine || pad_fine)
    } else {
        (l, r, kb_fine || pad_fine)
    }
}

fn morph_bounds(id: &str, uncapped: bool) -> (f32, f32) {
    if let Some(ch) = body_core::find_morph_channel(id) {
        if uncapped {
            (ch.ext_min, ch.ext_max)
        } else {
            (ch.std_min, ch.std_max)
        }
    } else if uncapped {
        (-1.2, 2.2)
    } else {
        (-1.0, 1.0)
    }
}

fn slider_bar(val: f32, lo: f32, hi: f32) -> &'static str {
    const BARS: [&str; 9] = [
        "[--------]",
        "[=-------]",
        "[==------]",
        "[===-----]",
        "[====----]",
        "[=====---]",
        "[======--]",
        "[=======-]",
        "[========]",
    ];
    let span = (hi - lo).max(0.001);
    let t = ((val - lo) / span).clamp(0.0, 1.0);
    let filled = (t * 8.0).round() as usize;
    BARS[filled.min(8)]
}

fn active_player_slot() -> CharacterSlot {
    rva::local_player_ped()
        .and_then(rva::identify_ped)
        .unwrap_or(CharacterSlot::Lucia)
}

struct LabelView {
    slot: CharacterSlot,
    selected_slug: Option<String>,
    modified_sliders: bool,
    selected_face_slug: Option<String>,
    selected_face_name: Option<String>,
    modified_face_sliders: bool,
    saved_flash: bool,
    saved_is_new: bool,
    saved_is_face: bool,
    saved_text: Option<String>,
    pending_delete_slug: Option<String>,
    pending_delete_face_slug: Option<String>,
    naming_kind: Option<NamingKind>,
    naming_display: Option<String>,
}

fn save_target_name(slot: CharacterSlot, selected_slug: Option<&str>, draft_name: &str) -> String {
    if let Some(slug) = selected_slug {
        if !slug.is_empty() && !state::is_starter_slug(slug) && !draft_name.trim().is_empty() {
            return draft_name.to_owned();
        }
    }
    format!("{} Custom", slot.display_name())
}

fn face_save_target_name(
    slot: CharacterSlot,
    selected_face_slug: Option<&str>,
    selected_face_name: Option<&str>,
) -> String {
    if let Some(slug) = selected_face_slug {
        if !slug.is_empty() {
            if let Some(nm) = selected_face_name.filter(|s| !s.trim().is_empty()) {
                return nm.to_owned();
            }
            if let Some(fp) = state::load_face_preset_by_slug(slug) {
                if !fp.name.trim().is_empty() {
                    return fp.name;
                }
            }
        }
    }
    format!("{} Face", slot.display_name())
}

fn format_row_label(row: WardrobeRowKind, view: &LabelView, draft: &BodyPreset) -> String {
    let slot = view.slot;
    // Never wrap text in `< ... >`: the game's Scaleform text parser treats `<...>` as HTML/XML tags!
    match row {
        WardrobeRowKind::PresetCycle => {
            if view.saved_flash && !view.saved_is_face {
                format!("Body Preset: {} [SAVED]", draft.name)
            } else if view.modified_sliders {
                format!("Body Preset: {}* (L/R)", draft.name)
            } else {
                format!("Body Preset: {} (L/R)", draft.name)
            }
        }
        WardrobeRowKind::SaveNewPreset => {
            if matches!(view.naming_kind, Some(NamingKind::SaveNew)) {
                if let Some(disp) = view.naming_display.as_deref() {
                    return disp.to_owned();
                }
            }
            if view.saved_flash && !view.saved_is_face && view.saved_is_new {
                let nm = view.saved_text.as_deref().unwrap_or("New Body Preset");
                format!("CREATED: {}!", nm)
            } else {
                "Save New Body Preset (Type Name)".to_owned()
            }
        }
        WardrobeRowKind::SaveCurrentPreset => {
            if view.saved_flash && !view.saved_is_face && !view.saved_is_new {
                let nm = view.saved_text.as_deref().unwrap_or(slot.display_name());
                format!("SAVED: {}!", nm)
            } else {
                let target = save_target_name(slot, view.selected_slug.as_deref(), &draft.name);
                format!("Save Body Preset: {target}")
            }
        }
        WardrobeRowKind::RenamePreset => {
            if matches!(view.naming_kind, Some(NamingKind::Rename { .. })) {
                if let Some(disp) = view.naming_display.as_deref() {
                    return disp.to_owned();
                }
            }
            if let Some(slug) = view.selected_slug.as_deref() {
                if !slug.is_empty() && !state::is_starter_slug(slug) {
                    return format!("Rename Body Preset: {}", draft.name);
                }
            }
            "Rename Body Preset (Select Custom)".to_owned()
        }
        WardrobeRowKind::FacePresetCycle => {
            let fname = view
                .selected_face_name
                .as_deref()
                .filter(|s| !s.trim().is_empty())
                .unwrap_or("None (Keep Current)");
            if view.saved_flash && view.saved_is_face {
                format!("Face Preset: {fname} [SAVED]")
            } else if view.modified_face_sliders {
                format!("Face Preset: {fname}* (L/R)")
            } else {
                format!("Face Preset: {fname} (L/R)")
            }
        }
        WardrobeRowKind::SaveNewFacePreset => {
            if matches!(view.naming_kind, Some(NamingKind::SaveNewFace)) {
                if let Some(disp) = view.naming_display.as_deref() {
                    return disp.to_owned();
                }
            }
            if view.saved_flash && view.saved_is_face && view.saved_is_new {
                let nm = view.saved_text.as_deref().unwrap_or("New Face Preset");
                format!("CREATED FACE: {}!", nm)
            } else {
                "Save New Face Preset (Type Name)".to_owned()
            }
        }
        WardrobeRowKind::SaveCurrentFacePreset => {
            if view.saved_flash && view.saved_is_face && !view.saved_is_new {
                let nm = view.saved_text.as_deref().unwrap_or(slot.display_name());
                format!("SAVED FACE: {}!", nm)
            } else {
                let target = face_save_target_name(
                    slot,
                    view.selected_face_slug.as_deref(),
                    view.selected_face_name.as_deref(),
                );
                format!("Save Face Preset: {target}")
            }
        }
        WardrobeRowKind::RenameFacePreset => {
            if matches!(view.naming_kind, Some(NamingKind::RenameFace { .. })) {
                if let Some(disp) = view.naming_display.as_deref() {
                    return disp.to_owned();
                }
            }
            if let Some(slug) = view.selected_face_slug.as_deref() {
                if !slug.is_empty() {
                    let fname = view
                        .selected_face_name
                        .as_deref()
                        .filter(|s| !s.trim().is_empty())
                        .unwrap_or(slug);
                    return format!("Rename Face Preset: {fname}");
                }
            }
            "Rename Face Preset (Save One First)".to_owned()
        }
        WardrobeRowKind::DeleteFacePreset => {
            if let Some(slug) = view.selected_face_slug.as_deref() {
                if !slug.is_empty() {
                    let fname = view
                        .selected_face_name
                        .as_deref()
                        .filter(|s| !s.trim().is_empty())
                        .unwrap_or(slug);
                    if view.pending_delete_face_slug.as_deref() == Some(slug) {
                        return format!("Confirm Delete Face {fname}? (Press A)");
                    }
                    return format!("Delete Face Preset: {fname}");
                }
            }
            "Delete Face Preset (Select Saved)".to_owned()
        }
        WardrobeRowKind::Groom(cat) => hair_makeup::format_label(cat),
        WardrobeRowKind::HeadEthnicity => {
            format!("Ethnicity / Race: {} (L/R)", draft.details.head_ethnicity.label())
        }
        WardrobeRowKind::BodySkinShade => {
            format!("Body Skin Shade: {} (L/R)", draft.details.body_skin_shade.label())
        }
        WardrobeRowKind::EyeColor => {
            format!("Eye Color: {} (L/R)", draft.details.eye_color.label())
        }
        WardrobeRowKind::EyebrowColor => {
            format!("Eyebrow Color: {} (L/R)", draft.details.eyebrow_color.label())
        }
        WardrobeRowKind::LipPreset => {
            format!("Lip Shape: {} (L/R)", draft.lips.preset.label())
        }
        WardrobeRowKind::LipFullness => {
            let v = draft.lips.fullness;
            format!("Lip Fullness: {} {:+.0}%", slider_bar(v, -1.0, 1.0), v * 100.0)
        }
        WardrobeRowKind::LipUpper => {
            let v = draft.lips.upper_lip;
            format!("Upper Lip: {} {:+.0}%", slider_bar(v, -1.0, 1.0), v * 100.0)
        }
        WardrobeRowKind::LipLower => {
            let v = draft.lips.lower_lip;
            format!("Lower Lip: {} {:+.0}%", slider_bar(v, -1.0, 1.0), v * 100.0)
        }
        WardrobeRowKind::LipWidth => {
            let v = draft.lips.width;
            format!("Lip Width: {} {:+.0}%", slider_bar(v, -1.0, 1.0), v * 100.0)
        }
        WardrobeRowKind::LipCorners => {
            let v = draft.lips.corners;
            format!("Lip Corners: {} {:+.0}%", slider_bar(v, -1.0, 1.0), v * 100.0)
        }
        WardrobeRowKind::Morph(id, name) => {
            let (mlo, mhi) = morph_bounds(id, draft.uncapped);
            let v = draft.get_morph(id);
            format!("{name}: {} {:+.0}%", slider_bar(v, mlo, mhi), v * 100.0)
        }
        WardrobeRowKind::PenisLength => {
            let v = draft.bones.penis_length;
            format!("Jason Length: {} {:.0}%", slider_bar(v, 0.45, 2.50), v * 100.0)
        }
        WardrobeRowKind::PenisGirth => {
            let v = draft.bones.penis_girth;
            format!("Jason Girth: {} {:.0}%", slider_bar(v, 0.50, 2.20), v * 100.0)
        }
        WardrobeRowKind::PenisHead => {
            let v = draft.bones.penis_head;
            format!("Jason Glans: {} {:.0}%", slider_bar(v, 0.60, 2.00), v * 100.0)
        }
        WardrobeRowKind::ScrotumSize => {
            let v = draft.bones.scrotum_size;
            format!("Jason Balls: {} {:.0}%", slider_bar(v, 0.50, 2.20), v * 100.0)
        }
        WardrobeRowKind::BreastBone => {
            let v = draft.bones.breast_bone_scale;
            format!("Breast Bone: {} {:.0}%", slider_bar(v, 0.60, 1.90), v * 100.0)
        }
        WardrobeRowKind::ButtBone => {
            let v = draft.bones.butt_bone_scale;
            format!("Butt Bone: {} {:.0}%", slider_bar(v, 0.60, 1.90), v * 100.0)
        }
        WardrobeRowKind::WaistBone => {
            let v = draft.bones.waist_bone_scale;
            format!("Waist Bone: {} {:.0}%", slider_bar(v, 0.65, 1.60), v * 100.0)
        }
        WardrobeRowKind::ThighBone => {
            let v = draft.bones.thigh_bone_scale;
            format!("Thigh Bone: {} {:.0}%", slider_bar(v, 0.70, 1.75), v * 100.0)
        }
        WardrobeRowKind::CalfBone => {
            let v = draft.bones.calf_bone_scale;
            format!("Calf Bone: {} {:.0}%", slider_bar(v, 0.70, 1.75), v * 100.0)
        }
        WardrobeRowKind::NormalTier => format!("Skin Normals: {} (L/R)", draft.normal_tier.label()),
        WardrobeRowKind::Cellulite => {
            let v = draft.details.cellulite;
            format!("Cellulite: {} {:.0}%", slider_bar(v, 0.0, 1.0), v * 100.0)
        }
        WardrobeRowKind::StretchmarksStyle => {
            format!("Stretchmark Area: {} (L/R)", draft.details.stretchmarks_style.label())
        }
        WardrobeRowKind::Stretchmarks => {
            let v = draft.details.stretchmarks;
            format!("Stretchmarks: {} {:.0}%", slider_bar(v, 0.0, 1.0), v * 100.0)
        }
        WardrobeRowKind::TanlinesStyle => {
            format!("Tanlines Style: {} (L/R)", draft.details.tanlines_style.label())
        }
        WardrobeRowKind::Tanlines => {
            let v = draft.details.tanlines;
            format!("Tanlines: {} {:.0}%", slider_bar(v, 0.0, 1.0), v * 100.0)
        }
        WardrobeRowKind::BodySweat => {
            let v = draft.details.body_sweat;
            format!("Body Sweat: {} {:.0}%", slider_bar(v, 0.0, 1.0), v * 100.0)
        }
        WardrobeRowKind::BodyOil => {
            let v = draft.details.body_oil;
            format!("Body Oil: {} {:.0}%", slider_bar(v, 0.0, 1.0), v * 100.0)
        }
        WardrobeRowKind::FacepaintStyle => {
            format!("Facepaint: {} (L/R)", draft.details.facepaint_style.label())
        }
        WardrobeRowKind::FacepaintColor => {
            format!("Facepaint Color: {} (L/R)", draft.details.facepaint_color.label())
        }
        WardrobeRowKind::FacepaintFinish => {
            format!("Facepaint Finish: {} (L/R)", draft.details.facepaint_finish.label())
        }
        WardrobeRowKind::FacepaintOpacity => {
            let v = draft.details.facepaint_opacity;
            format!("Facepaint Opacity: {} {:.0}%", slider_bar(v, 0.0, 1.0), v * 100.0)
        }
        WardrobeRowKind::PubicHairStyle => {
            format!("Pubic Hair: {} (L/R)", draft.details.pubic_hair_style.label())
        }
        WardrobeRowKind::PubicHairColor => {
            format!("Pubic Hair Color: {} (L/R)", draft.details.pubic_hair_color.label())
        }
        WardrobeRowKind::ArmpitHairStyle => {
            format!("Armpit Hair: {} (L/R)", draft.details.armpit_hair_style.label())
        }
        WardrobeRowKind::ArmpitHairColor => {
            format!("Armpit Hair Color: {} (L/R)", draft.details.armpit_hair_color.label())
        }
        WardrobeRowKind::Uncapped => {
            format!("Uncapped Limits: {}", if draft.uncapped { "ON (Extreme)" } else { "OFF" })
        }
        WardrobeRowKind::DeleteCustomPreset => {
            if let Some(slug) = view.selected_slug.as_deref() {
                if !slug.is_empty() && !state::is_starter_slug(slug) {
                    if view.pending_delete_slug.as_deref() == Some(slug) {
                        return format!("Confirm Delete {}? (Press A)", draft.name);
                    }
                    return format!("Delete Custom Preset: {}", draft.name);
                }
            }
            "Delete Custom Preset (Select Custom)".to_owned()
        }
        WardrobeRowKind::ResetAll => format!("Reset {} to Stock", slot.display_name()),
    }
}

pub fn refresh_all_labels(now_ms: u64) {
    set_local_label(TXT_TAB_BODY, "Body Studio");
    let (naming_kind, naming_display) = NAMING
        .try_lock()
        .ok()
        .and_then(|g| {
            g.as_ref().map(|ns| {
                let cursor = if (now_ms / 450) % 2 == 0 { "_" } else { " " };
                let disp = if ns.pad_picking {
                    let ch = NAMING_CHARSET
                        .get(ns.pad_char_idx % NAMING_CHARSET.len())
                        .copied()
                        .unwrap_or(b'A') as char;
                    let shown = if ch == ' ' { "SPC".to_owned() } else { ch.to_string() };
                    format!("Name: {}[{shown}] (U/D=Char R=Add X=Del A=Save)", ns.buf)
                } else if ns.buf.is_empty() {
                    format!("Name: {cursor} (Type or Enter/A=Auto | Esc/B=Cancel)")
                } else {
                    format!("Name: {}{cursor} (Enter/A=Save | Esc/B=Cancel)", ns.buf)
                };
                (Some(ns.kind.clone()), Some(disp))
            })
        })
        .unwrap_or((None, None));
    let (on_body_tab, view) = SESSION
        .lock()
        .map(|s| {
            let saved_flash = now_ms < s.saved_notice_until;
            (
                s.on_body_tab,
                LabelView {
                    slot: s.active_slot,
                    selected_slug: s.selected_slug.clone(),
                    modified_sliders: s.modified_sliders,
                    selected_face_slug: s.selected_face_slug.clone(),
                    selected_face_name: s.selected_face_name.clone(),
                    modified_face_sliders: s.modified_face_sliders,
                    saved_flash,
                    saved_is_new: s.saved_notice_is_new,
                    saved_is_face: s.saved_notice_is_face,
                    saved_text: s.saved_notice_text.clone(),
                    pending_delete_slug: s.pending_delete_slug.clone(),
                    pending_delete_face_slug: s.pending_delete_face_slug.clone(),
                    naming_kind: naming_kind.clone(),
                    naming_display: naming_display.clone(),
                },
            )
        })
        .unwrap_or((
            false,
            LabelView {
                slot: CharacterSlot::Lucia,
                selected_slug: None,
                modified_sliders: false,
                selected_face_slug: None,
                selected_face_name: None,
                modified_face_sliders: false,
                saved_flash: false,
                saved_is_new: false,
                saved_is_face: false,
                saved_text: None,
                pending_delete_slug: None,
                pending_delete_face_slug: None,
                naming_kind: None,
                naming_display: None,
            },
        ));
    let slot = view.slot;
    let draft = state::get_ingame_draft()
        .filter(|(s, _)| *s == slot)
        .map(|(_, p)| p)
        .or_else(|| state::effective_preset(slot))
        .unwrap_or_else(|| {
            BodyPreset::stock(
                format!("{} Custom", slot.display_name()),
                if slot.is_male() { BodyGender::Male } else { BodyGender::Female },
            )
        });

    let rows = rows_for_slot(slot);
    let mut last_texts = LAST_ROW_TEXT.lock().unwrap_or_else(|e| e.into_inner());
    if last_texts.len() != MAX_ROWS {
        last_texts.resize(MAX_ROWS, String::new());
    }

    let mut any_changed = false;
    for (i, &row) in rows.iter().enumerate() {
        let lbl = format_row_label(row, &view, &draft);
        let ha = TXT_ROW_BASE_A + i as u32;
        let hb = TXT_ROW_BASE_B + i as u32;

        if !on_body_tab || last_texts[i].is_empty() {
            // While `Body Studio` is NOT currently active on screen, update BOTH ping-pong slots
            // silently and keep `ROW_HASH` pinned to `ha` (matching `CatalogNode.hash`) with zero
            // pending redraw so opening `Body Studio` displays fresh labels immediately on frame 0!
            set_local_label(ha, &lbl);
            set_local_label(hb, &lbl);
            ROW_HASH[i].store(ha, Ordering::Release);
            ROW_DIRTY[i].store(false, Ordering::Release);
            last_texts[i] = lbl;
        } else if last_texts[i] != lbl {
            // Store the fresh label text and mark the row dirty WITHOUT flipping `ROW_HASH[i]` yet:
            // `flush_live_shop_redraw()` reads the exact live hash inside `shop_item` and flips to
            // the opposite ping-pong slot at patch time, guaranteeing Scaleform always sees a new hash
            // even if multiple edits happen within the same frame!
            ROW_DIRTY[i].store(true, Ordering::Release);
            last_texts[i] = lbl;
            any_changed = true;
        }
    }
    for i in rows.len()..MAX_ROWS {
        ROW_DIRTY[i].store(false, Ordering::Release);
        if !on_body_tab {
            last_texts[i].clear();
        }
    }
    drop(last_texts);

    if on_body_tab && any_changed {
        NEED_SHOP_REDRAW.store(true, Ordering::Release);
    } else if !on_body_tab {
        NEED_SHOP_REDRAW.store(false, Ordering::Release);
    }
}

fn sync_preset_cycle_idx(slot: CharacterSlot, slug: &str) {
    let list = state::preset_list_for_slot(slot);
    if let Some(pos) = list.iter().position(|(s, _)| s == slug) {
        if let Ok(mut s) = SESSION.lock() {
            s.preset_cycle_idx = pos;
        }
    }
}

fn sync_face_preset_cycle_idx(slot: CharacterSlot, slug: &str) {
    let list = state::face_preset_list_for_slot(slot);
    if let Some(pos) = list.iter().position(|(s, _)| s == slug) {
        if let Ok(mut s) = SESSION.lock() {
            s.face_preset_cycle_idx = pos;
        }
    }
}

/// Creates a brand-new custom BODY preset with a user-typed name (or auto-numbered if empty)
/// containing ONLY body sliders/morphs/bones/body details so body presets never clobber face looks.
fn save_named_new_preset(requested_name: &str, now_ms: u64) {
    let (slot, draft) = state::get_ingame_draft().unwrap_or_else(|| {
        let sl = active_player_slot();
        let d = state::effective_preset(sl).unwrap_or_else(|| {
            BodyPreset::stock(
                format!("{} Custom", sl.display_name()),
                if sl.is_male() { BodyGender::Male } else { BodyGender::Female },
            )
        });
        (sl, d)
    });
    let mut body_only = draft.clone();
    body_only.clear_face_to_stock();
    match state::save_named_new_preset_and_assign(slot, requested_name, &body_only) {
        Ok((slug, new_name)) => {
            tracing::info!(
                "vi_body [new_body_preset]: slot={} slug={slug:?} name={new_name:?}",
                slot.display_name(),
            );
            let mut updated = draft;
            updated.name = new_name.clone();
            state::set_ingame_draft(Some((slot, updated)));
            if let Ok(mut s) = SESSION.lock() {
                s.selected_slug = Some(slug.clone());
                s.modified_sliders = false;
                s.dirty_session = s.modified_face_sliders;
                s.pending_delete_slug = None;
                s.saved_notice_until = now_ms.saturating_add(2500);
                s.saved_notice_is_new = true;
                s.saved_notice_is_face = false;
                s.saved_notice_text = Some(new_name.clone());
                s.notice_was_active = true;
            }
            sync_preset_cycle_idx(slot, &slug);
            queue_toast(
                "VI Body Studio",
                format!("Created & equipped body preset \"{new_name}\" for {}", slot.display_name()),
            );
        }
        Err(e) => {
            tracing::warn!("vi_body: failed to create new body preset for {}: {e}", slot.display_name());
        }
    }
}

fn apply_rename_custom_preset(old_slug: &str, requested_name: &str, now_ms: u64) {
    let slot = SESSION
        .lock()
        .map(|s| s.active_slot)
        .unwrap_or_else(|_| active_player_slot());
    let updated_draft = state::get_ingame_draft()
        .filter(|(sl, _)| *sl == slot)
        .map(|(_, d)| d);
    let body_only = updated_draft.as_ref().map(|d| {
        let mut c = d.clone();
        c.clear_face_to_stock();
        c
    });
    match state::rename_custom_preset(old_slug, requested_name, slot, body_only.as_ref()) {
        Ok((new_slug, final_name)) => {
            tracing::info!(
                "vi_body [renamed]: slot={} {old_slug:?} -> {new_slug:?} ({final_name:?})",
                slot.display_name()
            );
            if let Some(mut d) = updated_draft {
                d.name = final_name.clone();
                state::set_ingame_draft(Some((slot, d)));
            }
            if let Ok(mut s) = SESSION.lock() {
                s.selected_slug = Some(new_slug.clone());
                s.modified_sliders = false;
                s.dirty_session = s.modified_face_sliders;
                s.pending_delete_slug = None;
                s.saved_notice_until = now_ms.saturating_add(2500);
                s.saved_notice_is_new = false;
                s.saved_notice_is_face = false;
                s.saved_notice_text = Some(final_name.clone());
                s.notice_was_active = true;
            }
            sync_preset_cycle_idx(slot, &new_slug);
            queue_toast("VI Body Studio", format!("Renamed body preset to \"{final_name}\""));
        }
        Err(e) => {
            tracing::warn!("vi_body: failed to rename body preset {old_slug:?}: {e}");
            queue_toast("VI Body Studio", format!("Rename failed: {e}"));
        }
    }
}

/// Creates a brand-new independent FACE preset (`mods/body_studio/face_presets/<slug>.json`)
/// capturing current facepaint, eyebrow color, 3D lip sculpt, and worn face/head grooming
/// (hair, makeup, piercings, earrings, grills, nails, head tattoos).
fn save_named_new_face_preset(requested_name: &str, now_ms: u64) {
    let (slot, mut draft) = state::get_ingame_draft().unwrap_or_else(|| {
        let sl = active_player_slot();
        let d = state::effective_preset(sl).unwrap_or_else(|| {
            BodyPreset::stock(
                "Vanilla Stock",
                if sl.is_male() { BodyGender::Male } else { BodyGender::Female },
            )
        });
        (sl, d)
    });
    let grooming = hair_makeup::capture_current_face_grooming();
    if !grooming.is_empty() {
        draft.grooming = grooming.clone();
    }
    let face = FacePreset::from_draft(requested_name, slot, &draft, grooming);
    match state::save_named_new_face_preset_and_assign(slot, requested_name, &face) {
        Ok((slug, new_name)) => {
            tracing::info!(
                "vi_body [new_face_preset]: slot={} slug={slug:?} name={new_name:?} grooming_slots={}",
                slot.display_name(),
                face.grooming.len(),
            );
            state::set_ingame_draft(Some((slot, draft)));
            if let Ok(mut s) = SESSION.lock() {
                s.selected_face_slug = Some(slug.clone());
                s.selected_face_name = Some(new_name.clone());
                s.modified_face_sliders = false;
                s.dirty_session = s.modified_sliders;
                s.pending_delete_face_slug = None;
                s.saved_notice_until = now_ms.saturating_add(2500);
                s.saved_notice_is_new = true;
                s.saved_notice_is_face = true;
                s.saved_notice_text = Some(new_name.clone());
                s.notice_was_active = true;
            }
            sync_face_preset_cycle_idx(slot, &slug);
            queue_toast(
                "VI Body Studio",
                format!("Created & equipped face preset \"{new_name}\" for {}", slot.display_name()),
            );
        }
        Err(e) => {
            tracing::warn!(
                "vi_body: failed to create new face preset for {}: {e}",
                slot.display_name()
            );
        }
    }
}

fn apply_rename_face_preset(old_slug: &str, requested_name: &str, now_ms: u64) {
    let slot = SESSION
        .lock()
        .map(|s| s.active_slot)
        .unwrap_or_else(|_| active_player_slot());
    let updated_face = state::get_ingame_draft()
        .filter(|(sl, _)| *sl == slot)
        .map(|(_, d)| {
            let g = hair_makeup::capture_current_face_grooming();
            let grooming = if g.is_empty() { d.grooming.clone() } else { g };
            FacePreset::from_draft(requested_name, slot, &d, grooming)
        });
    match state::rename_face_preset(old_slug, requested_name, slot, updated_face.as_ref()) {
        Ok((new_slug, final_name)) => {
            tracing::info!(
                "vi_body [renamed_face]: slot={} {old_slug:?} -> {new_slug:?} ({final_name:?})",
                slot.display_name()
            );
            if let Ok(mut s) = SESSION.lock() {
                s.selected_face_slug = Some(new_slug.clone());
                s.selected_face_name = Some(final_name.clone());
                s.modified_face_sliders = false;
                s.dirty_session = s.modified_sliders;
                s.pending_delete_face_slug = None;
                s.saved_notice_until = now_ms.saturating_add(2500);
                s.saved_notice_is_new = false;
                s.saved_notice_is_face = true;
                s.saved_notice_text = Some(final_name.clone());
                s.notice_was_active = true;
            }
            sync_face_preset_cycle_idx(slot, &new_slug);
            queue_toast("VI Body Studio", format!("Renamed face preset to \"{final_name}\""));
        }
        Err(e) => {
            tracing::warn!("vi_body: failed to rename face preset {old_slug:?}: {e}");
            queue_toast("VI Body Studio", format!("Face rename failed: {e}"));
        }
    }
}

/// Persists the current facepaint, eyebrow color, 3D lip sculpt, and worn head/face grooming into
/// the active Face Preset (or `<Character> Face` if none is selected yet) without touching Body Preset.
fn commit_current_face_draft(now_ms: u64, show_toast: bool) {
    let Some((slot, mut draft)) = state::get_ingame_draft() else {
        return;
    };
    let (selected_face_slug, selected_face_name) = SESSION
        .lock()
        .map(|s| (s.selected_face_slug.clone(), s.selected_face_name.clone()))
        .unwrap_or((None, None));
    let target_name = face_save_target_name(
        slot,
        selected_face_slug.as_deref(),
        selected_face_name.as_deref(),
    );
    let captured = hair_makeup::capture_current_face_grooming();
    let grooming = if captured.is_empty() {
        draft.grooming.clone()
    } else {
        draft.grooming = captured.clone();
        captured
    };
    let face = FacePreset::from_draft(target_name.clone(), slot, &draft, grooming);
    match state::save_and_assign_face_preset(slot, &face) {
        Ok(slug) => {
            tracing::info!(
                "vi_body [saved_face]: slot={} face_slug={slug:?} name={target_name:?} grooming_slots={}",
                slot.display_name(),
                face.grooming.len(),
            );
            state::set_ingame_draft(Some((slot, draft)));
            if let Ok(mut s) = SESSION.lock() {
                s.selected_face_slug = Some(slug.clone());
                s.selected_face_name = Some(target_name.clone());
                s.modified_face_sliders = false;
                s.dirty_session = s.modified_sliders;
                s.pending_delete_face_slug = None;
                s.saved_notice_until = now_ms.saturating_add(2500);
                s.saved_notice_is_new = false;
                s.saved_notice_is_face = true;
                s.saved_notice_text = Some(target_name.clone());
                s.notice_was_active = true;
            }
            sync_face_preset_cycle_idx(slot, &slug);
            if show_toast {
                queue_toast(
                    "VI Body Studio",
                    format!("Saved face preset \"{target_name}\" for {}", slot.display_name()),
                );
            }
        }
        Err(e) => {
            tracing::warn!("vi_body: failed to save face preset for {}: {e}", slot.display_name());
        }
    }
}

fn delete_selected_face_preset(now_ms: u64) {
    let (slot, selected_slug, selected_name, pending_slug) = SESSION
        .lock()
        .map(|s| {
            (
                s.active_slot,
                s.selected_face_slug.clone(),
                s.selected_face_name.clone(),
                s.pending_delete_face_slug.clone(),
            )
        })
        .unwrap_or((CharacterSlot::Lucia, None, None, None));
    let Some(slug) = selected_slug else { return };
    if slug.is_empty() {
        return;
    }
    if pending_slug.as_deref() != Some(slug.as_str()) {
        if let Ok(mut s) = SESSION.lock() {
            s.pending_delete_face_slug = Some(slug);
        }
        refresh_all_labels(now_ms);
        return;
    }
    let old_name = selected_name
        .or_else(|| state::load_face_preset_by_slug(&slug).map(|p| p.name))
        .unwrap_or_else(|| slug.clone());
    match state::delete_face_preset(&slug) {
        Ok(true) => {
            tracing::info!("vi_body [deleted_face]: slug={slug:?} name={old_name:?}");
            if let Ok(mut s) = SESSION.lock() {
                s.face_preset_cycle_idx = 0;
                s.selected_face_slug = Some(String::new());
                s.selected_face_name = None;
                s.modified_face_sliders = false;
                s.dirty_session = s.modified_sliders;
                s.pending_delete_face_slug = None;
                s.saved_notice_until = 0;
                s.notice_was_active = false;
            }
            let _ = slot;
            queue_toast("VI Body Studio", format!("Deleted face preset \"{old_name}\""));
            refresh_all_labels(now_ms);
        }
        Ok(false) => {}
        Err(e) => {
            tracing::warn!("vi_body: failed to delete face preset {slug:?}: {e}");
        }
    }
}

/// Polls direct keyboard typing AND controller character-picker input while inline Preset Naming
/// mode is active, updating the live row label immediately on every keypress.
fn tick_naming_mode(now_ms: u64) -> bool {
    if !NAMING_ACTIVE.load(Ordering::Acquire) {
        return false;
    }
    enum Action {
        None,
        Refresh,
        Cancel,
        Confirm(NamingKind, String),
    }

    let focused_win = is_game_window_focused();
    let cur_keys = snapshot_naming_keys();
    let shift = focused_win
        && unsafe { (GetAsyncKeyState(VK_SHIFT as i32) as u16 & 0x8000) != 0 };
    let cur_pad_btns = poll_xinput_gamepad().map(|g| g.buttons).unwrap_or(0);

    let action = {
        let mut guard = NAMING.lock().unwrap_or_else(|e| e.into_inner());
        let Some(ns) = guard.as_mut() else {
            NAMING_ACTIVE.store(false, Ordering::Release);
            return false;
        };
        let mut act = Action::None;
        let ready_confirm = now_ms.saturating_sub(ns.started_ms) >= 180;

        // 1. Direct keyboard input (letters, digits, space, dash/underscore, Backspace, Enter, Esc)
        for (i, &vk) in NAMING_VKS.iter().enumerate() {
            let pressed = cur_keys[i] && !ns.prev_keys[i];
            ns.prev_keys[i] = cur_keys[i];
            if !pressed {
                continue;
            }
            if vk == VK_ESCAPE as i32 {
                if ready_confirm {
                    act = Action::Cancel;
                    break;
                }
            } else if vk == VK_RETURN as i32 {
                if ready_confirm {
                    let mut final_text = ns.buf.clone();
                    if ns.pad_picking && final_text.chars().count() < NAMING_MAX_LEN {
                        if let Some(&b) = NAMING_CHARSET.get(ns.pad_char_idx % NAMING_CHARSET.len()) {
                            final_text.push(b as char);
                        }
                    }
                    act = Action::Confirm(ns.kind.clone(), final_text);
                    break;
                }
            } else if vk == VK_BACK as i32 {
                if ns.pad_picking {
                    ns.pad_picking = false;
                } else {
                    ns.buf.pop();
                }
                act = Action::Refresh;
            } else {
                // Any printable key commits any active controller char preview and appends directly.
                if ns.pad_picking {
                    ns.pad_picking = false;
                }
                if ns.buf.chars().count() < NAMING_MAX_LEN {
                    let ch = if (0x41..=0x5A).contains(&vk) {
                        let c = (vk as u8) as char;
                        let auto_cap = ns.buf.is_empty() || ns.buf.ends_with(' ');
                        if shift || auto_cap { c } else { c.to_ascii_lowercase() }
                    } else if (0x30..=0x39).contains(&vk) {
                        (vk as u8) as char
                    } else if vk == VK_SPACE as i32 {
                        ' '
                    } else if vk == VK_OEM_MINUS as i32 {
                        if shift { '_' } else { '-' }
                    } else {
                        '\0'
                    };
                    if ch != '\0' {
                        ns.buf.push(ch);
                        act = Action::Refresh;
                    }
                }
            }
        }

        // 2. Controller input (D-Pad Up/Down=Cycle char, Right=Add char, Left/X=Backspace, A=Save, B=Cancel)
        if matches!(act, Action::None | Action::Refresh) {
            let edge_pad = cur_pad_btns & !ns.prev_pad_buttons;
            ns.prev_pad_buttons = cur_pad_btns;

            const PAD_UP: u16 = 0x0001;
            const PAD_DOWN: u16 = 0x0002;
            const PAD_LEFT: u16 = 0x0004;
            const PAD_RIGHT: u16 = 0x0008;
            const PAD_A: u16 = 0x1000;
            const PAD_B: u16 = 0x2000;
            const PAD_X: u16 = 0x4000;

            let held_ud = (cur_pad_btns & (PAD_UP | PAD_DOWN)) != 0
                && now_ms.saturating_sub(ns.last_pad_repeat_ms) >= 160;

            if ready_confirm && (edge_pad & PAD_B) != 0 {
                act = Action::Cancel;
            } else if ready_confirm && (edge_pad & PAD_A) != 0 {
                let mut final_text = ns.buf.clone();
                if ns.pad_picking && final_text.chars().count() < NAMING_MAX_LEN {
                    if let Some(&b) = NAMING_CHARSET.get(ns.pad_char_idx % NAMING_CHARSET.len()) {
                        final_text.push(b as char);
                    }
                }
                act = Action::Confirm(ns.kind.clone(), final_text);
            } else if (edge_pad & (PAD_LEFT | PAD_X)) != 0 {
                if ns.pad_picking {
                    ns.pad_picking = false;
                } else {
                    ns.buf.pop();
                }
                act = Action::Refresh;
            } else if (edge_pad & PAD_RIGHT) != 0 {
                if ns.pad_picking {
                    if ns.buf.chars().count() < NAMING_MAX_LEN {
                        if let Some(&b) = NAMING_CHARSET.get(ns.pad_char_idx % NAMING_CHARSET.len()) {
                            ns.buf.push(b as char);
                        }
                    }
                    // Start next character picking lowercase after first char, uppercase after space
                    ns.pad_char_idx = if ns.buf.ends_with(' ') { 0 } else { 26 };
                } else {
                    ns.pad_picking = true;
                    ns.pad_char_idx = if ns.buf.is_empty() || ns.buf.ends_with(' ') { 0 } else { 26 };
                }
                act = Action::Refresh;
            } else if (edge_pad & PAD_UP) != 0 || (held_ud && (cur_pad_btns & PAD_UP) != 0) {
                ns.last_pad_repeat_ms = now_ms;
                if !ns.pad_picking {
                    ns.pad_picking = true;
                    ns.pad_char_idx = if ns.buf.is_empty() || ns.buf.ends_with(' ') { 0 } else { 26 };
                } else {
                    ns.pad_char_idx = (ns.pad_char_idx + 1) % NAMING_CHARSET.len();
                }
                act = Action::Refresh;
            } else if (edge_pad & PAD_DOWN) != 0 || (held_ud && (cur_pad_btns & PAD_DOWN) != 0) {
                ns.last_pad_repeat_ms = now_ms;
                if !ns.pad_picking {
                    ns.pad_picking = true;
                    ns.pad_char_idx = if ns.buf.is_empty() || ns.buf.ends_with(' ') { 0 } else { 26 };
                } else {
                    ns.pad_char_idx = (ns.pad_char_idx + NAMING_CHARSET.len() - 1) % NAMING_CHARSET.len();
                }
                act = Action::Refresh;
            }
        }

        // 3. Blink cursor smoothly every 450ms
        let bucket = now_ms / 450;
        if matches!(act, Action::None) && !ns.pad_picking && bucket != ns.last_blink_bucket {
            ns.last_blink_bucket = bucket;
            act = Action::Refresh;
        }
        act
    };

    match action {
        Action::None => {}
        Action::Refresh => {
            refresh_all_labels(now_ms);
            flush_live_shop_redraw();
        }
        Action::Cancel => {
            cancel_naming_mode(now_ms);
            flush_live_shop_redraw();
        }
        Action::Confirm(kind, typed) => {
            if let Ok(mut s) = SESSION.lock() {
                s.last_select_ms = now_ms;
            }
            NAMING_ACTIVE.store(false, Ordering::Release);
            if let Ok(mut g) = NAMING.lock() {
                *g = None;
            }
            match kind {
                NamingKind::SaveNew => save_named_new_preset(&typed, now_ms),
                NamingKind::Rename { old_slug } => {
                    apply_rename_custom_preset(&old_slug, &typed, now_ms)
                }
                NamingKind::SaveNewFace => save_named_new_face_preset(&typed, now_ms),
                NamingKind::RenameFace { old_slug } => {
                    apply_rename_face_preset(&old_slug, &typed, now_ms)
                }
            }
            refresh_all_labels(now_ms);
            flush_live_shop_redraw();
        }
    }
    true
}

/// Persists the current in-game Wardrobe BODY draft cleanly to disk & assigns it as the character's
/// auto-load Body Preset without overwriting built-in starter presets or baking face fields into body files.
fn commit_current_draft(now_ms: u64, show_toast: bool) {
    let Some((slot, mut draft)) = state::get_ingame_draft() else {
        return;
    };
    let (selected_slug, modified_sliders) = SESSION
        .lock()
        .map(|s| (s.selected_slug.clone(), s.modified_sliders))
        .unwrap_or((None, true));

    if !modified_sliders {
        if let Some(slug) = selected_slug {
            state::assign_preset_slug(slot, slug.clone());
            let name = draft.name.clone();
            if let Ok(mut s) = SESSION.lock() {
                s.dirty_session = s.modified_face_sliders;
                s.pending_delete_slug = None;
                s.saved_notice_until = now_ms.saturating_add(2500);
                s.saved_notice_is_new = false;
                s.saved_notice_is_face = false;
                s.saved_notice_text = Some(name.clone());
                s.notice_was_active = true;
            }
            if show_toast {
                queue_toast("VI Body Studio", format!("Saved body \"{name}\" for {}", slot.display_name()));
            }
            return;
        }
    }

    if draft.is_body_vanilla_passthrough() {
        state::assign_preset_slug(slot, String::new());
        if let Ok(mut s) = SESSION.lock() {
            s.selected_slug = Some(String::new());
            s.preset_cycle_idx = 0;
            s.modified_sliders = false;
            s.dirty_session = s.modified_face_sliders;
            s.pending_delete_slug = None;
            s.saved_notice_until = now_ms.saturating_add(2500);
            s.saved_notice_is_new = false;
            s.saved_notice_is_face = false;
            s.saved_notice_text = Some("Vanilla Stock".to_owned());
            s.notice_was_active = true;
        }
        if show_toast {
            queue_toast("VI Body Studio", format!("Saved Vanilla Stock body for {}", slot.display_name()));
        }
        return;
    }

    // Preserve active user-created custom preset name, or save under `<Character> Custom`
    // so built-in starter presets always stay untouched! Strip face fields before writing the
    // body preset file so body presets never clobber independent Face Presets.
    let target_name = save_target_name(slot, selected_slug.as_deref(), &draft.name);
    draft.name = target_name.clone();
    let mut body_only = draft.clone();
    body_only.clear_face_to_stock();
    match state::save_and_assign_preset(slot, &body_only) {
        Ok(slug) => {
            tracing::info!(
                "vi_body [saved]: slot={} custom_slug={slug:?} name={target_name:?}",
                slot.display_name()
            );
            state::set_ingame_draft(Some((slot, draft)));
            if let Ok(mut s) = SESSION.lock() {
                s.selected_slug = Some(slug.clone());
                s.modified_sliders = false;
                s.dirty_session = s.modified_face_sliders;
                s.pending_delete_slug = None;
                s.saved_notice_until = now_ms.saturating_add(2500);
                s.saved_notice_is_new = false;
                s.saved_notice_is_face = false;
                s.saved_notice_text = Some(target_name.clone());
                s.notice_was_active = true;
            }
            sync_preset_cycle_idx(slot, &slug);
            if show_toast {
                queue_toast(
                    "VI Body Studio",
                    format!("Saved body preset \"{target_name}\" for {}", slot.display_name()),
                );
            }
        }
        Err(e) => {
            tracing::warn!("vi_body: failed to save custom preset for {}: {e}", slot.display_name());
        }
    }
}

fn delete_selected_custom_preset(now_ms: u64) {
    let (slot, selected_slug, pending_slug) = SESSION
        .lock()
        .map(|s| (s.active_slot, s.selected_slug.clone(), s.pending_delete_slug.clone()))
        .unwrap_or((CharacterSlot::Lucia, None, None));
    let Some(slug) = selected_slug else { return };
    if slug.is_empty() || state::is_starter_slug(&slug) {
        return;
    }
    if pending_slug.as_deref() != Some(slug.as_str()) {
        if let Ok(mut s) = SESSION.lock() {
            s.pending_delete_slug = Some(slug);
        }
        refresh_all_labels(now_ms);
        return;
    }
    let old_name = state::load_preset_by_slug(&slug)
        .map(|p| p.name)
        .unwrap_or_else(|| slug.clone());
    match state::delete_custom_preset(&slug) {
        Ok(true) => {
            tracing::info!("vi_body [deleted]: slug={slug:?} name={old_name:?}");
            let mut next_draft = state::get_ingame_draft()
                .filter(|(sl, _)| *sl == slot)
                .map(|(_, d)| d)
                .unwrap_or_else(|| {
                    BodyPreset::stock(
                        "Vanilla Stock",
                        if slot.is_male() { BodyGender::Male } else { BodyGender::Female },
                    )
                });
            next_draft.clear_body_to_stock();
            state::set_ingame_draft(Some((slot, next_draft)));
            if let Ok(mut s) = SESSION.lock() {
                s.preset_cycle_idx = 0;
                s.selected_slug = Some(String::new());
                s.modified_sliders = false;
                s.dirty_session = s.modified_face_sliders;
                s.pending_delete_slug = None;
                s.saved_notice_until = 0;
                s.notice_was_active = false;
            }
            queue_toast("VI Body Studio", format!("Deleted body preset \"{old_name}\""));
            refresh_all_labels(now_ms);
        }
        Ok(false) => {}
        Err(e) => {
            tracing::warn!("vi_body: failed to delete preset {slug:?}: {e}");
        }
    }
}

fn reset_to_stock(now_ms: u64) {
    let slot = SESSION
        .lock()
        .map(|s| s.active_slot)
        .unwrap_or_else(|_| active_player_slot());
    let draft = BodyPreset::stock(
        "Vanilla Stock",
        if slot.is_male() { BodyGender::Male } else { BodyGender::Female },
    );
    if let Ok(mut s) = SESSION.lock() {
        s.preset_cycle_idx = 0;
        s.selected_slug = Some(String::new());
        s.modified_sliders = false;
        s.face_preset_cycle_idx = 0;
        s.selected_face_slug = Some(String::new());
        s.selected_face_name = None;
        s.modified_face_sliders = false;
        s.dirty_session = false;
        s.pending_delete_slug = None;
        s.pending_delete_face_slug = None;
        s.saved_notice_until = now_ms.saturating_add(2500);
        s.saved_notice_is_new = false;
        s.saved_notice_is_face = false;
        s.saved_notice_text = Some("Vanilla Stock".to_owned());
        s.notice_was_active = true;
    }
    state::set_ingame_draft(Some((slot, draft)));
    state::assign_preset_slug(slot, String::new());
    state::assign_face_preset_slug(slot, String::new());
    queue_toast("VI Body Studio", format!("Reset {} to Vanilla Stock", slot.display_name()));
    tracing::info!("vi_body [reset]: slot={} reset to Vanilla Stock", slot.display_name());
    refresh_all_labels(now_ms);
}

fn select_row(idx: usize, now_ms: u64) {
    let slot = SESSION
        .lock()
        .map(|s| s.active_slot)
        .unwrap_or_else(|_| active_player_slot());
    let Some(&row) = rows_for_slot(slot).get(idx) else { return };
    // Debounce because the Xbox title fires both `EV_ITEM_SELECTED` and `EV_SCREEN_HOTKEY(Select)` on one press!
    {
        let mut s = SESSION.lock().unwrap_or_else(|e| e.into_inner());
        if now_ms.saturating_sub(s.last_select_ms) < 180 {
            return;
        }
        s.last_select_ms = now_ms;
    }
    if LOG_INTERACT_BUDGET
        .try_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_sub(1))
        .is_ok()
    {
        tracing::info!("vi_body [select]: idx={idx} row={row:?}");
    }
    match row {
        WardrobeRowKind::SaveNewPreset => {
            start_naming_mode(NamingKind::SaveNew, String::new(), now_ms);
        }
        WardrobeRowKind::SaveCurrentPreset => {
            commit_current_draft(now_ms, true);
            refresh_all_labels(now_ms);
        }
        WardrobeRowKind::RenamePreset => {
            let selected_slug = SESSION.lock().ok().and_then(|s| s.selected_slug.clone());
            if let Some(slug) = selected_slug {
                if !slug.is_empty() && !state::is_starter_slug(&slug) {
                    let cur_name = state::get_ingame_draft()
                        .map(|(_, d)| d.name)
                        .unwrap_or_default();
                    start_naming_mode(NamingKind::Rename { old_slug: slug }, cur_name, now_ms);
                } else {
                    queue_toast(
                        "VI Body Studio",
                        "Select or create a custom body preset first before renaming.",
                    );
                }
            }
        }
        WardrobeRowKind::SaveNewFacePreset => {
            start_naming_mode(NamingKind::SaveNewFace, String::new(), now_ms);
        }
        WardrobeRowKind::SaveCurrentFacePreset => {
            commit_current_face_draft(now_ms, true);
            refresh_all_labels(now_ms);
        }
        WardrobeRowKind::RenameFacePreset => {
            let (selected_face_slug, selected_face_name) = SESSION
                .lock()
                .ok()
                .map(|s| (s.selected_face_slug.clone(), s.selected_face_name.clone()))
                .unwrap_or((None, None));
            if let Some(slug) = selected_face_slug.filter(|s| !s.is_empty()) {
                let cur_name = selected_face_name
                    .or_else(|| state::load_face_preset_by_slug(&slug).map(|f| f.name))
                    .unwrap_or_default();
                start_naming_mode(NamingKind::RenameFace { old_slug: slug }, cur_name, now_ms);
            } else {
                queue_toast(
                    "VI Body Studio",
                    "Save or select a Face Preset first before renaming.",
                );
            }
        }
        WardrobeRowKind::DeleteFacePreset => {
            delete_selected_face_preset(now_ms);
        }
        WardrobeRowKind::DeleteCustomPreset => {
            delete_selected_custom_preset(now_ms);
        }
        WardrobeRowKind::Uncapped
        | WardrobeRowKind::Groom(_)
        | WardrobeRowKind::HeadEthnicity
        | WardrobeRowKind::BodySkinShade
        | WardrobeRowKind::EyeColor
        | WardrobeRowKind::FacepaintStyle
        | WardrobeRowKind::FacepaintColor
        | WardrobeRowKind::FacepaintFinish
        | WardrobeRowKind::EyebrowColor
        | WardrobeRowKind::LipPreset => {
            step_row(idx, 1.0, false, now_ms);
        }
        WardrobeRowKind::FacePresetCycle
        | WardrobeRowKind::FacepaintOpacity
        | WardrobeRowKind::LipFullness
        | WardrobeRowKind::LipUpper
        | WardrobeRowKind::LipLower
        | WardrobeRowKind::LipWidth
        | WardrobeRowKind::LipCorners => {
            commit_current_face_draft(now_ms, true);
            refresh_all_labels(now_ms);
        }
        WardrobeRowKind::ResetAll => {
            reset_to_stock(now_ms);
        }
        // Pressing A / Enter on `Body Preset` or any body slider row saves & applies your current body
        // without changing the highlighted row.
        _ => {
            commit_current_draft(now_ms, true);
            refresh_all_labels(now_ms);
        }
    }
}

fn step_row(idx: usize, dir: f32, fine: bool, now_ms: u64) {
    let slot_hint = SESSION
        .lock()
        .map(|s| s.active_slot)
        .unwrap_or_else(|_| active_player_slot());
    let Some(&row) = rows_for_slot(slot_hint).get(idx) else { return };
    // Action-only buttons require explicit Select (`A` / `Enter`) so bumping Left/Right never
    // accidentally creates duplicate preset files, deletes a preset, or resets your sculpt.
    if matches!(
        row,
        WardrobeRowKind::SaveNewPreset
            | WardrobeRowKind::SaveCurrentPreset
            | WardrobeRowKind::RenamePreset
            | WardrobeRowKind::SaveNewFacePreset
            | WardrobeRowKind::SaveCurrentFacePreset
            | WardrobeRowKind::RenameFacePreset
            | WardrobeRowKind::DeleteFacePreset
            | WardrobeRowKind::DeleteCustomPreset
            | WardrobeRowKind::ResetAll
    ) {
        return;
    }
    let (slot, mut draft) = state::get_ingame_draft().unwrap_or_else(|| {
        let sl = active_player_slot();
        let d = state::effective_preset(sl).unwrap_or_else(|| {
            BodyPreset::stock(
                format!("{} Custom", sl.display_name()),
                if sl.is_male() { BodyGender::Male } else { BodyGender::Female },
            )
        });
        (sl, d)
    });

    if LOG_INTERACT_BUDGET
        .try_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_sub(1))
        .is_ok()
    {
        tracing::info!("vi_body [step]: idx={idx} row={row:?} dir={dir:+.0} fine={fine}");
    }

    let mut auto_assign_slug: Option<String> = None;
    let mut auto_assign_face_slug: Option<String> = None;
    let mut apply_face_groom: Option<std::collections::BTreeMap<String, String>> = None;
    match row {
        WardrobeRowKind::PresetCycle => {
            let list = state::preset_list_for_slot(slot);
            if !list.is_empty() {
                let mut s = SESSION.lock().unwrap_or_else(|e| e.into_inner());
                let step = if dir >= 0.0 { 1isize } else { -1isize };
                s.preset_cycle_idx =
                    (s.preset_cycle_idx as isize + step).rem_euclid(list.len() as isize) as usize;
                let (slug, _) = list[s.preset_cycle_idx].clone();
                // Switching Body Preset ONLY updates body morphs/bones/body details —
                // Facepaint, Eyebrow Color, 3D Lip Sculpt, and Hair/Makeup/Piercings/Tattoos stay 100% intact!
                if slug.is_empty() {
                    draft.clear_body_to_stock();
                } else if let Some(p) = state::load_preset_by_slug(&slug) {
                    draft.apply_body_only_from(&p);
                }
                // If migrating off a legacy combined preset that had face data and no separate
                // Face Preset is assigned yet, mark face dirty so leaving Body Studio preserves it!
                if s.selected_face_slug.as_deref().unwrap_or("").is_empty()
                    && draft.has_any_face_data()
                {
                    s.modified_face_sliders = true;
                }
                s.selected_slug = Some(slug.clone());
                s.modified_sliders = false;
                s.dirty_session = s.modified_face_sliders;
                s.pending_delete_slug = None;
                auto_assign_slug = Some(slug);
            }
        }
        WardrobeRowKind::FacePresetCycle => {
            let list = state::face_preset_list_for_slot(slot);
            if !list.is_empty() {
                let mut s = SESSION.lock().unwrap_or_else(|e| e.into_inner());
                let step = if dir >= 0.0 { 1isize } else { -1isize };
                s.face_preset_cycle_idx =
                    (s.face_preset_cycle_idx as isize + step).rem_euclid(list.len() as isize) as usize;
                let (slug, disp_name) = list[s.face_preset_cycle_idx].clone();
                if slug.is_empty() {
                    s.selected_face_slug = Some(String::new());
                    s.selected_face_name = None;
                } else if let Some(fp) = state::load_face_preset_by_slug(&slug) {
                    // Switching Face Preset ONLY updates face fields & face/head grooming —
                    // Body morphs, bones, and body details stay 100% intact!
                    draft.apply_face_from(&fp);
                    s.selected_face_slug = Some(slug.clone());
                    s.selected_face_name = Some(fp.name.clone());
                    if !fp.grooming.is_empty() {
                        apply_face_groom = Some(fp.grooming.clone());
                    }
                } else {
                    s.selected_face_slug = Some(slug.clone());
                    s.selected_face_name = Some(disp_name);
                }
                s.modified_face_sliders = false;
                s.dirty_session = s.modified_sliders;
                s.pending_delete_face_slug = None;
                auto_assign_face_slug = Some(slug);
            }
        }
        WardrobeRowKind::Groom(cat) => {
            hair_makeup::step(cat, dir, now_ms);
            refresh_all_labels(now_ms);
            return;
        }
        WardrobeRowKind::EyebrowColor => {
            let all = HairColorChoice::ALL;
            let pos = all.iter().position(|&t| t == draft.details.eyebrow_color).unwrap_or(0) as isize;
            let next = (pos + if dir >= 0.0 { 1 } else { -1 }).rem_euclid(all.len() as isize) as usize;
            draft.details.eyebrow_color = all[next];
            if let Ok(mut s) = SESSION.lock() {
                s.modified_face_sliders = true;
                s.dirty_session = true;
                s.pending_delete_face_slug = None;
            }
        }
        WardrobeRowKind::LipPreset => {
            let all = LipShapePreset::ALL;
            let pos = all.iter().position(|&t| t == draft.lips.preset).unwrap_or(0) as isize;
            let next = (pos + if dir >= 0.0 { 1 } else { -1 }).rem_euclid(all.len() as isize) as usize;
            draft.lips.apply_preset(all[next], slot.is_male());
            if let Ok(mut s) = SESSION.lock() {
                s.modified_face_sliders = true;
                s.dirty_session = true;
                s.pending_delete_face_slug = None;
            }
        }
        WardrobeRowKind::LipFullness => {
            let d = if fine { 0.02 } else { 0.10 } * dir;
            draft.lips.fullness = ((draft.lips.fullness + d).clamp(-1.0, 1.0) * 100.0).round() / 100.0;
            if let Ok(mut s) = SESSION.lock() {
                s.modified_face_sliders = true;
                s.dirty_session = true;
                s.pending_delete_face_slug = None;
            }
        }
        WardrobeRowKind::LipUpper => {
            let d = if fine { 0.02 } else { 0.10 } * dir;
            draft.lips.upper_lip = ((draft.lips.upper_lip + d).clamp(-1.0, 1.0) * 100.0).round() / 100.0;
            if let Ok(mut s) = SESSION.lock() {
                s.modified_face_sliders = true;
                s.dirty_session = true;
                s.pending_delete_face_slug = None;
            }
        }
        WardrobeRowKind::LipLower => {
            let d = if fine { 0.02 } else { 0.10 } * dir;
            draft.lips.lower_lip = ((draft.lips.lower_lip + d).clamp(-1.0, 1.0) * 100.0).round() / 100.0;
            if let Ok(mut s) = SESSION.lock() {
                s.modified_face_sliders = true;
                s.dirty_session = true;
                s.pending_delete_face_slug = None;
            }
        }
        WardrobeRowKind::LipWidth => {
            let d = if fine { 0.02 } else { 0.10 } * dir;
            draft.lips.width = ((draft.lips.width + d).clamp(-1.0, 1.0) * 100.0).round() / 100.0;
            if let Ok(mut s) = SESSION.lock() {
                s.modified_face_sliders = true;
                s.dirty_session = true;
                s.pending_delete_face_slug = None;
            }
        }
        WardrobeRowKind::LipCorners => {
            let d = if fine { 0.02 } else { 0.10 } * dir;
            draft.lips.corners = ((draft.lips.corners + d).clamp(-1.0, 1.0) * 100.0).round() / 100.0;
            if let Ok(mut s) = SESSION.lock() {
                s.modified_face_sliders = true;
                s.dirty_session = true;
                s.pending_delete_face_slug = None;
            }
        }
        WardrobeRowKind::Morph(id, _) => {
            let delta = if fine { 0.02 } else { 0.10 } * dir;
            let (lo, hi) = morph_bounds(id, draft.uncapped);
            let next = (draft.get_morph(id) + delta).clamp(lo, hi);
            draft.set_morph(id, next);
            if let Ok(mut s) = SESSION.lock() {
                s.modified_sliders = true;
                s.dirty_session = true;
                s.pending_delete_slug = None;
            }
        }
        WardrobeRowKind::PenisLength => {
            let d = if fine { 0.02 } else { 0.10 } * dir;
            draft.bones.penis_length = (draft.bones.penis_length + d).clamp(0.45, 2.50);
            if let Ok(mut s) = SESSION.lock() {
                s.modified_sliders = true;
                s.dirty_session = true;
                s.pending_delete_slug = None;
            }
        }
        WardrobeRowKind::PenisGirth => {
            let d = if fine { 0.02 } else { 0.10 } * dir;
            draft.bones.penis_girth = (draft.bones.penis_girth + d).clamp(0.50, 2.20);
            if let Ok(mut s) = SESSION.lock() {
                s.modified_sliders = true;
                s.dirty_session = true;
                s.pending_delete_slug = None;
            }
        }
        WardrobeRowKind::PenisHead => {
            let d = if fine { 0.02 } else { 0.10 } * dir;
            draft.bones.penis_head = (draft.bones.penis_head + d).clamp(0.60, 2.00);
            if let Ok(mut s) = SESSION.lock() {
                s.modified_sliders = true;
                s.dirty_session = true;
                s.pending_delete_slug = None;
            }
        }
        WardrobeRowKind::ScrotumSize => {
            let d = if fine { 0.02 } else { 0.10 } * dir;
            draft.bones.scrotum_size = (draft.bones.scrotum_size + d).clamp(0.50, 2.20);
            if let Ok(mut s) = SESSION.lock() {
                s.modified_sliders = true;
                s.dirty_session = true;
                s.pending_delete_slug = None;
            }
        }
        WardrobeRowKind::BreastBone => {
            let d = if fine { 0.02 } else { 0.10 } * dir;
            draft.bones.breast_bone_scale = (draft.bones.breast_bone_scale + d).clamp(0.60, 1.90);
            if let Ok(mut s) = SESSION.lock() {
                s.modified_sliders = true;
                s.dirty_session = true;
                s.pending_delete_slug = None;
            }
        }
        WardrobeRowKind::ButtBone => {
            let d = if fine { 0.02 } else { 0.10 } * dir;
            draft.bones.butt_bone_scale = (draft.bones.butt_bone_scale + d).clamp(0.60, 1.90);
            if let Ok(mut s) = SESSION.lock() {
                s.modified_sliders = true;
                s.dirty_session = true;
                s.pending_delete_slug = None;
            }
        }
        WardrobeRowKind::WaistBone => {
            let d = if fine { 0.02 } else { 0.10 } * dir;
            draft.bones.waist_bone_scale = (draft.bones.waist_bone_scale + d).clamp(0.65, 1.60);
            if let Ok(mut s) = SESSION.lock() {
                s.modified_sliders = true;
                s.dirty_session = true;
                s.pending_delete_slug = None;
            }
        }
        WardrobeRowKind::ThighBone => {
            let d = if fine { 0.02 } else { 0.10 } * dir;
            draft.bones.thigh_bone_scale = (draft.bones.thigh_bone_scale + d).clamp(0.70, 1.75);
            if let Ok(mut s) = SESSION.lock() {
                s.modified_sliders = true;
                s.dirty_session = true;
                s.pending_delete_slug = None;
            }
        }
        WardrobeRowKind::CalfBone => {
            let d = if fine { 0.02 } else { 0.10 } * dir;
            draft.bones.calf_bone_scale = (draft.bones.calf_bone_scale + d).clamp(0.70, 1.75);
            if let Ok(mut s) = SESSION.lock() {
                s.modified_sliders = true;
                s.dirty_session = true;
                s.pending_delete_slug = None;
            }
        }
        WardrobeRowKind::NormalTier => {
            let all = NormalTier::ALL;
            let pos = all.iter().position(|&t| t == draft.normal_tier).unwrap_or(0) as isize;
            let next = (pos + if dir >= 0.0 { 1 } else { -1 }).rem_euclid(all.len() as isize) as usize;
            draft.normal_tier = all[next];
            if let Ok(mut s) = SESSION.lock() {
                s.modified_sliders = true;
                s.dirty_session = true;
                s.pending_delete_slug = None;
            }
        }
        WardrobeRowKind::Cellulite => {
            let d = if fine { 0.02 } else { 0.10 } * dir;
            draft.details.cellulite = ((draft.details.cellulite + d).clamp(0.0, 1.0) * 100.0).round() / 100.0;
            if let Ok(mut s) = SESSION.lock() {
                s.modified_sliders = true;
                s.dirty_session = true;
                s.pending_delete_slug = None;
            }
        }
        WardrobeRowKind::StretchmarksStyle => {
            let all = StretchmarksStyle::ALL;
            let pos = all.iter().position(|&t| t == draft.details.stretchmarks_style).unwrap_or(0) as isize;
            let next = (pos + if dir >= 0.0 { 1 } else { -1 }).rem_euclid(all.len() as isize) as usize;
            draft.details.stretchmarks_style = all[next];
            if draft.details.stretchmarks_style != StretchmarksStyle::Off && draft.details.stretchmarks < 0.05 {
                draft.details.stretchmarks = 1.0;
            }
            if let Ok(mut s) = SESSION.lock() {
                s.modified_sliders = true;
                s.dirty_session = true;
                s.pending_delete_slug = None;
            }
        }
        WardrobeRowKind::Stretchmarks => {
            let d = if fine { 0.02 } else { 0.10 } * dir;
            draft.details.stretchmarks = ((draft.details.stretchmarks + d).clamp(0.0, 1.0) * 100.0).round() / 100.0;
            if draft.details.stretchmarks > 0.0 && draft.details.stretchmarks_style == StretchmarksStyle::Off {
                draft.details.stretchmarks_style = StretchmarksStyle::HipsThighs;
            }
            if let Ok(mut s) = SESSION.lock() {
                s.modified_sliders = true;
                s.dirty_session = true;
                s.pending_delete_slug = None;
            }
        }
        WardrobeRowKind::TanlinesStyle => {
            let all = TanlinesStyle::ALL;
            let pos = all.iter().position(|&t| t == draft.details.tanlines_style).unwrap_or(0) as isize;
            let next = (pos + if dir >= 0.0 { 1 } else { -1 }).rem_euclid(all.len() as isize) as usize;
            draft.details.tanlines_style = all[next];
            if draft.details.tanlines_style != TanlinesStyle::Off && draft.details.tanlines < 0.05 {
                draft.details.tanlines = 1.0;
            }
            if let Ok(mut s) = SESSION.lock() {
                s.modified_sliders = true;
                s.dirty_session = true;
                s.pending_delete_slug = None;
            }
        }
        WardrobeRowKind::Tanlines => {
            let d = if fine { 0.02 } else { 0.10 } * dir;
            draft.details.tanlines = ((draft.details.tanlines + d).clamp(0.0, 1.0) * 100.0).round() / 100.0;
            if draft.details.tanlines > 0.0 && draft.details.tanlines_style == TanlinesStyle::Off {
                draft.details.tanlines_style = TanlinesStyle::Bikini;
            }
            if let Ok(mut s) = SESSION.lock() {
                s.modified_sliders = true;
                s.dirty_session = true;
                s.pending_delete_slug = None;
            }
        }
        WardrobeRowKind::BodySweat => {
            let d = if fine { 0.02 } else { 0.05 } * dir;
            draft.details.body_sweat = ((draft.details.body_sweat + d).clamp(0.0, 1.0) * 100.0).round() / 100.0;
            if let Ok(mut s) = SESSION.lock() {
                s.modified_sliders = true;
                s.dirty_session = true;
                s.pending_delete_slug = None;
            }
        }
        WardrobeRowKind::BodyOil => {
            let d = if fine { 0.02 } else { 0.05 } * dir;
            draft.details.body_oil = ((draft.details.body_oil + d).clamp(0.0, 1.0) * 100.0).round() / 100.0;
            if let Ok(mut s) = SESSION.lock() {
                s.modified_sliders = true;
                s.dirty_session = true;
                s.pending_delete_slug = None;
            }
        }
        WardrobeRowKind::HeadEthnicity => {
            let all = HeadEthnicity::ALL;
            let pos = all
                .iter()
                .position(|&e| e == draft.details.head_ethnicity)
                .unwrap_or(0) as isize;
            let next = (pos + if dir >= 0.0 { 1 } else { -1 }).rem_euclid(all.len() as isize) as usize;
            draft.details.head_ethnicity = all[next];
            draft.details.body_skin_shade = BodySkinShade::MatchEthnicity;
            hair_makeup::select_skin_tone_item(draft.details.head_ethnicity.default_skin_tone_item(), now_ms);
            if let Ok(mut s) = SESSION.lock() {
                s.modified_face_sliders = true;
                s.dirty_session = true;
                s.pending_delete_face_slug = None;
            }
        }
        WardrobeRowKind::BodySkinShade => {
            let all = BodySkinShade::ALL;
            let pos = all
                .iter()
                .position(|&e| e == draft.details.body_skin_shade)
                .unwrap_or(0) as isize;
            let next = (pos + if dir >= 0.0 { 1 } else { -1 }).rem_euclid(all.len() as isize) as usize;
            draft.details.body_skin_shade = all[next];
            let tone_item = match draft.details.body_skin_shade {
                BodySkinShade::MatchEthnicity => draft.details.head_ethnicity.default_skin_tone_item(),
                explicit => explicit.default_skin_tone_item(),
            };
            hair_makeup::select_skin_tone_item(tone_item, now_ms);
            if let Ok(mut s) = SESSION.lock() {
                s.modified_face_sliders = true;
                s.dirty_session = true;
                s.pending_delete_face_slug = None;
            }
        }
        WardrobeRowKind::EyeColor => {
            let all = EyeColor::ALL;
            let pos = all
                .iter()
                .position(|&e| e == draft.details.eye_color)
                .unwrap_or(0) as isize;
            let next = (pos + if dir >= 0.0 { 1 } else { -1 }).rem_euclid(all.len() as isize) as usize;
            draft.details.eye_color = all[next];
            if let Ok(mut s) = SESSION.lock() {
                s.modified_face_sliders = true;
                s.dirty_session = true;
                s.pending_delete_face_slug = None;
            }
        }
        WardrobeRowKind::FacepaintStyle => {
            let all = FacepaintStyle::ALL;
            let pos = all
                .iter()
                .position(|&t| t == draft.details.facepaint_style)
                .unwrap_or(0) as isize;
            let next = (pos + if dir >= 0.0 { 1 } else { -1 }).rem_euclid(all.len() as isize) as usize;
            draft.details.facepaint_style = all[next];
            if draft.details.facepaint_style != FacepaintStyle::Off
                && draft.details.facepaint_opacity < 0.05
            {
                draft.details.facepaint_opacity = 1.0;
            }
            if let Ok(mut s) = SESSION.lock() {
                s.modified_face_sliders = true;
                s.dirty_session = true;
                s.pending_delete_face_slug = None;
            }
        }
        WardrobeRowKind::FacepaintColor => {
            let all = FacepaintColor::ALL;
            let pos = all
                .iter()
                .position(|&c| c == draft.details.facepaint_color)
                .unwrap_or(0) as isize;
            let next = (pos + if dir >= 0.0 { 1 } else { -1 }).rem_euclid(all.len() as isize) as usize;
            draft.details.facepaint_color = all[next];
            if draft.details.facepaint_color != FacepaintColor::Default {
                if draft.details.facepaint_style == FacepaintStyle::Off {
                    draft.details.facepaint_style = FacepaintStyle::FullFaceLipSafe;
                }
                if draft.details.facepaint_opacity < 0.05 {
                    draft.details.facepaint_opacity = 1.0;
                }
            }
            if let Ok(mut s) = SESSION.lock() {
                s.modified_face_sliders = true;
                s.dirty_session = true;
                s.pending_delete_face_slug = None;
            }
        }
        WardrobeRowKind::FacepaintFinish => {
            let all = FacepaintFinish::ALL;
            let pos = all
                .iter()
                .position(|&f| f == draft.details.facepaint_finish)
                .unwrap_or(0) as isize;
            let next = (pos + if dir >= 0.0 { 1 } else { -1 }).rem_euclid(all.len() as isize) as usize;
            draft.details.facepaint_finish = all[next];
            if draft.details.facepaint_style == FacepaintStyle::Off {
                draft.details.facepaint_style = FacepaintStyle::FullFaceLipSafe;
            }
            if draft.details.facepaint_opacity < 0.05 {
                draft.details.facepaint_opacity = 1.0;
            }
            if let Ok(mut s) = SESSION.lock() {
                s.modified_face_sliders = true;
                s.dirty_session = true;
                s.pending_delete_face_slug = None;
            }
        }
        WardrobeRowKind::FacepaintOpacity => {
            let d = if fine { 0.02 } else { 0.10 } * dir;
            draft.details.facepaint_opacity =
                ((draft.details.facepaint_opacity + d).clamp(0.0, 1.0) * 100.0).round() / 100.0;
            if draft.details.facepaint_opacity > 0.0
                && draft.details.facepaint_style == FacepaintStyle::Off
            {
                draft.details.facepaint_style = FacepaintStyle::FullFaceLipSafe;
            }
            if let Ok(mut s) = SESSION.lock() {
                s.modified_face_sliders = true;
                s.dirty_session = true;
                s.pending_delete_face_slug = None;
            }
        }
        WardrobeRowKind::PubicHairStyle => {
            let all = PubicHairStyle::ALL;
            let pos = all.iter().position(|&t| t == draft.details.pubic_hair_style).unwrap_or(0) as isize;
            let next = (pos + if dir >= 0.0 { 1 } else { -1 }).rem_euclid(all.len() as isize) as usize;
            draft.details.pubic_hair_style = all[next];
            if let Ok(mut s) = SESSION.lock() {
                s.modified_sliders = true;
                s.dirty_session = true;
                s.pending_delete_slug = None;
            }
        }
        WardrobeRowKind::PubicHairColor => {
            let all = HairColorChoice::ALL;
            let pos = all.iter().position(|&t| t == draft.details.pubic_hair_color).unwrap_or(0) as isize;
            let next = (pos + if dir >= 0.0 { 1 } else { -1 }).rem_euclid(all.len() as isize) as usize;
            draft.details.pubic_hair_color = all[next];
            if let Ok(mut s) = SESSION.lock() {
                s.modified_sliders = true;
                s.dirty_session = true;
                s.pending_delete_slug = None;
            }
        }
        WardrobeRowKind::ArmpitHairStyle => {
            let all = ArmpitHairStyle::ALL;
            let pos = all.iter().position(|&t| t == draft.details.armpit_hair_style).unwrap_or(0) as isize;
            let next = (pos + if dir >= 0.0 { 1 } else { -1 }).rem_euclid(all.len() as isize) as usize;
            draft.details.armpit_hair_style = all[next];
            if let Ok(mut s) = SESSION.lock() {
                s.modified_sliders = true;
                s.dirty_session = true;
                s.pending_delete_slug = None;
            }
        }
        WardrobeRowKind::ArmpitHairColor => {
            let all = HairColorChoice::ALL;
            let pos = all.iter().position(|&t| t == draft.details.armpit_hair_color).unwrap_or(0) as isize;
            let next = (pos + if dir >= 0.0 { 1 } else { -1 }).rem_euclid(all.len() as isize) as usize;
            draft.details.armpit_hair_color = all[next];
            if let Ok(mut s) = SESSION.lock() {
                s.modified_sliders = true;
                s.dirty_session = true;
                s.pending_delete_slug = None;
            }
        }
        WardrobeRowKind::Uncapped => {
            draft.uncapped = !draft.uncapped;
            if let Ok(mut s) = SESSION.lock() {
                s.modified_sliders = true;
                s.dirty_session = true;
                s.pending_delete_slug = None;
            }
        }
        WardrobeRowKind::SaveNewPreset
        | WardrobeRowKind::SaveCurrentPreset
        | WardrobeRowKind::RenamePreset
        | WardrobeRowKind::SaveNewFacePreset
        | WardrobeRowKind::SaveCurrentFacePreset
        | WardrobeRowKind::RenameFacePreset
        | WardrobeRowKind::DeleteFacePreset
        | WardrobeRowKind::DeleteCustomPreset
        | WardrobeRowKind::ResetAll => return,
    }

    state::set_ingame_draft(Some((slot, draft)));
    if let Some(slug) = auto_assign_slug {
        // Persist body preset selection immediately without overwriting the active Face Preset!
        state::assign_preset_slug(slot, slug);
    }
    if let Some(fslug) = auto_assign_face_slug {
        // Persist face preset selection immediately without overwriting the active Body Preset!
        state::assign_face_preset_slug(slot, fslug);
    }
    if let Some(g) = apply_face_groom {
        hair_makeup::apply_saved_face_grooming(&g, now_ms);
    }
    refresh_all_labels(now_ms);
}

fn is_face_row(row: WardrobeRowKind) -> bool {
    matches!(
        row,
        WardrobeRowKind::FacePresetCycle
            | WardrobeRowKind::SaveNewFacePreset
            | WardrobeRowKind::SaveCurrentFacePreset
            | WardrobeRowKind::RenameFacePreset
            | WardrobeRowKind::DeleteFacePreset
            | WardrobeRowKind::HeadEthnicity
            | WardrobeRowKind::BodySkinShade
            | WardrobeRowKind::EyeColor
            | WardrobeRowKind::FacepaintStyle
            | WardrobeRowKind::FacepaintColor
            | WardrobeRowKind::FacepaintFinish
            | WardrobeRowKind::FacepaintOpacity
            | WardrobeRowKind::EyebrowColor
            | WardrobeRowKind::LipPreset
            | WardrobeRowKind::LipFullness
            | WardrobeRowKind::LipUpper
            | WardrobeRowKind::LipLower
            | WardrobeRowKind::LipWidth
            | WardrobeRowKind::LipCorners
    )
}

fn reset_single_row(idx: usize, now_ms: u64) {
    let Some((slot, mut draft)) = state::get_ingame_draft() else { return };
    let Some(&row) = rows_for_slot(slot).get(idx) else { return };
    match row {
        WardrobeRowKind::Groom(cat) => {
            hair_makeup::reset_category(cat, now_ms);
            refresh_all_labels(now_ms);
            return;
        }
        WardrobeRowKind::EyebrowColor => draft.details.eyebrow_color = HairColorChoice::MatchHead,
        WardrobeRowKind::HeadEthnicity => {
            draft.details.head_ethnicity = HeadEthnicity::Default;
            draft.details.body_skin_shade = BodySkinShade::MatchEthnicity;
            hair_makeup::select_skin_tone_item(0, now_ms);
        }
        WardrobeRowKind::BodySkinShade => {
            draft.details.body_skin_shade = BodySkinShade::MatchEthnicity;
            hair_makeup::select_skin_tone_item(draft.details.head_ethnicity.default_skin_tone_item(), now_ms);
        }
        WardrobeRowKind::EyeColor => draft.details.eye_color = EyeColor::Default,
        WardrobeRowKind::LipPreset => draft.lips = body_core::LipSculpt::default(),
        WardrobeRowKind::LipFullness => draft.lips.fullness = 0.0,
        WardrobeRowKind::LipUpper => draft.lips.upper_lip = 0.0,
        WardrobeRowKind::LipLower => draft.lips.lower_lip = 0.0,
        WardrobeRowKind::LipWidth => draft.lips.width = 0.0,
        WardrobeRowKind::LipCorners => draft.lips.corners = 0.0,
        WardrobeRowKind::Morph(id, _) => draft.set_morph(id, 0.0),
        WardrobeRowKind::PenisLength => draft.bones.penis_length = 1.0,
        WardrobeRowKind::PenisGirth => draft.bones.penis_girth = 1.0,
        WardrobeRowKind::PenisHead => draft.bones.penis_head = 1.0,
        WardrobeRowKind::ScrotumSize => draft.bones.scrotum_size = 1.0,
        WardrobeRowKind::BreastBone => draft.bones.breast_bone_scale = 1.0,
        WardrobeRowKind::ButtBone => draft.bones.butt_bone_scale = 1.0,
        WardrobeRowKind::WaistBone => draft.bones.waist_bone_scale = 1.0,
        WardrobeRowKind::ThighBone => draft.bones.thigh_bone_scale = 1.0,
        WardrobeRowKind::CalfBone => draft.bones.calf_bone_scale = 1.0,
        WardrobeRowKind::NormalTier => draft.normal_tier = NormalTier::Auto,
        WardrobeRowKind::Cellulite => draft.details.cellulite = 0.0,
        WardrobeRowKind::StretchmarksStyle => {
            draft.details.stretchmarks_style = StretchmarksStyle::Off;
            draft.details.stretchmarks = 0.0;
        }
        WardrobeRowKind::Stretchmarks => draft.details.stretchmarks = 0.0,
        WardrobeRowKind::TanlinesStyle => {
            draft.details.tanlines_style = TanlinesStyle::Off;
            draft.details.tanlines = 0.0;
        }
        WardrobeRowKind::Tanlines => draft.details.tanlines = 0.0,
        WardrobeRowKind::BodySweat => draft.details.body_sweat = 0.0,
        WardrobeRowKind::BodyOil => draft.details.body_oil = 0.0,
        WardrobeRowKind::FacepaintStyle => {
            draft.details.facepaint_style = FacepaintStyle::Off;
            draft.details.facepaint_color = FacepaintColor::Default;
            draft.details.facepaint_finish = FacepaintFinish::Glossy;
            draft.details.facepaint_opacity = 0.0;
        }
        WardrobeRowKind::FacepaintColor => draft.details.facepaint_color = FacepaintColor::Default,
        WardrobeRowKind::FacepaintFinish => draft.details.facepaint_finish = FacepaintFinish::Glossy,
        WardrobeRowKind::FacepaintOpacity => draft.details.facepaint_opacity = 0.0,
        WardrobeRowKind::PubicHairStyle => draft.details.pubic_hair_style = PubicHairStyle::Default,
        WardrobeRowKind::PubicHairColor => draft.details.pubic_hair_color = HairColorChoice::MatchHead,
        WardrobeRowKind::ArmpitHairStyle => draft.details.armpit_hair_style = ArmpitHairStyle::Default,
        WardrobeRowKind::ArmpitHairColor => draft.details.armpit_hair_color = HairColorChoice::MatchHead,
        WardrobeRowKind::Uncapped => draft.uncapped = false,
        _ => return,
    }
    let face_row = is_face_row(row);
    if let Ok(mut s) = SESSION.lock() {
        if face_row {
            s.modified_face_sliders = true;
            s.pending_delete_face_slug = None;
        } else {
            s.modified_sliders = true;
            s.pending_delete_slug = None;
        }
        s.dirty_session = true;
    }
    state::set_ingame_draft(Some((slot, draft)));
    refresh_all_labels(now_ms);
}

fn enter_body_tab(now_ms: u64) {
    let slot = active_player_slot();
    let cur_slug = state::assigned_slug(slot);
    let list = state::preset_list_for_slot(slot);
    let cycle_idx = list.iter().position(|(slug, _)| slug == &cur_slug).unwrap_or(0);
    let valid_slug = list
        .get(cycle_idx)
        .map(|(slug, _)| slug.clone())
        .unwrap_or_default();

    let cur_face_slug = state::assigned_face_slug(slot);
    let face_list = state::face_preset_list_for_slot(slot);
    let face_cycle_idx = face_list
        .iter()
        .position(|(slug, _)| slug == &cur_face_slug)
        .unwrap_or(0);
    let (valid_face_slug, valid_face_name) = face_list
        .get(face_cycle_idx)
        .map(|(slug, name)| {
            if slug.is_empty() {
                (String::new(), None)
            } else {
                (slug.clone(), Some(name.clone()))
            }
        })
        .unwrap_or_else(|| (String::new(), None));

    let mut s = SESSION.lock().unwrap_or_else(|e| e.into_inner());
    if !s.on_body_tab {
        s.active_slot = slot;
        s.focused_idx = 0;
        s.preset_cycle_idx = cycle_idx;
        s.selected_slug = Some(valid_slug);
        s.modified_sliders = false;
        s.face_preset_cycle_idx = face_cycle_idx;
        s.selected_face_slug = Some(valid_face_slug);
        s.selected_face_name = valid_face_name;
        s.modified_face_sliders = false;
        s.dirty_session = false;
        s.saved_notice_until = 0;
        s.saved_notice_is_face = false;
        s.notice_was_active = false;
        s.pending_delete_slug = None;
        s.pending_delete_face_slug = None;
        let draft = state::effective_preset(slot).unwrap_or_else(|| {
            BodyPreset::stock(
                "Vanilla Stock",
                if slot.is_male() { BodyGender::Male } else { BodyGender::Female },
            )
        });
        drop(s);
        IN_WARDROBE.store(true, Ordering::Release);
        // Clear stale GC `shop_item` pointers & list pointers so re-entering `Body Studio`
        // (e.g. after equipping `OUTFITS -> Naked`) always captures the freshly constructed `ItemSource`.
        clear_live_items();
        state::set_ingame_draft(Some((slot, draft)));
        hair_makeup::on_enter_body_tab(slot);
        // Update both ping-pong slots silently BEFORE `on_body_tab = true` so Scaleform reads
        // fresh labels directly from `CatalogNode.hash` (`ha`) on frame 0 with zero spurious redraw!
        refresh_all_labels(now_ms);
        if let Ok(mut s) = SESSION.lock() {
            s.in_wardrobe = true;
            s.tab_bar_visible = true;
            s.wardrobe_gone_checks = 0;
            s.on_body_tab = true;
            s.body_tab_entered_ms = now_ms;
            s.last_stale_check_ms = now_ms;
            s.non_body_checks = 0;
        }
        wardrobe_naked::on_body_tab_entered(now_ms);
        // Schedule a one-shot safe `SHOP_ROOT` / `ItemSource` scan 220ms after entering
        // `Body Studio` (once the Xbox title finishes populating the subcategory row objects).
        RESCAN_AFTER_MS.store(now_ms.saturating_add(220), Ordering::Release);
        tracing::info!("vi_body: entered native Wardrobe 'Body Studio' tab for {}", slot.display_name());
    }
}

fn leave_body_tab(reason: &str) {
    cancel_naming_mode(crate::now_ms());
    let (commit_body, commit_face) = {
        let mut s = SESSION.lock().unwrap_or_else(|e| e.into_inner());
        if !s.on_body_tab {
            return;
        }
        s.on_body_tab = false;
        s.non_body_checks = 0;
        s.pending_delete_slug = None;
        s.pending_delete_face_slug = None;
        (s.modified_sliders, s.modified_face_sliders)
    };
    let now = crate::now_ms();
    if commit_body {
        commit_current_draft(now, false);
    }
    if commit_face {
        commit_current_face_draft(now, false);
    }
    let should_commit = commit_body || commit_face;
    if reason.contains("exit") || reason.contains("closed") || reason.contains("non-wardrobe") {
        face_lips::clear_grills_preview_immediate();
        wardrobe_cam::reset_immediate();
    } else {
        face_lips::set_grills_preview(false, &[], now);
        let slot = SESSION
            .lock()
            .map(|s| s.active_slot)
            .unwrap_or_else(|_| active_player_slot());
        wardrobe_cam::update(ZoomZone::Full, slot, crate::now_ms());
    }
    state::set_ingame_draft(None);
    clear_live_items();
    LAST_BODY_LIST_SEEN_MS.store(0, Ordering::Release);
    for d in &ROW_DIRTY {
        d.store(false, Ordering::Release);
    }
    NEED_SHOP_REDRAW.store(false, Ordering::Release);
    tracing::info!("vi_body: left native Wardrobe 'Body Studio' tab ({reason}, committed={should_commit})");
}

/// Script-thread 60 Hz tick: drives native `OUTFITS -> Naked` discovery & atomic stripping,
/// plus smooth hold-repeat Left/Right scrubbing (D-Pad, Left Stick, Arrow keys, or A/D) while
/// the player is inside our native Wardrobe `"Body Studio"` tab.
pub fn tick(now_ms: u64) {
    // Drain any queued save/delete/reset feed toast safely on the game script thread.
    if let Some((title, body)) = PENDING_TOAST.try_lock().ok().and_then(|mut g| g.take()) {
        unsafe {
            let _ = rva::post_feed_toast(&title, &body, 3.0);
        }
    }

    let (
        mut in_wardrobe,
        cur_tab,
        mut on_tab,
        focused,
        prev_lr,
        hold_started,
        last_step,
        notice_expired,
        wardrobe_opened_ms,
        body_entered_ms,
        last_stale_ms,
    ) = match SESSION.lock() {
        Ok(mut s) => {
            let expired = s.notice_was_active && now_ms >= s.saved_notice_until;
            if expired {
                s.notice_was_active = false;
            }
            (
                s.in_wardrobe,
                s.cur_tab,
                s.on_body_tab,
                s.focused_idx,
                s.prev_lr,
                s.hold_started_ms,
                s.last_step_ms,
                expired,
                s.wardrobe_opened_ms,
                s.body_tab_entered_ms,
                s.last_stale_check_ms,
            )
        }
        Err(_) => return,
    };
    let last_cat = LAST_CATALOG.load(Ordering::Acquire);
    if is_non_wardrobe_catalog_active(last_cat) {
        if on_tab {
            leave_body_tab("non-wardrobe catalog active");
            on_tab = false;
        }
        if in_wardrobe || IN_WARDROBE.load(Ordering::Acquire) {
            IN_WARDROBE.store(false, Ordering::Release);
            if let Ok(mut s) = SESSION.lock() {
                s.in_wardrobe = false;
                s.tab_bar_visible = false;
                s.wardrobe_gone_checks = 0;
            }
            wardrobe_naked::on_non_wardrobe_catalog();
            in_wardrobe = false;
        }
    }
    wardrobe_naked::tick(now_ms, in_wardrobe, cur_tab, on_tab);
    hair_makeup::tick(now_ms);
    // Self-heal if `SHOP_ROOT` just populated Body Studio rows while `in_wardrobe` had drifted false.
    if !in_wardrobe && !is_non_wardrobe_catalog_active(last_cat) {
        let seen_ms = LAST_BODY_LIST_SEEN_MS.load(Ordering::Acquire);
        if seen_ms != 0
            && now_ms.saturating_sub(seen_ms) <= 500
            && live_shop_root_shows_body_studio(current_script_ctx())
        {
            IN_WARDROBE.store(true, Ordering::Release);
            let bidx = TREE.lock().map(|t| t.body_tab_idx).unwrap_or(u32::MAX);
            if let Ok(mut s) = SESSION.lock() {
                s.in_wardrobe = true;
                s.tab_bar_visible = true;
                s.wardrobe_gone_checks = 0;
                if bidx != u32::MAX {
                    s.cur_tab = bidx;
                }
            }
            enter_body_tab(now_ms);
            in_wardrobe = true;
            on_tab = true;
        }
    }
    if !in_wardrobe {
        cancel_naming_mode(now_ms);
        face_lips::clear_grills_preview_immediate();
        wardrobe_cam::reset_immediate();
        return;
    }
    // If Wardrobe was closed via `B` (Back at top level) instead of `Exit`, detect that
    // `SHOP_ROOT` has been destroyed for ~1s and cleanly reset `in_wardrobe`.
    if !on_tab && now_ms.saturating_sub(wardrobe_opened_ms) >= 1500 {
        let shop_live = resolve_live_shop_root(0).is_some_and(|(_, r, _)| is_valid_ptr(r));
        if shop_live {
            if let Ok(mut s) = SESSION.lock() {
                s.wardrobe_gone_checks = 0;
            }
        } else {
            let gone = SESSION
                .lock()
                .map(|mut s| {
                    s.wardrobe_gone_checks = s.wardrobe_gone_checks.saturating_add(1);
                    if s.wardrobe_gone_checks >= 60 {
                        s.in_wardrobe = false;
                        s.tab_bar_visible = false;
                        s.wardrobe_gone_checks = 0;
                        true
                    } else {
                        false
                    }
                })
                .unwrap_or(false);
            if gone {
                IN_WARDROBE.store(false, Ordering::Release);
                wardrobe_naked::on_wardrobe_exit(now_ms);
                face_lips::clear_grills_preview_immediate();
                wardrobe_cam::reset_immediate();
                return;
            }
        }
    }
    // Auto-sync into Body Studio if the Xbox title's live `SHOP_ROOT` just populated our Body Studio rows
    // (e.g. after returning from a clothing subcategory or switching tabs back into Body Studio).
    // Respect a 450ms cooldown after any tab switch so we never hijack an outgoing tab mid-transition.
    if !on_tab {
        let seen_ms = LAST_BODY_LIST_SEEN_MS.load(Ordering::Acquire);
        let past_switch = SESSION
            .lock()
            .is_ok_and(|s| now_ms.saturating_sub(s.last_tab_switch_ms) >= 450);
        if seen_ms != 0
            && past_switch
            && now_ms.saturating_sub(seen_ms) <= 500
            && live_shop_root_shows_body_studio(current_script_ctx())
        {
            LAST_BODY_LIST_SEEN_MS.store(0, Ordering::Release);
            let bidx = TREE.lock().map(|t| t.body_tab_idx).unwrap_or(u32::MAX);
            if bidx != u32::MAX {
                if let Ok(mut s) = SESSION.lock() {
                    s.cur_tab = bidx;
                }
            }
            enter_body_tab(now_ms);
            on_tab = true;
        }
    }
    let active_slot_for_cam = SESSION
        .lock()
        .map(|s| s.active_slot)
        .unwrap_or_else(|_| active_player_slot());
    if !on_tab {
        face_lips::set_grills_preview(false, &[], now_ms);
        wardrobe_cam::update(ZoomZone::Full, active_slot_for_cam, now_ms);
        return;
    }
    let focused_row = rows_for_slot(active_slot_for_cam).get(focused).copied();
    // Smoothly open the character's mouth via native `FaceEngine` DOFs whenever browsing
    // `Teeth / Grills` so upper & lower grills are clearly visible in the Face closeup!
    if matches!(focused_row, Some(WardrobeRowKind::Groom(GroomCategory::TeethGrills))) {
        let skels: Vec<usize> = wardrobe_naked::target_peds_for_player()
            .into_iter()
            .filter_map(|(ped, _)| rva::entity_skeleton(ped))
            .collect();
        face_lips::set_grills_preview(true, &skels, now_ms);
    } else {
        face_lips::set_grills_preview(false, &[], now_ms);
    }
    // Drive Rockstar's real native `camScriptDirector` zoom camera matching the focused row:
    // - Fingernails / Hand Tattoos -> Hands closeup (`20°` FOV)
    // - Toenails                   -> Feet closeup (`24°` FOV)
    // - Hair / Makeup / Lips / 3D Lip Shape / Brows / Brow Color / Lashes / Facial Hair / Piercings / Grills / Head Tattoos -> Face portrait closeup (`20°` FOV)
    // - Body Tattoos / Body Hair / Body sliders / Presets -> smooth native interp back to the Xbox title's live Wardrobe camera.
    let desired_zoom = match focused_row {
        Some(WardrobeRowKind::Groom(GroomCategory::Fingernails | GroomCategory::TattooHands)) => {
            ZoomZone::Hands
        }
        Some(WardrobeRowKind::Groom(GroomCategory::Toenails)) => ZoomZone::Feet,
        Some(WardrobeRowKind::Groom(
            GroomCategory::SkinTone
            | GroomCategory::TattooLeftArm
            | GroomCategory::TattooRightArm
            | GroomCategory::TattooChest
            | GroomCategory::TattooBack
            | GroomCategory::TattooLeftLeg
            | GroomCategory::TattooRightLeg
            | GroomCategory::ChestHair
            | GroomCategory::LegHair
            | GroomCategory::FullBodyHair,
        )) => ZoomZone::Full,
        Some(
            WardrobeRowKind::FacePresetCycle
            | WardrobeRowKind::SaveNewFacePreset
            | WardrobeRowKind::SaveCurrentFacePreset
            | WardrobeRowKind::RenameFacePreset
            | WardrobeRowKind::DeleteFacePreset
            | WardrobeRowKind::Groom(_)
            | WardrobeRowKind::HeadEthnicity
            | WardrobeRowKind::EyeColor
            | WardrobeRowKind::FacepaintStyle
            | WardrobeRowKind::FacepaintColor
            | WardrobeRowKind::FacepaintFinish
            | WardrobeRowKind::FacepaintOpacity
            | WardrobeRowKind::EyebrowColor
            | WardrobeRowKind::LipPreset
            | WardrobeRowKind::LipFullness
            | WardrobeRowKind::LipUpper
            | WardrobeRowKind::LipLower
            | WardrobeRowKind::LipWidth
            | WardrobeRowKind::LipCorners,
        ) => ZoomZone::Face,
        _ => ZoomZone::Full,
    };
    wardrobe_cam::update(desired_zoom, active_slot_for_cam, now_ms);

    // Inline native Preset Naming mode owns all keyboard & controller input until Save or Cancel.
    if tick_naming_mode(now_ms) {
        return;
    }

    // Ground-truth stale-tab safety: if `SHOP_ROOT`'s `ItemSource` switched away from Body Studio
    // without a tab event we intercepted, cleanly leave Body Studio so clothing tabs stay responsive.
    if now_ms.saturating_sub(body_entered_ms) >= 600
        && now_ms.saturating_sub(last_stale_ms) >= 250
    {
        let cur_ctx = current_script_ctx();
        if cur_ctx != 0 && !has_valid_live_list_for_ctx(cur_ctx) {
            if let Ok(mut s) = SESSION.lock() {
                s.last_stale_check_ms = now_ms;
            }
            if rescan_shop_root_for_rows(cur_ctx, false) == 0 {
                let should_leave = SESSION
                    .lock()
                    .map(|mut s| {
                        s.non_body_checks = s.non_body_checks.saturating_add(1);
                        s.non_body_checks >= 2
                    })
                    .unwrap_or(false);
                if should_leave {
                    leave_body_tab("SHOP_ROOT ItemSource switched away");
                    return;
                }
            } else if let Ok(mut s) = SESSION.lock() {
                s.non_body_checks = 0;
            }
        }
    }

    if notice_expired {
        refresh_all_labels(now_ms);
    }
    let rescan_at = RESCAN_AFTER_MS.load(Ordering::Acquire);
    if rescan_at != 0 && now_ms >= rescan_at {
        RESCAN_AFTER_MS.store(0, Ordering::Release);
        let _ = rescan_shop_root_for_rows(current_script_ctx(), false);
    }
    let (l, r, fine) = poll_slider_lr();
    let cur_lr = u8::from(l) | (u8::from(r) << 1);
    let edge = cur_lr & !prev_lr;
    let active_slot = SESSION
        .lock()
        .map(|s| s.active_slot)
        .unwrap_or_else(|_| active_player_slot());
    let is_discrete = matches!(
        rows_for_slot(active_slot).get(focused),
        Some(
            WardrobeRowKind::PresetCycle
                | WardrobeRowKind::FacePresetCycle
                | WardrobeRowKind::Groom(_)
                | WardrobeRowKind::HeadEthnicity
                | WardrobeRowKind::BodySkinShade
                | WardrobeRowKind::EyeColor
                | WardrobeRowKind::FacepaintStyle
                | WardrobeRowKind::FacepaintColor
                | WardrobeRowKind::FacepaintFinish
                | WardrobeRowKind::EyebrowColor
                | WardrobeRowKind::LipPreset
                | WardrobeRowKind::NormalTier
                | WardrobeRowKind::Uncapped
        )
    );
    let repeat_ms = if is_discrete { 240 } else { 85 };
    let held_past_delay = cur_lr != 0 && now_ms.saturating_sub(hold_started) >= 260;
    let repeat = held_past_delay && now_ms.saturating_sub(last_step) >= repeat_ms;
    if let Ok(mut s) = SESSION.lock() {
        s.prev_lr = cur_lr;
        if edge != 0 {
            s.hold_started_ms = now_ms;
            s.last_step_ms = now_ms;
        } else if cur_lr == 0 {
            s.hold_started_ms = 0;
        } else if repeat {
            s.last_step_ms = now_ms;
        }
    }
    if edge != 0 || repeat {
        let dir = if r { 1.0 } else { -1.0 };
        step_row(focused, dir, fine, now_ms);
    }
    flush_live_shop_redraw();
}

/// Scans the entire `CAT_WARDROBE` subtree to:
/// 1. Find every `ItemRef` matching the active protagonist's currently worn clothing (`worn_items`),
///    plus the authentic 13-byte `meta` of the leaf node containing that worn item (guaranteed
///    gender-valid for the active protagonist!).
/// 2. Sample fallback `ItemRef`s across start, middle, and end of every subcategory up to `fb_cap`.
fn collect_worn_and_fallback_refs(
    node_ptr: usize,
    depth: usize,
    worn_items: &[u32],
    prioritized: &mut Vec<[u8; 0x18]>,
    matched_leaf_meta: &mut Option<[u8; 13]>,
    fb_cap: usize,
    fallback: &mut Vec<[u8; 0x18]>,
) {
    if !is_valid_ptr(node_ptr) || depth > 5 {
        return;
    }
    let node_hash = unsafe { rd::<u32>(node_ptr) }.unwrap_or(0);
    // Never recurse into our own synthetic nodes (`0xBEBE_90xx`) or Mandy & Vicki's (`0xBEBE_3000`).
    if (node_hash & 0xFFFF_F000) == 0xBEBE_9000 || node_hash == 0xBEBE_3000 {
        return;
    }
    let items_ptr = unsafe { rd::<usize>(node_ptr + 0x28) }.unwrap_or(0);
    let num_items = unsafe { rd::<u16>(node_ptr + 0x30) }.unwrap_or(0) as usize;
    if is_valid_ptr(items_ptr) && num_items > 0 {
        // 1. Scan ALL items in this leaf for currently-worn matches (guaranteed owned by active ped!).
        if !worn_items.is_empty() && prioritized.len() < 32 {
            for i in 0..num_items.min(2048) {
                if let Some(raw) = unsafe { rd::<[u8; 0x18]>(items_ptr + i * 0x18) } {
                    let h0 = u32::from_le_bytes([raw[0], raw[1], raw[2], raw[3]]);
                    let h1 = u32::from_le_bytes([raw[4], raw[5], raw[6], raw[7]]);
                    if worn_items.contains(&h0) || worn_items.contains(&h1) {
                        if matched_leaf_meta.is_none() {
                            *matched_leaf_meta = unsafe { rd::<[u8; 13]>(node_ptr + 4) };
                        }
                        if !prioritized.contains(&raw) {
                            prioritized.push(raw);
                            if prioritized.len() >= 32 {
                                break;
                            }
                        }
                    }
                }
            }
        }
        // 2. Sample start, middle, and end into fallback pool.
        if fallback.len() < fb_cap {
            let mut push_idx = |i: usize| {
                if fallback.len() >= fb_cap {
                    return;
                }
                if let Some(raw) = unsafe { rd::<[u8; 0x18]>(items_ptr + i * 0x18) } {
                    if !fallback.contains(&raw) {
                        fallback.push(raw);
                    }
                }
            };
            if num_items <= 12 {
                for i in 0..num_items {
                    push_idx(i);
                }
            } else {
                for i in 0..4 {
                    push_idx(i);
                }
                let mid = num_items / 2;
                for i in mid.saturating_sub(2)..(mid + 2).min(num_items) {
                    push_idx(i);
                }
                for i in num_items.saturating_sub(4)..num_items {
                    push_idx(i);
                }
            }
        }
    }
    let kids_ptr = unsafe { rd::<usize>(node_ptr + 0x18) }.unwrap_or(0);
    let num_kids = unsafe { rd::<u16>(node_ptr + 0x20) }.unwrap_or(0) as usize;
    if is_valid_ptr(kids_ptr) && num_kids > 0 {
        for i in 0..num_kids.min(64) {
            if let Some(child) = unsafe { rd::<usize>(kids_ptr + i * 8) } {
                collect_worn_and_fallback_refs(
                    child,
                    depth + 1,
                    worn_items,
                    prioritized,
                    matched_leaf_meta,
                    fb_cap,
                    fallback,
                );
            }
        }
    }
}

/// Builds a protagonist-guaranteed item pool (`worn_items` first, followed by multi-tab fallback)
/// plus a gender-valid 13-byte `leaf_meta` from the active player's matched worn subcategory.
fn build_pool_and_leaf_meta(
    wardrobe_ptr: usize,
    w_kids: usize,
    w_num: usize,
    fallback_meta: [u8; 13],
) -> (Vec<[u8; 0x18]>, [u8; 13], usize, usize) {
    const MAX_POOL: usize = 512;
    const PER_TAB_BUDGET: usize = 80;
    let worn_items = rva::local_player_ped()
        .map(wardrobe_naked::worn_item_hashes)
        .unwrap_or_default();
    let mut prioritized: Vec<[u8; 0x18]> = Vec::new();
    let mut fallback: Vec<[u8; 0x18]> = Vec::new();
    let mut matched_meta: Option<[u8; 13]> = None;
    let mut outfits_ptr = 0usize;

    for i in 0..w_num.min(64) {
        if let Some(child) = unsafe { rd::<usize>(w_kids + i * 8) } {
            let h = unsafe { rd::<u32>(child) }.unwrap_or(0);
            if h == TXT_TAB_BODY || h == 0xBEBE_3000 || h == NODE_ONE_PIECES {
                continue;
            }
            if h == NODE_OUTFITS {
                outfits_ptr = child;
            } else {
                let tab_cap = (fallback.len() + PER_TAB_BUDGET).min(MAX_POOL);
                collect_worn_and_fallback_refs(
                    child,
                    1,
                    &worn_items,
                    &mut prioritized,
                    &mut matched_meta,
                    tab_cap,
                    &mut fallback,
                );
            }
        }
    }
    if is_valid_ptr(outfits_ptr) {
        let tab_cap = (fallback.len() + PER_TAB_BUDGET).min(MAX_POOL);
        collect_worn_and_fallback_refs(
            outfits_ptr,
            1,
            &worn_items,
            &mut prioritized,
            &mut matched_meta,
            tab_cap,
            &mut fallback,
        );
    }
    if prioritized.is_empty() && fallback.is_empty() {
        collect_worn_and_fallback_refs(
            wardrobe_ptr,
            0,
            &worn_items,
            &mut prioritized,
            &mut matched_meta,
            MAX_POOL,
            &mut fallback,
        );
    }
    let worn_hits = prioritized.len();
    let mut pool = prioritized;
    for r in fallback {
        if pool.len() >= MAX_POOL {
            break;
        }
        if !pool.contains(&r) {
            pool.push(r);
        }
    }
    (pool, matched_meta.unwrap_or(fallback_meta), worn_items.len(), worn_hits)
}

fn find_leaf_meta(node_ptr: usize, depth: usize) -> Option<[u8; 13]> {
    if !is_valid_ptr(node_ptr) || depth > 4 {
        return None;
    }
    if unsafe { rd::<u16>(node_ptr + 0x30) }.unwrap_or(0) > 0 {
        return unsafe { rd::<[u8; 13]>(node_ptr + 4) };
    }
    let kids_ptr = unsafe { rd::<usize>(node_ptr + 0x18) }?;
    let num_kids = unsafe { rd::<u16>(node_ptr + 0x20) }.unwrap_or(0) as usize;
    for i in 0..num_kids.min(32) {
        if let Some(child) = unsafe { rd::<usize>(kids_ptr + i * 8) } {
            if let Some(m) = find_leaf_meta(child, depth + 1) {
                return Some(m);
            }
        }
    }
    None
}

/// Injects or refreshes our native `"Body Studio"` tab (`0xBEBE_6000`) and `OUTFITS -> Naked`
/// (`0xBEBE_60A0`) inside a single Safehouse Wardrobe `CatalogRoot` (`0xD1F7_F979` for Lucia/Mandy/Vicki,
/// `0x5843_69CB` for Jason).
fn inject_or_sync_root(
    b: usize,
    arr: usize,
    count: u16,
    catalog: u32,
    is_male_root: bool,
    cur_slot: CharacterSlot,
    slot_state: &mut RootInjection,
) {
    let row_count = if is_male_root { MALE_ROWS.len() } else { FEMALE_ROWS.len() } as u16;
    let label = if is_male_root { "Jason" } else { "Lucia" };

    if slot_state.injected && is_valid_ptr(slot_state.wardrobe_node) {
        unsafe {
            let wn = &mut *(slot_state.wardrobe_node as *mut CatalogNode);
            // If this root matches the currently active protagonist and previously had 0 worn hits
            // (e.g. Jason's catalog was preloaded while playing Lucia), refresh its item pool now!
            if cur_slot.is_male() == is_male_root
                && slot_state.pool_worn_hits == 0
                && is_valid_ptr(wn.kids as usize)
            {
                let cur_worn_len = rva::local_player_ped()
                    .map(|p| wardrobe_naked::worn_item_hashes(p).len())
                    .unwrap_or(0);
                if cur_worn_len > 0 && cur_worn_len != slot_state.pool_retry_worn_len {
                    let fallback_meta = if is_valid_ptr(slot_state.child_nodes_ptr) {
                        (*(slot_state.child_nodes_ptr as *const CatalogNode)).meta
                    } else {
                        [0u8; 13]
                    };
                    let (pool, _matched_meta, worn_total, worn_hits) = build_pool_and_leaf_meta(
                        slot_state.wardrobe_node,
                        wn.kids as usize,
                        wn.num_kids as usize,
                        fallback_meta,
                    );
                    slot_state.pool_retry_worn_len = worn_total;
                    if !pool.is_empty() && worn_hits > 0 {
                        let pool_len = pool.len() as u16;
                        let pool_leaked: &'static mut [[u8; 0x18]] = Box::leak(pool.into_boxed_slice());
                        let pool_ptr = pool_leaked.as_mut_ptr() as *mut u8;
                        if is_valid_ptr(slot_state.child_nodes_ptr) {
                            let slice = std::slice::from_raw_parts_mut(
                                slot_state.child_nodes_ptr as *mut CatalogNode,
                                slot_state.child_nodes_len,
                            );
                            for cn in slice {
                                cn.items = pool_ptr;
                                cn.num_items = pool_len;
                                cn.cap_items = pool_len;
                            }
                        }
                        if is_valid_ptr(slot_state.naked_node) {
                            let nn = &mut *(slot_state.naked_node as *mut CatalogNode);
                            nn.items = pool_ptr;
                            nn.num_items = pool_len;
                            nn.cap_items = pool_len;
                        }
                        slot_state.pool_worn_hits = worn_hits;
                        tracing::info!(
                            "vi_body: refreshed {label} Wardrobe ({catalog:#010x}) pool (rows={row_count}, pool={pool_len}, worn={worn_hits}/{worn_total}, leaf_meta={fallback_meta:02x?})"
                        );
                    }
                }
            }
            let mut n = wn.num_kids as usize;
            let mut found_idx: Option<usize> = None;
            for i in 0..n.min(64) {
                let cp = *wn.kids.add(i);
                if is_valid_ptr(cp as usize) && (*cp).hash == TXT_TAB_BODY {
                    found_idx = Some(i);
                    break;
                }
            }
            if found_idx.is_none() && is_valid_ptr(slot_state.tab_node) {
                let total_cap = (wn.cap_kids as usize).max(n);
                let mut rebuilt: Vec<*mut CatalogNode> = Vec::with_capacity(total_cap + 1);
                for i in 0..n.min(64) {
                    let cp = *wn.kids.add(i);
                    if is_valid_ptr(cp as usize) && (*cp).hash != TXT_TAB_BODY {
                        rebuilt.push(cp);
                    }
                }
                let body_pos = rebuilt.len();
                rebuilt.push(slot_state.tab_node as *mut CatalogNode);
                for i in n..total_cap.min(64) {
                    let cp = *wn.kids.add(i);
                    if is_valid_ptr(cp as usize) && (*cp).hash != TXT_TAB_BODY {
                        rebuilt.push(cp);
                    }
                }
                let new_cap = rebuilt.len() as u16;
                let leaked: &'static mut [*mut CatalogNode] = Box::leak(rebuilt.into_boxed_slice());
                wn.kids = leaked.as_mut_ptr();
                wn.cap_kids = new_cap;
                wn.num_kids = (body_pos + 1) as u16;
                n = wn.num_kids as usize;
                found_idx = Some(body_pos);
                tracing::info!(
                    "vi_body: restored 'Body Studio' tab visibility at index {body_pos} in {label} Wardrobe ({catalog:#010x})"
                );
            }
            slot_state.raw_total_tabs = n as u32;
            if let Some(i) = found_idx {
                slot_state.raw_body_tab_idx = i as u32;
            }
        }
        return;
    }

    let root = unsafe {
        let f: extern "win64" fn(usize, u32, u32) -> usize = std::mem::transmute(b + RVA_CAT_FIND_ROOT);
        f(arr, u32::from(count), catalog)
    };
    if !is_valid_ptr(root) {
        return;
    }
    let (Some(root_kids), Some(root_num)) = (
        unsafe { rd::<usize>(root + 0x08) },
        unsafe { rd::<u16>(root + 0x10) },
    ) else {
        return;
    };
    let mut wardrobe_ptr = 0usize;
    for i in 0..(root_num as usize).min(64) {
        if let Some(child) = unsafe { rd::<usize>(root_kids + i * 8) } {
            if unsafe { rd::<u32>(child) } == Some(NODE_WARDROBE) {
                wardrobe_ptr = child;
                break;
            }
        }
    }
    if !is_valid_ptr(wardrobe_ptr) {
        return;
    }
    let (Some(w_kids), Some(w_num)) = (
        unsafe { rd::<usize>(wardrobe_ptr + 0x18) },
        unsafe { rd::<u16>(wardrobe_ptr + 0x20) },
    ) else {
        return;
    };
    if !is_valid_ptr(w_kids) || w_num == 0 || w_num > 64 {
        return;
    }

    // Borrow authentic metadata bytes from `Tops` (or first non-One-Pieces tab with children).
    let mut tab_meta = [0u8; 13];
    let mut leaf_meta = [0u8; 13];
    let mut donor_tab = 0usize;
    for i in 0..w_num as usize {
        if let Some(c) = unsafe { rd::<usize>(w_kids + i * 8) } {
            let h = unsafe { rd::<u32>(c) }.unwrap_or(0);
            if h == NODE_TOPS {
                donor_tab = c;
                break;
            }
            if donor_tab == 0 && h != NODE_ONE_PIECES && unsafe { rd::<u16>(c + 0x20) }.unwrap_or(0) > 0 {
                donor_tab = c;
            }
        }
    }
    if is_valid_ptr(donor_tab) {
        tab_meta = unsafe { rd::<[u8; 13]>(donor_tab + 4) }.unwrap_or([0; 13]);
        leaf_meta = find_leaf_meta(donor_tab, 0).unwrap_or(tab_meta);
    }

    let mut outfits_ptr = 0usize;
    for i in 0..w_num as usize {
        if let Some(child) = unsafe { rd::<usize>(w_kids + i * 8) } {
            if unsafe { rd::<u32>(child) } == Some(NODE_OUTFITS) {
                outfits_ptr = child;
                break;
            }
        }
    }
    // Always keep `leaf_meta` from `NODE_TOPS` (`[9a, 4f, ba, 89, ...]`), proven valid for both
    // `Body Studio` and `OUTFITS -> Naked` on Jason and Lucia!
    let (pool, _matched_leaf_meta, worn_total, worn_hits) =
        build_pool_and_leaf_meta(wardrobe_ptr, w_kids, w_num as usize, leaf_meta);
    if pool.is_empty() {
        return;
    }
    let pool_len = pool.len() as u16;
    let pool_leaked: &'static mut [[u8; 0x18]] = Box::leak(pool.into_boxed_slice());
    let pool_ptr = pool_leaked.as_mut_ptr() as *mut u8;

    let mut child_nodes: Vec<CatalogNode> = Vec::with_capacity(row_count as usize);
    for i in 0..(row_count as usize) {
        child_nodes.push(CatalogNode {
            hash: TXT_ROW_BASE_A + i as u32,
            meta: leaf_meta,
            _pad0: [0; 7],
            kids: std::ptr::null_mut(),
            num_kids: 0,
            cap_kids: 0,
            _pad1: 0,
            items: pool_ptr,
            num_items: pool_len,
            cap_items: pool_len,
            _pad2: 0,
        });
    }
    let children_leaked: &'static mut [CatalogNode] = Box::leak(child_nodes.into_boxed_slice());
    let child_nodes_ptr = children_leaked.as_mut_ptr() as usize;
    let child_nodes_len = children_leaked.len();
    let mut child_ptrs: Vec<*mut CatalogNode> = Vec::with_capacity(children_leaked.len());
    for node in children_leaked.iter_mut() {
        child_ptrs.push(node as *mut CatalogNode);
    }
    let child_ptrs_leaked: &'static mut [*mut CatalogNode] = Box::leak(child_ptrs.into_boxed_slice());

    let tab_node: &'static mut CatalogNode = Box::leak(Box::new(CatalogNode {
        hash: TXT_TAB_BODY,
        meta: tab_meta,
        _pad0: [0; 7],
        kids: child_ptrs_leaked.as_mut_ptr(),
        num_kids: row_count,
        cap_kids: row_count,
        _pad1: 0,
        items: std::ptr::null_mut(),
        num_items: 0,
        cap_items: 0,
        _pad2: 0,
    }));
    let tab_node_ptr = (tab_node as *mut CatalogNode) as usize;

    let mut new_kids: Vec<*mut CatalogNode> = Vec::with_capacity(w_num as usize + 1);
    for i in 0..w_num as usize {
        let Some(p) = (unsafe { rd::<usize>(w_kids + i * 8) }) else { return };
        new_kids.push(p as *mut CatalogNode);
    }
    let tab_idx = new_kids.len() as u32;
    new_kids.push(tab_node as *mut CatalogNode);
    let new_kids_leaked: &'static mut [*mut CatalogNode] = Box::leak(new_kids.into_boxed_slice());

    unsafe {
        let wn = &mut *(wardrobe_ptr as *mut CatalogNode);
        wn.kids = new_kids_leaked.as_mut_ptr();
        wn.cap_kids = (w_num + 1) as u16;
        wn.num_kids = w_num + 1;
    }

    // Also inject native `"Naked"` option into `NODE_OUTFITS` (`0x0EBA_FD9B`) as a child leaf node.
    let mut naked_node_ptr = 0usize;
    if is_valid_ptr(outfits_ptr) {
        let o_kids = unsafe { rd::<usize>(outfits_ptr + 0x18) }.unwrap_or(0);
        let o_num = unsafe { rd::<u16>(outfits_ptr + 0x20) }.unwrap_or(0);
        let mut already = false;
        if is_valid_ptr(o_kids) && o_num > 0 {
            for k in 0..(o_num as usize).min(64) {
                if let Some(kc) = unsafe { rd::<usize>(o_kids + k * 8) } {
                    if unsafe { rd::<u32>(kc) } == Some(wardrobe_naked::TXT_OUTFIT_NAKED) {
                        naked_node_ptr = kc;
                        already = true;
                        break;
                    }
                }
            }
        }
        if !already && o_num < 64 {
            let naked_node: &'static mut CatalogNode = Box::leak(Box::new(CatalogNode {
                hash: wardrobe_naked::TXT_OUTFIT_NAKED,
                meta: leaf_meta,
                _pad0: [0; 7],
                kids: std::ptr::null_mut(),
                num_kids: 0,
                cap_kids: 0,
                _pad1: 0,
                items: pool_ptr,
                num_items: pool_len,
                cap_items: pool_len,
                _pad2: 0,
            }));
            naked_node_ptr = (naked_node as *mut CatalogNode) as usize;
            let mut next_okids: Vec<*mut CatalogNode> = Vec::with_capacity(o_num as usize + 1);
            if is_valid_ptr(o_kids) {
                for k in 0..o_num as usize {
                    if let Some(p) = unsafe { rd::<usize>(o_kids + k * 8) } {
                        next_okids.push(p as *mut CatalogNode);
                    }
                }
            }
            next_okids.push(naked_node as *mut CatalogNode);
            let new_count = next_okids.len() as u16;
            let okids_leaked: &'static mut [*mut CatalogNode] = Box::leak(next_okids.into_boxed_slice());
            unsafe {
                let on = &mut *(outfits_ptr as *mut CatalogNode);
                on.kids = okids_leaked.as_mut_ptr();
                on.cap_kids = new_count;
                on.num_kids = new_count;
            }
            tracing::info!(
                "vi_body: injected native 'Naked' option into {label} Wardrobe ({catalog:#010x}) -> OUTFITS (kids {o_num} -> {new_count})"
            );
        }
    }

    slot_state.injected = true;
    slot_state.wardrobe_node = wardrobe_ptr;
    slot_state.tab_node = tab_node_ptr;
    slot_state.naked_node = naked_node_ptr;
    slot_state.child_nodes_ptr = child_nodes_ptr;
    slot_state.child_nodes_len = child_nodes_len;
    slot_state.pool_worn_hits = worn_hits;
    slot_state.pool_retry_worn_len = worn_total;
    slot_state.raw_body_tab_idx = tab_idx;
    slot_state.raw_total_tabs = (w_num + 1) as u32;
    tracing::info!(
        "vi_body: injected native 'Body Studio' tab into {label} Wardrobe ({catalog:#010x}: {row_count} rows, pool={pool_len}, worn={worn_hits}/{worn_total}, tab_meta={tab_meta:02x?}, leaf_meta={leaf_meta:02x?}) at raw tab index {tab_idx}"
    );
}

/// Lazily injects our native `"Body Studio"` tab (`0xBEBE_6000`) and `OUTFITS -> Naked` into BOTH
/// the Xbox title Safehouse Wardrobe `CatalogRoot`s: `0xD1F7_F979` (Lucia/Mandy/Vicki) and `0x5843_69CB` (Jason).
fn ensure_wardrobe_tab_injected() {
    let mut tree = TREE.lock().unwrap_or_else(|e| e.into_inner());
    let b = base();
    if b == 0 {
        return;
    }
    let Some(cat_tree) = (unsafe { rd::<usize>(b + RVA_CATALOG_TREE) }).filter(|&p| is_valid_ptr(p)) else {
        return;
    };
    let (Some(arr), Some(count)) = (
        unsafe { rd::<usize>(cat_tree + 0x10) },
        unsafe { rd::<u16>(cat_tree + 0x18) },
    ) else {
        return;
    };
    if !is_valid_ptr(arr) || count == 0 {
        return;
    }
    let cur_slot = active_player_slot();
    let mut lucia = tree.lucia;
    let mut jason = tree.jason;
    inject_or_sync_root(b, arr, count, CAT_WARDROBE_LUCIA, false, cur_slot, &mut lucia);
    inject_or_sync_root(b, arr, count, CAT_WARDROBE_JASON, true, cur_slot, &mut jason);
    tree.lucia = lucia;
    tree.jason = jason;
    if tree.total_tabs == 0 {
        let active_root = if cur_slot.is_male() { jason } else { lucia };
        if active_root.injected {
            tree.total_tabs = active_root.raw_total_tabs;
            tree.body_tab_idx = active_root.raw_body_tab_idx;
        }
    }
    drop(tree);
    if let Ok(mut s) = SESSION.lock() {
        if !s.on_body_tab {
            s.active_slot = cur_slot;
        }
    }
    refresh_all_labels(0);
}

fn read_path(path_arr: usize) -> (u32, [u32; 3]) {
    if !is_valid_ptr(path_arr) {
        return (0, [0; 3]);
    }
    let count = unsafe { rd::<u32>(path_arr + 0x08) }.unwrap_or(0);
    let stride = unsafe { rd::<u32>(path_arr + 0x10) }.unwrap_or(4) as usize;
    let mut elems = [0u32; 3];
    for (i, slot) in elems.iter_mut().enumerate() {
        if (i as u32) < count {
            *slot = unsafe { rd::<u32>(path_arr + 0x28 + i * stride) }.unwrap_or(0);
        }
    }
    (count, elems)
}

unsafe extern "win64" fn hook_cat_subcats(catalog: u32, path_arr: usize, flags: u32) -> usize {
    let mut resync_tabs = false;
    if catalog != 0 {
        LAST_CATALOG.store(catalog, Ordering::Release);
    }
    if is_wardrobe_catalog(catalog) && state::is_enabled() {
        ensure_wardrobe_tab_injected();
        let (count, elems) = read_path(path_arr);
        let now = crate::now_ms();
        if count == 1 && elems[0] == NODE_WARDROBE {
            resync_tabs = true;
            // Changing hairstyle/hair color/makeup inside Body Studio causes the Xbox title to refresh
            // `NODE_WARDROBE` in the background; do NOT kick the user off the Body Studio tab!
            let already_on_body_tab = IN_WARDROBE.load(Ordering::Acquire)
                && SESSION.lock().is_ok_and(|s| s.on_body_tab);
            if already_on_body_tab {
                RESCAN_AFTER_MS.store(now.saturating_add(220), Ordering::Release);
            } else {
                IN_WARDROBE.store(true, Ordering::Release);
                clear_live_items();
                let cur_slot = active_player_slot();
                if let Ok(mut s) = SESSION.lock() {
                    s.in_wardrobe = true;
                    s.tab_bar_visible = true;
                    s.wardrobe_gone_checks = 0;
                    s.cur_tab = 0;
                    s.active_slot = cur_slot;
                    s.wardrobe_opened_ms = now;
                }
                leave_body_tab("wardrobe opened");
                hair_makeup::on_enter_body_tab(cur_slot);
                refresh_all_labels(now);
                wardrobe_naked::on_wardrobe_preloaded();
            }
        } else if count == 2 && elems[0] == NODE_WARDROBE && elems[1] == TXT_TAB_BODY {
            let shop_live = resolve_live_shop_root(0).is_some_and(|(_, r, _)| is_valid_ptr(r));
            let from_switch = shop_live
                && SESSION.lock().is_ok_and(|s| {
                    now.saturating_sub(s.last_tab_switch_ms) <= 1500
                        || (s.in_wardrobe
                            && s.wardrobe_opened_ms != 0
                            && now.saturating_sub(s.wardrobe_opened_ms) >= 800)
                });
            if from_switch {
                IN_WARDROBE.store(true, Ordering::Release);
                let bidx = TREE.lock().map(|t| t.body_tab_idx).unwrap_or(u32::MAX);
                if let Ok(mut s) = SESSION.lock() {
                    s.in_wardrobe = true;
                    s.tab_bar_visible = true;
                    s.wardrobe_gone_checks = 0;
                    if bidx != u32::MAX {
                        s.cur_tab = bidx;
                    }
                }
                enter_body_tab(now);
            }
        } else if count == 2 && elems[0] == NODE_WARDROBE && elems[1] != TXT_TAB_BODY {
            let bidx = TREE.lock().map(|t| t.body_tab_idx).unwrap_or(u32::MAX);
            // Never kick the user out of `Body Studio` due to the Xbox title pre-fetching an adjacent tab
            // (e.g. `OUTFITS`/`ACCESSORIES`) 9ms after switching onto `Body Studio`!
            let from_switch = SESSION.lock().is_ok_and(|s| {
                s.in_wardrobe
                    && now.saturating_sub(s.last_tab_switch_ms) <= 250
                    && (bidx == u32::MAX || s.cur_tab != bidx)
            });
            if from_switch {
                leave_body_tab("other wardrobe tab queried");
            }
        } else if count >= 3 && elems[0] == NODE_WARDROBE && elems[1] != TXT_TAB_BODY {
            let bidx = TREE.lock().map(|t| t.body_tab_idx).unwrap_or(u32::MAX);
            // Changing hairstyle/makeup inside Body Studio triggers background Wardrobe queries
            // on other categories; only leave Body Studio if the user actually switched tabs!
            let on_other_tab = SESSION
                .lock()
                .is_ok_and(|s| bidx == u32::MAX || s.cur_tab != bidx);
            if on_other_tab {
                leave_body_tab("other wardrobe subcategory queried");
            }
        }
    } else if catalog != 0 {
        // Non-wardrobe shop queried (Barber Shop `0x50D3_744E` / `0xE993_EC0D`, Hair Salon,
        // Clothing Store, Tattoo Parlor): immediately clear all Safehouse Wardrobe / Body Studio
        // state so shared `SHOP_MENU` (`0x4CE0_2008`) events are NEVER intercepted or swallowed!
        let was_in = IN_WARDROBE.swap(false, Ordering::AcqRel);
        let was_on_body = SESSION.lock().is_ok_and(|s| s.on_body_tab);
        if let Ok(mut s) = SESSION.lock() {
            s.in_wardrobe = false;
            s.tab_bar_visible = false;
            s.wardrobe_gone_checks = 0;
            s.cur_tab = 0;
        }
        if was_on_body {
            leave_body_tab("non-wardrobe catalog");
        }
        if let Ok(mut t) = TREE.lock() {
            t.body_tab_idx = u32::MAX;
            t.total_tabs = 0;
        }
        LAST_CATLIST_SIG.store(u64::MAX, Ordering::Release);
        clear_live_items();
        LAST_BODY_LIST_SEEN_MS.store(0, Ordering::Release);
        wardrobe_naked::on_non_wardrobe_catalog();
        if was_in || was_on_body {
            tracing::info!(
                "vi_body: non-wardrobe catalog {catalog:#010x} queried -> cleared Wardrobe Body Studio state (was_in={was_in}, was_on_body={was_on_body})"
            );
        }
    }
    let orig: extern "win64" fn(u32, usize, u32) -> usize =
        unsafe { std::mem::transmute(ORIG_SUBCATS.load(Ordering::Acquire)) };
    let ret = orig(catalog, path_arr, flags);
    if resync_tabs {
        // Re-sync `body_tab_idx` and `total_tabs` AFTER `bbc_mods.dll`'s `wardrobe.rs`
        // runs inside `orig(...)` and appends `"Mandy and Vicki"` on `0xD1F7_F979`.
        ensure_wardrobe_tab_injected();
    }
    ret
}

fn is_select(h: u32) -> bool {
    matches!(h, HK_SELECT_LO | HK_SELECT_KEPT)
}

fn is_exit_only(h: u32) -> bool {
    matches!(h, HK_EXIT_LO | HK_EXIT_KEPT)
}

fn is_back_or_exit(h: u32) -> bool {
    matches!(h, HK_BACK_LO | HK_BACK_KEPT | HK_EXIT_LO | HK_EXIT_KEPT)
}

fn is_adjust(h: u32) -> bool {
    matches!(h, HK_ADJUST_STEPPER_LO | HK_ADJUST_STEPPER_RAW | HK_CYCLE_LO | HK_CYCLE_RAW)
}

fn is_option(h: u32) -> bool {
    matches!(h, HK_OPTION_LO | HK_OPTION_RAW)
}

fn is_extra_option(h: u32) -> bool {
    matches!(h, HK_EXTRA_OPT_LO | HK_EXTRA_OPT_RAW)
}

unsafe extern "win64" fn hook_ui_push_event(mgr: usize, channel: u32, ev_ptr: *const [u32; 6]) {
    if channel == rva::GENERIC_DYNAMIC_LIST_APP_HASH || channel == 0x6ADD_75A1 {
        if let Some(ev) = unsafe { rd::<[u32; 6]>(ev_ptr as usize) } {
            if crate::obody_ui::on_gdl_push_event(ev) {
                return;
            }
        }
    }
    if channel == CHAN_SHOP_MENU && state::is_enabled() {
        if NAMING_ACTIVE.load(Ordering::Acquire) {
            return; // Swallow ALL Wardrobe events while typing a custom preset name!
        }
        if let Some(ev) = unsafe { rd::<[u32; 6]>(ev_ptr as usize) } {
            let now = crate::now_ms();
            if (ev[0] == EV_ITEM_SELECTED && is_exit_only(ev[2]))
                || (matches!(ev[0], EV_SCREEN_HOTKEY | EV_HOTKEY_ACTION)
                    && (is_exit_only(ev[1]) || is_exit_only(ev[2])))
            {
                IN_WARDROBE.store(false, Ordering::Release);
                if let Ok(mut s) = SESSION.lock() {
                    s.in_wardrobe = false;
                }
                wardrobe_naked::on_wardrobe_exit(now);
            }
            let last_cat = LAST_CATALOG.load(Ordering::Acquire);
            let non_wardrobe_cat = is_non_wardrobe_catalog_active(last_cat);
            let (body_tab_idx, total_tabs) = TREE
                .lock()
                .map(|t| (t.body_tab_idx, t.total_tabs))
                .unwrap_or((u32::MAX, 0));

            // Tab selection via tab bar click or focus
            if matches!(ev[0], EV_ITEM_SELECTED | EV_ITEM_FOCUSED) && ev[2] == TAB_GROUP_ID {
                let in_w = !non_wardrobe_cat
                    && IN_WARDROBE.load(Ordering::Acquire)
                    && SESSION.lock().is_ok_and(|s| s.in_wardrobe);
                if in_w {
                    if let Ok(mut s) = SESSION.lock() {
                        s.tab_bar_visible = true;
                        s.wardrobe_gone_checks = 0;
                        s.cur_tab = ev[1];
                        s.last_tab_switch_ms = now;
                    }
                    wardrobe_naked::on_tab_changed(ev[1], now);
                    if body_tab_idx != u32::MAX && ev[1] == body_tab_idx {
                        enter_body_tab(now);
                    } else {
                        leave_body_tab("switched tab");
                    }
                }
            } else if matches!(ev[0], EV_TAB_NEXT | EV_TAB_PREV) {
                let (next_tab, tab_bar_vis) = {
                    let mut s = SESSION.lock().unwrap_or_else(|e| e.into_inner());
                    // Only advance the top-level Wardrobe tab when the tab bar is actually
                    // visible AND we are in the Safehouse Wardrobe (never Barber Shop/Salon)!
                    if !non_wardrobe_cat
                        && IN_WARDROBE.load(Ordering::Acquire)
                        && s.in_wardrobe
                        && s.tab_bar_visible
                        && total_tabs > 1
                    {
                        s.last_tab_switch_ms = now;
                        let next = if ev[0] == EV_TAB_NEXT {
                            (s.cur_tab + 1) % total_tabs
                        } else {
                            (s.cur_tab + total_tabs - 1) % total_tabs
                        };
                        s.cur_tab = next;
                        (next, true)
                    } else {
                        (u32::MAX, s.tab_bar_visible)
                    }
                };
                if tab_bar_vis && !non_wardrobe_cat {
                    if next_tab != u32::MAX {
                        wardrobe_naked::on_tab_changed(next_tab, now);
                    }
                    if body_tab_idx != u32::MAX && next_tab == body_tab_idx {
                        enter_body_tab(now);
                    } else {
                        leave_body_tab("RB/LB tab switch");
                    }
                }
            } else {
                let mut on_body = SESSION.lock().is_ok_and(|s| s.on_body_tab);
                if on_body && (non_wardrobe_cat || !IN_WARDROBE.load(Ordering::Acquire)) {
                    leave_body_tab("non-wardrobe catalog on event");
                    on_body = false;
                }
                if !on_body
                    && !non_wardrobe_cat
                    && SESSION.lock().is_ok_and(|s| {
                        now.saturating_sub(s.last_tab_switch_ms) >= 450
                            && now.saturating_sub(s.wardrobe_opened_ms) >= 450
                    })
                    && matches!(
                        ev[0],
                        EV_ITEM_FOCUSED | EV_ITEM_SELECTED | EV_SCREEN_HOTKEY | EV_HOTKEY_ACTION
                    )
                    && !(ev[0] == EV_ITEM_SELECTED && is_back_or_exit(ev[2]))
                    && !(matches!(ev[0], EV_SCREEN_HOTKEY | EV_HOTKEY_ACTION)
                        && (is_back_or_exit(ev[1]) || is_back_or_exit(ev[2])))
                    && live_shop_root_shows_body_studio(current_script_ctx())
                {
                    tracing::info!(
                        "vi_body [auto-resync]: live SHOP_ROOT ItemSource is Body Studio on ev={:#x} -> locking Body Studio tab",
                        ev[0]
                    );
                    IN_WARDROBE.store(true, Ordering::Release);
                    if let Ok(mut s) = SESSION.lock() {
                        s.in_wardrobe = true;
                        s.tab_bar_visible = true;
                        s.wardrobe_gone_checks = 0;
                        if body_tab_idx != u32::MAX {
                            s.cur_tab = body_tab_idx;
                        }
                    }
                    enter_body_tab(now);
                    on_body = true;
                }
                if on_body {
                    // Authoritative safety check before swallowing ANY Select / Adjust / Option
                    // action: if `SHOP_ROOT` is live and NOT displaying Body Studio rows, never
                    // swallow the input or run `select_row` (protects Barber Shop & native tabs!).
                    let is_swallow_action = (ev[0] == EV_ITEM_SELECTED && !is_back_or_exit(ev[2]))
                        || (matches!(ev[0], EV_SCREEN_HOTKEY | EV_HOTKEY_ACTION)
                            && (is_select(ev[1])
                                || is_select(ev[2])
                                || is_adjust(ev[1])
                                || is_adjust(ev[2])
                                || is_option(ev[1])
                                || is_option(ev[2])
                                || is_extra_option(ev[1])
                                || is_extra_option(ev[2])));
                    if is_swallow_action {
                        let entered_ms = SESSION.lock().map(|s| s.body_tab_entered_ms).unwrap_or(0);
                        let ctx = current_script_ctx();
                        let shop_live = resolve_live_shop_root(ctx)
                            .is_some_and(|(_, r, _)| (0x1_0000_0000..0x7FFF_FFFF_FFFF).contains(&r));
                        if shop_live
                            && now.saturating_sub(entered_ms) >= 250
                            && !live_shop_root_shows_body_studio(ctx)
                        {
                            tracing::info!(
                                "vi_body: passing through SHOP_MENU ev={:#x} (ItemSource is not Body Studio)",
                                ev[0]
                            );
                            leave_body_tab("non-body ItemSource on action");
                            on_body = false;
                        }
                    }
                }
                if on_body {
                    match ev[0] {
                        EV_ITEM_FOCUSED if ev[2] != TAB_GROUP_ID => {
                            let idx = ev[1] as usize;
                            let rows = SESSION
                                .lock()
                                .map(|s| rows_for_slot(s.active_slot))
                                .unwrap_or(FEMALE_ROWS);
                            if idx < rows.len() {
                                let mut cleared_delete = false;
                                let mut changed = false;
                                if let Ok(mut s) = SESSION.lock() {
                                    if s.focused_idx != idx {
                                        s.focused_idx = idx;
                                        changed = true;
                                    }
                                    if !matches!(rows[idx], WardrobeRowKind::DeleteCustomPreset)
                                        && s.pending_delete_slug.is_some()
                                    {
                                        s.pending_delete_slug = None;
                                        cleared_delete = true;
                                    }
                                    if !matches!(rows[idx], WardrobeRowKind::DeleteFacePreset)
                                        && s.pending_delete_face_slug.is_some()
                                    {
                                        s.pending_delete_face_slug = None;
                                        cleared_delete = true;
                                    }
                                }
                                if changed
                                    && LOG_INTERACT_BUDGET
                                        .try_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_sub(1))
                                        .is_ok()
                                {
                                    tracing::info!("vi_body [focus]: idx={idx} row={:?}", rows[idx]);
                                }
                                if cleared_delete {
                                    refresh_all_labels(now);
                                }
                            }
                        }
                        EV_ITEM_SELECTED if is_back_or_exit(ev[2]) => {
                            leave_body_tab("exit/back");
                            wardrobe_naked::on_outfits_back_or_exit(is_exit_only(ev[2]), now);
                        }
                        EV_ITEM_SELECTED => {
                            let idx = {
                                let s = SESSION.lock();
                                let (active_len, cur_focus) = s
                                    .map(|st| (rows_for_slot(st.active_slot).len(), st.focused_idx))
                                    .unwrap_or((FEMALE_ROWS.len(), 0));
                                let i = ev[1] as usize;
                                if i < active_len { i } else { cur_focus }
                            };
                            select_row(idx, now);
                            return; // Swallow so we stay inside our Body Studio tab!
                        }
                        EV_SCREEN_HOTKEY | EV_HOTKEY_ACTION if is_select(ev[1]) || is_select(ev[2]) => {
                            let idx = SESSION.lock().map(|s| s.focused_idx).unwrap_or(0);
                            select_row(idx, now);
                            return;
                        }
                        EV_SCREEN_HOTKEY | EV_HOTKEY_ACTION if is_adjust(ev[1]) || is_adjust(ev[2]) => {
                            let (idx, allow) = SESSION
                                .lock()
                                .map(|mut s| {
                                    if now.saturating_sub(s.last_step_ms) < 50 {
                                        (s.focused_idx, false)
                                    } else {
                                        s.last_step_ms = now;
                                        (s.focused_idx, true)
                                    }
                                })
                                .unwrap_or((0, true));
                            if allow {
                                let dir = if (ev[3] as i32) < 0 { -1.0 } else { 1.0 };
                                step_row(idx, dir, false, now);
                            }
                            return;
                        }
                        EV_SCREEN_HOTKEY | EV_HOTKEY_ACTION if is_option(ev[1]) || is_option(ev[2]) => {
                            // Quick Save (`X` / Option button): saves whichever side (Face / Body)
                            // is focused or modified, without clobbering the other!
                            let (focused_is_face, mod_body, mod_face) = SESSION
                                .lock()
                                .map(|s| {
                                    let r = rows_for_slot(s.active_slot).get(s.focused_idx).copied();
                                    let is_f = r.is_some_and(|row| {
                                        is_face_row(row)
                                            || matches!(
                                                row,
                                                WardrobeRowKind::Groom(
                                                    c
                                                ) if !matches!(
                                                    c,
                                                    GroomCategory::TattooLeftArm
                                                        | GroomCategory::TattooRightArm
                                                        | GroomCategory::TattooHands
                                                        | GroomCategory::TattooChest
                                                        | GroomCategory::TattooBack
                                                        | GroomCategory::TattooLeftLeg
                                                        | GroomCategory::TattooRightLeg
                                                        | GroomCategory::ChestHair
                                                        | GroomCategory::LegHair
                                                        | GroomCategory::FullBodyHair
                                                )
                                            )
                                    });
                                    (is_f, s.modified_sliders, s.modified_face_sliders)
                                })
                                .unwrap_or((false, false, false));
                            if focused_is_face || (mod_face && !mod_body) {
                                commit_current_face_draft(now, true);
                                if mod_body {
                                    commit_current_draft(now, false);
                                }
                            } else {
                                commit_current_draft(now, true);
                                if mod_face {
                                    commit_current_face_draft(now, false);
                                }
                            }
                            refresh_all_labels(now);
                            return;
                        }
                        EV_SCREEN_HOTKEY | EV_HOTKEY_ACTION if is_extra_option(ev[1]) || is_extra_option(ev[2]) => {
                            let idx = SESSION.lock().map(|s| s.focused_idx).unwrap_or(0);
                            reset_single_row(idx, now);
                            return;
                        }
                        EV_SCREEN_HOTKEY | EV_HOTKEY_ACTION if is_back_or_exit(ev[1]) || is_back_or_exit(ev[2]) => {
                            leave_body_tab("back/exit hotkey");
                            wardrobe_naked::on_outfits_back_or_exit(
                                is_exit_only(ev[1]) || is_exit_only(ev[2]),
                                now,
                            );
                        }
                        _ => {}
                    }
                } else if !non_wardrobe_cat
                    && IN_WARDROBE.load(Ordering::Acquire)
                    && SESSION.lock().is_ok_and(|s| s.in_wardrobe)
                {
                    let cur_tab = SESSION.lock().map(|s| s.cur_tab).unwrap_or(u32::MAX);
                    if cur_tab == 0 {
                        match ev[0] {
                            EV_ITEM_FOCUSED if ev[2] != TAB_GROUP_ID => {
                                wardrobe_naked::on_outfits_focus(ev[1] as usize, now);
                            }
                            EV_ITEM_SELECTED if is_back_or_exit(ev[2]) => {
                                wardrobe_naked::on_outfits_back_or_exit(is_exit_only(ev[2]), now);
                            }
                            EV_ITEM_SELECTED if ev[2] != TAB_GROUP_ID => {
                                if wardrobe_naked::on_outfits_select(Some(ev[1] as usize), now) {
                                    return; // Swallow Select on our native Naked row!
                                }
                            }
                            EV_SCREEN_HOTKEY | EV_HOTKEY_ACTION if is_select(ev[1]) || is_select(ev[2]) => {
                                if wardrobe_naked::on_outfits_select(None, now) {
                                    return; // Swallow Select on our native Naked row!
                                }
                            }
                            EV_SCREEN_HOTKEY | EV_HOTKEY_ACTION if is_back_or_exit(ev[1]) || is_back_or_exit(ev[2]) => {
                                wardrobe_naked::on_outfits_back_or_exit(
                                    is_exit_only(ev[1]) || is_exit_only(ev[2]),
                                    now,
                                );
                            }
                            _ => {}
                        }
                    } else {
                        match ev[0] {
                            EV_ITEM_SELECTED if ev[2] != TAB_GROUP_ID && !is_back_or_exit(ev[2]) => {
                                wardrobe_naked::on_other_clothing_selected();
                            }
                            EV_SCREEN_HOTKEY | EV_HOTKEY_ACTION if is_select(ev[1]) || is_select(ev[2]) => {
                                wardrobe_naked::on_other_clothing_selected();
                            }
                            _ => {}
                        }
                    }
                }
            }
        }
    }
    let orig: extern "win64" fn(usize, u32, *const [u32; 6]) =
        unsafe { std::mem::transmute(ORIG_PUSH_EVENT.load(Ordering::Acquire)) };
    orig(mgr, channel, ev_ptr);
}

pub fn install(base_addr: usize) {
    set_local_label(TXT_TAB_BODY, "Body Studio");
    wardrobe_naked::init_labels();
    refresh_all_labels(0);

    match unsafe {
        detour::detour_or_chain(
            base_addr + rva::RVA_TEXT_LOOKUP,
            rva::ENTRY_TEXT_LOOKUP,
            &[],
            hook_text_lookup as *const () as usize,
            &ORIG_TEXT_LOOKUP,
        )
    } {
        Ok(mode) => tracing::info!("vi_body: dedicated CTheText lookup hook placed ({mode})"),
        Err(e) => tracing::warn!("vi_body: CTheText lookup hook failed: {e}"),
    }

    let check_entry_or_hooked = |rva: usize, expected: &[u8]| -> bool {
        let bytes = unsafe { std::slice::from_raw_parts((base_addr + rva) as *const u8, expected.len()) };
        bytes == expected
            || bytes[0] == 0xE9
            || (bytes.len() >= 6 && bytes[0..6] == [0xFF, 0x25, 0, 0, 0, 0])
    };
    HAVE_REFRESH_FIELD.store(check_entry_or_hooked(RVA_UI_REFRESH_FIELD, UI_REFRESH_ENTRY), Ordering::Release);
    HAVE_REFRESH_OBJECT.store(check_entry_or_hooked(RVA_UI_REFRESH_OBJECT, UI_REFRESH_ENTRY), Ordering::Release);
    HAVE_LIST_CHANGED.store(check_entry_or_hooked(RVA_UI_LIST_CHANGED, UI_LIST_CHANGED_ENTRY), Ordering::Release);
    HAVE_NATIVES_UNLOCK.store(check_entry_or_hooked(RVA_NATIVES_UNLOCK_FN, NATIVES_UNLOCK_ENTRY), Ordering::Release);
    tracing::info!(
        "vi_body: Wardrobe live-redraw primitives (field={}, obj={}, list={}, unlock={})",
        HAVE_REFRESH_FIELD.load(Ordering::Relaxed),
        HAVE_REFRESH_OBJECT.load(Ordering::Relaxed),
        HAVE_LIST_CHANGED.load(Ordering::Relaxed),
        HAVE_NATIVES_UNLOCK.load(Ordering::Relaxed),
    );

    match unsafe {
        detour::detour_or_chain(
            base_addr + RVA_UI_EVENT,
            UI_EVENT_ENTRY,
            &[],
            vi_body_ui_event_stub as *const () as usize,
            &VI_BODY_ORIG_UI_EVENT,
        )
    } {
        Ok(mode) => tracing::info!("vi_body: Wardrobe UI_EVENT hook placed ({mode})"),
        Err(e) => tracing::warn!("vi_body: Wardrobe UI_EVENT hook failed: {e}"),
    }

    match unsafe {
        detour::detour_or_chain(
            base_addr + RVA_UI_REPLY,
            UI_REPLY_ENTRY,
            &[],
            vi_body_ui_reply_stub as *const () as usize,
            &VI_BODY_ORIG_UI_REPLY,
        )
    } {
        Ok(mode) => tracing::info!("vi_body: Wardrobe UI_REPLY hook placed ({mode})"),
        Err(e) => tracing::warn!("vi_body: Wardrobe UI_REPLY hook failed: {e}"),
    }

    for (name, rva, entry, stub, orig) in [
        ("UI_LIST_CHANGED", RVA_UI_LIST_CHANGED, UI_LIST_CHANGED_ENTRY, vi_body_list_changed_stub as *const () as usize, &VI_BODY_ORIG_LIST_CHANGED),
        ("UI_LIST_ADD", RVA_UI_LIST_ADD, UI_LIST_OP_ENTRY, vi_body_list_add_stub as *const () as usize, &VI_BODY_ORIG_LIST_ADD),
        ("UI_LIST_REFRESH", RVA_UI_LIST_REFRESH, UI_LIST_OP_ENTRY, vi_body_list_refresh_stub as *const () as usize, &VI_BODY_ORIG_LIST_REFRESH),
    ] {
        match unsafe { detour::detour_or_chain(base_addr + rva, entry, &[], stub, orig) } {
            Ok(mode) => tracing::info!("vi_body: Wardrobe {name} hook placed ({mode})"),
            Err(e) => tracing::warn!("vi_body: Wardrobe {name} hook failed: {e}"),
        }
    }

    match unsafe {
        detour::detour_or_chain(
            base_addr + RVA_CAT_SUBCATS,
            SUBCATS_ENTRY,
            &[],
            hook_cat_subcats as *const () as usize,
            &ORIG_SUBCATS,
        )
    } {
        Ok(mode) => tracing::info!("vi_body: Wardrobe GET_CATALOG_SUBCATEGORIES hook placed ({mode})"),
        Err(e) => tracing::warn!("vi_body: Wardrobe SUBCATS hook failed: {e}"),
    }

    match unsafe {
        detour::detour_or_chain(
            base_addr + RVA_UI_PUSH_EVENT,
            PUSH_EVENT_ENTRY,
            &[],
            hook_ui_push_event as *const () as usize,
            &ORIG_PUSH_EVENT,
        )
    } {
        Ok(mode) => tracing::info!("vi_body: Wardrobe UI_PUSH_EVENT hook placed ({mode})"),
        Err(e) => tracing::warn!("vi_body: Wardrobe UI_PUSH_EVENT hook failed: {e}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn male_and_female_wardrobe_rows_are_strictly_gender_separated() {
        assert_eq!(rows_for_slot(CharacterSlot::Jason).len(), MALE_ROWS.len());
        assert_eq!(rows_for_slot(CharacterSlot::Lucia).len(), FEMALE_ROWS.len());
        assert!(FEMALE_ROWS.len() <= MAX_ROWS && MALE_ROWS.len() <= MAX_ROWS);

        // Female rows must NEVER include Jason's male anatomy or facial-hair sliders, and every morph must be female-valid.
        for &row in FEMALE_ROWS {
            assert!(
                !matches!(
                    row,
                    WardrobeRowKind::PenisLength
                        | WardrobeRowKind::PenisGirth
                        | WardrobeRowKind::PenisHead
                        | WardrobeRowKind::ScrotumSize
                        | WardrobeRowKind::Groom(GroomCategory::FacialHair)
                        | WardrobeRowKind::Groom(GroomCategory::FacialHairColor)
                        | WardrobeRowKind::Groom(GroomCategory::ChestHair)
                        | WardrobeRowKind::Groom(GroomCategory::LegHair)
                        | WardrobeRowKind::Groom(GroomCategory::FullBodyHair)
                ),
                "female rows should not include male anatomy/facial-hair row {row:?}"
            );
            if let WardrobeRowKind::Morph(id, _) = row {
                let ch = body_core::find_morph_channel(id).expect("valid morph channel");
                assert!(ch.female, "female morph {id} must support female rig");
                assert_ne!(
                    id, "gcmusclebiceps",
                    "gcmusclebiceps moves 0 bones in LOD0_Body_Shapes_Female; use gcmuscleupperarm instead"
                );
            }
        }
        for req in [
            "gcmuscleupperarm",
            "gcmuscleback",
            "gcmuscleforearm",
            "gcmuscleneck",
            "gcmuscleshoulder",
            "gcweightshoulder",
            "gcmusclemuffin",
        ] {
            assert!(
                FEMALE_ROWS.iter().any(|r| matches!(r, WardrobeRowKind::Morph(id, _) if *id == req)),
                "female wardrobe must expose active buff channel {req}"
            );
        }

        // Male rows must NEVER include female breast/makeup sliders, MUST include Jason anatomy, and every morph must be male-valid.
        let mut male_anatomy_count = 0usize;
        for &row in MALE_ROWS {
            assert!(
                !matches!(
                    row,
                    WardrobeRowKind::BreastBone
                        | WardrobeRowKind::Groom(GroomCategory::MakeupPreset)
                        | WardrobeRowKind::Groom(GroomCategory::Eyeshadow)
                        | WardrobeRowKind::Groom(GroomCategory::Eyeliner)
                        | WardrobeRowKind::Groom(GroomCategory::FaceMakeup)
                        | WardrobeRowKind::Groom(GroomCategory::Blush)
                        | WardrobeRowKind::Groom(GroomCategory::LipGloss)
                        | WardrobeRowKind::Groom(GroomCategory::LipLiner)
                        | WardrobeRowKind::Groom(GroomCategory::EyelashColor)
                        | WardrobeRowKind::Groom(GroomCategory::PiercingsUpperEarL)
                ),
                "male rows should not include female BreastBone or female Makeup row {row:?}"
            );
            if matches!(
                row,
                WardrobeRowKind::PenisLength
                    | WardrobeRowKind::PenisGirth
                    | WardrobeRowKind::PenisHead
                    | WardrobeRowKind::ScrotumSize
            ) {
                male_anatomy_count += 1;
            }
            if let WardrobeRowKind::Morph(id, _) = row {
                let ch = body_core::find_morph_channel(id).expect("valid morph channel");
                assert!(ch.male, "male morph {id} must support male rig");
            }
        }
        assert_eq!(male_anatomy_count, 4, "Jason rows must include all 4 male anatomy sliders");

        // Both genders must include RenamePreset, Face Preset rows, Facepaint, native EyebrowColor, and all 6 3D Lip Shape rows.
        for (name, rows) in [("female", FEMALE_ROWS), ("male", MALE_ROWS)] {
            assert!(rows.iter().any(|r| matches!(r, WardrobeRowKind::RenamePreset)), "{name} missing RenamePreset");
            assert!(rows.iter().any(|r| matches!(r, WardrobeRowKind::FacePresetCycle)), "{name} missing FacePresetCycle");
            assert!(rows.iter().any(|r| matches!(r, WardrobeRowKind::SaveNewFacePreset)), "{name} missing SaveNewFacePreset");
            assert!(rows.iter().any(|r| matches!(r, WardrobeRowKind::SaveCurrentFacePreset)), "{name} missing SaveCurrentFacePreset");
            assert!(rows.iter().any(|r| matches!(r, WardrobeRowKind::RenameFacePreset)), "{name} missing RenameFacePreset");
            assert!(rows.iter().any(|r| matches!(r, WardrobeRowKind::DeleteFacePreset)), "{name} missing DeleteFacePreset");
            assert!(rows.iter().any(|r| matches!(r, WardrobeRowKind::HeadEthnicity)), "{name} missing HeadEthnicity");
            assert!(rows.iter().any(|r| matches!(r, WardrobeRowKind::BodySkinShade)), "{name} missing BodySkinShade");
            assert!(rows.iter().any(|r| matches!(r, WardrobeRowKind::Groom(GroomCategory::SkinTone))), "{name} missing SkinTone");
            assert!(rows.iter().any(|r| matches!(r, WardrobeRowKind::EyeColor)), "{name} missing EyeColor");
            assert!(rows.iter().any(|r| matches!(r, WardrobeRowKind::FacepaintStyle)), "{name} missing FacepaintStyle");
            assert!(rows.iter().any(|r| matches!(r, WardrobeRowKind::FacepaintColor)), "{name} missing FacepaintColor");
            assert!(rows.iter().any(|r| matches!(r, WardrobeRowKind::FacepaintFinish)), "{name} missing FacepaintFinish");
            assert!(rows.iter().any(|r| matches!(r, WardrobeRowKind::FacepaintOpacity)), "{name} missing FacepaintOpacity");
            assert!(rows.iter().any(|r| matches!(r, WardrobeRowKind::EyebrowColor)), "{name} missing EyebrowColor");
            assert!(rows.iter().any(|r| matches!(r, WardrobeRowKind::LipPreset)), "{name} missing LipPreset");
            assert!(rows.iter().any(|r| matches!(r, WardrobeRowKind::LipFullness)), "{name} missing LipFullness");
            assert!(rows.iter().any(|r| matches!(r, WardrobeRowKind::LipUpper)), "{name} missing LipUpper");
            assert!(rows.iter().any(|r| matches!(r, WardrobeRowKind::LipLower)), "{name} missing LipLower");
            assert!(rows.iter().any(|r| matches!(r, WardrobeRowKind::LipWidth)), "{name} missing LipWidth");
            assert!(rows.iter().any(|r| matches!(r, WardrobeRowKind::LipCorners)), "{name} missing LipCorners");
            assert!(rows.iter().any(|r| matches!(r, WardrobeRowKind::Groom(GroomCategory::Earrings))), "{name} missing Earrings");
            assert!(rows.iter().any(|r| matches!(r, WardrobeRowKind::Groom(GroomCategory::PiercingsNose))), "{name} missing PiercingsNose");
            assert!(rows.iter().any(|r| matches!(r, WardrobeRowKind::Groom(GroomCategory::PiercingsLip))), "{name} missing PiercingsLip");
            assert!(rows.iter().any(|r| matches!(r, WardrobeRowKind::Groom(GroomCategory::PiercingsBrowL))), "{name} missing PiercingsBrowL");
            assert!(rows.iter().any(|r| matches!(r, WardrobeRowKind::Groom(GroomCategory::PiercingsBrowR))), "{name} missing PiercingsBrowR");
            assert!(rows.iter().any(|r| matches!(r, WardrobeRowKind::Groom(GroomCategory::TeethGrills))), "{name} missing TeethGrills");
            assert!(rows.iter().any(|r| matches!(r, WardrobeRowKind::Groom(GroomCategory::TattooHead))), "{name} missing TattooHead");
            assert!(rows.iter().any(|r| matches!(r, WardrobeRowKind::Groom(GroomCategory::TattooLeftArm))), "{name} missing TattooLeftArm");
            assert!(rows.iter().any(|r| matches!(r, WardrobeRowKind::Groom(GroomCategory::TattooRightArm))), "{name} missing TattooRightArm");
            assert!(rows.iter().any(|r| matches!(r, WardrobeRowKind::Groom(GroomCategory::TattooHands))), "{name} missing TattooHands");
            assert!(rows.iter().any(|r| matches!(r, WardrobeRowKind::Groom(GroomCategory::TattooChest))), "{name} missing TattooChest");
            assert!(rows.iter().any(|r| matches!(r, WardrobeRowKind::Groom(GroomCategory::TattooBack))), "{name} missing TattooBack");
            assert!(rows.iter().any(|r| matches!(r, WardrobeRowKind::Groom(GroomCategory::TattooLeftLeg))), "{name} missing TattooLeftLeg");
            assert!(rows.iter().any(|r| matches!(r, WardrobeRowKind::Groom(GroomCategory::TattooRightLeg))), "{name} missing TattooRightLeg");
            assert!(
                !rows.iter().any(|r| matches!(r, WardrobeRowKind::Groom(GroomCategory::EyebrowColor))),
                "{name} should use native ResolveStrandHair EyebrowColor instead of Groom(EyebrowColor)"
            );
        }
    }

    #[test]
    fn visible_body_tab_index_matches_jason_and_lucia_layouts() {
        // Jason (6 visible tabs, 0 trailing tabs after Body Studio): index 5
        assert_eq!(compute_visible_body_tab_idx(6, 0), 5);
        // Lucia with Mandy & Vicki visible (8 visible tabs, 1 trailing tab): index 6
        assert_eq!(compute_visible_body_tab_idx(8, 1), 6);
        // Lucia with Mandy & Vicki hidden (7 visible tabs, 0 trailing tabs): index 6
        assert_eq!(compute_visible_body_tab_idx(7, 0), 6);
        // Lucia if One Pieces hidden + Mandy & Vicki visible (7 visible tabs, 1 trailing): index 5
        assert_eq!(compute_visible_body_tab_idx(7, 1), 5);
    }

    #[test]
    fn non_wardrobe_catalogs_are_strictly_excluded() {
        // Uninitialized (0) and both Safehouse Wardrobe roots are allowed.
        assert!(!is_non_wardrobe_catalog_active(0));
        assert!(!is_non_wardrobe_catalog_active(CAT_WARDROBE_LUCIA));
        assert!(!is_non_wardrobe_catalog_active(CAT_WARDROBE_JASON));
        // Barber Shop (full male `0x50D3_744E` & mirror `0xE993_EC0D`), Female Salons,
        // Nail Salon, Clothing Stores, and Tattoo Parlors must ALL be classified non-wardrobe.
        for cat in [
            0x50D3_744Eu32, // Barber Shop (Jason)
            0xE993_EC0D,    // Mirror / Small Barber (Jason)
            0x1546_FB62,    // Hair Salon (Lucia)
            0xF524_4559,    // Mirror / Small Salon (Lucia)
            0x817A_7937,    // Nail Salon / Clothing Shop
            0x39C5_D33F,    // Clothing Shop (Jason)
            0x9D28_EA9C,    // Clothing Shop (Lucia)
            0x5552_F91C,    // Tattoo Parlor (Jason)
        ] {
            assert!(
                is_non_wardrobe_catalog_active(cat),
                "catalog {cat:#010x} must be treated as non-wardrobe"
            );
        }
    }
}
