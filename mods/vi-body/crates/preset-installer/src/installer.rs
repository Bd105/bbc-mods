//! Non-destructive / additive preset importer & VODKA/LARP store auto-detection.
//!
//! Guarantees:
//! - Existing installed presets in `mods/body_studio/presets/` are NEVER wiped on import.
//! - Existing `assignments.json` is NEVER overwritten during import.
//! - Built-in female starter presets are only seeded when the presets folder is completely empty.
//! - Supports `.xml` (CBBE / 3BA / BHUNP / UNP / HIMBO / OBody), `.zip` (Nexus Mods archives),
//!   `.json` (VI Body presets), and folders (recursive OBody preset packs).

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

use body_core::cbbe_import::{self, WeightTarget};
use body_core::{BodyPreset, BodyStore, CharacterAssignments, builtin_starter_presets, slugify};
use serde::{Deserialize, Serialize};

use crate::zip_xml;

#[derive(Clone, Debug, Default)]
pub struct ImportReport {
    pub added: usize,
    pub updated: usize,
    pub skipped_identical: usize,
    pub seeded_starters: usize,
    pub errors: Vec<String>,
    pub imported_slugs: Vec<String>,
}

impl ImportReport {
    pub fn summary_line(&self, total_installed: usize) -> String {
        let mut parts = Vec::new();
        if self.seeded_starters > 0 {
            parts.push(format!("initialized {} starter preset(s)", self.seeded_starters));
        }
        if self.added > 0 {
            parts.push(format!("added {} new preset(s)", self.added));
        }
        if self.updated > 0 {
            parts.push(format!("updated {} matching preset(s)", self.updated));
        }
        if self.skipped_identical > 0 {
            parts.push(format!("{} already installed", self.skipped_identical));
        }
        if parts.is_empty() {
            if self.errors.is_empty() {
                "No presets found in the selected file(s).".to_string()
            } else {
                format!("Import failed: {}", self.errors[0])
            }
        } else {
            format!(
                "{} ({} total installed — existing presets preserved).",
                parts.join(", "),
                total_installed
            )
        }
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct InstallerConfig {
    pub last_store_dir: Option<PathBuf>,
}

fn config_path() -> Option<PathBuf> {
    let base = std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .or_else(|| std::env::current_exe().ok().and_then(|p| p.parent().map(PathBuf::from)))?;
    Some(base.join("VI-Body-Preset-Installer").join("config.json"))
}

pub fn load_config() -> InstallerConfig {
    config_path()
        .and_then(|p| fs::read_to_string(p).ok())
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

pub fn save_config(cfg: &InstallerConfig) {
    if let Some(p) = config_path() {
        if let Some(parent) = p.parent() {
            let _ = fs::create_dir_all(parent);
        }
        if let Ok(json) = serde_json::to_string_pretty(cfg) {
            let _ = fs::write(p, json);
        }
    }
}

/// Resolves any user-picked folder (VODKA root, LARP root, `mods/`, or `mods/body_studio/`)
/// into the canonical `mods/body_studio` directory.
pub fn resolve_store_dir(picked: &Path) -> PathBuf {
    let name = picked
        .file_name()
        .map(|s| s.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    if name == "body_studio" || picked.join("presets").is_dir() || picked.join("assignments.json").is_file() {
        return picked.to_path_buf();
    }
    if name == "mods" || picked.join("vi_body.dll").is_file() {
        return picked.join("body_studio");
    }
    picked.join("mods").join("body_studio")
}

/// Returns `true` if `vi_body.dll` is present next to this `body_studio` directory.
pub fn has_vi_body_dll(store_dir: &Path) -> bool {
    store_dir
        .parent()
        .is_some_and(|mods| mods.join("vi_body.dll").is_file())
}

/// Returns a friendly label (`"VODKA"`, `"LARP"`, or `"Custom"`) for the detected game root.
pub fn detect_launcher_kind(store_dir: &Path) -> &'static str {
    let root = store_dir.parent().and_then(Path::parent);
    if let Some(r) = root {
        if r.join("vodka.exe").is_file() || r.join("vodka-launcher.exe").is_file() {
            return "VODKA";
        }
        if r.join("larp.exe").is_file() || r.join("bin").join("larp.exe").is_file() {
            return "LARP";
        }
    }
    "Custom Folder"
}

/// Attempts to automatically locate the user's VODKA or LARP `mods/body_studio` folder.
pub fn detect_default_store_dir() -> Option<PathBuf> {
    let cfg = load_config();
    if let Some(saved) = cfg.last_store_dir {
        if saved.exists() || saved.parent().is_some_and(Path::exists) {
            return Some(saved);
        }
    }

    let mut candidates = Vec::new();
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            candidates.push(dir.join("mods").join("body_studio"));
            candidates.push(dir.join("body_studio"));
            if let Some(parent) = dir.parent() {
                candidates.push(parent.join("mods").join("body_studio"));
            }
            if dir.join("vodka.exe").is_file() || dir.join("larp.exe").is_file() {
                return Some(dir.join("mods").join("body_studio"));
            }
        }
    }
    if let Ok(cwd) = std::env::current_dir() {
        candidates.push(cwd.join("mods").join("body_studio"));
        candidates.push(cwd.join("test-builds").join("vodka-body-studio-test").join("mods").join("body_studio"));
    }

    // Prefer a candidate that already has `vi_body.dll` or `body_studio`.
    for c in &candidates {
        if has_vi_body_dll(c) || c.join("presets").is_dir() {
            return Some(c.clone());
        }
    }
    for c in candidates {
        if c.parent().is_some_and(Path::is_dir) {
            return Some(c);
        }
    }
    None
}

/// Seeds built-in starter presets ONLY if the target store has ZERO presets installed.
/// Never touches existing presets or existing `assignments.json`.
pub fn ensure_starters_if_empty(store: &BodyStore) -> Result<usize, String> {
    fs::create_dir_all(store.presets_dir()).map_err(|e| format!("create presets dir: {e}"))?;
    let mut seeded = 0usize;
    if store.list_preset_slugs().is_empty() {
        for (slug, preset) in builtin_starter_presets() {
            store.save_preset(&slug, &preset)?;
            seeded += 1;
        }
    }
    if !store.assignments_path().is_file() {
        store.save_assignments(&CharacterAssignments::default())?;
    }
    Ok(seeded)
}

fn collect_input_files(path: &Path, out: &mut Vec<PathBuf>) {
    if path.is_file() {
        out.push(path.to_path_buf());
    } else if path.is_dir() {
        let Ok(rd) = fs::read_dir(path) else {
            return;
        };
        let mut entries: Vec<PathBuf> = rd.flatten().map(|e| e.path()).collect();
        entries.sort();
        for p in entries {
            if p.is_dir() {
                collect_input_files(&p, out);
            } else if p.is_file() {
                let ext = p
                    .extension()
                    .map(|e| e.to_string_lossy().to_ascii_lowercase())
                    .unwrap_or_default();
                if matches!(ext.as_str(), "xml" | "zip" | "json") {
                    out.push(p);
                }
            }
        }
    }
}

fn parse_presets_from_file(
    path: &Path,
    weight: WeightTarget,
    out: &mut Vec<(String, BodyPreset)>,
    errors: &mut Vec<String>,
) {
    let ext = path
        .extension()
        .map(|e| e.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();

    match ext.as_str() {
        "xml" => {
            if zip_xml::is_fomod_xml(&path.to_string_lossy()) {
                return;
            }
            match fs::read(path) {
                Ok(bytes) => {
                    let text = zip_xml::decode_text_bytes(&bytes);
                    match cbbe_import::import_xml_str(&text, weight) {
                        Ok(list) => {
                            for item in list {
                                out.push((item.slug, item.preset));
                            }
                        }
                        Err(e) => errors.push(format!(
                            "{}: {e}",
                            path.file_name().unwrap_or_default().to_string_lossy()
                        )),
                    }
                }
                Err(e) => errors.push(format!("{}: {e}", path.display())),
            }
        }
        "json" => match fs::read(path) {
            Ok(bytes) => {
                let text = zip_xml::decode_text_bytes(&bytes);
                match serde_json::from_str::<BodyPreset>(&text) {
                    Ok(preset)
                        if !preset.name.trim().is_empty()
                            && (!preset.morphs.is_empty() || !preset.bones.is_neutral()) =>
                    {
                        let slug = slugify(&preset.name);
                        out.push((slug, preset));
                    }
                    Ok(_) => errors.push(format!(
                        "{}: JSON file is not a VI Body preset (missing name/morphs)",
                        path.file_name().unwrap_or_default().to_string_lossy()
                    )),
                    Err(e) => errors.push(format!(
                        "{}: invalid JSON preset ({e})",
                        path.file_name().unwrap_or_default().to_string_lossy()
                    )),
                }
            }
            Err(e) => errors.push(format!("{}: {e}", path.display())),
        },
        "zip" => match zip_xml::extract_preset_texts_from_zip(path) {
            Ok((xmls, jsons)) => {
                let before = out.len();
                for entry in xmls {
                    if let Ok(list) = cbbe_import::import_xml_str(&entry.text, weight) {
                        for item in list {
                            out.push((item.slug, item.preset));
                        }
                    }
                }
                for entry in jsons {
                    if let Ok(preset) = serde_json::from_str::<BodyPreset>(&entry.text) {
                        if !preset.name.trim().is_empty()
                            && (!preset.morphs.is_empty() || !preset.bones.is_neutral())
                        {
                            let slug = slugify(&preset.name);
                            out.push((slug, preset));
                        }
                    }
                }
                if out.len() == before {
                    errors.push(format!(
                        "{}: no CBBE/BodySlide .xml or VI Body .json presets found inside .zip",
                        path.file_name().unwrap_or_default().to_string_lossy()
                    ));
                }
            }
            Err(e) => errors.push(format!(
                "{}: {e}",
                path.file_name().unwrap_or_default().to_string_lossy()
            )),
        },
        _ => errors.push(format!(
            "{}: unsupported file type (use .xml, .zip, .json, or a folder)",
            path.file_name().unwrap_or_default().to_string_lossy()
        )),
    }
}

/// Strictly additive import: preserves all existing presets and character assignments.
/// Only seeds starter presets if the folder currently has 0 presets.
pub fn import_paths_additive(
    store: &BodyStore,
    paths: &[PathBuf],
    weight: WeightTarget,
    update_existing: bool,
) -> ImportReport {
    let mut report = ImportReport::default();

    match ensure_starters_if_empty(store) {
        Ok(seeded) => report.seeded_starters = seeded,
        Err(e) => {
            report.errors.push(e);
            return report;
        }
    }

    let mut files = Vec::new();
    for p in paths {
        collect_input_files(p, &mut files);
    }
    if files.is_empty() {
        report
            .errors
            .push("No .xml, .zip, or .json files found in the selected path(s).".into());
        return report;
    }

    let mut parsed = Vec::new();
    for f in &files {
        parse_presets_from_file(f, weight, &mut parsed, &mut report.errors);
    }

    let mut existing_slugs: BTreeSet<String> = store.list_preset_slugs().into_iter().collect();

    for (raw_slug, mut preset) in parsed {
        let base_slug = slugify(&raw_slug);
        if existing_slugs.contains(&base_slug) {
            if let Ok(cur) = store.load_preset(&base_slug) {
                if cur == preset {
                    report.skipped_identical += 1;
                    continue;
                }
            }
            if update_existing {
                match store.save_preset(&base_slug, &preset) {
                    Ok(_) => {
                        report.updated += 1;
                        report.imported_slugs.push(base_slug);
                    }
                    Err(e) => report.errors.push(e),
                }
            } else {
                // Non-destructive default: keep existing preset untouched and add a numbered copy.
                let mut n = 2u32;
                let unique_slug = loop {
                    let cand = format!("{base_slug}_{n}");
                    if !existing_slugs.contains(&cand) {
                        break cand;
                    }
                    n += 1;
                };
                preset.name = format!("{} ({n})", preset.name);
                match store.save_preset(&unique_slug, &preset) {
                    Ok(_) => {
                        existing_slugs.insert(unique_slug.clone());
                        report.added += 1;
                        report.imported_slugs.push(unique_slug);
                    }
                    Err(e) => report.errors.push(e),
                }
            }
        } else {
            match store.save_preset(&base_slug, &preset) {
                Ok(_) => {
                    existing_slugs.insert(base_slug.clone());
                    report.added += 1;
                    report.imported_slugs.push(base_slug);
                }
                Err(e) => report.errors.push(e),
            }
        }
    }

    report
}

#[cfg(test)]
mod tests {
    use super::*;
    use body_core::{BodyGender, CharacterSlot};

    fn temp_store(tag: &str) -> (PathBuf, BodyStore) {
        let dir = std::env::temp_dir().join(format!(
            "vi_body_installer_test_{}_{}",
            tag,
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let store = BodyStore::new(dir.clone());
        (dir, store)
    }

    #[test]
    fn additive_import_preserves_existing_presets_and_assignments() {
        let (dir, store) = temp_store("additive");

        // Pre-install one custom preset and assign it to Vicky.
        let mut custom = BodyPreset::stock("My Custom Vicky", BodyGender::Female);
        custom.set_morph("gcbreasts", 0.77);
        store.save_preset("my_custom_vicky", &custom).unwrap();
        let mut assign = CharacterAssignments::default();
        assign.set_preset(CharacterSlot::Vicky, "my_custom_vicky");
        store.save_assignments(&assign).unwrap();

        // Create a Skyrim CBBE XML file and import it.
        let xml_path = dir.join("test_cbbe.xml");
        fs::write(
            &xml_path,
            r#"<SliderPresets>
                <Preset name="Nexus Hourglass" set="CBBE Body">
                    <SetSlider name="Breasts" size="big" value="90"/>
                    <SetSlider name="Butt" size="big" value="85"/>
                    <SetSlider name="Waist" size="big" value="60"/>
                </Preset>
            </SliderPresets>"#,
        )
        .unwrap();

        let rep = import_paths_additive(&store, &[xml_path.clone()], WeightTarget::Big100, false);
        assert_eq!(rep.seeded_starters, 0, "must NOT overwrite/seed when presets already exist");
        assert_eq!(rep.added, 1);
        assert!(rep.errors.is_empty());

        // Original custom preset & Vicky assignment must remain untouched!
        assert_eq!(store.load_preset("my_custom_vicky").unwrap(), custom);
        assert_eq!(
            store.load_assignments().preset_for(CharacterSlot::Vicky),
            "my_custom_vicky"
        );
        // Newly imported preset must be added alongside it.
        assert!(store.load_preset("nexus_hourglass").is_ok());

        // Re-importing the exact same XML skips cleanly without creating duplicates.
        let rep2 = import_paths_additive(&store, &[xml_path], WeightTarget::Big100, false);
        assert_eq!(rep2.added, 0);
        assert_eq!(rep2.skipped_identical, 1);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn empty_store_seeds_female_starters_on_first_import() {
        let (dir, store) = temp_store("empty_seed");
        let xml_path = dir.join("fresh.xml");
        fs::write(
            &xml_path,
            r#"<SliderPresets>
                <Preset name="Fresh CBBE" set="CBBE Body">
                    <SetSlider name="Breasts" size="big" value="70"/>
                </Preset>
            </SliderPresets>"#,
        )
        .unwrap();

        let rep = import_paths_additive(&store, &[xml_path], WeightTarget::Big100, false);
        assert!(rep.seeded_starters >= 10, "should seed both female and male starters when empty");
        assert_eq!(rep.added, 1);
        assert!(store.load_preset("fresh_cbbe").is_ok());
        assert!(store.load_preset("cbbe_curvy_hourglass").is_ok());
        assert!(store.load_preset("jason_shredded_athletic").is_ok());
        assert_eq!(
            store.load_preset("jason_shredded_athletic").unwrap().gender,
            BodyGender::Male
        );

        let _ = fs::remove_dir_all(&dir);
    }
}
