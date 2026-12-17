//! native in-game Pause Menu -> **Mod Settings** integration (`bbc-mods` `native_screen.rs`).
//!
//! Registers 100% native Rockstar slider bars (`WIDGET_SLIDER_INT`) and toggles (`WIDGET_TOGGLE_BOOL`)
//! across 4 organized tabs — working natively on Keyboard, Mouse, Xbox, AND PlayStation DualSense:
//! 1. **Body Studio**: Master switches, Per-Character Auto-Load Preset selectors (`Mandy`, `Vicky`,
//!    `Lucia`, `Jason`), Active Sculpt Character, Skin Normal-Map Tier, Save & Reset actions.
//! 2. **Body: Chest & Butt**: Native Rockstar sliders for Breasts, Breast Height/Spacing/Cleavage,
//!    Butt, Hip Width/Height, and Breast/Butt Hyper Bones.
//! 3. **Body: Abs & Curves**: Native Rockstar sliders for Belly/Waist/Hips/Thighs Weight and
//!    Abs/Glutes/Quads/Chest/Biceps/Shoulders Muscle + Waist/Thigh Hyper Bones.
//! 4. **Body: Jason Anatomy**: Native Rockstar sliders for Jason's Dick Length, Dick Girth,
//!    Glans Size, and Scrotum / Balls Size (composing multiplicatively on top of VISF).

use std::ffi::c_void;
use std::sync::atomic::{AtomicU8, Ordering};

use body_core::{
    ArmpitHairStyle, BodyGender, BodyPreset, CharacterSlot, FacepaintColor, FacepaintFinish,
    FacepaintStyle, HairColorChoice, NormalTier, PubicHairStyle, StretchmarksStyle, TanlinesStyle,
};

use crate::rva;
use crate::sdk::{self, CValuesPush};
use crate::state;

/// 0 = Active Player (Auto), 1 = Mandy, 2 = Vicky, 3 = Lucia, 4 = Jason.
static ACTIVE_SCULPT_SLOT: AtomicU8 = AtomicU8::new(0);

fn sculpt_slot() -> CharacterSlot {
    match ACTIVE_SCULPT_SLOT.load(Ordering::Acquire) {
        0 => rva::local_player_ped()
            .and_then(rva::identify_ped)
            .unwrap_or(CharacterSlot::Lucia),
        1 => CharacterSlot::Mandy,
        2 => CharacterSlot::Vicky,
        3 => CharacterSlot::Lucia,
        _ => CharacterSlot::Jason,
    }
}

fn current_draft_for_sculpt() -> BodyPreset {
    let slot = sculpt_slot();
    if let Some((s, p)) = state::get_ingame_draft() {
        if s == slot {
            return p;
        }
    }
    state::effective_preset(slot).unwrap_or_else(|| {
        BodyPreset::stock(
            format!("{} Custom", slot.display_name()),
            if slot.is_male() { BodyGender::Male } else { BodyGender::Female },
        )
    })
}

fn update_sculpt_draft(mut f: impl FnMut(&mut BodyPreset)) {
    let slot = sculpt_slot();
    let mut draft = current_draft_for_sculpt();
    f(&mut draft);
    draft.gender = if slot.is_male() { BodyGender::Male } else { BodyGender::Female };
    // Keep built-in starter presets untouched by saving Pause Menu slider edits under `<Character> Custom`.
    let custom_name = format!("{} Custom", slot.display_name());
    if draft.name != custom_name {
        draft.name = custom_name;
    }
    state::set_ingame_draft(Some((slot, draft.clone())));
    let _ = state::save_and_assign_preset(slot, &draft);
}

fn push_str(ctx: *mut c_void, push: CValuesPush, s: &str) {
    push(ctx, s.as_ptr(), s.len());
}

// --- Master switches ---
extern "C" fn get_enabled() -> bool { state::is_enabled() }
extern "C" fn set_enabled(v: bool) { state::set_enabled(v); }
extern "C" fn get_npcs() -> bool { state::apply_to_npcs() }
extern "C" fn set_npcs(v: bool) { state::set_apply_to_npcs(v); }
extern "C" fn get_uncapped() -> bool { current_draft_for_sculpt().uncapped }
extern "C" fn set_uncapped(v: bool) { update_sculpt_draft(|p| p.uncapped = v); }

// --- Per-character Auto-Load preset pickers (strictly gender-isolated) ---
extern "C" fn values_female_presets(ctx: *mut c_void, push: CValuesPush) {
    for (_, name) in state::preset_list_for_slot(CharacterSlot::Lucia) {
        push_str(ctx, push, &name);
    }
}
extern "C" fn values_male_presets(ctx: *mut c_void, push: CValuesPush) {
    for (_, name) in state::preset_list_for_slot(CharacterSlot::Jason) {
        push_str(ctx, push, &name);
    }
}
fn get_char_preset_idx(slot: CharacterSlot) -> usize {
    let cur = state::assigned_slug(slot);
    state::preset_list_for_slot(slot)
        .iter()
        .position(|(s, _)| s == &cur)
        .unwrap_or(0)
}
fn set_char_preset_idx(slot: CharacterSlot, idx: usize) {
    let list = state::preset_list_for_slot(slot);
    if let Some((slug, _)) = list.get(idx) {
        state::clear_ingame_draft_for(slot);
        state::assign_preset_slug(slot, slug.clone());
    }
}

