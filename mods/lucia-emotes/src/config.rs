//! Persistent user configuration (`mods\lucia_emotes\config.json`) + Pause Menu > Mod Settings state.

use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use serde::{Deserialize, Serialize};

use crate::sdk;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct EmoteConfig {
    pub enabled: bool,
    pub move_to_cancel: bool,
    pub expressions_enabled: bool,
    pub panim_jiggle_enabled: bool,
    pub default_mood_idx: usize,
}

impl Default for EmoteConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            move_to_cancel: true,
            expressions_enabled: true,
            panim_jiggle_enabled: true,
            default_mood_idx: 1, // Flirty Smile
        }
    }
}

pub static ENABLED: AtomicBool = AtomicBool::new(true);
pub static MOVE_TO_CANCEL: AtomicBool = AtomicBool::new(true);
pub static EXPRESSIONS_ENABLED: AtomicBool = AtomicBool::new(true);
pub static PANIM_JIGGLE_ENABLED: AtomicBool = AtomicBool::new(true);
pub static DEFAULT_MOOD_IDX: AtomicUsize = AtomicUsize::new(1);

fn config_path() -> PathBuf {
    sdk::data_dir().join("config.json")
}

pub fn load() {
    let p = config_path();
    let cfg = fs::read_to_string(&p)
        .ok()
        .and_then(|s| serde_json::from_str::<EmoteConfig>(&s).ok())
        .unwrap_or_default();
    ENABLED.store(cfg.enabled, Ordering::Release);
    MOVE_TO_CANCEL.store(cfg.move_to_cancel, Ordering::Release);
    EXPRESSIONS_ENABLED.store(cfg.expressions_enabled, Ordering::Release);
    PANIM_JIGGLE_ENABLED.store(cfg.panim_jiggle_enabled, Ordering::Release);
    DEFAULT_MOOD_IDX.store(cfg.default_mood_idx.min(4), Ordering::Release);
    crate::face::set_mood(crate::face::FaceMood::from_usize(cfg.default_mood_idx));
    if !p.exists() {
        save();
    }
}

pub fn save() {
    let cfg = EmoteConfig {
        enabled: ENABLED.load(Ordering::Acquire),
        move_to_cancel: MOVE_TO_CANCEL.load(Ordering::Acquire),
        expressions_enabled: EXPRESSIONS_ENABLED.load(Ordering::Acquire),
        panim_jiggle_enabled: PANIM_JIGGLE_ENABLED.load(Ordering::Acquire),
        default_mood_idx: DEFAULT_MOOD_IDX.load(Ordering::Acquire),
    };
    let dir = sdk::data_dir();
    let _ = fs::create_dir_all(&dir);
    if let Ok(json) = serde_json::to_string_pretty(&cfg) {
        let _ = fs::write(config_path(), json);
    }
}

#[inline]
pub fn enabled() -> bool {
    ENABLED.load(Ordering::Acquire)
}

#[inline]
pub fn move_to_cancel() -> bool {
    MOVE_TO_CANCEL.load(Ordering::Acquire)
}

#[inline]
pub fn expressions_enabled() -> bool {
    EXPRESSIONS_ENABLED.load(Ordering::Acquire)
}

#[inline]
pub fn panim_jiggle_enabled() -> bool {
    PANIM_JIGGLE_ENABLED.load(Ordering::Acquire)
}
