//! Non-Premium & Zero-Setup Spotify integration (works with BOTH Spotify Free Web Player at
//! `open.spotify.com` in Chrome/Edge/Brave/Firefox/Opera/Vivaldi AND the Spotify Desktop app):
//!
//! Dual-layer architecture so Spotify ALWAYS works even if Windows' `NPSMSvc` (SMTC) service hangs:
//! 1. **Primary — Windows SMTC (`GlobalSystemMediaTransportControlsSessionManager`) with strict
//!    non-blocking 1.2s timeout** (never calls infinite `.join()`!). Reads live Track Title, Artist,
//!    PlaybackStatus, and Timeline progress, and sends Play / Pause / Next / Prev commands.
//! 2. **Automatic Fallback — Direct WASAPI + Async Win32 (`PostMessageW` / `SendMessageTimeoutW(50ms)`):**
//!    If Windows SMTC times out or returns no session, finds `spotify.exe` (or the active browser hosting
//!    Spotify Web Player) directly from WASAPI audio sessions, reads Track Title & Artist safely with a
//!    hard 50ms `SMTO_ABORTIFHUNG` timeout ONLY on that process's window, and sends Play/Pause/Skip via
//!    `PostMessageW(WM_APPCOMMAND)` (Spotify Desktop) or state-aware hardware media keys (Web Player)!
//! 3. **Volume & Live Ducking — WASAPI `IAudioSessionManager2` -> `ISimpleAudioVolume`:**
//!    Smoothly matches the Xbox title car radio loudness, Pause Menu sliders, car-exit auto-pause, and Lucia
//!    phone-call / cutscene ducking without touching `NPSMSvc`.

use std::cell::OnceCell;
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use windows::Media::Control::{
    GlobalSystemMediaTransportControlsSession, GlobalSystemMediaTransportControlsSessionManager,
    GlobalSystemMediaTransportControlsSessionPlaybackStatus,
};
use windows::Win32::Foundation::{CloseHandle, HWND, LPARAM, WPARAM};
use windows::Win32::Media::Audio::{
    AudioSessionStateActive, IAudioSessionControl2, IAudioSessionManager2, IMMDeviceEnumerator,
    ISimpleAudioVolume, MMDeviceEnumerator, eConsole, eRender,
};
use windows::Win32::System::Com::{CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx};
use windows::Win32::System::Threading::{
    OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetWindowThreadProcessId, IsWindowVisible, PostMessageW, SMTO_ABORTIFHUNG,
    SendMessageTimeoutW, WM_APPCOMMAND, WM_GETTEXT,
};
use windows::core::{BOOL, Interface, PWSTR};
use windows_future::{AsyncStatus, IAsyncOperation};

use windows::Storage::Streams::{DataReader, IRandomAccessStreamReference};
use windows::Win32::Graphics::Imaging::{
    CLSID_WICImagingFactory2, GUID_WICPixelFormat32bppRGBA, IWICImagingFactory,
    WICBitmapDitherTypeNone, WICBitmapInterpolationModeFant, WICBitmapPaletteTypeMedianCut,
    WICDecodeMetadataCacheOnLoad,
};
use windows::Win32::UI::Shell::SHCreateMemStream;

use crate::audio::NowPlaying;

static SAVED_ORIG_VOL: Mutex<Option<(String, f32)>> = Mutex::new(None);
static ACTIVE_TARGET_EXE: Mutex<Option<String>> = Mutex::new(None);
static WE_MODIFIED_VOL: AtomicBool = AtomicBool::new(false);
static LAST_LOGGED_BACKEND: Mutex<String> = Mutex::new(String::new());
static SMTC_PROBE_DONE: AtomicBool = AtomicBool::new(false);
static SMTC_AVAILABLE: AtomicBool = AtomicBool::new(false);

struct TrackClock {
    key: String,
    elapsed_ms: u64,
    dur_ms: u64,
    playing: bool,
    last_tick: Instant,
}

static TRACK_CLOCK: Mutex<Option<TrackClock>> = Mutex::new(None);
static DUR_CACHE: OnceLock<Mutex<HashMap<String, u64>>> = OnceLock::new();
static DUR_INFLIGHT: OnceLock<Mutex<HashSet<String>>> = OnceLock::new();

fn dur_cache() -> &'static Mutex<HashMap<String, u64>> {
    DUR_CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

fn dur_inflight() -> &'static Mutex<HashSet<String>> {
    DUR_INFLIGHT.get_or_init(|| Mutex::new(HashSet::new()))
}

fn lookup_itunes_duration_ms(artist: &str, title: &str) -> Option<u64> {
    let query = format!("{artist} {title}");
    let url = format!(
        "https://itunes.apple.com/search?term={}&entity=song&limit=1",
        crate::util::url_encode(&query)
    );
    let resp = crate::util::http_request("GET", &url, &[], None, 2500).ok()?;
    if resp.status != 200 {
        return None;
    }
    let root = crate::util::Json::parse(&resp.text())?;
    let results = root.get("results")?.as_arr()?;
    let ms = results.first()?.get("trackTimeMillis")?.as_u64()?;
    if (5_000..=7_200_000).contains(&ms) { Some(ms) } else { None }
}