extern "C" fn get_mandy() -> usize { get_char_preset_idx(CharacterSlot::Mandy) }
extern "C" fn set_mandy(i: usize) { set_char_preset_idx(CharacterSlot::Mandy, i); }
extern "C" fn get_vicky() -> usize { get_char_preset_idx(CharacterSlot::Vicky) }
extern "C" fn set_vicky(i: usize) { set_char_preset_idx(CharacterSlot::Vicky, i); }
extern "C" fn get_lucia() -> usize { get_char_preset_idx(CharacterSlot::Lucia) }
extern "C" fn set_lucia(i: usize) { set_char_preset_idx(CharacterSlot::Lucia, i); }
extern "C" fn get_jason() -> usize { get_char_preset_idx(CharacterSlot::Jason) }
extern "C" fn set_jason(i: usize) { set_char_preset_idx(CharacterSlot::Jason, i); }

// --- Sculpt target & actions ---
extern "C" fn values_sculpt_target(ctx: *mut c_void, push: CValuesPush) {
    push_str(ctx, push, "Active Player (Auto)");
    for s in CharacterSlot::ALL {
        push_str(ctx, push, s.display_name());
    }
}
extern "C" fn get_sculpt_target() -> usize { ACTIVE_SCULPT_SLOT.load(Ordering::Acquire) as usize }
extern "C" fn set_sculpt_target(i: usize) {
    ACTIVE_SCULPT_SLOT.store((i.min(4)) as u8, Ordering::Release);
}

extern "C" fn values_normal_tier(ctx: *mut c_void, push: CValuesPush) {
    for t in NormalTier::ALL {
        push_str(ctx, push, t.label());
    }
}
extern "C" fn get_normal_tier() -> usize {
    let t = current_draft_for_sculpt().normal_tier;
    NormalTier::ALL.iter().position(|&x| x == t).unwrap_or(0)
}
extern "C" fn set_normal_tier(i: usize) {
    if let Some(&t) = NormalTier::ALL.get(i) {
        update_sculpt_draft(|p| p.normal_tier = t);
    }
}

extern "C" fn values_save_action(ctx: *mut c_void, push: CValuesPush) {
    push_str(ctx, push, "Ready");
    push_str(ctx, push, "Save & Auto-Load Now");
    push_str(ctx, push, "Save as New Preset");
    push_str(ctx, push, "Reset Sliders to Stock");
}
extern "C" fn get_save_action() -> usize { 0 }
extern "C" fn set_save_action(i: usize) {
    let slot = sculpt_slot();
    if i == 1 {
        let mut draft = current_draft_for_sculpt();
        let cur_slug = body_core::slugify(&draft.name);
        if draft.name.trim().is_empty()
            || draft.name == "Vanilla Stock"
            || state::is_starter_slug(&cur_slug)
        {
            draft.name = format!("{} Custom", slot.display_name());
        }
        let _ = state::save_and_assign_preset(slot, &draft);
    } else if i == 2 {
        let draft = current_draft_for_sculpt();
        if let Ok((_slug, new_name)) = state::save_new_preset_and_assign(slot, &draft) {
            let mut updated = draft;
            updated.name = new_name;
            state::set_ingame_draft(Some((slot, updated)));
        }
    } else if i == 3 {
        state::clear_ingame_draft_for(slot);
        state::assign_preset_slug(slot, String::new());
    }
}

// --- Native percentage slider helpers (`-100%..+200%` in 5% steps = 61 native ticks) ---
extern "C" fn values_morph_pct(ctx: *mut c_void, push: CValuesPush) {
    for step in -20i32..=40i32 {
        let s = format!("{:+}%", step * 5);
        push_str(ctx, push, &s);
    }
}
fn morph_to_idx(v: f32) -> usize {
    let step = (v * 20.0).round().clamp(-20.0, 40.0) as i32;
    (step + 20) as usize
}
fn idx_to_morph(i: usize) -> f32 {
    let step = (i as i32).clamp(0, 60) - 20;
    (step as f32) * 0.05
}

// Bone multiplier slider (`50%..250%` in 5% steps = 41 native ticks)
extern "C" fn values_bone_pct(ctx: *mut c_void, push: CValuesPush) {
    for step in 10i32..=50i32 {
        let s = format!("{}%", step * 5);
        push_str(ctx, push, &s);
    }
}
fn bone_to_idx(v: f32) -> usize {
    let step = (v * 20.0).round().clamp(10.0, 50.0) as i32;
    (step - 10) as usize
}
fn idx_to_bone(i: usize) -> f32 {
    let step = (i as i32).clamp(0, 40) + 10;
    (step as f32) * 0.05
}

// 0%..100% slider in 5% steps (21 ticks) for Cellulite / Stretchmarks / Tanlines
extern "C" fn values_unit_pct(ctx: *mut c_void, push: CValuesPush) {
    for step in 0i32..=20i32 {
        let s = format!("{}%", step * 5);
        push_str(ctx, push, &s);
    }
}
fn unit_to_idx(v: f32) -> usize {
    (v.clamp(0.0, 1.0) * 20.0).round() as usize
}
fn idx_to_unit(i: usize) -> f32 {
    (i.min(20) as f32) * 0.05
}

