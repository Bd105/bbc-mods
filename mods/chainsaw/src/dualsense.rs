//! DualSense / PlayStation controller input capture and adaptive triggers for the Chainsaw.
//!
//! - Captures the title's live `ioPad` pointer from `RVA_PAD_APPLY` (`0x00C1_6250`) so analog
//!   `R2` (`+0x4C`) and `L2` (`+0x48`) trigger pulls are read even when Vodka/Larp routes PlayStation
//!   pads directly through HID (bypassing XInput) and while `chainsaw.rs` suppresses vanilla melee.
//! - Synthesizes native `ioEffect` objects using the title's verified `.rdata` vtables (`Off`,
//!   `Feedback`, `Vibration`, `Slope`) and submits them through Vodka/Larp's patched
//!   `RVA_PAD_APPLY_SLOT` (`0x065F_1CF0`) hook so DualSense adaptive triggers react to pull-start,
//!   idle, throttle RPM, wide horizontal sweeps, flesh cutting, and vehicle spark grinding.

use std::cell::Cell;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering};

use crate::rva::{
    ENTRY_PAD_APPLY, PAD_LEFT_TRIGGER_OFF, PAD_RIGHT_TRIGGER_OFF, RVA_EFFECT_VTBL_FEEDBACK,
    RVA_EFFECT_VTBL_OFF, RVA_EFFECT_VTBL_SLOPE, RVA_EFFECT_VTBL_VIBRATION, RVA_PAD_APPLY,
    RVA_PAD_APPLY_SLOT, rd,
};
use crate::sdk;

pub static ORIG_PAD_APPLY: AtomicUsize = AtomicUsize::new(0);
static PS_PAD: AtomicUsize = AtomicUsize::new(0);
static GAME_APPLY_GEN: AtomicU32 = AtomicU32::new(0);
static PAD_HOOK_OK: AtomicBool = AtomicBool::new(false);
static EFFECT_VTBLS_OK: AtomicBool = AtomicBool::new(false);
static LAST_STATE: Mutex<(ChainsawTriggerState, u32)> =
    Mutex::new((ChainsawTriggerState::Off, 0));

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
pub enum ChainsawTriggerState {
    Off,
    PullStart,
    Idle,
    Rev(u8),
    WideSweepAir(u8),
    CutFlesh { sweep: bool },
    GrindMetal { sweep: bool },
}

/// Maps live chainsaw gameplay state into a quantized adaptive-trigger preset so we only
/// re-submit synthetic `ioEffect` lists when state or the title's own `pad_apply` tick changes.
pub fn classify_trigger_state(
    equipped: bool,
    enabled: bool,
    in_pull_start: bool,
    throttle: f32,
    contact_mode: u32,
    wide_sweep: bool,
) -> ChainsawTriggerState {
    if !equipped || !enabled {
        return ChainsawTriggerState::Off;
    }
    if in_pull_start {
        return ChainsawTriggerState::PullStart;
    }
    if contact_mode == 1 {
        return ChainsawTriggerState::CutFlesh { sweep: wide_sweep };
    }
    if contact_mode == 2 {
        return ChainsawTriggerState::GrindMetal { sweep: wide_sweep };
    }
    if throttle < 0.12 {
        return ChainsawTriggerState::Idle;
    }
    if wide_sweep {
        let bucket = (((throttle - 0.12) / 0.88) * 2.99).clamp(0.0, 2.0) as u8;
        ChainsawTriggerState::WideSweepAir(bucket)
    } else {
        let bucket = (((throttle - 0.12) / 0.88) * 3.99).clamp(0.0, 3.0) as u8;
        ChainsawTriggerState::Rev(bucket)
    }
}