fn update_direct_track_clock(artist: &str, title: &str, playing: bool) -> (u64, u64) {
    let is_real_track = !title.is_empty()
        && !title.eq_ignore_ascii_case("spotify")
        && !artist.eq_ignore_ascii_case("paused")
        && !artist.eq_ignore_ascii_case("connecting...");

    let now = Instant::now();
    if !is_real_track {
        let mut g = TRACK_CLOCK.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(c) = g.as_mut() {
            if c.playing {
                let dt = now.saturating_duration_since(c.last_tick).as_millis() as u64;
                c.elapsed_ms = c.elapsed_ms.saturating_add(dt);
                if c.dur_ms > 0 {
                    c.elapsed_ms = c.elapsed_ms.min(c.dur_ms);
                }
            }
            c.playing = false;
            c.last_tick = now;
            return (c.elapsed_ms, c.dur_ms);
        }
        return (0, 0);
    }

    let key = format!("{} - {}", artist.trim(), title.trim());
    let cached_dur = dur_cache().lock().unwrap_or_else(|e| e.into_inner()).get(&key).copied();
    if cached_dur.is_none() {
        let mut inf = dur_inflight().lock().unwrap_or_else(|e| e.into_inner());
        if inf.insert(key.clone()) {
            let a = artist.trim().to_string();
            let t = title.trim().to_string();
            let k = key.clone();
            let _ = std::thread::Builder::new().name("custom-radio-dur-lookup".into()).spawn(move || {
                let ms = lookup_itunes_duration_ms(&a, &t).unwrap_or(0);
                dur_cache().lock().unwrap_or_else(|e| e.into_inner()).insert(k.clone(), ms);
                dur_inflight().lock().unwrap_or_else(|e| e.into_inner()).remove(&k);
                if ms > 0 {
                    let mut cg = TRACK_CLOCK.lock().unwrap_or_else(|e| e.into_inner());
                    if let Some(c) = cg.as_mut()
                        && c.key == k
                    {
                        c.dur_ms = ms;
                    }
                }
            });
        }
    }

    let mut g = TRACK_CLOCK.lock().unwrap_or_else(|e| e.into_inner());
    match g.as_mut() {
        Some(c) if c.key == key => {
            if c.playing {
                let dt = now.saturating_duration_since(c.last_tick).as_millis() as u64;
                c.elapsed_ms = c.elapsed_ms.saturating_add(dt);
                if c.dur_ms > 0 {
                    c.elapsed_ms = c.elapsed_ms.min(c.dur_ms);
                }
            }
            if c.dur_ms == 0
                && let Some(d) = cached_dur
                && d > 0
            {
                c.dur_ms = d;
            }
            c.playing = playing;
            c.last_tick = now;
            (c.elapsed_ms, c.dur_ms)
        }
        _ => {
            let dur = cached_dur.unwrap_or(0);
            *g = Some(TrackClock { key, elapsed_ms: 0, dur_ms: dur, playing, last_tick: now });
            (0, dur)
        }
    }
}

/// Returns smoothly interpolated `(pos_ms, dur_ms)` for Spotify when using the Direct Win32/WASAPI
/// fallback (or from the most recent SMTC timeline sample).
pub fn live_track_clock_ms() -> Option<(u64, u64)> {
    let mut g = TRACK_CLOCK.lock().unwrap_or_else(|e| e.into_inner());
    let c = g.as_mut()?;
    let now = Instant::now();
    if c.playing {
        let dt = now.saturating_duration_since(c.last_tick).as_millis() as u64;
        c.elapsed_ms = c.elapsed_ms.saturating_add(dt);
        if c.dur_ms > 0 {
            c.elapsed_ms = c.elapsed_ms.min(c.dur_ms);
        }
    }
    c.last_tick = now;
    Some((c.elapsed_ms, c.dur_ms))
}

thread_local! {
    static SMTC_MGR: OnceCell<GlobalSystemMediaTransportControlsSessionManager> = const { OnceCell::new() };
}

const BROWSER_EXES: &[(&str, &str)] = &[
    ("chrome", "chrome.exe"),
    ("msedge", "msedge.exe"),
    ("edge", "msedge.exe"),
    ("brave", "brave.exe"),
    ("opera", "opera.exe"),
    ("vivaldi", "vivaldi.exe"),
    ("firefox", "firefox.exe"),
    ("308046b0af4a39cb", "firefox.exe"),
    ("e7cf176e110c211b", "firefox.exe"),
    ("zen", "zen.exe"),
    ("floorp", "floorp.exe"),
    ("waterfox", "waterfox.exe"),
    ("librewolf", "librewolf.exe"),
    ("arc", "arc.exe"),
];

const APPCOMMAND_MEDIA_NEXTTRACK: isize = 11 << 16;
const APPCOMMAND_MEDIA_PREVIOUSTRACK: isize = 12 << 16;
const APPCOMMAND_MEDIA_PLAY_PAUSE: isize = 14 << 16;

const VK_MEDIA_NEXT_TRACK: u8 = 0xB0;
const VK_MEDIA_PREV_TRACK: u8 = 0xB1;
const VK_MEDIA_PLAY_PAUSE: u8 = 0xB3;
const KEYEVENTF_KEYUP: u32 = 0x0002;

#[link(name = "user32")]
unsafe extern "system" {
    fn keybd_event(vk: u8, scan: u8, flags: u32, extra: usize);
}

fn ensure_mta() {
    // SAFETY: safe to call per worker thread.
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
    }
}

/// Polls a WinRT `IAsyncOperation<T>` with a strict bounded timeout so a wedged Windows `NPSMSvc`
/// service NEVER hangs our Spotify worker thread!
fn await_op<T: windows::core::RuntimeType>(op: IAsyncOperation<T>, timeout: Duration) -> Option<T> {
    let deadline = Instant::now() + timeout;
    loop {
        match op.Status().ok()? {
            AsyncStatus::Completed => return op.GetResults().ok(),
            AsyncStatus::Canceled | AsyncStatus::Error => return None,
            AsyncStatus::Started => {
                if Instant::now() >= deadline {
                    let _ = op.Cancel();
                    return None;
                }
                std::thread::sleep(Duration::from_millis(20));
            }
            _ => return None,
        }
    }
}

