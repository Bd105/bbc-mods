//! DualSense / PlayStation controller input capture and adaptive triggers for Intimacy (VISF).
//!
//! - Hooks `ioPad::Update` (`RVA_PAD_UPDATE_SLOT` `0x065F_1CD0`) and `ioPad::ApplyEffects`
//!   (`RVA_PAD_APPLY_SLOT` `0x065F_1CF0`) via `.rdata` vtable slot chaining (never inline-detouring
//!   `0x00C1_6250`, keeping entry bytes pristine for sibling plugins like `chainsaw.dll`).
//! - Reads full controller state (buttons at `+0x4A8`, triggers at `+0x48`/`+0x4C`, sticks at
//!   `+0x498..+0x4A4`) when XInput reports no connected pad (e.g. DualSense/DualShock over HID).
//! - Synthesizes native `ioEffect` objects using the title's verified `.rdata` vtables (`Off`,
//!   `Feedback`, `Vibration`, `Slope`) and submits them through Vodka/Larp's patched
//!   `RVA_PAD_APPLY_SLOT` hook for scene rhythm, stage transitions, and orbit zoom triggers.

use std::cell::Cell;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering};

use windows_sys::Win32::System::Diagnostics::Debug::ReadProcessMemory;
use windows_sys::Win32::System::Memory::{PAGE_PROTECTION_FLAGS, PAGE_READWRITE, VirtualProtect};
use windows_sys::Win32::System::Threading::GetCurrentProcess;

use crate::gamepad::{
    BTN_A, BTN_B, BTN_BACK, BTN_DPAD_DOWN, BTN_DPAD_LEFT, BTN_DPAD_RIGHT, BTN_DPAD_UP, BTN_LB,
    BTN_LTHUMB, BTN_RB, BTN_RTHUMB, BTN_START, BTN_X, BTN_Y, XInputGamepad,
};
use crate::rva::{
    PAD_BUTTONS_OFF, PAD_CONNECTED_OFF, PAD_CUR_BUTTONS_OFF, PAD_LEFT_STICK_X_OFF,
    PAD_LEFT_STICK_Y_OFF, PAD_LEFT_TRIGGER_OFF, PAD_RIGHT_STICK_X_OFF, PAD_RIGHT_STICK_Y_OFF,
    PAD_RIGHT_TRIGGER_OFF, RVA_EFFECT_VTBL_FEEDBACK, RVA_EFFECT_VTBL_OFF, RVA_EFFECT_VTBL_SLOPE,
    RVA_EFFECT_VTBL_VIBRATION, RVA_PAD_APPLY, RVA_PAD_APPLY_SLOT, RVA_PAD_UPDATE_SLOT,
    is_valid_ptr, rd,
};

static ORIG_PAD_UPDATE: AtomicUsize = AtomicUsize::new(0);
static PREV_APPLY_SLOT: AtomicUsize = AtomicUsize::new(0);
static PS_PAD: AtomicUsize = AtomicUsize::new(0);
static GAME_APPLY_GEN: AtomicU32 = AtomicU32::new(0);
static PAD_HOOK_OK: AtomicBool = AtomicBool::new(false);
static EFFECT_VTBLS_OK: AtomicBool = AtomicBool::new(false);
static LOGGED_PAD_CAPTURE: AtomicBool = AtomicBool::new(false);
static LOGGED_FIRST_INPUT: AtomicBool = AtomicBool::new(false);
static SNAP_CONNECTED: AtomicBool = AtomicBool::new(false);
static SNAP_BUTTONS: AtomicU32 = AtomicU32::new(0);
static LAST_UPDATE_BITS: AtomicU32 = AtomicU32::new(0);
static LATCHED_BUTTON_EDGES: AtomicU32 = AtomicU32::new(0);
static SNAP_TRIGGERS: AtomicU32 = AtomicU32::new(0);
static SNAP_LEFT_STICK: AtomicU32 = AtomicU32::new(0);
static SNAP_RIGHT_STICK: AtomicU32 = AtomicU32::new(0);
static LOGGED_UPDATE_INPUT: AtomicBool = AtomicBool::new(false);
static LAST_STATE: Mutex<(IntimacyTriggerState, u32)> =
    Mutex::new((IntimacyTriggerState::Off, 0));

