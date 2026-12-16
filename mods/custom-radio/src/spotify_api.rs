//! Premium Spotify Web API client with OAuth 2.0 PKCE (zero client secret needed!).
//!
//! Capabilities:
//! - Loopback OAuth PKCE browser login (`http://127.0.0.1:<port>/callback`) persisted in `spotify-auth.json`.
//! - Automatic silent access-token refresh via `refresh_token`.
//! - Starts specific playlists, albums, or artist contexts (`PUT /v1/me/player/play`) on the player's active
//!   Spotify Connect / Desktop device 窶・turning any Spotify playlist into its own the Xbox title Radio Station!
//! - Reads currently playing track/artist/duration/progress, skips next/prev, pauses, and adjusts volume.
//! - Automatically detects HTTP 403 (`PREMIUM_REQUIRED`) and signals the coordinator to fall back cleanly to
//!   Local Spotify Desktop SMTC mode for non-Premium accounts.

use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use crate::audio::NowPlaying;
use crate::util::{
    Json, base64url_encode, http_request, json_escape, open_url_in_browser, random_bytes, sha256, url_decode,
    url_encode,
};

#[derive(Clone, Debug)]
struct TokenStore {
    access_token: String,
    refresh_token: String,
    expires_at: u64,
    client_id: String,
}

pub struct SpotifyApi {
    token_path: PathBuf,
    tokens: Mutex<Option<TokenStore>>,
    /// Set to true if Spotify returns 403 PREMIUM_REQUIRED so we fall back to Local SMTC automatically.
    pub premium_rejected: AtomicBool,
    auth_in_progress: AtomicBool,
}

fn unix_now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

impl SpotifyApi {
    pub fn new(radio_dir: &Path) -> Self {
        let token_path = radio_dir.join("spotify-auth.json");
        let loaded = load_tokens(&token_path);
        Self {
            token_path,
            tokens: Mutex::new(loaded),
            premium_rejected: AtomicBool::new(false),
            auth_in_progress: AtomicBool::new(false),
        }
    }

    pub fn is_linked(&self) -> bool {
        self.tokens
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
            .is_some_and(|t| !t.refresh_token.is_empty() || !t.access_token.is_empty())
    }

    pub fn is_available(&self) -> bool {
        self.is_linked() && !self.premium_rejected.load(Ordering::Relaxed)
    }

    /// Launches the OAuth 2.0 PKCE login flow on a background thread (opens browser + waits on loopback callback).
    pub fn start_pkce_login(self: &std::sync::Arc<Self>, client_id: String, port: u16) -> Result<(), String> {
        let cid = client_id.trim().to_string();
        if cid.is_empty() {
            return Err("spotify_client_id is empty in custom-radios\\stations.ini".into());
        }
        if self.auth_in_progress.swap(true, Ordering::AcqRel) {
            return Err("Spotify login already in progress".into());
        }
        let me = std::sync::Arc::clone(self);
        let _ = std::thread::Builder::new().name("custom-radio-spotify-oauth".into()).spawn(move || {
            let res = me.run_pkce_flow(&cid, port);
            me.auth_in_progress.store(false, Ordering::Release);
            match res {
                Ok(()) => tracing::info!("custom-radio spotify: Web API account linked successfully!"),
                Err(e) => tracing::warn!("custom-radio spotify: OAuth PKCE failed: {e}"),
            }
        });
        Ok(())
    }

