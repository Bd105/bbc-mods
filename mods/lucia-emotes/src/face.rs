//! Native GTA VI `FaceEngine` Seductive Facial Expression Driver (`crExpressions::ProcessAll` `0x0011_B580`).
//!
//! Runs lock-free strictly while Lucia (or a female swap) is performing an active emote or custom pose
//! and `mood != FaceMood::Natural`, writing verified `GenericControl` (`0x2DEE_FADD`) and
//! `FacialTranslation` (`0x364D_3BDB`) DOFs directly into Lucia's live `crFrame`.

use std::f32::consts::TAU;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicUsize, Ordering};

use crate::config;
use crate::detour;
use crate::rva::{ENTRY_CR_EXPR_PROCESS_ALL, RVA_CR_EXPR_PROCESS_ALL, is_valid_ptr, rd};
use crate::sdk;

const TRACK_FACIAL_TRANSLATION: u32 = 0x364D_3BDB;
const TRACK_GENERIC_CONTROL: u32 = 0x2DEE_FADD;
const FACE_ENABLE_CONTROLS: &[u32] = &[0xFA01_9324, 0x37FA_9CFD];
const DOF_JAW_VEC2: u32 = 0xFFA7_2C3E;

#[repr(C)]
#[derive(Clone, Copy)]
struct CrFrameDofEntry {
    id_hash: u32,
    track_type: u32,
    format: u8,
    pad: u8,
    dword_offset: u16,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum FaceMood {
    Natural = 0,
    FlirtySmile = 1,
    LipBite = 2,
    KissyFace = 3,
    SultryGaze = 4,
}

impl FaceMood {
    pub fn from_usize(v: usize) -> Self {
        match v % 5 {
            1 => Self::FlirtySmile,
            2 => Self::LipBite,
            3 => Self::KissyFace,
            4 => Self::SultryGaze,
            _ => Self::Natural,
        }
    }

    pub fn next(self) -> Self {
        Self::from_usize((self as usize) + 1)
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Natural => "Natural",
            Self::FlirtySmile => "Flirty Smile",
            Self::LipBite => "Lip Bite",
            Self::KissyFace => "Kissy Face",
            Self::SultryGaze => "Sultry Gaze",
        }
    }
}

static ORIG_EXPR_PROCESS_ALL: AtomicUsize = AtomicUsize::new(0);
static ACTIVE: AtomicBool = AtomicBool::new(false);
static TARGET_SKEL: AtomicUsize = AtomicUsize::new(0);
static CUR_MOOD: AtomicU8 = AtomicU8::new(FaceMood::FlirtySmile as u8);

pub fn set_active(active: bool, skel: usize) {
    TARGET_SKEL.store(if active { skel } else { 0 }, Ordering::Release);
    ACTIVE.store(active, Ordering::Release);
}

pub fn set_mood(mood: FaceMood) {
    CUR_MOOD.store(mood as u8, Ordering::Release);
}

pub fn mood() -> FaceMood {
    FaceMood::from_usize(CUR_MOOD.load(Ordering::Acquire) as usize)
}

pub fn cycle_mood() -> FaceMood {
    let next = mood().next();
    set_mood(next);
    next
}

#[inline]
fn find_crframe_dof(entries: &[CrFrameDofEntry], track_type: u32, id_hash: u32) -> Option<CrFrameDofEntry> {
    let key = (u64::from(track_type) << 32) | u64::from(id_hash);
    let mut lo = 0usize;
    let mut hi = entries.len();
    while lo < hi {
        let mid = lo + (hi - lo) / 2;
        let e = entries[mid];
        let ek = (u64::from(e.track_type) << 32) | u64::from(e.id_hash);
        if ek < key {
            lo = mid + 1;
        } else if ek > key {
            hi = mid;
        } else {
            return Some(e);
        }
    }
    None
}

