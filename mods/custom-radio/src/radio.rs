//! Custom Radio & Dual-Mode Spotify Coordinator (calibrated stock-level loudness + live the Xbox title
//! Dynamic Mixer ducking for phone calls, NPC dialogue, cutscenes, and Audio Settings sliders).

mod volume;

use std::collections::HashMap;
use std::ffi::c_void;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU64, AtomicUsize, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use crate::audio::{
    FolderPlaylist, NowPlaying, WasapiSink, decode_local_file, decode_with_ffmpeg,
    decode_with_media_foundation, shuffle_indices,
};
use crate::config::{
    RadioConfig, SpotifyMode, Station, StationKind, collect_audio_files, default_radio_dir,
    larp_root_dir, load_config,
};
use crate::sdk::{self, CValuesPush, ms};
use crate::spotify_api::SpotifyApi;
use crate::util::find_tool;
use crate::ytdlp::{YtTrack, fetch_playlist, resolve_audio_stream_url};
use crate::{game_bridge, icons, native_stations, spotify_smtc, station_icons, streams, wheel};

/// Reference loudness calibration matching the game's built-in car radio.
/// Now that `game_bridge` reads ONLY live Dynamic Mixer ducking deltas (`+0x70`) rather than
/// the static `-19 dB` XML category base, `1.00` for Spotify Desktop (already -14 LUFS normalized)
/// and `0.72` for WASAPI YouTube/MP3 match stock game car radio loudness right out of the box.
const WASAPI_STOCK_RADIO_REF: f32 = 0.72;
const SPOTIFY_STOCK_RADIO_REF: f32 = 1.00;
const WORLD_SET_NEAR_M: f32 = 3.0;
const WORLD_SET_FAR_M: f32 = 25.0;
/// A world radio set's menu opens within this distance of it.
const WORLD_SET_MENU_M: f32 = 4.0;
/// Volume (as the R3 percentage) a world radio set at its "high" setting plays at: the stock car radio level.
const WORLD_SET_BASE_VOLUME_PCT: u8 = 70;
const YT_URL_CACHE_TTL: Duration = Duration::from_secs(2 * 60 * 60);

#[derive(Default)]
struct YtStationCache {
    tracks: Vec<YtTrack>,
    order: Vec<usize>,
    cursor: usize,
    fetching: bool,
    resolved_urls: HashMap<String, (String, Instant)>,
}

static ENABLED: AtomicBool = AtomicBool::new(true);
static SELECTED_STATION: AtomicUsize = AtomicUsize::new(0);
static SPOTIFY_SELECTED: AtomicBool = AtomicBool::new(false);
static USER_PAUSED: AtomicBool = AtomicBool::new(false);
static VOLUME_PCT: AtomicU8 = AtomicU8::new(70);
static PLAY_ON_FOOT: AtomicBool = AtomicBool::new(false);
/// A station picked from the phone's Radio app (Headphones mode): world radio sets nearby no longer retune
/// the player away from it, until the vehicle, a set's own menu or Headphones off take over again.
static PHONE_PICK: AtomicBool = AtomicBool::new(false);
/// The next volume step came from RB + R3 (no menu shows the volume then): a toast says the new level.
static VOLUME_TOAST: AtomicBool = AtomicBool::new(false);
static DUCK_CUTSCENES: AtomicBool = AtomicBool::new(true);
static PAUSE_IN_MENU: AtomicBool = AtomicBool::new(true);
/// Native help texts: the new track's title / artist and the volume after RB + R3, on foot and in a vehicle.
static NOTIFY_TRACK_FOOT: AtomicBool = AtomicBool::new(true);
static NOTIFY_TRACK_VEHICLE: AtomicBool = AtomicBool::new(true);
static NOTIFY_VOLUME_FOOT: AtomicBool = AtomicBool::new(true);
static NOTIFY_VOLUME_VEHICLE: AtomicBool = AtomicBool::new(true);
static SHUFFLE_LOCAL: AtomicBool = AtomicBool::new(true);
static SPOTIFY_MODE: AtomicU8 = AtomicU8::new(SpotifyMode::Auto as u8);
static LAST_TICK_MS: AtomicU64 = AtomicU64::new(0);
static ACTIVE_POS_MS: AtomicU64 = AtomicU64::new(0);
static ACTIVE_DUR_MS: AtomicU64 = AtomicU64::new(0);
static INSTALLED: AtomicBool = AtomicBool::new(false);
static LAST_INPUT_KB: AtomicBool = AtomicBool::new(false);
static KEEP_CUSTOM_OVERRIDE: AtomicBool = AtomicBool::new(false);

fn last_station_file(root: &std::path::Path) -> PathBuf {
    root.join("cache").join("last_station.txt")
}

