//! native in-game Body Shape Expression (`0x833288fb`) + Rig (`0x2deefadd`) + `0x31266ed5`
//! Normal/Cavity Map Engine.
//!
//! Verified on the Xbox title Xbox Series X build 1.0.2.1:
//! - `RVA_APPLY_BODYSHAPE = 0x0118_2D30`: post-hooked so custom morphs persist across every spawn,
//!   outfit/wardrobe/undress change, cutscene rebuild, and VISF scene.
//! - `RVA_SET_EXPR_FLOAT  = 0x04F8_2240`: `(expr_comp + 0xA8, (0x833288fb << 32) | expr_hash, f32, 2)`.
//! - `RVA_SET_RIG_FLOAT   = 0x04F9_5310`: `(rig_comp, rig_hash, f32)`.
//! - `RVA_LOOKUP_FLEX31266 = 0x03E4_95E0`: swaps body normal/cavity maps cleanly between
//!   Smooth, Athletic, Shredded Six-Pack Abs, and Heavy on Mandy, Vicky, Lucia, and Jason.

use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};

use body_core::{BodyPreset, CharacterSlot, NATIVE_MORPH_CHANNELS, NormalTier};

use crate::detour;
use crate::rva::{
    self, ENTRY_APPLY_BODYSHAPE, ENTRY_LOOKUP_FLEX31266, JASON_BODYLOWERS, JASON_BODYUPPERS,
    LUCIA_BODYLOWERS, LUCIA_BODYUPPERS, MANDY_BODYLOWERS, MANDY_BODYUPPERS, RVA_APPLY_BODYSHAPE,
    RVA_APPLY_BODYSHAPE_FLOATS, RVA_EXPR_COMP_IDX, RVA_GET_ENT_TBL, RVA_LOOKUP_FLEX31266,
    RVA_RIG_COMP_IDX, RVA_RIG_PARENT_IDX,
    RVA_SET_EXPR_FLOAT, RVA_SET_RIG_FLOAT, VICKI_BODYLOWERS, VICKI_BODYUPPERS, base, is_valid_ptr,
    rd,
};
use crate::state;

const NS_BODY_EXPR: u64 = 0x8332_88FB;

// native in-game `0x31266ed5` bodytype tags verified from Lucia (`packs.rpf@0x11ccb2000`, `0x492eee75`/`0x07d27af3`) & Jason.
const TAG_SMOOTH: u32 = 0x0EDC_2FE7;
const TAG_ATHLETIC: u32 = 0xAD22_B2C5;
const TAG_MAX_MUSCLE: u32 = 0xB81F_A1E0;
const TAG_RIPPED: u32 = 0x0B4D_677A;      // Lucia-exclusive Tier 4 Ripped (`0x4eec8703`)
const TAG_BODYBUILDER: u32 = 0x88B3_7D85; // Lucia-exclusive Tier 5 Steroid Bodybuilder (`0x60b2aa8f`)
const TAG_HEAVY: u32 = 0x4527_95E0;

#[repr(C)]
struct FlexTex31266 {
    vtable: u64,
    b4932687: u64,  // +0x08: shared pose/flex wrinkle normal
    cca891ec: u64,  // +0x10: bodytype sculpted normal map (abs/obliques/heavy)
    d5d6bb54: u64,  // +0x18: matching bodytype cavity/mask map
    d677df1b8: u64, // +0x20: shared micro-detail/pore normal
}