thread_local! {
    static IN_SYNTHETIC_APPLY: Cell<bool> = const { Cell::new(false) };
}

struct SyntheticApplyGuard(bool);

impl SyntheticApplyGuard {
    fn enter() -> Self {
        let prev = IN_SYNTHETIC_APPLY.with(|flag| {
            let old = flag.get();
            flag.set(true);
            old
        });
        Self(prev)
    }
}

impl Drop for SyntheticApplyGuard {
    fn drop(&mut self) {
        IN_SYNTHETIC_APPLY.with(|flag| flag.set(self.0));
    }
}

#[repr(C)]
struct IoEffect {
    vtable: usize,
    target: u32,
    _pad: u32,
    values: [u8; 16],
}

#[repr(C)]
struct IoEffectList {
    ptrs: *const *const IoEffect,
    count: u32,
}

const TARGET_L2: u32 = 2;
const TARGET_R2: u32 = 3;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IntimacyTriggerState {
    Off,
    OrbitZoom,
    StageTransition,
    ActiveRhythm { tier: u8 },
}

/// Maps live Intimacy scene state into a quantized adaptive-trigger preset so we only
/// re-submit synthetic `ioEffect` lists when state or the title's own `ApplyEffects` tick changes.
pub fn classify_trigger_state(
    scene_active: bool,
    paused: bool,
    triggers_enabled: bool,
    orbit_zoom_active: bool,
    blending: bool,
    speed: f32,
    intensity: f32,
) -> IntimacyTriggerState {
    if !scene_active || paused || !triggers_enabled {
        return IntimacyTriggerState::Off;
    }
    if blending {
        return IntimacyTriggerState::StageTransition;
    }
    if orbit_zoom_active {
        return IntimacyTriggerState::OrbitZoom;
    }
    let drive = (speed * 0.55 + intensity * 0.65).clamp(0.0, 2.5);
    let tier = if drive >= 1.55 {
        2
    } else if drive >= 1.05 {
        1
    } else {
        0
    };
    IntimacyTriggerState::ActiveRhythm { tier }
}

fn safe_read_bytes(addr: usize, buf: &mut [u8]) -> bool {
    if !is_valid_ptr(addr) || buf.is_empty() {
        return false;
    }
    let mut read = 0usize;
    let ok = unsafe {
        ReadProcessMemory(
            GetCurrentProcess(),
            addr as *const _,
            buf.as_mut_ptr().cast(),
            buf.len(),
            &mut read,
        )
    };
    ok != 0 && read == buf.len()
}

fn safe_read<T: Copy>(addr: usize) -> Option<T> {
    if !is_valid_ptr(addr) {
        return None;
    }
    let mut val = std::mem::MaybeUninit::<T>::uninit();
    let mut read = 0usize;
    let ok = unsafe {
        ReadProcessMemory(
            GetCurrentProcess(),
            addr as *const _,
            val.as_mut_ptr().cast(),
            std::mem::size_of::<T>(),
            &mut read,
        )
    };
    if ok != 0 && read == std::mem::size_of::<T>() {
        Some(unsafe { val.assume_init() })
    } else {
        None
    }
}

unsafe fn write_vtable_slot(addr: usize, value: usize) -> Result<(), String> {
    let mut old: PAGE_PROTECTION_FLAGS = 0;
    let size = std::mem::size_of::<usize>();
    if unsafe { VirtualProtect(addr as *const _, size, PAGE_READWRITE, &mut old) } == 0 {
        return Err(format!("VirtualProtect failed at {addr:#x}"));
    }
    unsafe { std::ptr::write_volatile(addr as *mut usize, value) };
    let mut ignored: PAGE_PROTECTION_FLAGS = 0;
    unsafe { VirtualProtect(addr as *const _, size, old, &mut ignored) };
    Ok(())
}

