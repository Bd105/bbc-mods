//! DualSense USB 4-channel WASAPI HD Haptic Feedback synthesizer (`intimacy-haptics` thread).
//!
//! Plays smooth rhythmic voice-coil actuator waveforms directly on channels 3 & 4
//! (`o[2]` = left grip actuator, `o[3]` = right grip actuator) of Windows'
//! `"Speakers (DualSense Wireless Controller)"` 4-channel USB audio endpoint in shared mode,
//! while keeping channels 1 & 2 (pad speaker) strictly silent.
//!
//! Because WASAPI shared mode mixes cleanly across threads, this runs alongside Vodka/Larp's own
//! `PadHaptics` forwarder and `chainsaw.dll` with zero hook conflicts and zero crate dependency changes.

use std::ffi::c_void;
use std::ptr::{self, NonNull};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::thread;
use std::time::Duration;

const COINIT_MULTITHREADED: u32 = 0x0;
const CLSCTX_ALL: u32 = 0x17;
const E_RENDER: u32 = 0;
const DEVICE_STATE_ACTIVE: u32 = 0x1;
const STGM_READ: u32 = 0x0;
const VT_LPWSTR: u16 = 31;

const AUDCLNT_SHAREMODE_SHARED: u32 = 0;
const AUDCLNT_BUFFERFLAGS_SILENT: u32 = 2;
const BUFFER_HNS: i64 = 400_000; // 40 ms shared-mode buffer

const WAVE_FORMAT_PCM: u16 = 1;
const WAVE_FORMAT_IEEE_FLOAT: u16 = 3;
const WAVE_FORMAT_EXTENSIBLE: u16 = 0xFFFE;

// Lock-free shared state updated by `lib.rs` every frame.
static STARTED: AtomicBool = AtomicBool::new(false);
static ACTIVE: AtomicBool = AtomicBool::new(false);
static MUTED: AtomicBool = AtomicBool::new(true);
static BLENDING: AtomicBool = AtomicBool::new(false);
static USB_CONNECTED: AtomicBool = AtomicBool::new(false);
static SPEED_BITS: AtomicU32 = AtomicU32::new(0x3F80_0000); // 1.0f32
static INTENSITY_BITS: AtomicU32 = AtomicU32::new(0x3F00_0000); // 0.5f32
static GAIN_BITS: AtomicU32 = AtomicU32::new(0x3F4C_CCCD); // 0.80f32 (Medium default)
static START_GEN: AtomicU32 = AtomicU32::new(0);
static STAGE_GEN: AtomicU32 = AtomicU32::new(0);
static IMPACT_GEN: AtomicU32 = AtomicU32::new(0);
static IMPACT_STRENGTH_BITS: AtomicU32 = AtomicU32::new(0x3F00_0000); // 0.5f32
static ACCENT_GEN: AtomicU32 = AtomicU32::new(0);
static ACCENT_STRENGTH_BITS: AtomicU32 = AtomicU32::new(0x3F33_3333); // 0.7f32

pub fn ensure_started() {
    if STARTED.swap(true, Ordering::AcqRel) {
        return;
    }
    if let Err(e) = thread::Builder::new()
        .name("intimacy-haptics".into())
        .spawn(haptics_thread_main)
    {
        STARTED.store(false, Ordering::Release);
        tracing::warn!("intimacy[haptics]: failed to spawn thread: {e}");
    }
}

pub fn trigger_scene_start() {
    ensure_started();
    ACTIVE.store(true, Ordering::Release);
    MUTED.store(false, Ordering::Release);
    START_GEN.fetch_add(1, Ordering::AcqRel);
}

pub fn trigger_stage_pulse() {
    STAGE_GEN.fetch_add(1, Ordering::AcqRel);
}

/// Triggers an animation-synced body-contact/thrust impact thump (`strength` in `0.2..=1.0`).
pub fn trigger_impact_pulse(strength: f32) {
    let s = if strength.is_finite() {
        strength.clamp(0.2, 1.0)
    } else {
        0.5
    };
    IMPACT_STRENGTH_BITS.store(s.to_bits(), Ordering::Release);
    IMPACT_GEN.fetch_add(1, Ordering::AcqRel);
}

/// Triggers a short standalone confirmation pulse (e.g. Flirt accepted) even outside an active scene.
pub fn trigger_accent_pulse(strength: f32) {
    ensure_started();
    let s = if strength.is_finite() {
        strength.clamp(0.2, 1.0)
    } else {
        0.7
    };
    ACCENT_STRENGTH_BITS.store(s.to_bits(), Ordering::Release);
    ACCENT_GEN.fetch_add(1, Ordering::AcqRel);
}

/// Detects real animation-driven pelvis-to-pelvis thrust impacts from live `.panim` bone distance:
/// fires on the exact frame closing velocity reverses at a local distance minimum within contact range.
pub struct PelvisImpactTracker {
    prev_dist: Option<f32>,
    peak_closing_vel: f32,
    was_closing: bool,
    cooldown_until_ms: u64,
}

impl PelvisImpactTracker {
    pub const fn new() -> Self {
        Self {
            prev_dist: None,
            peak_closing_vel: 0.0,
            was_closing: false,
            cooldown_until_ms: 0,
        }
    }

