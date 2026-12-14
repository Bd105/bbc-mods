//! Remember the player's volume separately from the station editor's default.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

const FILE: &str = "radio-volume.txt";

pub(super) struct VolumeMemory {
    path: PathBuf,
    default: u8,
    saved: (u8, u8),
    retry_after: Option<Instant>,
}

impl VolumeMemory {
    pub(super) fn load(dir: &Path, default: u8) -> (Self, u8) {
        let path = dir.join(FILE);
        let saved = fs::read_to_string(&path)
            .ok()
            .and_then(|text| parse(&text))
            .unwrap_or((default, default));
        let initial = if saved.0 == default { saved.1 } else { default };
        (Self { path, default, saved, retry_after: None }, initial)
    }

    // Reloading stations with the same default should leave the player's setting alone.
    pub(super) fn change_default(&mut self, default: u8) -> bool {
        std::mem::replace(&mut self.default, default) != default
    }

    pub(super) fn save_if_changed(&mut self, value: u8) {
        if (self.default, value) == self.saved || self.retry_after.is_some_and(|until| Instant::now() < until) {
            return;
        }
        let tmp = self.path.with_extension("txt.tmp");
        let result = fs::write(&tmp, format!("{} {value}\n", self.default))
            .and_then(|()| fs::rename(&tmp, &self.path));
        match result {
            Ok(()) => {
                self.saved = (self.default, value);
                self.retry_after = None;
            }
            Err(e) => {
                tracing::warn!("custom-radio: could not save volume: {e}");
                self.retry_after = Some(Instant::now() + Duration::from_secs(30));
            }
        }
    }
}

// Store the default alongside the preference so edits to stations.ini take precedence.
fn parse(text: &str) -> Option<(u8, u8)> {
    let (base, value) = text.trim().split_once(' ')?;
    let pair = (base.parse().ok()?, value.parse().ok()?);
    matches!(pair, (5..=100, 5..=100)).then_some(pair)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_invalid_or_partial_state() {
        for text in ["", "70", "70 0", "70 101", "4 50", "70 ten", "80 90 100"] {
            assert_eq!(parse(text), None);
        }
        assert_eq!(parse("5 100\r\n"), Some((5, 100)));
        assert_eq!(parse("100 5"), Some((100, 5)));
    }

    #[test]
    fn remembers_changes_and_respects_editor_defaults() {
        let dir = std::env::temp_dir().join(format!("custom-radio-volume-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let (mut state, initial) = VolumeMemory::load(&dir, 70);
        assert_eq!(initial, 70);
        state.save_if_changed(initial);
        assert!(!dir.join(FILE).exists());

        state.save_if_changed(30);
        state.save_if_changed(20);
        let (mut state, restored) = VolumeMemory::load(&dir, 70);
        assert_eq!(restored, 20);
        assert!(!state.change_default(70));
        assert!(state.change_default(45));
        state.save_if_changed(45);
        assert_eq!(VolumeMemory::load(&dir, 45).1, 45);

        state.save_if_changed(35);
        let (mut state, initial) = VolumeMemory::load(&dir, 60);
        assert_eq!(initial, 60);
        state.save_if_changed(initial);
        assert_eq!(VolumeMemory::load(&dir, 45).1, 45);
        fs::remove_file(dir.join(FILE)).unwrap();
        fs::remove_dir(dir).unwrap();
    }

    #[test]
    fn failed_save_keeps_the_previous_pair_and_backs_off() {
        let mut state = VolumeMemory {
            path: PathBuf::new(), default: 70, saved: (70, 30), retry_after: None,
        };
        state.save_if_changed(20);
        assert_eq!(state.saved, (70, 30));
        assert!(state.retry_after.is_some());
    }
}