    fn run_pkce_flow(&self, client_id: &str, port: u16) -> Result<(), String> {
        let redirect_uri = format!("http://127.0.0.1:{port}/callback");
        let verifier = base64url_encode(&random_bytes(48));
        let challenge = base64url_encode(&sha256(verifier.as_bytes()));
        let state = base64url_encode(&random_bytes(16));

        let listener =
            TcpListener::bind(("127.0.0.1", port)).map_err(|e| format!("bind 127.0.0.1:{port} failed: {e}"))?;
        let _ = listener.set_nonblocking(true);

        let scope = "user-read-playback-state user-modify-playback-state user-read-currently-playing";
        let auth_url = format!(
            "https://accounts.spotify.com/authorize?response_type=code&client_id={}&scope={}&redirect_uri={}&code_challenge_method=S256&code_challenge={}&state={}",
            url_encode(client_id),
            url_encode(scope),
            url_encode(&redirect_uri),
            url_encode(&challenge),
            url_encode(&state),
        );
        open_url_in_browser(&auth_url);

        // Wait up to 3 minutes for the browser redirect.
        let deadline = std::time::Instant::now() + Duration::from_secs(180);
        let mut code_got: Option<String> = None;
        while std::time::Instant::now() < deadline {
            match listener.accept() {
                Ok((mut stream, _)) => {
                    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
                    let mut buf = [0u8; 4096];
                    let n = stream.read(&mut buf).unwrap_or(0);
                    let req_text = String::from_utf8_lossy(&buf[..n]);
                    let first_line = req_text.lines().next().unwrap_or("");
                    let path = first_line.split_whitespace().nth(1).unwrap_or("");
                    if let Some(query) = path.split_once('?').map(|(_, q)| q) {
                        let mut rx_code = None;
                        let mut rx_state = None;
                        for pair in query.split('&') {
                            if let Some((k, v)) = pair.split_once('=') {
                                if k == "code" {
                                    rx_code = Some(url_decode(v));
                                } else if k == "state" {
                                    rx_state = Some(url_decode(v));
                                }
                            }
                        }
                        if rx_state.as_deref() == Some(&state) && rx_code.is_some() {
                            code_got = rx_code;
                            let html = "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nConnection: close\r\n\r\n<html><body style='font-family:sans-serif;background:#121212;color:#1DB954;text-align:center;padding:60px'><h1>Spotify Linked to Custom Radio!</h1><p style='color:#eee'>You can close this tab and return to the game.</p></body></html>";
                            let _ = stream.write_all(html.as_bytes());
                            break;
                        }
                    }
                    let bad = "HTTP/1.1 400 Bad Request\r\nConnection: close\r\n\r\nAuthorization cancelled or invalid state.";
                    let _ = stream.write_all(bad.as_bytes());
                }
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    std::thread::sleep(Duration::from_millis(150));
                }
                Err(e) => return Err(format!("accept failed: {e}")),
            }
        }

