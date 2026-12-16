//! VI Body Preset Installer — Lightweight, noob-friendly Skyrim CBBE / 3BA / BHUNP / UNP / OBody
//! preset installer for an Xbox title (`vi_body.dll` on VODKA & LARP).
//!
//! - Drag & drop or browse `.xml`, `.zip`, `.json`, or preset pack folders.
//! - Strictly additive: keeps all your existing installed presets & assignments untouched (only
//!   seeds built-in starter presets if your presets folder is empty).
//! - Instant live sync: updates `mods/body_studio/` atomically so `vi_body.dll` picks up new
//!   presets and character assignments within 200 ms — no game restart needed.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod installer;
mod zip_xml;

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::process::Command;

use body_core::cbbe_import::WeightTarget;
use body_core::{BodyGender, BodyPreset, BodyStore, CharacterAssignments, CharacterSlot};
use eframe::egui::{self, Align, Color32, CornerRadius, FontId, Frame, Layout, RichText, Stroke, Vec2};

use crate::installer::{
    ImportReport, InstallerConfig, detect_default_store_dir, detect_launcher_kind,
    ensure_starters_if_empty, has_vi_body_dll, import_paths_additive, resolve_store_dir,
    save_config,
};

const ALL_SLOTS: [CharacterSlot; 4] = [
    CharacterSlot::Lucia,
    CharacterSlot::Mandy,
    CharacterSlot::Vicky,
    CharacterSlot::Jason,
];

struct PresetInstallerApp {
    store_dir: Option<PathBuf>,
    presets: BTreeMap<String, BodyPreset>,
    assignments: CharacterAssignments,
    weight: WeightTarget,
    update_existing: bool,
    search: String,
    newly_imported: BTreeSet<String>,
    status_text: String,
    status_is_err: bool,
    last_errors: Vec<String>,
    confirm_delete: Option<String>,
}

impl PresetInstallerApp {
    fn new() -> Self {
        let store_dir = detect_default_store_dir();
        let mut app = Self {
            store_dir,
            presets: BTreeMap::new(),
            assignments: CharacterAssignments::default(),
            weight: WeightTarget::Big100,
            update_existing: false,
            search: String::new(),
            newly_imported: BTreeSet::new(),
            status_text: String::new(),
            status_is_err: false,
            last_errors: Vec::new(),
            confirm_delete: None,
        };
        if let Some(dir) = app.store_dir.clone() {
            app.connect_store(dir, false);
        } else {
            app.status_text =
                "Pick your VODKA or LARP game folder above to get started.".into();
        }
        app
    }

    fn connect_store(&mut self, dir: PathBuf, persist: bool) {
        let resolved = resolve_store_dir(&dir);
        if persist {
            save_config(&InstallerConfig {
                last_store_dir: Some(resolved.clone()),
            });
        }
        self.store_dir = Some(resolved.clone());
        self.reload_store();
        if self.presets.is_empty() {
            self.status_text = format!(
                "Connected ({}) — 0 presets installed yet. Drop any CBBE/3BA .xml or .zip to install!",
                detect_launcher_kind(&resolved)
            );
        } else {
            self.status_text = format!(
                "Connected ({}) — loaded {} existing preset(s). New imports will add alongside them.",
                detect_launcher_kind(&resolved),
                self.presets.len()
            );
        }
        self.status_is_err = false;
    }

    fn reload_store(&mut self) {
        let Some(ref dir) = self.store_dir else {
            self.presets.clear();
            return;
        };
        let store = BodyStore::new(dir.clone());
        self.presets = store.load_all_presets();
        self.assignments = store.load_assignments();
    }

    fn handle_import(&mut self, paths: Vec<PathBuf>) {
        if paths.is_empty() {
            return;
        }
        let Some(ref dir) = self.store_dir else {
            self.status_text = "Please choose your VODKA or LARP folder first!".into();
            self.status_is_err = true;
            return;
        };
        let store = BodyStore::new(dir.clone());
        let rep: ImportReport = import_paths_additive(&store, &paths, self.weight, self.update_existing);
        self.reload_store();
        for slug in &rep.imported_slugs {
            self.newly_imported.insert(slug.clone());
        }
        self.status_text = rep.summary_line(self.presets.len());
        self.status_is_err = rep.added == 0 && rep.updated == 0 && rep.seeded_starters == 0 && !rep.errors.is_empty();
        self.last_errors = rep.errors;
    }

