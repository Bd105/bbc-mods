//! DualSense USB 4-channel WASAPI HD Haptic Feedback synthesizer (`chainsaw-haptics` thread).
//!
//! Plays physically modeled 48 kHz stereo voice-coil actuator waveforms directly on channels 3 & 4
//! (`o[2]` = left grip / front handle, `o[3]` = right grip / rear motor & throttle) of Windows'
//! `"Speakers (DualSense Wireless Controller)"` 4-channel USB audio endpoint in shared mode,
//! while keeping channels 1 & 2 (pad speaker) strictly silent.
//!
//! Because WASAPI shared mode mixes cleanly across threads, this runs alongside Vodka/Larp's own
//! `PadHaptics` forwarder with zero hook conflicts and zero new crate dependencies.

use std::ffi::c_void;
use std::ptr::{self, NonNull};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::thread;
use std::time::Duration;

use windows_sys::Win32::System::Com::CoTaskMemFree;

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

// Lock-free shared state updated by `chainsaw.rs` every gameplay tick.
static STARTED: AtomicBool = AtomicBool::new(false);
static ACTIVE: AtomicBool = AtomicBool::new(false);
static MUTED: AtomicBool = AtomicBool::new(true);
static USB_CONNECTED: AtomicBool = AtomicBool::new(false);
static TARGET_THROTTLE_BITS: AtomicU32 = AtomicU32::new(0);
static SWEEP_PAN_BITS: AtomicU32 = AtomicU32::new(0);
static GAIN_BITS: AtomicU32 = AtomicU32::new(0x3F4C_CCCD); // 0.80f32 (Medium default)
static CONTACT_MODE: AtomicU32 = AtomicU32::new(0);
static PULL_GEN: AtomicU32 = AtomicU32::new(0);
static SEVER_GEN: AtomicU32 = AtomicU32::new(0);

pub fn ensure_started() {
    if STARTED.swap(true, Ordering::AcqRel) {
        return;
    }
    if let Err(e) = thread::Builder::new()
        .name("chainsaw-haptics".into())
        .spawn(haptics_thread_main)
    {
        STARTED.store(false, Ordering::Release);
        tracing::warn!("chainsaw[haptics]: failed to spawn thread: {e}");
    }
}

pub fn trigger_pull_start() {
    ensure_started();
    ACTIVE.store(true, Ordering::Release);
    MUTED.store(false, Ordering::Release);
    PULL_GEN.fetch_add(1, Ordering::AcqRel);
}

pub fn trigger_sever_kick() {
    SEVER_GEN.fetch_add(1, Ordering::AcqRel);
}

pub fn set_state(active: bool, paused: bool, throttle: f32, contact_mode: u32, sweep_pan: f32) {
    ACTIVE.store(active, Ordering::Release);
    MUTED.store(paused || !active, Ordering::Release);
    TARGET_THROTTLE_BITS.store(throttle.clamp(0.0, 1.0).to_bits(), Ordering::Release);
    CONTACT_MODE.store(contact_mode.min(2), Ordering::Release);
    SWEEP_PAN_BITS.store(sweep_pan.clamp(-1.0, 1.0).to_bits(), Ordering::Release);
}

pub fn set_gain(gain: f32) {
    let clamped = if gain.is_finite() {
        gain.clamp(0.0, 1.5)
    } else {
        0.0
    };
    GAIN_BITS.store(clamped.to_bits(), Ordering::Release);
}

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
// Physically Modeled DualSense Voice-Coil Haptic Synthesizer
// ============================================================================

pub struct HapticSynth {
    sample_rate: f32,
    rpm: f32,
    env: f32,
    load_sag: f32,
    pan_smooth: f32,

    pulse_phase: f32,
    fund_phase: f32,
    harm_phase: f32,
    chain_phase: f32,
    metal_phase: f32,

    pull_t: f32,
    last_pull_gen: u32,
    sever_t: f32,
    last_sever_gen: u32,

    rng: u32,
    grit_lp: f32,
}