extern "C" fn get_cellulite() -> usize { unit_to_idx(current_draft_for_sculpt().details.cellulite) }
extern "C" fn set_cellulite(i: usize) {
    let v = idx_to_unit(i);
    update_sculpt_draft(|p| p.details.cellulite = v);
}

extern "C" fn values_stretch_style(ctx: *mut c_void, push: CValuesPush) {
    for t in StretchmarksStyle::ALL { push_str(ctx, push, t.label()); }
}
extern "C" fn get_stretch_style() -> usize {
    let cur = current_draft_for_sculpt().details.stretchmarks_style;
    StretchmarksStyle::ALL.iter().position(|&x| x == cur).unwrap_or(0)
}
extern "C" fn set_stretch_style(i: usize) {
    if let Some(&t) = StretchmarksStyle::ALL.get(i) {
        update_sculpt_draft(|p| {
            p.details.stretchmarks_style = t;
            if t != StretchmarksStyle::Off && p.details.stretchmarks < 0.05 {
                p.details.stretchmarks = 1.0;
            }
        });
    }
}
extern "C" fn get_stretch_amt() -> usize { unit_to_idx(current_draft_for_sculpt().details.stretchmarks) }
extern "C" fn set_stretch_amt(i: usize) {
    let v = idx_to_unit(i);
    update_sculpt_draft(|p| {
        p.details.stretchmarks = v;
        if v > 0.0 && p.details.stretchmarks_style == StretchmarksStyle::Off {
            p.details.stretchmarks_style = StretchmarksStyle::HipsThighs;
        }
    });
}

extern "C" fn values_tan_style(ctx: *mut c_void, push: CValuesPush) {
    for t in TanlinesStyle::ALL { push_str(ctx, push, t.label()); }
}
extern "C" fn get_tan_style() -> usize {
    let cur = current_draft_for_sculpt().details.tanlines_style;
    TanlinesStyle::ALL.iter().position(|&x| x == cur).unwrap_or(0)
}
extern "C" fn set_tan_style(i: usize) {
    if let Some(&t) = TanlinesStyle::ALL.get(i) {
        update_sculpt_draft(|p| {
            p.details.tanlines_style = t;
            if t != TanlinesStyle::Off && p.details.tanlines < 0.05 {
                p.details.tanlines = 1.0;
            }
        });
    }
}
extern "C" fn get_tan_amt() -> usize { unit_to_idx(current_draft_for_sculpt().details.tanlines) }
extern "C" fn set_tan_amt(i: usize) {
    let v = idx_to_unit(i);
    update_sculpt_draft(|p| {
        p.details.tanlines = v;
        if v > 0.0 && p.details.tanlines_style == TanlinesStyle::Off {
            p.details.tanlines_style = TanlinesStyle::Bikini;
        }
    });
}

extern "C" fn get_body_sweat() -> usize { unit_to_idx(current_draft_for_sculpt().details.body_sweat) }
extern "C" fn set_body_sweat(i: usize) {
    let v = idx_to_unit(i);
    update_sculpt_draft(|p| p.details.body_sweat = v);
}

extern "C" fn get_body_oil() -> usize { unit_to_idx(current_draft_for_sculpt().details.body_oil) }
extern "C" fn set_body_oil(i: usize) {
    let v = idx_to_unit(i);
    update_sculpt_draft(|p| p.details.body_oil = v);
}

extern "C" fn values_facepaint_style(ctx: *mut c_void, push: CValuesPush) {
    for t in FacepaintStyle::ALL { push_str(ctx, push, t.label()); }
}
extern "C" fn get_facepaint_style() -> usize {
    let cur = current_draft_for_sculpt().details.facepaint_style;
    FacepaintStyle::ALL.iter().position(|&x| x == cur).unwrap_or(0)
}
extern "C" fn set_facepaint_style(i: usize) {
    if let Some(&t) = FacepaintStyle::ALL.get(i) {
        update_sculpt_draft(|p| {
            p.details.facepaint_style = t;
            if t != FacepaintStyle::Off && p.details.facepaint_opacity < 0.05 {
                p.details.facepaint_opacity = 1.0;
            }
        });
    }
}
extern "C" fn values_facepaint_color(ctx: *mut c_void, push: CValuesPush) {
    for c in FacepaintColor::ALL { push_str(ctx, push, c.label()); }
}
extern "C" fn get_facepaint_color() -> usize {
    let cur = current_draft_for_sculpt().details.facepaint_color;
    FacepaintColor::ALL.iter().position(|&x| x == cur).unwrap_or(0)
}
extern "C" fn set_facepaint_color(i: usize) {
    if let Some(&c) = FacepaintColor::ALL.get(i) {
        update_sculpt_draft(|p| {
            p.details.facepaint_color = c;
            if c != FacepaintColor::Default {
                if p.details.facepaint_style == FacepaintStyle::Off {
                    p.details.facepaint_style = FacepaintStyle::FullFaceLipSafe;
                }
                if p.details.facepaint_opacity < 0.05 {
                    p.details.facepaint_opacity = 1.0;
                }
            }
        });
    }
}
extern "C" fn values_facepaint_finish(ctx: *mut c_void, push: CValuesPush) {
    for f in FacepaintFinish::ALL { push_str(ctx, push, f.label()); }
}
extern "C" fn get_facepaint_finish() -> usize {
    let cur = current_draft_for_sculpt().details.facepaint_finish;
    FacepaintFinish::ALL.iter().position(|&x| x == cur).unwrap_or(0)
}
extern "C" fn set_facepaint_finish(i: usize) {
    if let Some(&f) = FacepaintFinish::ALL.get(i) {
        update_sculpt_draft(|p| {
            p.details.facepaint_finish = f;
            if p.details.facepaint_style == FacepaintStyle::Off {
                p.details.facepaint_style = FacepaintStyle::FullFaceLipSafe;
            }
            if p.details.facepaint_opacity < 0.05 {
                p.details.facepaint_opacity = 1.0;
            }
        });
    }
}
extern "C" fn get_facepaint_opacity() -> usize { unit_to_idx(current_draft_for_sculpt().details.facepaint_opacity) }
extern "C" fn set_facepaint_opacity(i: usize) {
    let v = idx_to_unit(i);
    update_sculpt_draft(|p| {
        p.details.facepaint_opacity = v;
        if v > 0.0 && p.details.facepaint_style == FacepaintStyle::Off {
            p.details.facepaint_style = FacepaintStyle::FullFaceLipSafe;
        }
    });
}

