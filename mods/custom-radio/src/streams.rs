//! Internet Radio streamer (Icecast / Shoutcast / HTTP MP3 / AAC / OGG) with live ICY metadata extraction!
//!
//! Opens the stream via WinHTTP with `Icy-MetaData: 1`, parses `icy-metaint` and `icy-name` headers, strips
//! out-of-band ICY metadata blocks (`StreamTitle='Artist - Title';`) to update the game's Radio Wheel live, and
//! feeds the clean audio byte stream into `ffmpeg.exe` -> WASAPI, or — if `ffmpeg.exe` is not installed — into the
//! built-in `symphonia` decoder (MP3 / AAC / OGG Vorbis; works under Wine/Proton), with Media Foundation as last resort.

use std::io::{Read, Write};
use std::os::windows::process::CommandExt;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;

use symphonia::core::io::{MediaSource, ReadOnlySource};

use windows::Win32::Networking::WinHttp::{
    WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, WINHTTP_ADDREQ_FLAG_ADD, WINHTTP_FLAG_SECURE,
    WINHTTP_QUERY_CUSTOM, WinHttpAddRequestHeaders, WinHttpCloseHandle, WinHttpConnect,
    WinHttpOpen, WinHttpOpenRequest, WinHttpQueryDataAvailable, WinHttpQueryHeaders,
    WinHttpReadData, WinHttpReceiveResponse, WinHttpSendRequest, WinHttpSetTimeouts,
};
use windows::core::PCWSTR;

use crate::audio::{NowPlaying, PcmRing, decode_with_media_foundation};
use crate::decoder::{AdtsNormalizer, DecodeError, byte_pipe, decode_with_symphonia, is_adts_mime};
use crate::util::{parse_url, to_wide};
use crate::wheel;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
/// Max pending 8 KiB network chunks buffered ahead of the built-in stream decoder.
const STREAM_PIPE_CHUNKS: usize = 64;

/// Parses `StreamTitle='Artist - Song Title';StreamUrl='...';` from an ICY metadata block.
pub fn parse_icy_stream_title(meta_bytes: &[u8]) -> Option<(String, String)> {
    let text = String::from_utf8_lossy(meta_bytes);
    let key = "StreamTitle='";
    let start = text.find(key)? + key.len();
    let rest = &text[start..];
    let end = rest.find("';").or_else(|| rest.find('\''))?;
    let title_full = rest[..end].trim();
    if title_full.is_empty() {
        return None;
    }
    if let Some((artist, song)) = title_full.split_once(" - ") {
        Some((artist.trim().to_string(), song.trim().to_string()))
    } else {
        Some(("Live Radio".to_string(), title_full.to_string()))
    }
}

fn query_custom_header(req: *mut std::ffi::c_void, name: &str) -> Option<String> {
    let wname = to_wide(name);
    let mut buf = [0u16; 256];
    let mut len = (buf.len() * 2) as u32;
    // SAFETY: WinHTTP query into stack buffer.
    let ok = unsafe {
        WinHttpQueryHeaders(
            req,
            WINHTTP_QUERY_CUSTOM,
            PCWSTR(wname.as_ptr()),
            Some(buf.as_mut_ptr() as *mut std::ffi::c_void),
            &mut len,
            std::ptr::null_mut(),
        )
    };
    if ok.is_ok() && len > 0 {
        let chars = (len as usize / 2).min(buf.len());
        Some(String::from_utf16_lossy(&buf[..chars]).trim_end_matches('\0').trim().to_string())
    } else {
        None
    }
}