fn load_last_station_id(root: &std::path::Path) -> Option<String> {
    std::fs::read_to_string(last_station_file(root))
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

fn save_last_station_id(root: &std::path::Path, id: &str) {
    let p = last_station_file(root);
    if let Some(dir) = p.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let _ = std::fs::write(p, id);
}

#[derive(Clone, Debug)]
enum Cmd {
    SelectStation(usize),
    NextStation,
    PrevStation,
    NextTrack,
    PrevTrack,
    TogglePlayPause,
    ReloadConfig,
    VolumeStep,
    VolumeDelta(i8),
    UpdatePlayback,
    RefreshWheelLabels,
}

struct Runtime {
    cfg: Mutex<RadioConfig>,
    now_playing: Arc<Mutex<NowPlaying>>,
    cmds: Mutex<Vec<Cmd>>,
    sink: Arc<WasapiSink>,
    current_dur_ms: Arc<AtomicU64>,
    current_seek_ms: Arc<AtomicU64>,
    spotify_api: Arc<SpotifyApi>,
    stop_stream: Arc<AtomicBool>,
    station_gen: AtomicUsize,
    resume: resume::Memory,
}

static RT: OnceLock<Arc<Runtime>> = OnceLock::new();

/// The vehicle radio is switched off (A in the radio menu): the menu shows the game's own text then.
static CAR_RADIO_OFF: AtomicBool = AtomicBool::new(false);

/// On foot: a switched-on world radio set within earshot plays one of our stations.
static SET_PLAYS_OURS: AtomicBool = AtomicBool::new(false);

pub fn world_set_plays_ours() -> bool {
    SET_PLAYS_OURS.load(Ordering::Acquire)
}

/// 1-based custom station playing now (0 = none / stock).
pub fn active_station() -> usize {
    SELECTED_STATION.load(Ordering::Acquire)
}

pub fn car_radio_off() -> bool {
    CAR_RADIO_OFF.load(Ordering::Acquire)
}

pub fn play_on_foot_enabled() -> bool {
    PLAY_ON_FOOT.load(Ordering::Relaxed)
}

pub fn is_enabled() -> bool {
    ENABLED.load(Ordering::Relaxed)
}

pub fn is_spotify_selected() -> bool {
    SPOTIFY_SELECTED.load(Ordering::Acquire)
}

pub fn current_volume_pct() -> u8 {
    VOLUME_PCT.load(Ordering::Relaxed)
}

pub fn last_input_was_keyboard() -> bool {
    LAST_INPUT_KB.load(Ordering::Relaxed)
}

pub fn active_now_playing() -> Option<NowPlaying> {
    if !is_enabled() || SELECTED_STATION.load(Ordering::Acquire) == 0 {
        return None;
    }
    let rt = RT.get()?;
    let np = rt.now_playing.lock().unwrap_or_else(|e| e.into_inner()).clone();
    if np.station.is_empty() { None } else { Some(np) }
}

pub fn configured_stations_summary() -> Vec<(String, StationKind)> {
    let Some(rt) = RT.get() else { return Vec::new() };
    let c = rt.cfg.lock().unwrap_or_else(|e| e.into_inner());
    c.stations.iter().map(|s| (s.name.clone(), s.kind.clone())).collect()
}

pub fn active_timing_ms() -> (usize, u64, u64) {
    (
        SELECTED_STATION.load(Ordering::Acquire),
        ACTIVE_POS_MS.load(Ordering::Relaxed),
        ACTIVE_DUR_MS.load(Ordering::Relaxed),
    )
}

/// Commands from the phone's Radio app (`phone_app.rs`).
pub enum PhoneCmd {
    TogglePlayPause,
    NextTrack,
    PrevTrack,
    /// Next (+1) / previous (-1) custom station, never the stock radio.
    StationStep(i32),
    /// Volume step (20 / 40 / 70 / 100 %), as R3 in a vehicle.
    VolumeStep,
}

/// Play/pause on foot (the phone's player or RB + D-Pad down): playing puts the headphones on (Headphones mode,
/// `play_on_foot`), pausing takes them off; a native toast says which, with the RB chords.
fn headphones_toggle() {
    let station = SELECTED_STATION.load(Ordering::Acquire);
    let playing = PLAY_ON_FOOT.load(Ordering::Acquire) && !USER_PAUSED.load(Ordering::Acquire) && station != 0;
    if playing {
        PLAY_ON_FOOT.store(false, Ordering::Release);
        push_cmd(Cmd::TogglePlayPause);
        tracing::info!("custom-radio: pause on foot -> headphones off");
        crate::feed::request(crate::feed::Msg::Text(crate::lang::Text::HeadphonesOff), 3.0);
    } else {
        PLAY_ON_FOOT.store(true, Ordering::Release);
        // A station is picked when none is (`Cmd::TogglePlayPause`), else it resumes; already playing: nothing.
        if station == 0 || USER_PAUSED.load(Ordering::Acquire) {
            push_cmd(Cmd::TogglePlayPause);
        }
        tracing::info!("custom-radio: play on foot -> headphones on");
        crate::feed::request(crate::feed::Msg::Text(crate::lang::Text::HeadphonesOn), 6.0);
    }
    PHONE_PICK.store(true, Ordering::Release);
    wheel::request_redraw();
}

pub fn phone_command(cmd: PhoneCmd) {
    if matches!(cmd, PhoneCmd::TogglePlayPause) && !game_bridge::snapshot().in_vehicle {
        headphones_toggle();
        return;
    }
    if matches!(cmd, PhoneCmd::StationStep(_)) {
        PHONE_PICK.store(true, Ordering::Release);
    }
    tracing::info!("custom-radio phone: command {}", match &cmd {
        PhoneCmd::TogglePlayPause => "play/pause".to_string(),
        PhoneCmd::NextTrack => "next track".to_string(),
        PhoneCmd::PrevTrack => "previous track".to_string(),
        PhoneCmd::StationStep(d) => format!("station step {d}"),
        PhoneCmd::VolumeStep => "volume step".to_string(),
    });
    push_cmd(match cmd {
        PhoneCmd::TogglePlayPause => Cmd::TogglePlayPause,
        PhoneCmd::NextTrack => Cmd::NextTrack,
        PhoneCmd::PrevTrack => Cmd::PrevTrack,
        PhoneCmd::VolumeStep => Cmd::VolumeStep,
        PhoneCmd::StationStep(d) => {
            let n = configured_stations_summary().len() as i32;
            if n == 0 {
                return;
            }
            let cur = active_station() as i32;
            let target = if cur == 0 { if d < 0 { n } else { 1 } } else { (cur - 1 + d).rem_euclid(n) + 1 };
            Cmd::SelectStation(target as usize)
        }
    });
}

fn push_cmd(cmd: Cmd) {
    if let Some(rt) = RT.get() {
        rt.cmds.lock().unwrap_or_else(|e| e.into_inner()).push(cmd);
    }
}

/// Called from `wheel.rs`'s natives-lock hook on the script thread.
pub fn tick() {
    if !INSTALLED.load(Ordering::Relaxed) {
        return;
    }
    wheel::redraw_if_needed();
    crate::phone_app::tick();
    crate::feed::post_pending();
    let now = ms() as u64;
    if now.saturating_sub(LAST_TICK_MS.load(Ordering::Relaxed)) < 100 {
        return;
    }
    LAST_TICK_MS.store(now, Ordering::Relaxed);
    game_bridge::poll_from_script_tick();
    track_toast();
}

/// Title + artist of the track shown last in a toast.
static TOAST_TRACK: Mutex<String> = Mutex::new(String::new());

/// A new track (skipped or next) shows its title and artist in a toast: in a vehicle with its radio on, or on
/// foot with the headphones on.
fn track_toast() {
    let Some(np) = active_now_playing() else { return };
    let key = format!("{}\u{1}{}", np.title, np.artist);
    let mut last = TOAST_TRACK.lock().unwrap_or_else(|e| e.into_inner());
    if *last == key {
        return;
    }
    let first = last.is_empty();
    *last = key;
    let heard = if game_bridge::snapshot().in_vehicle {
        NOTIFY_TRACK_VEHICLE.load(Ordering::Relaxed) && !CAR_RADIO_OFF.load(Ordering::Acquire)
    } else {
        NOTIFY_TRACK_FOOT.load(Ordering::Relaxed) && PLAY_ON_FOOT.load(Ordering::Acquire)
    };
    if first || !heard || !np.playing || np.title.is_empty() {
        return;
    }
    let by = if np.artist.is_empty() { np.station.clone() } else { format!("{}  ·  {}", np.artist, np.station) };
    crate::feed::request_minor(crate::feed::Msg::Raw(format!("{}\n{by}", np.title)), 4.0);
}

/// Computes the calibrated linear output gain for Custom Radio (WASAPI) or Spotify Desktop,
/// matching stock game car radio loudness + Pause Menu Audio sliders + live Dynamic Mixer ducking
/// (Lucia phone calls, NPC dialogue, cutscenes, weapon wheel, etc.).
pub fn compute_calibrated_gain(
    volume_pct: u8,
    is_spotify: bool,
    snap: &game_bridge::GameSnapshot,
    duck_enabled: bool,
    on_foot_mode: bool,
) -> f32 {
    let user_norm = (volume_pct.clamp(0, 100) as f32) / 100.0;
    // Gentle perceptual volume curve (exponent 1.3) so 70% sits cleanly at stock car radio level
    // (~0.63 * ref) while 100% reaches full reference loudness.
    let user_curve = user_norm.powf(1.3);
    let ref_scale = if is_spotify { SPOTIFY_STOCK_RADIO_REF } else { WASAPI_STOCK_RADIO_REF };

    // Live the Xbox title Pause Menu > Settings > Audio (Music/Radio × Master) slider.
    let game_slider = snap.game_radio_slider.clamp(0.0, 1.0);

    // Live the Xbox title Dynamic Mixer ducking (Lucia phone calls, NPC dialogue, cutscenes, weapon wheel).
    let mut dynamic_duck = if duck_enabled {
        let d = snap.game_dynamic_duck.clamp(0.0, 1.0);
        // When on foot in Headphones mode, the game's vehicle radio category may be muted because no car
        // radio is active; don't let that silence Headphones playback unless a cutscene is playing.
        if !snap.in_vehicle && on_foot_mode && !snap.in_cutscene && d < 0.05 {
            1.0
        } else {
            d
        }
    } else {
        1.0
    };

    // Extra safety cap during cutscenes even if a specific cutscene doesn't use a Dynamic Mixer patch.
    if duck_enabled && snap.in_cutscene {
        dynamic_duck = dynamic_duck.min(0.20);
    }

    // Native scripted conversation / phone-call ducking (`AUDIO::_IS_ANY_CONVERSATION_PLAYING(false)`):
    // handles phone calls where Dynamic Mixer ducks a child radio category without changing `radio + 0x70`,
    // while never double-attenuating if Dynamic Mixer already ducked lower.
    if duck_enabled && snap.in_conversation {
        dynamic_duck = dynamic_duck.min(0.32);
    }

    (user_curve * ref_scale * game_slider * dynamic_duck).clamp(0.0, 1.0)
}

fn prewarm_youtube_stations(
    rt: &Arc<Runtime>,
    yt_cache: &mut HashMap<String, Arc<Mutex<YtStationCache>>>,
) {
    let yt_stations: Vec<(String, String, String, bool)> = {
        let c = rt.cfg.lock().unwrap_or_else(|e| e.into_inner());
        c.stations
            .iter()
            .filter_map(|s| match &s.kind {
                StationKind::YouTube { url, shuffle } => {
                    Some((s.id.clone(), s.name.clone(), url.clone(), *shuffle))
                }
                _ => None,
            })
            .collect()
    };
    if yt_stations.is_empty() {
        return;
    }
    let Some(ytdlp_path) = resolve_ytdlp(rt) else {
        tracing::warn!("custom-radio youtube prewarm: yt-dlp.exe not found");
        return;
    };

    for (id, name, url, shuffle) in yt_stations {
        let entry = Arc::clone(
            yt_cache
                .entry(id)
                .or_insert_with(|| Arc::new(Mutex::new(YtStationCache::default()))),
        );
        {
            let mut g = entry.lock().unwrap_or_else(|e| e.into_inner());
            if !g.tracks.is_empty() || g.fetching {
                continue;
            }
            g.fetching = true;
        }
        let ytdlp = ytdlp_path.clone();
        let _ = std::thread::Builder::new().name("custom-radio-yt-prewarm".into()).spawn(move || {
            match fetch_playlist(&ytdlp, &url) {
                Ok(tracks) => {
                    let order = if shuffle {
                        shuffle_indices(tracks.len(), ms() as u64 ^ 0x517C_C1B7)
                    } else {
                        (0..tracks.len()).collect()
                    };
                    let first_track = order.first().and_then(|&i| tracks.get(i)).cloned();
                    tracing::info!("custom-radio youtube prewarm ({name}): loaded {} tracks", tracks.len());
                    {
                        let mut g = entry.lock().unwrap_or_else(|e| e.into_inner());
                        g.tracks = tracks;
                        g.order = order;
                        g.cursor = 0;
                        g.fetching = false;
                    }
                    // Pre-resolve Track #1's audio stream URL so tuning in starts almost instantaneously!
                    if let Some(first) = first_track {
                        match resolve_audio_stream_url(&ytdlp, &first.page_url) {
                            Ok(stream_url) => {
                                let mut g = entry.lock().unwrap_or_else(|e| e.into_inner());
                                g.resolved_urls.insert(first.page_url.clone(), (stream_url, Instant::now()));
                                tracing::info!(
                                    "custom-radio youtube prewarm ({name}): ready [{} - {}]",
                                    first.artist,
                                    first.title
                                );
                            }
                            Err(e) => {
                                tracing::warn!("custom-radio youtube prewarm resolve failed ({name}): {e}");
                            }
                        }
                    }
                }
                Err(e) => {
                    entry.lock().unwrap_or_else(|e| e.into_inner()).fetching = false;
                    tracing::warn!("custom-radio youtube prewarm ({name}) failed: {e}");
                }
            }
        });
    }
}

#[derive(Clone, Debug)]
enum SpotifyJob {
    Play(Option<String>),
    Pause,
    Skip(bool),
    SetVolume(f32, bool),
    RestoreVolume,
    PollNowPlaying { station_name: String, expected_gen: usize },
}

fn spawn_spotify_worker(rt: Arc<Runtime>) -> mpsc::Sender<SpotifyJob> {
    let (tx, rx) = mpsc::channel::<SpotifyJob>();
    let _ = std::thread::Builder::new().name("custom-radio-spotify".into()).spawn(move || {
        let mut last_logged_key = String::new();
        let mut logged_none = false;
        while let Ok(job) = rx.recv() {
            match job {
                SpotifyJob::Play(uri) => {
                    spotify_control_play_pause(&rt, true, uri.as_deref());
                    std::thread::sleep(Duration::from_millis(240));
                }
                SpotifyJob::Pause => spotify_control_play_pause(&rt, false, None),
                SpotifyJob::Skip(next) => {
                    spotify_skip(&rt, next);
                    std::thread::sleep(Duration::from_millis(200));
                }
                SpotifyJob::SetVolume(vol, mute) => {
                    let _ = spotify_smtc::set_spotify_session_volume(vol, mute);
                }
                SpotifyJob::RestoreVolume => spotify_smtc::restore_spotify_session_volume(),
                SpotifyJob::PollNowPlaying { station_name, expected_gen } => {
                    if rt.station_gen.load(Ordering::Acquire) != expected_gen {
                        continue;
                    }
                    if let Some(np) = spotify_poll_now_playing(&rt, &station_name) {
                        if rt.station_gen.load(Ordering::Acquire) != expected_gen {
                            continue;
                        }
                        logged_none = false;
                        let key = format!("{} - {} ({})", np.artist, np.title, np.playing);
                        if key != last_logged_key {
                            last_logged_key = key;
                            tracing::info!("custom-radio spotify: now playing [{} - {}]", np.artist, np.title);
                        }
                        ACTIVE_POS_MS.store(np.pos_ms, Ordering::Relaxed);
                        ACTIVE_DUR_MS.store(np.dur_ms, Ordering::Relaxed);
                        *rt.now_playing.lock().unwrap_or_else(|e| e.into_inner()) = np.clone();
                        wheel::update_dynamic_labels(&np);
                    } else if !logged_none {
                        logged_none = true;
                        tracing::warn!(
                            "custom-radio spotify: no active SMTC media session found (open open.spotify.com or Spotify Desktop and press Play once)"
                        );
                    }
                }
            }
        }
    });
    tx
}

fn coordinator_thread(rt: Arc<Runtime>, mut volume: volume::VolumeMemory) {
    let spotify_tx = spawn_spotify_worker(Arc::clone(&rt));
    let mut active_idx: usize = 0;
    let mut active_is_spotify = false;
    let mut spotify_was_playing_by_us = false;
    let mut last_spotify_repause = Instant::now();
    let mut last_spotify_poll = Instant::now() - Duration::from_secs(10);
    let mut last_wheel_progress = Instant::now();
    let mut resume_triggers = resume::Triggers::default();
    let mut last_gain_sent: f32 = -1.0;
    let mut last_spotify_vol_sent: i32 = -1;
    let mut last_game_station_ptr: usize = 0;
    let mut last_emitter_check = Instant::now() - Duration::from_secs(10);
    // Nearest switched-on world radio set playing any custom station: (station #, metres).
    let mut nearest_set: Option<(usize, f32)> = None;
    // Distance to the nearest switched-on world radio set playing the active station.
    let mut active_set_dist: Option<f32> = None;
    // That set's own volume (its Y button: 0.25 low, 0.75 medium, 1.0 high).
    let mut active_set_vol: f32 = 1.0;
    // In a vehicle: is its radio switched on (`None` = not known, then it plays as before)?
    let mut vehicle_radio_on: Option<bool> = None;
    // The controls hint differs in and out of a vehicle (R3 volume is the vehicle radio's only).
    let mut last_in_vehicle = false;
    // Headphones mode: the custom station playing on foot when the player got into a vehicle, resumed on foot
    // again if the vehicle's radio took over with a stock station (or off).
    let mut foot_station: usize = 0;
    // The active station was picked by a world radio set, not by a vehicle radio: getting into a vehicle
    // must not carry it in (the vehicle plays its own radio, or nothing when that one is off).
    let mut active_from_set = false;
    let mut keep_custom_override = false;
    let mut entered_vehicle_at: Option<Instant> = None;
    let mut folder_cache: HashMap<String, Arc<Mutex<FolderPlaylist>>> = HashMap::new();
    let mut yt_cache: HashMap<String, Arc<Mutex<YtStationCache>>> = HashMap::new();
    let mut worker_handle: Option<std::thread::JoinHandle<()>> = None;

    // Pre-warm YouTube playlists + first track stream URLs while the game is loading!
    prewarm_youtube_stations(&rt, &mut yt_cache);

    let stop_current_worker = |rt: &Arc<Runtime>, handle: &mut Option<std::thread::JoinHandle<()>>| {
        rt.stop_stream.store(true, Ordering::Release);
        rt.sink.set_paused(true);
        rt.resume.checkpoint(&rt.sink, true);
        rt.sink.ring.clear();
        if let Some(h) = handle.take() {
            let _ = std::thread::Builder::new().name("custom-radio-reap".into()).spawn(move || {
                let _ = h.join();
            });
        }
    };

    loop {
        std::thread::sleep(Duration::from_millis(40));

        // Poll live pause/frontend flags (~25 Hz via RPM) BEFORE ducking/snapshot so Pause Menu
        // pauses music even when `bbc_sdk_script_frame_v1` freezes with the game clock.
        game_bridge::poll_pause_state();

        // Poll the game's live Audio Settings slider & Dynamic Mixer ducking (~25 Hz, fast & safe via RPM).
        game_bridge::poll_audio_ducking();

        // 1) Drain queued commands.
        let pending: Vec<Cmd> = {
            let mut q = rt.cmds.lock().unwrap_or_else(|e| e.into_inner());
            std::mem::take(&mut *q)
        };

        let mut switch_to: Option<usize> = None;
        let mut user_selected_stock = false;
        let mut track_delta: i32 = 0;

        for cmd in pending {
            match cmd {
                Cmd::SelectStation(idx) => {
                    switch_to = Some(idx);
                    user_selected_stock = idx == 0;
                }
                Cmd::NextStation => {
                    let count = rt.cfg.lock().unwrap_or_else(|e| e.into_inner()).stations.len();
                    let cur = SELECTED_STATION.load(Ordering::Acquire);
                    let next = (cur + 1) % (count + 1);
                    switch_to = Some(next);
                    user_selected_stock = next == 0;
                }
                Cmd::PrevStation => {
                    let count = rt.cfg.lock().unwrap_or_else(|e| e.into_inner()).stations.len();
                    let cur = SELECTED_STATION.load(Ordering::Acquire);
                    let next = if cur == 0 { count } else { cur - 1 };
                    switch_to = Some(next);
                    user_selected_stock = next == 0;
                }
                Cmd::NextTrack => track_delta += 1,
                Cmd::PrevTrack => track_delta -= 1,
                Cmd::TogglePlayPause => {
                    let cur = SELECTED_STATION.load(Ordering::Acquire);
                    if cur == 0 {
                        let count = rt.cfg.lock().unwrap_or_else(|e| e.into_inner()).stations.len();
                        if count > 0 {
                            USER_PAUSED.store(false, Ordering::Release);
                            switch_to = Some(1);
                        }
                    } else {
                        let new_paused = !USER_PAUSED.load(Ordering::Acquire);
                        USER_PAUSED.store(new_paused, Ordering::Release);
                        if active_is_spotify {
                            let _ = spotify_tx.send(if !new_paused { SpotifyJob::Play(None) } else { SpotifyJob::Pause });
                        } else {
                            rt.sink.set_paused(new_paused);
                        }
                        {
                            let mut np = rt.now_playing.lock().unwrap_or_else(|e| e.into_inner());
                            np.playing = !new_paused;
                            wheel::update_dynamic_labels(&np);
                        }
                    }
                }
                Cmd::VolumeStep => {
                    let v = VOLUME_PCT.load(Ordering::Relaxed);
                    let next = match v {
                        0..=24 => 40,
                        25..=54 => 70,
                        55..=84 => 100,
                        _ => 20,
                    };
                    VOLUME_PCT.store(next, Ordering::Relaxed);
                    tracing::info!("custom-radio: volume -> {next}%");
                    let notify = if game_bridge::snapshot().in_vehicle { &NOTIFY_VOLUME_VEHICLE } else { &NOTIFY_VOLUME_FOOT };
                    if VOLUME_TOAST.swap(false, Ordering::AcqRel) && notify.load(Ordering::Relaxed) {
                        crate::feed::request(crate::feed::Msg::Volume(next), 2.0);
                    }
                    let np = rt.now_playing.lock().unwrap_or_else(|e| e.into_inner()).clone();
                    if !np.station.is_empty() {
                        wheel::update_dynamic_labels(&np);
                    }
                }
                Cmd::VolumeDelta(delta) => {
                    let cur = VOLUME_PCT.load(Ordering::Relaxed) as i16;
                    let next = (cur + delta as i16).clamp(10, 100) as u8;
                    VOLUME_PCT.store(next, Ordering::Relaxed);
                    tracing::info!("custom-radio: volume -> {next}%");
                    let np = rt.now_playing.lock().unwrap_or_else(|e| e.into_inner()).clone();
                    if !np.station.is_empty() {
                        wheel::update_dynamic_labels(&np);
                    }
                }
                Cmd::UpdatePlayback => {
                    let mode = playback::current();
                    for list in folder_cache.values() {
                        list.lock().unwrap_or_else(|e| e.into_inner()).apply_mode(mode);
                    }
                    if let Err(e) = playback::save(&default_radio_dir(), mode) {
                        tracing::warn!("custom-radio: could not save playback mode: {e}");
                    }
                }
                Cmd::RefreshWheelLabels => {
                    let np = rt.now_playing.lock().unwrap_or_else(|e| e.into_inner()).clone();
                    if !np.station.is_empty() {
                        wheel::update_dynamic_labels(&np);
                    }
                }
                Cmd::ReloadConfig => {
                    let dir = default_radio_dir();
                    let new_cfg = load_config(&dir);
                    station_icons::configure(&new_cfg.stations, &dir);
                    if volume.change_default(new_cfg.volume_pct) {
                        VOLUME_PCT.store(new_cfg.volume_pct, Ordering::Relaxed);
                    }
                    let n = new_cfg.stations.len();
                    let summary: Vec<(String, StationKind)> =
                        new_cfg.stations.iter().map(|s| (s.name.clone(), s.kind.clone())).collect();
                    *rt.cfg.lock().unwrap_or_else(|e| e.into_inner()) = new_cfg;
                    native_stations::refresh_station_labels_and_icons(&summary);
                    folder_cache.clear();
                    yt_cache.clear();
                    prewarm_youtube_stations(&rt, &mut yt_cache);
                    let cur = SELECTED_STATION.load(Ordering::Acquire);
                    if cur > n {
                        switch_to = Some(0);
                    }
                    tracing::info!("custom-radio: reloaded config ({n} custom/Spotify stations)");
                }
            }
        }

        if user_selected_stock && switch_to == Some(0) {
            keep_custom_override = false;
            let root_dir = rt.cfg.lock().unwrap_or_else(|e| e.into_inner()).root_dir.clone();
            save_last_station_id(&root_dir, "");
        }

        // Menu, keyboard, phone and controller all update this percentage. Keep disk I/O off the UI thread.
        volume.save_if_changed(current_volume_pct());

        // 2) Master disable check.
        if !is_enabled() {
            if active_idx != 0 {
                stop_current_worker(&rt, &mut worker_handle);
                if active_is_spotify && spotify_was_playing_by_us {
                    let _ = spotify_tx.send(SpotifyJob::Pause);
                    let _ = spotify_tx.send(SpotifyJob::RestoreVolume);
                    spotify_was_playing_by_us = false;
                }
                active_idx = 0;
                active_is_spotify = false;
                SELECTED_STATION.store(0, Ordering::Release);
                if SPOTIFY_SELECTED.swap(false, Ordering::AcqRel) {
                    wheel::request_redraw();
                }
                game_bridge::set_mute_game_radio(false);
                wheel::clear_dynamic_labels();
            }
            continue;
        }

        // 3) Check live game state & native audRadioStation tuning.
        let snap = game_bridge::snapshot();
        if snap.in_vehicle != last_in_vehicle {
            last_in_vehicle = snap.in_vehicle;
            let headphones = PLAY_ON_FOOT.load(Ordering::Relaxed);
            if snap.in_vehicle {
                foot_station = if headphones && !active_from_set { active_idx } else { 0 };
                entered_vehicle_at = Some(Instant::now());
                if active_idx == 0
                    && switch_to.is_none()
                    && native_stations::lookup_by_ptr(snap.game_station_ptr).is_none()
                {
                    let root_dir = rt.cfg.lock().unwrap_or_else(|e| e.into_inner()).root_dir.clone();
                    if let Some(saved_id) = load_last_station_id(&root_dir) {
                        let found = rt.cfg.lock().unwrap_or_else(|e| e.into_inner())
                            .stations
                            .iter()
                            .position(|s| s.id == saved_id)
                            .map(|i| (i + 1, saved_id));
                        if let Some((idx, sid)) = found {
                            tracing::info!("custom-radio: auto-restored saved station [{sid}] (#{idx})");
                            switch_to = Some(idx);
                            keep_custom_override = true;
                        }
                    }
                }
            } else {
                keep_custom_override = false;
                entered_vehicle_at = None;
                if headphones && active_idx == 0 && foot_station != 0 {
                    tracing::info!("custom-radio: out of the vehicle, back to the station played on foot (#{foot_station})");
                    switch_to = Some(foot_station);
                    PHONE_PICK.store(true, Ordering::Release);
                }
                foot_station = 0;
            }
            if snap.in_vehicle && active_from_set && active_idx != 0 {
                let own = native_stations::lookup_by_ptr(snap.game_station_ptr).unwrap_or(0);
                tracing::info!("custom-radio: got into a vehicle, leaving the world radio set's station for the vehicle's (#{own})");
                last_game_station_ptr = snap.game_station_ptr;
                if own != active_idx {
                    switch_to = Some(own);
                }
                active_from_set = false;
            }
            let np = rt.now_playing.lock().unwrap_or_else(|e| e.into_inner()).clone();
            if !np.station.is_empty() {
                wheel::update_dynamic_labels(&np);
            }
        }

        // 3b) World radio sets (house / gym radios) tuned to a custom station, on foot. Throttled to 5 Hz.
        if last_emitter_check.elapsed() >= Duration::from_millis(200) {
            last_emitter_check = Instant::now();
            nearest_set = None;
            active_set_dist = None;
            vehicle_radio_on = if snap.in_vehicle {
                native_stations::station_ptr(active_idx).and_then(game_bridge::vehicle_radio_on)
            } else {
                None
            };
            let off = snap.in_vehicle && vehicle_radio_on == Some(false);
            if CAR_RADIO_OFF.swap(off, Ordering::AcqRel) != off {
                wheel::request_redraw();
            }
            if snap.player_ready && !snap.in_vehicle
                && let Some(me) = game_bridge::player_position()
            {
                let n = native_stations::registered_count();
                for idx in 1..=n {
                    let Some(st) = native_stations::station_ptr(idx) else { continue };
                    let Some((d, vol)) = game_bridge::nearest_emitter(st, me) else { continue };
                    // Out of earshot: as if no set played it (Spotify pauses instead of playing muted).
                    if d >= WORLD_SET_FAR_M {
                        continue;
                    }
                    if idx == active_idx {
                        active_set_dist = Some(d);
                        active_set_vol = vol;
                    }
                    if nearest_set.is_none_or(|(_, best)| d < best) {
                        nearest_set = Some((idx, d));
                    }
                }
            }
        }
        // The menu open on foot is the set the player stands at: ours only if a set playing ours is right there
        // (another switched-off set nearby must show its own "off").
        let plays = !snap.in_vehicle && nearest_set.is_some_and(|(_, d)| d <= WORLD_SET_MENU_M);
        if SET_PLAYS_OURS.swap(plays, Ordering::AcqRel) != plays {
            wheel::request_redraw();
        }
        if snap.in_vehicle || !PLAY_ON_FOOT.load(Ordering::Relaxed) {
            PHONE_PICK.store(false, Ordering::Release);
        }
        if switch_to.is_none()
            && !snap.in_vehicle
            && !PHONE_PICK.load(Ordering::Acquire)
            && let Some((idx, d)) = nearest_set
            && idx != active_idx
            && active_set_dist.is_none_or(|ad| d + 1.0 < ad)
        {
            tracing::info!("custom-radio: world radio set tuned to station #{idx} ({d:.1} m away)");
            switch_to = Some(idx);
            active_set_dist = Some(d);
            active_from_set = true;
        }

        if snap.game_station_ptr != last_game_station_ptr {
            last_game_station_ptr = snap.game_station_ptr;
            if switch_to.is_none() {
                if let Some(native_1based) = native_stations::lookup_by_ptr(snap.game_station_ptr) {
                    keep_custom_override = false;
                    if native_1based != active_idx {
                        PHONE_PICK.store(false, Ordering::Release);
                        tracing::info!("custom-radio: native wheel/emitter selected station #{native_1based}");
                        switch_to = Some(native_1based);
                        active_from_set = !snap.in_vehicle;
                    }
                } else if active_idx != 0 && snap.in_vehicle {
                    let just_entered = entered_vehicle_at.is_some_and(|t| t.elapsed() < Duration::from_millis(2000));
                    if !just_entered && wheel::audio_menu_recent(1200) {
                        keep_custom_override = false;
                        tracing::info!("custom-radio: native wheel/emitter switched to stock radio / off");
                        let root_dir = rt.cfg.lock().unwrap_or_else(|e| e.into_inner()).root_dir.clone();
                        save_last_station_id(&root_dir, "");
                        switch_to = Some(0);
                        active_from_set = false;
                    } else {
                        keep_custom_override = true;
                    }
                }
            }
        }

        // 4) Handle station switches.
        if let Some(target_idx) = switch_to {
            let station_opt: Option<Station> = {
                let c = rt.cfg.lock().unwrap_or_else(|e| e.into_inner());
                if target_idx == 0 || target_idx > c.stations.len() {
                    None
                } else {
                    Some(c.stations[target_idx - 1].clone())
                }
            };

            stop_current_worker(&rt, &mut worker_handle);
            if active_is_spotify && station_opt.as_ref().is_none_or(|s| !is_spotify_station(&s.kind)) {
                if spotify_was_playing_by_us {
                    let _ = spotify_tx.send(SpotifyJob::Pause);
                    spotify_was_playing_by_us = false;
                }
                let _ = spotify_tx.send(SpotifyJob::RestoreVolume);
            }

            active_idx = if station_opt.is_some() { target_idx } else { 0 };
            SELECTED_STATION.store(active_idx, Ordering::Release);
            USER_PAUSED.store(false, Ordering::Release);
            rt.station_gen.fetch_add(1, Ordering::AcqRel);
            last_gain_sent = -1.0;
            last_spotify_vol_sent = -1;

            match station_opt {
                None => {
                    active_is_spotify = false;
                    ACTIVE_POS_MS.store(0, Ordering::Relaxed);
                    ACTIVE_DUR_MS.store(0, Ordering::Relaxed);
                    game_bridge::set_mute_game_radio(false);
                    {
                        let mut np = rt.now_playing.lock().unwrap_or_else(|e| e.into_inner());
                        *np = NowPlaying::default();
                    }
                    wheel::clear_dynamic_labels();
                    tracing::info!("custom-radio: switched to Stock Radio");
                }
                Some(station) => {
                    let root_dir = rt.cfg.lock().unwrap_or_else(|e| e.into_inner()).root_dir.clone();
                    save_last_station_id(&root_dir, &station.id);
                    game_bridge::set_mute_game_radio(true);
                    tracing::info!("custom-radio: tuned to [{}] ({:?})", station.name, station.kind);
                    match &station.kind {
                        StationKind::SpotifyLocal => {
                            active_is_spotify = true;
                            // Play only if it can be heard now (a vehicle radio tuned to it may be off): step 6
                            // starts it as soon as nothing holds it paused.
                            let off_car = snap.in_vehicle
                                && native_stations::station_ptr(target_idx).and_then(game_bridge::vehicle_radio_on)
                                    == Some(false);
                            if !off_car {
                                let _ = spotify_tx.send(SpotifyJob::Play(None));
                                spotify_was_playing_by_us = true;
                            } else {
                                // Tuned in a vehicle whose radio is off: Spotify may still be playing from before
                                // (a world set, the previous vehicle): pause it; switching the radio on resumes.
                                let _ = spotify_tx.send(SpotifyJob::Pause);
                                spotify_was_playing_by_us = false;
                            }
                            last_spotify_poll = Instant::now() - Duration::from_secs(10);
                            {
                                let mut np = rt.now_playing.lock().unwrap_or_else(|e| e.into_inner());
                                np.station = station.name.clone();
                                np.title = "Spotify".into();
                                np.artist = "Connecting...".into();
                                np.playing = true;
                                np.skippable = true;
                                wheel::update_dynamic_labels(&np);
                            }
                        }
                        StationKind::SpotifyPlaylist { uri } => {
                            active_is_spotify = true;
                            let _ = spotify_tx.send(SpotifyJob::Play(Some(uri.clone())));
                            spotify_was_playing_by_us = true;
                            last_spotify_poll = Instant::now() - Duration::from_secs(10);
                            {
                                let mut np = rt.now_playing.lock().unwrap_or_else(|e| e.into_inner());
                                np.station = station.name.clone();
                                np.title = "Starting Spotify playlist...".into();
                                np.artist = station.name.clone();
                                np.playing = true;
                                np.skippable = true;
                                wheel::update_dynamic_labels(&np);
                            }
                        }
                        StationKind::Folder { path, shuffle } => {
                            active_is_spotify = false;
                            let pl = folder_cache.entry(station.id.clone()).or_insert_with(|| {
                                let files = collect_audio_files(path);
                                let seed = ms() as u64 ^ (target_idx as u64).wrapping_mul(0x9E37_79B9);
                                Arc::new(Mutex::new(FolderPlaylist::new(
                                    files,
                                    *shuffle || SHUFFLE_LOCAL.load(Ordering::Relaxed),
                                    seed,
                                )))
                            });
                            pl.lock().unwrap_or_else(|e| e.into_inner()).apply_mode(playback::current());
                            worker_handle = Some(spawn_folder_worker(
                                Arc::clone(&rt),
                                station.name.clone(),
                                Arc::clone(pl),
                                &station.id,
                                true,
                            ));
                        }
                        StationKind::Stream { url } => {
                            active_is_spotify = false;
                            worker_handle = Some(spawn_stream_worker(
                                Arc::clone(&rt),
                                station.name.clone(),
                                url.clone(),
                            ));
                        }
                        StationKind::YouTube { url, shuffle } => {
                            active_is_spotify = false;
                            let cache_entry = yt_cache
                                .entry(station.id.clone())
                                .or_insert_with(|| Arc::new(Mutex::new(YtStationCache::default())));
                            worker_handle = Some(spawn_youtube_worker(
                                Arc::clone(&rt),
                                station.name.clone(),
                                url.clone(),
                                *shuffle,
                                Arc::clone(cache_entry),
                            ));
                        }
                    }
                }
            }
            let prev_spotify = SPOTIFY_SELECTED.swap(active_is_spotify, Ordering::AcqRel);
            if prev_spotify != active_is_spotify {
                wheel::request_redraw();
            }
        }

        // 5) Handle Next / Prev track skipping.
        if track_delta != 0 && active_idx != 0 {
            let station_opt = {
                let c = rt.cfg.lock().unwrap_or_else(|e| e.into_inner());
                c.stations.get(active_idx - 1).cloned()
            };
            if let Some(st) = station_opt {
                tracing::info!(
                    "custom-radio: skip {} track on [{}]",
                    if track_delta > 0 { "next" } else { "previous" },
                    st.name
                );
                match &st.kind {
                    StationKind::SpotifyLocal | StationKind::SpotifyPlaylist { .. } => {
                        let _ = spotify_tx.send(SpotifyJob::Skip(track_delta > 0));
                        last_spotify_poll = Instant::now() - Duration::from_secs(10);
                    }
                    StationKind::Folder { .. } => {
                        if let Some(pl) = folder_cache.get(&st.id) {
                            stop_current_worker(&rt, &mut worker_handle);
                            {
                                let mut p = pl.lock().unwrap_or_else(|e| e.into_inner());
                                if track_delta > 0 { p.next(); } else { p.prev(); }
                            }
                            worker_handle = Some(spawn_folder_worker(
                                Arc::clone(&rt),
                                st.name.clone(),
                                Arc::clone(pl),
                                &st.id,
                                false,
                            ));
                        }
                    }
                    StationKind::YouTube { url, shuffle } => {
                        if let Some(yc) = yt_cache.get(&st.id) {
                            {
                                let mut g = yc.lock().unwrap_or_else(|e| e.into_inner());
                                let len = g.order.len();
                                if len > 0 {
                                    g.cursor = if track_delta > 0 {
                                        (g.cursor + 1) % len
                                    } else {
                                        (g.cursor + len - 1) % len
                                    };
                                }
                            }
                            stop_current_worker(&rt, &mut worker_handle);
                            worker_handle = Some(spawn_youtube_worker(
                                Arc::clone(&rt),
                                st.name.clone(),
                                url.clone(),
                                *shuffle,
                                Arc::clone(yc),
                            ));
                        }
                    }
                    StationKind::Stream { .. } => {}
                }
            }
        }

        // 6) Apply real-time stock-calibrated volume + live the Xbox title phone-call/dialogue/cutscene ducking!
        if active_idx != 0 {
            let user_paused = USER_PAUSED.load(Ordering::Acquire);
            let on_foot_ok = PLAY_ON_FOOT.load(Ordering::Relaxed);
            // On foot without Headphones mode, a switched-on world radio set playing this station is heard
            // from where it stands: full loudness close by, fading out with distance.
            let set_gain = if snap.in_vehicle || on_foot_ok {
                None
            } else {
                active_set_dist.map(|d| world_set_falloff(d) * active_set_vol)
            };
            // Never play radio/Spotify/local audio on loading screens or menus before the player is in-world.
            let vehicle_ok = snap.player_ready && (snap.in_vehicle || on_foot_ok || set_gain.is_some());
            let menu_pause = PAUSE_IN_MENU.load(Ordering::Relaxed) && snap.paused;
            // The car radio switched off (A in the radio menu) keeps its station: pause until it's back on.
            // Read now, not from the 200 ms cache: right after getting in (or a switch) it still held the
            // previous station's / on-foot state, so an off radio started playing.
            KEEP_CUSTOM_OVERRIDE.store(keep_custom_override, Ordering::Relaxed);
            if snap.in_vehicle {
                vehicle_radio_on = if keep_custom_override {
                    if snap.game_station_ptr > 0x10000 {
                        game_bridge::vehicle_radio_on(snap.game_station_ptr).or(Some(true))
                    } else {
                        Some(true)
                    }
                } else {
                    native_stations::station_ptr(active_idx).and_then(game_bridge::vehicle_radio_on)
                };
                let off = vehicle_radio_on == Some(false);
                if CAR_RADIO_OFF.swap(off, Ordering::AcqRel) != off {
                    wheel::request_redraw();
                }
            }
            let car_radio_off = snap.in_vehicle && vehicle_radio_on == Some(false);
            let should_pause = user_paused || !vehicle_ok || menu_pause || car_radio_off;

            let target_gain = if should_pause {
                0.0
            } else {
                compute_calibrated_gain(
                    // A world radio set has its own volume (Y); R3's volume is the vehicle radio's only.
                    if set_gain.is_some() { WORLD_SET_BASE_VOLUME_PCT } else { VOLUME_PCT.load(Ordering::Relaxed) },
                    active_is_spotify,
                    &snap,
                    DUCK_CUTSCENES.load(Ordering::Relaxed),
                    on_foot_ok || set_gain.is_some(),
                ) * set_gain.unwrap_or(1.0)
            };

            // Muting is for all the game's radio submixes at once: on foot, it also silenced another world set
            // playing a stock station. A set tuned to ours plays no game audio of its own, so leave them be.
            game_bridge::set_mute_game_radio(!should_pause && set_gain.is_none());

            if active_is_spotify {
                let target_pct = (target_gain * 100.0).round() as i32;
                if (target_pct - last_spotify_vol_sent).abs() >= 2 {
                    last_spotify_vol_sent = target_pct;
                    let _ = spotify_tx.send(SpotifyJob::SetVolume(target_gain, should_pause));
                    if should_pause && spotify_was_playing_by_us {
                        let _ = spotify_tx.send(SpotifyJob::Pause);
                        spotify_was_playing_by_us = false;
                    } else if !should_pause && !spotify_was_playing_by_us {
                        let _ = spotify_tx.send(SpotifyJob::Play(None));
                        spotify_was_playing_by_us = true;
                    }
                }
                // A pause sent before the SMTC session was connected (tuned right as the player got in a vehicle with
                // its radio off) did nothing, and the volume-change gate above never resends it: while Spotify must
                // be paused but reports playing, pause it again (at most every 2 s).
                if should_pause
                    && last_spotify_repause.elapsed() >= Duration::from_secs(2)
                    && rt.now_playing.lock().unwrap_or_else(|e| e.into_inner()).playing
                {
                    last_spotify_repause = Instant::now();
                    let _ = spotify_tx.send(SpotifyJob::Pause);
                    spotify_was_playing_by_us = false;
                    tracing::info!("custom-radio spotify: playing while it must be paused (radio off / on foot): pausing");
                }
                if last_spotify_poll.elapsed() >= Duration::from_millis(1200) {
                    last_spotify_poll = Instant::now();
                    let st_name = {
                        let c = rt.cfg.lock().unwrap_or_else(|e| e.into_inner());
                        c.stations.get(active_idx - 1).map(|s| s.name.clone()).unwrap_or_else(|| "Spotify".into())
                    };
                    let _ = spotify_tx.send(SpotifyJob::PollNowPlaying {
                        station_name: st_name,
                        expected_gen: rt.station_gen.load(Ordering::Acquire),
                    });
                }
                if last_wheel_progress.elapsed() >= Duration::from_millis(250) {
                    last_wheel_progress = Instant::now();
                    if let Some((pos, dur)) = spotify_smtc::live_track_clock_ms() {
                        ACTIVE_POS_MS.store(pos, Ordering::Relaxed);
                        ACTIVE_DUR_MS.store(dur, Ordering::Relaxed);
                        let mut np = rt.now_playing.lock().unwrap_or_else(|e| e.into_inner());
                        let dur_appeared = np.dur_ms == 0 && dur > 0;
                        np.pos_ms = pos;
                        if dur > 0 {
                            np.dur_ms = dur;
                        }
                        if dur_appeared || wheel::is_audio_menu_open() {
                            wheel::request_redraw();
                        }
                    }
                }
            } else {
                rt.sink.set_paused(should_pause);
                // Save on manual/automatic pause, menu entry and transition out of gameplay.
                if resume_triggers.update(should_pause, snap.paused, snap.player_ready) {
                    rt.resume.checkpoint(&rt.sink, false);
                }
                if (target_gain - last_gain_sent).abs() > 0.002 {
                    last_gain_sent = target_gain;
                    rt.sink.set_gain(target_gain);
                }
                if last_wheel_progress.elapsed() >= Duration::from_millis(250) {
                    last_wheel_progress = Instant::now();
                    let (pos, dur_now) = rt.resume.timing(&rt.sink, should_pause).unwrap_or_else(|| {
                        let pos = rt.current_seek_ms.load(Ordering::Relaxed).saturating_add(rt.sink.played_ms());
                        (pos, rt.current_dur_ms.load(Ordering::Relaxed))
                    });
                    ACTIVE_POS_MS.store(pos, Ordering::Relaxed);
                    ACTIVE_DUR_MS.store(dur_now, Ordering::Relaxed);
                    let mut np = rt.now_playing.lock().unwrap_or_else(|e| e.into_inner());
                    let dur_appeared = np.dur_ms == 0 && dur_now > 0;
                    np.pos_ms = pos;
                    if dur_now > 0 {
                        np.dur_ms = dur_now;
                    }
                    np.playing = !should_pause;
                    if dur_appeared || wheel::is_audio_menu_open() {
                        wheel::request_redraw();
                    }
                }
            }
        }
    }
}

/// Loudness of a world radio set heard from `d` metres: full up to `WORLD_SET_NEAR_M`, silent from
/// `WORLD_SET_FAR_M`, a squared fade between (no occlusion: walls don't dampen it).
fn world_set_falloff(d: f32) -> f32 {
    let t = ((d - WORLD_SET_NEAR_M) / (WORLD_SET_FAR_M - WORLD_SET_NEAR_M)).clamp(0.0, 1.0);
    (1.0 - t) * (1.0 - t)
}

fn is_spotify_station(k: &StationKind) -> bool {
    matches!(k, StationKind::SpotifyLocal | StationKind::SpotifyPlaylist { .. })
}

fn use_web_api(rt: &Runtime) -> bool {
    let mode = SpotifyMode::from_index(SPOTIFY_MODE.load(Ordering::Relaxed) as usize);
    match mode {
        SpotifyMode::Local => false,
        SpotifyMode::WebApi => rt.spotify_api.is_linked(),
        SpotifyMode::Auto => rt.spotify_api.is_available(),
    }
}

fn spotify_control_play_pause(rt: &Runtime, play: bool, uri: Option<&str>) {
    if use_web_api(rt) {
        let res = if play { rt.spotify_api.play_context(uri) } else { rt.spotify_api.pause() };
        if res.is_ok() {
            return;
        }
        tracing::info!("custom-radio spotify: Web API call fell back to Local SMTC ({res:?})");
    }
    if play {
        let _ = spotify_smtc::play();
    } else {
        let _ = spotify_smtc::pause();
    }
}

fn spotify_skip(rt: &Runtime, next: bool) {
    if use_web_api(rt) {
        let res = if next { rt.spotify_api.next_track() } else { rt.spotify_api.prev_track() };
        if res.is_ok() {
            return;
        }
    }
    if next {
        let _ = spotify_smtc::next_track();
    } else {
        let _ = spotify_smtc::prev_track();
    }
}

fn spotify_poll_now_playing(rt: &Runtime, station_name: &str) -> Option<NowPlaying> {
    if use_web_api(rt)
        && let Some(np) = rt.spotify_api.query_now_playing(station_name)
    {
        return Some(np);
    }
    spotify_smtc::query_now_playing(station_name)
}

fn resolve_ffmpeg(rt: &Runtime) -> Option<PathBuf> {
    let configured = rt.cfg.lock().unwrap_or_else(|e| e.into_inner()).ffmpeg_path.clone();
    find_tool("ffmpeg.exe", Some(&configured), &larp_root_dir())
}

fn resolve_ytdlp(rt: &Runtime) -> Option<PathBuf> {
    let configured = rt.cfg.lock().unwrap_or_else(|e| e.into_inner()).ytdlp_path.clone();
    find_tool("yt-dlp.exe", Some(&configured), &larp_root_dir())
}

mod resume;

fn spawn_folder_worker(
    rt: Arc<Runtime>,
    station_name: String,
    pl: Arc<Mutex<FolderPlaylist>>,
    station_id: &str,
    tuning: bool,
) -> std::thread::JoinHandle<()> {
    let state_path = rt.resume.path(station_id);
    let remember = resume::enabled();
    let initial = if tuning && remember { rt.resume.tune(&state_path, &pl) } else { 0 };
    rt.stop_stream.store(false, Ordering::Release);
    let my_gen = rt.sink.ring.generation();
    let radio_clock = rt.cfg.lock().unwrap_or_else(|e| e.into_inner()).radio_clock;
    let ffmpeg = resolve_ffmpeg(&rt);

    std::thread::Builder::new()
        .name("custom-radio-folder".into())
        .spawn(move || {
            let mut first_tune = true;
            while !rt.stop_stream.load(Ordering::Acquire) && rt.sink.ring.generation() == my_gen {
                let (file_opt, artist, title, seek_ms) = {
                    let p = pl.lock().unwrap_or_else(|e| e.into_inner());
                    let (a, t) = p.current_meta();
                    let seek = if !first_tune {
                        0
                    } else if remember {
                        initial
                    } else if radio_clock {
                        p.radio_clock_seek_ms(180_000)
                    } else {
                        0
                    };
                    (p.current().map(PathBuf::from), a, t, seek)
                };
                first_tune = false;

                let Some(path) = file_opt else {
                    let mut np = rt.now_playing.lock().unwrap_or_else(|e| e.into_inner());
                    np.station = station_name.clone();
                    np.title = "Drop MP3/FLAC/WAV files in folder".into();
                    np.artist = station_name.clone();
                    np.playing = false;
                    np.skippable = false;
                    wheel::update_dynamic_labels(&np);
                    return;
                };

                let display_artist = if artist == "Custom Radio" {
                    station_name.clone()
                } else {
                    artist
                };

                let Some(track) = rt.resume.begin(&state_path, &path, my_gen, &rt.sink, &rt.stop_stream) else {
                    break;
                };
                {
                    let mut np = rt.now_playing.lock().unwrap_or_else(|e| e.into_inner());
                    np.station = station_name.clone();
                    np.title = title.clone();
                    np.artist = display_artist.clone();
                    np.pos_ms = 0;
                    np.dur_ms = 0;
                    np.playing = !USER_PAUSED.load(Ordering::Relaxed);
                    np.skippable = true;
                    wheel::update_dynamic_labels(&np);
                }
                tracing::info!("custom-radio folder ({station_name}): now playing [{display_artist} - {title}]");

                let res = decode_local_file(
                    &path,
                    seek_ms,
                    ffmpeg.as_deref(),
                    &rt.sink.ring,
                    my_gen,
                    &rt.stop_stream,
                    &track.duration_ms,
                    &track.seek_ms,
                );
                // Decoder EOF can lead playback by the entire PCM buffer. Keep the old bookmark
                // until that buffer has been consumed, including when paused near the end.
                if resume::enabled() && matches!(res, Ok(true)) {
                    while !rt.sink.ring.drained() && rt.sink.ring.generation() == my_gen
                        && !rt.stop_stream.load(Ordering::Acquire)
                    {
                        std::thread::sleep(Duration::from_millis(10));
                    }
                }
                if rt.sink.ring.generation() != my_gen || rt.stop_stream.load(Ordering::Acquire) {
                    break;
                }
                match res {
                    Ok(true) => pl.lock().unwrap_or_else(|e| e.into_inner()).finished_track(),
                    Ok(false) => break,
                    Err(e) => {
                        tracing::warn!("custom-radio folder decode error ({}): {e}", path.display());
                        pl.lock().unwrap_or_else(|e| e.into_inner()).next();
                        std::thread::sleep(Duration::from_millis(500));
                    }
                }
            }
        })
        .expect("spawn folder worker")
}

fn spawn_stream_worker(rt: Arc<Runtime>, station_name: String, url: String) -> std::thread::JoinHandle<()> {
    rt.stop_stream.store(false, Ordering::Release);
    let my_gen = rt.sink.ring.generation();
    let ffmpeg = resolve_ffmpeg(&rt);

    std::thread::Builder::new()
        .name("custom-radio-stream".into())
        .spawn(move || {
            while !rt.stop_stream.load(Ordering::Acquire) && rt.sink.ring.generation() == my_gen {
                if let Err(e) = streams::stream_internet_radio(
                    &station_name,
                    &url,
                    ffmpeg.as_deref(),
                    &rt.sink.ring,
                    my_gen,
                    &rt.stop_stream,
                    &rt.now_playing,
                ) {
                    tracing::warn!("custom-radio stream ({station_name}): {e}");
                    {
                        let mut np = rt.now_playing.lock().unwrap_or_else(|e| e.into_inner());
                        np.title = "Reconnecting...".into();
                        wheel::update_dynamic_labels(&np);
                    }
                    std::thread::sleep(Duration::from_secs(3));
                }
            }
        })
        .expect("spawn stream worker")
}

fn spawn_youtube_worker(
    rt: Arc<Runtime>,
    station_name: String,
    url: String,
    shuffle: bool,
    cache: Arc<Mutex<YtStationCache>>,
) -> std::thread::JoinHandle<()> {
    rt.stop_stream.store(false, Ordering::Release);
    let my_gen = rt.sink.ring.generation();
    let ytdlp = resolve_ytdlp(&rt);
    let ffmpeg = resolve_ffmpeg(&rt);

    std::thread::Builder::new()
        .name("custom-radio-youtube".into())
        .spawn(move || {
            let Some(ytdlp_path) = ytdlp else {
                let mut np = rt.now_playing.lock().unwrap_or_else(|e| e.into_inner());
                np.station = station_name.clone();
                np.title = "yt-dlp.exe not found (put in custom-radios\\tools\\)".into();
                np.artist = station_name.clone();
                np.playing = false;
                wheel::update_dynamic_labels(&np);
                tracing::warn!("custom-radio youtube: yt-dlp.exe not found");
                return;
            };

            // Wait briefly if startup pre-warm is already fetching the playlist; otherwise fetch once.
            let mut should_fetch = false;
            loop {
                if rt.stop_stream.load(Ordering::Acquire) || rt.sink.ring.generation() != my_gen {
                    return;
                }
                let mut g = cache.lock().unwrap_or_else(|e| e.into_inner());
                if !g.tracks.is_empty() {
                    break;
                }
                if !g.fetching {
                    g.fetching = true;
                    should_fetch = true;
                    break;
                }
                drop(g);
                std::thread::sleep(Duration::from_millis(80));
            }

            if should_fetch {
                {
                    let mut np = rt.now_playing.lock().unwrap_or_else(|e| e.into_inner());
                    np.station = station_name.clone();
                    np.title = "Loading YouTube playlist...".into();
                    np.artist = station_name.clone();
                    np.playing = true;
                    np.skippable = true;
                    wheel::update_dynamic_labels(&np);
                }
                match fetch_playlist(&ytdlp_path, &url) {
                    Ok(tracks) => {
                        let order = if shuffle {
                            shuffle_indices(tracks.len(), ms() as u64)
                        } else {
                            (0..tracks.len()).collect()
                        };
                        tracing::info!("custom-radio youtube ({station_name}): loaded {} tracks", tracks.len());
                        let mut g = cache.lock().unwrap_or_else(|e| e.into_inner());
                        g.tracks = tracks;
                        g.order = order;
                        g.cursor = 0;
                        g.fetching = false;
                    }
                    Err(e) => {
                        cache.lock().unwrap_or_else(|e| e.into_inner()).fetching = false;
                        tracing::warn!("custom-radio youtube ({station_name}): {e}");
                        let mut np = rt.now_playing.lock().unwrap_or_else(|e| e.into_inner());
                        np.title = "YouTube load failed".into();
                        wheel::update_dynamic_labels(&np);
                        return;
                    }
                }
            }

            while !rt.stop_stream.load(Ordering::Acquire) && rt.sink.ring.generation() == my_gen {
                let (track, prefetch_tracks, cached_url) = {
                    let g = cache.lock().unwrap_or_else(|e| e.into_inner());
                    let cur = g.order.get(g.cursor).and_then(|&i| g.tracks.get(i)).cloned();
                    let mut neighbors = Vec::new();
                    if g.order.len() > 1 {
                        let ni = (g.cursor + 1) % g.order.len();
                        if let Some(nt) = g.order.get(ni).and_then(|&i| g.tracks.get(i)).cloned() {
                            neighbors.push(nt);
                        }
                        if g.order.len() > 2 {
                            let pi = (g.cursor + g.order.len() - 1) % g.order.len();
                            if let Some(pt) = g.order.get(pi).and_then(|&i| g.tracks.get(i)).cloned() {
                                neighbors.push(pt);
                            }
                        }
                    }
                    let cached = cur.as_ref().and_then(|t| {
                        g.resolved_urls
                            .get(&t.page_url)
                            .filter(|(_, ts)| ts.elapsed() < YT_URL_CACHE_TTL)
                            .map(|(u, _)| u.clone())
                    });
                    (cur, neighbors, cached)
                };
                let Some(t) = track else { return };

                {
                    let mut np = rt.now_playing.lock().unwrap_or_else(|e| e.into_inner());
                    np.station = station_name.clone();
                    np.title = t.title.clone();
                    np.artist = t.artist.clone();
                    np.pos_ms = 0;
                    np.dur_ms = t.duration_ms;
                    np.playing = !USER_PAUSED.load(Ordering::Relaxed);
                    np.skippable = true;
                    wheel::update_dynamic_labels(&np);
                }

                let stream_url = match cached_url {
                    Some(u) => u,
                    None => match resolve_audio_stream_url(&ytdlp_path, &t.page_url) {
                        Ok(u) => {
                            cache
                                .lock()
                                .unwrap_or_else(|e| e.into_inner())
                                .resolved_urls
                                .insert(t.page_url.clone(), (u.clone(), Instant::now()));
                            u
                        }
                        Err(e) => {
                            tracing::warn!("custom-radio youtube resolve failed ({}): {e}", t.title);
                            let mut g = cache.lock().unwrap_or_else(|e| e.into_inner());
                            if !g.order.is_empty() {
                                g.cursor = (g.cursor + 1) % g.order.len();
                            }
                            std::thread::sleep(Duration::from_millis(500));
                            continue;
                        }
                    },
                };

                if rt.stop_stream.load(Ordering::Acquire) || rt.sink.ring.generation() != my_gen {
                    break;
                }

                // Background look-ahead prefetch of BOTH next and previous tracks so RT & LT skip instantly!
                for nt in prefetch_tracks {
                    let already_cached = {
                        let g = cache.lock().unwrap_or_else(|e| e.into_inner());
                        g.resolved_urls
                            .get(&nt.page_url)
                            .is_some_and(|(_, ts)| ts.elapsed() < YT_URL_CACHE_TTL)
                    };
                    if !already_cached {
                        let ytdlp_bg = ytdlp_path.clone();
                        let cache_bg = Arc::clone(&cache);
                        let _ = std::thread::Builder::new().name("custom-radio-yt-next".into()).spawn(move || {
                            if let Ok(u) = resolve_audio_stream_url(&ytdlp_bg, &nt.page_url) {
                                cache_bg
                                    .lock()
                                    .unwrap_or_else(|e| e.into_inner())
                                    .resolved_urls
                                    .insert(nt.page_url, (u, Instant::now()));
                            }
                        });
                    }
                }

                tracing::info!("custom-radio youtube ({station_name}): now playing [{} - {}]", t.artist, t.title);
                rt.sink.reset_played_frames();
                rt.current_dur_ms.store(t.duration_ms, Ordering::Relaxed);
                rt.current_seek_ms.store(0, Ordering::Relaxed);
                let res = if let Some(ff) = ffmpeg.as_deref() {
                    decode_with_ffmpeg(ff, &stream_url, 0, &rt.sink.ring, my_gen, &rt.stop_stream)
                } else {
                    decode_with_media_foundation(
                        &stream_url,
                        0,
                        &rt.sink.ring,
                        my_gen,
                        &rt.stop_stream,
                        &rt.current_dur_ms,
                        &rt.current_seek_ms,
                    )
                };

                match res {
                    Ok(true) => {
                        let mut g = cache.lock().unwrap_or_else(|e| e.into_inner());
                        if !g.order.is_empty() {
                            g.cursor = (g.cursor + 1) % g.order.len();
                        }
                    }
                    Ok(false) => break,
                    Err(e) => {
                        tracing::warn!("custom-radio youtube playback failed ({}): {e}", t.title);
                        let mut g = cache.lock().unwrap_or_else(|e| e.into_inner());
                        g.resolved_urls.remove(&t.page_url);
                        if !g.order.is_empty() {
                            g.cursor = (g.cursor + 1) % g.order.len();
                        }
                        std::thread::sleep(Duration::from_millis(500));
                    }
                }
            }
        })
        .expect("spawn youtube worker")
}

// ---------------------------------------------------------------------------------------------------------------
// Input Polling Thread

#[link(name = "user32")]
unsafe extern "system" {
    fn GetAsyncKeyState(key: i32) -> i16;
    fn GetForegroundWindow() -> usize;
    fn GetWindowThreadProcessId(hwnd: usize, process_id: *mut u32) -> u32;
}
#[link(name = "kernel32")]
unsafe extern "system" {
    fn LoadLibraryA(name: *const std::ffi::c_char) -> usize;
    fn GetProcAddress(module: usize, name: *const std::ffi::c_char) -> usize;
    fn GetCurrentProcessId() -> u32;
}

fn is_game_foreground() -> bool {
    unsafe {
        let fg = GetForegroundWindow();
        if fg == 0 {
            return false;
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(fg, &mut pid);
        pid != 0 && pid == GetCurrentProcessId()
    }
}

type XInputGetState = unsafe extern "system" fn(u32, *mut [u8; 16]) -> u32;

fn input_thread() {
    let xinput: Option<XInputGetState> = unsafe {
        let m = LoadLibraryA(c"xinput1_4.dll".as_ptr());
        let f = if m != 0 { GetProcAddress(m, c"XInputGetState".as_ptr()) } else { 0 };
        (f != 0).then(|| std::mem::transmute::<usize, XInputGetState>(f))
    };

    let mut prev_kb = [false; 10];
    let mut lt_held = false;
    let mut rt_held = false;
    let mut prev_x = false;
    let mut prev_r3 = false;
    let mut prev_dpad_down = false;
    let mut prev_dpad_up = false;
    let mut prev_rb_right = false;
    let mut prev_rb_left = false;
    let mut prev_rb_down = false;
    let mut prev_rb_vol = false;
    // Phone player (`phone_app.rs`): A, D-Pad, R3.
    let mut prev_p = [false; 6];
    let mut logged_xinput_slot: Option<u32> = None;
    let mut logged_dualsense = false;

    loop {
        std::thread::sleep(Duration::from_millis(25));
        if !is_enabled() {
            prev_kb = [false; 10];
            continue;
        }
        let snap = game_bridge::snapshot();
        // Ignore all hotkeys while loading, paused, or when another app has OS focus.
        if !snap.player_ready || snap.paused || !is_game_foreground() {
            prev_kb = [false; 10];
            lt_held = false;
            rt_held = false;
            prev_x = false;
            prev_r3 = false;
            prev_dpad_down = false;
            prev_dpad_up = false;
            prev_rb_right = false;
            prev_rb_left = false;
            prev_rb_down = false;
            prev_rb_vol = false;
            continue;
        }

        let key = |vk: i32| unsafe { GetAsyncKeyState(vk) } as u16 & 0x8000 != 0;
        let kb = [
            key(0xDD), // ']'
            key(0xDB), // '['
            key(0x21), // PgUp (Next Track)
            key(0x22), // PgDn (Prev Track)
            key(0x75), // F6 (Play/Pause)
            key(0xB0), // VK_MEDIA_NEXT_TRACK
            key(0xB1), // VK_MEDIA_PREV_TRACK
            key(0xB3), // VK_MEDIA_PLAY_PAUSE
            key(0x24), // Home (Volume +10%)
            key(0x23), // End (Volume -10%)
        ];
        let mut any_kb_edge = false;
        if kb[0] && !prev_kb[0] { push_cmd(Cmd::NextStation); any_kb_edge = true; }
        if kb[1] && !prev_kb[1] { push_cmd(Cmd::PrevStation); any_kb_edge = true; }
        if (kb[2] && !prev_kb[2]) || (kb[5] && !prev_kb[5]) { push_cmd(Cmd::NextTrack); any_kb_edge = true; }
        if (kb[3] && !prev_kb[3]) || (kb[6] && !prev_kb[6]) { push_cmd(Cmd::PrevTrack); any_kb_edge = true; }
        if (kb[4] && !prev_kb[4]) || (kb[7] && !prev_kb[7]) { push_cmd(Cmd::TogglePlayPause); any_kb_edge = true; }
        if kb[8] && !prev_kb[8] { push_cmd(Cmd::VolumeDelta(10)); any_kb_edge = true; }
        if kb[9] && !prev_kb[9] { push_cmd(Cmd::VolumeDelta(-10)); any_kb_edge = true; }
        if any_kb_edge && !LAST_INPUT_KB.swap(true, Ordering::Relaxed) {
            push_cmd(Cmd::RefreshWheelLabels);
        }
        prev_kb = kb;

        // Controller controls while Radio Wheel is open OR while holding D-Pad Left (Radio Wheel button):
        //   RT          -> Next Track  (NOTE: LB/RB are the game's native station-cycle buttons, never hijacked!)
        //   LT          -> Previous Track
        //   R3 (Click)  -> Cycle Volume (20% / 40% / 70% / 100%)
        //   X (Square)  -> Play / Pause
        // Controller chords usable any time a custom station is tuned, hold RB (as in VI Music Overlay):
        //   RB + D-Pad Right -> Next Track      RB + D-Pad Left -> Previous Track
        //   RB + D-Pad Down  -> Play / Pause    RB + R3         -> Cycle Volume
        // (D-Pad Up / Down also still work if tapped while wheel stays open.)
        let mut connected = false;
        let mut btns = 0u16;
        let mut lt_val = 0u8;
        let mut rt_val = 0u8;
        if let Some(get) = xinput {
            let mut connected_slot = 0u32;
            let mut s = [0u8; 16];
            for slot in 0..4u32 {
                if unsafe { get(slot, &mut s) } == 0 {
                    connected = true;
                    connected_slot = slot;
                    btns |= u16::from_le_bytes([s[4], s[5]]);
                    lt_val = lt_val.max(s[6]);
                    rt_val = rt_val.max(s[7]);
                    break;
                }
            }
            if connected && logged_xinput_slot != Some(connected_slot) {
                logged_xinput_slot = Some(connected_slot);
                tracing::info!("custom-radio input: XInput controller active on slot {connected_slot}");
            }
        }
        if let Some((ds_btns, ds_lt, ds_rt)) = game_bridge::read_iopad_buttons_and_triggers() {
            connected = true;
            btns |= ds_btns;
            lt_val = lt_val.max(ds_lt);
            rt_val = rt_val.max(ds_rt);
            if !logged_dualsense {
                logged_dualsense = true;
                tracing::info!("custom-radio input: DualSense ioPad controller active");
            }
        }
        if connected {
            let dpad_left_held = (btns & 0x0004) != 0;

                if (btns != 0 || lt_val > 40 || rt_val > 40) && LAST_INPUT_KB.swap(false, Ordering::Relaxed) {
                    push_cmd(Cmd::RefreshWheelLabels);
                }

                let rb_held = (btns & 0x0200) != 0;
                let x_now = (btns & 0x4000) != 0;
                let r3_now = (btns & 0x0080) != 0;
                let dd_now = (btns & 0x0002) != 0;
                let du_now = (btns & 0x0001) != 0;
                let dr_now = (btns & 0x0008) != 0;

                // RB chords (VI Music Overlay style) work any time a custom station is tuned, so the
                // Radio Wheel does not have to be open. They are read first; while RB is held the
                // wheel branch stays quiet so one press never fires twice.
                // Phone Radio player shown: A = play/pause, D-Pad left/right = track, up/down = station, R3 = volume.
                let player = crate::phone_app::player_open() && !rb_held;
                let p_now = [(btns & 0x1000) != 0, dpad_left_held, dr_now, du_now, dd_now, r3_now];
                if player {
                    if p_now[0] && !prev_p[0] { phone_command(PhoneCmd::TogglePlayPause); }
                    if p_now[1] && !prev_p[1] { phone_command(PhoneCmd::PrevTrack); }
                    if p_now[2] && !prev_p[2] { phone_command(PhoneCmd::NextTrack); }
                    if p_now[3] && !prev_p[3] { phone_command(PhoneCmd::StationStep(-1)); }
                    if p_now[4] && !prev_p[4] { phone_command(PhoneCmd::StationStep(1)); }
                    if p_now[5] && !prev_p[5] { phone_command(PhoneCmd::VolumeStep); }
                    // B: handled by our screen's own Back prompt (its EXIT event, `phone_app.rs`). Reading it
                    // here as well raced the phone's own handling of the same press (dilih 1.4 closed the phone).
                    if p_now.iter().zip(prev_p.iter()).any(|(n, p)| *n && !*p) {
                        crate::phone_app::note_input();
                    }
                }
                prev_p = p_now;

                // On foot RB + D-Pad down puts the headphones on / off (as the phone's play/pause), even before
                // any station was played (the first one starts).
                if !player && rb_held && !snap.in_vehicle && dd_now && !prev_rb_down {
                    headphones_toggle();
                }
                let rb_combos_on = !player && rb_held && SELECTED_STATION.load(Ordering::Acquire) != 0;
                if rb_combos_on {
                    if dr_now && !prev_rb_right { push_cmd(Cmd::NextTrack); }
                    if dpad_left_held && !prev_rb_left { push_cmd(Cmd::PrevTrack); }
                    if dd_now && !prev_rb_down && snap.in_vehicle {
                        push_cmd(Cmd::TogglePlayPause);
                    }
                    // On a world radio set its own Y button sets the volume; R3 steps volume in vehicles or Headphones mode.
                    if r3_now && !prev_rb_vol && (snap.in_vehicle || PLAY_ON_FOOT.load(Ordering::Relaxed)) {
                        VOLUME_TOAST.store(true, Ordering::Release);
                        push_cmd(Cmd::VolumeStep);
                    }
                }
                prev_rb_right = dr_now;
                prev_rb_left = dpad_left_held;
                prev_rb_down = dd_now;
                prev_rb_vol = r3_now;

                if !player && !rb_combos_on && (wheel::is_audio_menu_open() || dpad_left_held) {
                    // Trigger hysteresis (> 75 press, < 35 release) so quick RT/LT taps fire crisply!
                    let rt_now = if rt_held { rt_val >= 35 } else { rt_val > 75 };
                    let lt_now = if lt_held { lt_val >= 35 } else { lt_val > 75 };

                    // In a menu, allow skipping when our wheel tile is focused OR the active vehicle radio is ours.
                    let active_in_car_ours = snap.in_vehicle
                        && !CAR_RADIO_OFF.load(Ordering::Acquire)
                        && (native_stations::lookup_by_ptr(snap.game_station_ptr).is_some()
                            || KEEP_CUSTOM_OVERRIDE.load(Ordering::Relaxed));
                    if SELECTED_STATION.load(Ordering::Acquire) != 0
                        && (!wheel::is_audio_menu_open() || wheel::shows_ours() || active_in_car_ours)
                    {
                        if rt_now && !rt_held { push_cmd(Cmd::NextTrack); }
                        if lt_now && !lt_held { push_cmd(Cmd::PrevTrack); }
                        if (x_now && !prev_x) || (dd_now && !prev_dpad_down) { push_cmd(Cmd::TogglePlayPause); }
                        // On a world radio set its volume is Y; allow R3/D-Pad Up in vehicles or Headphones mode.
                        if (snap.in_vehicle || PLAY_ON_FOOT.load(Ordering::Relaxed))
                            && ((r3_now && !prev_r3) || (du_now && !prev_dpad_up))
                        {
                            push_cmd(Cmd::VolumeStep);
                        }
                    }
                    rt_held = rt_now;
                    lt_held = lt_now;
                    prev_x = x_now;
                    prev_r3 = r3_now;
                    prev_dpad_down = dd_now;
                    prev_dpad_up = du_now;
                } else {
                    rt_held = false;
                    lt_held = false;
                    prev_x = false;
                    prev_r3 = false;
                    prev_dpad_down = false;
                    prev_dpad_up = false;
                }
        }
    }
}

// ---------------------------------------------------------------------------------------------------------------
// Pause Menu > Mod Settings > "Custom Radio" Tab (via `bbc_mods.dll` C-ABI SDK)

extern "C" fn get_enabled() -> bool { ENABLED.load(Ordering::Relaxed) }
extern "C" fn set_enabled(v: bool) { ENABLED.store(v, Ordering::Relaxed) }
extern "C" fn get_on_foot() -> bool { PLAY_ON_FOOT.load(Ordering::Relaxed) }
extern "C" fn set_on_foot(v: bool) { PLAY_ON_FOOT.store(v, Ordering::Relaxed) }
extern "C" fn get_duck() -> bool { DUCK_CUTSCENES.load(Ordering::Relaxed) }
extern "C" fn set_duck(v: bool) { DUCK_CUTSCENES.store(v, Ordering::Relaxed) }
extern "C" fn get_pause_menu() -> bool { PAUSE_IN_MENU.load(Ordering::Relaxed) }
extern "C" fn set_pause_menu(v: bool) { PAUSE_IN_MENU.store(v, Ordering::Relaxed) }
extern "C" fn get_notify_track_foot() -> bool { NOTIFY_TRACK_FOOT.load(Ordering::Relaxed) }
extern "C" fn set_notify_track_foot(v: bool) { NOTIFY_TRACK_FOOT.store(v, Ordering::Relaxed) }
extern "C" fn get_notify_track_vehicle() -> bool { NOTIFY_TRACK_VEHICLE.load(Ordering::Relaxed) }
extern "C" fn set_notify_track_vehicle(v: bool) { NOTIFY_TRACK_VEHICLE.store(v, Ordering::Relaxed) }
extern "C" fn get_notify_volume_foot() -> bool { NOTIFY_VOLUME_FOOT.load(Ordering::Relaxed) }
extern "C" fn set_notify_volume_foot(v: bool) { NOTIFY_VOLUME_FOOT.store(v, Ordering::Relaxed) }
extern "C" fn get_notify_volume_vehicle() -> bool { NOTIFY_VOLUME_VEHICLE.load(Ordering::Relaxed) }
extern "C" fn set_notify_volume_vehicle(v: bool) { NOTIFY_VOLUME_VEHICLE.store(v, Ordering::Relaxed) }
pub(crate) mod playback;

extern "C" fn get_shuffle() -> bool { SHUFFLE_LOCAL.load(Ordering::Relaxed) }
extern "C" fn set_shuffle(v: bool) { SHUFFLE_LOCAL.store(v, Ordering::Relaxed) }

extern "C" fn station_values(ctx: *mut c_void, push: CValuesPush) {
    let s0 = "Stock Game Radio";
    push(ctx, s0.as_ptr(), s0.len());
    if let Some(rt) = RT.get() {
        let c = rt.cfg.lock().unwrap_or_else(|e| e.into_inner());
        for st in &c.stations {
            push(ctx, st.name.as_ptr(), st.name.len());
        }
    }
}
extern "C" fn get_station() -> usize { SELECTED_STATION.load(Ordering::Acquire) }
extern "C" fn set_station(idx: usize) { push_cmd(Cmd::SelectStation(idx)) }

extern "C" fn volume_values(ctx: *mut c_void, push: CValuesPush) {
    for i in 1..=10 {
        let s = format!("{}%", i * 10);
        push(ctx, s.as_ptr(), s.len());
    }
}
extern "C" fn get_volume() -> usize {
    ((VOLUME_PCT.load(Ordering::Relaxed).clamp(10, 100) / 10) as usize).saturating_sub(1)
}
extern "C" fn set_volume(idx: usize) {
    VOLUME_PCT.store(((idx + 1) * 10).min(100) as u8, Ordering::Relaxed);
    push_cmd(Cmd::RefreshWheelLabels);
}

extern "C" fn get_zero() -> usize { 0 }

extern "C" fn skip_track_values(ctx: *mut c_void, push: CValuesPush) {
    for s in ["Ready", "Next Track", "Previous Track"] {
        push(ctx, s.as_ptr(), s.len());
    }
}
extern "C" fn set_skip_track(idx: usize) {
    match idx {
        1 => push_cmd(Cmd::NextTrack),
        2 => push_cmd(Cmd::PrevTrack),
        _ => {}
    }
}

extern "C" fn reload_values(ctx: *mut c_void, push: CValuesPush) {
    for s in ["Ready", "Reload Now"] {
        push(ctx, s.as_ptr(), s.len());
    }
}
extern "C" fn set_reload(idx: usize) {
    if idx == 1 {
        push_cmd(Cmd::ReloadConfig);
    }
}

fn register_mod_settings() {
    const GROUP: &str = "Custom Radio";
    sdk::register_switch(
        GROUP,
        "custom_radio.on",
        "Custom Radio & Spotify",
        "Enable Custom Radio stations (local folders, streams, YouTube) and Spotify in the Radio Wheel.",
        get_enabled,
        set_enabled,
    );
    sdk::register_choice(
        GROUP,
        "custom_radio.station",
        "Active Station",
        "Choose Stock GTA Radio, Spotify, or any Custom Radio station from custom-radios\\.",
        station_values,
        get_station,
        set_station,
    );
    sdk::register_choice(
        GROUP,
        "custom_radio.skip",
        "Skip Track",
        "Hold Radio Wheel (D-Pad Left) + LT/RT to Skip, R3 for Volume, X to Pause (or PgUp/PgDn, Home/End, F6).",
        skip_track_values,
        get_zero,
        set_skip_track,
    );
    sdk::register_choice(
        GROUP,
        "custom_radio.output",
        "Audio Output",
        "Choose the radio playback device. An offline selection stays silent until reconnected. Spotify uses its own output.",
        crate::outputs::values,
        crate::outputs::get,
        crate::outputs::set,
    );
    sdk::register_choice(
        GROUP,
        "custom_radio.volume",
        "Radio Volume",
        "Calibrated volume level for Custom Radio & Spotify (also follows Pause Menu Audio sliders & phone-call ducking).",
        volume_values,
        get_volume,
        set_volume,
    );
    sdk::register_switch(
        GROUP,
        "custom_radio.on_foot",
        "Headphones (Play On Foot)",
        "Keep Custom Radio or Spotify playing even after exiting your vehicle.",
        get_on_foot,
        set_on_foot,
    );
    sdk::register_switch(
        GROUP,
        "custom_radio.resume_local",
        "Resume Local Stations",
        "Save each folder station's song and position. Overrides Radio Clock for local folders on the next tune.",
        resume::enabled,
        resume::set_enabled,
    );
    sdk::register_switch(
        GROUP,
        "custom_radio.duck_cutscenes",
        "Auto Duck (Calls, Dialogue & Cutscenes)",
        "Lower Custom Radio & Spotify automatically during phone calls, dialogue, and cutscenes.",
        get_duck,
        set_duck,
    );
    sdk::register_switch(
        GROUP,
        "custom_radio.pause_menu",
        "Pause in Pause Menu",
        "Automatically pause Custom Radio & Spotify while the pause menu is open.",
        get_pause_menu,
        set_pause_menu,
    );
    sdk::register_switch(
        GROUP,
        "custom_radio.notify_track_foot",
        "Track Notifications On Foot",
        "Show the new track's title and artist on foot (Headphones mode).",
        get_notify_track_foot,
        set_notify_track_foot,
    );
    sdk::register_switch(
        GROUP,
        "custom_radio.notify_track_vehicle",
        "Track Notifications In Vehicles",
        "Show the new track's title and artist in a vehicle.",
        get_notify_track_vehicle,
        set_notify_track_vehicle,
    );
    sdk::register_switch(
        GROUP,
        "custom_radio.notify_volume_foot",
        "Volume Notifications On Foot",
        "Show the volume after RB + R3 on foot (Headphones mode).",
        get_notify_volume_foot,
        set_notify_volume_foot,
    );
    sdk::register_switch(
        GROUP,
        "custom_radio.notify_volume_vehicle",
        "Volume Notifications In Vehicles",
        "Show the volume after RB + R3 in a vehicle.",
        get_notify_volume_vehicle,
        set_notify_volume_vehicle,
    );
    sdk::register_switch(
        GROUP,
        "custom_radio.shuffle",
        "Shuffle Local Stations",
        "Shuffle track order inside local folder radio stations.",
        get_shuffle,
        set_shuffle,
    );
    sdk::register_choice(
        GROUP,
        "custom_radio.playback",
        "Local Playback Mode",
        "Overrides shuffle for local folders. Use existing settings restores the shuffle switch and station defaults.",
        playback::values,
        playback::get,
        playback::set,
    );
    sdk::register_choice(
        GROUP,
        "custom_radio.reload",
        "Reload Stations",
        "Re-scan custom-radios\\ folders and stations.ini (after using Edit-Radio-Stations.cmd) without restarting.",
        reload_values,
        get_zero,
        set_reload,
    );
}

pub fn install(base: usize) {
    let dir = default_radio_dir();
    let cfg = load_config(&dir);
    station_icons::configure(&cfg.stations, &dir);

    let (volume, initial) = volume::VolumeMemory::load(&dir, cfg.volume_pct);
    VOLUME_PCT.store(initial, Ordering::Relaxed);
    PLAY_ON_FOOT.store(cfg.play_on_foot, Ordering::Relaxed);
    DUCK_CUTSCENES.store(cfg.duck_in_cutscenes, Ordering::Relaxed);
    PAUSE_IN_MENU.store(cfg.pause_in_menu, Ordering::Relaxed);
    NOTIFY_TRACK_FOOT.store(cfg.notify_track_foot, Ordering::Relaxed);
    NOTIFY_TRACK_VEHICLE.store(cfg.notify_track_vehicle, Ordering::Relaxed);
    NOTIFY_VOLUME_FOOT.store(cfg.notify_volume_foot, Ordering::Relaxed);
    NOTIFY_VOLUME_VEHICLE.store(cfg.notify_volume_vehicle, Ordering::Relaxed);
    SHUFFLE_LOCAL.store(cfg.shuffle, Ordering::Relaxed);
    playback::load(&dir);
    SPOTIFY_MODE.store(cfg.spotify_mode as u8, Ordering::Relaxed);

    let station_count = cfg.stations.len();
    let spotify_api = Arc::new(SpotifyApi::new(&dir));
    crate::outputs::install(&dir);
    let sink = WasapiSink::start();

    let rt = Arc::new(Runtime {
        cfg: Mutex::new(cfg),
        now_playing: Arc::new(Mutex::new(NowPlaying::default())),
        cmds: Mutex::new(Vec::new()),
        sink,
        current_dur_ms: Arc::new(AtomicU64::new(0)),
        current_seek_ms: Arc::new(AtomicU64::new(0)),
        spotify_api,
        stop_stream: Arc::new(AtomicBool::new(false)),
        station_gen: AtomicUsize::new(0),
        resume: resume::Memory::new(&dir),
    });
    let _ = RT.set(Arc::clone(&rt));

    icons::install(base);
    crate::text_names::install(base);
    game_bridge::install(base);
    native_stations::install(base);
    wheel::install(base);
    crate::phone_app::install(base);
    crate::phone_screen::install(base);
    crate::feed::install(base);
    crate::lang::install(base);
    register_mod_settings();
    INSTALLED.store(true, Ordering::Release);

    let rt_coord = Arc::clone(&rt);
    let _ = std::thread::Builder::new().name("custom-radio-coord".into()).spawn(move || {
        coordinator_thread(rt_coord, volume);
    });
    let _ = std::thread::Builder::new().name("custom-radio-input".into()).spawn(input_thread);

    let summary = format!(
        "custom-radio plugin v{}: installed (dir={}, stations={}, on={})",
        env!("CARGO_PKG_VERSION"),
        dir.display(),
        station_count,
        is_enabled()
    );
    tracing::info!("{summary}");
    sdk::log_host(&summary);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn calibrated_gain_matches_stock_level_and_ducks_on_phone_call() {
        let driving = game_bridge::GameSnapshot {
            player_ready: true,
            in_vehicle: true,
            paused: false,
            in_cutscene: false,
            in_conversation: false,
            game_station_ptr: 0x1234,
            game_radio_slider: 1.0,
            game_dynamic_duck: 1.0,
        };
        let g_drive = compute_calibrated_gain(70, false, &driving, true, false);
        // 0.70^1.3 * 0.72 ≈ 0.453 (clear, punchy stock game car radio loudness).
        assert!((0.40..=0.52).contains(&g_drive), "g_drive={g_drive}");

        let g_spotify = compute_calibrated_gain(70, true, &driving, true, false);
        // 0.70^1.3 * 1.00 ≈ 0.629 (63% Windows session volume for Spotify at default 70%).
        assert!((0.58..=0.68).contains(&g_spotify), "g_spotify={g_spotify}");

        // Lucia phone call ducks radio category by ~-14 dB (~0.20 linear) — must not double-duck with conversation flag.
        let mut phone_call = driving;
        phone_call.game_dynamic_duck = 0.20;
        phone_call.in_conversation = true;
        let g_call = compute_calibrated_gain(70, false, &phone_call, true, false);
        assert!((g_call - g_drive * 0.20).abs() < 1e-4, "g_call={g_call}, g_drive={g_drive}");

        // Phone call when Dynamic Mixer stays at 0.0 dB (1.0 linear): native conversation signal ducks to 0.32.
        let mut conv_only = driving;
        conv_only.in_conversation = true;
        let g_conv = compute_calibrated_gain(70, false, &conv_only, true, false);
        assert!((g_conv - g_drive * 0.32).abs() < 1e-4, "g_conv={g_conv}, g_drive={g_drive}");
        // Turning Auto Duck off disables conversation ducking too.
        let g_conv_off = compute_calibrated_gain(70, false, &conv_only, false, false);
        assert!((g_conv_off - g_drive).abs() < 1e-4, "g_conv_off={g_conv_off}, g_drive={g_drive}");

        // Lowering Pause Menu Music/Radio slider to 50% halves volume.
        let mut half_slider = driving;
        half_slider.game_radio_slider = 0.50;
        let g_half = compute_calibrated_gain(70, false, &half_slider, true, false);
        assert!((g_half - g_drive * 0.50).abs() < 1e-4);
    }
}