#[inline]
const fn pack_u8_pair(a: u8, b: u8) -> u32 {
    (a as u32) | ((b as u32) << 8)
}

#[inline]
const fn unpack_u8_pair(packed: u32) -> (u8, u8) {
    ((packed & 0xFF) as u8, ((packed >> 8) & 0xFF) as u8)
}

#[inline]
const fn pack_i16_pair(x: i16, y: i16) -> u32 {
    ((x as u16) as u32) | (((y as u16) as u32) << 16)
}

#[inline]
const fn unpack_i16_pair(packed: u32) -> (i16, i16) {
    (
        (packed & 0xFFFF) as u16 as i16,
        ((packed >> 16) & 0xFFFF) as u16 as i16,
    )
}

#[inline]
fn read_trigger_u8(pad: usize, off: usize) -> u8 {
    match unsafe { rd::<f32>(pad + off) } {
        Some(v) if v.is_finite() => {
            let c = v.clamp(0.0, 1.0);
            if c < 0.02 { 0 } else { (c * 255.0).round() as u8 }
        }
        _ => 0,
    }
}

#[inline]
fn read_axis_i16(pad: usize, off: usize, negate: bool) -> i16 {
    match unsafe { rd::<f32>(pad + off) } {
        Some(v) if v.is_finite() => {
            let signed = if negate { -v } else { v }.clamp(-1.0, 1.0);
            (signed * 32767.0).round() as i16
        }
        _ => 0,
    }
}

#[inline]
fn latch_rising_edges(prev_bits: &AtomicU32, latched: &AtomicU32, raw_bits: u32) {
    let prev = prev_bits.swap(raw_bits, Ordering::AcqRel);
    let rising = raw_bits & !prev;
    if rising != 0 {
        latched.fetch_or(rising, Ordering::AcqRel);
    }
}

unsafe extern "win64" fn hook_pad_update(pad: usize, arg2: usize) {
    let orig = ORIG_PAD_UPDATE.load(Ordering::Acquire);
    if orig != 0 {
        let f: unsafe extern "win64" fn(usize, usize) = unsafe { std::mem::transmute(orig) };
        unsafe { f(pad, arg2) };
    }
    if is_valid_ptr(pad) {
        let connected = unsafe { rd::<u8>(pad + PAD_CONNECTED_OFF) }.unwrap_or(0) != 0;
        if connected {
            let raw_4a8 = unsafe { rd::<u32>(pad + PAD_BUTTONS_OFF) }.unwrap_or(0);
            let raw_30 = unsafe { rd::<u32>(pad + PAD_CUR_BUTTONS_OFF) }.unwrap_or(0);
            let raw_bits = raw_4a8 | raw_30;
            let cur_pad = PS_PAD.load(Ordering::Acquire);
            let is_active_pad = cur_pad == 0 || cur_pad == pad || raw_bits != 0;
            if is_active_pad {
                PS_PAD.store(pad, Ordering::Release);
                latch_rising_edges(&LAST_UPDATE_BITS, &LATCHED_BUTTON_EDGES, raw_bits);
                SNAP_BUTTONS.store(raw_bits, Ordering::Release);
                let lt = read_trigger_u8(pad, PAD_LEFT_TRIGGER_OFF);
                let rt = read_trigger_u8(pad, PAD_RIGHT_TRIGGER_OFF);
                SNAP_TRIGGERS.store(pack_u8_pair(lt, rt), Ordering::Release);
                let lx = read_axis_i16(pad, PAD_LEFT_STICK_X_OFF, false);
                let ly = read_axis_i16(pad, PAD_LEFT_STICK_Y_OFF, true);
                SNAP_LEFT_STICK.store(pack_i16_pair(lx, ly), Ordering::Release);
                let rx = read_axis_i16(pad, PAD_RIGHT_STICK_X_OFF, false);
                let ry = read_axis_i16(pad, PAD_RIGHT_STICK_Y_OFF, true);
                SNAP_RIGHT_STICK.store(pack_i16_pair(rx, ry), Ordering::Release);
                SNAP_CONNECTED.store(true, Ordering::Release);
                if !LOGGED_PAD_CAPTURE.swap(true, Ordering::AcqRel) {
                    tracing::info!("intimacy[ds]: captured live ioPad @ {pad:#x} (connected=1)");
                }
                if raw_bits != 0 && !LOGGED_UPDATE_INPUT.swap(true, Ordering::AcqRel) {
                    let xinput = translate_iopad_buttons(raw_bits);
                    tracing::info!(
                        "intimacy[ds]: first ioPad::Update button press observed (pad={pad:#x}, raw4a8={raw_4a8:#x}, raw30={raw_30:#x}, xinput={xinput:#x})"
                    );
                }
            }
        } else if PS_PAD.load(Ordering::Acquire) == pad {
            PS_PAD.store(0, Ordering::Release);
            SNAP_CONNECTED.store(false, Ordering::Release);
            SNAP_BUTTONS.store(0, Ordering::Release);
            LAST_UPDATE_BITS.store(0, Ordering::Release);
            LATCHED_BUTTON_EDGES.store(0, Ordering::Release);
        }
    }
}

