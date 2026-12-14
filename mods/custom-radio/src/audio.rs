//! WASAPI audio output + universal decoder (built-in `symphonia`, `ffmpeg`, Windows Media Foundation)
//! + local folder Radio Clock playback engine.
//!
//! Architecture:
//! - One lightweight audio thread owns a shared-mode WASAPI `IAudioClient` / `IAudioRenderClient` on the selected
//!   Windows render device, reading 48 kHz stereo `f32` PCM from a lock-free/bounded ring buffer, resampling cleanly
//!   to the device's native mix format (`nSamplesPerSec`, `nChannels`), and applying smooth per-sample volume ramping.
//! - A decoder worker thread decodes the active source (local file via the built-in `symphonia` decoder with
//!   `ffmpeg` / Media Foundation fallback for Opus/WMA, or an HTTP/YouTube stream URL via `ffmpeg` / MF) into the ring
//!   buffer, tracking playback position (`pos_ms`, `dur_ms`) for the in-game Radio Wheel progress bar.

use std::collections::VecDeque;
use std::io::Read;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use symphonia::core::io::ReadOnlySource;
use windows::Win32::Media::Audio::{
    AUDCLNT_SHAREMODE_SHARED, IAudioClient, IAudioRenderClient, IMMDeviceEnumerator, MMDeviceEnumerator,
    WAVEFORMATEX, WAVEFORMATEXTENSIBLE,
};
use windows::Win32::Media::MediaFoundation::{
    IMFMediaType, IMFSourceReader, MF_API_VERSION, MF_MT_AUDIO_BITS_PER_SAMPLE, MF_MT_AUDIO_NUM_CHANNELS,
    MF_MT_AUDIO_SAMPLES_PER_SECOND, MF_MT_MAJOR_TYPE, MF_MT_SUBTYPE, MF_SOURCE_READER_FIRST_AUDIO_STREAM,
    MFAudioFormat_Float, MFCreateMediaType, MFCreateSourceReaderFromURL, MFMediaType_Audio, MFShutdown,
    MFStartup, MFSTARTUP_NOSOCKET,
};
use windows::Win32::System::Com::{CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree};
use windows::Win32::System::Com::StructuredStorage::PROPVARIANT;
use windows::core::PCWSTR;

use crate::config::parse_track_filename;
use crate::decoder::{AdtsNormalizer, DecodeError, decode_with_symphonia};
use crate::util::to_wide;

pub const INTERNAL_RATE: u32 = 48_000;
const RING_CAP_SAMPLES: usize = (INTERNAL_RATE as usize) * 2 * 3; // ~3 seconds stereo buffer
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Live metadata reported by the audio engine to the Radio Wheel UI.
#[derive(Clone, Debug, Default)]
pub struct NowPlaying {
    pub station: String,
    pub title: String,
    pub artist: String,
    pub pos_ms: u64,
    pub dur_ms: u64,
    pub playing: bool,
    pub skippable: bool,
}

/// Shared PCM ring buffer between decoder thread and WASAPI render thread.
pub struct PcmRing {
    buf: Mutex<VecDeque<f32>>,
    space_cv: Condvar,
    clear_gen: AtomicU32,
}

impl PcmRing {
    pub fn new() -> Arc<Self> {
        Arc::new(Self {
            buf: Mutex::new(VecDeque::with_capacity(RING_CAP_SAMPLES)),
            space_cv: Condvar::new(),
            clear_gen: AtomicU32::new(0),
        })
    }

    pub fn clear(&self) {
        self.clear_gen.fetch_add(1, Ordering::AcqRel);
        let mut q = self.buf.lock().unwrap_or_else(|e| e.into_inner());
        q.clear();
        self.space_cv.notify_all();
    }

    pub fn drained(&self) -> bool {
        self.buf.lock().unwrap_or_else(|e| e.into_inner()).is_empty()
    }

    pub fn generation(&self) -> u32 {
        self.clear_gen.load(Ordering::Acquire)
    }