    pub fn reset(&mut self) {
        self.prev_dist = None;
        self.peak_closing_vel = 0.0;
        self.was_closing = false;
        self.cooldown_until_ms = 0;
    }

    pub fn step(&mut self, dist_m: f32, dt_secs: f32, now_ms: u64) -> Option<f32> {
        if !dist_m.is_finite() || dt_secs <= 1e-4 {
            return None;
        }
        let Some(prev) = self.prev_dist else {
            self.prev_dist = Some(dist_m);
            return None;
        };
        self.prev_dist = Some(dist_m);
        let closing_vel = (prev - dist_m) / dt_secs;
        if closing_vel > 0.025 {
            self.was_closing = true;
            if closing_vel > self.peak_closing_vel {
                self.peak_closing_vel = closing_vel;
            }
            return None;
        }
        if self.was_closing && closing_vel <= 0.01 {
            let peak = self.peak_closing_vel;
            self.was_closing = false;
            self.peak_closing_vel = 0.0;
            if dist_m <= 1.05 && now_ms >= self.cooldown_until_ms {
                self.cooldown_until_ms = now_ms.saturating_add(160);
                let strength = ((peak - 0.025) / 0.45).clamp(0.38, 1.0);
                return Some(strength);
            }
        }
        None
    }
}

pub fn set_state(active: bool, paused: bool, speed: f32, intensity: f32, blending: bool) {
    ACTIVE.store(active, Ordering::Release);
    MUTED.store(paused || !active, Ordering::Release);
    BLENDING.store(blending, Ordering::Release);
    let clean_speed = if speed.is_finite() {
        speed.clamp(0.25, 3.0)
    } else {
        1.0
    };
    let clean_intensity = if intensity.is_finite() {
        intensity.clamp(0.0, 1.0)
    } else {
        0.5
    };
    SPEED_BITS.store(clean_speed.to_bits(), Ordering::Release);
    INTENSITY_BITS.store(clean_intensity.to_bits(), Ordering::Release);
}

pub fn set_gain(gain: f32) {
    let clamped = if gain.is_finite() {
        gain.clamp(0.0, 1.5)
    } else {
        0.0
    };
    GAIN_BITS.store(clamped.to_bits(), Ordering::Release);
}

#[allow(dead_code)]
pub fn is_usb_connected() -> bool {
    USB_CONNECTED.load(Ordering::Acquire)
}

// ============================================================================
// Raw COM / WASAPI Bindings (zero external crate dependencies)
// ============================================================================

#[repr(C)]
#[derive(Clone, Copy, PartialEq, Eq)]
struct Guid {
    data1: u32,
    data2: u16,
    data3: u16,
    data4: [u8; 8],
}

impl Guid {
    const fn from_u128(v: u128) -> Self {
        Self {
            data1: (v >> 96) as u32,
            data2: ((v >> 80) & 0xFFFF) as u16,
            data3: ((v >> 64) & 0xFFFF) as u16,
            data4: (v as u64).to_be_bytes(),
        }
    }
}

#[repr(C)]
struct PropertyKey {
    fmtid: Guid,
    pid: u32,
}