// Verified female sculpted normal/cavity sets (shared across Mandy, Vicky, and Lucia — preserves diffuse & areolas 100%).
static FEM_UPPER_ATHLETIC: FlexTex31266 = FlexTex31266 {
    vtable: 0,
    b4932687: 0x3639_210E_AB79_1B13,
    cca891ec: 0x8A91_A429_84FC_FC70,
    d5d6bb54: 0xEE17_934D_D460_4B17,
    d677df1b8: 0x9D6B_09AC_E2D8_6289,
};
static FEM_UPPER_MAX_MUSCLE: FlexTex31266 = FlexTex31266 {
    vtable: 0,
    b4932687: 0x3639_210E_AB79_1B13,
    cca891ec: 0xC52E_C15A_883B_DFC3,
    d5d6bb54: 0x5135_FFD9_A126_C9A8,
    d677df1b8: 0x9D6B_09AC_E2D8_6289,
};
static FEM_UPPER_RIPPED: FlexTex31266 = FlexTex31266 {
    vtable: 0,
    b4932687: 0x3639_210E_AB79_1B13,
    cca891ec: 0xAC63_3D56_D218_8403,
    d5d6bb54: 0xFC3D_E588_EEBD_29E9,
    d677df1b8: 0x9D6B_09AC_E2D8_6289,
};
static FEM_UPPER_BODYBUILDER: FlexTex31266 = FlexTex31266 {
    vtable: 0,
    b4932687: 0x3639_210E_AB79_1B13,
    cca891ec: 0x4F9F_6B2C_FD78_8560,
    d5d6bb54: 0xC263_298E_F1DF_0854,
    d677df1b8: 0x9D6B_09AC_E2D8_6289,
};
static FEM_UPPER_HEAVY: FlexTex31266 = FlexTex31266 {
    vtable: 0,
    b4932687: 0x3639_210E_AB79_1B13,
    cca891ec: 0x567B_4B5E_7D3D_356A,
    d5d6bb54: 0x3447_79A1_D243_14FD,
    d677df1b8: 0x9D6B_09AC_E2D8_6289,
};
static FEM_LOWER_ATHLETIC: FlexTex31266 = FlexTex31266 {
    vtable: 0,
    b4932687: 0x36B1_9C78_29A1_5CFD,
    cca891ec: 0xACF8_EA52_F8C9_2050,
    d5d6bb54: 0xE8AE_2703_0C87_2FF3,
    d677df1b8: 0xB7A8_92D9_4937_FDF0,
};
static FEM_LOWER_MAX_MUSCLE: FlexTex31266 = FlexTex31266 {
    vtable: 0,
    b4932687: 0x36B1_9C78_29A1_5CFD,
    cca891ec: 0x8286_C5E8_E51B_7F6A,
    d5d6bb54: 0x1F70_802F_69D9_CDB3,
    d677df1b8: 0xB7A8_92D9_4937_FDF0,
};
static FEM_LOWER_RIPPED: FlexTex31266 = FlexTex31266 {
    vtable: 0,
    b4932687: 0x36B1_9C78_29A1_5CFD,
    cca891ec: 0xD779_4FA6_43D9_C79E,
    d5d6bb54: 0xE839_FAA9_9FBA_B170,
    d677df1b8: 0xB7A8_92D9_4937_FDF0,
};
static FEM_LOWER_BODYBUILDER: FlexTex31266 = FlexTex31266 {
    vtable: 0,
    b4932687: 0x36B1_9C78_29A1_5CFD,
    cca891ec: 0x1313_A9FE_EFA7_C765,
    d5d6bb54: 0x64D0_C188_5FB7_32C8,
    d677df1b8: 0xB7A8_92D9_4937_FDF0,
};
static FEM_LOWER_HEAVY: FlexTex31266 = FlexTex31266 {
    vtable: 0,
    b4932687: 0x36B1_9C78_29A1_5CFD,
    cca891ec: 0x7D26_0222_9C5E_A1F3,
    d5d6bb54: 0x6AD9_3594_BC3B_8F3A,
    d677df1b8: 0xB7A8_92D9_4937_FDF0,
};