    /// Pushes interleaved stereo 48 kHz f32 samples, blocking briefly when full unless `stop` or generation changes.
    pub fn push_blocking(&self, samples: &[f32], my_gen: u32, stop: &AtomicBool) -> bool {
        let mut offset = 0;
        while offset < samples.len() {
            if stop.load(Ordering::Acquire) || self.clear_gen.load(Ordering::Acquire) != my_gen {
                return false;
            }
            let mut q = self.buf.lock().unwrap_or_else(|e| e.into_inner());
            while q.len() >= RING_CAP_SAMPLES {
                if stop.load(Ordering::Acquire) || self.clear_gen.load(Ordering::Acquire) != my_gen {
                    return false;
                }
                let (nq, _) = self.space_cv.wait_timeout(q, Duration::from_millis(25)).unwrap_or_else(|e| e.into_inner());
                q = nq;
            }
            let avail = RING_CAP_SAMPLES.saturating_sub(q.len());
            let take = (samples.len() - offset).min(avail);
            q.extend(&samples[offset..offset + take]);
            offset += take;
        }
        true
    }

    pub fn pop_into(&self, dst: &mut [f32]) -> usize {
        let mut q = self.buf.lock().unwrap_or_else(|e| e.into_inner());
        let n = q.len().min(dst.len());
        for d in dst.iter_mut().take(n) {
            *d = q.pop_front().unwrap_or(0.0);
        }
        if n > 0 {
            self.space_cv.notify_one();
        }
        n
    }
}

/// Persistent WASAPI output sink running on its own thread.
pub struct WasapiSink {
    pub ring: Arc<PcmRing>,
    target_gain_bits: Arc<AtomicU32>,
    paused: Arc<AtomicBool>,
    samples_played: Arc<AtomicU64>,
}

impl WasapiSink {
    pub fn start() -> Arc<Self> {
        let ring = PcmRing::new();
        let target_gain_bits = Arc::new(AtomicU32::new(0.7f32.to_bits()));
        let paused = Arc::new(AtomicBool::new(true));
        let samples_played = Arc::new(AtomicU64::new(0));

        let r2 = Arc::clone(&ring);
        let g2 = Arc::clone(&target_gain_bits);
        let p2 = Arc::clone(&paused);
        let s2 = Arc::clone(&samples_played);
        let _ = std::thread::Builder::new().name("custom-radio-wasapi".into()).spawn(move || {
            wasapi_thread(r2, g2, p2, s2);
        });

        Arc::new(Self { ring, target_gain_bits, paused, samples_played })
    }

    pub fn set_gain(&self, gain: f32) {
        self.target_gain_bits.store(gain.clamp(0.0, 1.5).to_bits(), Ordering::Relaxed);
    }

    pub fn set_paused(&self, paused: bool) {
        self.paused.store(paused, Ordering::Release);
    }

    pub fn reset_played_frames(&self) {
        self.samples_played.store(0, Ordering::Release);
    }

    pub fn played_ms(&self) -> u64 {
        (self.samples_played.load(Ordering::Relaxed) * 1000) / (INTERNAL_RATE as u64)
    }
}

fn wasapi_thread(
    ring: Arc<PcmRing>,
    target_gain_bits: Arc<AtomicU32>,
    paused: Arc<AtomicBool>,
    samples_played: Arc<AtomicU64>,
) {
    // SAFETY: STA/MTA COM init on our dedicated audio thread.
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
    }
    loop {
        if let Err(e) = run_wasapi_loop(&ring, &target_gain_bits, &paused, &samples_played) {
            tracing::warn!("custom-radio wasapi: {e} (retrying in 2s)");
            std::thread::sleep(Duration::from_secs(2));
        }
    }
}