fn get_smtc_manager() -> Option<GlobalSystemMediaTransportControlsSessionManager> {
    ensure_mta();
    if let Some(mgr) = SMTC_MGR.with(|cell| cell.get().cloned()) {
        return Some(mgr);
    }
    // Probe Windows SMTC (`NPSMSvc`) AT MOST ONCE per game session on a disposable background thread.
    // If `NPSMSvc` is wedged (even if `RequestAsync()` itself blocks synchronously inside WinRT RPC),
    // we wait at most 1.0s once and stay permanently on the fast (~15ms) Direct Win32/WASAPI backend!
    if SMTC_PROBE_DONE.swap(true, Ordering::AcqRel) {
        return None;
    }
    let (tx, rx) = std::sync::mpsc::channel::<bool>();
    let _ = std::thread::Builder::new().name("custom-radio-smtc-probe".into()).spawn(move || {
        ensure_mta();
        let ok = GlobalSystemMediaTransportControlsSessionManager::RequestAsync()
            .ok()
            .and_then(|op| await_op(op, Duration::from_millis(900)))
            .is_some();
        let _ = tx.send(ok);
    });
    match rx.recv_timeout(Duration::from_millis(1000)) {
        Ok(true) => {
            SMTC_AVAILABLE.store(true, Ordering::Release);
            let op = GlobalSystemMediaTransportControlsSessionManager::RequestAsync().ok()?;
            let mgr = await_op(op, Duration::from_millis(800))?;
            let _ = SMTC_MGR.with(|cell| cell.set(mgr.clone()));
            Some(mgr)
        }
        _ => {
            SMTC_AVAILABLE.store(false, Ordering::Release);
            tracing::warn!(
                "custom-radio spotify: Windows SMTC (NPSMSvc) timed out; locked onto fast Direct Win32/WASAPI backend for this session"
            );
            None
        }
    }
}

fn process_exe_name(pid: u32) -> Option<String> {
    if pid == 0 {
        return None;
    }
    // SAFETY: Win32 process image query with limited read-only rights; handle closed immediately.
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut buf = [0u16; 520];
        let mut len = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut len).is_ok();
        let _ = CloseHandle(h);
        if !ok || len == 0 {
            return None;
        }
        let path = String::from_utf16_lossy(&buf[..len as usize]).to_ascii_lowercase();
        path.rsplit(['\\', '/']).next().map(str::to_string)
    }
}

fn exe_for_app_id(app_id: &str) -> Option<&'static str> {
    let lower = app_id.to_ascii_lowercase();
    if lower.contains("spotify") {
        return Some("spotify.exe");
    }
    for &(needle, exe) in BROWSER_EXES {
        if lower.contains(needle) {
            return Some(exe);
        }
    }
    None
}

fn is_known_browser_exe(exe: &str) -> bool {
    BROWSER_EXES.iter().any(|&(_, b)| b == exe)
}

fn note_backend(exe: &str, detail: &str) {
    *ACTIVE_TARGET_EXE.lock().unwrap_or_else(|e| e.into_inner()) = Some(exe.to_string());
    let label = format!("{detail} ({exe})");
    let mut prev = LAST_LOGGED_BACKEND.lock().unwrap_or_else(|e| e.into_inner());
    if *prev != label {
        *prev = label.clone();
        tracing::info!("custom-radio spotify: connected via {label}");
    }
}

fn find_smtc_session() -> Option<GlobalSystemMediaTransportControlsSession> {
    let mgr = get_smtc_manager()?;
    let sessions = mgr.GetSessions().ok()?;
    let count = sessions.Size().ok()?;

    let mut browser_candidates: Vec<(GlobalSystemMediaTransportControlsSession, String, &'static str)> = Vec::new();
    for i in 0..count {
        if let Ok(sess) = sessions.GetAt(i) {
            let app_id = sess.SourceAppUserModelId().map(|s| s.to_string_lossy()).unwrap_or_default();
            if app_id.to_ascii_lowercase().contains("spotify") {
                note_backend("spotify.exe", "Spotify Desktop SMTC");
                return Some(sess);
            }
            if let Some(exe) = exe_for_app_id(&app_id) {
                browser_candidates.push((sess, app_id, exe));
            }
        }
    }

    if let Ok(cur) = mgr.GetCurrentSession() {
        let cur_id = cur.SourceAppUserModelId().map(|s| s.to_string_lossy()).unwrap_or_default();
        if let Some(exe) = exe_for_app_id(&cur_id) {
            note_backend(exe, "Spotify Web Player SMTC");
            return Some(cur);
        }
    }

    if let Some((sess, _app_id, exe)) = browser_candidates.into_iter().next() {
        note_backend(exe, "Spotify Web Player SMTC");
        return Some(sess);
    }
    None
}

// ---------------------------------------------------------------------------------------------------------------
// Direct Win32 / WASAPI Fallback (100% immune to hung Windows `NPSMSvc` / SMTC!)

struct FoundWindow {
    hwnd: HWND,
    exe: String,
    title: String,
}

/// Finds a visible window belonging to `spotify.exe` or a browser tab showing Spotify, using a hard
/// 50ms `SendMessageTimeoutW(..., SMTO_ABORTIFHUNG)` ONLY on Spotify/browser PIDs (never touches other apps!).
fn find_spotify_or_web_window(preferred_exe: Option<&str>) -> Option<FoundWindow> {
    struct Ctx<'a> {
        preferred: Option<&'a str>,
        desktop: Option<FoundWindow>,
        web_spotify: Option<FoundWindow>,
        preferred_any: Option<FoundWindow>,
    }

    unsafe extern "system" fn enum_cb(hwnd: HWND, lparam: LPARAM) -> BOOL {
        unsafe {
            if !IsWindowVisible(hwnd).as_bool() {
                return BOOL(1);
            }
            let mut pid: u32 = 0;
            GetWindowThreadProcessId(hwnd, Some(&mut pid));
            let Some(exe) = process_exe_name(pid) else {
                return BOOL(1);
            };
            let ctx = &mut *(lparam.0 as *mut Ctx);
            let is_desktop = exe == "spotify.exe";
            let is_browser = is_known_browser_exe(&exe);
            let is_pref = ctx.preferred.is_some_and(|p| p == exe);
            if !is_desktop && !is_browser && !is_pref {
                return BOOL(1);
            }

            let mut buf = [0u16; 256];
            let mut written: usize = 0;
            let ok = SendMessageTimeoutW(
                hwnd,
                WM_GETTEXT,
                WPARAM(buf.len()),
                LPARAM(buf.as_mut_ptr() as isize),
                SMTO_ABORTIFHUNG,
                50,
                Some(&mut written),
            );
            if ok.0 == 0 || written == 0 {
                return BOOL(1);
            }
            let len = written.min(buf.len() - 1);
            let title = String::from_utf16_lossy(&buf[..len]).trim().to_string();
            if title.is_empty() {
                return BOOL(1);
            }

            if is_desktop {
                ctx.desktop = Some(FoundWindow { hwnd, exe, title });
                return BOOL(0); // Highest priority found; stop enumerating immediately!
            }
            let lower = title.to_ascii_lowercase();
            if lower.contains("spotify") || title.contains(" \u{2022} ") {
                if ctx.web_spotify.is_none() {
                    ctx.web_spotify = Some(FoundWindow { hwnd, exe, title });
                }
            } else if is_pref && ctx.preferred_any.is_none() {
                ctx.preferred_any = Some(FoundWindow { hwnd, exe, title });
            }
        }
        BOOL(1)
    }

    let mut ctx = Ctx {
        preferred: preferred_exe,
        desktop: None,
        web_spotify: None,
        preferred_any: None,
    };
    unsafe {
        let _ = EnumWindows(Some(enum_cb), LPARAM(&mut ctx as *mut Ctx as isize));
    }
    ctx.desktop.or(ctx.web_spotify).or(ctx.preferred_any)
}

