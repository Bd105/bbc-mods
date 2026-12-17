//! Authentic classic retro Chainsaw sample-based 48 kHz audio engine (`winmm` double-buffered PCM).
//!
//! Uses real isolated classic retro chainsaw recordings (`start.wav`, `idle.wav`, `rev.wav`):
//! - Loads optional user overrides from `<game_root>\mods\chainsaw_sfx\{start,idle,rev}.wav`
//!   and falls back seamlessly to the embedded 48 kHz mono 16-bit PCM assets built into the DLL.
//! - Plays the iconic classic retro ignition rev-bark (`start.wav`) on equip and crossfades
//!   smoothly into the chunky 2-stroke `idle.wav` loop.
//! - Dynamically crossfades and pitch-modulates `idle.wav` <-> `rev.wav` with analog `RT`/`LMB`
//!   throttle pressure for a seamless spool-up and spool-down.
//! - Applies realistic engine-load RPM sag and grit when biting into peds (flesh) or vehicles (metal).
//! - Smoothly winds down the engine on unequip and cleanly mutes when paused.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::thread;
use std::time::Duration;

const SAMPLE_RATE: u32 = 48_000;
const CHANNELS: u16 = 2;
const FRAMES_PER_BUF: usize = 960; // 20 ms latency
const NUM_BUFS: usize = 4;

const WAVE_MAPPER: u32 = 0xFFFF_FFFF;
const WAVE_FORMAT_PCM: u16 = 1;
const WHDR_DONE: u32 = 0x0000_0001;

const EMBED_START_WAV: &[u8] = include_bytes!("../assets/start.wav");
const EMBED_IDLE_WAV: &[u8] = include_bytes!("../assets/idle.wav");
const EMBED_REV_WAV: &[u8] = include_bytes!("../assets/rev.wav");

#[repr(C)]
struct WaveFormatEx {
    w_format_tag: u16,
    n_channels: u16,
    n_samples_per_sec: u32,
    n_avg_bytes_per_sec: u32,
    n_block_align: u16,
    w_bits_per_sample: u16,
    cb_size: u16,
}

#[repr(C)]
struct WaveHdr {
    lp_data: *mut u8,
    dw_buffer_length: u32,
    dw_bytes_recorded: u32,
    dw_user: usize,
    dw_flags: u32,
    dw_loops: u32,
    lp_next: *mut WaveHdr,
    reserved: usize,
}

#[link(name = "winmm")]
unsafe extern "system" {
    fn waveOutOpen(
        phwo: *mut isize,
        u_device_id: u32,
        pwfx: *const WaveFormatEx,
        dw_callback: usize,
        dw_instance: usize,
        fdw_open: u32,
    ) -> u32;
    fn waveOutPrepareHeader(hwo: isize, pwh: *mut WaveHdr, cbwh: u32) -> u32;
    fn waveOutWrite(hwo: isize, pwh: *mut WaveHdr, cbwh: u32) -> u32;
    fn waveOutUnprepareHeader(hwo: isize, pwh: *mut WaveHdr, cbwh: u32) -> u32;
    fn waveOutReset(hwo: isize) -> u32;
    fn waveOutClose(hwo: isize) -> u32;
}

/// Shared lock-free audio state updated every gameplay tick by `chainsaw.rs`.
static STARTED: AtomicBool = AtomicBool::new(false);
static ACTIVE: AtomicBool = AtomicBool::new(false);
static MUTED: AtomicBool = AtomicBool::new(true);
/// Target throttle `0.0..=1.0` stored as `f32::to_bits()`.
static TARGET_THROTTLE_BITS: AtomicU32 = AtomicU32::new(0);
/// Master volume `0.0..=1.0` stored as `f32::to_bits()`.
static VOLUME_BITS: AtomicU32 = AtomicU32::new(0x3F26_6666); // 0.65f32
/// Contact load type: 0 = air, 1 = flesh/ped, 2 = metal/vehicle.
static CONTACT_MODE: AtomicU32 = AtomicU32::new(0);
/// Monotonic counter incremented on every equip to trigger the ignition rev-bark sample.
static PULL_START_GEN: AtomicU32 = AtomicU32::new(0);

