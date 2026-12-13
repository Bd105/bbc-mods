//! `vi_body.dll` — Native CBBE / BodySlide Runtime Plugin for GTA 6 (LARP + VISF + BBC Mods).
//!
//! Loaded automatically by `xinput1_4.dll` from `<larp_root>\mods\vi_body.dll` right before GTA 6's
//! entry point executes. Safely chains onto VISF & BBC Mods hooks with zero conflicts.
//!
//! Native in-game UI (Keyboard, Mouse, Xbox & DualSense — zero toast hacks):
//! 1. **Safehouse Wardrobe → `Body Studio` tab** (`wardrobe_studio.rs`): live body sliders & preset
//!    browser directly alongside GTA 6's real rendered 3D player model and native Wardrobe camera.
//! 2. **Pause Menu → `Mod Settings` → `Body Studio`** (`mod_settings.rs`): 4 tabs of native Rockstar
//!    sliders & toggles for all 4 characters (`Mandy`, `Vicky`, `Lucia`, `Jason`) from anywhere.

mod bones;
mod detour;
mod mod_settings;
mod morphs;
mod rva;
mod sdk;
mod state;
mod wardrobe_naked;
mod wardrobe_studio;

use std::collections::HashMap;
use std::fs::OpenOptions;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Mutex, Once, OnceLock};
use std::time::Instant;

use body_core::{BodyPreset, CharacterSlot};

static INIT_ONCE: Once = Once::new();
static CLOCK: OnceLock<Instant> = OnceLock::new();
static ORIG_SCR_UPDATE_ALL: AtomicUsize = AtomicUsize::new(0);

static LAST_HOT_RELOAD_MS: AtomicU64 = AtomicU64::new(0);
static LAST_PED_SCAN_MS: AtomicU64 = AtomicU64::new(0);
static LAST_APPLIED_GEN: AtomicU64 = AtomicU64::new(0);
static APPLIED_PEDS: OnceLock<Mutex<HashMap<(usize, u32), (u64, bool)>>> = OnceLock::new();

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

    // 1. Poll external offline 3D Studio changes every 200 ms.
    let last_hr = LAST_HOT_RELOAD_MS.load(Ordering::Relaxed);
    if now.saturating_sub(last_hr) >= 200 {
        LAST_HOT_RELOAD_MS.store(now, Ordering::Relaxed);
        if state::poll_hot_reload() {
            wardrobe_studio::refresh_all_labels(now);
        }
    }

    // 2. Tick native Wardrobe Body Studio Left/Right slider scrubbing.
    wardrobe_studio::tick(now);

    let cur_gen = state::generation();
    let dirty = LAST_APPLIED_GEN.swap(cur_gen, Ordering::AcqRel) != cur_gen;
    let scan_due = now.saturating_sub(LAST_PED_SCAN_MS.load(Ordering::Relaxed)) >= 150;

    if dirty || scan_due {
        LAST_PED_SCAN_MS.store(now, Ordering::Relaxed);
        morphs::update_desired_tiers();

        let mut tracked: Vec<(usize, rva::Vec3, CharacterSlot)> = Vec::new();
        rva::for_each_tracked_ped(|ped, pos, slot| {
            tracked.push((ped, pos, slot));
        });

        let enabled = state::is_enabled();
        let allow_npcs = state::apply_to_npcs();
        let refit_cfg = state::garment_refit();
        let player = rva::local_player_ped();
        let mut bone_entries: Vec<(usize, CharacterSlot, BodyPreset)> = Vec::new();
        let mut live_keys: Vec<(usize, u32)> = Vec::with_capacity(tracked.len());
        let applied_map = APPLIED_PEDS.get_or_init(|| Mutex::new(HashMap::new()));

        for &(ped, _, slot) in &tracked {
            let handle = unsafe { rva::rd::<u32>(ped + rva::ENT_HANDLE_OFF) }.unwrap_or(0);
            let key = (ped, handle);
            live_keys.push(key);

            let is_player = player == Some(ped);
            let eligible = enabled && (is_player || allow_npcs);
            let desired = if eligible {
                state::effective_preset(slot).filter(|p| !p.is_vanilla_passthrough())
            } else {
                None
            };

            let prev = applied_map.lock().ok().and_then(|m| m.get(&key).copied());
            let (prev_gen, was_morphed) = prev.unwrap_or((u64::MAX, false));

            if let Some(preset) = desired {
                if dirty || prev_gen != cur_gen || !was_morphed {
                    let (e_ok, r_ok) = morphs::apply_morphs_to_ped(ped, slot, &preset);
                    if dirty {
                        tracing::info!(
                            "vi_body [apply]: slot={} preset={:?} expr={e_ok} rig={r_ok}",
                            slot.display_name(),
                            preset.name
                        );
                    }
                    if let Ok(mut m) = applied_map.lock() {
                        m.insert(key, (cur_gen, true));
                    }
                }
                if !preset.bones.is_neutral() || bones::needs_garment_refit(&preset, &refit_cfg) {
                    if let Some(skel) = rva::entity_skeleton(ped) {
                        bone_entries.push((skel, slot, preset.clone()));
                    }
                }
            } else if was_morphed {
                // Restore each character's exact literal GTA 6 Look 0 stock body shape (not all-zero!).
                let stock = BodyPreset::vanilla_character(slot);
                let _ = morphs::apply_morphs_to_ped(ped, slot, &stock);
                if let Ok(mut m) = applied_map.lock() {
                    m.insert(key, (cur_gen, false));
                }
            }
        }
        if let Ok(mut m) = applied_map.lock() {
            m.retain(|k, _| live_keys.contains(k));
        }
        bones::refresh_tracked_skeletons(&bone_entries, &refit_cfg);
    }
}

/// Entry point invoked automatically by `xinput1_4.dll` right before GTA 6's `mainCRTStartup`.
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
        bones::install(base);
        wardrobe_studio::install(base);
        wardrobe_naked::install_stream_hook(base);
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