unsafe fn inject_mood_dofs(frame_proxy: usize, m: FaceMood, now_ms: u64) {
    let Some(cr_frame) = (unsafe { rd::<usize>(frame_proxy + 0x20) }).filter(|&p| is_valid_ptr(p)) else {
        return;
    };
    let (Some(dof_values), Some(desc)) = (unsafe { rd::<usize>(cr_frame) }, unsafe { rd::<usize>(cr_frame + 0x08) })
    else {
        return;
    };
    if !is_valid_ptr(desc) || !is_valid_ptr(dof_values) {
        return;
    }
    let (Some(entries_ptr), Some(num_entries)) =
        (unsafe { rd::<usize>(desc) }, unsafe { rd::<u32>(desc + 0x30) })
    else {
        return;
    };
    if !is_valid_ptr(entries_ptr) || num_entries == 0 || num_entries > 16_384 {
        return;
    }

    let entries = unsafe { std::slice::from_raw_parts(entries_ptr as *const CrFrameDofEntry, num_entries as usize) };
    let t = (now_ms as f32) * 0.001;
    let breath = 0.5 + 0.5 * (t * 0.35 * TAU).sin();
    // Subtle natural blink every ~4.2 s
    let blink_phase = (t % 4.2) / 0.16;
    let blink = if blink_phase < 1.0 {
        (blink_phase * std::f32::consts::PI).sin()
    } else {
        0.0
    };

    let (jaw_y, lid_base, squint, brow_in, cheek, funnel, push, pucker, smile, upper_p, lower_p, bite, seal) = match m {
        FaceMood::Natural => return,
        FaceMood::FlirtySmile => (
            -0.06 - 0.04 * breath,
            -0.18,
            0.22,
            0.16,
            0.34,
            0.0,
            0.08,
            0.0,
            0.42 + 0.06 * breath,
            0.12,
            0.08,
            0.0,
            0.0,
        ),
        FaceMood::LipBite => (
            -0.02,
            -0.28,
            0.24,
            0.22,
            0.28,
            0.05,
            0.10,
            0.12,
            0.26,
            0.08,
            0.04,
            0.68 + 0.12 * breath,
            0.45,
        ),
        FaceMood::KissyFace => (
            -0.04,
            -0.24,
            0.18,
            0.18,
            0.22,
            0.62 + 0.10 * breath,
            0.54 + 0.08 * breath,
            0.34,
            0.14,
            0.0,
            0.0,
            0.0,
            0.52,
        ),
        FaceMood::SultryGaze => (
            -0.14 - 0.08 * breath,
            -0.44,
            0.30,
            0.24,
            0.20,
            0.18,
            0.16,
            0.12,
            0.18,
            0.24,
            0.20,
            0.0,
            0.0,
        ),
    };
    let eye_lid = (lid_base - blink * (1.0 + lid_base)).clamp(-1.0, 0.0);

    for &id in FACE_ENABLE_CONTROLS {
        if let Some(e) = find_crframe_dof(entries, TRACK_GENERIC_CONTROL, id) {
            if e.format == 4 || e.format == 3 {
                unsafe { ((dof_values + usize::from(e.dword_offset) * 4) as *mut f32).write_unaligned(1.0) };
            }
        }
    }

    if let Some(e) = find_crframe_dof(entries, TRACK_FACIAL_TRANSLATION, DOF_JAW_VEC2) {
        let ptr = (dof_values + usize::from(e.dword_offset) * 4) as *mut f32;
        if e.format == 3 {
            unsafe {
                ptr.write_unaligned(0.0);
                ptr.add(1).write_unaligned(jaw_y.clamp(-1.0, 1.0));
            }
        } else if e.format == 4 {
            unsafe { ptr.write_unaligned(jaw_y.clamp(-1.0, 1.0)) };
        }
    }

    let scalars: &[(u32, f32)] = &[
        (0x3CAA_0E93, eye_lid),
        (0xA2DB_6D0A, eye_lid),
        (0x91D2_9CB2, squint),
        (0x9DEF_BF9B, squint),
        (0x0F6B_4EC1, brow_in),
        (0x5992_383A, brow_in),
        (0xD280_E051, cheek),
        (0xD94D_3CAD, cheek),
        (0xEC20_33EF, funnel),
        (0x8004_659D, funnel),
        (0xC560_CD5A, funnel),
        (0x3CCC_960B, funnel),
        (0x2D4D_B96C, push),
        (0x7B67_F060, push),
        (0xFAD2_D740, push),
        (0xFE27_E5DD, push),
        (0xEA1A_CBAF, pucker),
        (0xC20A_6996, pucker),
        (0xBC11_FCBE, pucker),
        (0x19D6_49D2, pucker),
        (0x922D_157A, smile),
        (0xDAA5_FD3F, smile),
        (0x69C8_6D97, upper_p),
        (0x9E7C_5DA4, upper_p),
        (0x3F1E_068A, lower_p),
        (0x5683_3078, lower_p),
        (0x993E_9DFD, bite),
        (0xA5B3_2220, bite),
        (0x960E_1EE5, -0.78 * bite),
        (0x2B0A_AF63, seal),
        (0x5919_A1A2, seal),
        (0x7C41_602E, seal),
        (0x9443_172B, seal),
    ];

    for &(id, val) in scalars {
        if let Some(e) = find_crframe_dof(entries, TRACK_FACIAL_TRANSLATION, id) {
            if e.format == 4 || e.format == 3 {
                let ptr = (dof_values + usize::from(e.dword_offset) * 4) as *mut f32;
                unsafe { ptr.write_unaligned(val.clamp(-1.0, 1.0)) };
            }
        }
    }
}

extern "win64" fn hook_expr_process_all(
    exprs: usize,
    frame_proxy: usize,
    ctx: usize,
    scratch: usize,
    mode_tag: u32,
    extra: usize,
) -> usize {
    if ACTIVE.load(Ordering::Acquire) && config::expressions_enabled() && is_valid_ptr(frame_proxy) {
        let m = mood();
        if m != FaceMood::Natural {
            let skel = unsafe { rd::<usize>(frame_proxy + 0x08) }.unwrap_or(0);
            let target = TARGET_SKEL.load(Ordering::Relaxed);
            if skel != 0 && skel == target {
                unsafe { inject_mood_dofs(frame_proxy, m, crate::now_ms()) };
            }
        }
    }
    let orig: extern "win64" fn(usize, usize, usize, usize, u32, usize) -> usize =
        unsafe { std::mem::transmute(ORIG_EXPR_PROCESS_ALL.load(Ordering::Acquire)) };
    orig(exprs, frame_proxy, ctx, scratch, mode_tag, extra)
}

pub fn install(b: usize) -> bool {
    match unsafe {
        detour::detour_or_chain(
            b + RVA_CR_EXPR_PROCESS_ALL,
            ENTRY_CR_EXPR_PROCESS_ALL,
            &[],
            hook_expr_process_all as *const () as usize,
            &ORIG_EXPR_PROCESS_ALL,
        )
    } {
        Ok(mode) => {
            sdk::log(&format!(
                "lucia_emotes[face]: hooked crExpressions::ProcessAll +{RVA_CR_EXPR_PROCESS_ALL:#010x} ({mode})"
            ));
            true
        }
        Err(e) => {
            sdk::log(&format!("lucia_emotes[face]: FAILED crExpressions::ProcessAll: {e}"));
            false
        }
    }
}