unsafe extern "win64" fn hook_pad_apply_slot(pad: usize, list: usize) -> u8 {
    if !IN_SYNTHETIC_APPLY.with(Cell::get) {
        if is_valid_ptr(pad) && PS_PAD.load(Ordering::Acquire) == 0 {
            PS_PAD.store(pad, Ordering::Release);
        }
        GAME_APPLY_GEN.fetch_add(1, Ordering::AcqRel);
    }
    let prev = PREV_APPLY_SLOT.load(Ordering::Acquire);
    if prev != 0 {
        let f: unsafe extern "win64" fn(usize, usize) -> u8 = unsafe { std::mem::transmute(prev) };
        unsafe { f(pad, list) }
    } else {
        0
    }
}

fn verify_effect_vtables(base: usize) -> bool {
    const VTBLS: [(&str, usize, u8); 4] = [
        ("Off", RVA_EFFECT_VTBL_OFF, 2),
        ("Feedback", RVA_EFFECT_VTBL_FEEDBACK, 3),
        ("Vibration", RVA_EFFECT_VTBL_VIBRATION, 5),
        ("Slope", RVA_EFFECT_VTBL_SLOPE, 8),
    ];
    for (name, vtbl_rva, expected_kind) in VTBLS {
        let Some(getter) = safe_read::<usize>(base + vtbl_rva + 8) else {
            tracing::warn!("intimacy[ds]: unreadable vtable[1] for ioEffect::{name} (+{vtbl_rva:#x})");
            return false;
        };
        if getter < base || getter >= base.saturating_add(0x0600_0000) {
            tracing::warn!(
                "intimacy[ds]: ioEffect::{name} getter {getter:#x} outside title .text"
            );
            return false;
        }
        let mut code = [0u8; 6];
        if !safe_read_bytes(getter, &mut code)
            || code != [0xB8, expected_kind, 0x00, 0x00, 0x00, 0xC3]
        {
            tracing::warn!(
                "intimacy[ds]: ioEffect::{name} getter bytes mismatch ({code:02X?})"
            );
            return false;
        }
    }
    true
}

