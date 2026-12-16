//! Configuration and station discovery for Custom Radio & Spotify.
//!
//! Layout inside `<larp_root>\custom-radios\`:
//! - Any subfolder `<Station Name>\` containing audio files (`.mp3`, `.wav`, `.flac`, `.m4a`, `.aac`, `.ogg`,
//!   `.wma`, `.opus`) is automatically added as a local Custom Radio station!
//! - `stations.ini` configures settings, Spotify (Local Desktop + optional Premium Web API playlists),
//!   Internet Radio stream URLs (Icecast/Shoutcast), YouTube/yt-dlp playlists, and custom local folders.

use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SpotifyMode {
    /// Use Web API when linked + Premium, automatically falling back to Local Spotify Desktop (SMTC).
    Auto = 0,
    /// Always use Local Spotify Desktop app (Windows SMTC + WASAPI session control; works with Free & Premium).
    Local = 1,
    /// Always use Spotify Web API (requires Premium + linked account).
    WebApi = 2,
}

impl SpotifyMode {
    pub fn from_index(idx: usize) -> Self {
        match idx {
            1 => Self::Local,
            2 => Self::WebApi,
            _ => Self::Auto,
        }
    }

    pub fn from_str(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            "local" | "smtc" | "free" => Self::Local,
            "webapi" | "api" | "premium" => Self::WebApi,
            _ => Self::Auto,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Local => "local",
            Self::WebApi => "webapi",
        }
    }
}

#[derive(Clone, Debug)]
pub enum StationKind {
    /// Local folder of audio files (MP3/WAV/FLAC/M4A/AAC/OGG/WMA/OPUS).
    Folder { path: PathBuf, shuffle: bool },
    /// Icecast / Shoutcast / HTTP audio stream URL (with ICY metadata).
    Stream { url: String },
    /// YouTube video or playlist URL resolved via `yt-dlp`.
    YouTube { url: String, shuffle: bool },
    /// Local Spotify Desktop App (zero-setup, Free or Premium via Windows SMTC + WASAPI).
    SpotifyLocal,
    /// Specific Spotify playlist / album / artist URI (Premium Web API; falls back to Local SMTC on Free).
    SpotifyPlaylist { uri: String },
}

#[derive(Clone, Debug)]
pub struct Station {
    pub id: String,
    pub name: String,
    pub kind: StationKind,
    /// Optional Radio Wheel icon: image URL or file path (`icon = ...`; folders also pick up `icon.png` etc.).
    pub icon: Option<String>,
}

#[derive(Clone, Debug)]
pub struct RadioConfig {
    pub root_dir: PathBuf,
    pub volume_pct: u8,
    pub play_on_foot: bool,
    pub duck_in_cutscenes: bool,
    pub pause_in_menu: bool,
    /// Native help texts: the new track's title / artist and the volume after RB + R3, on foot and in a vehicle.
    pub notify_track_foot: bool,
    pub notify_track_vehicle: bool,
    pub notify_volume_foot: bool,
    pub notify_volume_vehicle: bool,
    pub shuffle: bool,
    pub radio_clock: bool,
    pub spotify_mode: SpotifyMode,
    pub spotify_client_id: String,
    pub spotify_redirect_port: u16,
    pub ytdlp_path: String,
    pub ffmpeg_path: String,
    pub stations: Vec<Station>,
}

impl Default for RadioConfig {
    fn default() -> Self {
        Self {
            root_dir: default_radio_dir(),
            volume_pct: 70,
            play_on_foot: false,
            duck_in_cutscenes: true,
            pause_in_menu: true,
            notify_track_foot: true,
            notify_track_vehicle: true,
            notify_volume_foot: true,
            notify_volume_vehicle: true,
            shuffle: true,
            radio_clock: true,
            spotify_mode: SpotifyMode::Auto,
            spotify_client_id: String::new(),
            spotify_redirect_port: 8888,
            ytdlp_path: String::new(),
            ffmpeg_path: String::new(),
            stations: vec![Station {
                id: "spotify".into(),
                name: "Spotify".into(),
                kind: StationKind::SpotifyLocal,
                icon: None,
            }],
        }
    }
}

