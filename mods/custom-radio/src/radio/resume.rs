//! Optional per-station checkpoints for folder playback.
use super::{AtomicBool, AtomicU64, Arc, FolderPlaylist, Mutex, Ordering, WasapiSink};
use std::path::{Path, PathBuf};

static ENABLED: AtomicBool = AtomicBool::new(false);

pub(super) extern "C" fn enabled() -> bool {
    ENABLED.load(Ordering::Acquire)
}

pub(super) extern "C" fn set_enabled(on: bool) {
    ENABLED.store(on, Ordering::Release);
}

// Never place a station ID or a track name directly in the save file or its path.
fn key(bytes: &[u8]) -> u64 {
    u64::from_le_bytes(crate::util::sha256(bytes)[..8].try_into().unwrap())
}

fn track_key(file: &Path) -> u64 {
    key(file.as_os_str().as_encoded_bytes())
}

fn parse(text: &str) -> Option<(u64, u64)> {
    let (id, ms) = text.trim().split_once(' ')?;
    let offset = ms.parse::<u64>().ok()?;
    if id.len() != 16 || offset > 86_400_000 {
        return None;
    }
    Some((u64::from_str_radix(id, 16).ok()?, offset))
}

fn save(path: &Path, file: u64, offset: u64) -> std::io::Result<()> {
    let temp = path.with_extension("txt.tmp");
    std::fs::write(&temp, format!("{file:016x} {offset}\n"))?;
    std::fs::rename(temp, path)
}

fn restore(path: &Path, list: &mut FolderPlaylist) -> u64 {
    let Some((id, offset)) = std::fs::read_to_string(path).ok().and_then(|s| parse(&s)) else {
        return 0;
    };
    let Some(i) = list.order.iter().position(|&i| track_key(&list.files[i]) == id) else {
        return 0;
    };
    list.cursor = i;
    offset
}

// Each decoder owns its counters. A late seek from an old worker must not change a new bookmark.
pub(super) struct Track {
    path: PathBuf,
    file: u64,
    generation: u32,
    saved_ms: AtomicU64,
    pub seek_ms: AtomicU64,
    pub duration_ms: AtomicU64,
}

impl Track {
    fn timing(&self, played: u64) -> (u64, u64) {
        (self.seek_ms.load(Ordering::Acquire).saturating_add(played), self.duration_ms.load(Ordering::Relaxed))
    }

    fn checkpoint(&self, generation: u32, played: u64) -> std::io::Result<()> {
        if self.generation != generation || played == 0 {
            return Ok(());
        }
        let (position, _) = self.timing(played);
        if self.saved_ms.load(Ordering::Relaxed) != position {
            save(&self.path, self.file, position)?;
            self.saved_ms.store(position, Ordering::Relaxed);
        }
        Ok(())
    }
}

pub(super) struct Memory {
    dir: PathBuf,
    track: Mutex<Option<Arc<Track>>>,
}

impl Memory {
    pub(super) fn new(dir: &Path) -> Self {
        Self { dir: dir.to_owned(), track: Mutex::new(None) }
    }

    pub(super) fn path(&self, station: &str) -> PathBuf {
        self.dir.join(format!("radio-resume-{:016x}.txt", key(station.as_bytes())))
    }

    pub(super) fn tune(&self, path: &Path, playlist: &Mutex<FolderPlaylist>) -> u64 {
        restore(path, &mut playlist.lock().unwrap_or_else(|e| e.into_inner()))
    }

    pub(super) fn begin(
        &self, path: &Path, file: &Path, generation: u32, sink: &WasapiSink, stop: &AtomicBool,
    ) -> Option<Arc<Track>> {
        let mut active = self.track.lock().unwrap_or_else(|e| e.into_inner());
        if sink.ring.generation() != generation || stop.load(Ordering::Acquire) {
            return None;
        }
        let track = Arc::new(Track {
            path: path.to_owned(), file: track_key(file), generation,
            saved_ms: AtomicU64::new(0), seek_ms: AtomicU64::new(0), duration_ms: AtomicU64::new(0),
        });
        sink.reset_played_frames();
        *active = Some(Arc::clone(&track));
        Some(track)
    }

    pub(super) fn timing(&self, sink: &WasapiSink) -> Option<(u64, u64)> {
        let active = self.track.lock().unwrap_or_else(|e| e.into_inner());
        active.as_ref().map(|t| t.timing(sink.played_ms()))
    }

    pub(super) fn checkpoint(&self, sink: &WasapiSink, leaving: bool) {
        let (track, played) = {
            let mut active = self.track.lock().unwrap_or_else(|e| e.into_inner());
            let track = if leaving { active.take() } else { active.clone() };
            (track, sink.played_ms())
        };
        if enabled() && let Some(track) = track
            && let Err(e) = track.checkpoint(sink.ring.generation(), played)
        {
            tracing::warn!("custom-radio: could not save listening position: {e}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bookmarks_follow_files_across_reordering_and_ignore_deleted_tracks() {
        let dir = std::env::temp_dir().join(format!("radio-resume-{}", std::process::id()));
        std::fs::create_dir(&dir).unwrap();
        let mem = Memory::new(&dir);
        let path = mem.path("one");
        let file = PathBuf::from("local/music/track.wav");
        let track = Track {
            path: path.clone(), file: track_key(&file), generation: 3,
            saved_ms: AtomicU64::new(0), seek_ms: AtomicU64::new(7000), duration_ms: AtomicU64::new(60_000),
        };
        track.checkpoint(3, 0).unwrap();
        assert!(!path.exists());
        track.checkpoint(3, 2000).unwrap();
        track.checkpoint(3, 2270).unwrap();
        track.checkpoint(2, 4000).unwrap();
        assert!(!mem.path("two").exists());
        let mut list = FolderPlaylist::new(vec!["a.wav".into(), file.clone(), "b.wav".into()], true, 42);
        assert_eq!(restore(&path, &mut list), 9270);
        assert_eq!(list.current(), Some(file.as_path()));
        list.order.rotate_left(1);
        assert_eq!(restore(&path, &mut list), 9270);
        assert_eq!(list.current(), Some(file.as_path()));
        let mut other = FolderPlaylist::new(vec!["different.wav".into()], false, 0);
        assert_eq!(restore(&path, &mut other), 0);
        assert_eq!(other.cursor, 0);
        std::fs::remove_file(path).unwrap();
        std::fs::remove_dir(dir).unwrap();
    }

    #[test]
    fn invalid_checkpoints_are_ignored() {
        for value in ["", "x 100", "0000000000000000 invalid", "0000000000000000 9999999999999"] {
            assert_eq!(parse(value), None);
        }
    }
}