fn run_wasapi_loop(
    ring: &PcmRing,
    target_gain_bits: &AtomicU32,
    paused: &AtomicBool,
    samples_played: &AtomicU64,
) -> Result<(), String> {
    // SAFETY: Standard WASAPI shared-mode render initialization.
    unsafe {
        let enumerator: IMMDeviceEnumerator =
            CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).map_err(|e| format!("MMDeviceEnumerator: {e}"))?;
        let revision = crate::outputs::REVISION.load(Ordering::Acquire);
        let device = crate::outputs::resolve(&enumerator)?;
        let client: IAudioClient = device.Activate(CLSCTX_ALL, None).map_err(|e| format!("Activate IAudioClient: {e}"))?;
        let fmt_ptr = client.GetMixFormat().map_err(|e| format!("GetMixFormat: {e}"))?;
        let fmt: WAVEFORMATEX = *fmt_ptr;
        let out_rate = fmt.nSamplesPerSec.max(8000);
        let out_ch = fmt.nChannels.max(1) as usize;
        let bits = fmt.wBitsPerSample;
        let is_float = fmt.wFormatTag == 3
            || (fmt.wFormatTag == 0xFFFE && {
                let ext = &*(fmt_ptr as *const WAVEFORMATEXTENSIBLE);
                // KSDATAFORMAT_SUBTYPE_IEEE_FLOAT = {00000003-0000-0010-8000-00aa00389b71}
                ext.SubFormat.data1 == 3
            });

        // 80 ms shared-mode buffer (800_000 x 100ns units).
        let init_res = client.Initialize(AUDCLNT_SHAREMODE_SHARED, 0, 800_000, 0, fmt_ptr, None);
        CoTaskMemFree(Some(fmt_ptr as *const _));
        init_res.map_err(|e| format!("IAudioClient::Initialize: {e}"))?;

        let buf_frames = client.GetBufferSize().map_err(|e| format!("GetBufferSize: {e}"))?;
        let render: IAudioRenderClient = client.GetService().map_err(|e| format!("GetService IAudioRenderClient: {e}"))?;
        client.Start().map_err(|e| format!("IAudioClient::Start: {e}"))?;

        let mut cur_gain: f32 = 0.0;
        let step_ratio = (INTERNAL_RATE as f64) / (out_rate as f64);
        let mut src_stash: VecDeque<f32> = VecDeque::with_capacity(8192);
        let mut pop_tmp = vec![0.0f32; 4096];
        let mut frac_pos: f64 = 0.0;
        let mut last_l = 0.0f32;
        let mut last_r = 0.0f32;
        let mut next_l = 0.0f32;
        let mut next_r = 0.0f32;
        let mut have_pair = false;

        loop {
            std::thread::sleep(Duration::from_millis(10));
            if revision != crate::outputs::REVISION.load(Ordering::Acquire) {
                let _ = client.Stop();
                return Ok(());
            }
            let padding = client.GetCurrentPadding().map_err(|e| format!("GetCurrentPadding: {e}"))?;
            let avail = buf_frames.saturating_sub(padding);
            if avail == 0 {
                continue;
            }
            let is_paused = paused.load(Ordering::Acquire);
            let target_gain = if is_paused { 0.0 } else { f32::from_bits(target_gain_bits.load(Ordering::Relaxed)) };
            // Smooth ~25 ms exponential ramp per output sample.
            let ramp = (1.0_f32 / (0.025_f32 * out_rate as f32)).clamp(0.0001_f32, 0.05_f32);

            // Top up local stereo stash from ring buffer when active.
            if !is_paused {
                let need_src = ((avail as f64) * step_ratio).ceil() as usize * 2 + 16;
                while src_stash.len() < need_src {
                    let want = (need_src - src_stash.len()).min(pop_tmp.len());
                    let got = ring.pop_into(&mut pop_tmp[..want]);
                    if got == 0 {
                        break;
                    }
                    src_stash.extend(&pop_tmp[..got]);
                }
            }

            let ptr = render.GetBuffer(avail).map_err(|e| format!("GetBuffer: {e}"))?;
            let mut consumed_src_frames: u64 = 0;

            for f in 0..(avail as usize) {
                cur_gain += (target_gain - cur_gain) * ramp;
                if cur_gain < 1e-5 && target_gain == 0.0 {
                    cur_gain = 0.0;
                }

                let (sl, sr) = if is_paused && cur_gain == 0.0 {
                    (0.0, 0.0)
                } else {
                    if !have_pair && src_stash.len() >= 4 {
                        last_l = src_stash.pop_front().unwrap_or(0.0);
                        last_r = src_stash.pop_front().unwrap_or(0.0);
                        next_l = src_stash.pop_front().unwrap_or(0.0);
                        next_r = src_stash.pop_front().unwrap_or(0.0);
                        consumed_src_frames += 1;
                        have_pair = true;
                    }
                    if !have_pair {
                        (0.0, 0.0)
                    } else {
                        let t = frac_pos as f32;
                        let l = last_l + (next_l - last_l) * t;
                        let r = last_r + (next_r - last_r) * t;
                        frac_pos += step_ratio;
                        while frac_pos >= 1.0 {
                            frac_pos -= 1.0;
                            last_l = next_l;
                            last_r = next_r;
                            if src_stash.len() >= 2 {
                                next_l = src_stash.pop_front().unwrap_or(0.0);
                                next_r = src_stash.pop_front().unwrap_or(0.0);
                                consumed_src_frames += 1;
                            } else {
                                have_pair = false;
                                break;
                            }
                        }
                        (l * cur_gain, r * cur_gain)
                    }
                };

                if is_float && bits == 32 {
                    let out = (ptr as *mut f32).add(f * out_ch);
                    if out_ch == 1 {
                        *out = (sl + sr) * 0.5;
                    } else {
                        *out = sl;
                        *out.add(1) = sr;
                        for c in 2..out_ch {
                            *out.add(c) = 0.0;
                        }
                    }
                } else if bits == 16 {
                    let out = (ptr as *mut i16).add(f * out_ch);
                    let to_i16 = |v: f32| (v.clamp(-1.0, 1.0) * 32767.0) as i16;
                    if out_ch == 1 {
                        *out = to_i16((sl + sr) * 0.5);
                    } else {
                        *out = to_i16(sl);
                        *out.add(1) = to_i16(sr);
                        for c in 2..out_ch {
                            *out.add(c) = 0;
                        }
                    }
                }
            }

            if consumed_src_frames > 0 {
                samples_played.fetch_add(consumed_src_frames, Ordering::Relaxed);
            }
            render.ReleaseBuffer(avail, 0).map_err(|e| format!("ReleaseBuffer: {e}"))?;
        }
    }
}