/// Installs `.rdata` vtable slot hooks on `ioPad::Update` (`0x065F_1CD0`) and
/// `ioPad::ApplyEffects` (`0x065F_1CF0`) and verifies `ioEffect` vtables.
/// Returns `(pad_hook_ok, trigger_vtbls_ok)`.
pub fn install_pad_hooks(base: usize) -> (bool, bool) {
    let update_slot = base + RVA_PAD_UPDATE_SLOT;
    let apply_slot = base + RVA_PAD_APPLY_SLOT;

    let Some(orig_update) = safe_read::<usize>(update_slot) else {
        tracing::warn!("intimacy[ds]: unreadable ioPad::Update slot (+{RVA_PAD_UPDATE_SLOT:#x})");
        return (false, false);
    };
    let Some(prev_apply) = safe_read::<usize>(apply_slot) else {
        tracing::warn!("intimacy[ds]: unreadable ioPad::ApplyEffects slot (+{RVA_PAD_APPLY_SLOT:#x})");
        return (false, false);
    };
    if !is_valid_ptr(orig_update) || !is_valid_ptr(prev_apply) {
        tracing::warn!(
            "intimacy[ds]: invalid ioPad vtable slot target (update={orig_update:#x}, apply={prev_apply:#x})"
        );
        return (false, false);
    }

    ORIG_PAD_UPDATE.store(orig_update, Ordering::Release);
    PREV_APPLY_SLOT.store(prev_apply, Ordering::Release);

    if let Err(e) = unsafe { write_vtable_slot(update_slot, hook_pad_update as *const () as usize) } {
        tracing::warn!("intimacy[ds]: failed patching ioPad::Update slot: {e}");
        ORIG_PAD_UPDATE.store(0, Ordering::Release);
        PREV_APPLY_SLOT.store(0, Ordering::Release);
        return (false, false);
    }
    if let Err(e) = unsafe { write_vtable_slot(apply_slot, hook_pad_apply_slot as *const () as usize) } {
        tracing::warn!("intimacy[ds]: failed patching ioPad::ApplyEffects slot: {e}");
        let _ = unsafe { write_vtable_slot(update_slot, orig_update) };
        ORIG_PAD_UPDATE.store(0, Ordering::Release);
        PREV_APPLY_SLOT.store(0, Ordering::Release);
        return (false, false);
    }

    PAD_HOOK_OK.store(true, Ordering::Release);
    let vtbls_ok = verify_effect_vtables(base);
    EFFECT_VTBLS_OK.store(vtbls_ok, Ordering::Release);
    (true, vtbls_ok)
}

/// Translates `ioPad` button bitmask (`[pad + 0x4A8]`, written by `0x14439EEB0`) to XInput `wButtons`.
#[inline]
pub const fn translate_iopad_buttons(bits: u32) -> u16 {
    let mut out = 0u32;
    if bits & (1 << 2) != 0 { out |= BTN_LB; }
    if bits & (1 << 3) != 0 { out |= BTN_RB; }
    if bits & (1 << 4) != 0 { out |= BTN_Y; }
    if bits & (1 << 5) != 0 { out |= BTN_B; }
    if bits & (1 << 6) != 0 { out |= BTN_A; }
    if bits & (1 << 7) != 0 { out |= BTN_X; }
    if bits & (1 << 8) != 0 { out |= BTN_BACK; }
    if bits & (1 << 9) != 0 { out |= BTN_LTHUMB; }
    if bits & (1 << 10) != 0 { out |= BTN_RTHUMB; }
    if bits & (1 << 11) != 0 { out |= BTN_START; }
    if bits & (1 << 12) != 0 { out |= BTN_DPAD_UP; }
    if bits & (1 << 13) != 0 { out |= BTN_DPAD_RIGHT; }
    if bits & (1 << 14) != 0 { out |= BTN_DPAD_DOWN; }
    if bits & (1 << 15) != 0 { out |= BTN_DPAD_LEFT; }
    out as u16
}

/// Discards any rising `ioPad` button edges accumulated while keyboard/mouse input was active.
#[inline]
pub fn drain_latched_edges() {
    LATCHED_BUTTON_EDGES.store(0, Ordering::Release);
}