pub fn larp_root_dir() -> PathBuf {
    if let Some(p) = std::env::var_os("BBC_CUSTOM_RADIO_DIR").filter(|v| !v.is_empty()) {
        return PathBuf::from(p).parent().map(Path::to_path_buf).unwrap_or_else(|| PathBuf::from("."));
    }
    std::env::current_exe()
        .ok()
        .and_then(|e| e.parent().map(Path::to_path_buf))
        .map(|d| {
            if d.file_name().is_some_and(|n| n.eq_ignore_ascii_case("bin")) {
                d.parent().map(Path::to_path_buf).unwrap_or(d)
            } else {
                d
            }
        })
        .unwrap_or_else(|| PathBuf::from("."))
}

pub fn default_radio_dir() -> PathBuf {
    if let Some(p) = std::env::var_os("BBC_CUSTOM_RADIO_DIR").filter(|v| !v.is_empty()) {
        return PathBuf::from(p);
    }
    larp_root_dir().join("custom-radios")
}

/// `icon.png` / `.jpg` / `.jpeg` / `.webp` / `.gif` / `.bmp` inside a music folder becomes its Radio Wheel icon.
pub fn find_folder_icon(dir: &Path) -> Option<String> {
    ["png", "jpg", "jpeg", "webp", "gif", "bmp"]
        .iter()
        .map(|ext| dir.join(format!("icon.{ext}")))
        .find(|p| p.is_file())
        .map(|p| p.to_string_lossy().into_owned())
}

pub fn is_audio_file(path: &Path) -> bool {
    let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
        return false;
    };
    matches!(
        ext.to_ascii_lowercase().as_str(),
        "mp3" | "wav" | "flac" | "m4a" | "aac" | "ogg" | "wma" | "opus"
    )
}

/// Normalizes a Spotify URL (`https://open.spotify.com/playlist/37i9...`) or URI (`spotify:playlist:...`)
/// into a canonical `spotify:<type>:<id>` URI.
pub fn normalize_spotify_uri(input: &str) -> String {
    let s = input.trim();
    if s.starts_with("spotify:") {
        return s.to_string();
    }
    if let Some(idx) = s.find("open.spotify.com/") {
        let rest = &s[idx + "open.spotify.com/".len()..];
        let rest = rest.split('?').next().unwrap_or(rest);
        let parts: Vec<&str> = rest.split('/').filter(|p| !p.is_empty()).collect();
        // Skip optional intl-xx prefix or user/<name>
        for i in 0..parts.len().saturating_sub(1) {
            if matches!(parts[i], "playlist" | "album" | "artist" | "track" | "show" | "episode") {
                return format!("spotify:{}:{}", parts[i], parts[i + 1]);
            }
        }
    }
    s.to_string()
}

const EMBED_EDITOR_CMD: &[u8] = include_bytes!("../tools/Edit-Radio-Stations.cmd");
const EMBED_GUIDE_TXT: &[u8] = include_bytes!("../tools/HOW-TO-ADD-MUSIC.txt");
const EMBED_EDITOR_PS1: &[u8] = include_bytes!("../tools/radio-editor.ps1");

fn write_if_changed(path: &Path, bytes: &[u8]) {
    if std::fs::read(path).ok().as_deref() == Some(bytes) {
        return;
    }
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let _ = std::fs::write(path, bytes);
}