    fn assign_character(&mut self, slot: CharacterSlot, slug: String) {
        let Some(ref dir) = self.store_dir else {
            return;
        };
        if !slug.is_empty() {
            if let Some(p) = self.presets.get(&slug) {
                if !p.is_compatible_with(slot) {
                    self.status_text = format!(
                        "Cannot assign {:?} preset \"{}\" to {} — male and female presets are strictly separated.",
                        p.gender,
                        p.name,
                        slot.display_name()
                    );
                    self.status_is_err = true;
                    return;
                }
            }
        }
        let store = BodyStore::new(dir.clone());
        self.assignments.set_preset(slot, slug.clone());
        match store.save_assignments(&self.assignments) {
            Ok(()) => {
                let label = if slug.is_empty() {
                    "Vanilla Stock".to_string()
                } else {
                    self.presets
                        .get(&slug)
                        .map(|p| p.name.clone())
                        .unwrap_or_else(|| slug.clone())
                };
                self.status_text = format!(
                    "Assigned \"{label}\" to {} (live-syncs in-game within 200 ms).",
                    slot.display_name()
                );
                self.status_is_err = false;
            }
            Err(e) => {
                self.status_text = format!("Failed to save assignment: {e}");
                self.status_is_err = true;
            }
        }
    }

    fn delete_preset(&mut self, slug: &str) {
        let Some(ref dir) = self.store_dir else {
            return;
        };
        let store = BodyStore::new(dir.clone());
        match store.delete_preset(slug) {
            Ok(()) => {
                // If any character was pointing at the deleted preset, cleanly reset that character to Vanilla.
                let mut changed_assign = false;
                for slot in ALL_SLOTS {
                    if self.assignments.preset_for(slot) == slug {
                        self.assignments.set_preset(slot, String::new());
                        changed_assign = true;
                    }
                }
                if changed_assign {
                    let _ = store.save_assignments(&self.assignments);
                }
                self.newly_imported.remove(slug);
                self.reload_store();
                self.status_text = format!("Removed preset \"{slug}\".");
                self.status_is_err = false;
            }
            Err(e) => {
                self.status_text = format!("Delete failed: {e}");
                self.status_is_err = true;
            }
        }
    }

    fn seed_starters_button(&mut self) {
        let Some(ref dir) = self.store_dir else {
            return;
        };
        let store = BodyStore::new(dir.clone());
        match ensure_starters_if_empty(&store) {
            Ok(n) => {
                self.reload_store();
                self.status_text = if n > 0 {
                    format!("Installed {n} built-in starter preset(s) (Female & Male).")
                } else {
                    "You already have presets installed — nothing overwritten.".into()
                };
                self.status_is_err = false;
            }
            Err(e) => {
                self.status_text = format!("Failed to seed starters: {e}");
                self.status_is_err = true;
            }
        }
    }
}

fn preset_stats_summary(p: &BodyPreset) -> String {
    if p.gender == BodyGender::Male {
        let chest = (p.get_morph("gcmusclechest") * 100.0).round() as i32;
        let abs = (p.get_morph("gcmusclebelly") * 100.0).round() as i32;
        let arms = (p.get_morph("gcmusclebiceps") * 100.0).round() as i32;
        let len = (p.bones.penis_length * 100.0).round() as i32;
        format!("Pecs {chest:+}%  ·  Abs {abs:+}%  ·  Arms {arms:+}%  ·  Anatomy {len}%")
    } else {
        let bust = (p.get_morph("gcbreasts") * 100.0).round() as i32;
        let hips = (p.get_morph("gchipwidth") * 100.0).round() as i32;
        let butt = ((p.get_morph("gcweightbutt") + p.get_morph("gcbutt")) * 50.0).round() as i32;
        let waist = (p.get_morph("gcweightmuffin") * 100.0).round() as i32;
        format!("Bust {bust:+}%  ·  Waist {waist:+}%  ·  Hips {hips:+}%  ·  Butt {butt:+}%")
    }
}