impl HapticSynth {
    pub fn new(sample_rate: u32) -> Self {
        Self {
            sample_rate: sample_rate.max(8_000) as f32,
            rpm: 0.0,
            env: 0.0,
            load_sag: 0.0,
            pan_smooth: 0.0,
            pulse_phase: 0.0,
            fund_phase: 0.0,
            harm_phase: 0.0,
            chain_phase: 0.0,
            metal_phase: 0.0,
            pull_t: 10.0,
            last_pull_gen: 0,
            sever_t: 0.0,
            last_sever_gen: 0,
            rng: 0x1357_9BDF,
            grit_lp: 0.0,
        }
    }

    #[inline]
    fn next_noise(&mut self) -> f32 {
        let mut x = self.rng;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.rng = x;
        ((x >> 8) as f32 / 8_388_608.0) - 1.0
    }

    #[inline]
    pub fn is_quiet(&self) -> bool {
        self.env < 1e-4 && self.sever_t <= 0.0
    }

    pub fn render_into(
        &mut self,
        out: &mut [[f32; 2]],
        active: bool,
        muted: bool,
        target_thr: f32,
        contact: u32,
        sweep_pan: f32,
        gain: f32,
        pull_gen: u32,
        sever_gen: u32,
    ) {
        if pull_gen != self.last_pull_gen {
            self.last_pull_gen = pull_gen;
            self.pull_t = 0.0;
            self.rpm = 0.0;
            self.load_sag = 0.0;
        }
        if sever_gen != self.last_sever_gen {
            self.last_sever_gen = sever_gen;
            self.sever_t = 0.095;
        }

        let dt = 1.0 / self.sample_rate;
        let tau = std::f32::consts::TAU;
        let pi = std::f32::consts::PI;

        let target_env = if active && !muted && gain > 0.001 {
            gain
        } else {
            0.0
        };
        let env_slew = (dt * 65.0).min(1.0);
        let eff_thr = if active && !muted {
            target_thr.clamp(0.0, 1.0)
        } else {
            0.0
        };
        let target_sag = match contact {
            1 => 0.14,
            2 => 0.20,
            _ => 0.0,
        };
        let pan_slew = (dt * 24.0).min(1.0);
        let lp_alpha = (dt * 950.0).min(1.0);

        for frame in out.iter_mut() {
            self.env += (target_env - self.env) * env_slew;
            if self.env < 1e-5 && self.sever_t <= 0.0 {
                *frame = [0.0, 0.0];
                continue;
            }

            let rpm_slew = if eff_thr > self.rpm {
                dt * 26.0
            } else {
                dt * 11.5
            }
            .min(1.0);
            self.rpm += (eff_thr - self.rpm) * rpm_slew;
            self.load_sag += (target_sag - self.load_sag) * (dt * 32.0).min(1.0);
            self.pan_smooth += (sweep_pan.clamp(-1.0, 1.0) - self.pan_smooth) * pan_slew;

            let mut left = 0.0f32;
            let mut right = 0.0f32;

            if self.pull_t < 0.85 {
                let t = self.pull_t;
                self.pull_t += dt;

                if (0.04..0.48).contains(&t) {
                    // Four crisp starter-cord pawl ratchets across the cord pull.
                    let local = (t - 0.04) / 0.44;
                    let tooth = (local * 4.0).fract();
                    let click_env = (-tooth * 7.5).exp() * (local * pi).sin().max(0.0);
                    let thump = (t * 95.0 * tau).sin() * 0.72 + (t * 190.0 * tau).sin() * 0.28;
                    let ratchet = thump * click_env * 0.65;
                    right += ratchet;
                    left += ratchet * 0.45;
                } else if t >= 0.48 {
                    // Two-stroke ignition bark settling into idle.
                    let u = (t - 0.48) / 0.37;
                    let bark_env = (u * pi).sin().powf(0.75);
                    let freq = 58.0 + 72.0 * (1.0 - u);
                    self.fund_phase = (self.fund_phase + freq * dt).fract();
                    let bark = (self.fund_phase * tau).sin() * 0.75
                        + (self.fund_phase * 2.0 * tau).sin() * 0.25;
                    let amp = bark * bark_env * 0.58;
                    left += amp * 0.72;
                    right += amp;
                }
            }

            // Continuous 2-stroke motor firing + chain-tooth ripple (crossfades smoothly out of pull-start).
            let run_blend = if self.pull_t < 0.65 {
                0.0
            } else if self.pull_t < 0.85 {
                (self.pull_t - 0.65) / 0.20
            } else {
                1.0
            };

            if run_blend > 0.0 {
                let bog = 1.0 - self.load_sag;
                let pulse_hz = (30.0 + 80.0 * self.rpm) * bog;
                let fund_hz = (62.0 + 96.0 * self.rpm) * bog;
                let harm_hz = (124.0 + 136.0 * self.rpm) * bog;
                let chain_hz = (190.0 + 110.0 * self.rpm) * bog;

                self.pulse_phase = (self.pulse_phase + pulse_hz * dt).fract();
                self.fund_phase = (self.fund_phase + fund_hz * dt).fract();
                self.harm_phase = (self.harm_phase + harm_hz * dt).fract();
                self.chain_phase = (self.chain_phase + chain_hz * dt).fract();

                // Asymmetrical 2-stroke combustion pulse envelope.
                let comb = 0.55 + 0.45 * (self.pulse_phase * tau).sin();
                let base_wave = (self.fund_phase * tau).sin() * 0.68
                    + (self.harm_phase * tau).sin() * 0.24
                    + (self.chain_phase * tau).sin() * (0.06 + 0.10 * self.rpm);
                let engine_amp = (0.16 + 0.34 * self.rpm) * run_blend;
                let engine = base_wave * comb * engine_amp;

                // Stereo grip weight: slight right-grip motor bias, panning across grips in WideSweep.
                let pan = self.pan_smooth * 0.34;
                let w_l = (0.86 - pan).clamp(0.45, 1.15);
                let w_r = (1.00 + pan).clamp(0.45, 1.15);
                left += engine * w_l;
                right += engine * w_r;

                if contact == 1 {
                    // Flesh / bone cutting: heavy bogged chug + organic low-pass grit on the front bar.
                    let n = self.next_noise();
                    self.grit_lp += (n - self.grit_lp) * lp_alpha;
                    let bite = (self.fund_phase * tau).sin() * 0.32 + self.grit_lp * 0.46;
                    let bite_amp = 0.30 + 0.45 * self.rpm.max(0.35);
                    left += bite * bite_amp * 1.05;
                    right += bite * bite_amp * 0.85;
                } else if contact == 2 {
                    // Vehicle metal grinding: high-frequency metallic chatter & spark impulses.
                    self.metal_phase =
                        (self.metal_phase + (135.0 + 100.0 * self.rpm) * dt).fract();
                    let n = self.next_noise();
                    let chatter = (self.metal_phase * tau).sin() * 0.42
                        + (self.metal_phase * 1.75 * tau).sin() * 0.25
                        + n * 0.22;
                    let grind_amp = 0.32 + 0.38 * self.rpm.max(0.35);
                    left += chatter * grind_amp * 1.05;
                    right += chatter * grind_amp * 0.88;
                }
            }

            // Dismemberment / decapitation recoil punch layered cleanly on top.
            if self.sever_t > 0.0 {
                let u = 1.0 - (self.sever_t / 0.095);
                let kick_env = (-u * 5.2).exp();
                let kick = ((u * 0.095) * 58.0 * tau).sin() * 0.70
                    + ((u * 0.095) * 132.0 * tau).sin() * 0.30;
                let k = kick * kick_env * 0.72;
                left += k;
                right += k * 0.92;
                self.sever_t = (self.sever_t - dt).max(0.0);
            }

            frame[0] = (left * self.env).clamp(-0.95, 0.95);
            frame[1] = (right * self.env).clamp(-0.95, 0.95);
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
            "chainsaw[haptics]: unsupported mix format on '{name}' (tag={}, bits={}, ch={})",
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
        "chainsaw[haptics]: connected DualSense USB HD haptics ('{name}', ch={}, rate={} Hz, bits={}, buf={buf_frames})",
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
        let thr = f32::from_bits(TARGET_THROTTLE_BITS.load(Ordering::Acquire));
        let contact = CONTACT_MODE.load(Ordering::Acquire);
        let sweep_pan = f32::from_bits(SWEEP_PAN_BITS.load(Ordering::Acquire));
        let gain = f32::from_bits(GAIN_BITS.load(Ordering::Acquire));
        let pull_gen = PULL_GEN.load(Ordering::Acquire);
        let sever_gen = SEVER_GEN.load(Ordering::Acquire);

        let want_idle_sleep = (!active || muted || gain <= 0.001) && synth.is_quiet();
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
            thr,
            contact,
            sweep_pan,
            gain,
            pull_gen,
            sever_gen,
        );

        let silent = (!active || muted || gain <= 0.001) && synth.is_quiet();
        match sample_kind {
            SampleKind::F32 => {
                let dst = unsafe { std::slice::from_raw_parts_mut(data_ptr.cast::<f32>(), want * channels) };
                if silent {
                    dst.fill(0.0);
                } else {
                    interleave_f32(&stereo[..want], channels, dst);
                }
            }
            SampleKind::I16 => {
                let dst = unsafe { std::slice::from_raw_parts_mut(data_ptr.cast::<i16>(), want * channels) };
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
    // S_OK (0), S_FALSE (1), or RPC_E_CHANGED_MODE (0x80010106) if COM already initialized differently.
    if !hresult_ok(hr) && hr != -2147417850 {
        tracing::warn!("chainsaw[haptics]: CoInitializeEx failed hr=0x{hr:08X}; USB haptics disabled");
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
                    "chainsaw[haptics]: DualSense USB endpoint stopped (hr=0x{hr:08X}); retrying in 3s"
                );
            }
        } else {
            USB_CONNECTED.store(false, Ordering::Release);
            if !logged_missing {
                logged_missing = true;
                tracing::info!(
                    "chainsaw[haptics]: no 4-channel DualSense USB endpoint detected (connect DualSense by USB for HD haptics)"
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
    fn synth_states_produce_bounded_waveforms_and_silence_when_paused() {
        let mut synth = HapticSynth::new(48_000);
        let mut buf = [[0.0f32; 2]; 256];

        // Inactive stays silent.
        synth.render_into(&mut buf, false, true, 0.0, 0, 0.0, 0.8, 0, 0);
        assert!(buf.iter().all(|f| f[0] == 0.0 && f[1] == 0.0));

        // Pull-start emits crisp asymmetrical ratchet + ignition bark across the 850ms crank window.
        let mut peak_pull = 0.0f32;
        for _ in 0..150 {
            synth.render_into(&mut buf, true, false, 0.0, 0, 0.0, 0.8, 1, 0);
            for f in &buf {
                peak_pull = peak_pull.max(f[0].abs()).max(f[1].abs());
            }
        }
        assert!(peak_pull > 0.15 && peak_pull <= 0.95, "peak_pull={peak_pull}");

        // Advance past pull-start into rev + flesh contact + sever kick.
        for _ in 0..40 {
            synth.render_into(&mut buf, true, false, 0.9, 1, 0.0, 1.0, 1, 1);
        }
        let peak_flesh = buf
            .iter()
            .fold(0.0f32, |m, f| m.max(f[0].abs()).max(f[1].abs()));
        assert!(peak_flesh > 0.10 && peak_flesh <= 0.95, "peak_flesh={peak_flesh}");

        // Wide sweep panning shifts energy between left and right grips.
        let mut buf_l = [[0.0f32; 2]; 512];
        for _ in 0..20 {
            synth.render_into(&mut buf_l, true, false, 0.9, 0, -1.0, 1.0, 1, 1);
        }
        let energy_l_neg: f32 = buf_l.iter().map(|f| f[0] * f[0]).sum();
        let energy_r_neg: f32 = buf_l.iter().map(|f| f[1] * f[1]).sum();
        assert!(energy_l_neg > energy_r_neg, "expected L > R when sweep_pan=-1");

        let mut buf_r = [[0.0f32; 2]; 512];
        for _ in 0..20 {
            synth.render_into(&mut buf_r, true, false, 0.9, 0, 1.0, 1.0, 1, 1);
        }
        let energy_l_pos: f32 = buf_r.iter().map(|f| f[0] * f[0]).sum();
        let energy_r_pos: f32 = buf_r.iter().map(|f| f[1] * f[1]).sum();
        assert!(energy_r_pos > energy_l_pos, "expected R > L when sweep_pan=+1");
    }
}