#[repr(C)]
struct RawPropVariant {
    vt: u16,
    r1: u16,
    r2: u16,
    r3: u16,
    val: usize,
    extra: usize,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct RawWaveFormatEx {
    w_format_tag: u16,
    n_channels: u16,
    n_samples_per_sec: u32,
    n_avg_bytes_per_sec: u32,
    n_block_align: u16,
    w_bits_per_sample: u16,
    cb_size: u16,
}

const CLSID_MM_DEVICE_ENUMERATOR: Guid =
    Guid::from_u128(0xbcde0395_e52f_467c_8e3d_c4579291692e);
const IID_IMM_DEVICE_ENUMERATOR: Guid =
    Guid::from_u128(0xa95664d2_9614_4f35_a746_de8db63617e6);
const IID_I_AUDIO_CLIENT: Guid = Guid::from_u128(0x1cb9ad4c_dbfa_4c32_b178_c2f568a703b2);
const IID_I_AUDIO_RENDER_CLIENT: Guid =
    Guid::from_u128(0xf294acfc_3146_4483_a7bf_addca7c260e2);
const PKEY_DEVICE_FRIENDLY_NAME: PropertyKey = PropertyKey {
    fmtid: Guid::from_u128(0xa45c254e_df1c_4efd_8020_67d146a850e0),
    pid: 14,
};
const KSDATAFORMAT_SUBTYPE_IEEE_FLOAT: Guid =
    Guid::from_u128(0x00000003_0000_0010_8000_00aa00389b71);

#[link(name = "ole32")]
unsafe extern "system" {
    fn CoInitializeEx(pv_reserved: *const c_void, dw_co_init: u32) -> i32;
    fn CoCreateInstance(
        rclsid: *const Guid,
        p_unk_outer: *mut c_void,
        dw_cls_context: u32,
        riid: *const Guid,
        ppv: *mut *mut c_void,
    ) -> i32;
    fn CoTaskMemFree(pv: *const c_void);
    fn PropVariantClear(pvar: *mut RawPropVariant) -> i32;
}

#[repr(C)]
struct IUnknownVtbl {
    query_interface:
        unsafe extern "system" fn(*mut c_void, *const Guid, *mut *mut c_void) -> i32,
    add_ref: unsafe extern "system" fn(*mut c_void) -> u32,
    release: unsafe extern "system" fn(*mut c_void) -> u32,
}

#[repr(C)]
struct IMMDeviceEnumeratorVtbl {
    base: IUnknownVtbl,
    enum_audio_endpoints:
        unsafe extern "system" fn(*mut c_void, u32, u32, *mut *mut c_void) -> i32,
}

#[repr(C)]
struct IMMDeviceCollectionVtbl {
    base: IUnknownVtbl,
    get_count: unsafe extern "system" fn(*mut c_void, *mut u32) -> i32,
    item: unsafe extern "system" fn(*mut c_void, u32, *mut *mut c_void) -> i32,
}

#[repr(C)]
struct IMMDeviceVtbl {
    base: IUnknownVtbl,
    activate: unsafe extern "system" fn(
        *mut c_void,
        *const Guid,
        u32,
        *const c_void,
        *mut *mut c_void,
    ) -> i32,
    open_property_store: unsafe extern "system" fn(*mut c_void, u32, *mut *mut c_void) -> i32,
}

#[repr(C)]
struct IPropertyStoreVtbl {
    base: IUnknownVtbl,
    get_count: unsafe extern "system" fn(*mut c_void, *mut u32) -> i32,
    get_at: unsafe extern "system" fn(*mut c_void, u32, *mut PropertyKey) -> i32,
    get_value:
        unsafe extern "system" fn(*mut c_void, *const PropertyKey, *mut RawPropVariant) -> i32,
}

#[repr(C)]
struct IAudioClientVtbl {
    base: IUnknownVtbl,
    initialize: unsafe extern "system" fn(
        *mut c_void,
        u32,
        u32,
        i64,
        i64,
        *const RawWaveFormatEx,
        *const Guid,
    ) -> i32,
    get_buffer_size: unsafe extern "system" fn(*mut c_void, *mut u32) -> i32,
    get_stream_latency: unsafe extern "system" fn(*mut c_void, *mut i64) -> i32,
    get_current_padding: unsafe extern "system" fn(*mut c_void, *mut u32) -> i32,
    is_format_supported: unsafe extern "system" fn(
        *mut c_void,
        u32,
        *const RawWaveFormatEx,
        *mut *mut RawWaveFormatEx,
    ) -> i32,
    get_mix_format: unsafe extern "system" fn(*mut c_void, *mut *mut RawWaveFormatEx) -> i32,
    get_device_period: unsafe extern "system" fn(*mut c_void, *mut i64, *mut i64) -> i32,
    start: unsafe extern "system" fn(*mut c_void) -> i32,
    stop: unsafe extern "system" fn(*mut c_void) -> i32,
    reset: unsafe extern "system" fn(*mut c_void) -> i32,
    set_event_handle: unsafe extern "system" fn(*mut c_void, isize) -> i32,
    get_service: unsafe extern "system" fn(*mut c_void, *const Guid, *mut *mut c_void) -> i32,
}

#[repr(C)]
struct IAudioRenderClientVtbl {
    base: IUnknownVtbl,
    get_buffer: unsafe extern "system" fn(*mut c_void, u32, *mut *mut u8) -> i32,
    release_buffer: unsafe extern "system" fn(*mut c_void, u32, u32) -> i32,
}

struct ComPtr<V> {
    ptr: NonNull<c_void>,
    _vtbl: std::marker::PhantomData<*const V>,
}

impl<V> ComPtr<V> {
    unsafe fn from_raw(raw: *mut c_void) -> Option<Self> {
        NonNull::new(raw).map(|ptr| Self {
            ptr,
            _vtbl: std::marker::PhantomData,
        })
    }

    fn as_raw(&self) -> *mut c_void {
        self.ptr.as_ptr()
    }