// Verified native male `mr1` sculpted normal/cavity sets extracted from `packs.rpf@0x146b010`
// (`0x6A43EEE0` Heavy/Ripped Muscle Lv4 & `0x9FA193C9` Vascular Steroid Bodybuilder Lv5).
// Shares Jason's exact `mr1` UV layout, flex wrinkle (`b4932687`), and micro-pore (`d677df1b8`)
// while preserving Jason's diffuse texture, body hair, and tattoos 100%.
static MALE_UPPER_RIPPED: FlexTex31266 = FlexTex31266 {
    vtable: 0,
    b4932687: 0xAE1C_1168_88BE_974A,
    cca891ec: 0x94D9_0DC0_3961_CA40,
    d5d6bb54: 0x80F4_B425_234A_D127,
    d677df1b8: 0xDAFE_12AA_AEA8_B2A9,
};
static MALE_LOWER_RIPPED: FlexTex31266 = FlexTex31266 {
    vtable: 0,
    b4932687: 0xE7EB_D80F_9E39_11BD,
    cca891ec: 0x1D04_B1EC_0777_3CF4,
    d5d6bb54: 0x08FF_1131_FC21_16E2,
    d677df1b8: 0xFA80_965C_1D0B_A1E0,
};
static MALE_UPPER_BODYBUILDER: FlexTex31266 = FlexTex31266 {
    vtable: 0,
    b4932687: 0xAE1C_1168_88BE_974A,
    cca891ec: 0x5D6E_B683_EDFD_7B41,
    d5d6bb54: 0x4C01_ECD4_2DB8_A298,
    d677df1b8: 0xDAFE_12AA_AEA8_B2A9,
};
static MALE_LOWER_BODYBUILDER: FlexTex31266 = FlexTex31266 {
    vtable: 0,
    b4932687: 0xE7EB_D80F_9E39_11BD,
    cca891ec: 0xE331_A3D8_CB86_6964,
    d5d6bb54: 0x7030_8359_1300_8F3F,
    d677df1b8: 0xFA80_965C_1D0B_A1E0,
};

static ORIG_APPLY_BODYSHAPE: AtomicUsize = AtomicUsize::new(0);
static ORIG_LOOKUP_FLEX31266: AtomicUsize = AtomicUsize::new(0);
static LOG_BUDGET: AtomicU32 = AtomicU32::new(60);
static FLEX_LOG_BUDGET: AtomicU32 = AtomicU32::new(60);

/// Desired concrete normal-map tier per character slot:
/// `0 = Passthrough (vanilla), 1 = Athletic, 2 = SixPackAbs, 3 = Heavy, 4 = Explicit Smooth,
///  5 = Ripped (Lv4 0x0B4D677A), 6 = Bodybuilder / Steroid (Lv5 0x88B37D85)`.
pub const TIER_PASSTHROUGH: u32 = 0;
pub const TIER_ATHLETIC: u32 = 1;
pub const TIER_MAX_MUSCLE: u32 = 2;
pub const TIER_HEAVY: u32 = 3;
pub const TIER_SMOOTH: u32 = 4;
pub const TIER_RIPPED: u32 = 5;
pub const TIER_BODYBUILDER: u32 = 6;

static DESIRED_TIER: [AtomicU32; 4] = [
    AtomicU32::new(TIER_PASSTHROUGH),
    AtomicU32::new(TIER_PASSTHROUGH),
    AtomicU32::new(TIER_PASSTHROUGH),
    AtomicU32::new(TIER_PASSTHROUGH),
];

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
fn tier_to_u32(tier: NormalTier) -> u32 {
    match tier {
        NormalTier::Auto | NormalTier::Smooth => TIER_SMOOTH,
        NormalTier::Athletic => TIER_ATHLETIC,
        NormalTier::SixPackAbs => TIER_MAX_MUSCLE,
        NormalTier::Ripped => TIER_RIPPED,
        NormalTier::Bodybuilder => TIER_BODYBUILDER,
        NormalTier::Heavy => TIER_HEAVY,
    }
}

#[inline]
pub fn desired_tier(slot: CharacterSlot) -> u32 {
    DESIRED_TIER[slot_idx(slot)].load(Ordering::Acquire)
}

pub fn update_desired_tiers() {
    for slot in CharacterSlot::ALL {
        let t = state::effective_preset(slot)
            .filter(|p| !p.is_vanilla_passthrough())
            .map(|p| tier_to_u32(p.resolved_normal_tier()))
            .unwrap_or(TIER_PASSTHROUGH);
        DESIRED_TIER[slot_idx(slot)].store(t, Ordering::Release);
    }
}

/// Bounded 6-slot scan matching `0x141183650` / `0x144db7870`.
fn lookup_ent_component(ent_tbl: usize, comp_idx_byte: u8) -> Option<usize> {
    let base_off = 0x18 + (comp_idx_byte as usize) * 6;
    for k in 0..6 {
        let slot = unsafe { rd::<u8>(ent_tbl + base_off + k)? };
        if slot != 0x1E {
            return unsafe { rd::<usize>(ent_tbl + 0xA0 + (slot as usize) * 8) }
                .filter(|&p| is_valid_ptr(p));
        }
    }
    None
}

