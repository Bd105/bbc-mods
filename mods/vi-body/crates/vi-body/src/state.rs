//! Shared runtime state: preset store, hot-reload watcher, active per-character presets,
//! and dirty flags that trigger immediate live re-application on all tracked peds.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};

use body_core::{
    BodyPreset, BodyStore, CharacterAssignments, CharacterSlot, GarmentRefitConfig,
    LivePreviewPayload,
};

struct RuntimeState {
    store: BodyStore,
    presets: BTreeMap<String, BodyPreset>,
    assignments: CharacterAssignments,
    garment_refit: GarmentRefitConfig,
    live_preview: Option<LivePreviewPayload>,
    /// Active in-game studio draft (overrides the target character live while editing in-game!).
    ingame_draft: Option<(CharacterSlot, BodyPreset)>,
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
    let assignments = store.load_assignments();
    let garment_refit = store.load_garment_refit();
    let live_preview = store.load_live_preview();
    let fp = store.fingerprint();

    ENABLED.store(assignments.enabled, Ordering::Release);
    APPLY_TO_NPCS.store(assignments.apply_to_npcs, Ordering::Release);

    let _ = STATE.set(Mutex::new(RuntimeState {
        store,
        presets,
        assignments,
        garment_refit,
        live_preview,
        ingame_draft: None,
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
    st.assignments = st.store.load_assignments();
    st.garment_refit = st.store.load_garment_refit();
    st.live_preview = st.store.load_live_preview();
    ENABLED.store(st.assignments.enabled, Ordering::Release);
    APPLY_TO_NPCS.store(st.assignments.apply_to_npcs, Ordering::Release);
    bump_generation();
    tracing::info!(
        "vi_body: hot-reloaded {} presets (live_preview={})",
        st.presets.len(),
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

/// Resolves the effective `BodyPreset` for a given character slot (`Mandy`, `Vicky`, `Lucia`, `Jason`).
/// Priority: (1) Active in-game Body Studio draft -> (2) Desktop Live Preview -> (3) Assigned preset.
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
    let slug = st.assignments.preset_for(slot);
    if slug.is_empty() {
        return None;
    }
    st.presets
        .get(slug)
        .filter(|p| p.is_compatible_with(slot))
        .cloned()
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

/// Creates a brand-new numbered custom preset (`"<Character> Preset N"`) from `preset`,
/// writes it to `mods/body_studio/presets/<slug>.json`, adds it to the live preset list,
/// and assigns it as `slot`'s auto-load preset. Returns `(slug, display_name)`.
pub fn save_new_preset_and_assign(
    slot: CharacterSlot,
    preset: &BodyPreset,
) -> Result<(String, String), String> {
    let m = STATE.get().ok_or_else(|| "state not initialized".to_owned())?;
    let mut st = m.lock().unwrap_or_else(|e| e.into_inner());
    let prefix = format!("{} Preset", slot.display_name());
    let mut new_name = format!("{prefix} 1");
    for n in 1..=999u32 {
        let candidate = format!("{prefix} {n}");
        let cand_slug = body_core::slugify(&candidate);
        if !st.presets.contains_key(&cand_slug) {
            new_name = candidate;
            break;
        }
    }
    let slug = body_core::slugify(&new_name);
    let mut to_save = preset.clone();
    to_save.name = new_name.clone();
    to_save.author = "Custom (In-Game)".to_owned();
    to_save.gender = if slot.is_male() {
        body_core::BodyGender::Male
    } else {
        body_core::BodyGender::Female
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

/// Deletes a user-created custom preset from disk & memory (never deletes built-in starters).
/// Any character assigned to `slug` is cleanly reset to Vanilla Stock (`""`).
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
    st.last_fingerprint = st.store.fingerprint();
    drop(st);
    bump_generation();
    Ok(true)
}