/// Creates `<larp_root>\custom-radios\`, the noob-friendly `Edit-Radio-Stations.cmd` GUI editor,
/// a sample music folder, and a documented `stations.ini` if missing.
pub fn ensure_starter_files(dir: &Path) {
    let _ = std::fs::create_dir_all(dir);
    let _ = std::fs::create_dir_all(dir.join("My Custom Station"));
    write_if_changed(&dir.join("Edit-Radio-Stations.cmd"), EMBED_EDITOR_CMD);
    write_if_changed(&dir.join("HOW-TO-ADD-MUSIC.txt"), EMBED_GUIDE_TXT);
    write_if_changed(&dir.join("tools").join("radio-editor.ps1"), EMBED_EDITOR_PS1);
    let ini = dir.join("stations.ini");
    if !ini.exists() {
        let starter = r#"; ============================================================================
; Custom Radio & Free Spotify Mod - stations.ini
; ============================================================================
; EASIEST WAY TO EDIT: Double-click "Edit-Radio-Stations.cmd" in this folder!
;
; QUICK START:
;   1. SPOTIFY FREE (WEB PLAYER OR DESKTOP APP - ZERO ACCOUNT SETUP):
;      - Open https://open.spotify.com in Chrome, Edge, Brave, or Firefox
;        (or open the free Spotify Desktop app) and sign in to your free account.
;      - Start playing any playlist or song, then pause it (or leave it playing).
;      - in the game, get in a car and tune to the green "Spotify" icon on the
;        Radio Wheel! Volume, song name, auto-pause, and phone-call ducking work
;        automatically.
;   2. YOUTUBE PLAYLISTS:
;      - Use Edit-Radio-Stations.cmd -> "+ Add YouTube Playlist" (or add a
;        [station.<name>] block below with type = youtube and url = <playlist>).
;   3. LOCAL MUSIC FOLDERS:
;      - Drop MP3/WAV/FLAC/M4A/OGG/AAC files into any subfolder inside
;        custom-radios\ (for example: custom-radios\My Custom Station\).
;        Each subfolder automatically becomes its own Radio Station!
;   4. LIVE RELOAD:
;      - After editing, open Pause Menu -> Mod Settings -> Custom Radio ->
;        Reload Stations (no need to restart the game!).
; ============================================================================

[settings]
volume = 70
play_on_foot = 0
duck_in_cutscenes = 1
pause_in_menu = 1
notify_track_foot = 1
notify_track_vehicle = 1
notify_volume_foot = 1
notify_volume_vehicle = 1
shuffle = 1
radio_clock = 1
ytdlp_path =
ffmpeg_path =

; Built-in Spotify station (works with Free Spotify Web Player & Desktop App!)
[station.spotify]
name = Spotify
type = spotify

; --- Example YouTube Playlist (uncomment or use Edit-Radio-Stations.cmd) ----
; [station.yt_mix]
; name = My YouTube Mix
; type = youtube
; url = https://www.youtube.com/playlist?list=YOUR_PLAYLIST_ID
; shuffle = 1
; icon = https://example.com/my-logo.png

; --- Example Internet Radio Stream (uncomment to enable) --------------------
; [station.lofi]
; name = Vice Lo-Fi FM
; type = stream
; url = https://streams.ilovemusic.de/iloveradio17.mp3
; icon = icons\lofi.png

; --- Station icons (optional, any station) -----------------------------------
; icon = <image URL or file path>  (PNG / JPG / WEBP / GIF / BMP / ICO)
;   - URL:            icon = https://example.com/logo.png  (cached in cache\icons\)
;   - Relative path:  icon = icons\my-station.png         (inside custom-radios\)
;   - Windows path:   icon = C:\Pictures\logo.png
;   - Linux / Proton: icon = /home/me/Pictures/logo.png
; Music folders also use an icon.png / icon.jpg placed inside the folder.
"#;
        let _ = std::fs::write(&ini, starter);
    }
}