pub fn ensure_started() {
    if STARTED.swap(true, Ordering::AcqRel) {
        return;
    }
    let _ = thread::Builder::new()
        .name("chainsaw-audio".into())
        .spawn(audio_thread_main);
}

pub fn trigger_pull_start() {
    ensure_started();
    ACTIVE.store(true, Ordering::Release);
    MUTED.store(false, Ordering::Release);
    PULL_START_GEN.fetch_add(1, Ordering::AcqRel);
}

pub fn set_state(active: bool, paused: bool, throttle: f32, contact_mode: u32) {
    ACTIVE.store(active, Ordering::Release);
    MUTED.store(paused, Ordering::Release);
    TARGET_THROTTLE_BITS.store(throttle.clamp(0.0, 1.0).to_bits(), Ordering::Release);
    CONTACT_MODE.store(contact_mode.min(2), Ordering::Release);
}

/// Immediately silences the audio engine with zero shutoff tail (used on boot, screen fades,
/// cutscenes, blocking UIApps, vehicle entry, or plugin disable).
pub fn hard_silence() {
    ACTIVE.store(false, Ordering::Release);
    MUTED.store(true, Ordering::Release);
    TARGET_THROTTLE_BITS.store(0, Ordering::Release);
    CONTACT_MODE.store(0, Ordering::Release);
}

pub fn set_volume(vol: f32) {
    VOLUME_BITS.store(vol.clamp(0.0, 1.0).to_bits(), Ordering::Release);
}

/// Decoded mono `f32` sample buffer normalized to `[-1.0, 1.0]` at `sample_rate`.
struct SampleClip {
    samples: Vec<f32>,
    rate_ratio: f32, // clip_sample_rate / output SAMPLE_RATE
}

impl SampleClip {
    fn from_wav_bytes(data: &[u8]) -> Option<Self> {
        if data.len() < 44 || &data[0..4] != b"RIFF" || &data[8..12] != b"WAVE" {
            return None;
        }
        let mut pos = 12usize;
        let mut audio_fmt = 0u16;
        let mut channels = 0u16;
        let mut sr = 0u32;
        let mut bps = 0u16;
        let mut pcm_slice: Option<&[u8]> = None;

        while pos + 8 <= data.len() {
            let id = &data[pos..pos + 4];
            let sz = u32::from_le_bytes([data[pos + 4], data[pos + 5], data[pos + 6], data[pos + 7]])
                as usize;
            let body_start = pos + 8;
            let body_end = body_start.saturating_add(sz).min(data.len());
            if id == b"fmt " && body_end - body_start >= 16 {
                let f = &data[body_start..body_end];
                audio_fmt = u16::from_le_bytes([f[0], f[1]]);
                channels = u16::from_le_bytes([f[2], f[3]]);
                sr = u32::from_le_bytes([f[4], f[5], f[6], f[7]]);
                bps = u16::from_le_bytes([f[14], f[15]]);
            } else if id == b"data" {
                pcm_slice = Some(&data[body_start..body_end]);
            }
            pos = body_start.saturating_add(sz).saturating_add(sz & 1);
        }

        if audio_fmt != 1 || bps != 16 || channels == 0 || sr == 0 {
            return None;
        }
        let pcm = pcm_slice?;
        let bpf = (channels as usize) * 2;
        let num_frames = pcm.len() / bpf;
        if num_frames < 16 {
            return None;
        }
        let mut samples = Vec::with_capacity(num_frames);
        let inv_ch = 1.0 / (channels as f32);
        for i in 0..num_frames {
            let base = i * bpf;
            let mut acc = 0.0f32;
            for c in 0..(channels as usize) {
                let s = i16::from_le_bytes([pcm[base + c * 2], pcm[base + c * 2 + 1]]);
                acc += (s as f32) * (1.0 / 32768.0);
            }
            samples.push(acc * inv_ch);
        }
        Some(Self {
            samples,
            rate_ratio: (sr as f32) / (SAMPLE_RATE as f32),
        })
    }