    unsafe fn vtbl(&self) -> &V {
        unsafe { &*(*(self.ptr.as_ptr() as *const *const V)) }
    }
}

impl<V> Drop for ComPtr<V> {
    fn drop(&mut self) {
        unsafe {
            let unk = &*(*(self.ptr.as_ptr() as *const *const IUnknownVtbl));
            (unk.release)(self.ptr.as_ptr());
        }
    }
}

#[inline]
fn hresult_ok(hr: i32) -> bool {
    hr >= 0
}

fn is_dualsense_endpoint_name(name: &str) -> bool {
    name.contains("DualSense") || name.contains("Wireless Controller")
}

unsafe fn wide_ptr_to_string(p: *const u16) -> String {
    if p.is_null() {
        return String::new();
    }
    let mut len = 0usize;
    while len < 512 && unsafe { *p.add(len) } != 0 {
        len += 1;
    }
    String::from_utf16_lossy(unsafe { std::slice::from_raw_parts(p, len) })
}

unsafe fn find_dualsense_device() -> Option<(ComPtr<IMMDeviceVtbl>, String)> {
    let mut enum_raw: *mut c_void = ptr::null_mut();
    let hr = unsafe {
        CoCreateInstance(
            &CLSID_MM_DEVICE_ENUMERATOR,
            ptr::null_mut(),
            CLSCTX_ALL,
            &IID_IMM_DEVICE_ENUMERATOR,
            &mut enum_raw,
        )
    };
    if !hresult_ok(hr) {
        return None;
    }
    let enumerator = unsafe { ComPtr::<IMMDeviceEnumeratorVtbl>::from_raw(enum_raw) }?;

    let mut list_raw: *mut c_void = ptr::null_mut();
    let hr = unsafe {
        (enumerator.vtbl().enum_audio_endpoints)(
            enumerator.as_raw(),
            E_RENDER,
            DEVICE_STATE_ACTIVE,
            &mut list_raw,
        )
    };
    if !hresult_ok(hr) {
        return None;
    }
    let list = unsafe { ComPtr::<IMMDeviceCollectionVtbl>::from_raw(list_raw) }?;

    let mut count = 0u32;
    if !hresult_ok(unsafe { (list.vtbl().get_count)(list.as_raw(), &mut count) }) {
        return None;
    }

    for idx in 0..count {
        let mut dev_raw: *mut c_void = ptr::null_mut();
        if !hresult_ok(unsafe { (list.vtbl().item)(list.as_raw(), idx, &mut dev_raw) }) {
            continue;
        }
        let Some(dev) = (unsafe { ComPtr::<IMMDeviceVtbl>::from_raw(dev_raw) }) else {
            continue;
        };

        let mut store_raw: *mut c_void = ptr::null_mut();
        if !hresult_ok(unsafe {
            (dev.vtbl().open_property_store)(dev.as_raw(), STGM_READ, &mut store_raw)
        }) {
            continue;
        }
        let Some(store) = (unsafe { ComPtr::<IPropertyStoreVtbl>::from_raw(store_raw) }) else {
            continue;
        };

        let mut pv = RawPropVariant {
            vt: 0,
            r1: 0,
            r2: 0,
            r3: 0,
            val: 0,
            extra: 0,
        };
        if !hresult_ok(unsafe {
            (store.vtbl().get_value)(store.as_raw(), &PKEY_DEVICE_FRIENDLY_NAME, &mut pv)
        }) {
            continue;
        }
        let name = if pv.vt == VT_LPWSTR && pv.val != 0 {
            unsafe { wide_ptr_to_string(pv.val as *const u16) }
        } else {
            String::new()
        };
        unsafe {
            let _ = PropVariantClear(&mut pv);
        }
        if !is_dualsense_endpoint_name(&name) {
            continue;
        }

        // Probe mix format to ensure this is the 4-channel USB DualSense endpoint.
        let mut client_raw: *mut c_void = ptr::null_mut();
        if !hresult_ok(unsafe {
            (dev.vtbl().activate)(
                dev.as_raw(),
                &IID_I_AUDIO_CLIENT,
                CLSCTX_ALL,
                ptr::null(),
                &mut client_raw,
            )
        }) {
            continue;
        }
        let Some(client) = (unsafe { ComPtr::<IAudioClientVtbl>::from_raw(client_raw) }) else {
            continue;
        };
        let mut fmt: *mut RawWaveFormatEx = ptr::null_mut();
        let hr = unsafe { (client.vtbl().get_mix_format)(client.as_raw(), &mut fmt) };
        if !hresult_ok(hr) || fmt.is_null() {
            continue;
        }
        let channels = unsafe { (*fmt).n_channels };
        unsafe { CoTaskMemFree(fmt.cast()) };
        if channels == 4 {
            return Some((dev, name));
        }
    }
    None
}

// ============================================================================
// Interleaving Helpers (Channels 1 & 2 Silent, Channels 3 & 4 Haptic Actuators)
// ============================================================================

/// Writes stereo `[left, right]` actuator samples into channels 3 & 4 of an interleaved
/// `channels`-channel `f32` buffer, leaving channels 1 & 2 strictly silent (`0.0`).
pub fn interleave_f32(frames: &[[f32; 2]], channels: usize, out: &mut [f32]) {
    out.fill(0.0);
    if channels < 4 {
        return;
    }
    for (src, dst) in frames.iter().zip(out.chunks_exact_mut(channels)) {
        dst[2] = src[0].clamp(-0.98, 0.98);
        dst[3] = src[1].clamp(-0.98, 0.98);
    }
}

/// Writes stereo `[left, right]` actuator samples into channels 3 & 4 of an interleaved
/// `channels`-channel `i16` buffer, leaving channels 1 & 2 strictly silent (`0`).
pub fn interleave_i16(frames: &[[f32; 2]], channels: usize, out: &mut [i16]) {
    out.fill(0);
    if channels < 4 {
        return;
    }
    for (src, dst) in frames.iter().zip(out.chunks_exact_mut(channels)) {
        dst[2] = (src[0].clamp(-0.98, 0.98) * 32767.0) as i16;
        dst[3] = (src[1].clamp(-0.98, 0.98) * 32767.0) as i16;
    }
}

// ============================================================================
// Rhythmic DualSense Voice-Coil Haptic Synthesizer for Intimacy Scenes
// ============================================================================

pub struct HapticSynth {
    sample_rate: f32,
    env: f32,
    speed_smooth: f32,
    intensity_smooth: f32,