/// Applies all 36 native in-game `GC*` body shape expression + rig channels from `preset` onto any
/// humanoid `ped` (player, story NPC, stripper, or ambient street/beach NPC).
pub fn apply_morphs_to_ped_by_gender(ped: usize, is_male: bool, preset: &BodyPreset) -> (bool, bool) {
    let b = base();
    if b == 0 || !is_valid_ptr(ped) {
        return (false, false);
    }
    let Some(ped_handle) = (unsafe { rd::<u32>(ped + rva::ENT_HANDLE_OFF) }) else {
        return (false, false);
    };
    let get_ent_tbl: unsafe extern "system" fn(u32) -> usize =
        unsafe { std::mem::transmute(b + RVA_GET_ENT_TBL) };
    let ent_tbl = unsafe { get_ent_tbl(ped_handle) };
    if !is_valid_ptr(ent_tbl) {
        return (false, false);
    }

    let mut expr_ok = false;
    let mut rig_ok = false;

    // 1. Expression store (`expr_comp + 0xA8`, `0x144F82240(store, (0x833288fb << 32) | hash, f32, 2)`).
    if let Some(idx) = unsafe { rd::<u8>(b + RVA_EXPR_COMP_IDX) } {
        if let Some(expr_comp) = lookup_ent_component(ent_tbl, idx) {
            let set_expr: unsafe extern "system" fn(usize, u64, f32, u32) =
                unsafe { std::mem::transmute(b + RVA_SET_EXPR_FLOAT) };
            let store = expr_comp + 0xA8;
            for ch in NATIVE_MORPH_CHANNELS {
                if (is_male && !ch.male) || (!is_male && !ch.female) {
                    continue;
                }
                let raw = preset.get_morph(ch.id);
                let (lo, hi) = if preset.uncapped {
                    (ch.ext_min, ch.ext_max)
                } else {
                    (ch.std_min, ch.std_max)
                };
                let val = raw.clamp(lo, hi);
                let key64 = (NS_BODY_EXPR << 32) | u64::from(ch.expr_hash);
                unsafe { set_expr(store, key64, val, 2) };
            }
            expr_ok = true;
        }
    }

    // 2. Female / Male Body_Shapes rig inputs (`0x144F95310(rig_comp, rig_hash, f32)`).
    if let (Some(p_idx), Some(r_idx)) = (
        unsafe { rd::<u8>(b + RVA_RIG_PARENT_IDX) },
        unsafe { rd::<u8>(b + RVA_RIG_COMP_IDX) },
    ) {
        if let Some(parent_comp) = lookup_ent_component(ent_tbl, p_idx) {
            if let Some(rig_holder) =
                unsafe { rd::<usize>(parent_comp + 0x18) }.filter(|&p| is_valid_ptr(p))
            {
                if let Some(u) = unsafe { rd::<u8>(rig_holder + 0xC0 + r_idx as usize) }
                    .filter(|&u| u != 0xFF)
                {
                    if let Some(rig_comp) =
                        unsafe { rd::<usize>(rig_holder + 0x10 + (u as usize) * 8) }
                            .filter(|&p| is_valid_ptr(p))
                    {
                        let set_rig: unsafe extern "system" fn(usize, u32, f32) =
                            unsafe { std::mem::transmute(b + RVA_SET_RIG_FLOAT) };
                        for ch in NATIVE_MORPH_CHANNELS {
                            if (is_male && !ch.male) || (!is_male && !ch.female) {
                                continue;
                            }
                            let raw = preset.get_morph(ch.id);
                            let (lo, hi) = if preset.uncapped {
                                (ch.ext_min, ch.ext_max)
                            } else {
                                (ch.std_min, ch.std_max)
                            };
                            let val = raw.clamp(lo, hi);
                            if val >= 0.0 {
                                unsafe { set_rig(rig_comp, ch.pos_rig_hash, val) };
                                if let Some(neg) = ch.neg_rig_hash {
                                    unsafe { set_rig(rig_comp, neg, 0.0) };
                                }
                            } else {
                                unsafe { set_rig(rig_comp, ch.pos_rig_hash, 0.0) };
                                if let Some(neg) = ch.neg_rig_hash {
                                    unsafe { set_rig(rig_comp, neg, -val) };
                                }
                            }
                        }
                        rig_ok = true;
                    }
                }
            }
        }
    }

    (expr_ok, rig_ok)
}