// ---------------------------------------------------------------------------------------------------------------
// Media Foundation (`IMFSourceReader`) decoder -> 48 kHz stereo f32 PCM

/// Decodes a local file or HTTP/HTTPS audio URL using Windows Media Foundation into `ring`.
/// Returns `Ok(true)` if finished naturally, `Ok(false)` if interrupted by `stop`/generation change.
/// Stores the true track duration in `dur_out_ms` and the actual clamped seek offset in `seek_out_ms`.
pub fn decode_with_media_foundation(
    url_or_path: &str,
    seek_ms: u64,
    ring: &PcmRing,
    my_gen: u32,
    stop: &AtomicBool,
    dur_out_ms: &AtomicU64,
    seek_out_ms: &AtomicU64,
) -> Result<bool, String> {
    // SAFETY: Media Foundation COM API calls on our worker thread.
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        MFStartup(MF_API_VERSION, MFSTARTUP_NOSOCKET).map_err(|e| format!("MFStartup: {e}"))?;
        let res = decode_mf_inner(url_or_path, seek_ms, ring, my_gen, stop, dur_out_ms, seek_out_ms);
        let _ = MFShutdown();
        res
    }
}

unsafe fn decode_mf_inner(
    url_or_path: &str,
    seek_ms: u64,
    ring: &PcmRing,
    my_gen: u32,
    stop: &AtomicBool,
    dur_out_ms: &AtomicU64,
    seek_out_ms: &AtomicU64,
) -> Result<bool, String> {
    let wide = to_wide(url_or_path);
    let reader: IMFSourceReader =
        unsafe { MFCreateSourceReaderFromURL(PCWSTR(wide.as_ptr()), None) }
            .map_err(|e| format!("MFCreateSourceReaderFromURL({url_or_path}): {e}"))?;

    // Request 48 kHz stereo IEEE float PCM output.
    let mt: IMFMediaType = unsafe { MFCreateMediaType() }.map_err(|e| format!("MFCreateMediaType: {e}"))?;
    unsafe {
        mt.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio).map_err(|e| format!("SetGUID major: {e}"))?;
        mt.SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_Float).map_err(|e| format!("SetGUID float: {e}"))?;
        mt.SetUINT32(&MF_MT_AUDIO_NUM_CHANNELS, 2).map_err(|e| format!("Set ch: {e}"))?;
        mt.SetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND, INTERNAL_RATE).map_err(|e| format!("Set rate: {e}"))?;
        mt.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 32).map_err(|e| format!("Set bits: {e}"))?;
        reader
            .SetCurrentMediaType(MF_SOURCE_READER_FIRST_AUDIO_STREAM.0 as u32, None, &mt)
            .map_err(|e| format!("SetCurrentMediaType: {e}"))?;
    }

    // Read duration (100-ns units -> ms) if available.
    // MF_PD_DURATION = {6c990d33-bb8e-477a-8598-0d5d96fcd88a}
    const MF_PD_DURATION: windows_core::GUID =
        windows_core::GUID::from_u128(0x6c990d33_bb8e_477a_8598_0d5d96fcd88a);
    let mut real_dur_ms = 0u64;
    if let Ok(pv) = unsafe { reader.GetPresentationAttribute(0xFFFF_FFFF, &MF_PD_DURATION) }
        && let Ok(hns) = u64::try_from(&pv)
    {
        real_dur_ms = hns / 10_000;
        dur_out_ms.store(real_dur_ms, Ordering::Relaxed);
    }

    // Optional Radio Clock seek — modulo against true duration so short songs never seek past EOF!
    let clamped_seek = clamp_radio_seek_ms(seek_ms, real_dur_ms);
    seek_out_ms.store(clamped_seek, Ordering::Relaxed);
    if clamped_seek > 500 {
        let pos_hns = (clamped_seek as i64).saturating_mul(10_000);
        let pv = PROPVARIANT::from(pos_hns);
        if unsafe { reader.SetCurrentPosition(&windows_core::GUID::zeroed(), &pv) }.is_err() {
            seek_out_ms.store(0, Ordering::Release);
        }
    }

    let mut scratch: Vec<f32> = Vec::with_capacity(8192);
    loop {
        if stop.load(Ordering::Acquire) || ring.generation() != my_gen {
            return Ok(false);
        }
        let mut flags: u32 = 0;
        let mut sample = None;
        unsafe {
            reader
                .ReadSample(
                    MF_SOURCE_READER_FIRST_AUDIO_STREAM.0 as u32,
                    0,
                    None,
                    Some(&mut flags),
                    None,
                    Some(&mut sample),
                )
                .map_err(|e| format!("ReadSample: {e}"))?;
        }
        // MF_SOURCE_READERF_ENDOFSTREAM = 0x2
        if flags & 0x2 != 0 {
            return Ok(true);
        }
        let Some(samp) = sample else { continue };
        let Ok(buf) = (unsafe { samp.ConvertToContiguousBuffer() }) else { continue };
        let mut data_ptr = std::ptr::null_mut();
        let mut cur_len: u32 = 0;
        if unsafe { buf.Lock(&mut data_ptr, None, Some(&mut cur_len)) }.is_ok() {
            let n_floats = (cur_len as usize) / 4;
            scratch.clear();
            if n_floats > 0 && !data_ptr.is_null() {
                // SAFETY: Media Foundation buffer is locked for `cur_len` bytes of f32 PCM.
                let slice = unsafe { std::slice::from_raw_parts(data_ptr as *const f32, n_floats) };
                scratch.extend_from_slice(slice);
            }
            let _ = unsafe { buf.Unlock() };
            if !scratch.is_empty() && !ring.push_blocking(&scratch, my_gen, stop) {
                return Ok(false);
            }
        }
    }
}