        let code = code_got.ok_or("timed out waiting for Spotify browser authorization")?;
        let form = format!(
            "grant_type=authorization_code&code={}&redirect_uri={}&client_id={}&code_verifier={}",
            url_encode(&code),
            url_encode(&redirect_uri),
            url_encode(client_id),
            url_encode(&verifier),
        );
        let resp = http_request(
            "POST",
            "https://accounts.spotify.com/api/token",
            &[("Content-Type", "application/x-www-form-urlencoded")],
            Some(form.as_bytes()),
            10_000,
        )?;
        if resp.status != 200 {
            return Err(format!("token exchange HTTP {}: {}", resp.status, resp.text()));
        }
        let j = Json::parse(&resp.text()).ok_or("invalid token JSON")?;
        let access = j.get("access_token").and_then(Json::as_str).ok_or("missing access_token")?.to_string();
        let refresh = j.get("refresh_token").and_then(Json::as_str).unwrap_or("").to_string();
        let expires_in = j.get("expires_in").and_then(Json::as_u64).unwrap_or(3600);
        let store = TokenStore {
            access_token: access,
            refresh_token: refresh,
            expires_at: unix_now() + expires_in.saturating_sub(60),
            client_id: client_id.to_string(),
        };
        save_tokens(&self.token_path, &store);
        *self.tokens.lock().unwrap_or_else(|e| e.into_inner()) = Some(store);
        self.premium_rejected.store(false, Ordering::Release);
        Ok(())
    }

    fn valid_access_token(&self) -> Result<String, String> {
        let cur = self.tokens.lock().unwrap_or_else(|e| e.into_inner()).clone().ok_or("Spotify Web API not linked")?;
        if unix_now() < cur.expires_at && !cur.access_token.is_empty() {
            return Ok(cur.access_token);
        }
        if cur.refresh_token.is_empty() || cur.client_id.is_empty() {
            return Err("Spotify token expired and no refresh_token available".into());
        }
        let form = format!(
            "grant_type=refresh_token&refresh_token={}&client_id={}",
            url_encode(&cur.refresh_token),
            url_encode(&cur.client_id),
        );
        let resp = http_request(
            "POST",
            "https://accounts.spotify.com/api/token",
            &[("Content-Type", "application/x-www-form-urlencoded")],
            Some(form.as_bytes()),
            10_000,
        )?;
        if resp.status != 200 {
            return Err(format!("token refresh HTTP {}: {}", resp.status, resp.text()));
        }
        let j = Json::parse(&resp.text()).ok_or("invalid refresh JSON")?;
        let access = j.get("access_token").and_then(Json::as_str).ok_or("missing access_token")?.to_string();
        let refresh = j
            .get("refresh_token")
            .and_then(Json::as_str)
            .map(str::to_string)
            .unwrap_or(cur.refresh_token);
        let expires_in = j.get("expires_in").and_then(Json::as_u64).unwrap_or(3600);
        let updated = TokenStore {
            access_token: access.clone(),
            refresh_token: refresh,
            expires_at: unix_now() + expires_in.saturating_sub(60),
            client_id: cur.client_id,
        };
        save_tokens(&self.token_path, &updated);
        *self.tokens.lock().unwrap_or_else(|e| e.into_inner()) = Some(updated);
        Ok(access)
    }

    fn api_call(&self, method: &str, endpoint: &str, json_body: Option<&str>) -> Result<(u32, String), String> {
        let token = self.valid_access_token()?;
        let url = format!("https://api.spotify.com/v1{endpoint}");
        let auth = format!("Bearer {token}");
        let mut headers = vec![("Authorization", auth.as_str())];
        if json_body.is_some() {
            headers.push(("Content-Type", "application/json"));
        }
        let resp = http_request(method, &url, &headers, json_body.map(str::as_bytes), 8_000)?;
        let txt = resp.text();
        if resp.status == 403 && txt.contains("PREMIUM_REQUIRED") {
            self.premium_rejected.store(true, Ordering::Release);
            tracing::warn!("custom-radio spotify: account is non-Premium (403 PREMIUM_REQUIRED); switching to Local SMTC mode");
            return Err("PREMIUM_REQUIRED".into());
        }
        Ok((resp.status, txt))
    }

    fn pick_device_id(&self) -> Option<String> {
        let (status, txt) = self.api_call("GET", "/me/player/devices", None).ok()?;
        if status != 200 {
            return None;
        }
        let j = Json::parse(&txt)?;
        let arr = j.get("devices")?.as_arr()?;
        // Prefer currently active device, else any Computer device, else first available.
        let mut fallback_pc = None;
        let mut fallback_any = None;
        for d in arr {
            let Some(id) = d.get("id").and_then(Json::as_str) else { continue };
            if d.get("is_active").and_then(Json::as_bool) == Some(true) {
                return Some(id.to_string());
            }
            if d.get("type").and_then(Json::as_str).is_some_and(|t| t.eq_ignore_ascii_case("Computer"))
                && fallback_pc.is_none()
            {
                fallback_pc = Some(id.to_string());
            }
            if fallback_any.is_none() {
                fallback_any = Some(id.to_string());
            }
        }
        fallback_pc.or(fallback_any)
    }

    /// Starts playing a Spotify playlist/album/artist context URI (or resumes if `uri` is None).
    pub fn play_context(&self, uri: Option<&str>) -> Result<(), String> {
        let body = uri.map(|u| {
            if u.starts_with("spotify:track:") {
                format!("{{\"uris\":[{}]}}", json_escape(u))
            } else {
                format!("{{\"context_uri\":{}}}", json_escape(u))
            }
        });
        let (status, txt) = self.api_call("PUT", "/me/player/play", body.as_deref())?;
        if status == 404 {
            // No active device yet: pick a device explicitly and retry.
            if let Some(dev) = self.pick_device_id() {
                let ep = format!("/me/player/play?device_id={}", url_encode(&dev));
                let (st2, txt2) = self.api_call("PUT", &ep, body.as_deref())?;
                if (200..300).contains(&st2) {
                    return Ok(());
                }
                return Err(format!("play(device) HTTP {st2}: {txt2}"));
            }
        }
        if (200..300).contains(&status) {
            Ok(())
        } else {
            Err(format!("play HTTP {status}: {txt}"))
        }
    }

    pub fn pause(&self) -> Result<(), String> {
        let (status, _) = self.api_call("PUT", "/me/player/pause", None)?;
        if (200..300).contains(&status) || status == 403 || status == 404 {
            Ok(())
        } else {
            Err(format!("pause HTTP {status}"))
        }
    }

    pub fn next_track(&self) -> Result<(), String> {
        let (status, _) = self.api_call("POST", "/me/player/next", None)?;
        if (200..300).contains(&status) { Ok(()) } else { Err(format!("next HTTP {status}")) }
    }

    pub fn prev_track(&self) -> Result<(), String> {
        let (status, _) = self.api_call("POST", "/me/player/previous", None)?;
        if (200..300).contains(&status) { Ok(()) } else { Err(format!("prev HTTP {status}")) }
    }

    pub fn set_volume(&self, pct: u8) -> Result<(), String> {
        let ep = format!("/me/player/volume?volume_percent={}", pct.min(100));
        let (status, _) = self.api_call("PUT", &ep, None)?;
        if (200..300).contains(&status) { Ok(()) } else { Err(format!("volume HTTP {status}")) }
    }

    pub fn query_now_playing(&self, station_name: &str) -> Option<NowPlaying> {
        let (status, txt) = self.api_call("GET", "/me/player/currently-playing", None).ok()?;
        if status != 200 || txt.trim().is_empty() {
            return None;
        }
        let j = Json::parse(&txt)?;
        let playing = j.get("is_playing").and_then(Json::as_bool).unwrap_or(false);
        let pos_ms = j.get("progress_ms").and_then(Json::as_u64).unwrap_or(0);
        let item = j.get("item")?;
        let title = item.get("name").and_then(Json::as_str).unwrap_or("Spotify").to_string();
        let dur_ms = item.get("duration_ms").and_then(Json::as_u64).unwrap_or(0);
        let artist = item
            .get("artists")
            .and_then(Json::as_arr)
            .map(|arr| {
                arr.iter()
                    .filter_map(|a| a.get("name").and_then(Json::as_str))
                    .collect::<Vec<_>>()
                    .join(", ")
            })
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "Spotify".to_string());

        Some(NowPlaying {
            station: station_name.to_string(),
            title,
            artist,
            pos_ms,
            dur_ms,
            playing,
            skippable: true,
        })
    }
}

fn load_tokens(path: &Path) -> Option<TokenStore> {
    let txt = std::fs::read_to_string(path).ok()?;
    let j = Json::parse(&txt)?;
    Some(TokenStore {
        access_token: j.get("access_token").and_then(Json::as_str)?.to_string(),
        refresh_token: j.get("refresh_token").and_then(Json::as_str).unwrap_or("").to_string(),
        expires_at: j.get("expires_at").and_then(Json::as_u64).unwrap_or(0),
        client_id: j.get("client_id").and_then(Json::as_str).unwrap_or("").to_string(),
    })
}

fn save_tokens(path: &Path, t: &TokenStore) {
    let body = format!(
        "{{\n  \"access_token\": {},\n  \"refresh_token\": {},\n  \"expires_at\": {},\n  \"client_id\": {}\n}}\n",
        json_escape(&t.access_token),
        json_escape(&t.refresh_token),
        t.expires_at,
        json_escape(&t.client_id),
    );
    let _ = std::fs::write(path, body);
}