/// Streams an Icecast/Shoutcast/HTTP radio URL into `ring`, updating `now_playing` whenever ICY `StreamTitle` changes.
pub fn stream_internet_radio(
    station_name: &str,
    url: &str,
    ffmpeg: Option<&Path>,
    ring: &Arc<PcmRing>,
    my_gen: u32,
    stop: &Arc<AtomicBool>,
    now_playing: &Arc<Mutex<NowPlaying>>,
) -> Result<(), String> {
    {
        let mut np = now_playing.lock().unwrap_or_else(|e| e.into_inner());
        np.station = station_name.to_string();
        np.title = "Connecting to stream...".to_string();
        np.artist = station_name.to_string();
        np.pos_ms = 0;
        np.dur_ms = 0;
        np.playing = true;
        np.skippable = false;
        wheel::update_dynamic_labels(&np);
    }

    let parsed = parse_url(url).ok_or_else(|| format!("invalid stream URL: {url}"))?;
    let ua = to_wide("the Xbox title-CustomRadio/1.0");
    let host = to_wide(&parsed.host);
    let verb = to_wide("GET");
    let path = to_wide(&parsed.path);

    // SAFETY: All WinHTTP handles closed on exit.
    unsafe {
        let session = WinHttpOpen(
            PCWSTR(ua.as_ptr()),
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
            PCWSTR::null(),
            PCWSTR::null(),
            0,
        );
        if session.is_null() {
            return Err("WinHttpOpen failed".into());
        }
        let _ = WinHttpSetTimeouts(session, 10_000, 10_000, 10_000, 15_000);

        let connect = WinHttpConnect(session, PCWSTR(host.as_ptr()), parsed.port, 0);
        if connect.is_null() {
            let _ = WinHttpCloseHandle(session);
            return Err("WinHttpConnect failed".into());
        }
        let flags = if parsed.https { WINHTTP_FLAG_SECURE } else { Default::default() };
        let req = WinHttpOpenRequest(
            connect,
            PCWSTR(verb.as_ptr()),
            PCWSTR(path.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            std::ptr::null(),
            flags,
        );
        if req.is_null() {
            let _ = WinHttpCloseHandle(connect);
            let _ = WinHttpCloseHandle(session);
            return Err("WinHttpOpenRequest failed".into());
        }

        let icy_hdr = to_wide("Icy-MetaData: 1\r\n");
        let _ = WinHttpAddRequestHeaders(req, &icy_hdr[..icy_hdr.len() - 1], WINHTTP_ADDREQ_FLAG_ADD);

        if WinHttpSendRequest(req, None, None, 0, 0, 0).is_err()
            || WinHttpReceiveResponse(req, std::ptr::null_mut()).is_err()
        {
            let _ = WinHttpCloseHandle(req);
            let _ = WinHttpCloseHandle(connect);
            let _ = WinHttpCloseHandle(session);
            return Err(format!("stream connect failed: {url}"));
        }

        let metaint: usize = query_custom_header(req, "icy-metaint").and_then(|s| s.parse().ok()).unwrap_or(0);
        let icy_name = query_custom_header(req, "icy-name").unwrap_or_else(|| station_name.to_string());
        {
            let mut np = now_playing.lock().unwrap_or_else(|e| e.into_inner());
            np.title = "Live Broadcast".to_string();
            np.artist = icy_name;
            wheel::update_dynamic_labels(&np);
        }

        let content_type = query_custom_header(req, "Content-Type");
        let decoder = match ffmpeg {
            Some(ff) => StreamDecoder::ffmpeg(ff, ring, my_gen, stop),
            None => Ok(StreamDecoder::native(content_type.as_deref(), ring, my_gen, stop)),
        };
        let mut decoder = match decoder {
            Ok(d) => d,
            Err(e) => {
                let _ = WinHttpCloseHandle(req);
                let _ = WinHttpCloseHandle(connect);
                let _ = WinHttpCloseHandle(session);
                return Err(e);
            }
        };

        // Main loop: read WinHTTP -> strip ICY metadata if `metaint > 0` -> write audio to the decoder.
        let mut chunk = [0u8; 8192];
        let mut audio_left = metaint;
        let mut meta_rem: usize = 0;
        let mut expecting_meta_len = false;
        let mut meta_buf: Vec<u8> = Vec::with_capacity(512);

        while !stop.load(Ordering::Acquire) && ring.generation() == my_gen {
            let mut avail: u32 = 0;
            if WinHttpQueryDataAvailable(req, &mut avail).is_err() || avail == 0 {
                break;
            }
            let want = (avail as usize).min(chunk.len()) as u32;
            let mut got: u32 = 0;
            if WinHttpReadData(req, chunk.as_mut_ptr() as *mut std::ffi::c_void, want, &mut got).is_err() || got == 0 {
                break;
            }
            let data = &chunk[..got as usize];

            if metaint == 0 {
                if decoder.write_all(data).is_err() {
                    break;
                }
                continue;
            }

            let mut idx = 0;
            while idx < data.len() {
                if expecting_meta_len {
                    meta_rem = (data[idx] as usize) * 16;
                    expecting_meta_len = false;
                    meta_buf.clear();
                    idx += 1;
                    if meta_rem == 0 {
                        audio_left = metaint;
                    }
                } else if meta_rem > 0 {
                    let take = (data.len() - idx).min(meta_rem);
                    meta_buf.extend_from_slice(&data[idx..idx + take]);
                    idx += take;
                    meta_rem -= take;
                    if meta_rem == 0 {
                        if let Some((artist, song)) = parse_icy_stream_title(&meta_buf) {
                            let mut np = now_playing.lock().unwrap_or_else(|e| e.into_inner());
                            np.artist = artist;
                            np.title = song;
                            wheel::update_dynamic_labels(&np);
                        }
                        audio_left = metaint;
                    }
                } else {
                    let take = (data.len() - idx).min(audio_left);
                    if decoder.write_all(&data[idx..idx + take]).is_err() {
                        break;
                    }
                    idx += take;
                    audio_left -= take;
                    if audio_left == 0 {
                        expecting_meta_len = true;
                    }
                }
            }
        }

        let native_result = decoder.finish();
        let _ = WinHttpCloseHandle(req);
        let _ = WinHttpCloseHandle(connect);
        let _ = WinHttpCloseHandle(session);

        if stop.load(Ordering::Acquire) || ring.generation() != my_gen {
            // Tuned away: an aborted probe / decode is not a format problem.
            return Ok(());
        }
        match native_result {
            Some(Err(DecodeError::Unsupported(e))) => {
                // e.g. Opus / HE-AAC v2 streams: last resort is Media Foundation (usually unavailable under Wine/Proton).
                tracing::warn!("custom-radio stream: built-in decoder can't play {url} ({e}), trying Media Foundation");
                let dur = AtomicU64::new(0);
                let seek = AtomicU64::new(0);
                decode_with_media_foundation(url, 0, ring, my_gen, stop, &dur, &seek).map(|_| ()).map_err(|mf| {
                    format!("stream format not supported ({e}); Media Foundation: {mf}. Put ffmpeg.exe in custom-radios\\tools\\")
                })
            }
            Some(Err(DecodeError::Failed(e))) => Err(format!("stream decode: {e}")),
            _ => Ok(()),
        }
    }
}

/// Destination for the raw (ICY-stripped) stream bytes: an `ffmpeg.exe` child or the built-in decoder thread.
struct StreamDecoder {
    writer: Option<Box<dyn Write + Send>>,
    child: Option<Child>,
    pump: Option<JoinHandle<()>>,
    native: Option<JoinHandle<Result<bool, DecodeError>>>,
}

impl StreamDecoder {
    /// Spawns ffmpeg reading audio bytes on stdin and writing 48 kHz stereo f32le PCM on stdout into `ring`.
    fn ffmpeg(ffmpeg_path: &Path, ring: &Arc<PcmRing>, my_gen: u32, stop: &Arc<AtomicBool>) -> Result<Self, String> {
        let mut child = Command::new(ffmpeg_path)
            .creation_flags(CREATE_NO_WINDOW)
            .args([
                "-hide_banner", "-loglevel", "error", "-nostdin",
                "-i", "pipe:0",
                "-vn", "-f", "f32le", "-acodec", "pcm_f32le", "-ar", "48000", "-ac", "2", "pipe:1",
            ])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| format!("spawn ffmpeg for stream: {e}"))?;

        let (Some(ff_in), Some(mut ff_out)) = (child.stdin.take(), child.stdout.take()) else {
            let _ = child.kill();
            let _ = child.wait();
            return Err("ffmpeg stdio missing".into());
        };

        let ring_c = Arc::clone(ring);
        let stop_c = Arc::clone(stop);
        let pump = std::thread::Builder::new().name("custom-radio-stream-pcm".into()).spawn(move || {
            let mut raw = [0u8; 8192];
            let mut pcm = Vec::with_capacity(2048);
            let mut rem = [0u8; 4];
            let mut rem_n = 0usize;
            while !stop_c.load(Ordering::Acquire) && ring_c.generation() == my_gen {
                match ff_out.read(&mut raw) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => {
                        pcm.clear();
                        let mut i = 0;
                        if rem_n > 0 {
                            let need = 4 - rem_n;
                            if n >= need {
                                rem[rem_n..4].copy_from_slice(&raw[..need]);
                                pcm.push(f32::from_le_bytes(rem));
                                rem_n = 0;
                                i = need;
                            } else {
                                rem[rem_n..rem_n + n].copy_from_slice(&raw[..n]);
                                rem_n += n;
                                continue;
                            }
                        }
                        let tail = (n - i) % 4;
                        for ch in raw[i..n - tail].chunks_exact(4) {
                            pcm.push(f32::from_le_bytes([ch[0], ch[1], ch[2], ch[3]]));
                        }
                        if tail > 0 {
                            rem[..tail].copy_from_slice(&raw[n - tail..n]);
                            rem_n = tail;
                        }
                        if !pcm.is_empty() && !ring_c.push_blocking(&pcm, my_gen, &stop_c) {
                            break;
                        }
                    }
                }
            }
        });

        Ok(Self { writer: Some(Box::new(ff_in)), child: Some(child), pump: pump.ok(), native: None })
    }

    /// Decodes the byte stream in-process with the built-in `symphonia` decoder (no ffmpeg / OS codecs needed).
    fn native(content_type: Option<&str>, ring: &Arc<PcmRing>, my_gen: u32, stop: &Arc<AtomicBool>) -> Self {
        let (writer, reader) = byte_pipe(STREAM_PIPE_CHUNKS);
        let mime = content_type
            .and_then(|c| c.split(';').next())
            .map(|c| c.trim().to_ascii_lowercase())
            .filter(|c| !c.is_empty());
        let ring_c = Arc::clone(ring);
        let stop_c = Arc::clone(stop);
        let native = std::thread::Builder::new().name("custom-radio-stream-decode".into()).spawn(move || {
            let dur = AtomicU64::new(0);
            let seek = AtomicU64::new(0);
            let source: Box<dyn MediaSource> = if mime.as_deref().is_some_and(is_adts_mime) {
                Box::new(ReadOnlySource::new(AdtsNormalizer::new(reader)))
            } else {
                Box::new(ReadOnlySource::new(reader))
            };
            decode_with_symphonia(
                source,
                None,
                mime.as_deref(),
                0,
                &ring_c,
                my_gen,
                &stop_c,
                &dur,
                &seek,
            )
        });
        match native {
            Ok(h) => Self { writer: Some(Box::new(writer)), child: None, pump: None, native: Some(h) },
            Err(e) => Self {
                writer: None,
                child: None,
                pump: None,
                native: Some(std::thread::spawn(move || Err(DecodeError::Failed(format!("spawn decoder thread: {e}"))))),
            },
        }
    }

    fn write_all(&mut self, data: &[u8]) -> std::io::Result<()> {
        match self.writer.as_mut() {
            Some(w) => w.write_all(data),
            None => Err(std::io::ErrorKind::BrokenPipe.into()),
        }
    }

    /// Closes the input, stops ffmpeg / waits for the decoder thread, and returns the built-in decoder's result.
    fn finish(mut self) -> Option<Result<bool, DecodeError>> {
        drop(self.writer.take());
        if let Some(mut c) = self.child.take() {
            let _ = c.kill();
            let _ = c.wait();
        }
        if let Some(p) = self.pump.take() {
            let _ = p.join();
        }
        self.native.take().and_then(|h| h.join().ok())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_icy_title_variants() {
        let m1 = b"StreamTitle='Kavinsky - Nightcall';StreamUrl='';\0\0";
        assert_eq!(parse_icy_stream_title(m1), Some(("Kavinsky".into(), "Nightcall".into())));
        let m2 = b"StreamTitle='Vice City FM Live';";
        assert_eq!(parse_icy_stream_title(m2), Some(("Live Radio".into(), "Vice City FM Live".into())));
    }
}