// ---------------------------------------------------------------------------------------------------------------
// `ffmpeg` fallback decoder (OGG / Opus / WebM / YouTube / HTTP streams)

/// Decodes any local file or URL via `ffmpeg.exe` piping 48 kHz stereo `f32le` PCM into `ring`.
pub fn decode_with_ffmpeg(
    ffmpeg: &Path,
    input: &str,
    seek_ms: u64,
    ring: &PcmRing,
    my_gen: u32,
    stop: &AtomicBool,
) -> Result<bool, String> {
    let mut cmd = Command::new(ffmpeg);
    cmd.creation_flags(CREATE_NO_WINDOW);
    cmd.args(["-hide_banner", "-loglevel", "error", "-nostdin"]);
    if input.starts_with("http://") || input.starts_with("https://") {
        cmd.args(["-reconnect", "1", "-reconnect_streamed", "1", "-reconnect_delay_max", "5"]);
    }
    if seek_ms > 500 {
        let secs = format!("{:.2}", (seek_ms as f64) / 1000.0);
        cmd.args(["-ss", &secs]);
    }
    cmd.args(["-i", input, "-vn", "-f", "f32le", "-acodec", "pcm_f32le", "-ar", "48000", "-ac", "2", "pipe:1"]);
    cmd.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null());

    let mut child = cmd.spawn().map_err(|e| format!("spawn ffmpeg: {e}"))?;
    let mut stdout = child.stdout.take().ok_or("ffmpeg stdout unavailable")?;
    let mut raw = [0u8; 8192];
    let mut pcm = Vec::with_capacity(2048);
    let mut leftover = [0u8; 4];
    let mut left_len = 0usize;

    let finished = loop {
        if stop.load(Ordering::Acquire) || ring.generation() != my_gen {
            let _ = child.kill();
            let _ = child.wait();
            break false;
        }
        match stdout.read(&mut raw) {
            Ok(0) => {
                let _ = child.wait();
                break true;
            }
            Ok(n) => {
                pcm.clear();
                let mut i = 0;
                if left_len > 0 {
                    let need = 4 - left_len;
                    if n >= need {
                        leftover[left_len..4].copy_from_slice(&raw[..need]);
                        pcm.push(f32::from_le_bytes(leftover));
                        left_len = 0;
                        i = need;
                    } else {
                        leftover[left_len..left_len + n].copy_from_slice(&raw[..n]);
                        left_len += n;
                        continue;
                    }
                }
                let rem = (n - i) % 4;
                let aligned_end = n - rem;
                for ch in raw[i..aligned_end].chunks_exact(4) {
                    pcm.push(f32::from_le_bytes([ch[0], ch[1], ch[2], ch[3]]));
                }
                if rem > 0 {
                    leftover[..rem].copy_from_slice(&raw[aligned_end..n]);
                    left_len = rem;
                }
                if !pcm.is_empty() && !ring.push_blocking(&pcm, my_gen, stop) {
                    let _ = child.kill();
                    let _ = child.wait();
                    break false;
                }
            }
            Err(_) => {
                let _ = child.kill();
                let _ = child.wait();
                break false;
            }
        }
    };
    Ok(finished)
}

