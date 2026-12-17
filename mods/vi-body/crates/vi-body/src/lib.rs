//! `vi_body.dll` — Native CBBE / BodySlide Runtime Plugin for an Xbox title (LARP + VISF + BBC Mods).
//!
//! Loaded automatically by `xinput1_4.dll` from `<larp_root>\mods\vi_body.dll` right before the game's
//! entry point executes. Safely chains onto VISF & BBC Mods hooks with zero conflicts.
//!
//! Native in-game UI (Keyboard, Mouse, Xbox & DualSense — zero toast hacks):
//! 1. **Safehouse Wardrobe → `Body Studio` tab** (`wardrobe_studio.rs`): live body sliders & preset
//!    browser directly alongside the game's real rendered 3D player model and native Wardrobe camera.
//! 2. **Pause Menu → `Mod Settings` → `Body Studio`** (`mod_settings.rs`): 4 tabs of native Rockstar
//!    sliders & toggles for all 4 characters (`Mandy`, `Vicky`, `Lucia`, `Jason`) from anywhere.

mod body_details;
mod bones;
mod detour;
mod face_lips;
mod female_skin_table;
mod hair_makeup;
mod mod_settings;
mod morphs;
mod obody_naked;
mod obody_target;
mod obody_ui;
mod rva;
mod sdk;
mod state;
mod wardrobe_cam;
mod wardrobe_naked;
mod wardrobe_studio;

use std::collections::HashMap;
use std::fs::OpenOptions;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Mutex, Once, OnceLock};
use std::time::Instant;

use body_core::{BodyDetails, BodyPreset, CharacterSlot, LipSculpt};

#[derive(Clone, Copy, PartialEq, Eq)]
struct AppliedPedState {
    applied_gen: u64,
    morphed: bool,
    tier: u32,
    details_bits: u64,
    facepaint_bits: u32,
    appearance_bits: u32,
}

static INIT_ONCE: Once = Once::new();
static CLOCK: OnceLock<Instant> = OnceLock::new();
static ORIG_SCR_UPDATE_ALL: AtomicUsize = AtomicUsize::new(0);

static LAST_HOT_RELOAD_MS: AtomicU64 = AtomicU64::new(0);
static LAST_PED_SCAN_MS: AtomicU64 = AtomicU64::new(0);
static LAST_APPLIED_GEN: AtomicU64 = AtomicU64::new(0);
static APPLIED_PEDS: OnceLock<Mutex<HashMap<(usize, u32), AppliedPedState>>> = OnceLock::new();

pub(crate) fn now_ms() -> u64 {
    CLOCK.get_or_init(Instant::now).elapsed().as_millis() as u64
}

fn init_logging() {
    let log_dir = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(PathBuf::from))
        .map(|d| {
            if d.file_name().is_some_and(|n| n.eq_ignore_ascii_case("bin")) {
                d.parent().map(PathBuf::from).unwrap_or(d)
            } else {
                d
            }
        })
        .unwrap_or_else(|| PathBuf::from("."))
        .join("logs");
    let _ = std::fs::create_dir_all(&log_dir);
    let log_path = log_dir.join("vi-body.log");
    if let Ok(file) = OpenOptions::new().create(true).write(true).truncate(true).open(&log_path) {
        let _ = tracing_subscriber::fmt()
            .with_ansi(false)
            .with_target(false)
            .with_writer(std::sync::Mutex::new(file))
            .try_init();
    }
}