/// Detour on `ioPad::ApplyEffects` (`0x00C1_6250`).
///
/// When called from the title, records the live `ioPad` pointer and increments `GAME_APPLY_GEN`
/// before forwarding to the original function. When invoked re-entrantly via `update_triggers`
/// (`IN_SYNTHETIC_APPLY`), returns `1` immediately so Xbox pad state is untouched while
/// Vodka/Larp's outer `apply_hook` captures our synthetic `IoEffectList`.
pub unsafe extern "win64" fn hook_pad_apply(pad: usize, list: usize) -> u8 {
    if IN_SYNTHETIC_APPLY.with(Cell::get) {
        return 1;
    }
    if sdk::is_valid_ptr(pad) {
        PS_PAD.store(pad, Ordering::Release);
    }
    GAME_APPLY_GEN.fetch_add(1, Ordering::AcqRel);
    let orig = ORIG_PAD_APPLY.load(Ordering::Acquire);
    if orig != 0 {
        let f: unsafe extern "win64" fn(usize, usize) -> u8 = unsafe { std::mem::transmute(orig) };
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
        let Some(getter) = sdk::safe_read::<usize>(base + vtbl_rva + 8) else {
            tracing::warn!("chainsaw[ds]: unreadable vtable[1] for ioEffect::{name} (+{vtbl_rva:#x})");
            return false;
        };
        if getter < base || getter >= base.saturating_add(0x0600_0000) {
            tracing::warn!(
                "chainsaw[ds]: ioEffect::{name} getter {getter:#x} outside title .text"
            );
            return false;
        }
        let mut code = [0u8; 6];
        if !sdk::safe_read_bytes(getter, &mut code)
            || code != [0xB8, expected_kind, 0x00, 0x00, 0x00, 0xC3]
        {
            tracing::warn!(
                "chainsaw[ds]: ioEffect::{name} getter bytes mismatch ({code:02X?})"
            );
            return false;
        }
    }
    true
}

/// Installs the soft-verified `ioPad::ApplyEffects` hook and checks `ioEffect` vtables.
/// Returns `(pad_hook_ok, trigger_vtbls_ok)`.
pub fn install_pad_hook(base: usize) -> (bool, bool) {
    let mut live_pad = [0u8; ENTRY_PAD_APPLY.len()];
    let pad_ok = if sdk::safe_read_bytes(base + RVA_PAD_APPLY, &mut live_pad)
        && live_pad == ENTRY_PAD_APPLY
    {
        match sdk::detour(
            base + RVA_PAD_APPLY,
            ENTRY_PAD_APPLY,
            &[],
            hook_pad_apply as *const () as usize,
            &ORIG_PAD_APPLY,
        ) {
            Ok(()) => true,
            Err(e) => {
                tracing::warn!("chainsaw[ds]: pad apply detour failed: {e}");
                false
            }
        }
    } else {
        tracing::warn!(
            "chainsaw[ds]: pad apply prologue mismatch (+{RVA_PAD_APPLY:#x}, live={live_pad:02X?}); DualSense pad hook skipped"
        );
        false
    };
    PAD_HOOK_OK.store(pad_ok, Ordering::Release);

    let vtbls_ok = if pad_ok {
        verify_effect_vtables(base)
    } else {
        false
    };
    EFFECT_VTBLS_OK.store(vtbls_ok, Ordering::Release);
    (pad_ok, vtbls_ok)
}