fn probe_ffmpeg_duration_ms(ffmpeg: &Path, input: &str) -> u64 {
    let Ok(out) = Command::new(ffmpeg)
        .creation_flags(CREATE_NO_WINDOW)
        .args(["-hide_banner", "-i", input])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .output()
    else {
        return 0;
    };
    let text = String::from_utf8_lossy(&out.stderr);
    // Matches `Duration: HH:MM:SS.cc,` in ffmpeg's stderr metadata summary.
    let Some(pos) = text.find("Duration:") else { return 0 };
    let rest = text[pos + 9..].trim_start();
    let token = rest.split([',', ' ', '\r', '\n']).next().unwrap_or("");
    let parts: Vec<&str> = token.split(':').collect();
    if parts.len() != 3 {
        return 0;
    }
    let h: f64 = parts[0].parse().unwrap_or(-1.0);
    let m: f64 = parts[1].parse().unwrap_or(-1.0);
    let s: f64 = parts[2].parse().unwrap_or(-1.0);
    if h < 0.0 || m < 0.0 || s < 0.0 {
        return 0;
    }
    ((h * 3600.0 + m * 60.0 + s) * 1000.0).round() as u64
}

/// Seek clamp shared by Radio Clock and local station resume: preserves valid in-track seeks
/// (`500 < seek_ms < dur_ms`), wraps oversized Radio Clock seeks into tracks longer than 5 seconds
/// (avoiding the last 3 seconds), and returns 0 otherwise.
pub fn clamp_radio_seek_ms(seek_ms: u64, dur_ms: u64) -> u64 {
    if seek_ms <= 500 {
        return 0;
    }
    if seek_ms < dur_ms {
        return seek_ms;
    }
    if dur_ms > 5_000 {
        let s = seek_ms % dur_ms;
        if dur_ms.saturating_sub(s) < 3_000 { 0 } else { s }
    } else {
        0
    }
}