/// Convenience wrapper for the 4 protagonist/story slots.
pub fn apply_morphs_to_ped(ped: usize, slot: CharacterSlot, preset: &BodyPreset) -> (bool, bool) {
    apply_morphs_to_ped_by_gender(ped, slot.is_male(), preset)
}

/// Restores a ped back to its true native in-game vanilla body shape:
/// - For Lucia / Mandy / Vicky / Jason: applies their verified Look 0 stock shape (`BodyPreset::vanilla_character`).
/// - For arbitrary world / ambient NPCs: calls the game's stock expression+rig writer `0x141183650(ped_cloth_comp)`
///   directly (verified pure expression/rig write with zero drawable rebuild or recursion) so the engine
///   cleanly re-applies that NPC's exact original spawned vanilla shape!
pub fn restore_vanilla_bodyshape(ped: usize, is_male: bool, story_slot: Option<CharacterSlot>) -> bool {
    if let Some(slot) = story_slot {
        let stock = BodyPreset::vanilla_character(slot);
        let (e_ok, r_ok) = apply_morphs_to_ped(ped, slot, &stock);
        return e_ok || r_ok;
    }
    let b = base();
    if b != 0 && is_valid_ptr(ped) {
        if let Some(cloth_comp) = rva::get_ped_cloth_comp(ped) {
            let owner_ok = unsafe { rd::<u64>(cloth_comp + 8) }
                .map(|raw| ((raw & !0xF) as usize) == ped)
                .unwrap_or(false);
            if owner_ok && unsafe { rd::<u32>(cloth_comp + 0x160) }.unwrap_or(0) != 0 {
                let write_stock_floats: unsafe extern "system" fn(usize) =
                    unsafe { std::mem::transmute(b + RVA_APPLY_BODYSHAPE_FLOATS) };
                unsafe { write_stock_floats(cloth_comp) };
                return true;
            }
        }
    }
    // Fallback if `ped_cloth_comp` isn't resident yet: neutralize channels cleanly.
    let neutral = BodyPreset::stock(
        "Vanilla Stock",
        if is_male {
            body_core::BodyGender::Male
        } else {
            body_core::BodyGender::Female
        },
    );
    let (e_ok, r_ok) = apply_morphs_to_ped_by_gender(ped, is_male, &neutral);
    e_ok || r_ok
}

/// Post-hook on `0x141182D30(ped_cloth_comp, apply_shapes)`: lets the Xbox title apply the character's
/// stock baseline shape first, then overlays any active Body Studio or OBody preset (story or ambient NPC).
unsafe extern "system" fn hook_apply_bodyshape(ped_cloth_comp: usize, apply_shapes: u32) {
    type Orig = unsafe extern "system" fn(usize, u32);
    let orig: Orig = unsafe { std::mem::transmute(ORIG_APPLY_BODYSHAPE.load(Ordering::Acquire)) };
    unsafe { orig(ped_cloth_comp, apply_shapes) };

    if !state::is_enabled()
        || (apply_shapes & 0xFF) == 0
        || !is_valid_ptr(ped_cloth_comp)
    {
        return;
    }
    if unsafe { rd::<u32>(ped_cloth_comp + 0x160) }.unwrap_or(0) == 0 {
        return;
    }
    let Some(raw_ped) = (unsafe { rd::<u64>(ped_cloth_comp + 8) }) else {
        return;
    };
    let ped = (raw_ped & !0xF) as usize;
    if !is_valid_ptr(ped) {
        return;
    }
    let gender = rva::ped_gender(ped);
    if matches!(gender, rva::PedGender::NonHumanoid) {
        return;
    }
    let handle = unsafe { rd::<u32>(ped + rva::ENT_HANDLE_OFF) }.unwrap_or(0);
    let model_key = rva::ped_model_key64(ped).unwrap_or(0);
    let is_player = rva::local_player_ped() == Some(ped);
    let story_slot = rva::identify_ped(ped);
    let is_male = story_slot.map_or(gender.is_male(), CharacterSlot::is_male);

    let Some(preset) = state::effective_preset_for_ped(ped, handle, model_key, is_male, is_player, story_slot)
    else {
        return;
    };
    if preset.is_vanilla_passthrough() {
        return;
    }

    let (e_ok, r_ok) = apply_morphs_to_ped_by_gender(ped, is_male, &preset);
    if LOG_BUDGET
        .try_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_sub(1))
        .is_ok()
    {
        tracing::info!(
            "vi_body [rebuild]: slot={:?} model={model_key:#018x} ped={ped:#x} player={is_player} preset={:?} expr={e_ok} rig={r_ok}",
            story_slot.map(|s| s.display_name()),
            preset.name
        );
    }
}

