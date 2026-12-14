//! Optional per-station checkpoints for folder playback.
use super::{AtomicBool, AtomicU64, Arc, FolderPlaylist, Mutex, Ordering, WasapiSink};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{OnceLock, mpsc};
use std::time::Duration;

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

type Bookmark = (u64, u64);
const BACKUP_MS: u64 = 30_000;

// Piggyback on the coordinator's game snapshot. A menu can open while the player
// has chosen to keep the music playing, so track it separately from audio pause.
#[derive(Default)]
pub(super) struct Triggers {
    paused: bool,
    menu: bool,
    ready: bool,
}

impl Triggers {
    pub(super) fn update(&mut self, paused: bool, menu: bool, ready: bool) -> bool {
        let save = (paused && !self.paused) || (menu && !self.menu) || (!ready && self.ready);
        *self = Self { paused, menu, ready };
        save
    }
}

// A single writer owns all disk updates. Keep the most recent request in memory
// so rapidly retuning a station never reads an older on-disk position.
struct Writer {
    latest: Mutex<HashMap<PathBuf, Bookmark>>,
    tx: mpsc::Sender<(PathBuf, Bookmark)>,
}

impl Writer {
    fn start() -> Self {
        let (tx, rx) = mpsc::channel();
        let result = std::thread::Builder::new().name("custom-radio-bookmarks".into()).spawn(move || {
            let mut pending = HashMap::new();
            loop {
                let request = if pending.is_empty() {
                    match rx.recv() {
                        Ok(job) => Some(job),
                        Err(_) => break,
                    }
                } else {
                    // Only a failed write needs a timed wakeup.
                    match rx.recv_timeout(Duration::from_secs(5)) {
                        Ok(job) => Some(job),
                        Err(mpsc::RecvTimeoutError::Timeout) => None,
                        Err(mpsc::RecvTimeoutError::Disconnected) => break,
                    }
                };
                pending.extend(request);
                pending.extend(rx.try_iter());
                pending.retain(|path: &PathBuf, &mut (file, ms)| {
                    if let Err(e) = save(path, file, ms) {
                        tracing::warn!("custom-radio: could not save listening position: {e}");
                        return true;
                    }
                    false
                });
            }
        });
        if let Err(e) = result {
            tracing::warn!("custom-radio: bookmark writer unavailable: {e}");
        }
        Self { latest: Mutex::new(HashMap::new()), tx }
    }

    fn cached(&self, path: &Path) -> Option<Bookmark> {
        self.latest.lock().unwrap_or_else(|e| e.into_inner()).get(path).copied()
    }

    fn enqueue(&self, path: &Path, mark: Bookmark) {
        let mut latest = self.latest.lock().unwrap_or_else(|e| e.into_inner());
        if latest.get(path) != Some(&mark) {
            latest.insert(path.to_owned(), mark);
            let _ = self.tx.send((path.to_owned(), mark));
        }
    }
}