/// Checks WASAPI audio sessions to discover `spotify.exe` or an active browser audio session and
/// whether it is currently playing audio (`AudioSessionStateActive`).
fn detect_wasapi_spotify_or_browser() -> Option<(String, bool)> {
    ensure_mta();
    unsafe {
        let enumerator: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).ok()?;
        let device = enumerator.GetDefaultAudioEndpoint(eRender, eConsole).ok()?;
        let mgr: IAudioSessionManager2 = device.Activate(CLSCTX_ALL, None).ok()?;
        let list = mgr.GetSessionEnumerator().ok()?;
        let count = list.GetCount().ok()?;

        let mut browser_active: Option<String> = None;
        let mut browser_any: Option<String> = None;
        let mut spotify_found: Option<bool> = None;

        for i in 0..count {
            let Ok(ctrl) = list.GetSession(i) else { continue };
            let Ok(ctrl2): Result<IAudioSessionControl2, _> = ctrl.cast() else { continue };
            let Ok(pid) = ctrl2.GetProcessId() else { continue };
            let Some(exe) = process_exe_name(pid) else { continue };
            let active = ctrl.GetState().ok() == Some(AudioSessionStateActive);

            if exe == "spotify.exe" {
                spotify_found = Some(spotify_found.unwrap_or(false) || active);
            } else if is_known_browser_exe(&exe) {
                if active && browser_active.is_none() {
                    browser_active = Some(exe.clone());
                }
                if browser_any.is_none() {
                    browser_any = Some(exe);
                }
            }
        }

        if let Some(active) = spotify_found {
            return Some(("spotify.exe".to_string(), active));
        }
        if let Some(exe) = browser_active {
            return Some((exe, true));
        }
        if let Some(exe) = browser_any {
            return Some((exe, false));
        }
        None
    }
}

/// Parses a Spotify Desktop or Spotify Web Player window title into `(title, artist, is_playing)`.
fn parse_window_track_info(exe: &str, raw_title: &str) -> (String, String, bool) {
    let t = raw_title.trim();
    if exe == "spotify.exe" {
        let lower = t.to_ascii_lowercase();
        if lower == "spotify" || lower == "spotify free" || lower == "spotify premium" {
            return ("Spotify".into(), "Paused".into(), false);
        }
        // Spotify Desktop title format: "Artist - Song Title"
        if let Some((artist, song)) = t.split_once(" - ") {
            return (song.trim().to_string(), artist.trim().to_string(), true);
        }
        return (t.to_string(), "Spotify Desktop".into(), true);
    }

    // Browser title format: strip trailing " - Google Chrome" / " - Microsoft Edge" / " - Brave" / etc.
    let stripped = t
        .rsplit_once(" - ")
        .map(|(head, _browser)| head.trim())
        .unwrap_or(t);
    // Spotify Web Player playing format: "Song Title • Artist"
    if let Some((song, artist)) = stripped.split_once(" \u{2022} ") {
        return (song.trim().to_string(), artist.trim().to_string(), true);
    }
    let lower = stripped.to_ascii_lowercase();
    if lower.contains("spotify") {
        return ("Spotify".into(), "Spotify Web Player".into(), false);
    }
    (stripped.to_string(), "Spotify Web Player".into(), true)
}

fn tap_media_key(vk: u8) {
    // SAFETY: Standard Win32 hardware media key synthesis.
    unsafe {
        keybd_event(vk, 0, 0, 0);
        keybd_event(vk, 0, KEYEVENTF_KEYUP, 0);
    }
}