/// Reads the controller state captured from `ioPad::Update` (plus direct fallback when needed)
/// so PlayStation DualSense / DualShock pads and brief taps between render frames are preserved.
pub fn read_iopad_gamepad(foreground: bool) -> Option<XInputGamepad> {
    let snap_connected = SNAP_CONNECTED.load(Ordering::Acquire);
    let pad = PS_PAD.load(Ordering::Acquire);
    let pad_live = is_valid_ptr(pad)
        && unsafe { rd::<u8>(pad + PAD_CONNECTED_OFF) }.unwrap_or(0) != 0;
    if !snap_connected && !pad_live {
        return None;
    }

    let latched = LATCHED_BUTTON_EDGES.swap(0, Ordering::AcqRel);
    let snap_bits = if snap_connected {
        SNAP_BUTTONS.load(Ordering::Acquire)
    } else {
        0
    };
    let live_bits = if pad_live {
        let raw_4a8 = unsafe { rd::<u32>(pad + PAD_BUTTONS_OFF) }.unwrap_or(0);
        let raw_30 = unsafe { rd::<u32>(pad + PAD_CUR_BUTTONS_OFF) }.unwrap_or(0);
        raw_4a8 | raw_30
    } else {
        0
    };
    let bits = snap_bits | live_bits | latched;
    let buttons = translate_iopad_buttons(bits);
    if bits != 0 && !LOGGED_FIRST_INPUT.swap(true, Ordering::AcqRel) {
        tracing::info!(
            "intimacy[ds]: first ioPad button consumed by poll (raw={bits:#x}, xinput={buttons:#x}, fg={foreground})"
        );
    }

    let (left_trigger, right_trigger, thumb_lx, thumb_ly, thumb_rx, thumb_ry) = if snap_connected {
        let (lt, rt) = unpack_u8_pair(SNAP_TRIGGERS.load(Ordering::Acquire));
        let (lx, ly) = unpack_i16_pair(SNAP_LEFT_STICK.load(Ordering::Acquire));
        let (rx, ry) = unpack_i16_pair(SNAP_RIGHT_STICK.load(Ordering::Acquire));
        (lt, rt, lx, ly, rx, ry)
    } else {
        (
            read_trigger_u8(pad, PAD_LEFT_TRIGGER_OFF),
            read_trigger_u8(pad, PAD_RIGHT_TRIGGER_OFF),
            read_axis_i16(pad, PAD_LEFT_STICK_X_OFF, false),
            read_axis_i16(pad, PAD_LEFT_STICK_Y_OFF, true),
            read_axis_i16(pad, PAD_RIGHT_STICK_X_OFF, false),
            read_axis_i16(pad, PAD_RIGHT_STICK_Y_OFF, true),
        )
    };
    Some(XInputGamepad {
        buttons,
        left_trigger,
        right_trigger,
        thumb_lx,
        thumb_ly,
        thumb_rx,
        thumb_ry,
    })
}

fn make_off(base: usize, target: u32) -> IoEffect {
    IoEffect {
        vtable: base + RVA_EFFECT_VTBL_OFF,
        target,
        _pad: 0,
        values: [0; 16],
    }
}

fn make_feedback(base: usize, target: u32, position: u8, strength: u8) -> IoEffect {
    let mut values = [0u8; 16];
    values[0] = position;
    values[1] = strength;
    IoEffect {
        vtable: base + RVA_EFFECT_VTBL_FEEDBACK,
        target,
        _pad: 0,
        values,
    }
}

fn make_vibration(
    base: usize,
    target: u32,
    position: u8,
    amplitude: u8,
    frequency: u8,
) -> IoEffect {
    let mut values = [0u8; 16];
    values[0] = position;
    values[1] = amplitude;
    values[2] = frequency;
    IoEffect {
        vtable: base + RVA_EFFECT_VTBL_VIBRATION,
        target,
        _pad: 0,
        values,
    }
}

