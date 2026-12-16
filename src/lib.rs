//! bbc-mods: pause-menu entries with native settings screens, and pick-your-own gameplay mods.
//!
//! Every module is opt-in: nothing happens unless the host calls its `install`. Gameplay mods are
//! separate crates in `mods/`. See README.md.

pub mod host;
pub mod native_screen;
pub mod pause_entries;
pub mod settings;
pub mod switches;

use std::sync::atomic::{AtomicBool, Ordering};

/// Set while the local player is clocked into an interior club stage shift so existing
/// VolumeLock / input hooks lift only the verified jump/climb/vault stage locks (restored on clock-out).
static CLUB_STAGE_UNLOCK: AtomicBool = AtomicBool::new(false);

#[inline]
pub fn set_club_stage_unlock(active: bool) {
    CLUB_STAGE_UNLOCK.store(active, Ordering::Release);
}

#[inline]
pub fn club_stage_unlock_active() -> bool {
    CLUB_STAGE_UNLOCK.load(Ordering::Acquire)
}