fn fallback_send_transport(want_play: Option<bool>, skip_next: Option<bool>) -> bool {
    let wasapi = detect_wasapi_spotify_or_browser();
    let pref_exe = wasapi.as_ref().map(|(e, _)| e.as_str());
    let win = find_spotify_or_web_window(pref_exe);

    if let Some(ref w) = win
        && w.exe == "spotify.exe"
    {
        note_backend("spotify.exe", "Spotify Desktop Direct");
        // For Spotify Desktop, the window title ("Spotify Free" vs "Artist - Song") reflects
        // play/pause state immediately, whereas WASAPI's AudioSessionStateActive can lag 1-2s
        // after pausing. Prefer `title_playing` so Play right after Pause never gets skipped!
        let (_, _, title_playing) = parse_window_track_info(&w.exe, &w.title);
        let is_currently_playing = title_playing;
        let cmd = match (want_play, skip_next) {
            (Some(should_play), _) => {
                if should_play == is_currently_playing {
                    return true;
                }
                APPCOMMAND_MEDIA_PLAY_PAUSE
            }
            (_, Some(true)) => APPCOMMAND_MEDIA_NEXTTRACK,
            (_, Some(false)) => APPCOMMAND_MEDIA_PREVIOUSTRACK,
            _ => return false,
        };
        // Asynchronous `PostMessageW` — never blocks!
        let _ = unsafe { PostMessageW(Some(w.hwnd), WM_APPCOMMAND, WPARAM(0), LPARAM(cmd)) };
        return true;
    }

    // Browser / Web Player (or Spotify minimized to tray without visible window):
    let target_exe = win
        .as_ref()
        .map(|w| w.exe.clone())
        .or_else(|| wasapi.as_ref().map(|(e, _)| e.clone()));
    if let Some(ref exe) = target_exe {
        note_backend(exe, if exe == "spotify.exe" { "Spotify Desktop MediaKey" } else { "Spotify Web Player Direct" });
    }
    let is_currently_playing = wasapi.as_ref().is_some_and(|(_, active)| *active);

    if let Some(next) = skip_next {
        tap_media_key(if next { VK_MEDIA_NEXT_TRACK } else { VK_MEDIA_PREV_TRACK });
        return true;
    }
    if let Some(should_play) = want_play {
        // Only toggle Play/Pause if the audio session isn't already in the desired state!
        if should_play != is_currently_playing {
            tap_media_key(VK_MEDIA_PLAY_PAUSE);
        }
        return target_exe.is_some();
    }
    false
}

// ---------------------------------------------------------------------------------------------------------------
// Album art for the radio wheel icon

/// Album art of the current track, already scaled to the wheel icon size (128x128 straight RGBA).
static ALBUM_ART: Mutex<Option<(String, Vec<u8>)>> = Mutex::new(None);
/// The same cover, unframed, at the phone player's size.
static ALBUM_ART_BIG: Mutex<Option<Vec<u8>>> = Mutex::new(None);
/// Track key of the artwork being fetched right now, so one track is never fetched twice.
static ART_PENDING: Mutex<String> = Mutex::new(String::new());

/// Pixels for the wheel icon: the current track's album art, or None while it is not ready.
pub fn album_art_128() -> Option<Vec<u8>> {
    ALBUM_ART
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .as_ref()
        .map(|(_, pixels)| pixels.clone())
}