/// Script-thread tick (`rage::scrThread::UpdateAll`, `0x03DE_C110`):
/// - Polls disk hot-reload every 200 ms (instant live sync from offline 3D BodySlide Studio).
/// - Drives smooth Left/Right slider scrubbing inside our native Wardrobe `"Body Studio"` tab.
/// - Scans live Mandy/Vicky/Lucia/Jason peds every 150 ms (or immediately on slider/preset change)
///   and applies native morphs + refreshes the lock-free bone-sculpt table for worker threads.
unsafe extern "system" fn hook_scr_update_all(ins_count: u32) {
    let orig = ORIG_SCR_UPDATE_ALL.load(Ordering::Acquire);
    if orig != 0 {
        let f: unsafe extern "system" fn(u32) = unsafe { std::mem::transmute(orig) };
        unsafe { f(ins_count) };
    }

    let now = now_ms();

    // 1. Poll external offline 3D Studio / Preset Installer / obody.json changes every 200 ms.
    let last_hr = LAST_HOT_RELOAD_MS.load(Ordering::Relaxed);
    if now.saturating_sub(last_hr) >= 200 {
        LAST_HOT_RELOAD_MS.store(now, Ordering::Relaxed);
        if state::poll_hot_reload() {
            wardrobe_studio::refresh_all_labels(now);
            obody_ui::on_presets_hot_reloaded();
        }
    }

    // 2. Tick native Wardrobe Body Studio Left/Right scrubbing + native OBody NPC picker window.
    wardrobe_studio::tick(now);
    obody_ui::tick(now);

    let cur_gen = state::generation();
    let dirty = LAST_APPLIED_GEN.swap(cur_gen, Ordering::AcqRel) != cur_gen;
    let scan_due = now.saturating_sub(LAST_PED_SCAN_MS.load(Ordering::Relaxed)) >= 150;

    if dirty || scan_due {
        LAST_PED_SCAN_MS.store(now, Ordering::Relaxed);
        morphs::update_desired_tiers();
        body_details::update_desired_details();

        struct LivePedRow {
            ped: usize,
            handle: u32,
            model_key: u64,
            is_male: bool,
            story_slot: Option<CharacterSlot>,
        }
        let mut live_peds: Vec<LivePedRow> = Vec::with_capacity(64);
        rva::for_each_live_human_ped(|ped, handle, _pos, model_key, gender, story_slot| {
            let is_male = story_slot.map_or(gender.is_male(), CharacterSlot::is_male);
            live_peds.push(LivePedRow {
                ped,
                handle,
                model_key,
                is_male,
                story_slot,
            });
        });

        let refit_cfg = state::garment_refit();
        let player = rva::local_player_ped();
        let mut bone_entries: Vec<(usize, bool, BodyPreset)> = Vec::new();
        let mut face_entries: Vec<(usize, usize, LipSculpt)> = Vec::new();
        let mut live_keys: Vec<(usize, u32)> = Vec::with_capacity(live_peds.len());
        let applied_map = APPLIED_PEDS.get_or_init(|| Mutex::new(HashMap::new()));

        let mut ambient_logged = 0u32;
        for row in &live_peds {
            let key = (row.ped, row.handle);
            live_keys.push(key);

            let is_player = player == Some(row.ped);
            let desired = state::effective_preset_for_ped(
                row.ped,
                row.handle,
                row.model_key,
                row.is_male,
                is_player,
                row.story_slot,
            );

            let prev = applied_map.lock().ok().and_then(|m| m.get(&key).copied());
            let prev_st = prev.unwrap_or(AppliedPedState {
                applied_gen: u64::MAX,
                morphed: false,
                tier: u32::MAX,
                details_bits: u64::MAX,
                facepaint_bits: u32::MAX,
                appearance_bits: u32::MAX,
            });
            let mut next = prev_st;

            if let Some(preset) = desired {
                if dirty || prev_st.applied_gen != cur_gen || !prev_st.morphed {
                    let (e_ok, r_ok) =
                        morphs::apply_morphs_to_ped_by_gender(row.ped, row.is_male, &preset);
                    if dirty && (row.story_slot.is_some() || ambient_logged < 4) {
                        if row.story_slot.is_none() {
                            ambient_logged += 1;
                        }
                        tracing::info!(
                            "vi_body [apply]: slot={:?} model={:#018x} preset={:?} expr={e_ok} rig={r_ok}",
                            row.story_slot.map(|s| s.display_name()),
                            row.model_key,
                            preset.name
                        );
                    }
                    next.applied_gen = cur_gen;
                    next.morphed = true;
                }
                let need_bones = !preset.bones.is_neutral() || bones::needs_garment_refit(&preset, &refit_cfg);
                let need_lips = !preset.lips.is_neutral();
                if need_bones || need_lips {
                    if let Some(skel) = rva::entity_skeleton(row.ped) {
                        if need_bones {
                            bone_entries.push((skel, row.is_male, preset.clone()));
                        }
                        if need_lips {
                            face_entries.push((row.ped, skel, preset.lips));
                        }
                    }
                }
            } else if prev_st.morphed {
                // Cleanly restore each ped's exact native vanilla the Xbox title body shape!
                let _ = morphs::restore_vanilla_bodyshape(row.ped, row.is_male, row.story_slot);
                next.applied_gen = cur_gen;
                next.morphed = false;
            }

            // Story-slot skin normal tier, GPU skin overlays (Cellulite/Stretchmarks/Tanlines),
            // and 3D strand body hair (Pubic/Armpit) sync via native ped composer.
            if let Some(slot) = row.story_slot {
                let eligible = is_player || state::apply_to_npcs();
                let want_tier = if eligible {
                    morphs::desired_tier(slot)
                } else {
                    morphs::TIER_PASSTHROUGH
                };
                let want_details = if eligible {
                    body_details::desired_details(slot)
                } else {
                    BodyDetails::default()
                };
                let want_bits = want_details.pack_u64();
                let want_fp_bits = want_details.pack_facepaint_u32();
                let want_app_bits = want_details.pack_appearance_u32();

                let tier_changed = if next.tier == u32::MAX
                    && matches!(want_tier, morphs::TIER_PASSTHROUGH | morphs::TIER_SMOOTH)
                {
                    next.tier = want_tier;
                    false
                } else {
                    next.tier != want_tier
                };

                let (skin_changed, hair_changed, app_changed) = if next.details_bits == u64::MAX {
                    let s = want_details.skin_overlay_sig() != 0;
                    let h = want_details.body_hair_sig() != 0;
                    let a = want_details.appearance_sig() != 0;
                    if !s && !h && !a {
                        next.details_bits = want_bits;
                        next.facepaint_bits = want_fp_bits;
                        next.appearance_bits = want_app_bits;
                    }
                    (s, h, a)
                } else {
                    let prev_d = BodyDetails::unpack_all(
                        next.details_bits,
                        if next.facepaint_bits == u32::MAX {
                            0
                        } else {
                            next.facepaint_bits
                        },
                        if next.appearance_bits == u32::MAX {
                            0
                        } else {
                            next.appearance_bits
                        },
                    );
                    (
                        prev_d.skin_overlay_sig() != want_details.skin_overlay_sig(),
                        prev_d.body_hair_sig() != want_details.body_hair_sig(),
                        prev_d.appearance_sig() != want_details.appearance_sig(),
                    )
                };

                if tier_changed || skin_changed || hair_changed || app_changed {
                    let need_skin_refresh = tier_changed || skin_changed;
                    match wardrobe_naked::sync_body_details_on_ped(
                        row.ped,
                        slot,
                        want_details,
                        need_skin_refresh,
                        hair_changed,
                        app_changed,
                    ) {
                        Ok(true) => {
                            tracing::info!(
                                "vi_body [composer]: slot={} ped={:#x} player={is_player} tier={}->{} skin_chg={skin_changed} hair_chg={hair_changed} app_chg={app_changed} Ok",
                                slot.display_name(),
                                row.ped,
                                next.tier,
                                want_tier
                            );
                            next.tier = want_tier;
                            next.details_bits = want_bits;
                            next.facepaint_bits = want_fp_bits;
                            next.appearance_bits = want_app_bits;
                        }
                        Ok(false) => {
                            if !need_skin_refresh && !app_changed {
                                next.details_bits = want_bits;
                                next.facepaint_bits = want_fp_bits;
                                next.appearance_bits = want_app_bits;
                            }
                        }
                        Err(_) => {}
                    }
                }
            }

            if prev.is_none() || next != prev_st {
                if let Ok(mut m) = applied_map.lock() {
                    m.insert(key, next);
                }
            }
        }
        if let Ok(mut m) = applied_map.lock() {
            m.retain(|k, _| live_keys.contains(k));
        }
        state::retain_live_npc_overrides(&live_keys);
        bones::refresh_tracked_skeletons(&bone_entries, &refit_cfg);
        face_lips::refresh_tracked_faces(&face_entries);
    }
}