    cadence_phase: f32,
    pan_phase: f32,
    fund_phase: f32,
    harm_phase: f32,

    start_t: f32,
    last_start_gen: u32,
    stage_t: f32,
    last_stage_gen: u32,
    impact_t: f32,
    impact_strength: f32,
    impact_side: f32,
    last_impact_gen: u32,
    accent_t: f32,
    accent_strength: f32,
    last_accent_gen: u32,
}

impl HapticSynth {
    pub fn new(sample_rate: u32) -> Self {
        Self {
            sample_rate: sample_rate.max(8_000) as f32,
            env: 0.0,
            speed_smooth: 1.0,
            intensity_smooth: 0.5,
            cadence_phase: 0.0,
            pan_phase: 0.0,
            fund_phase: 0.0,
            harm_phase: 0.0,
            start_t: 10.0,
            last_start_gen: 0,
            stage_t: 0.0,
            last_stage_gen: 0,
            impact_t: 0.0,
            impact_strength: 0.0,
            impact_side: 1.0,
            last_impact_gen: 0,
            accent_t: 0.0,
            accent_strength: 0.0,
            last_accent_gen: 0,
        }
    }

    #[inline]
    pub fn is_quiet(&self) -> bool {
        self.env < 1e-4
            && self.stage_t <= 0.0
            && self.impact_t <= 0.0
            && self.accent_t <= 0.0
            && self.start_t >= 0.45
    }