/// Reads analog `(connected, r2_0_1, l2_0_1)` from the title's live `ioPad` object.
pub fn read_triggers() -> (bool, f32, f32) {
    let pad = PS_PAD.load(Ordering::Acquire);
    if !sdk::is_valid_ptr(pad) {
        return (false, 0.0, 0.0);
    }
    let clean = |off: usize| -> f32 {
        match rd::<f32>(pad.wrapping_add(off)) {
            Some(v) if v.is_finite() => {
                let c = v.clamp(0.0, 1.0);
                if c < 0.02 { 0.0 } else { c }
            }
            _ => 0.0,
        }
    };
    (true, clean(PAD_RIGHT_TRIGGER_OFF), clean(PAD_LEFT_TRIGGER_OFF))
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

fn build_effects(base: usize, state: ChainsawTriggerState) -> (IoEffect, IoEffect) {
    match state {
        ChainsawTriggerState::Off => (make_off(base, TARGET_L2), make_off(base, TARGET_R2)),
        ChainsawTriggerState::PullStart => (
            make_feedback(base, TARGET_L2, 4, 2),
            make_feedback(base, TARGET_R2, 2, 4),
        ),
        ChainsawTriggerState::Idle => (
            make_feedback(base, TARGET_L2, 4, 2),
            make_slope(base, TARGET_R2, 1, 8, 2, 5),
        ),
        ChainsawTriggerState::Rev(b) => {
            let b = b.min(3);
            (
                make_feedback(base, TARGET_L2, 4, 2),
                make_vibration(base, TARGET_R2, 1, 3 + b, 24 + b * 9),
            )
        }
        ChainsawTriggerState::WideSweepAir(b) => {
            let b = b.min(2);
            (
                make_vibration(base, TARGET_L2, 2, 4 + (b / 2), 26 + b * 8),
                make_vibration(base, TARGET_R2, 1, 4 + b, 28 + b * 10),
            )
        }
        ChainsawTriggerState::CutFlesh { sweep } => {
            let l2 = if sweep {
                make_vibration(base, TARGET_L2, 1, 7, 19)
            } else {
                make_feedback(base, TARGET_L2, 3, 4)
            };
            (l2, make_vibration(base, TARGET_R2, 0, 8, 19))
        }
        ChainsawTriggerState::GrindMetal { sweep } => {
            let l2 = if sweep {
                make_vibration(base, TARGET_L2, 1, 6, 40)
            } else {
                make_feedback(base, TARGET_L2, 3, 4)
            };
            (l2, make_vibration(base, TARGET_R2, 0, 7, 42))
        }
    }
}

/// Pushes adaptive trigger effects to Vodka/Larp's DualSense `APPLY_SLOT_RVA` hook when active.
pub fn update_triggers(base: usize, state: ChainsawTriggerState) {
    if !PAD_HOOK_OK.load(Ordering::Acquire)
        || !EFFECT_VTBLS_OK.load(Ordering::Acquire)
        || base == 0
    {
        return;
    }
    let pad = PS_PAD.load(Ordering::Acquire);
    if !sdk::is_valid_ptr(pad) {
        return;
    }
    let Some(slot_fn) = rd::<usize>(base + RVA_PAD_APPLY_SLOT) else {
        return;
    };
    if !sdk::is_valid_ptr(slot_fn) || slot_fn == base + RVA_PAD_APPLY {
        // No DualSense trigger host hook installed in `RVA_PAD_APPLY_SLOT`.
        return;
    }

    let cur_gen = GAME_APPLY_GEN.load(Ordering::Acquire);
    let Ok(mut last) = LAST_STATE.lock() else {
        return;
    };
    if last.0 == state && (state == ChainsawTriggerState::Off || last.1 == cur_gen) {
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
        unsafe { std::mem::transmute(slot_fn) };
    let _ = unsafe { f(pad, &list) };
}

pub fn release_triggers(base: usize) {
    update_triggers(base, ChainsawTriggerState::Off);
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
    fn trigger_state_classification_covers_all_modes() {
        assert_eq!(
            classify_trigger_state(false, true, false, 1.0, 1, false),
            ChainsawTriggerState::Off
        );
        assert_eq!(
            classify_trigger_state(true, false, false, 1.0, 1, false),
            ChainsawTriggerState::Off
        );
        assert_eq!(
            classify_trigger_state(true, true, true, 0.9, 0, false),
            ChainsawTriggerState::PullStart
        );
        assert_eq!(
            classify_trigger_state(true, true, false, 0.05, 0, false),
            ChainsawTriggerState::Idle
        );
        assert_eq!(
            classify_trigger_state(true, true, false, 0.99, 0, false),
            ChainsawTriggerState::Rev(3)
        );
        assert_eq!(
            classify_trigger_state(true, true, false, 0.50, 0, true),
            ChainsawTriggerState::WideSweepAir(1)
        );
        assert_eq!(
            classify_trigger_state(true, true, false, 0.90, 1, false),
            ChainsawTriggerState::CutFlesh { sweep: false }
        );
        assert_eq!(
            classify_trigger_state(true, true, false, 0.90, 1, true),
            ChainsawTriggerState::CutFlesh { sweep: true }
        );
        assert_eq!(
            classify_trigger_state(true, true, false, 0.90, 2, false),
            ChainsawTriggerState::GrindMetal { sweep: false }
        );
    }
}