    #[inline]
    fn sample_loop(&self, idx: f64) -> f32 {
        let len = self.samples.len();
        if len == 0 {
            return 0.0;
        }
        let i0 = (idx as usize) % len;
        let i1 = (i0 + 1) % len;
        let frac = (idx - idx.floor()) as f32;
        self.samples[i0] + (self.samples[i1] - self.samples[i0]) * frac
    }

    #[inline]
    fn sample_oneshot(&self, idx: f64) -> f32 {
        let len = self.samples.len();
        if len == 0 || idx < 0.0 {
            return 0.0;
        }
        let i0 = idx as usize;
        if i0 >= len {
            return 0.0;
        }
        let i1 = (i0 + 1).min(len - 1);
        let frac = (idx - idx.floor()) as f32;
        self.samples[i0] + (self.samples[i1] - self.samples[i0]) * frac
    }
}

fn sfx_override_dir() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let dir = exe.parent()?.to_path_buf();
    let root = if dir.file_name().is_some_and(|n| n.eq_ignore_ascii_case("bin")) {
        dir.parent().map(PathBuf::from).unwrap_or(dir)
    } else {
        dir
    };
    Some(root.join("mods").join("chainsaw_sfx"))
}

fn load_clip(filename: &str, embedded: &'static [u8]) -> SampleClip {
    if let Some(dir) = sfx_override_dir() {
        let path = dir.join(filename);
        if let Ok(bytes) = std::fs::read(&path) {
            if let Some(clip) = SampleClip::from_wav_bytes(&bytes) {
                tracing::info!(
                    "chainsaw[audio]: loaded override '{}' ({} frames)",
                    path.display(),
                    clip.samples.len()
                );
                return clip;
            }
        }
    }
    SampleClip::from_wav_bytes(embedded).unwrap_or(SampleClip {
        samples: vec![0.0; 64],
        rate_ratio: 1.0,
    })
}

struct SampleEngine {
    start_clip: SampleClip,
    idle_clip: SampleClip,
    rev_clip: SampleClip,

    start_pos: f64,
    start_playing: bool,
    idle_pos: f64,
    rev_pos: f64,

    rpm: f32,        // smoothed engine throttle 0.0 (idle) .. 1.0 (full scream)
    load_sag: f32,   // smoothed RPM bog-down when biting flesh (0.09) or metal (0.13)
    env_gain: f32,   // smooth master fade-in/out (zero clicks)
    shutoff_t: f32,  // brief pitch-drop shutoff tail when unequipping
    was_active: bool,
    last_gen: u32,

    // Tiny stereo delay line (~0.45ms) for right-hip physical presence
    delay_buf: [f32; 32],
    delay_idx: usize,
    metal_phase: f32,
}

impl SampleEngine {
    fn new() -> Self {
        let start_clip = load_clip("start.wav", EMBED_START_WAV);
        let idle_clip = load_clip("idle.wav", EMBED_IDLE_WAV);
        let rev_clip = load_clip("rev.wav", EMBED_REV_WAV);
        tracing::info!(
            "chainsaw[audio]: authentic classic retro clips ready (start={} idle={} rev={})",
            start_clip.samples.len(),
            idle_clip.samples.len(),
            rev_clip.samples.len()
        );
        Self {
            start_clip,
            idle_clip,
            rev_clip,
            start_pos: 0.0,
            start_playing: false,
            idle_pos: 0.0,
            rev_pos: 0.0,
            rpm: 0.0,
            load_sag: 0.0,
            env_gain: 0.0,
            shutoff_t: 0.0,
            was_active: false,
            last_gen: 0,
            delay_buf: [0.0; 32],
            delay_idx: 0,
            metal_phase: 0.0,
        }
    }