extern "C" fn values_pubic_style(ctx: *mut c_void, push: CValuesPush) {
    for t in PubicHairStyle::ALL { push_str(ctx, push, t.label()); }
}
extern "C" fn get_pubic_style() -> usize {
    let cur = current_draft_for_sculpt().details.pubic_hair_style;
    PubicHairStyle::ALL.iter().position(|&x| x == cur).unwrap_or(0)
}
extern "C" fn set_pubic_style(i: usize) {
    if let Some(&t) = PubicHairStyle::ALL.get(i) {
        update_sculpt_draft(|p| p.details.pubic_hair_style = t);
    }
}

extern "C" fn values_armpit_style(ctx: *mut c_void, push: CValuesPush) {
    for t in ArmpitHairStyle::ALL { push_str(ctx, push, t.label()); }
}
extern "C" fn get_armpit_style() -> usize {
    let cur = current_draft_for_sculpt().details.armpit_hair_style;
    ArmpitHairStyle::ALL.iter().position(|&x| x == cur).unwrap_or(0)
}
extern "C" fn set_armpit_style(i: usize) {
    if let Some(&t) = ArmpitHairStyle::ALL.get(i) {
        update_sculpt_draft(|p| p.details.armpit_hair_style = t);
    }
}

extern "C" fn values_hair_color(ctx: *mut c_void, push: CValuesPush) {
    for c in HairColorChoice::ALL { push_str(ctx, push, c.label()); }
}
extern "C" fn get_pubic_color() -> usize {
    let cur = current_draft_for_sculpt().details.pubic_hair_color;
    HairColorChoice::ALL.iter().position(|&x| x == cur).unwrap_or(0)
}
extern "C" fn set_pubic_color(i: usize) {
    if let Some(&c) = HairColorChoice::ALL.get(i) {
        update_sculpt_draft(|p| p.details.pubic_hair_color = c);
    }
}
extern "C" fn get_armpit_color() -> usize {
    let cur = current_draft_for_sculpt().details.armpit_hair_color;
    HairColorChoice::ALL.iter().position(|&x| x == cur).unwrap_or(0)
}
extern "C" fn set_armpit_color(i: usize) {
    if let Some(&c) = HairColorChoice::ALL.get(i) {
        update_sculpt_draft(|p| p.details.armpit_hair_color = c);
    }
}

macro_rules! def_morph_slider {
    ($get:ident, $set:ident, $id:literal) => {
        extern "C" fn $get() -> usize {
            morph_to_idx(current_draft_for_sculpt().get_morph($id))
        }
        extern "C" fn $set(i: usize) {
            let v = idx_to_morph(i);
            update_sculpt_draft(|p| p.set_morph($id, v));
        }
    };
}

macro_rules! def_bone_slider {
    ($get:ident, $set:ident, $field:ident, $lo:expr, $hi:expr) => {
        extern "C" fn $get() -> usize {
            bone_to_idx(current_draft_for_sculpt().bones.$field)
        }
        extern "C" fn $set(i: usize) {
            let v = idx_to_bone(i).clamp($lo, $hi);
            update_sculpt_draft(|p| p.bones.$field = v);
        }
    };
}