fn make_slope(
    base: usize,
    target: u32,
    start: u8,
    end: u8,
    start_strength: u8,
    end_strength: u8,
) -> IoEffect {
    let mut values = [0u8; 16];
    values[0] = start;
    values[1] = end;
    values[2] = start_strength;
    values[3] = end_strength;
    IoEffect {
        vtable: base + RVA_EFFECT_VTBL_SLOPE,
        target,
        _pad: 0,
        values,
    }
}

fn build_effects(base: usize, state: IntimacyTriggerState) -> (IoEffect, IoEffect) {
    match state {
        IntimacyTriggerState::Off => (make_off(base, TARGET_L2), make_off(base, TARGET_R2)),
        IntimacyTriggerState::OrbitZoom => (
            make_slope(base, TARGET_L2, 1, 8, 1, 3),
            make_slope(base, TARGET_R2, 1, 8, 1, 3),
        ),
        IntimacyTriggerState::StageTransition => (
            make_feedback(base, TARGET_L2, 2, 2),
            make_feedback(base, TARGET_R2, 2, 2),
        ),
        IntimacyTriggerState::ActiveRhythm { tier } => {
            let t = tier.min(2);
            let amp = 2 + t;
            let freq = 10 + t * 5;
            (
                make_vibration(base, TARGET_L2, 2, amp, freq),
                make_vibration(base, TARGET_R2, 2, amp, freq),
            )
        }
    }
}