    fn render(&mut self, out: &mut [i16]) {
        let active = ACTIVE.load(Ordering::Acquire);
        let muted = MUTED.load(Ordering::Acquire);
        let target_thr = f32::from_bits(TARGET_THROTTLE_BITS.load(Ordering::Acquire));
        let master_vol = f32::from_bits(VOLUME_BITS.load(Ordering::Acquire));
        let contact = CONTACT_MODE.load(Ordering::Acquire);
        let pull_gen = PULL_START_GEN.load(Ordering::Acquire);

        if pull_gen != self.last_gen {
            self.last_gen = pull_gen;
            self.start_pos = 0.0;
            self.start_playing = true;
            self.idle_pos = 0.0;
            self.rev_pos = 0.0;
            self.rpm = 0.0;
            self.load_sag = 0.0;
            self.shutoff_t = 0.0;
        }

        // Detect clean manual unequip (active true -> false while NOT hard-muted) for a natural 200ms wind-down.
        if self.was_active && !active && !muted {
            self.shutoff_t = 1.0;
            self.start_playing = false;
        }
        if muted {
            self.shutoff_t = 0.0;
            if !active {
                self.start_playing = false;
            }
        }
        self.was_active = active;

        let force_muted = muted;
        let dt = 1.0 / (SAMPLE_RATE as f32);
        let target_sag = match contact {
            1 => 0.09, // flesh/bone cutting load bog
            2 => 0.14, // metal grinding heavy load bog
            _ => 0.0,
        };

        let start_len = self.start_clip.samples.len() as f64;
        let idle_len = self.idle_clip.samples.len().max(1) as f64;
        let rev_len = self.rev_clip.samples.len().max(1) as f64;
        // Crossfade final 0.32s of start.wav smoothly into the idle loop
        let start_xfade_begin = (start_len - 0.32 * (SAMPLE_RATE as f64)).max(0.0);

        for frame in out.chunks_exact_mut(2) {
            if force_muted {
                // Hard quick mute on Pause Menu, fades, cutscenes, or silent teardown (zero shutoff tail)
                self.env_gain += (0.0 - self.env_gain) * 0.012;
                if self.env_gain < 1e-5 {
                    self.env_gain = 0.0;
                    frame[0] = 0;
                    frame[1] = 0;
                    continue;
                }
            } else if active {
                self.shutoff_t = 0.0;
                self.env_gain += (master_vol - self.env_gain) * 0.0045;
            } else if self.shutoff_t > 0.0 {
                // Natural 200ms engine stall fade-out on unequip
                self.shutoff_t = (self.shutoff_t - dt * 5.0).max(0.0);
                let tail_target = master_vol * self.shutoff_t;
                self.env_gain += (tail_target - self.env_gain) * 0.015;
            } else {
                self.env_gain += (0.0 - self.env_gain) * 0.006;
                if self.env_gain < 1e-5 {
                    frame[0] = 0;
                    frame[1] = 0;
                    continue;
                }
            }

            // Smooth throttle spool-up (snappy ~120ms) and natural spool-down (~280ms)
            let eff_thr = if active { target_thr } else { 0.0 };
            let rpm_slew = if eff_thr > self.rpm { 0.00055 } else { 0.00024 };
            self.rpm += (eff_thr - self.rpm) * rpm_slew;
            self.load_sag += (target_sag - self.load_sag) * 0.0008;

            // If player pulls RT hard mid-startup, seamlessly crossfade out of start.wav into live rev!
            let shutoff_pitch = if !active && self.shutoff_t > 0.0 {
                0.72 + 0.28 * self.shutoff_t
            } else {
                1.0
            };

            // Pitch modulation:
            // - Idle putter climbs gently from 1.00x -> 1.32x as throttle opens
            // - Rev scream spans 0.86x -> 1.07x (sagging under flesh/metal cutting load)
            let idle_pitch = (1.00 + 0.32 * self.rpm) * (1.0 - 0.5 * self.load_sag) * shutoff_pitch;
            let rev_pitch = (0.86 + 0.21 * self.rpm) * (1.0 - self.load_sag) * shutoff_pitch;

            let idle_s = self.idle_clip.sample_loop(self.idle_pos);
            let rev_s = self.rev_clip.sample_loop(self.rev_pos);

            self.idle_pos += (idle_pitch * self.idle_clip.rate_ratio) as f64;
            if self.idle_pos >= idle_len {
                self.idle_pos -= idle_len;
            }
            self.rev_pos += (rev_pitch * self.rev_clip.rate_ratio) as f64;
            if self.rev_pos >= rev_len {
                self.rev_pos -= rev_len;
            }

            // Equal-power crossfade between authentic Vice City idle and rev scream!
            // Shaped curve keeps idle punchy below 15% throttle and hits full scream smoothly by 75%.
            let mix_u = ((self.rpm - 0.06) / 0.72).clamp(0.0, 1.0);
            let angle = mix_u * std::f32::consts::FRAC_PI_2;
            let mut running = idle_s * angle.cos() * 0.85 + rev_s * angle.sin() * 1.05;

            // Subtle physical bite grit when actively sawing flesh or metal
            if contact == 1 && self.rpm > 0.20 {
                // Warm asymmetric soft-clip saturation mimics bogged chain teeth chewing bone/flesh
                running = (running * 1.38).tanh() * 0.96;
            } else if contact == 2 && self.rpm > 0.20 {
                self.metal_phase = (self.metal_phase + (1_850.0 + 900.0 * self.rpm) * dt).fract();
                let ring = (self.metal_phase * std::f32::consts::TAU).sin() * 0.10 * running.abs();
                running = (running * 1.25 + ring).tanh() * 0.94;
            }

            let mono = if self.start_playing {
                let s_start = self.start_clip.sample_oneshot(self.start_pos);
                self.start_pos += self.start_clip.rate_ratio as f64;

                // Blend tail of start.wav into running idle/rev smoothly
                let tail_blend = if self.start_pos > start_xfade_begin {
                    ((self.start_pos - start_xfade_begin) / (start_len - start_xfade_begin).max(1.0))
                        .clamp(0.0, 1.0) as f32
                } else {
                    0.0
                };
                // Also blend into live rev immediately if the player squeezes RT early!
                let blend = tail_blend.max(mix_u);
                if self.start_pos >= start_len {
                    self.start_playing = false;
                }
                s_start * (1.0 - blend) + running * blend
            } else {
                running
            };

            // Slight right-hand physical positioning (0.42ms L delay + 0.93 L / 1.00 R level)
            let delayed = self.delay_buf[(self.delay_idx + 12) & 31];
            self.delay_buf[self.delay_idx] = mono;
            self.delay_idx = (self.delay_idx + 1) & 31;

            let out_l = (delayed * 0.93 * self.env_gain).clamp(-0.98, 0.98);
            let out_r = (mono * 1.00 * self.env_gain).clamp(-0.98, 0.98);
            frame[0] = (out_l * 32767.0) as i16;
            frame[1] = (out_r * 32767.0) as i16;
        }
    }
}