/// Hook on `0x143E495E0(variant, piece_id, bodytype_tag, store)` for native normal/cavity map definition.
unsafe extern "system" fn hook_lookup_flex31266(
    variant: u32,
    piece_id: u32,
    bodytype_tag: u32,
    store: u32,
) -> usize {
    type Orig = unsafe extern "system" fn(u32, u32, u32, u32) -> usize;
    let orig: Orig = unsafe { std::mem::transmute(ORIG_LOOKUP_FLEX31266.load(Ordering::Acquire)) };

    if !state::is_enabled() {
        return unsafe { orig(variant, piece_id, bodytype_tag, store) };
    }

    // 1. Lucia & Jason: their catalogues carry ALL 7-8 native bodytype normal sets, so remap `bodytype_tag` cleanly!
    let native_slot = if LUCIA_BODYUPPERS.contains(&piece_id) || LUCIA_BODYLOWERS.contains(&piece_id) {
        Some(CharacterSlot::Lucia)
    } else if JASON_BODYUPPERS.contains(&piece_id) || JASON_BODYLOWERS.contains(&piece_id) {
        Some(CharacterSlot::Jason)
    } else {
        None
    };

    if let Some(slot) = native_slot {
        let tier = DESIRED_TIER[slot_idx(slot)].load(Ordering::Acquire);
        // Jason Tier 4 (`Ripped` = `0x6A43EEE0` bulky powerlifter) & Tier 5 (`Bodybuilder` =
        // `0x9FA193C9` vascular male steroid bodybuilder): supply Rockstar's verified `mr1`
        // male `FlexTex31266` directly (identical proven pattern to Mandy/Vicky below) while
        // keeping Jason's diffuse, tattoos, and body hair 100% intact.
        if slot == CharacterSlot::Jason && matches!(tier, TIER_RIPPED | TIER_BODYBUILDER) {
            let orig_res = unsafe { orig(variant, piece_id, bodytype_tag, store) };
            if orig_res == 0 {
                return 0;
            }
            let is_upper = JASON_BODYUPPERS.contains(&piece_id);
            let out: *const FlexTex31266 = match (is_upper, tier) {
                (true, TIER_RIPPED) => &MALE_UPPER_RIPPED,
                (false, TIER_RIPPED) => &MALE_LOWER_RIPPED,
                (true, TIER_BODYBUILDER) => &MALE_UPPER_BODYBUILDER,
                (false, TIER_BODYBUILDER) => &MALE_LOWER_BODYBUILDER,
                _ => return orig_res,
            };
            if FLEX_LOG_BUDGET
                .try_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_sub(1))
                .is_ok()
            {
                tracing::info!(
                    "vi_body [flex31266]: slot=Jason piece={piece_id:#010x} upper={is_upper} -> male_mr1 tier={tier}"
                );
            }
            return out as usize;
        }

        let new_tag = match (slot, tier) {
            (_, TIER_ATHLETIC) => TAG_ATHLETIC,
            (_, TIER_MAX_MUSCLE) => TAG_MAX_MUSCLE,
            (CharacterSlot::Lucia, TIER_RIPPED) => TAG_RIPPED,
            (CharacterSlot::Lucia, TIER_BODYBUILDER) => TAG_BODYBUILDER,
            (_, TIER_HEAVY) => TAG_HEAVY,
            (_, TIER_SMOOTH) => TAG_SMOOTH,
            _ => bodytype_tag,
        };
        let res = unsafe { orig(variant, piece_id, new_tag, store) };
        if res != 0 {
            if new_tag != bodytype_tag
                && FLEX_LOG_BUDGET
                    .try_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_sub(1))
                    .is_ok()
            {
                tracing::info!(
                    "vi_body [flex31266]: slot={} piece={piece_id:#010x} tag={bodytype_tag:#010x} -> {new_tag:#010x} (tier={tier})",
                    slot.display_name(),
                );
            }
            return res;
        }
        // If an alternate cutout piece lacks Lv4/Lv5 tag, gracefully fall back to SixPackAbs before vanilla.
        if matches!(new_tag, TAG_RIPPED | TAG_BODYBUILDER) {
            let fb = unsafe { orig(variant, piece_id, TAG_MAX_MUSCLE, store) };
            if fb != 0 {
                return fb;
            }
        }
        return unsafe { orig(variant, piece_id, bodytype_tag, store) };
    }

    // 2. Mandy & Vicky: their NPC catalogues ship only 1 smooth normal set, so return the verified
    //    female `FlexTex31266` struct matching upper vs lower while keeping their diffuse/areolas 100%.
    let res = unsafe { orig(variant, piece_id, bodytype_tag, store) };
    if res == 0 {
        return 0;
    }
    let (slot, is_upper) = if piece_id == MANDY_BODYUPPERS {
        (CharacterSlot::Mandy, true)
    } else if piece_id == MANDY_BODYLOWERS {
        (CharacterSlot::Mandy, false)
    } else if piece_id == VICKI_BODYUPPERS {
        (CharacterSlot::Vicky, true)
    } else if piece_id == VICKI_BODYLOWERS {
        (CharacterSlot::Vicky, false)
    } else {
        return res;
    };

    let tier = DESIRED_TIER[slot_idx(slot)].load(Ordering::Acquire);
    let out: *const FlexTex31266 = match (is_upper, tier) {
        (true, TIER_ATHLETIC) => &FEM_UPPER_ATHLETIC,
        (true, TIER_MAX_MUSCLE) => &FEM_UPPER_MAX_MUSCLE,
        (true, TIER_RIPPED) => &FEM_UPPER_RIPPED,
        (true, TIER_BODYBUILDER) => &FEM_UPPER_BODYBUILDER,
        (true, TIER_HEAVY) => &FEM_UPPER_HEAVY,
        (false, TIER_ATHLETIC) => &FEM_LOWER_ATHLETIC,
        (false, TIER_MAX_MUSCLE) => &FEM_LOWER_MAX_MUSCLE,
        (false, TIER_RIPPED) => &FEM_LOWER_RIPPED,
        (false, TIER_BODYBUILDER) => &FEM_LOWER_BODYBUILDER,
        (false, TIER_HEAVY) => &FEM_LOWER_HEAVY,
        _ => return res,
    };
    if FLEX_LOG_BUDGET
        .try_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_sub(1))
        .is_ok()
    {
        tracing::info!(
            "vi_body [flex31266]: slot={} piece={piece_id:#010x} upper={is_upper} -> tier={tier}",
            slot.display_name(),
        );
    }
    out as usize
}

pub fn install(base_addr: usize) {
    match unsafe {
        detour::detour_or_chain(
            base_addr + RVA_APPLY_BODYSHAPE,
            ENTRY_APPLY_BODYSHAPE,
            &[],
            hook_apply_bodyshape as *const () as usize,
            &ORIG_APPLY_BODYSHAPE,
        )
    } {
        Ok(mode) => tracing::info!("vi_body: ApplyBodyshape hook placed ({mode})"),
        Err(e) => tracing::warn!("vi_body: ApplyBodyshape hook failed: {e}"),
    }

    match unsafe {
        detour::detour_or_chain(
            base_addr + RVA_LOOKUP_FLEX31266,
            ENTRY_LOOKUP_FLEX31266,
            &[],
            hook_lookup_flex31266 as *const () as usize,
            &ORIG_LOOKUP_FLEX31266,
        )
    } {
        Ok(mode) => tracing::info!("vi_body: LookupFlex31266 normal-map hook placed ({mode})"),
        Err(e) => tracing::warn!("vi_body: LookupFlex31266 hook failed: {e}"),
    }
}