/// Pushes adaptive trigger effects through Vodka/Larp's chained `RVA_PAD_APPLY_SLOT` hook.
pub fn update_triggers(base: usize, state: IntimacyTriggerState) {
    if !PAD_HOOK_OK.load(Ordering::Acquire)
        || !EFFECT_VTBLS_OK.load(Ordering::Acquire)
        || base == 0
    {
        return;
    }
    let pad = PS_PAD.load(Ordering::Acquire);
    if !is_valid_ptr(pad) {
        return;
    }
    let prev_slot = PREV_APPLY_SLOT.load(Ordering::Acquire);
    if !is_valid_ptr(prev_slot) || prev_slot == base + RVA_PAD_APPLY {
        // No DualSense trigger host hook installed in `RVA_PAD_APPLY_SLOT`.
        return;
    }

    let cur_gen = GAME_APPLY_GEN.load(Ordering::Acquire);
    let Ok(mut last) = LAST_STATE.lock() else {
        return;
    };
    if last.0 == state && (state == IntimacyTriggerState::Off || last.1 == cur_gen) {
        return;
    }
    *last = (state, cur_gen);
    drop(last);

    let (l2_eff, r2_eff) = build_effects(base, state);
    let ptrs: [*const IoEffect; 2] = [&l2_eff, &r2_eff];
    let list = IoEffectList {
        ptrs: ptrs.as_ptr(),
        count: ptrs.len() as u32,
    };

    let _guard = SyntheticApplyGuard::enter();
    let f: unsafe extern "system" fn(usize, *const IoEffectList) -> u8 =
        unsafe { std::mem::transmute(prev_slot) };
    let _ = unsafe { f(pad, &list) };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn io_effect_abi_offsets_match_vodka() {
        assert_eq!(std::mem::offset_of!(IoEffect, vtable), 0);
        assert_eq!(std::mem::offset_of!(IoEffect, target), 8);
        assert_eq!(std::mem::offset_of!(IoEffect, values), 0x10);
        assert_eq!(std::mem::offset_of!(IoEffectList, ptrs), 0);
        assert_eq!(std::mem::offset_of!(IoEffectList, count), 8);
    }

    #[test]
    fn iopad_buttons_translate_all_playstation_and_xbox_bits() {
        let all_bits = (1 << 2)
            | (1 << 3)
            | (1 << 4)
            | (1 << 5)
            | (1 << 6)
            | (1 << 7)
            | (1 << 8)
            | (1 << 9)
            | (1 << 10)
            | (1 << 11)
            | (1 << 12)
            | (1 << 13)
            | (1 << 14)
            | (1 << 15);
        let expected = (BTN_LB
            | BTN_RB
            | BTN_Y
            | BTN_B
            | BTN_A
            | BTN_X
            | BTN_BACK
            | BTN_LTHUMB
            | BTN_RTHUMB
            | BTN_START
            | BTN_DPAD_UP
            | BTN_DPAD_RIGHT
            | BTN_DPAD_DOWN
            | BTN_DPAD_LEFT) as u16;
        assert_eq!(translate_iopad_buttons(all_bits), expected);
        assert_eq!(translate_iopad_buttons(1 << 6), BTN_A as u16);
        assert_eq!(translate_iopad_buttons(1 << 5), BTN_B as u16);
        assert_eq!(translate_iopad_buttons(1 << 7), BTN_X as u16);
        assert_eq!(translate_iopad_buttons(1 << 4), BTN_Y as u16);
        assert_eq!(translate_iopad_buttons(0), 0);
    }

    #[test]
    fn trigger_state_classification_covers_all_intimacy_modes() {
        assert_eq!(
            classify_trigger_state(false, false, true, false, false, 1.0, 1.0),
            IntimacyTriggerState::Off
        );
        assert_eq!(
            classify_trigger_state(true, true, true, false, false, 1.0, 1.0),
            IntimacyTriggerState::Off
        );
        assert_eq!(
            classify_trigger_state(true, false, false, false, false, 1.0, 1.0),
            IntimacyTriggerState::Off
        );
        assert_eq!(
            classify_trigger_state(true, false, true, false, true, 1.0, 0.5),
            IntimacyTriggerState::StageTransition
        );
        assert_eq!(
            classify_trigger_state(true, false, true, true, false, 1.0, 0.5),
            IntimacyTriggerState::OrbitZoom
        );
        assert_eq!(
            classify_trigger_state(true, false, true, false, false, 0.7, 0.4),
            IntimacyTriggerState::ActiveRhythm { tier: 0 }
        );
        assert_eq!(
            classify_trigger_state(true, false, true, false, false, 1.1, 0.8),
            IntimacyTriggerState::ActiveRhythm { tier: 1 }
        );
        assert_eq!(
            classify_trigger_state(true, false, true, false, false, 1.8, 1.0),
            IntimacyTriggerState::ActiveRhythm { tier: 2 }
        );
    }

    #[test]
    fn pack_unpack_triggers_and_sticks_roundtrip() {
        assert_eq!(unpack_u8_pair(pack_u8_pair(0, 255)), (0, 255));
        assert_eq!(unpack_u8_pair(pack_u8_pair(128, 42)), (128, 42));
        assert_eq!(
            unpack_i16_pair(pack_i16_pair(-32768, 32767)),
            (-32768, 32767)
        );
        assert_eq!(unpack_i16_pair(pack_i16_pair(-1, -12345)), (-1, -12345));
        assert_eq!(unpack_i16_pair(pack_i16_pair(0, 512)), (0, 512));
    }

    #[test]
    fn rising_edge_latch_preserves_brief_tap_between_polls() {
        let prev = AtomicU32::new(0);
        let latched = AtomicU32::new(0);
        let cross = 1u32 << 6;

        // Brief press then release between render polls stays latched for consumption.
        latch_rising_edges(&prev, &latched, cross);
        latch_rising_edges(&prev, &latched, 0);
        assert_eq!(latched.swap(0, Ordering::AcqRel), cross);
        assert_eq!(latched.load(Ordering::Acquire), 0);

        // Holding across ticks latches only the initial rising edge, never while held.
        latch_rising_edges(&prev, &latched, cross);
        assert_eq!(latched.swap(0, Ordering::AcqRel), cross);
        latch_rising_edges(&prev, &latched, cross);
        assert_eq!(latched.load(Ordering::Acquire), 0);
    }
}