/// Entry point invoked automatically by `xinput1_4.dll` right before the game's `mainCRTStartup`.
#[unsafe(no_mangle)]
pub extern "C" fn bbc_mod_init(base: usize, tls_index: u32) {
    INIT_ONCE.call_once(|| {
        init_logging();
        rva::BASE.store(base, Ordering::Release);
        rva::TLS_INDEX.store(tls_index, Ordering::Release);
        let root = state::init();
        let has_sdk = sdk::init();

        sdk::host_log(&format!(
            "VI Body Studio v{} initializing (base={base:#x}, tls={tls_index}, sdk={has_sdk}, store={})",
            env!("CARGO_PKG_VERSION"),
            root.display()
        ));

        morphs::install(base);
        body_details::install(base);
        bones::install(base);
        face_lips::install(base);
        wardrobe_cam::install(base);
        wardrobe_studio::install(base);
        wardrobe_naked::install_stream_hook(base);
        obody_target::install(base);
        obody_naked::install(base);
        obody_ui::install(base);
        mod_settings::register_all();

        match unsafe {
            detour::detour_or_chain(
                base + rva::RVA_SCR_UPDATE_ALL,
                rva::ENTRY_SCR_UPDATE_ALL,
                &[],
                hook_scr_update_all as *const () as usize,
                &ORIG_SCR_UPDATE_ALL,
            )
        } {
            Ok(mode) => tracing::info!("vi_body: scrThread::UpdateAll tick hook placed ({mode})"),
            Err(e) => tracing::warn!("vi_body: scrThread::UpdateAll hook failed: {e}"),
        }

        tracing::info!("vi_body: initialized cleanly (Wardrobe 'Body Studio' tab + Pause Menu > Mod Settings)");
    });
}
