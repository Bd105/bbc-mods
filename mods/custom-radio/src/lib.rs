//! Standalone Custom Radio & Dual-Mode Spotify plugin DLL (`mods\custom_radio.dll`).
//!
//! Loaded automatically by universal `bin\xinput1_4.dll` right before the game's first instruction,
//! communicating with `bin\bbc_mods.dll` through its stable C-ABI Plugin SDK.

pub mod audio;
pub mod config;
pub mod decoder;
pub mod feed;
pub mod game_bridge;
pub mod icons;
pub mod lang;
pub mod native_stations;
mod outputs;
pub mod phone_app;
pub mod phone_screen;
pub mod player_art;
pub mod radio;
pub mod sdk;
pub mod spotify_api;
pub mod spotify_smtc;
pub mod station_icons;
pub mod streams;
pub mod text_names;
pub mod tile_store;
pub mod util;
pub mod wheel;
pub mod ytdlp;

use std::fs::OpenOptions;
use std::path::PathBuf;
use std::sync::Once;

static INIT_ONCE: Once = Once::new();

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
    let log_path = log_dir.join("custom-radio.log");
    if let Ok(file) = OpenOptions::new().create(true).write(true).truncate(true).open(&log_path) {
        let _ = tracing_subscriber::fmt()
            .with_ansi(false)
            .with_target(false)
            .with_writer(std::sync::Mutex::new(file))
            .try_init();
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn bbc_mod_init(base: usize, tls_index: u32) {
    INIT_ONCE.call_once(|| {
        init_logging();
        tracing::info!(
            "custom_radio.dll v{} initializing (base={base:#x}, tls_index={tls_index})",
            env!("CARGO_PKG_VERSION")
        );
        if !sdk::init(tls_index) {
            tracing::warn!("custom_radio.dll: bbc_mods.dll C-ABI SDK not found; aborting init");
            return;
        }
        radio::install(base);
    });
}