fn audio_thread_main() {
    let wfx = WaveFormatEx {
        w_format_tag: WAVE_FORMAT_PCM,
        n_channels: CHANNELS,
        n_samples_per_sec: SAMPLE_RATE,
        n_avg_bytes_per_sec: SAMPLE_RATE * (CHANNELS as u32) * 2,
        n_block_align: CHANNELS * 2,
        w_bits_per_sample: 16,
        cb_size: 0,
    };

    let mut hwo: isize = 0;
    let rc = unsafe { waveOutOpen(&mut hwo, WAVE_MAPPER, &wfx, 0, 0, 0) };
    if rc != 0 || hwo == 0 {
        tracing::warn!("chainsaw[audio]: waveOutOpen failed rc={rc}; audio disabled cleanly");
        return;
    }
    tracing::info!("chainsaw[audio]: 48kHz classic retro sample engine started");

    let mut bufs: Vec<Box<[i16; FRAMES_PER_BUF * 2]>> = (0..NUM_BUFS)
        .map(|_| Box::new([0i16; FRAMES_PER_BUF * 2]))
        .collect();
    let mut hdrs: Vec<Box<WaveHdr>> = (0..NUM_BUFS)
        .map(|i| {
            Box::new(WaveHdr {
                lp_data: bufs[i].as_mut_ptr() as *mut u8,
                dw_buffer_length: (FRAMES_PER_BUF * 2 * 2) as u32,
                dw_bytes_recorded: 0,
                dw_user: 0,
                dw_flags: 0,
                dw_loops: 0,
                lp_next: std::ptr::null_mut(),
                reserved: 0,
            })
        })
        .collect();

    let hdr_sz = std::mem::size_of::<WaveHdr>() as u32;
    let mut engine = SampleEngine::new();

    for i in 0..NUM_BUFS {
        engine.render(&mut bufs[i][..]);
        unsafe {
            let _ = waveOutPrepareHeader(hwo, &mut *hdrs[i], hdr_sz);
            let _ = waveOutWrite(hwo, &mut *hdrs[i], hdr_sz);
        }
    }

    loop {
        let mut refilled = false;
        for i in 0..NUM_BUFS {
            if (hdrs[i].dw_flags & WHDR_DONE) != 0 {
                engine.render(&mut bufs[i][..]);
                unsafe {
                    let _ = waveOutWrite(hwo, &mut *hdrs[i], hdr_sz);
                }
                refilled = true;
            }
        }
        if !refilled {
            thread::sleep(Duration::from_millis(5));
        }
    }

    #[allow(unreachable_code)]
    unsafe {
        let _ = waveOutReset(hwo);
        for h in &mut hdrs {
            let _ = waveOutUnprepareHeader(hwo, &mut **h, hdr_sz);
        }
        let _ = waveOutClose(hwo);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hard_silence_suppresses_shutoff_tail_and_boot_audio() {
        let mut engine = SampleEngine::new();
        let mut buf = [0i16; FRAMES_PER_BUF * 2];

        // Initial state before gameplay: completely silent
        hard_silence();
        engine.render(&mut buf);
        assert!(buf.iter().all(|&s| s == 0), "boot audio must be 100% silent");

        // Simulate active chainsaw
        ACTIVE.store(true, Ordering::Release);
        MUTED.store(false, Ordering::Release);
        VOLUME_BITS.store(0.65f32.to_bits(), Ordering::Release);
        PULL_START_GEN.fetch_add(1, Ordering::AcqRel);
        engine.render(&mut buf);
        assert!(buf.iter().any(|&s| s != 0), "active saw should render audio");

        // Hard silence (fade/cutscene/teardown): clears shutoff tail & pull-start immediately
        hard_silence();
        engine.render(&mut buf);
        assert_eq!(engine.shutoff_t, 0.0);
        assert!(!engine.start_playing);
        // After a couple of silent buffers, env_gain hits exact zero
        for _ in 0..3 {
            engine.render(&mut buf);
        }
        assert!(buf.iter().all(|&s| s == 0), "hard_silence must converge to pure zero");

        // Manual unequip (active=false, paused=false) preserves natural shutoff tail
        ACTIVE.store(true, Ordering::Release);
        MUTED.store(false, Ordering::Release);
        engine.render(&mut buf);
        set_state(false, false, 0.0, 0);
        engine.render(&mut buf);
        assert!(engine.shutoff_t > 0.0, "manual holster should play natural shutoff tail");

        // Clean up global atomics
        hard_silence();
    }
}