fn parse(text: &str) -> Option<Bookmark> {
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

fn restore(mark: Option<Bookmark>, list: &mut FolderPlaylist) -> u64 {
    let Some((id, offset)) = mark else {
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
    queued_ms: AtomicU64,
    pub seek_ms: AtomicU64,
    pub duration_ms: AtomicU64,
}

impl Track {
    fn timing(&self, played: u64) -> (u64, u64) {
        (self.seek_ms.load(Ordering::Acquire).saturating_add(played), self.duration_ms.load(Ordering::Relaxed))
    }

    fn snapshot(&self, generation: u32, played: u64, event: bool) -> Option<Bookmark> {
        if self.generation != generation || played == 0 {
            return None;
        }
        // The wheel already samples the playback clock. Count played time, not
        // wall time, so pausing never creates a backlog of periodic writes.
        let last = self.queued_ms.load(Ordering::Relaxed);
        if played <= last || (!event && last != 0 && played - last < BACKUP_MS) {
            return None;
        }
        self.queued_ms.store(played, Ordering::Relaxed);
        Some((self.file, self.timing(played).0))
    }
}

pub(super) struct Memory {
    dir: PathBuf,
    writer: OnceLock<Writer>,
    track: Mutex<Option<Arc<Track>>>,
}

impl Memory {
    pub(super) fn new(dir: &Path) -> Self {
        Self { dir: dir.to_owned(), writer: OnceLock::new(), track: Mutex::new(None) }
    }

    pub(super) fn path(&self, station: &str) -> PathBuf {
        self.dir.join(format!("radio-resume-{:016x}.txt", key(station.as_bytes())))
    }

    pub(super) fn tune(&self, path: &Path, playlist: &Mutex<FolderPlaylist>) -> u64 {
        let mark = self.writer.get_or_init(Writer::start).cached(path)
            .or_else(|| std::fs::read_to_string(path).ok().and_then(|s| parse(&s)));
        restore(mark, &mut playlist.lock().unwrap_or_else(|e| e.into_inner()))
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
            queued_ms: AtomicU64::new(0), seek_ms: AtomicU64::new(0), duration_ms: AtomicU64::new(0),
        });
        sink.reset_played_frames();
        *active = Some(Arc::clone(&track));
        Some(track)
    }

    pub(super) fn timing(&self, sink: &WasapiSink, paused: bool) -> Option<(u64, u64)> {
        let active = self.track.lock().unwrap_or_else(|e| e.into_inner());
        let track = active.as_ref()?;
        let played = sink.played_ms();
        if !paused {
            self.capture(track, sink, played, false);
        }
        Some(track.timing(played))
    }

    fn capture(&self, track: &Track, sink: &WasapiSink, played: u64, event: bool) {
        if enabled() && let Some(mark) = track.snapshot(sink.ring.generation(), played, event) {
            self.writer.get_or_init(Writer::start).enqueue(&track.path, mark);
        }
    }

    pub(super) fn checkpoint(&self, sink: &WasapiSink, leaving: bool) {
        let mut active = self.track.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(track) = active.as_ref() {
            self.capture(track, sink, sink.played_ms(), true);
        }
        if leaving {
            *active = None;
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
            queued_ms: AtomicU64::new(0), seek_ms: AtomicU64::new(7000), duration_ms: AtomicU64::new(60_000),
        };
        assert_eq!(track.snapshot(3, 0, true), None);
        assert!(!path.exists());
        for played in [2000, 2270] {
            let (id, offset) = track.snapshot(3, played, true).unwrap();
            save(&path, id, offset).unwrap();
        }
        assert_eq!(track.snapshot(2, 4000, true), None);
        let mark = parse(&std::fs::read_to_string(&path).unwrap());
        assert!(!mem.path("two").exists());
        let mut list = FolderPlaylist::new(vec!["a.wav".into(), file.clone(), "b.wav".into()], true, 42);
        assert_eq!(restore(mark, &mut list), 9270);
        assert_eq!(list.current(), Some(file.as_path()));
        list.order.rotate_left(1);
        assert_eq!(restore(mark, &mut list), 9270);
        assert_eq!(list.current(), Some(file.as_path()));
        let mut other = FolderPlaylist::new(vec!["different.wav".into()], false, 0);
        assert_eq!(restore(mark, &mut other), 0);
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

    #[test]
    fn pause_menu_and_player_exit_are_edge_triggered() {
        let mut state = Triggers::default();
        assert!(!state.update(false, false, true));
        assert!(state.update(true, false, true));
        for _ in 0..1000 {
            assert!(!state.update(true, false, true));
        }
        assert!(!state.update(false, false, true));
        assert!(state.update(false, true, true));
        assert!(!state.update(false, true, true));
        assert!(state.update(false, true, false));
        assert!(!state.update(false, true, false));
        assert!(!state.update(false, false, true));
        assert!(state.update(true, true, true));
    }

    #[test]
    fn event_restarts_the_played_time_backup_and_duplicate_events_are_free() {
        let track = Track {
            path: PathBuf::new(), file: 12, generation: 3,
            queued_ms: AtomicU64::new(0), seek_ms: AtomicU64::new(7000), duration_ms: AtomicU64::new(180_000),
        };
        assert_eq!(track.snapshot(3, 250, false), Some((12, 7250)));
        assert_eq!(track.snapshot(3, 30_249, false), None);
        assert_eq!(track.snapshot(3, 30_250, false), Some((12, 37_250)));
        assert_eq!(track.snapshot(3, 32_000, true), Some((12, 39_000)));
        for _ in 0..1000 {
            assert_eq!(track.snapshot(3, 32_000, true), None);
        }
        assert_eq!(track.snapshot(3, 61_999, false), None);
        assert_eq!(track.snapshot(3, 62_000, false), Some((12, 69_000)));
        assert_eq!(track.snapshot(4, 95_000, true), None);
    }

    #[test]
    fn quick_retune_uses_the_newest_queued_position_without_waiting_for_disk() {
        let mem = Memory::new(Path::new("."));
        let path = mem.path("rapid");
        let (tx, rx) = mpsc::channel();
        let writer = mem.writer.get_or_init(|| Writer { latest: Mutex::new(HashMap::new()), tx });
        let file = PathBuf::from("second.wav");
        let id = track_key(&file);
        let list = Mutex::new(FolderPlaylist::new(vec!["first.wav".into(), file], false, 42));
        writer.enqueue(&path, (id, 4000));
        writer.enqueue(&path, (id, 5500));
        writer.enqueue(&path, (id, 5500));
        assert_eq!(mem.tune(&path, &list), 5500);
        assert_eq!(list.lock().unwrap().cursor, 1);
        assert_eq!(rx.try_iter().count(), 2);
    }

    #[test]
    fn one_hour_of_uninterrupted_playback_queues_120_marks_including_track_start() {
        let track = Track {
            path: PathBuf::new(), file: 1, generation: 1,
            queued_ms: AtomicU64::new(0), seek_ms: AtomicU64::new(0), duration_ms: AtomicU64::new(3_600_000),
        };
        let count = (1..=14_400).filter(|i| track.snapshot(1, i * 250, false).is_some()).count();
        assert_eq!(count, 120);
    }
}