// Chest & Butt morphs
def_morph_slider!(get_breasts, set_breasts, "gcbreasts");
def_morph_slider!(get_bheight, set_bheight, "gcbreastheight");
def_morph_slider!(get_bspace, set_bspace, "gcbreastspacing");
def_morph_slider!(get_cleavage, set_cleavage, "gccleavage");
def_morph_slider!(get_plastic, set_plastic, "gcplasticbreasts");
def_morph_slider!(get_butt, set_butt, "gcbutt");
def_morph_slider!(get_hipw, set_hipw, "gchipwidth");
def_morph_slider!(get_hiph, set_hiph, "gchipheight");
// Abs, Muscle & Curves morphs
def_morph_slider!(get_wbelly, set_wbelly, "gcweightbelly");
def_morph_slider!(get_wmuffin, set_wmuffin, "gcweightmuffin");
def_morph_slider!(get_whip, set_whip, "gcweighthip");
def_morph_slider!(get_wthigh, set_wthigh, "gcweightthigh");
def_morph_slider!(get_wcalf, set_wcalf, "gcweightcalf");
def_morph_slider!(get_wbutt, set_wbutt, "gcweightbutt");
def_morph_slider!(get_wchest, set_wchest, "gcweightchest");
def_morph_slider!(get_mabs, set_mabs, "gcmusclebelly");
def_morph_slider!(get_mglutes, set_mglutes, "gcmusclebutt");
def_morph_slider!(get_mquads, set_mquads, "gcmusclethigh");
def_morph_slider!(get_mcalves, set_mcalves, "gcmusclecalf");
def_morph_slider!(get_mchest, set_mchest, "gcmusclechest");
def_morph_slider!(get_mbiceps, set_mbiceps, "gcmusclebiceps");
def_morph_slider!(get_mshoulders, set_mshoulders, "gcmuscleshoulder");
// Bones & Male Anatomy
def_bone_slider!(get_penis_len, set_penis_len, penis_length, 0.45, 2.50);
def_bone_slider!(get_penis_girth, set_penis_girth, penis_girth, 0.50, 2.20);
def_bone_slider!(get_penis_head, set_penis_head, penis_head, 0.60, 2.00);
def_bone_slider!(get_scrotum, set_scrotum, scrotum_size, 0.50, 2.20);
def_bone_slider!(get_breast_bone, set_breast_bone, breast_bone_scale, 0.60, 1.90);
def_bone_slider!(get_butt_bone, set_butt_bone, butt_bone_scale, 0.60, 1.90);
def_bone_slider!(get_waist_bone, set_waist_bone, waist_bone_scale, 0.65, 1.60);
def_bone_slider!(get_thigh_bone, set_thigh_bone, thigh_bone_scale, 0.70, 1.75);
def_bone_slider!(get_calf_bone, set_calf_bone, calf_bone_scale, 0.70, 1.75);

// --- OBody NPC Switcher & World Auto-Distribution Mod Settings ---
const KB_KEY_OPTIONS: &[(&str, i32, i32)] = &[
    ("O (Default)", 0x4F, 0),
    ("K", 0x4B, 0),
    ("L", 0x4C, 0),
    ("B", 0x42, 0),
    ("N", 0x4E, 0),
    ("J", 0x4A, 0),
    ("U", 0x55, 0),
    ("F6", 0x75, 0),
    ("F8", 0x77, 0),
    ("Alt + O", 0x4F, 0x12),
    ("Disabled", 0, 0),
];

const PAD_COMBO_OPTIONS: &[(&str, u16, u16)] = &[
    ("LB + D-Pad Down (Default)", 0x0100, 0x0002),
    ("RB + D-Pad Down", 0x0200, 0x0002),
    ("LB + D-Pad Up", 0x0100, 0x0001),
    ("LB + Right Stick Click", 0x0100, 0x0080),
    ("RB + Right Stick Click", 0x0200, 0x0080),
    ("Disabled", 0, 0),
];

extern "C" fn get_obody_enabled() -> bool { state::obody_config().enabled }
extern "C" fn set_obody_enabled(v: bool) { state::update_obody_config(|c| c.enabled = v); }
extern "C" fn get_obody_hold() -> bool { state::obody_config().hold_npc_still }
extern "C" fn set_obody_hold(v: bool) { state::update_obody_config(|c| c.hold_npc_still = v); }
extern "C" fn get_obody_autodist() -> bool { state::obody_config().auto_distribute }
extern "C" fn set_obody_autodist(v: bool) { state::update_obody_config(|c| c.auto_distribute = v); }

extern "C" fn values_obody_kb(ctx: *mut c_void, push: CValuesPush) {
    for &(label, _, _) in KB_KEY_OPTIONS {
        push_str(ctx, push, label);
    }
}
extern "C" fn get_obody_kb() -> usize {
    let c = state::obody_config();
    KB_KEY_OPTIONS
        .iter()
        .position(|&(_, vk, m)| vk == c.kb_key_vk && m == c.kb_modifier_vk)
        .unwrap_or(0)
}
extern "C" fn set_obody_kb(i: usize) {
    if let Some(&(_, vk, m)) = KB_KEY_OPTIONS.get(i) {
        state::update_obody_config(|c| {
            c.kb_key_vk = vk;
            c.kb_modifier_vk = m;
        });
    }
}

extern "C" fn values_obody_pad(ctx: *mut c_void, push: CValuesPush) {
    for &(label, _, _) in PAD_COMBO_OPTIONS {
        push_str(ctx, push, label);
    }
}
extern "C" fn get_obody_pad() -> usize {
    let c = state::obody_config();
    PAD_COMBO_OPTIONS
        .iter()
        .position(|&(_, m, b)| m == c.pad_modifier && b == c.pad_button)
        .unwrap_or(0)
}
extern "C" fn set_obody_pad(i: usize) {
    if let Some(&(_, m, b)) = PAD_COMBO_OPTIONS.get(i) {
        state::update_obody_config(|c| {
            c.pad_modifier = m;
            c.pad_button = b;
        });
    }
}