/// Pixels for the phone player: the current track's cover, `PLAYER_ART_SIZE` square, or None.
pub fn album_art_cover() -> Option<Vec<u8>> {
    ALBUM_ART_BIG.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

/// Track key of the album art held in [`ALBUM_ART`], so the same cover is not fetched twice.
pub fn album_art_key() -> Option<String> {
    ALBUM_ART
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .as_ref()
        .map(|(key, _)| key.clone())
}

fn clear_pending_if_matching(key: &str) {
    let mut pending = ART_PENDING.lock().unwrap_or_else(|e| e.into_inner());
    if pending.as_str() == key {
        pending.clear();
    }
}

/// Fetches the album art in the background when the track changed, then asks for a wheel redraw.
fn request_album_art(
    props: &windows::Media::Control::GlobalSystemMediaTransportControlsSessionMediaProperties,
    key: &str,
) {
    if album_art_key().as_deref() == Some(key) {
        return;
    }
    {
        let mut pending = ART_PENDING.lock().unwrap_or_else(|e| e.into_inner());
        if pending.as_str() == key {
            return;
        }
        *pending = key.to_string();
    }
    let Ok(thumb) = props.Thumbnail() else {
        tracing::info!("custom-radio: no album art offered for [{key}]");
        // Drop stale cover from a previous song, and clear ART_PENDING so a late-arriving
        // SMTC thumbnail for this track will be picked up on the next poll.
        let cleared_stale = {
            let mut g = ALBUM_ART.lock().unwrap_or_else(|e| e.into_inner());
            if g.as_ref().is_some_and(|(k, px)| k != key && !px.is_empty()) {
                *g = None;
                *ALBUM_ART_BIG.lock().unwrap_or_else(|e| e.into_inner()) = None;
                true
            } else {
                false
            }
        };
        if cleared_stale {
            crate::wheel::request_redraw();
        }
        clear_pending_if_matching(key);
        return;
    };
    // The WinRT thumbnail reference is not Send, so its bytes are read here and only the bytes
    // go to the decode thread.
    let Some(bytes) = read_thumbnail_bytes(&thumb) else {
        tracing::info!("custom-radio: album art could not be read for [{key}]");
        clear_pending_if_matching(key);
        return;
    };
    let key_owned = key.to_string();
    let spawn_res = std::thread::Builder::new()
        .name("custom-radio-art".into())
        .spawn(move || {
            let decoded = decode_image_rgba(&bytes, 128);
            let big = decode_image_rgba(&bytes, crate::player_art::COVER);
            // Ignore result if a newer track has already superseded this fetch.
            let still_current = {
                let pending = ART_PENDING.lock().unwrap_or_else(|e| e.into_inner());
                pending.as_str() == key_owned
            };
            if still_current {
                match decoded {
                    Some(pixels) if looks_like_real_cover(&pixels) => {
                        let framed = crate::icons::compose_spotify_art_icon(&pixels, crate::icons::ICON_SIZE);
                        *ALBUM_ART_BIG.lock().unwrap_or_else(|e| e.into_inner()) = big;
                        *ALBUM_ART.lock().unwrap_or_else(|e| e.into_inner()) =
                            Some((key_owned.clone(), framed));
                        tracing::info!("custom-radio: album art ready for [{key_owned}]");
                        crate::wheel::request_redraw();
                    }
                    Some(_) => {
                        // Spotify sends its own flat monochrome mark instead of a cover for some
                        // tracks; keep the drawn logo rather than showing a grey placeholder square.
                        tracing::info!("custom-radio: no real cover for [{key_owned}], keeping the logo");
                        *ALBUM_ART_BIG.lock().unwrap_or_else(|e| e.into_inner()) = None;
                        *ALBUM_ART.lock().unwrap_or_else(|e| e.into_inner()) =
                            Some((key_owned.clone(), Vec::new()));
                        crate::wheel::request_redraw();
                    }
                    None => tracing::info!("custom-radio: album art could not be decoded for [{key_owned}]"),
                }
                clear_pending_if_matching(&key_owned);
            }
        });
    if spawn_res.is_err() {
        clear_pending_if_matching(key);
    }
}

/// Reads the raw bytes (JPEG or PNG) of a media session thumbnail.
fn read_thumbnail_bytes(thumb: &IRandomAccessStreamReference) -> Option<Vec<u8>> {
    let stream = await_op(thumb.OpenReadAsync().ok()?, Duration::from_millis(1500))?;
    let len = stream.Size().ok()? as usize;
    if len == 0 || len > 16 * 1024 * 1024 {
        return None;
    }
    let reader = DataReader::CreateDataReader(&stream).ok()?;
    await_op(reader.LoadAsync(len as u32).ok()?, Duration::from_millis(2000))?;
    let mut buf = vec![0u8; len];
    reader.ReadBytes(&mut buf).ok()?;
    Some(buf)
}

/// Decodes any Windows image format (JPEG, PNG, ...) to `size` x `size` straight RGBA8 with WIC.
/// (`GUID_WICPixelFormat32bppRGBA` outputs straight non-premultiplied RGBA directly.)
fn decode_image_rgba(bytes: &[u8], size: u32) -> Option<Vec<u8>> {
    ensure_mta();
    // SAFETY: WIC works on the byte buffer we own; every COM object is released when it drops.
    unsafe {
        let stream = SHCreateMemStream(Some(bytes))?;
        let factory: IWICImagingFactory =
            CoCreateInstance(&CLSID_WICImagingFactory2, None, CLSCTX_ALL).ok()?;
        let decoder = factory
            .CreateDecoderFromStream(&stream, std::ptr::null(), WICDecodeMetadataCacheOnLoad)
            .ok()?;
        let frame = decoder.GetFrame(0).ok()?;
        let scaler = factory.CreateBitmapScaler().ok()?;
        scaler
            .Initialize(&frame, size, size, WICBitmapInterpolationModeFant)
            .ok()?;
        let converter = factory.CreateFormatConverter().ok()?;
        converter
            .Initialize(
                &scaler,
                &GUID_WICPixelFormat32bppRGBA,
                WICBitmapDitherTypeNone,
                None,
                0.0,
                WICBitmapPaletteTypeMedianCut,
            )
            .ok()?;
        let mut pixels = vec![0u8; (size * size * 4) as usize];
        converter
            .CopyPixels(std::ptr::null(), size * 4, &mut pixels)
            .ok()?;
        Some(pixels)
    }
}

/// True for a real album cover (either coloured or rich grayscale/B&W artwork).
/// Rejects empty images and Spotify's plain monochrome placeholder mark (transparent white glyph
/// or flat 2-tone dark-grey square with a music note).
fn looks_like_real_cover(pixels: &[u8]) -> bool {
    let total = pixels.len() / 4;
    if total == 0 {
        return false;
    }
    let mut opaque = 0usize;
    let mut coloured = 0usize;
    let mut luma_bins = [0usize; 32];
    for px in pixels.chunks_exact(4) {
        if px[3] < 32 {
            continue;
        }
        opaque += 1;
        let max = px[0].max(px[1]).max(px[2]);
        let min = px[0].min(px[1]).min(px[2]);
        if max - min > 24 {
            coloured += 1;
        }
        let luma = (77u32 * u32::from(px[0]) + 150 * u32::from(px[1]) + 29 * u32::from(px[2])) >> 8;
        luma_bins[(luma as usize) >> 3] += 1;
    }
    if opaque == 0 {
        return false;
    }
    if coloured * 100 >= opaque * 2 {
        return true;
    }
    // Grayscale/B&W artwork: must be a mostly opaque square (not a transparent white glyph)
    // with tonal variety across multiple luminance bands (not a flat 2-tone placeholder).
    if opaque * 100 < total * 80 {
        return false;
    }
    let min_bin_pixels = (opaque / 200).max(16);
    let active_bins = luma_bins.iter().filter(|&&count| count >= min_bin_pixels).count();
    active_bins >= 8
}

/// Reads current Spotify (Desktop or Web Player) track metadata & playback timeline.
/// Tries SMTC (bounded 1.2s timeout), then seamlessly falls back to direct WASAPI + 50ms window title!
pub fn query_now_playing(station_name: &str) -> Option<NowPlaying> {
    if let Some(sess) = find_smtc_session()
        && let Some(op) = sess.TryGetMediaPropertiesAsync().ok()
        && let Some(props) = await_op(op, Duration::from_millis(800))
    {
        let title = props.Title().map(|s| s.to_string_lossy()).unwrap_or_default();
        let artist = props.Artist().map(|s| s.to_string_lossy()).unwrap_or_default();
        let playing = sess
            .GetPlaybackInfo()
            .and_then(|p| p.PlaybackStatus())
            .map(|st| st == GlobalSystemMediaTransportControlsSessionPlaybackStatus::Playing)
            .unwrap_or(false);
        let (pos_ms, dur_ms) = sess
            .GetTimelineProperties()
            .map(|tl| {
                let pos = tl.Position().map(|d| (d.Duration.max(0) / 10_000) as u64).unwrap_or(0);
                let end = tl.EndTime().map(|d| (d.Duration.max(0) / 10_000) as u64).unwrap_or(0);
                (pos, end)
            })
            .unwrap_or((0, 0));

        let source_fallback = {
            let exe = ACTIVE_TARGET_EXE.lock().unwrap_or_else(|e| e.into_inner());
            if exe.as_deref() == Some("spotify.exe") {
                "Spotify Desktop"
            } else {
                "Spotify Web Player"
            }
        };

        let final_title = if title.is_empty() { "Spotify".to_string() } else { title };
        let final_artist = if artist.is_empty() { source_fallback.to_string() } else { artist };
        // The wheel icon art follows the track.
        request_album_art(&props, &format!("{final_artist} - {final_title}"));
        // Keep TrackClock synced with SMTC timeline so 4 Hz UI wheel updates tick smoothly between polls.
        {
            let mut g = TRACK_CLOCK.lock().unwrap_or_else(|e| e.into_inner());
            *g = Some(TrackClock {
                key: format!("{final_artist} - {final_title}"),
                elapsed_ms: pos_ms,
                dur_ms,
                playing,
                last_tick: Instant::now(),
            });
        }

        return Some(NowPlaying {
            station: station_name.to_string(),
            title: final_title,
            artist: final_artist,
            pos_ms,
            dur_ms,
            playing,
            skippable: true,
        });
    }

    // Direct WASAPI + 50ms-capped window title fallback (works even if Windows SMTC is wedged!).
    let wasapi = detect_wasapi_spotify_or_browser();
    let pref_exe = wasapi.as_ref().map(|(e, _)| e.as_str());
    if let Some(w) = find_spotify_or_web_window(pref_exe) {
        note_backend(
            &w.exe,
            if w.exe == "spotify.exe" { "Spotify Desktop Direct" } else { "Spotify Web Player Direct" },
        );
        let (title, artist, title_playing) = parse_window_track_info(&w.exe, &w.title);
        let playing = if w.exe == "spotify.exe" {
            title_playing
        } else {
            wasapi.as_ref().map(|(_, a)| *a).unwrap_or(title_playing)
        };
        let (pos_ms, dur_ms) = update_direct_track_clock(&artist, &title, playing);
        return Some(NowPlaying {
            station: station_name.to_string(),
            title,
            artist,
            pos_ms,
            dur_ms,
            playing,
            skippable: true,
        });
    }
    if let Some((exe, active)) = wasapi {
        note_backend(&exe, "Spotify Audio Session");
        return Some(NowPlaying {
            station: station_name.to_string(),
            title: "Spotify".into(),
            artist: if exe == "spotify.exe" { "Spotify Desktop".into() } else { "Spotify Web Player".into() },
            pos_ms: 0,
            dur_ms: 0,
            playing: active,
            skippable: true,
        });
    }
    None
}

pub fn play() -> bool {
    if let Some(sess) = find_smtc_session()
        && let Some(op) = sess.TryPlayAsync().ok()
        && let Some(ok) = await_op(op, Duration::from_millis(800))
    {
        return ok;
    }
    fallback_send_transport(Some(true), None)
}

pub fn pause() -> bool {
    if let Some(sess) = find_smtc_session()
        && let Some(op) = sess.TryPauseAsync().ok()
        && let Some(ok) = await_op(op, Duration::from_millis(800))
    {
        return ok;
    }
    fallback_send_transport(Some(false), None)
}

pub fn next_track() -> bool {
    if let Some(sess) = find_smtc_session()
        && let Some(op) = sess.TrySkipNextAsync().ok()
        && let Some(ok) = await_op(op, Duration::from_millis(800))
    {
        return ok;
    }
    fallback_send_transport(None, Some(true))
}

pub fn prev_track() -> bool {
    if let Some(sess) = find_smtc_session()
        && let Some(op) = sess.TrySkipPreviousAsync().ok()
        && let Some(ok) = await_op(op, Duration::from_millis(800))
    {
        return ok;
    }
    fallback_send_transport(None, Some(false))
}

// ---------------------------------------------------------------------------------------------------------------
// WASAPI Per-Process Volume Control for `Spotify.exe` or Active Spotify Web Player Browser

fn set_exe_session_volume(target_exe: &str, volume: f32, mute: bool, save_orig: bool) -> bool {
    ensure_mta();
    let vol = volume.clamp(0.0, 1.0);
    // SAFETY: Standard WASAPI session enumeration on the default render endpoint.
    unsafe {
        let Ok(enumerator): Result<IMMDeviceEnumerator, _> = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) else {
            return false;
        };
        let Ok(device) = enumerator.GetDefaultAudioEndpoint(eRender, eConsole) else {
            return false;
        };
        let Ok(mgr): Result<IAudioSessionManager2, _> = device.Activate(CLSCTX_ALL, None) else {
            return false;
        };
        let Ok(list) = mgr.GetSessionEnumerator() else {
            return false;
        };
        let Ok(count) = list.GetCount() else {
            return false;
        };
        let mut touched = false;
        for i in 0..count {
            let Ok(ctrl) = list.GetSession(i) else { continue };
            let Ok(ctrl2): Result<IAudioSessionControl2, _> = ctrl.cast() else { continue };
            let Ok(pid) = ctrl2.GetProcessId() else { continue };
            if process_exe_name(pid).as_deref() != Some(target_exe) {
                continue;
            }
            if let Ok(sav) = ctrl.cast::<ISimpleAudioVolume>() {
                if save_orig
                    && !WE_MODIFIED_VOL.swap(true, Ordering::AcqRel)
                    && let Ok(cur) = sav.GetMasterVolume()
                {
                    *SAVED_ORIG_VOL.lock().unwrap_or_else(|e| e.into_inner()) = Some((target_exe.to_string(), cur));
                }
                let _ = sav.SetMasterVolume(vol, std::ptr::null());
                let _ = sav.SetMute(mute, std::ptr::null());
                touched = true;
            }
        }
        touched
    }
}