impl eframe::App for PresetInstallerApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        // Handle OS file drag-and-drop anywhere on the window.
        let (dropped, hovering_files): (Vec<PathBuf>, bool) = ui.ctx().input(|i| {
            let paths = i
                .raw
                .dropped_files
                .iter()
                .map(|f| f.path().to_path_buf())
                .filter(|p| !p.as_os_str().is_empty())
                .collect();
            (paths, !i.raw.hovered_files.is_empty())
        });
        if !dropped.is_empty() {
            self.handle_import(dropped);
        }

        // Accent colors (sleek Vice City / the Xbox title dark theme)
        let accent = Color32::from_rgb(235, 92, 162);
        let accent_soft = Color32::from_rgb(56, 30, 48);
        let card_bg = Color32::from_rgb(27, 29, 36);
        let ok_green = Color32::from_rgb(80, 210, 130);
        let warn_amber = Color32::from_rgb(240, 185, 70);
        let err_red = Color32::from_rgb(240, 95, 95);
        let muted = Color32::from_rgb(155, 160, 175);

        egui::CentralPanel::default()
            .frame(Frame::new().fill(Color32::from_rgb(18, 19, 24)).inner_margin(16.0))
            .show(ui, |ui| {
                // --- Header ---
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("VI Body Preset Installer")
                            .font(FontId::proportional(22.0))
                            .strong()
                            .color(Color32::WHITE),
                    );
                    ui.add_space(6.0);
                    ui.label(
                        RichText::new("Lucia · Mandy · Vicky · Jason")
                            .size(12.5)
                            .color(accent),
                    );
                });
                ui.label(
                    RichText::new("Convert & add Skyrim CBBE / 3BA / BHUNP / UNP / HIMBO presets straight into the game Wardrobe → BODY STUDIO.")
                        .size(12.0)
                        .color(muted),
                );
                ui.add_space(10.0);

                // --- Step 1: Game Folder (VODKA / LARP) ---
                Frame::new()
                    .fill(card_bg)
                    .corner_radius(CornerRadius::same(8))
                    .stroke(Stroke::new(1.0, Color32::from_rgb(48, 52, 64)))
                    .inner_margin(12.0)
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.label(RichText::new("1. Game Folder (VODKA / LARP)").strong().color(Color32::WHITE));
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if let Some(ref dir) = self.store_dir {
                                    if has_vi_body_dll(dir) {
                                        ui.label(
                                            RichText::new(format!(
                                                "● {} · vi_body.dll ready (live hot-reload)",
                                                detect_launcher_kind(dir)
                                            ))
                                            .size(11.5)
                                            .color(ok_green),
                                        );
                                    } else {
                                        ui.label(
                                            RichText::new("● Folder ready (put vi_body.dll in mods\\)")
                                                .size(11.5)
                                                .color(warn_amber),
                                        );
                                    }
                                }
                            });
                        });
                        ui.add_space(6.0);
                        ui.horizontal(|ui| {
                            let path_str = self
                                .store_dir
                                .as_ref()
                                .map(|p| p.display().to_string())
                                .unwrap_or_else(|| "Not selected — click Browse...".into());
                            ui.add(
                                egui::TextEdit::singleline(&mut path_str.clone())
                                    .interactive(false)
                                    .desired_width(ui.available_width() - 210.0),
                            );
                            if ui.button("Browse Game Folder...").clicked() {
                                if let Some(picked) = rfd::FileDialog::new()
                                    .set_title("Select your VODKA or LARP folder (or mods\\body_studio)")
                                    .pick_folder()
                                {
                                    self.connect_store(picked, true);
                                }
                            }
                            if ui.button("Open Folder").clicked() {
                                if let Some(ref dir) = self.store_dir {
                                    let target = dir.join("presets");
                                    let _ = std::fs::create_dir_all(&target);
                                    let _ = Command::new("explorer").arg(&target).spawn();
                                }
                            }
                        });
                    });

                ui.add_space(10.0);

                // --- Step 2: Drag & Drop / Import Box ---
                let drop_stroke = if hovering_files {
                    Stroke::new(2.0, accent)
                } else {
                    Stroke::new(1.2, Color32::from_rgb(78, 56, 74))
                };
                let drop_bg = if hovering_files {
                    accent_soft
                } else {
                    Color32::from_rgb(28, 24, 32)
                };
                Frame::new()
                    .fill(drop_bg)
                    .corner_radius(CornerRadius::same(10))
                    .stroke(drop_stroke)
                    .inner_margin(14.0)
                    .show(ui, |ui| {
                        ui.vertical_centered(|ui| {
                            let title = if hovering_files {
                                "Release to Add Preset(s) to Your Library!"
                            } else {
                                "2. Drop Skyrim CBBE / 3BA / BHUNP / UNP / HIMBO / OBody Files Here"
                            };
                            ui.label(
                                RichText::new(title)
                                    .size(15.0)
                                    .strong()
                                    .color(if hovering_files { accent } else { Color32::WHITE }),
                            );
                            ui.add_space(3.0);
                            ui.label(
                                RichText::new("Accepts .xml presets, Nexus .zip downloads, .json presets, or entire preset folders — adds onto your existing library without wiping anything.")
                                    .size(11.5)
                                    .color(muted),
                            );
                            ui.add_space(10.0);
                            ui.horizontal(|ui| {
                                ui.add_space((ui.available_width() - 420.0).max(0.0) * 0.5);
                                let btn_xml = egui::Button::new(
                                    RichText::new("  Import .XML / .ZIP / .JSON  ").strong().color(Color32::WHITE),
                                )
                                .fill(accent)
                                .min_size(Vec2::new(205.0, 32.0));
                                if ui.add(btn_xml).clicked() {
                                    if let Some(files) = rfd::FileDialog::new()
                                        .set_title("Select BodySlide .xml, Nexus .zip, or VI Body .json preset(s)")
                                        .add_filter("BodySlide / VI Presets", &["xml", "zip", "json"])
                                        .pick_files()
                                    {
                                        self.handle_import(files);
                                    }
                                }
                                ui.add_space(8.0);
                                let btn_dir = egui::Button::new(
                                    RichText::new("  Import Preset Folder  ").color(Color32::WHITE),
                                )
                                .min_size(Vec2::new(165.0, 32.0));
                                if ui.add(btn_dir).clicked() {
                                    if let Some(folder) = rfd::FileDialog::new()
                                        .set_title("Select a folder of CBBE / OBody .xml presets")
                                        .pick_folder()
                                    {
                                        self.handle_import(vec![folder]);
                                    }
                                }
                            });
                        });
                        ui.add_space(10.0);
                        ui.separator();
                        ui.add_space(6.0);
                        ui.horizontal(|ui| {
                            ui.label(RichText::new("BodySlide Weight:").size(12.0).color(muted));
                            egui::ComboBox::from_id_salt("weight_pick")
                                .selected_text(self.weight.label())
                                .width(175.0)
                                .show_ui(ui, |ui| {
                                    ui.selectable_value(&mut self.weight, WeightTarget::Big100, WeightTarget::Big100.label());
                                    ui.selectable_value(&mut self.weight, WeightTarget::Mid50, WeightTarget::Mid50.label());
                                    ui.selectable_value(&mut self.weight, WeightTarget::Small0, WeightTarget::Small0.label());
                                });
                            ui.add_space(12.0);
                            ui.checkbox(&mut self.update_existing, "Update matching names")
                                .on_hover_text("Unchecked (default): keeps existing presets untouched and saves modified duplicates with (2). Checked: updates only presets with the exact same name.");
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if self.presets.is_empty() && self.store_dir.is_some() {
                                    if ui.button("Install Starter Pack").clicked() {
                                        self.seed_starters_button();
                                    }
                                }
                            });
                        });
                    });

                // --- Status Banner ---
                if !self.status_text.is_empty() {
                    ui.add_space(8.0);
                    let color = if self.status_is_err { err_red } else { ok_green };
                    Frame::new()
                        .fill(Color32::from_rgb(24, 27, 33))
                        .corner_radius(CornerRadius::same(6))
                        .stroke(Stroke::new(1.0, color.gamma_multiply(0.5)))
                        .inner_margin(8.0)
                        .show(ui, |ui| {
                            ui.label(RichText::new(&self.status_text).size(12.0).color(color));
                            if self.last_errors.len() > 1 {
                                for err in self.last_errors.iter().take(3) {
                                    ui.label(RichText::new(format!("• {err}")).size(11.0).color(warn_amber));
                                }
                            }
                        });
                }

                ui.add_space(10.0);

                // --- Step 3: Character Auto-Load (Strict Gender Separation) ---
                Frame::new()
                    .fill(card_bg)
                    .corner_radius(CornerRadius::same(8))
                    .stroke(Stroke::new(1.0, Color32::from_rgb(48, 52, 64)))
                    .inner_margin(12.0)
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.label(RichText::new("3. Active Character Bodies (Auto-Loads In-Game)").strong().color(Color32::WHITE));
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                ui.label(
                                    RichText::new("Female & Male presets strictly separated")
                                        .size(11.0)
                                        .color(muted),
                                );
                            });
                        });
                        ui.add_space(6.0);

                        let mut pending_assign: Option<(CharacterSlot, String)> = None;
                        egui::Grid::new("char_assign_grid")
                            .num_columns(3)
                            .spacing([12.0, 6.0])
                            .show(ui, |ui| {
                                for slot in ALL_SLOTS {
                                    let compat_presets: Vec<(String, String)> = self
                                        .presets
                                        .iter()
                                        .filter(|(_, p)| p.is_compatible_with(slot))
                                        .map(|(slug, p)| (slug.clone(), p.name.clone()))
                                        .collect();
                                    let raw_slug = self.assignments.preset_for(slot).to_string();
                                    let cur_slug = if raw_slug.is_empty()
                                        || compat_presets.iter().any(|(s, _)| s == &raw_slug)
                                    {
                                        raw_slug
                                    } else {
                                        String::new()
                                    };
                                    let cur_label = if cur_slug.is_empty() {
                                        "Vanilla Stock".to_string()
                                    } else {
                                        self.presets
                                            .get(&cur_slug)
                                            .map(|p| p.name.clone())
                                            .unwrap_or_else(|| cur_slug.clone())
                                    };
                                    ui.label(RichText::new(slot.display_name()).strong().color(Color32::WHITE));
                                    egui::ComboBox::from_id_salt(format!("assign_{}", slot.id()))
                                        .selected_text(&cur_label)
                                        .width(300.0)
                                        .show_ui(ui, |ui| {
                                            if ui.selectable_label(cur_slug.is_empty(), "Vanilla Stock").clicked() {
                                                pending_assign = Some((slot, String::new()));
                                            }
                                            for (slug, name) in &compat_presets {
                                                if ui.selectable_label(&cur_slug == slug, name).clicked() {
                                                    pending_assign = Some((slot, slug.clone()));
                                                }
                                            }
                                        });
                                    if ui.button("Reset").clicked() && !cur_slug.is_empty() {
                                        pending_assign = Some((slot, String::new()));
                                    }
                                    ui.end_row();
                                }
                            });
                        if let Some((slot, slug)) = pending_assign {
                            self.assign_character(slot, slug);
                        }
                    });

                ui.add_space(10.0);

                // --- Installed Presets Library ---
                Frame::new()
                    .fill(card_bg)
                    .corner_radius(CornerRadius::same(8))
                    .stroke(Stroke::new(1.0, Color32::from_rgb(48, 52, 64)))
                    .inner_margin(12.0)
                    .show(ui, |ui| {
                        let total_count = self.presets.len();
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new(format!("Installed Presets ({total_count})"))
                                    .strong()
                                    .color(Color32::WHITE),
                            );
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if ui.button("Refresh").clicked() {
                                    self.reload_store();
                                }
                                ui.add(
                                    egui::TextEdit::singleline(&mut self.search)
                                        .hint_text("Filter presets...")
                                        .desired_width(180.0),
                                );
                            });
                        });
                        ui.add_space(6.0);

                        let filter = self.search.trim().to_ascii_lowercase();
                        let rows: Vec<(String, BodyPreset)> = self
                            .presets
                            .iter()
                            .filter(|(slug, p)| {
                                filter.is_empty()
                                    || p.name.to_ascii_lowercase().contains(&filter)
                                    || slug.contains(&filter)
                            })
                            .map(|(s, p)| (s.clone(), p.clone()))
                            .collect();

                        let mut quick_assign: Option<(CharacterSlot, String)> = None;
                        let mut to_delete: Option<String> = None;

                        egui::ScrollArea::vertical()
                            .auto_shrink([false, false])
                            .show(ui, |ui| {
                                if rows.is_empty() {
                                    ui.add_space(16.0);
                                    ui.vertical_centered(|ui| {
                                        ui.label(
                                            RichText::new("No presets installed yet. Drop a CBBE / 3BA / HIMBO .xml or .zip above!")
                                                .color(muted),
                                        );
                                    });
                                    return;
                                }
                                let male_blue = Color32::from_rgb(88, 165, 245);
                                for (slug, preset) in &rows {
                                    let is_new = self.newly_imported.contains(slug);
                                    let is_male = preset.gender == BodyGender::Male;
                                    Frame::new()
                                        .fill(Color32::from_rgb(33, 36, 45))
                                        .corner_radius(CornerRadius::same(6))
                                        .inner_margin(8.0)
                                        .show(ui, |ui| {
                                            ui.horizontal(|ui| {
                                                ui.vertical(|ui| {
                                                    ui.horizontal(|ui| {
                                                        ui.label(RichText::new(&preset.name).strong().color(Color32::WHITE));
                                                        ui.label(
                                                            RichText::new(if is_male { " MALE " } else { " FEMALE " })
                                                                .size(10.0)
                                                                .strong()
                                                                .color(Color32::WHITE)
                                                                .background_color(if is_male {
                                                                    Color32::from_rgb(44, 88, 145)
                                                                } else {
                                                                    Color32::from_rgb(130, 48, 92)
                                                                }),
                                                        );
                                                        if is_new {
                                                            ui.label(
                                                                RichText::new(" NEW ")
                                                                    .size(10.5)
                                                                    .strong()
                                                                    .color(Color32::BLACK)
                                                                    .background_color(ok_green),
                                                            );
                                                        }
                                                    });
                                                    ui.label(
                                                        RichText::new(preset_stats_summary(preset))
                                                            .size(11.0)
                                                            .color(muted),
                                                    );
                                                });
                                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                                    let confirming = self.confirm_delete.as_deref() == Some(slug.as_str());
                                                    if confirming {
                                                        if ui
                                                            .add(egui::Button::new(RichText::new("Confirm").color(Color32::WHITE)).fill(err_red))
                                                            .clicked()
                                                        {
                                                            to_delete = Some(slug.clone());
                                                            self.confirm_delete = None;
                                                        }
                                                        if ui.button("Cancel").clicked() {
                                                            self.confirm_delete = None;
                                                        }
                                                    } else if ui.small_button("Delete").clicked() {
                                                        self.confirm_delete = Some(slug.clone());
                                                    }

                                                    ui.add_space(6.0);
                                                    for &slot in ALL_SLOTS.iter().rev() {
                                                        if !preset.is_compatible_with(slot) {
                                                            continue;
                                                        }
                                                        let active = self.assignments.preset_for(slot) == slug;
                                                        let btn = egui::Button::new(
                                                            RichText::new(slot.display_name()).size(11.0).color(if active {
                                                                Color32::WHITE
                                                            } else {
                                                                Color32::from_rgb(200, 205, 215)
                                                            }),
                                                        )
                                                        .fill(if active {
                                                            if slot.is_male() { male_blue } else { accent }
                                                        } else {
                                                            Color32::from_rgb(46, 50, 62)
                                                        });
                                                        if ui.add(btn).clicked() {
                                                            quick_assign = Some((slot, slug.clone()));
                                                        }
                                                    }
                                                });
                                            });
                                        });
                                    ui.add_space(4.0);
                                }
                            });

                        if let Some((slot, slug)) = quick_assign {
                            self.assign_character(slot, slug);
                        }
                        if let Some(slug) = to_delete {
                            self.delete_preset(&slug);
                        }
                    });
            });
    }
}

fn main() -> eframe::Result<()> {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("VI Body Preset Installer (the Xbox title — Female & Male)")
            .with_inner_size([740.0, 720.0])
            .with_min_inner_size([640.0, 580.0])
            .with_drag_and_drop(true),
        ..Default::default()
    };
    eframe::run_native(
        "VI Body Preset Installer",
        options,
        Box::new(|_cc| Ok(Box::new(PresetInstallerApp::new()))),
    )
}