/// Decodes a local file. Order: built-in decoder (`symphonia`, MP3/FLAC/WAV/M4A/AAC/ALAC/OGG Vorbis — no OS codecs,
/// works under Wine/Proton) -> `ffmpeg.exe` (Opus, WMA, anything else) -> Windows Media Foundation as last resort.
#[allow(clippy::too_many_arguments)]
pub fn decode_local_file(
    path: &Path,
    seek_ms: u64,
    ffmpeg: Option<&Path>,
    ring: &PcmRing,
    my_gen: u32,
    stop: &AtomicBool,
    dur_out_ms: &AtomicU64,
    seek_out_ms: &AtomicU64,
) -> Result<bool, String> {
    let open = || std::fs::File::open(path).map_err(|e| format!("open: {e}"));
    let ext = path.extension().and_then(|e| e.to_str()).map(str::to_ascii_lowercase);
    let mut res = decode_with_symphonia(Box::new(open()?), ext.as_deref(), None, seek_ms, ring, my_gen, stop, dur_out_ms, seek_out_ms);
    if matches!(res, Err(DecodeError::Unsupported(_))) && ext.as_deref() == Some("aac") {
        // Raw ADTS with MPEG-2 / CRC headers: retry through the header normalizer (not seekable -> plays from start).
        let src = ReadOnlySource::new(AdtsNormalizer::new(open()?));
        res = decode_with_symphonia(Box::new(src), ext.as_deref(), None, seek_ms, ring, my_gen, stop, dur_out_ms, seek_out_ms);
    }
    match res {
        Ok(done) => return Ok(done),
        Err(DecodeError::Failed(e)) => return Err(e),
        Err(DecodeError::Unsupported(e)) => {
            tracing::info!("custom-radio: built-in decoder can't play {} ({e}), trying fallback", path.display());
            dur_out_ms.store(0, Ordering::Relaxed);
            seek_out_ms.store(0, Ordering::Relaxed);
        }
    }

    let s = path.to_string_lossy();
    if let Some(ff) = ffmpeg {
        let dur = probe_ffmpeg_duration_ms(ff, &s);
        if dur > 0 {
            dur_out_ms.store(dur, Ordering::Relaxed);
        }
        let clamped_seek = clamp_radio_seek_ms(seek_ms, dur);
        seek_out_ms.store(clamped_seek, Ordering::Release);
        return decode_with_ffmpeg(ff, &s, clamped_seek, ring, my_gen, stop);
    }
    decode_with_media_foundation(&s, seek_ms, ring, my_gen, stop, dur_out_ms, seek_out_ms)
        .map_err(|e| format!("{e} (format not supported by the built-in decoder; put ffmpeg.exe in custom-radios\\tools\\)"))
}

/// Deterministic shuffle using a quick xorshift64 seed so playlists vary per session without needing `rand`.
pub fn shuffle_indices(len: usize, seed: u64) -> Vec<usize> {
    let mut order: Vec<usize> = (0..len).collect();
    let mut x = seed ^ 0x9E37_79B9_7F4A_7C15;
    if x == 0 {
        x = 0xDEAD_BEEF_CAFE_BABE;
    }
    for i in (1..len).rev() {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        let j = (x as usize) % (i + 1);
        order.swap(i, j);
    }
    order
}

/// Local folder radio playlist controller (with optional Radio Clock virtual continuous time).
pub struct FolderPlaylist {
    pub files: Vec<PathBuf>,
    pub order: Vec<usize>,
    pub cursor: usize,
    pub(crate) mode: crate::radio::playback::Mode,
    pub(crate) default_shuffle: bool,
    pub(crate) shuffle_seed: u64,
    pub started_at: Instant,
    pub track_offset_ms: u64,
}

impl FolderPlaylist {
    pub fn new(files: Vec<PathBuf>, shuffle: bool, seed: u64) -> Self {
        let order = if shuffle { shuffle_indices(files.len(), seed) } else { (0..files.len()).collect() };
        Self {
            files, order, cursor: 0, started_at: Instant::now(), track_offset_ms: 0,
            mode: Default::default(), default_shuffle: shuffle, shuffle_seed: seed,
        }
    }