extern "C" fn values_obody_range(ctx: *mut c_void, push: CValuesPush) {
    for m in (6..=20).step_by(2) {
        let s = format!("{m} m");
        push_str(ctx, push, &s);
    }
}
extern "C" fn get_obody_range() -> usize {
    let d = state::obody_config().max_target_dist_m.round().clamp(6.0, 20.0) as i32;
    ((d - 6) / 2).clamp(0, 7) as usize
}
extern "C" fn set_obody_range(i: usize) {
    let m = (6 + (i.min(7) as i32) * 2) as f32;
    state::update_obody_config(|c| c.max_target_dist_m = m);
}

extern "C" fn values_obody_clear_models(ctx: *mut c_void, push: CValuesPush) {
    push_str(ctx, push, "Ready");
    push_str(ctx, push, "Clear All Saved NPC Models");
}
extern "C" fn get_obody_clear_models() -> usize { 0 }
extern "C" fn set_obody_clear_models(i: usize) {
    if i == 1 {
        state::update_obody_config(|c| c.npc_model_assignments.clear());
    }
}

pub fn register_all() {
    if !sdk::has_mod_settings_sdk() {
        tracing::info!("vi_body: Pause Menu Mod Settings SDK not exported by host DLL");
        return;
    }

    // Tab 1: Body Studio (Auto-Load Assignments & Master Controls)
    let g1 = "Body Studio";
    sdk::register_switch(g1, "vi_body.enabled", "Enable Body Studio", "Auto-load custom body morphs & presets onto Mandy, Vicky, Lucia, and Jason.", get_enabled, set_enabled);
    sdk::register_switch(g1, "vi_body.npcs", "Apply To World & VISF NPCs", "Also apply assigned presets onto world, cutscene, and VISF NPCs.", get_npcs, set_npcs);
    sdk::register_choice(g1, "vi_body.mandy", "Mandy Auto-Load Preset", "Female body preset automatically loaded onto Mandy.", values_female_presets, get_mandy, set_mandy);
    sdk::register_choice(g1, "vi_body.vicky", "Vicky Auto-Load Preset", "Female body preset automatically loaded onto Vicky.", values_female_presets, get_vicky, set_vicky);
    sdk::register_choice(g1, "vi_body.lucia", "Lucia Auto-Load Preset", "Female body preset automatically loaded onto Lucia.", values_female_presets, get_lucia, set_lucia);
    sdk::register_choice(g1, "vi_body.jason", "Jason Auto-Load Preset", "Male body preset automatically loaded onto Jason (includes male anatomy).", values_male_presets, get_jason, set_jason);
    sdk::register_choice(g1, "vi_body.target", "Sculpt Target Character", "Which character the Body slider tabs below edit live.", values_sculpt_target, get_sculpt_target, set_sculpt_target);
    sdk::register_choice(g1, "vi_body.normals", "Skin Normal / Abs Tier", "Select Smooth, Athletic, Six-Pack Abs, or Heavy sculpted skin normals.", values_normal_tier, get_normal_tier, set_normal_tier);
    sdk::register_switch(g1, "vi_body.uncapped", "Uncapped Slider Limits", "Allow extreme slider ranges beyond Rockstar's vanilla clamps.", get_uncapped, set_uncapped);
    sdk::register_choice(g1, "vi_body.save", "Save / Reset Sculpt Draft", "Step Right to save & auto-load your sculpted sliders for the active target character.", values_save_action, get_save_action, set_save_action);

    // Tab 2: Chest & Butt
    let g2 = "Body: Chest & Butt";
    sdk::register_choice(g2, "vi_body.breasts", "Breasts / Bust Size", "native in-game breast size morph (gcbreasts).", values_morph_pct, get_breasts, set_breasts);
    sdk::register_choice(g2, "vi_body.bheight", "Breast Height / Perk", "Vertical breast lift & fullness (gcbreastheight).", values_morph_pct, get_bheight, set_bheight);
    sdk::register_choice(g2, "vi_body.bspace", "Breast Spacing", "Horizontal breast spacing (gcbreastspacing).", values_morph_pct, get_bspace, set_bspace);
    sdk::register_choice(g2, "vi_body.cleavage", "Cleavage Push", "Inner chest cleavage depth (gccleavage).", values_morph_pct, get_cleavage, set_cleavage);
    sdk::register_choice(g2, "vi_body.plastic", "Breast Roundness", "High-set round breast shape (gcplasticbreasts).", values_morph_pct, get_plastic, set_plastic);
    sdk::register_choice(g2, "vi_body.butt", "Butt Size", "Native glute projection & fullness (gcbutt).", values_morph_pct, get_butt, set_butt);
    sdk::register_choice(g2, "vi_body.hipw", "Hip Width", "Hip & hourglass width (gchipwidth).", values_morph_pct, get_hipw, set_hipw);
    sdk::register_choice(g2, "vi_body.hiph", "Hip Height", "Hip curve vertical height (gchipheight).", values_morph_pct, get_hiph, set_hiph);
    sdk::register_choice(g2, "vi_body.bbone", "Breast Hyper Bone", "Multiplicative BM_L/R_Breast bone scale (100% = stock).", values_bone_pct, get_breast_bone, set_breast_bone);
    sdk::register_choice(g2, "vi_body.glbone", "Butt Hyper Bone", "Multiplicative BM/MH_L/R_Butt bone scale (100% = stock).", values_bone_pct, get_butt_bone, set_butt_bone);

    // Tab 3: Abs, Muscle & Curves
    let g3 = "Body: Abs & Curves";
    sdk::register_choice(g3, "vi_body.mabs", "Abs / Abdomen Muscle", "Sculpted abs & core definition (gcmusclebelly).", values_morph_pct, get_mabs, set_mabs);
    sdk::register_choice(g3, "vi_body.mglutes", "Glutes Muscle", "Athletic lifted glute muscle (gcmusclebutt).", values_morph_pct, get_mglutes, set_mglutes);
    sdk::register_choice(g3, "vi_body.mquads", "Thigh / Quad Muscle", "Athletic thigh & quad definition (gcmusclethigh).", values_morph_pct, get_mquads, set_mquads);
    sdk::register_choice(g3, "vi_body.mcalves", "Calf Muscle", "Athletic calf muscle definition (gcmusclecalf).", values_morph_pct, get_mcalves, set_mcalves);
    sdk::register_choice(g3, "vi_body.mchest", "Chest / Pec Muscle", "Upper chest / pec muscle volume (gcmusclechest).", values_morph_pct, get_mchest, set_mchest);
    sdk::register_choice(g3, "vi_body.mbiceps", "Biceps Muscle", "Upper arm biceps volume (gcmusclebiceps).", values_morph_pct, get_mbiceps, set_mbiceps);
    sdk::register_choice(g3, "vi_body.mshoulders", "Shoulders Muscle", "Deltoid & shoulder width (gcmuscleshoulder).", values_morph_pct, get_mshoulders, set_mshoulders);
    sdk::register_choice(g3, "vi_body.wbelly", "Waist / Belly Weight", "Midriff & belly fullness (negative = slimmer waist).", values_morph_pct, get_wbelly, set_wbelly);
    sdk::register_choice(g3, "vi_body.wmuffin", "Love Handles / Muffin", "Side waist fullness (negative = tighter hourglass).", values_morph_pct, get_wmuffin, set_wmuffin);
    sdk::register_choice(g3, "vi_body.whip", "Hip Fullness", "Soft hip curve fullness (gcweighthip).", values_morph_pct, get_whip, set_whip);
    sdk::register_choice(g3, "vi_body.wthigh", "Thigh Fullness", "Thick soft thighs (gcweightthigh).", values_morph_pct, get_wthigh, set_wthigh);
    sdk::register_choice(g3, "vi_body.wcalf", "Calf Fullness", "Lower-leg calf fullness & thickness (gcweightcalf).", values_morph_pct, get_wcalf, set_wcalf);
    sdk::register_choice(g3, "vi_body.wbutt", "Butt Softness", "Plush glute volume (gcweightbutt).", values_morph_pct, get_wbutt, set_wbutt);
    sdk::register_choice(g3, "vi_body.wchest", "Chest Fullness", "Soft chest & bust weight (gcweightchest).", values_morph_pct, get_wchest, set_wchest);
    sdk::register_choice(g3, "vi_body.waistb", "Waist Hyper Bone", "Multiplicative BM_Stomach bone scale (100% = stock).", values_bone_pct, get_waist_bone, set_waist_bone);
    sdk::register_choice(g3, "vi_body.thighb", "Thigh Hyper Bone", "Multiplicative BM_L/R_Thigh bone scale (100% = stock).", values_bone_pct, get_thigh_bone, set_thigh_bone);
    sdk::register_choice(g3, "vi_body.calfb", "Calf Hyper Bone", "Multiplicative BM_L/R_Calf radial bone scale (100% = stock).", values_bone_pct, get_calf_bone, set_calf_bone);

    // Tab 4: Jason Male Anatomy
    let g4 = "Body: Jason Anatomy";
    sdk::register_choice(g4, "vi_body.plen", "Jason Dick Length", "Multiplicative MH_C_Penis shaft length (composes on top of VISF).", values_bone_pct, get_penis_len, set_penis_len);
    sdk::register_choice(g4, "vi_body.pgirth", "Jason Dick Girth", "Multiplicative MH_C_Penis girth / thickness.", values_bone_pct, get_penis_girth, set_penis_girth);
    sdk::register_choice(g4, "vi_body.phead", "Jason Glans / Head Size", "Multiplicative MH_C_PenisHead scale.", values_bone_pct, get_penis_head, set_penis_head);
    sdk::register_choice(g4, "vi_body.scrot", "Jason Scrotum / Balls", "Multiplicative MH_C_Scrotum & testicles scale.", values_bone_pct, get_scrotum, set_scrotum);

    // Tab 5: Skin Details & Body Hair (Cellulite, Stretchmarks, Tanlines, Pubic & Armpit Hair)
    let g5 = "Body: Skin & Hair";
    sdk::register_choice(g5, "vi_body.cellulite", "Cellulite", "Native lower-body cellulite normal-map dimpling (0-100%).", values_unit_pct, get_cellulite, set_cellulite);
    sdk::register_choice(g5, "vi_body.stretch_style", "Stretchmark Area", "Native pure-normal stretchmarks on hips/thighs, butt, or full body.", values_stretch_style, get_stretch_style, set_stretch_style);
    sdk::register_choice(g5, "vi_body.stretch_amt", "Stretchmarks Strength", "Stretchmark normal-map intensity (0-100%).", values_unit_pct, get_stretch_amt, set_stretch_amt);
    sdk::register_choice(g5, "vi_body.tan_style", "Tanlines Style", "Native chromophore tanline / sunburn silhouette (Bikini, Halter, Tank & Shorts, Crop, Sunburn).", values_tan_style, get_tan_style, set_tan_style);
    sdk::register_choice(g5, "vi_body.tan_amt", "Tanlines Strength", "Tanline / sunburn intensity (0-100%).", values_unit_pct, get_tan_amt, set_tan_amt);
    sdk::register_choice(g5, "vi_body.body_sweat", "Body Sweat", "Native the Xbox title glistening sweat & anatomical Mode 9 sweat sheen (0-100%, updates live).", values_unit_pct, get_body_sweat, set_body_sweat);
    sdk::register_choice(g5, "vi_body.body_oil", "Body Oil", "Native the Xbox title Mode 7 glossy body oil film across torso, arms, legs & light neck/face blend (0-100%, skin only).", values_unit_pct, get_body_oil, set_body_oil);
    sdk::register_choice(g5, "vi_body.facepaint_style", "Facepaint Style", "Native the Xbox title head decoration facepaint (renders cleanly under all native makeup across all 15 styles).", values_facepaint_style, get_facepaint_style, set_facepaint_style);
    sdk::register_choice(g5, "vi_body.facepaint_color", "Facepaint Color", "Live RGB tint override for facepaint (Default, White, Porcelain, Black, Red, Pink, Gold, Green, Cyan, Blue, Purple, Silver).", values_facepaint_color, get_facepaint_color, set_facepaint_color);
    sdk::register_choice(g5, "vi_body.facepaint_finish", "Facepaint Finish", "Smooth cosmetic surface finish for facepaint (Glossy, Wet Gloss, Satin, Matte — zero powdery grain).", values_facepaint_finish, get_facepaint_finish, set_facepaint_finish);
    sdk::register_choice(g5, "vi_body.facepaint_opacity", "Facepaint Opacity", "Native facepaint opacity (0-100%).", values_unit_pct, get_facepaint_opacity, set_facepaint_opacity);
    sdk::register_choice(g5, "vi_body.pubic_style", "Pubic Hair Style", "Native 3D strand pubic hair density (Default, Shaved, Light, Natural, Full Bush).", values_pubic_style, get_pubic_style, set_pubic_style);
    sdk::register_choice(g5, "vi_body.pubic_color", "Pubic Hair Color", "native in-game hair colour set override for pubic hair.", values_hair_color, get_pubic_color, set_pubic_color);
    sdk::register_choice(g5, "vi_body.armpit_style", "Armpit Hair Style", "Native 3D strand armpit hair density (Default, Shaved, Stubble, Light, Regular, Thick).", values_armpit_style, get_armpit_style, set_armpit_style);
    sdk::register_choice(g5, "vi_body.armpit_color", "Armpit Hair Color", "native in-game hair colour set override for armpit hair.", values_hair_color, get_armpit_color, set_armpit_color);

    // Tab 6: VI OBody (Real-Time NPC Switcher & Optional World Auto-Distribution)
    let g6 = "OBody: NPC Switcher";
    sdk::register_switch(g6, "vi_body.obody.on", "Enable OBody NPC Switcher", "Stare at any female NPC and press your keybind to open the native CBBE preset list window.", get_obody_enabled, set_obody_enabled);
    sdk::register_choice(g6, "vi_body.obody.kb", "Keyboard Keybind", "Key to open the live OBody preset list while staring at an NPC (default: O).", values_obody_kb, get_obody_kb, set_obody_kb);
    sdk::register_choice(g6, "vi_body.obody.pad", "Controller Combo", "Controller button combo to open OBody live (default: LB + D-Pad Down).", values_obody_pad, get_obody_pad, set_obody_pad);
    sdk::register_switch(g6, "vi_body.obody.hold", "Hold Targeted NPC Still", "Pause the targeted NPC's walking while you browse CBBE presets so she stays in front of you.", get_obody_hold, set_obody_hold);
    sdk::register_choice(g6, "vi_body.obody.range", "Max Stare Range", "Maximum distance in meters for staring at an NPC to target her.", values_obody_range, get_obody_range, set_obody_range);
    sdk::register_switch(g6, "vi_body.obody.autodist", "World Auto-Distribution (Female NPCs)", "Optional OBody NG style random CBBE preset distribution across spawned female street & club NPCs.", get_obody_autodist, set_obody_autodist);
    sdk::register_choice(g6, "vi_body.obody.clear", "Clear Saved NPC Models", "Step Right to clear all persistent 'Save Preset For This NPC Model' overrides.", values_obody_clear_models, get_obody_clear_models, set_obody_clear_models);

    tracing::info!("vi_body: registered 6 native Pause Menu > Mod Settings tabs (incl. Skin & Hair + OBody)");
}