pub fn load_config(dir: &Path) -> RadioConfig {
    ensure_starter_files(dir);
    let mut cfg = RadioConfig { root_dir: dir.to_path_buf(), stations: Vec::new(), ..RadioConfig::default() };

    let ini_path = dir.join("stations.ini");
    let text = std::fs::read_to_string(&ini_path).unwrap_or_default();

    struct RawStation {
        id: String,
        name: String,
        kind: String,
        url: String,
        path: String,
        uri: String,
        icon: String,
        shuffle: Option<bool>,
    }

    let mut section = String::new();
    let mut raw_stations: Vec<RawStation> = Vec::new();

    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with(';') || line.starts_with('#') {
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') {
            section = line[1..line.len() - 1].trim().to_string();
            if let Some(id) = section.strip_prefix("station.") {
                raw_stations.push(RawStation {
                    id: id.trim().to_string(),
                    name: id.trim().to_string(),
                    kind: String::new(),
                    url: String::new(),
                    path: String::new(),
                    uri: String::new(),
                    icon: String::new(),
                    shuffle: None,
                });
            }
            continue;
        }
        let Some((k, v)) = line.split_once('=') else { continue };
        let k = k.trim().to_ascii_lowercase();
        let v = v.trim();
        let parse_bool = |s: &str| s == "1" || s.eq_ignore_ascii_case("true") || s.eq_ignore_ascii_case("on") || s.eq_ignore_ascii_case("yes");

        if section.eq_ignore_ascii_case("settings") {
            match k.as_str() {
                "volume" => {
                    if let Ok(n) = v.parse::<u8>() {
                        cfg.volume_pct = n.clamp(5, 100);
                    }
                }
                "play_on_foot" => cfg.play_on_foot = parse_bool(v),
                "duck_in_cutscenes" => cfg.duck_in_cutscenes = parse_bool(v),
                "pause_in_menu" => cfg.pause_in_menu = parse_bool(v),
                "notify_track_foot" => cfg.notify_track_foot = parse_bool(v),
                "notify_track_vehicle" => cfg.notify_track_vehicle = parse_bool(v),
                "notify_volume_foot" => cfg.notify_volume_foot = parse_bool(v),
                "notify_volume_vehicle" => cfg.notify_volume_vehicle = parse_bool(v),
                "shuffle" => cfg.shuffle = parse_bool(v),
                "radio_clock" => cfg.radio_clock = parse_bool(v),
                "spotify_mode" => cfg.spotify_mode = SpotifyMode::from_str(v),
                "spotify_client_id" => cfg.spotify_client_id = v.to_string(),
                "spotify_redirect_port" => {
                    if let Ok(p) = v.parse::<u16>()
                        && p >= 1024
                    {
                        cfg.spotify_redirect_port = p;
                    }
                }
                "ytdlp_path" => cfg.ytdlp_path = v.to_string(),
                "ffmpeg_path" => cfg.ffmpeg_path = v.to_string(),
                _ => {}
            }
        } else if section.starts_with("station.")
            && let Some(st) = raw_stations.last_mut()
        {
            match k.as_str() {
                "name" => st.name = v.to_string(),
                "type" => st.kind = v.to_ascii_lowercase(),
                "url" => st.url = v.to_string(),
                "path" | "folder" => st.path = v.to_string(),
                "uri" | "playlist" => st.uri = v.to_string(),
                "shuffle" => st.shuffle = Some(parse_bool(v)),
                "icon" | "logo" => st.icon = v.to_string(),
                _ => {}
            }
        }
    }

    let mut configured_folders: Vec<PathBuf> = Vec::new();
    // Only a blank / missing stations.ini gets the zero-setup Spotify station; once the file has any section,
    // removing `[station.spotify]` removes Spotify from the wheel.
    let mut has_local_spotify = !section.is_empty();

    for r in raw_stations {
        let name = if r.name.is_empty() { r.id.clone() } else { r.name };
        let shuf = r.shuffle.unwrap_or(cfg.shuffle);
        let icon = Some(r.icon).filter(|i| !i.is_empty());
        match r.kind.as_str() {
            "folder" | "local" => {
                let p = if r.path.is_empty() { dir.join(&name) } else { PathBuf::from(&r.path) };
                let p = if p.is_relative() { dir.join(p) } else { p };
                configured_folders.push(p.clone());
                let icon = icon.or_else(|| find_folder_icon(&p));
                cfg.stations.push(Station { id: r.id, name, kind: StationKind::Folder { path: p, shuffle: shuf }, icon });
            }
            "stream" | "radio" | "icecast" | "shoutcast" | "url" => {
                if !r.url.is_empty() {
                    cfg.stations.push(Station { id: r.id, name, kind: StationKind::Stream { url: r.url }, icon });
                }
            }
            "youtube" | "yt" | "ytdlp" => {
                if !r.url.is_empty() {
                    cfg.stations.push(Station {
                        id: r.id,
                        name,
                        kind: StationKind::YouTube { url: r.url, shuffle: shuf },
                        icon,
                    });
                }
            }
            "spotify" => {
                if !r.uri.is_empty() {
                    cfg.stations.push(Station {
                        id: r.id,
                        name,
                        kind: StationKind::SpotifyPlaylist { uri: normalize_spotify_uri(&r.uri) },
                        icon,
                    });
                } else {
                    has_local_spotify = true;
                    cfg.stations.push(Station { id: r.id, name, kind: StationKind::SpotifyLocal, icon });
                }
            }
            _ => {}
        }
    }

    if !has_local_spotify {
        cfg.stations.insert(
            0,
            Station { id: "spotify".into(), name: "Spotify".into(), kind: StationKind::SpotifyLocal, icon: None },
        );
    }

    // Auto-discover any subfolder in `custom-radios\` containing at least one audio file (skipping `tools`).
    if let Ok(entries) = std::fs::read_dir(dir) {
        let mut dirs: Vec<PathBuf> = entries
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.is_dir())
            .filter(|p| !p.file_name().is_some_and(|n| n.eq_ignore_ascii_case("tools") || n.eq_ignore_ascii_case("cache")))
            .collect();
        dirs.sort();
        for sub in dirs {
            if configured_folders.iter().any(|c| c == &sub) {
                continue;
            }
            let has_audio = collect_audio_files(&sub).is_empty() == false;
            if has_audio {
                let name = sub.file_name().and_then(|n| n.to_str()).unwrap_or("Custom Radio").to_string();
                let id = format!("auto_{}", name.to_ascii_lowercase().replace(' ', "_"));
                cfg.stations.push(Station {
                    id,
                    name,
                    icon: find_folder_icon(&sub),
                    kind: StationKind::Folder { path: sub, shuffle: cfg.shuffle },
                });
            }
        }
    }

    cfg
}