    #[allow(clippy::too_many_arguments)]
    pub fn render_into(
        &mut self,
        out: &mut [[f32; 2]],
        active: bool,
        muted: bool,
        speed: f32,
        intensity: f32,
        blending: bool,
        gain: f32,
        start_gen: u32,
        stage_gen: u32,
        impact_gen: u32,
        impact_strength: f32,
        accent_gen: u32,
        accent_strength: f32,
    ) {
        if start_gen != self.last_start_gen {
            self.last_start_gen = start_gen;
            self.start_t = 0.0;
            self.cadence_phase = 0.0;
        }
        if stage_gen != self.last_stage_gen {
            self.last_stage_gen = stage_gen;
            self.stage_t = 0.14;
        }
        if impact_gen != self.last_impact_gen {
            self.last_impact_gen = impact_gen;
            self.impact_t = 0.115;
            self.impact_strength = impact_strength.clamp(0.2, 1.0);
            self.impact_side = -self.impact_side;
        }
        if accent_gen != self.last_accent_gen {
            self.last_accent_gen = accent_gen;
            self.accent_t = 0.18;
            self.accent_strength = accent_strength.clamp(0.2, 1.0);
        }

        let dt = 1.0 / self.sample_rate;
        let tau = std::f32::consts::TAU;
        let pi = std::f32::consts::PI;

        let target_env = if active && !muted && gain > 0.001 {
            gain
        } else {
            0.0
        };
        let env_slew = (dt * 18.0).min(1.0);
        let speed_clamped = speed.clamp(0.25, 3.0);
        let intensity_clamped = intensity.clamp(0.0, 1.0);

        for frame in out.iter_mut() {
            self.env += (target_env - self.env) * env_slew;
            if self.env < 1e-5
                && self.stage_t <= 0.0
                && self.impact_t <= 0.0
                && self.accent_t <= 0.0
            {
                *frame = [0.0, 0.0];
                continue;
            }

            self.speed_smooth += (speed_clamped - self.speed_smooth) * (dt * 10.0).min(1.0);
            self.intensity_smooth +=
                (intensity_clamped - self.intensity_smooth) * (dt * 8.0).min(1.0);

            let mut left = 0.0f32;
            let mut right = 0.0f32;

            // Warm rhythmic body-contact pulse synced to scene speed & stage intensity.
            let cadence_hz = 1.15 * self.speed_smooth * (0.90 + 0.25 * self.intensity_smooth);
            self.cadence_phase = (self.cadence_phase + cadence_hz * dt).fract();
            self.pan_phase = (self.pan_phase + (cadence_hz * 0.5) * dt).fract();

            // Smooth raised-cosine heartbeat/thrust pulse with gentle secondary ebb.
            let beat_main = (0.5 - 0.5 * (self.cadence_phase * tau).cos()).powf(1.6);
            let beat_sub = (0.5 - 0.5 * ((self.cadence_phase * 2.0) * tau).cos()).powf(2.2) * 0.25;
            let pulse_env = (beat_main + beat_sub).min(1.0);

            let blend_duck = if blending { 0.65 } else { 1.0 };
            let fund_hz = 48.0 + 24.0 * self.intensity_smooth;
            let harm_hz = fund_hz * 1.5;
            self.fund_phase = (self.fund_phase + fund_hz * dt).fract();
            self.harm_phase = (self.harm_phase + harm_hz * dt).fract();

            let carrier = (self.fund_phase * tau).sin() * 0.78
                + (self.harm_phase * tau).sin() * 0.22;
            let base_amp = (0.18 + 0.34 * self.intensity_smooth) * pulse_env * blend_duck;
            let body = carrier * base_amp;

            // Gentle L/R breathing pan across the two grips.
            let pan = (self.pan_phase * tau).sin() * 0.22;
            let w_l = (0.95 - pan).clamp(0.65, 1.15);
            let w_r = (0.95 + pan).clamp(0.65, 1.15);
            left += body * w_l;
            right += body * w_r;

            // Soft scene-start tactile swell across both grips (450 ms).
            if self.start_t < 0.45 {
                let u = self.start_t / 0.45;
                self.start_t += dt;
                let swell_env = (u * pi).sin().powf(0.85);
                let swell = ((u * 0.45) * 62.0 * tau).sin() * swell_env * 0.42;
                left += swell;
                right += swell;
            }

            // Crisp soft confirmation pulse on stage or pack switch (140 ms).
            if self.stage_t > 0.0 {
                let u = 1.0 - (self.stage_t / 0.14);
                let pulse = (u * pi).sin() * ((u * 0.14) * 76.0 * tau).sin() * 0.45;
                left += pulse * 0.90;
                right += pulse;
                self.stage_t = (self.stage_t - dt).max(0.0);
            }

            // Real animation-synced pelvis/body thrust impact transient (115 ms deep tactile thump).
            if self.impact_t > 0.0 {
                let t = 0.115 - self.impact_t;
                let u = (t / 0.115).clamp(0.0, 1.0);
                let env_imp = (u * 8.0).min(1.0) * (-u * 4.2).exp();
                let thump = (t * 50.0 * tau).sin() * 0.72 + (t * 88.0 * tau).sin() * 0.28;
                let amp = thump * env_imp * 0.72 * self.impact_strength;
                let bal_l = 1.0 + 0.10 * self.impact_side;
                let bal_r = 1.0 - 0.10 * self.impact_side;
                left += amp * bal_l;
                right += amp * bal_r;
                self.impact_t = (self.impact_t - dt).max(0.0);
            }

            let mut out_l = left * self.env;
            let mut out_r = right * self.env;

            // Standalone warm confirmation pulse (e.g., Flirt accepted) scaled directly by gain.
            if self.accent_t > 0.0 && gain > 0.001 {
                let t = 0.18 - self.accent_t;
                let u = (t / 0.18).clamp(0.0, 1.0);
                let dbl = (u * pi).sin().powf(0.8) * (0.65 + 0.35 * (u * 2.0 * pi).sin().abs());
                let wave = (t * 68.0 * tau).sin() * dbl * 0.55 * self.accent_strength * gain;
                out_l += wave * 0.95;
                out_r += wave;
                self.accent_t = (self.accent_t - dt).max(0.0);
            }

            frame[0] = out_l.clamp(-0.92, 0.92);
            frame[1] = out_r.clamp(-0.92, 0.92);
        }
    }
}

// ============================================================================
// WASAPI Shared-Mode Playback Loop
// ============================================================================

#[derive(Clone, Copy)]
enum SampleKind {
    F32,
    I16,
}

unsafe fn play_on_device(device: &ComPtr<IMMDeviceVtbl>, name: &str) -> Result<(), i32> {
    let mut client_raw: *mut c_void = ptr::null_mut();
    let hr = unsafe {
        (device.vtbl().activate)(
            device.as_raw(),
            &IID_I_AUDIO_CLIENT,
            CLSCTX_ALL,
            ptr::null(),
            &mut client_raw,
        )
    };
    if !hresult_ok(hr) {
        return Err(hr);
    }
    let client = unsafe { ComPtr::<IAudioClientVtbl>::from_raw(client_raw) }.ok_or(-1)?;

    let mut fmt_ptr: *mut RawWaveFormatEx = ptr::null_mut();
    let hr = unsafe { (client.vtbl().get_mix_format)(client.as_raw(), &mut fmt_ptr) };
    if !hresult_ok(hr) || fmt_ptr.is_null() {
        return Err(hr);
    }

    let f = unsafe { *fmt_ptr };
    let is_float = f.w_format_tag == WAVE_FORMAT_IEEE_FLOAT
        || (f.w_format_tag == WAVE_FORMAT_EXTENSIBLE && f.cb_size >= 22 && unsafe {
            let sub = (fmt_ptr as *const u8)
                .add(24)
                .cast::<Guid>()
                .read_unaligned();
            sub == KSDATAFORMAT_SUBTYPE_IEEE_FLOAT
        });
    let sample_kind = if is_float && f.w_bits_per_sample == 32 {
        Some(SampleKind::F32)
    } else if !is_float && f.w_format_tag == WAVE_FORMAT_PCM && f.w_bits_per_sample == 16 {
        Some(SampleKind::I16)
    } else {
        None
    };

    let init_hr = if sample_kind.is_some() && f.n_channels == 4 {
        unsafe {
            (client.vtbl().initialize)(
                client.as_raw(),
                AUDCLNT_SHAREMODE_SHARED,
                0,
                BUFFER_HNS,
                0,
                fmt_ptr,
                ptr::null(),
            )
        }
    } else {
        -1
    };
    unsafe { CoTaskMemFree(fmt_ptr.cast()) };

    let Some(sample_kind) = sample_kind else {
        tracing::warn!(
            "intimacy[haptics]: unsupported mix format on '{name}' (tag={}, bits={}, ch={})",
            f.w_format_tag,
            f.w_bits_per_sample,
            f.n_channels
        );
        return Ok(());
    };
    if !hresult_ok(init_hr) {
        return Err(init_hr);
    }

    let mut buf_frames = 0u32;
    let hr = unsafe { (client.vtbl().get_buffer_size)(client.as_raw(), &mut buf_frames) };
    if !hresult_ok(hr) || buf_frames == 0 {
        return Err(hr);
    }

    let mut render_raw: *mut c_void = ptr::null_mut();
    let hr = unsafe {
        (client.vtbl().get_service)(
            client.as_raw(),
            &IID_I_AUDIO_RENDER_CLIENT,
            &mut render_raw,
        )
    };
    if !hresult_ok(hr) {
        return Err(hr);
    }
    let render =
        unsafe { ComPtr::<IAudioRenderClientVtbl>::from_raw(render_raw) }.ok_or(-1)?;

    let hr = unsafe { (client.vtbl().start)(client.as_raw()) };
    if !hresult_ok(hr) {
        return Err(hr);
    }

    USB_CONNECTED.store(true, Ordering::Release);
    tracing::info!(
        "intimacy[haptics]: connected DualSense USB HD haptics ('{name}', ch={}, rate={} Hz, bits={}, buf={buf_frames})",
        f.n_channels,
        f.n_samples_per_sec,
        f.w_bits_per_sample
    );

    let channels = usize::from(f.n_channels);
    let target_frames = ((f.n_samples_per_sec / 1000) * 24).clamp(256, buf_frames);
    let mut stereo = vec![[0.0f32; 2]; buf_frames as usize];
    let mut synth = HapticSynth::new(f.n_samples_per_sec);

    loop {
        let active = ACTIVE.load(Ordering::Acquire);
        let muted = MUTED.load(Ordering::Acquire);
        let blending = BLENDING.load(Ordering::Acquire);
        let speed = f32::from_bits(SPEED_BITS.load(Ordering::Acquire));
        let intensity = f32::from_bits(INTENSITY_BITS.load(Ordering::Acquire));
        let gain = f32::from_bits(GAIN_BITS.load(Ordering::Acquire));
        let start_gen = START_GEN.load(Ordering::Acquire);
        let stage_gen = STAGE_GEN.load(Ordering::Acquire);
        let impact_gen = IMPACT_GEN.load(Ordering::Acquire);
        let impact_strength = f32::from_bits(IMPACT_STRENGTH_BITS.load(Ordering::Acquire));
        let accent_gen = ACCENT_GEN.load(Ordering::Acquire);
        let accent_strength = f32::from_bits(ACCENT_STRENGTH_BITS.load(Ordering::Acquire));

        let has_pending_accent = accent_gen != synth.last_accent_gen && gain > 0.001;
        let want_idle_sleep =
            (!active || muted || gain <= 0.001) && !has_pending_accent && synth.is_quiet();
        thread::sleep(Duration::from_millis(if want_idle_sleep { 12 } else { 3 }));

        let mut padding = 0u32;
        let hr = unsafe { (client.vtbl().get_current_padding)(client.as_raw(), &mut padding) };
        if !hresult_ok(hr) {
            return Err(hr);
        }
        if padding >= target_frames {
            continue;
        }
        let want = (target_frames - padding) as usize;
        if want == 0 {
            continue;
        }

        let mut data_ptr: *mut u8 = ptr::null_mut();
        let hr = unsafe {
            (render.vtbl().get_buffer)(render.as_raw(), want as u32, &mut data_ptr)
        };
        if !hresult_ok(hr) || data_ptr.is_null() {
            return Err(hr);
        }

        synth.render_into(
            &mut stereo[..want],
            active,
            muted,
            speed,
            intensity,
            blending,
            gain,
            start_gen,
            stage_gen,
            impact_gen,
            impact_strength,
            accent_gen,
            accent_strength,
        );

        let silent =
            (!active || muted || gain <= 0.001) && !has_pending_accent && synth.is_quiet();
        match sample_kind {
            SampleKind::F32 => {
                let dst = unsafe {
                    std::slice::from_raw_parts_mut(data_ptr.cast::<f32>(), want * channels)
                };
                if silent {
                    dst.fill(0.0);
                } else {
                    interleave_f32(&stereo[..want], channels, dst);
                }
            }
            SampleKind::I16 => {
                let dst = unsafe {
                    std::slice::from_raw_parts_mut(data_ptr.cast::<i16>(), want * channels)
                };
                if silent {
                    dst.fill(0);
                } else {
                    interleave_i16(&stereo[..want], channels, dst);
                }
            }
        }

        let flags = if silent { AUDCLNT_BUFFERFLAGS_SILENT } else { 0 };
        let hr = unsafe { (render.vtbl().release_buffer)(render.as_raw(), want as u32, flags) };
        if !hresult_ok(hr) {
            return Err(hr);
        }
    }
}

fn haptics_thread_main() {
    let hr = unsafe { CoInitializeEx(ptr::null(), COINIT_MULTITHREADED) };
    if !hresult_ok(hr) && hr != -2147417850 {
        tracing::warn!("intimacy[haptics]: CoInitializeEx failed hr=0x{hr:08X}; USB haptics disabled");
        return;
    }

    let mut logged_missing = false;
    loop {
        if let Some((device, name)) = unsafe { find_dualsense_device() } {
            logged_missing = false;
            let res = unsafe { play_on_device(&device, &name) };
            USB_CONNECTED.store(false, Ordering::Release);
            if let Err(hr) = res {
                tracing::info!(
                    "intimacy[haptics]: DualSense USB endpoint stopped (hr=0x{hr:08X}); retrying in 3s"
                );
            }
        } else {
            USB_CONNECTED.store(false, Ordering::Release);
            if !logged_missing {
                logged_missing = true;
                tracing::info!(
                    "intimacy[haptics]: no 4-channel DualSense USB endpoint detected (connect DualSense by USB for HD haptics)"
                );
            }
        }
        thread::sleep(Duration::from_secs(3));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn interleave_leaves_speaker_channels_silent_and_writes_actuators() {
        let frames = [[0.5, -0.25], [2.0, -2.0]];
        let mut out_f32 = [99.0f32; 8];
        interleave_f32(&frames, 4, &mut out_f32);
        assert_eq!(out_f32[0], 0.0);
        assert_eq!(out_f32[1], 0.0);
        assert_eq!(out_f32[2], 0.5);
        assert_eq!(out_f32[3], -0.25);
        assert_eq!(out_f32[4], 0.0);
        assert_eq!(out_f32[5], 0.0);
        assert_eq!(out_f32[6], 0.98);
        assert_eq!(out_f32[7], -0.98);

        let mut out_i16 = [123i16; 8];
        interleave_i16(&frames, 4, &mut out_i16);
        assert_eq!(out_i16[0], 0);
        assert_eq!(out_i16[1], 0);
        assert!(out_i16[2] > 16000);
        assert!(out_i16[3] < -8000);
        assert_eq!(out_i16[4], 0);
        assert_eq!(out_i16[5], 0);
    }

    #[test]
    fn synth_produces_rhythmic_waveforms_and_silence_when_paused() {
        let mut synth = HapticSynth::new(48_000);
        let mut buf = [[0.0f32; 2]; 256];

        // Inactive stays silent.
        synth.render_into(&mut buf, false, true, 1.0, 0.5, false, 0.8, 0, 0, 0, 0.0, 0, 0.0);
        assert!(buf.iter().all(|f| f[0] == 0.0 && f[1] == 0.0));

        // Standalone accent pulse plays even while no scene is active.
        let mut accent_peak = 0.0f32;
        for _ in 0..40 {
            synth.render_into(&mut buf, false, true, 1.0, 0.5, false, 0.8, 0, 0, 0, 0.0, 1, 0.7);
            for f in &buf {
                accent_peak = accent_peak.max(f[0].abs()).max(f[1].abs());
            }
        }
        assert!(accent_peak > 0.1, "expected standalone accent pulse, got {accent_peak}");

        // Active scene + pelvis impact thump emits bounded non-zero waveforms on both grips.
        let mut peak = 0.0f32;
        for _ in 0..180 {
            synth.render_into(&mut buf, true, false, 1.2, 0.75, false, 0.8, 1, 1, 1, 0.85, 1, 0.7);
            for f in &buf {
                assert!(f[0].abs() <= 0.95 && f[1].abs() <= 0.95);
                peak = peak.max(f[0].abs()).max(f[1].abs());
            }
        }
        assert!(peak > 0.20, "expected audible actuator wave, got peak={peak}");
    }

    #[test]
    fn pelvis_impact_tracker_fires_once_at_each_thrust_bottom_out() {
        let mut tracker = PelvisImpactTracker::new();
        // Initial frame establishes baseline.
        assert_eq!(tracker.step(0.42, 0.033, 1000), None);
        // Closing together rapidly (thrusting in).
        assert_eq!(tracker.step(0.38, 0.033, 1033), None);
        assert_eq!(tracker.step(0.32, 0.033, 1066), None);
        assert_eq!(tracker.step(0.26, 0.033, 1099), None);
        // Bottom out & reverse -> fires real impact impulse!
        let imp = tracker.step(0.28, 0.033, 1132);
        assert!(imp.is_some_and(|s| s >= 0.5), "expected impact impulse, got {imp:?}");
        // Pulling back does not re-fire.
        assert_eq!(tracker.step(0.35, 0.033, 1165), None);
        assert_eq!(tracker.step(0.41, 0.033, 1198), None);
        // Next thrust after cooldown fires again.
        assert_eq!(tracker.step(0.34, 0.033, 1260), None);
        assert_eq!(tracker.step(0.27, 0.033, 1293), None);
        assert!(tracker.step(0.29, 0.033, 1326).is_some());
    }
}
