//! Optional playback override for folder stations. Keep the existing shuffle switch as the default.
use super::{CValuesPush, Cmd, c_void, push_cmd};
use crate::audio::FolderPlaylist;
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Instant;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
#[repr(usize)]
pub(crate) enum Mode {
    #[default]
    Inherit,
    Sequential,
    Shuffle,
    RepeatOne,
}

const MODES: [(Mode, &str, &str); 4] = [
    (Mode::Inherit, "default", "Use existing settings"),
    (Mode::Sequential, "sequential", "Sequential"),
    (Mode::Shuffle, "shuffle", "Shuffle"),
    (Mode::RepeatOne, "repeat-one", "Repeat one"),
];
const FILE: &str = "radio-playback.txt";
static ACTIVE: AtomicUsize = AtomicUsize::new(0);

fn read(dir: &Path) -> Mode {
    let text = std::fs::read_to_string(dir.join(FILE)).unwrap_or_default();
    MODES.iter().find(|(_, key, _)| *key == text.trim()).map(|v| v.0).unwrap_or_default()
}

pub(super) fn load(dir: &Path) {
    ACTIVE.store(read(dir) as usize, Ordering::Release);
}

pub(super) fn save(dir: &Path, mode: Mode) -> std::io::Result<()> {
    let path = dir.join(FILE);
    let tmp = path.with_extension("txt.tmp");
    std::fs::write(&tmp, MODES[mode as usize].1)?;
    std::fs::rename(tmp, path)
}

pub(super) extern "C" fn values(ctx: *mut c_void, push: CValuesPush) {
    for (_, _, label) in MODES {
        push(ctx, label.as_ptr(), label.len());
    }
}

pub(super) extern "C" fn get() -> usize {
    ACTIVE.load(Ordering::Acquire)
}

pub(super) extern "C" fn set(index: usize) {
    if index < MODES.len() && ACTIVE.swap(index, Ordering::AcqRel) != index {
        push_cmd(Cmd::UpdatePlayback);
    }
}

pub(super) fn current() -> Mode {
    MODES[get()].0
}

impl FolderPlaylist {
    pub(super) fn apply_mode(&mut self, mode: Mode) {
        if self.mode == mode {
            return;
        }
        let file = self.order.get(self.cursor).copied();
        self.mode = mode;
        self.order = if mode == Mode::Shuffle || (mode == Mode::Inherit && self.default_shuffle) {
            self.shuffle_seed = self.shuffle_seed.wrapping_add(0x9e37_79b9_7f4a_7c15);
            crate::audio::shuffle_indices(self.files.len(), self.shuffle_seed)
        } else {
            (0..self.files.len()).collect()
        };
        self.cursor = self.order.iter().position(|&i| Some(i) == file).unwrap_or(0);
    }

    pub(super) fn finished_track(&mut self) {
        if self.mode == Mode::RepeatOne {
            self.track_offset_ms = 0;
            self.started_at = Instant::now();
            return;
        }
        if self.mode == Mode::Shuffle && self.order.len() > 1 && self.cursor + 1 == self.order.len() {
            let last = self.order[self.cursor];
            self.shuffle_seed = self.shuffle_seed.wrapping_add(0x9e37_79b9_7f4a_7c15);
            self.order = crate::audio::shuffle_indices(self.files.len(), self.shuffle_seed);
            if self.order[0] == last {
                self.order.swap(0, 1);
            }
        }
        self.next();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn playlist(len: usize) -> FolderPlaylist {
        FolderPlaylist::new((0..len).map(|i| format!("{i}.wav").into()).collect(), true, 7)
    }

    #[test]
    fn preserving_current_track_and_offset_when_switching_modes() {
        let mut p = playlist(12);
        p.next();
        let file = p.current().unwrap().to_owned();
        p.track_offset_ms = 12_345;
        for (mode, _, _) in MODES.into_iter().cycle().take(24) {
            p.apply_mode(mode);
            assert_eq!(p.current(), Some(file.as_path()));
            assert_eq!(p.track_offset_ms, 12_345);
            if mode == Mode::Sequential {
                assert_eq!(p.order, (0..12).collect::<Vec<_>>());
            }
        }
    }

    #[test]
    fn repeat_one_allows_manual_navigation_and_error_recovery() {
        let mut p = playlist(3);
        p.apply_mode(Mode::RepeatOne);
        let i = p.cursor;
        p.track_offset_ms = 123;
        p.finished_track();
        assert_eq!((p.cursor, p.track_offset_ms), (i, 0));
        p.next();
        assert_ne!(p.cursor, i);
        p.prev();
        assert_eq!(p.cursor, i);
    }

    #[test]
    fn shuffle_rounds_cover_every_track_and_avoid_boundary_repeats() {
        for n in [0, 1, 2, 60] {
            let mut p = playlist(n);
            p.apply_mode(Mode::Shuffle);
            for _ in 0..20 {
                let mut all = p.order.clone();
                all.sort_unstable();
                assert_eq!(all, (0..n).collect::<Vec<_>>());
                p.cursor = n.saturating_sub(1);
                let last = p.current().map(Path::to_owned);
                p.finished_track();
                if n > 1 {
                    assert_ne!(p.current(), last.as_deref());
                }
            }
        }
    }

    #[test]
    fn settings_round_trip_and_invalid_values_fall_back() {
        let dir = std::env::temp_dir().join(format!("radio-mode-{}", std::process::id()));
        std::fs::create_dir(&dir).unwrap();
        assert_eq!(read(&dir), Mode::Inherit);
        for (mode, _, _) in MODES {
            save(&dir, mode).unwrap();
            assert_eq!(read(&dir), mode);
        }
        std::fs::write(dir.join(FILE), "broken").unwrap();
        assert_eq!(read(&dir), Mode::Inherit);
        std::fs::remove_file(dir.join(FILE)).unwrap();
        std::fs::remove_dir(dir).unwrap();
    }
}
