//! Shared runtime state: preset store, hot-reload watcher, active per-character presets,
//! and dirty flags that trigger immediate live re-application on all tracked peds.

use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};

use body_core::{
    BodyGender, BodyPreset, BodyStore, CharacterAssignments, CharacterSlot, FacePreset,
    GarmentRefitConfig, LivePreviewPayload, ObodyConfig,
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NpcOverride {
    Preset(String),
    ForceVanilla,
}

#[derive(Clone, Debug)]
struct ObodyLivePreview {
    key: (usize, u32),
    /// `Some(preset)` = live-previewing preset; `None` = live-previewing Vanilla Stock.
    preset: Option<BodyPreset>,
    /// Display slug (empty for Vanilla Stock).
    slug: String,
}

struct RuntimeState {
    store: BodyStore,
    presets: BTreeMap<String, BodyPreset>,
    face_presets: BTreeMap<String, FacePreset>,
    assignments: CharacterAssignments,
    garment_refit: GarmentRefitConfig,
    obody_config: ObodyConfig,
    live_preview: Option<LivePreviewPayload>,
    /// Active in-game Wardrobe Body Studio draft (overrides the target character live while editing in-game!).
    ingame_draft: Option<(CharacterSlot, BodyPreset)>,
    /// Active OBody real-time preview while scrolling the native preset list window.
    obody_preview: Option<ObodyLivePreview>,
    /// Per-instance live OBody overrides keyed by `(ped_ptr, ent_handle)`.
    npc_overrides: HashMap<(usize, u32), NpcOverride>,
    last_fingerprint: u64,
}

static STATE: OnceLock<Mutex<RuntimeState>> = OnceLock::new();
static GENERATION: AtomicU64 = AtomicU64::new(1);
static ENABLED: AtomicBool = AtomicBool::new(true);
static APPLY_TO_NPCS: AtomicBool = AtomicBool::new(true);

fn default_body_root() -> PathBuf {
    if let Ok(p) = std::env::var("VI_BODY_STUDIO_DIR") {
        if !p.trim().is_empty() {
            return PathBuf::from(p);
        }
    }
    let base = std::env::current_exe()
        .ok()
        .and_then(|exe| {
            let dir = exe.parent()?;
            if dir.file_name().is_some_and(|n| n.eq_ignore_ascii_case("bin")) {
                dir.parent().map(PathBuf::from)
            } else {
                Some(dir.to_path_buf())
            }
        })
        .unwrap_or_else(|| PathBuf::from("."));
    base.join("mods").join("body_studio")
}

pub fn init() -> PathBuf {
    let root = default_body_root();
    let store = BodyStore::new(root.clone());
    if let Err(e) = store.ensure_initialized() {
        tracing::warn!("vi_body: store init warning: {e}");
    }
    let presets = store.load_all_presets();
    let face_presets = store.load_all_face_presets();
    let assignments = store.load_assignments();
    let garment_refit = store.load_garment_refit();
    let obody_config = store.load_obody_config();
    let live_preview = store.load_live_preview();
    let fp = store.fingerprint();

    ENABLED.store(assignments.enabled, Ordering::Release);
    APPLY_TO_NPCS.store(assignments.apply_to_npcs, Ordering::Release);

    let _ = STATE.set(Mutex::new(RuntimeState {
        store,
        presets,
        face_presets,
        assignments,
        garment_refit,
        obody_config,
        live_preview,
        ingame_draft: None,
        obody_preview: None,
        npc_overrides: HashMap::new(),
        last_fingerprint: fp,
    }));
    bump_generation();
    root
}

#[inline]
pub fn generation() -> u64 {
    GENERATION.load(Ordering::Acquire)
}

#[inline]
pub fn bump_generation() {
    GENERATION.fetch_add(1, Ordering::AcqRel);
}

#[inline]
pub fn is_enabled() -> bool {
    ENABLED.load(Ordering::Acquire)
}

pub fn set_enabled(on: bool) {
    ENABLED.store(on, Ordering::Release);
    if let Some(m) = STATE.get() {
        let mut st = m.lock().unwrap_or_else(|e| e.into_inner());
        st.assignments.enabled = on;
        let _ = st.store.save_assignments(&st.assignments);
        st.last_fingerprint = st.store.fingerprint();
    }
    bump_generation();
}

#[inline]
pub fn apply_to_npcs() -> bool {
    APPLY_TO_NPCS.load(Ordering::Acquire)
}

pub fn set_apply_to_npcs(on: bool) {
    APPLY_TO_NPCS.store(on, Ordering::Release);
    if let Some(m) = STATE.get() {
        let mut st = m.lock().unwrap_or_else(|e| e.into_inner());
        st.assignments.apply_to_npcs = on;
        let _ = st.store.save_assignments(&st.assignments);
        st.last_fingerprint = st.store.fingerprint();
    }
    bump_generation();
}

/// Polls disk fingerprint (~0.2 ms) to pick up edits from offline `VI-BodySlide-Studio.exe` live!
pub fn poll_hot_reload() -> bool {
    let Some(m) = STATE.get() else { return false };
    let Ok(mut st) = m.try_lock() else { return false };
    let fp = st.store.fingerprint();
    if fp == st.last_fingerprint {
        return false;
    }
    st.last_fingerprint = fp;
    st.presets = st.store.load_all_presets();
    st.face_presets = st.store.load_all_face_presets();
    st.assignments = st.store.load_assignments();
    st.garment_refit = st.store.load_garment_refit();
    st.obody_config = st.store.load_obody_config();
    st.live_preview = st.store.load_live_preview();
    ENABLED.store(st.assignments.enabled, Ordering::Release);
    APPLY_TO_NPCS.store(st.assignments.apply_to_npcs, Ordering::Release);
    bump_generation();
    tracing::info!(
        "vi_body: hot-reloaded {} body presets, {} face presets (live_preview={})",
        st.presets.len(),
        st.face_presets.len(),
        st.live_preview.is_some()
    );
    true
}

pub fn garment_refit() -> GarmentRefitConfig {
    let Some(m) = STATE.get() else {
        return GarmentRefitConfig::default();
    };
    m.lock()
        .map(|st| st.garment_refit.clone())
        .unwrap_or_default()
}

/// Merges a character slot's assigned Body Preset + independent Face Preset.
/// - If both are assigned, starts from the Body Preset and overlays the Face Preset's face fields.
/// - If only a Body Preset is assigned, returns it as-is (100% backward compatible with legacy presets).
/// - If only a Face Preset is assigned (body is Vanilla Stock), returns a stock BodyPreset with
///   the Face Preset's face fields applied so facepaint/lips/eyebrow color still render live.
fn merge_slot_preset(st: &RuntimeState, slot: CharacterSlot, is_male: bool) -> Option<BodyPreset> {
    let body_slug = st.assignments.preset_for(slot);
    let body = (!body_slug.is_empty())
        .then(|| {
            st.presets
                .get(body_slug)
                .filter(|p| p.is_compatible_with_gender(is_male))
                .cloned()
        })
        .flatten();
    let face_slug = st.assignments.face_preset_for(slot);
    let face = (!face_slug.is_empty())
        .then(|| {
            st.face_presets
                .get(face_slug)
                .filter(|f| f.is_compatible_with_gender(is_male))
        })
        .flatten();

    match (body, face) {
        (Some(mut b), Some(f)) => {
            b.apply_face_from(f);
            Some(b)
        }
        (Some(b), None) => Some(b),
        (None, Some(f)) => {
            let mut b = BodyPreset::stock(
                "Vanilla Stock",
                if is_male {
                    BodyGender::Male
                } else {
                    BodyGender::Female
                },
            );
            b.apply_face_from(f);
            Some(b)
        }
        (None, None) => None,
    }
}

/// Resolves the effective `BodyPreset` for a given character slot (`Mandy`, `Vicky`, `Lucia`, `Jason`).
/// Priority: (1) Active in-game Body Studio draft -> (2) Desktop Live Preview -> (3) Assigned Body + Face preset.
pub fn effective_preset(slot: CharacterSlot) -> Option<BodyPreset> {
    if !is_enabled() {
        return None;
    }
    let m = STATE.get()?;
    let st = m.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((draft_slot, ref p)) = st.ingame_draft {
        if draft_slot == slot && p.is_compatible_with(slot) {
            return Some(p.clone());
        }
    }
    if let Some(ref lp) = st.live_preview {
        if lp.active && lp.target == slot && lp.preset.is_compatible_with(slot) {
            return Some(lp.preset.clone());
        }
    }
    merge_slot_preset(&st, slot, slot.is_male())
}

/// Returns `[("", "Vanilla Stock (Off)")]` plus ONLY presets compatible with `slot`'s gender:
/// - `Jason` (male): strictly Male presets (never Female presets).
/// - `Lucia` / `Mandy` / `Vicky` (female): strictly Female presets (never Male presets).
pub fn preset_list_for_slot(slot: CharacterSlot) -> Vec<(String, String)> {
    let mut out = vec![(String::new(), "Vanilla Stock (Off)".to_owned())];
    if let Some(m) = STATE.get() {
        let st = m.lock().unwrap_or_else(|e| e.into_inner());
        for (slug, p) in &st.presets {
            if p.is_compatible_with(slot) {
                out.push((slug.clone(), p.name.clone()));
            }
        }
    }
    out
}

pub fn assigned_slug(slot: CharacterSlot) -> String {
    STATE
        .get()
        .map(|m| {
            let st = m.lock().unwrap_or_else(|e| e.into_inner());
            st.assignments.preset_for(slot).to_owned()
        })
        .unwrap_or_default()
}

pub fn load_preset_by_slug(slug: &str) -> Option<BodyPreset> {
    let m = STATE.get()?;
    let st = m.lock().unwrap_or_else(|e| e.into_inner());
    st.presets.get(slug).cloned()
}

pub fn assign_preset_slug(slot: CharacterSlot, slug: String) {
    if let Some(m) = STATE.get() {
        let mut st = m.lock().unwrap_or_else(|e| e.into_inner());
        if !slug.is_empty() {
            if let Some(p) = st.presets.get(&slug) {
                if !p.is_compatible_with(slot) {
                    tracing::warn!(
                        "vi_body [blocked]: refused incompatible preset {slug:?} ({:?}) for {}",
                        p.gender,
                        slot.display_name()
                    );
                    return;
                }
            }
        }
        st.assignments.set_preset(slot, slug.clone());
        if let Err(e) = st.store.save_assignments(&st.assignments) {
            tracing::warn!("vi_body: failed to save assignments.json: {e}");
        } else {
            tracing::info!("vi_body [saved]: slot={} preset_slug={slug:?}", slot.display_name());
        }
        st.last_fingerprint = st.store.fingerprint();
    }
    bump_generation();
}

pub fn clear_ingame_draft_for(slot: CharacterSlot) {
    if let Some(m) = STATE.get() {
        let mut st = m.lock().unwrap_or_else(|e| e.into_inner());
        if st.ingame_draft.as_ref().is_some_and(|(s, _)| *s == slot) {
            st.ingame_draft = None;
        }
    }
    bump_generation();
}

pub fn set_ingame_draft(draft: Option<(CharacterSlot, BodyPreset)>) {
    if let Some(m) = STATE.get() {
        let mut st = m.lock().unwrap_or_else(|e| e.into_inner());
        st.ingame_draft = draft;
    }
    bump_generation();
}

pub fn get_ingame_draft() -> Option<(CharacterSlot, BodyPreset)> {
    STATE.get().and_then(|m| {
        let st = m.lock().unwrap_or_else(|e| e.into_inner());
        st.ingame_draft.clone()
    })
}

/// Returns `true` if `slug` is one of the built-in starter presets shipped with VICBBE.
pub fn is_starter_slug(slug: &str) -> bool {
    if slug.is_empty() {
        return true;
    }
    body_core::builtin_starter_presets()
        .iter()
        .any(|(s, _)| s == slug)
}

/// Computes the next unused numbered custom preset name for `slot`
/// (e.g. `"Lucia Preset 1"`, `"Lucia Preset 2"`, ...).
#[allow(dead_code)]
pub fn next_new_preset_name(slot: CharacterSlot) -> String {
    let prefix = format!("{} Preset", slot.display_name());
    if let Some(m) = STATE.get() {
        let st = m.lock().unwrap_or_else(|e| e.into_inner());
        for n in 1..=999u32 {
            let candidate = format!("{prefix} {n}");
            let slug = body_core::slugify(&candidate);
            if !st.presets.contains_key(&slug) {
                return candidate;
            }
        }
    }
    format!("{prefix} 1")
}

/// Saves `preset` under `<slug>.json`, assigns it to `slot` as its auto-load preset,
/// and clears any temporary draft override.
pub fn save_and_assign_preset(slot: CharacterSlot, preset: &BodyPreset) -> Result<String, String> {
    let m = STATE.get().ok_or_else(|| "state not initialized".to_owned())?;
    let mut st = m.lock().unwrap_or_else(|e| e.into_inner());
    let mut to_save = preset.clone();
    to_save.gender = if slot.is_male() {
        body_core::BodyGender::Male
    } else {
        body_core::BodyGender::Female
    };
    let slug = body_core::slugify(&to_save.name);
    st.store.save_preset(&slug, &to_save)?;
    st.presets.insert(slug.clone(), to_save);
    st.assignments.set_preset(slot, slug.clone());
    st.store.save_assignments(&st.assignments)?;
    st.last_fingerprint = st.store.fingerprint();
    drop(st);
    bump_generation();
    Ok(slug)
}

/// Sanitizes a user-typed preset name (strips control chars and Scaleform markup tags `< > ~`,
/// collapses whitespace, and caps length at 32 characters).
pub fn sanitize_preset_name(raw: &str) -> String {
    let cleaned: String = raw
        .chars()
        .filter(|&c| !c.is_control() && !matches!(c, '<' | '>' | '~' | '\0'))
        .collect();
    let collapsed = cleaned.split_whitespace().collect::<Vec<_>>().join(" ");
    collapsed.chars().take(32).collect()
}

/// Creates a brand-new custom preset with a user-chosen name (falling back to
/// `"<Character> Preset N"` if empty) from `preset`, writes it to
/// `mods/body_studio/presets/<slug>.json`, adds it to the live preset list,
/// and assigns it as `slot`'s auto-load preset. Never overwrites starter or
/// unrelated existing presets on slug collision (appends ` 2`, ` 3`, ...).
pub fn save_named_new_preset_and_assign(
    slot: CharacterSlot,
    requested_name: &str,
    preset: &BodyPreset,
) -> Result<(String, String), String> {
    let m = STATE.get().ok_or_else(|| "state not initialized".to_owned())?;
    let mut st = m.lock().unwrap_or_else(|e| e.into_inner());

    let clean = sanitize_preset_name(requested_name);
    let base_name = if clean.is_empty() || body_core::slugify(&clean).is_empty() {
        let prefix = format!("{} Preset", slot.display_name());
        let mut fallback = format!("{prefix} 1");
        for n in 1..=999u32 {
            let cand = format!("{prefix} {n}");
            let cand_slug = body_core::slugify(&cand);
            if !st.presets.contains_key(&cand_slug) && !is_starter_slug(&cand_slug) {
                fallback = cand;
                break;
            }
        }
        fallback
    } else {
        clean
    };

    let mut new_name = base_name.clone();
    let mut slug = body_core::slugify(&new_name);
    if is_starter_slug(&slug) || st.presets.contains_key(&slug) {
        for n in 2..=999u32 {
            let cand = format!("{base_name} {n}");
            let cand_slug = body_core::slugify(&cand);
            if !is_starter_slug(&cand_slug) && !st.presets.contains_key(&cand_slug) {
                new_name = cand;
                slug = cand_slug;
                break;
            }
        }
    }

    let mut to_save = preset.clone();
    to_save.name = new_name.clone();
    to_save.author = "Custom (In-Game)".to_owned();
    to_save.gender = if slot.is_male() {
        BodyGender::Male
    } else {
        BodyGender::Female
    };
    if to_save.description.trim().is_empty()
        || to_save.description.starts_with("Neutral baseline")
    {
        to_save.description = format!("Custom body preset created in-game for {}.", slot.display_name());
    }
    st.store.save_preset(&slug, &to_save)?;
    st.presets.insert(slug.clone(), to_save);
    st.assignments.set_preset(slot, slug.clone());
    st.store.save_assignments(&st.assignments)?;
    st.last_fingerprint = st.store.fingerprint();
    drop(st);
    bump_generation();
    Ok((slug, new_name))
}

/// Creates a brand-new numbered custom preset (`"<Character> Preset N"`) from `preset`.
pub fn save_new_preset_and_assign(
    slot: CharacterSlot,
    preset: &BodyPreset,
) -> Result<(String, String), String> {
    save_named_new_preset_and_assign(slot, "", preset)
}

/// Creates a brand-new named custom body preset from `preset`, writes it to
/// `mods/body_studio/presets/<slug>.json`, adds it to the live preset list, and persists the
/// assignment for either a story character (`assignments.json`) or an NPC model (`obody.json`).
/// Never overwrites built-in starter presets or existing presets on slug collision (` 2`, ` 3`, ...).
pub fn save_named_new_preset_for_target(
    story_slot: Option<CharacterSlot>,
    model_key: u64,
    target_label: &str,
    requested_name: &str,
    preset: &BodyPreset,
) -> Result<(String, String), String> {
    let m = STATE.get().ok_or_else(|| "state not initialized".to_owned())?;
    let mut st = m.lock().unwrap_or_else(|e| e.into_inner());

    let clean = sanitize_preset_name(requested_name);
    let base_name = if clean.is_empty() || body_core::slugify(&clean).is_empty() {
        let raw_prefix = story_slot
            .map(|s| s.display_name().to_owned())
            .unwrap_or_else(|| target_label.replace(" (You)", ""));
        let prefix_clean = sanitize_preset_name(&raw_prefix);
        let prefix = if prefix_clean.is_empty() {
            "OBody Preset".to_owned()
        } else {
            format!("{prefix_clean} Preset")
        };
        let mut fallback = format!("{prefix} 1");
        for n in 1..=999u32 {
            let cand = format!("{prefix} {n}");
            let cand_slug = body_core::slugify(&cand);
            if !st.presets.contains_key(&cand_slug) && !is_starter_slug(&cand_slug) {
                fallback = cand;
                break;
            }
        }
        fallback
    } else {
        clean
    };

    let mut new_name = base_name.clone();
    let mut slug = body_core::slugify(&new_name);
    if is_starter_slug(&slug) || st.presets.contains_key(&slug) {
        for n in 2..=999u32 {
            let cand = format!("{base_name} {n}");
            let cand_slug = body_core::slugify(&cand);
            if !is_starter_slug(&cand_slug) && !st.presets.contains_key(&cand_slug) {
                new_name = cand;
                slug = cand_slug;
                break;
            }
        }
    }

    let is_male = story_slot.is_some_and(|s| s.is_male());
    let mut to_save = preset.clone();
    to_save.name = new_name.clone();
    to_save.author = "Custom (OBody)".to_owned();
    to_save.gender = if is_male {
        BodyGender::Male
    } else {
        BodyGender::Female
    };
    if to_save.description.trim().is_empty()
        || to_save.description.starts_with("Neutral baseline")
    {
        to_save.description = format!("Custom body preset saved in-game via VI OBody for {target_label}.");
    }

    st.store.save_preset(&slug, &to_save)?;
    st.presets.insert(slug.clone(), to_save);

    if let Some(slot) = story_slot {
        if st.ingame_draft.as_ref().is_some_and(|(s, _)| *s == slot) {
            st.ingame_draft = None;
        }
        st.assignments.set_preset(slot, slug.clone());
        st.store.save_assignments(&st.assignments)?;
    } else if model_key != 0 {
        st.obody_config.set_preset_for_model(model_key, Some(slug.clone()));
        st.store.save_obody_config(&st.obody_config)?;
    }

    st.last_fingerprint = st.store.fingerprint();
    drop(st);
    bump_generation();
    Ok((slug, new_name))
}

/// Renames a user-created custom preset on disk & in memory (never touches built-in starters),
/// updating all character and OBody assignments cleanly. Returns `(new_slug, final_name)`.
pub fn rename_custom_preset(
    old_slug: &str,
    requested_name: &str,
    slot: CharacterSlot,
    updated_preset: Option<&BodyPreset>,
) -> Result<(String, String), String> {
    if old_slug.is_empty() || is_starter_slug(old_slug) {
        return Err("built-in starter presets cannot be renamed".to_owned());
    }
    let clean = sanitize_preset_name(requested_name);
    if clean.is_empty() || body_core::slugify(&clean).is_empty() {
        return Err("preset name cannot be empty".to_owned());
    }
    let m = STATE.get().ok_or_else(|| "state not initialized".to_owned())?;
    let mut st = m.lock().unwrap_or_else(|e| e.into_inner());
    let mut preset = updated_preset
        .cloned()
        .or_else(|| st.presets.get(old_slug).cloned())
        .ok_or_else(|| format!("preset {old_slug:?} not found"))?;

    let mut new_name = clean.clone();
    let mut new_slug = body_core::slugify(&new_name);
    if is_starter_slug(&new_slug) || (new_slug != old_slug && st.presets.contains_key(&new_slug)) {
        for n in 2..=999u32 {
            let cand = format!("{clean} {n}");
            let cand_slug = body_core::slugify(&cand);
            if !is_starter_slug(&cand_slug)
                && (cand_slug == old_slug || !st.presets.contains_key(&cand_slug))
            {
                new_name = cand;
                new_slug = cand_slug;
                break;
            }
        }
    }

    preset.name = new_name.clone();
    preset.gender = if slot.is_male() {
        BodyGender::Male
    } else {
        BodyGender::Female
    };
    st.store.save_preset(&new_slug, &preset)?;
    st.presets.insert(new_slug.clone(), preset);

    if new_slug != old_slug {
        let _ = st.store.delete_preset(old_slug);
        st.presets.remove(old_slug);
        for s in CharacterSlot::ALL {
            if st.assignments.preset_for(s) == old_slug {
                st.assignments.set_preset(s, new_slug.clone());
            }
        }
        let mut obody_changed = false;
        for val in st.obody_config.npc_model_assignments.values_mut() {
            if val == old_slug {
                *val = new_slug.clone();
                obody_changed = true;
            }
        }
        if obody_changed {
            let _ = st.store.save_obody_config(&st.obody_config);
        }
    }
    st.assignments.set_preset(slot, new_slug.clone());
    st.store.save_assignments(&st.assignments)?;
    st.last_fingerprint = st.store.fingerprint();
    drop(st);
    bump_generation();
    Ok((new_slug, new_name))
}

/// Deletes a user-created custom preset from disk & memory (never deletes built-in starters).
/// Any character or OBody model assigned to `slug` is cleanly reset to Vanilla Stock (`""`).
pub fn delete_custom_preset(slug: &str) -> Result<bool, String> {
    if slug.is_empty() || is_starter_slug(slug) {
        return Ok(false);
    }
    let m = STATE.get().ok_or_else(|| "state not initialized".to_owned())?;
    let mut st = m.lock().unwrap_or_else(|e| e.into_inner());
    if !st.presets.contains_key(slug) {
        return Ok(false);
    }
    st.store.delete_preset(slug)?;
    st.presets.remove(slug);
    let mut assignments_changed = false;
    for slot in CharacterSlot::ALL {
        if st.assignments.preset_for(slot) == slug {
            st.assignments.set_preset(slot, String::new());
            assignments_changed = true;
        }
    }
    if assignments_changed {
        let _ = st.store.save_assignments(&st.assignments);
    }
    let before_models = st.obody_config.npc_model_assignments.len();
    st.obody_config
        .npc_model_assignments
        .retain(|_, v| v != slug);
    if st.obody_config.npc_model_assignments.len() != before_models {
        let _ = st.store.save_obody_config(&st.obody_config);
    }
    st.last_fingerprint = st.store.fingerprint();
    drop(st);
    bump_generation();
    Ok(true)
}

// =================================================================================================
// Independent Face Presets (`mods/body_studio/face_presets/<slug>.json`)
// =================================================================================================

/// Returns `[("", "None (Keep Current)")]` plus ONLY Face Presets compatible with `slot`'s gender.
pub fn face_preset_list_for_slot(slot: CharacterSlot) -> Vec<(String, String)> {
    let mut out = vec![(String::new(), "None (Keep Current)".to_owned())];
    if let Some(m) = STATE.get() {
        let st = m.lock().unwrap_or_else(|e| e.into_inner());
        for (slug, fp) in &st.face_presets {
            if fp.is_compatible_with(slot) {
                out.push((slug.clone(), fp.name.clone()));
            }
        }
    }
    out
}

pub fn assigned_face_slug(slot: CharacterSlot) -> String {
    STATE
        .get()
        .map(|m| {
            let st = m.lock().unwrap_or_else(|e| e.into_inner());
            st.assignments.face_preset_for(slot).to_owned()
        })
        .unwrap_or_default()
}

pub fn load_face_preset_by_slug(slug: &str) -> Option<FacePreset> {
    if slug.is_empty() {
        return None;
    }
    let m = STATE.get()?;
    let st = m.lock().unwrap_or_else(|e| e.into_inner());
    st.face_presets.get(slug).cloned()
}

pub fn assign_face_preset_slug(slot: CharacterSlot, slug: String) {
    if let Some(m) = STATE.get() {
        let mut st = m.lock().unwrap_or_else(|e| e.into_inner());
        if !slug.is_empty() {
            if let Some(fp) = st.face_presets.get(&slug) {
                if !fp.is_compatible_with(slot) {
                    tracing::warn!(
                        "vi_body [blocked]: refused incompatible face preset {slug:?} ({:?}) for {}",
                        fp.gender,
                        slot.display_name()
                    );
                    return;
                }
            }
        }
        st.assignments.set_face_preset(slot, slug.clone());
        if let Err(e) = st.store.save_assignments(&st.assignments) {
            tracing::warn!("vi_body: failed to save assignments.json: {e}");
        } else {
            tracing::info!(
                "vi_body [saved]: slot={} face_preset_slug={slug:?}",
                slot.display_name()
            );
        }
        st.last_fingerprint = st.store.fingerprint();
    }
    bump_generation();
}

/// Saves `face` under `face_presets/<slug>.json` and assigns it to `slot` as its auto-load Face Preset.
pub fn save_and_assign_face_preset(slot: CharacterSlot, face: &FacePreset) -> Result<String, String> {
    let m = STATE.get().ok_or_else(|| "state not initialized".to_owned())?;
    let mut st = m.lock().unwrap_or_else(|e| e.into_inner());
    let mut to_save = face.clone();
    to_save.gender = if slot.is_male() {
        BodyGender::Male
    } else {
        BodyGender::Female
    };
    let slug = body_core::slugify(&to_save.name);
    st.store.save_face_preset(&slug, &to_save)?;
    st.face_presets.insert(slug.clone(), to_save);
    st.assignments.set_face_preset(slot, slug.clone());
    st.store.save_assignments(&st.assignments)?;
    st.last_fingerprint = st.store.fingerprint();
    drop(st);
    bump_generation();
    Ok(slug)
}

/// Creates a brand-new named Face Preset (falling back to `"<Character> Face N"` if empty),
/// writes it to `mods/body_studio/face_presets/<slug>.json`, and assigns it to `slot`.
pub fn save_named_new_face_preset_and_assign(
    slot: CharacterSlot,
    requested_name: &str,
    face: &FacePreset,
) -> Result<(String, String), String> {
    let m = STATE.get().ok_or_else(|| "state not initialized".to_owned())?;
    let mut st = m.lock().unwrap_or_else(|e| e.into_inner());

    let clean = sanitize_preset_name(requested_name);
    let base_name = if clean.is_empty() || body_core::slugify(&clean).is_empty() {
        let prefix = format!("{} Face", slot.display_name());
        let mut fallback = format!("{prefix} 1");
        for n in 1..=999u32 {
            let cand = format!("{prefix} {n}");
            let cand_slug = body_core::slugify(&cand);
            if !st.face_presets.contains_key(&cand_slug) {
                fallback = cand;
                break;
            }
        }
        fallback
    } else {
        clean
    };

    let mut new_name = base_name.clone();
    let mut slug = body_core::slugify(&new_name);
    if st.face_presets.contains_key(&slug) {
        for n in 2..=999u32 {
            let cand = format!("{base_name} {n}");
            let cand_slug = body_core::slugify(&cand);
            if !st.face_presets.contains_key(&cand_slug) {
                new_name = cand;
                slug = cand_slug;
                break;
            }
        }
    }

    let mut to_save = face.clone();
    to_save.name = new_name.clone();
    to_save.author = "Custom (In-Game)".to_owned();
    to_save.gender = if slot.is_male() {
        BodyGender::Male
    } else {
        BodyGender::Female
    };
    if to_save.description.trim().is_empty() {
        to_save.description = format!("Custom face preset created in-game for {}.", slot.display_name());
    }
    st.store.save_face_preset(&slug, &to_save)?;
    st.face_presets.insert(slug.clone(), to_save);
    st.assignments.set_face_preset(slot, slug.clone());
    st.store.save_assignments(&st.assignments)?;
    st.last_fingerprint = st.store.fingerprint();
    drop(st);
    bump_generation();
    Ok((slug, new_name))
}

/// Renames an existing Face Preset on disk & in memory, updating all character face assignments.
pub fn rename_face_preset(
    old_slug: &str,
    requested_name: &str,
    slot: CharacterSlot,
    updated_face: Option<&FacePreset>,
) -> Result<(String, String), String> {
    if old_slug.is_empty() {
        return Err("no face preset selected".to_owned());
    }
    let clean = sanitize_preset_name(requested_name);
    if clean.is_empty() || body_core::slugify(&clean).is_empty() {
        return Err("face preset name cannot be empty".to_owned());
    }
    let m = STATE.get().ok_or_else(|| "state not initialized".to_owned())?;
    let mut st = m.lock().unwrap_or_else(|e| e.into_inner());
    let mut face = updated_face
        .cloned()
        .or_else(|| st.face_presets.get(old_slug).cloned())
        .ok_or_else(|| format!("face preset {old_slug:?} not found"))?;

    let mut new_name = clean.clone();
    let mut new_slug = body_core::slugify(&new_name);
    if new_slug != old_slug && st.face_presets.contains_key(&new_slug) {
        for n in 2..=999u32 {
            let cand = format!("{clean} {n}");
            let cand_slug = body_core::slugify(&cand);
            if cand_slug == old_slug || !st.face_presets.contains_key(&cand_slug) {
                new_name = cand;
                new_slug = cand_slug;
                break;
            }
        }
    }

    face.name = new_name.clone();
    face.gender = if slot.is_male() {
        BodyGender::Male
    } else {
        BodyGender::Female
    };
    st.store.save_face_preset(&new_slug, &face)?;
    st.face_presets.insert(new_slug.clone(), face);

    if new_slug != old_slug {
        let _ = st.store.delete_face_preset(old_slug);
        st.face_presets.remove(old_slug);
        for s in CharacterSlot::ALL {
            if st.assignments.face_preset_for(s) == old_slug {
                st.assignments.set_face_preset(s, new_slug.clone());
            }
        }
    }
    st.assignments.set_face_preset(slot, new_slug.clone());
    st.store.save_assignments(&st.assignments)?;
    st.last_fingerprint = st.store.fingerprint();
    drop(st);
    bump_generation();
    Ok((new_slug, new_name))
}

/// Deletes a custom Face Preset from disk & memory, clearing any character assignments to it.
pub fn delete_face_preset(slug: &str) -> Result<bool, String> {
    if slug.is_empty() {
        return Ok(false);
    }
    let m = STATE.get().ok_or_else(|| "state not initialized".to_owned())?;
    let mut st = m.lock().unwrap_or_else(|e| e.into_inner());
    if !st.face_presets.contains_key(slug) {
        return Ok(false);
    }
    st.store.delete_face_preset(slug)?;
    st.face_presets.remove(slug);
    let mut assignments_changed = false;
    for slot in CharacterSlot::ALL {
        if st.assignments.face_preset_for(slot) == slug {
            st.assignments.set_face_preset(slot, String::new());
            assignments_changed = true;
        }
    }
    if assignments_changed {
        let _ = st.store.save_assignments(&st.assignments);
    }
    st.last_fingerprint = st.store.fingerprint();
    drop(st);
    bump_generation();
    Ok(true)
}

// =================================================================================================
// OBody Real-Time NPC Switcher & World Auto-Distribution State
// =================================================================================================

pub fn obody_config() -> ObodyConfig {
    let Some(m) = STATE.get() else {
        return ObodyConfig::default();
    };
    m.lock()
        .map(|st| st.obody_config.clone())
        .unwrap_or_default()
}

pub fn update_obody_config(mut f: impl FnMut(&mut ObodyConfig)) {
    if let Some(m) = STATE.get() {
        let mut st = m.lock().unwrap_or_else(|e| e.into_inner());
        f(&mut st.obody_config);
        if let Err(e) = st.store.save_obody_config(&st.obody_config) {
            tracing::warn!("vi_body: failed to save obody.json: {e}");
        }
        st.last_fingerprint = st.store.fingerprint();
    }
    bump_generation();
}

/// Lists all installed female-compatible CBBE presets `(slug, display_name)` sorted alphabetically.
pub fn female_preset_list() -> Vec<(String, String)> {
    let mut out = Vec::new();
    if let Some(m) = STATE.get() {
        let st = m.lock().unwrap_or_else(|e| e.into_inner());
        for (slug, p) in &st.presets {
            if p.is_compatible_with_gender(false) {
                out.push((slug.clone(), p.name.clone()));
            }
        }
    }
    out
}

/// Deterministic SplitMix64 selection for OBody World Auto-Distribution across installed female presets.
pub fn pick_auto_distribute_slug(
    handle: u32,
    model_key: u64,
    presets: &BTreeMap<String, BodyPreset>,
    blacklist: &[String],
) -> Option<String> {
    let eligible: Vec<&String> = presets
        .iter()
        .filter(|(slug, p)| {
            p.is_compatible_with_gender(false)
                && !p.is_vanilla_passthrough()
                && !blacklist.iter().any(|b| b.eq_ignore_ascii_case(slug))
        })
        .map(|(slug, _)| slug)
        .collect();
    if eligible.is_empty() {
        return None;
    }
    let mut z = model_key ^ ((handle as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15));
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^= z >> 31;
    let idx = (z as usize) % eligible.len();
    Some(eligible[idx].clone())
}

/// Sets or clears the live OBody preview while browsing the native preset list window.
#[allow(dead_code)]
pub fn set_obody_preview(key: (usize, u32), slug: Option<&str>) {
    if let Some(m) = STATE.get() {
        let mut st = m.lock().unwrap_or_else(|e| e.into_inner());
        let (preset, slug_str) = match slug {
            Some(s) if !s.is_empty() => (st.presets.get(s).cloned(), s.to_owned()),
            _ => (None, String::new()),
        };
        st.obody_preview = Some(ObodyLivePreview {
            key,
            preset,
            slug: slug_str,
        });
    }
    bump_generation();
}

pub fn clear_obody_preview() {
    let changed = if let Some(m) = STATE.get() {
        let mut st = m.lock().unwrap_or_else(|e| e.into_inner());
        st.obody_preview.take().is_some()
    } else {
        false
    };
    if changed {
        bump_generation();
    }
}

/// Commits a per-instance live OBody override (`Some(slug)` = preset, `None` = explicit Vanilla Stock).
pub fn set_npc_instance_override(key: (usize, u32), slug: Option<String>) {
    if let Some(m) = STATE.get() {
        let mut st = m.lock().unwrap_or_else(|e| e.into_inner());
        match slug {
            Some(s) if !s.is_empty() => {
                st.npc_overrides.insert(key, NpcOverride::Preset(s));
            }
            _ => {
                st.npc_overrides.insert(key, NpcOverride::ForceVanilla);
            }
        }
    }
    bump_generation();
}

#[allow(dead_code)]
pub fn get_npc_instance_override(key: (usize, u32)) -> Option<NpcOverride> {
    STATE.get().and_then(|m| {
        let st = m.lock().unwrap_or_else(|e| e.into_inner());
        st.npc_overrides.get(&key).cloned()
    })
}

pub fn restore_npc_instance_override(key: (usize, u32), prev: Option<NpcOverride>) {
    if let Some(m) = STATE.get() {
        let mut st = m.lock().unwrap_or_else(|e| e.into_inner());
        match prev {
            Some(v) => {
                st.npc_overrides.insert(key, v);
            }
            None => {
                st.npc_overrides.remove(&key);
            }
        }
    }
    bump_generation();
}

/// Removes stale per-instance overrides for despawned NPCs.
pub fn retain_live_npc_overrides(live_keys: &[(usize, u32)]) {
    if let Some(m) = STATE.get() {
        if let Ok(mut st) = m.try_lock() {
            if !st.npc_overrides.is_empty() {
                st.npc_overrides.retain(|k, _| live_keys.contains(k));
            }
        }
    }
}

/// Persists a preset slug for a model (`CharacterSlot` for Lucia/Mandy/Vicky/Jason, or `obody.json`
/// `npc_model_assignments` keyed by `model_key64` for strippers and ambient archetypes).
pub fn save_preset_for_target(
    story_slot: Option<CharacterSlot>,
    model_key: u64,
    slug: Option<String>,
) {
    if let Some(slot) = story_slot {
        clear_ingame_draft_for(slot);
        assign_preset_slug(slot, slug.unwrap_or_default());
        return;
    }
    if model_key != 0 {
        update_obody_config(|cfg| cfg.set_preset_for_model(model_key, slug.clone()));
    }
}

/// Returns the currently active preset slug (or `""` for Vanilla Stock) for display in the OBody UI.
pub fn active_slug_for_ped(
    ped: usize,
    handle: u32,
    model_key: u64,
    is_male: bool,
    is_player: bool,
    story_slot: Option<CharacterSlot>,
) -> String {
    let Some(m) = STATE.get() else {
        return String::new();
    };
    let st = m.lock().unwrap_or_else(|e| e.into_inner());
    let key = (ped, handle);
    if let Some(ref pv) = st.obody_preview {
        if pv.key == key {
            return pv.slug.clone();
        }
    }
    if let Some(ov) = st.npc_overrides.get(&key) {
        return match ov {
            NpcOverride::Preset(s) => s.clone(),
            NpcOverride::ForceVanilla => String::new(),
        };
    }
    if let Some(slot) = story_slot {
        let s = st.assignments.preset_for(slot);
        if !s.is_empty()
            && st
                .presets
                .get(s)
                .is_some_and(|p| p.is_compatible_with_gender(is_male))
        {
            return s.to_owned();
        }
    }
    if let Some(s) = st.obody_config.preset_for_model(model_key) {
        if st
            .presets
            .get(s)
            .is_some_and(|p| p.is_compatible_with_gender(is_male))
        {
            return s.to_owned();
        }
    }
    if !is_male && !is_player && story_slot.is_none() && st.obody_config.auto_distribute {
        if let Some(s) = pick_auto_distribute_slug(
            handle,
            model_key,
            &st.presets,
            &st.obody_config.auto_distribute_blacklist,
        ) {
            return s;
        }
    }
    String::new()
}

/// Returns the saved/persistent preset slug for a model/character (ignoring transient per-instance overrides).
pub fn saved_slug_for_target(story_slot: Option<CharacterSlot>, model_key: u64) -> String {
    let Some(m) = STATE.get() else {
        return String::new();
    };
    let st = m.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(slot) = story_slot {
        return st.assignments.preset_for(slot).to_owned();
    }
    st.obody_config
        .preset_for_model(model_key)
        .unwrap_or("")
        .to_owned()
}

/// Resolves the effective `BodyPreset` for ANY live humanoid ped (protagonist, story NPC, stripper, or ambient NPC).
/// Enforces strict male/female preset isolation across every precedence tier:
/// 1. Active OBody live preview (while scrolling the native OBody window)
/// 2. Active Wardrobe Body Studio draft / Desktop Live Preview (for story slots)
/// 3. Per-instance OBody override (`(ped, handle)`)
/// 4. Story character assignment (`assignments.json`)
/// 5. Persistent NPC model assignment (`obody.json` -> `npc_model_assignments`)
/// 6. Optional OBody World Auto-Distribution (ambient female NPCs when enabled)
pub fn effective_preset_for_ped(
    ped: usize,
    handle: u32,
    model_key: u64,
    is_male: bool,
    is_player: bool,
    story_slot: Option<CharacterSlot>,
) -> Option<BodyPreset> {
    if !is_enabled() {
        return None;
    }
    let m = STATE.get()?;
    let st = m.lock().unwrap_or_else(|e| e.into_inner());
    let key = (ped, handle);

    // 1. OBody live preview wins immediately on the targeted ped.
    if let Some(ref pv) = st.obody_preview {
        if pv.key == key {
            return pv
                .preset
                .clone()
                .filter(|p| p.is_compatible_with_gender(is_male) && !p.is_vanilla_passthrough());
        }
    }

    // 2. Wardrobe Body Studio draft & Desktop Live Preview for story slots.
    if let Some(slot) = story_slot {
        if let Some((draft_slot, ref p)) = st.ingame_draft {
            if draft_slot == slot && p.is_compatible_with_gender(is_male) {
                return (!p.is_vanilla_passthrough()).then(|| p.clone());
            }
        }
        if let Some(ref lp) = st.live_preview {
            if lp.active && lp.target == slot && lp.preset.is_compatible_with_gender(is_male) {
                return (!lp.preset.is_vanilla_passthrough()).then(|| lp.preset.clone());
            }
        }
    }

    // 3. Explicit per-instance OBody override (always respected even if global `apply_to_npcs` is off).
    if let Some(ov) = st.npc_overrides.get(&key) {
        return match ov {
            NpcOverride::Preset(slug) => st
                .presets
                .get(slug)
                .filter(|p| p.is_compatible_with_gender(is_male) && !p.is_vanilla_passthrough())
                .cloned(),
            NpcOverride::ForceVanilla => None,
        };
    }

    if !is_player && !apply_to_npcs() {
        return None;
    }

    // 4. Story character assignment (`assignments.json` -> merged Body + Face preset).
    if let Some(slot) = story_slot {
        if let Some(merged) = merge_slot_preset(&st, slot, is_male) {
            if !merged.is_vanilla_passthrough() {
                return Some(merged);
            }
        }
    }

    // 5. Persistent NPC model assignment (`obody.json` -> `npc_model_assignments`).
    if model_key != 0 {
        if let Some(slug) = st.obody_config.preset_for_model(model_key) {
            return st
                .presets
                .get(slug)
                .filter(|p| p.is_compatible_with_gender(is_male) && !p.is_vanilla_passthrough())
                .cloned();
        }
    }

    // 6. Optional OBody World Auto-Distribution onto spawned ambient female NPCs.
    if !is_male && !is_player && story_slot.is_none() && st.obody_config.auto_distribute {
        if let Some(slug) = pick_auto_distribute_slug(
            handle,
            model_key,
            &st.presets,
            &st.obody_config.auto_distribute_blacklist,
        ) {
            return st
                .presets
                .get(&slug)
                .filter(|p| p.is_compatible_with_gender(false) && !p.is_vanilla_passthrough())
                .cloned();
        }
    }

    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pick_auto_distribute_is_deterministic_and_respects_blacklist() {
        let mut presets = BTreeMap::new();
        let mut curvy = BodyPreset::stock("Curvy", BodyGender::Female);
        curvy.set_morph("gcbreasts", 0.7);
        let mut athletic = BodyPreset::stock("Athletic", BodyGender::Female);
        athletic.set_morph("gcmusclebelly", 0.8);
        let male = BodyPreset::stock("MaleOnly", BodyGender::Male);
        let vanilla = BodyPreset::stock("Vanilla", BodyGender::Female);

        presets.insert("curvy".to_owned(), curvy);
        presets.insert("athletic".to_owned(), athletic);
        presets.insert("male_only".to_owned(), male);
        presets.insert("vanilla".to_owned(), vanilla);

        let p1 = pick_auto_distribute_slug(42, 0x1234_5678, &presets, &[]);
        let p2 = pick_auto_distribute_slug(42, 0x1234_5678, &presets, &[]);
        assert_eq!(p1, p2);
        assert!(matches!(p1.as_deref(), Some("curvy" | "athletic")));

        let only_athletic =
            pick_auto_distribute_slug(42, 0x1234_5678, &presets, &["curvy".to_owned()]);
        assert_eq!(only_athletic.as_deref(), Some("athletic"));

        let none_left = pick_auto_distribute_slug(
            42,
            0x1234_5678,
            &presets,
            &["curvy".to_owned(), "athletic".to_owned()],
        );
        assert_eq!(none_left, None);
    }
}