/// Sets the Windows audio session volume (0.0..=1.0) and mute state for Spotify (Desktop or Web Player browser).
pub fn set_spotify_session_volume(volume: f32, mute: bool) -> bool {
    let target = ACTIVE_TARGET_EXE
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone()
        .or_else(|| detect_wasapi_spotify_or_browser().map(|(e, _)| e))
        .unwrap_or_else(|| "spotify.exe".to_string());
    if set_exe_session_volume(&target, volume, mute, true) {
        return true;
    }
    if target != "spotify.exe" {
        return set_exe_session_volume("spotify.exe", volume, mute, true);
    }
    false
}

/// Restores Spotify's (or the browser's) volume to whatever it was before our mod touched it.
pub fn restore_spotify_session_volume() {
    if !WE_MODIFIED_VOL.swap(false, Ordering::AcqRel) {
        return;
    }
    // IMPORTANT: Drop the `SAVED_ORIG_VOL` MutexGuard BEFORE calling `set_exe_session_volume`
    // (holding it across an `if let` body would self-deadlock if anything ever re-locked it!).
    let saved = SAVED_ORIG_VOL.lock().unwrap_or_else(|e| e.into_inner()).take();
    if let Some((exe, orig)) = saved {
        let _ = set_exe_session_volume(&exe, orig, false, false);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_desktop_and_web_player_titles() {
        let (t, a, p) = parse_window_track_info("spotify.exe", "Sheff G - Designer");
        assert_eq!((t.as_str(), a.as_str(), p), ("Designer", "Sheff G", true));

        let (t2, a2, p2) = parse_window_track_info("spotify.exe", "Spotify Free");
        assert_eq!((t2.as_str(), a2.as_str(), p2), ("Spotify", "Paused", false));

        let (t3, a3, p3) = parse_window_track_info("chrome.exe", "witchblades \u{2022} Lil Peep - Google Chrome");
        assert_eq!((t3.as_str(), a3.as_str(), p3), ("witchblades", "Lil Peep", true));
    }

    #[test]
    fn restore_volume_never_deadlocks_on_saved_orig_vol() {
        // Regression test: previously `if let Some((exe, orig)) = SAVED_ORIG_VOL.lock()...take()`
        // held the MutexGuard across `set_exe_session_volume()`, which re-locked `SAVED_ORIG_VOL`
        // whenever `WE_MODIFIED_VOL` had been cleared, permanently deadlocking `custom-radio-spotify`.
        *SAVED_ORIG_VOL.lock().unwrap_or_else(|e| e.into_inner()) = Some(("nonexistent_test_exe.exe".into(), 0.8));
        WE_MODIFIED_VOL.store(true, Ordering::Release);
        restore_spotify_session_volume();
        assert!(!WE_MODIFIED_VOL.load(Ordering::Acquire));
        assert!(SAVED_ORIG_VOL.lock().unwrap_or_else(|e| e.into_inner()).is_none());
    }

    #[test]
    fn looks_like_real_cover_accepts_color_and_bw_rejects_placeholders() {
        let count = 128 * 128;

        // 1. Coloured cover -> accepted.
        let mut color = vec![0u8; count * 4];
        for px in color.chunks_exact_mut(4) {
            px.copy_from_slice(&[200, 60, 40, 255]);
        }
        assert!(looks_like_real_cover(&color));

        // 2. Real B&W photographic/gradient cover -> accepted.
        let mut bw_photo = vec![0u8; count * 4];
        for (i, px) in bw_photo.chunks_exact_mut(4).enumerate() {
            let v = ((i * 255) / count) as u8;
            px.copy_from_slice(&[v, v, v, 255]);
        }
        assert!(looks_like_real_cover(&bw_photo));

        // 3. Spotify white mark on transparent background -> rejected.
        let mut white_mark = vec![0u8; count * 4];
        for px in white_mark.chunks_exact_mut(4).take(count / 4) {
            px.copy_from_slice(&[255, 255, 255, 255]);
        }
        assert!(!looks_like_real_cover(&white_mark));

        // 4. Flat 2-tone dark grey square + flat grey glyph placeholder -> rejected.
        let mut two_tone = vec![0u8; count * 4];
        for (i, px) in two_tone.chunks_exact_mut(4).enumerate() {
            if i < count / 5 {
                px.copy_from_slice(&[180, 180, 180, 255]);
            } else {
                px.copy_from_slice(&[40, 40, 40, 255]);
            }
        }
        assert!(!looks_like_real_cover(&two_tone));

        // 5. Empty / fully transparent -> rejected.
        assert!(!looks_like_real_cover(&[]));
        assert!(!looks_like_real_cover(&vec![0u8; count * 4]));
    }
}