/// Recursively collects audio files inside `dir` (up to 3 levels deep), sorted deterministically.
pub fn collect_audio_files(dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    collect_rec(dir, 3, &mut out);
    out.sort();
    out
}

fn collect_rec(dir: &Path, depth: usize, out: &mut Vec<PathBuf>) {
    if depth == 0 {
        return;
    }
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for ent in entries.flatten() {
        let p = ent.path();
        if p.is_file() && is_audio_file(&p) {
            out.push(p);
        } else if p.is_dir() {
            collect_rec(&p, depth - 1, out);
        }
    }
}

/// Extracts `(artist, title)` nicely from a filename like `"The Weeknd - Blinding Lights.mp3"`.
pub fn parse_track_filename(path: &Path) -> (String, String) {
    let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("Unknown Track").trim();
    // Strip leading track numbers like "01 - " or "01. "
    let cleaned = stem
        .trim_start_matches(|c: char| c.is_ascii_digit())
        .trim_start_matches(['.', ' ', '-', '_']);
    let base = if cleaned.is_empty() { stem } else { cleaned };
    // Download-site names: "Artist_-_Title_(site.tld)" -> "Artist - Title".
    let mut base = base.replace('_', " ");
    while let Some(open) = base.rfind('(')
        && base.trim_end().ends_with(')')
        && base[open..].contains('.')
        && !base[open..].contains(' ')
    {
        base.truncate(open);
        base = base.trim_end().to_string();
    }
    let base = base.split_whitespace().collect::<Vec<_>>().join(" ");
    let base = base.as_str();
    if let Some((artist, title)) = base.split_once(" - ") {
        (artist.trim().to_string(), title.trim().to_string())
    } else {
        ("Custom Radio".to_string(), base.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spotify_station_is_only_added_to_a_blank_ini() {
        let dir = std::env::temp_dir().join("bbc_custom_radio_spotify_opt_out");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let has_spotify = |cfg: &RadioConfig| cfg.stations.iter().any(|s| matches!(s.kind, StationKind::SpotifyLocal));

        std::fs::write(dir.join("stations.ini"), "[settings]\nvolume = 50\n\n[station.fm]\ntype = stream\nurl = https://example.com/a.mp3\n").unwrap();
        let cfg = load_config(&dir);
        assert!(!has_spotify(&cfg), "removed [station.spotify] must stay removed");
        assert_eq!(cfg.stations.len(), 1);

        std::fs::write(dir.join("stations.ini"), "").unwrap();
        assert!(has_spotify(&load_config(&dir)), "blank stations.ini keeps the zero-setup Spotify station");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn normalize_spotify_urls() {
        assert_eq!(
            normalize_spotify_uri("https://open.spotify.com/playlist/37i9dQZF1DXdLEN7aqioXM?si=abc123"),
            "spotify:playlist:37i9dQZF1DXdLEN7aqioXM"
        );
        assert_eq!(
            normalize_spotify_uri("spotify:album:4yP0hdKOZPNshxUOjY0cZj"),
            "spotify:album:4yP0hdKOZPNshxUOjY0cZj"
        );
    }

    #[test]
    fn filename_parsing() {
        let (a, t) = parse_track_filename(Path::new("03 - Kavinsky - Nightcall.mp3"));
        assert_eq!(a, "Kavinsky");
        assert_eq!(t, "Nightcall");
        let (a2, t2) = parse_track_filename(Path::new("Sunset Drive.flac"));
        assert_eq!(a2, "Custom Radio");
        assert_eq!(t2, "Sunset Drive");
        let (a3, t3) = parse_track_filename(Path::new("Electric_Callboy_-_Tanzneid_(mp3.pm).aac"));
        assert_eq!(a3, "Electric Callboy");
        assert_eq!(t3, "Tanzneid");
        let (a4, t4) = parse_track_filename(Path::new("Rihanna_ft_Daid_Guetta_-_Who_s_That_Chick_Afrojack_Dub_Remix_(mp3.pm).aac"));
        assert_eq!(a4, "Rihanna ft Daid Guetta");
        assert_eq!(t4, "Who s That Chick Afrojack Dub Remix");
    }
}