    pub fn current(&self) -> Option<&Path> {
        let idx = *self.order.get(self.cursor)?;
        self.files.get(idx).map(PathBuf::as_path)
    }

    pub fn current_meta(&self) -> (String, String) {
        self.current().map(parse_track_filename).unwrap_or_else(|| ("Custom Radio".into(), "Empty Folder".into()))
    }

    pub fn next(&mut self) {
        if !self.order.is_empty() {
            self.cursor = (self.cursor + 1) % self.order.len();
            self.track_offset_ms = 0;
        }
    }

    pub fn prev(&mut self) {
        if !self.order.is_empty() {
            self.cursor = (self.cursor + self.order.len() - 1) % self.order.len();
            self.track_offset_ms = 0;
        }
    }

    /// Computes a Radio Clock seek offset (simulating a continuous broadcast when tuning back in).
    pub fn radio_clock_seek_ms(&self, estimated_track_ms: u64) -> u64 {
        if estimated_track_ms < 5_000 {
            return 0;
        }
        let elapsed = self.started_at.elapsed().as_millis() as u64;
        elapsed % estimated_track_ms
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write_test_wav(path: &Path, sample_rate: u32, seconds: f32) {
        let frames = (sample_rate as f32 * seconds) as usize;
        let channels: u16 = 2;
        let bits: u16 = 16;
        let data_bytes = (frames * (channels as usize) * 2) as u32;
        let mut buf = Vec::with_capacity(44 + data_bytes as usize);
        buf.extend_from_slice(b"RIFF");
        buf.extend_from_slice(&(36 + data_bytes).to_le_bytes());
        buf.extend_from_slice(b"WAVE");
        buf.extend_from_slice(b"fmt ");
        buf.extend_from_slice(&16u32.to_le_bytes());
        buf.extend_from_slice(&1u16.to_le_bytes()); // PCM
        buf.extend_from_slice(&channels.to_le_bytes());
        buf.extend_from_slice(&sample_rate.to_le_bytes());
        buf.extend_from_slice(&(sample_rate * (channels as u32) * 2).to_le_bytes());
        buf.extend_from_slice(&(channels * 2).to_le_bytes());
        buf.extend_from_slice(&bits.to_le_bytes());
        buf.extend_from_slice(b"data");
        buf.extend_from_slice(&data_bytes.to_le_bytes());
        for i in 0..frames {
            let s = ((i as f32 * 440.0 * std::f32::consts::TAU / sample_rate as f32).sin() * 16000.0) as i16;
            buf.extend_from_slice(&s.to_le_bytes());
            buf.extend_from_slice(&s.to_le_bytes());
        }
        std::fs::write(path, &buf).expect("write test wav");
    }

    #[test]
    fn decodes_real_local_wav_with_duration_and_safe_seek() {
        let wav = std::env::temp_dir().join("bbc_custom_radio_local_audit.wav");
        write_test_wav(&wav, 44_100, 1.0);

        let ring = PcmRing::new();
        let stop = AtomicBool::new(false);
        let dur = AtomicU64::new(0);
        let seek_actual = AtomicU64::new(999);
        let my_gen = ring.generation();

        // Pass an oversized Radio Clock seek (90s on a 1s file) — must clamp cleanly to 0 and decode all audio!
        let finished = decode_local_file(&wav, 90_000, None, &ring, my_gen, &stop, &dur, &seek_actual)
            .expect("local WAV decode should succeed without Media Foundation");
        let _ = std::fs::remove_file(&wav);

        assert!(finished, "expected EOF decode completion");
        let dur_ms = dur.load(Ordering::Relaxed);
        assert!((900..=1100).contains(&dur_ms), "unexpected dur_ms={dur_ms}");
        assert_eq!(seek_actual.load(Ordering::Relaxed), 0, "short file seek must clamp to 0");

        let mut samples = vec![0.0f32; 4096];
        let got = ring.pop_into(&mut samples);
        assert!(got >= 2048, "expected stereo 48kHz PCM samples, got {got}");
        let peak = samples[..got].iter().fold(0.0f32, |m, &v| m.max(v.abs()));
        assert!(peak > 0.2 && peak < 0.8, "expected ~0.49 sine peak, got {peak}");
    }
}
