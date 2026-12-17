//! Native the Xbox title 3D Lip Geometry Sculpting via `crExpressions::ProcessAll` (`0x0011_B580`)
//! and Rockstar's `FaceEngine` (`FacialTranslation` `0x364D_3BDB` + `GenericControl` `0x2DEE_FADD`).
//!
//! Verified on the Xbox title Xbox Series X build 1.0.2.1 (same proven pipeline as VISF `face.rs`):
//! - Hooks `crExpressions::ProcessAll(exprs, frame_proxy, ctx, scratch, mode_tag, extra)`
//!   at `RVA 0x0011_B580` via `detour::detour_or_chain` (chains cleanly alongside VISF).
//! - Matches the live ped's `crSkeleton*` at `[frame_proxy + 0x08]` against tracked peds
//!   (both the player ped AND the Safehouse Wardrobe preview ped).
//! - Reads the live `crFrame*` at `[frame_proxy + 0x20]`, enables `FaceEngine` facial-layer
//!   weights (`0xFA01_9324`, `0x37FA_9CFD` on `TRACK_GENERIC_CONTROL`), and idempotently blends
//!   the user's `LipSculpt` controls onto verified `anim.rpf` `TRACK_FACIAL_TRANSLATION` DOFs
//!   so Rockstar's own `FaceEngine` drives facial lip bones AND GPU `MorphShape` blendshapes.

use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, AtomicU64, AtomicUsize, Ordering};

use body_core::{LipSculpt, LipShapePreset};

use crate::detour;
use crate::rva::{is_valid_ptr, rd};

const RVA_EXPR_PROCESS_ALL: usize = 0x0011_B580;
const ENTRY_EXPR_PROCESS_ALL: &[u8] = &[
    0x55, 0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54, 0x56, 0x57, 0x53, 0x48, 0x83, 0xEC, 0x78,
];

const TRACK_FACIAL_TRANSLATION: u32 = 0x364D_3BDB; // joaat("facialtranslation")
const TRACK_GENERIC_CONTROL: u32 = 0x2DEE_FADD; // joaat("genericcontrol")

/// Verified `FaceEngine` facial-layer enable weights (`genericcontrol` = 1.0 in every `anim.rpf`
/// facial clip — required for `FaceEngine` to evaluate `FacialTranslation` DOFs in idle/Wardrobe).
const FACE_ENABLE_CONTROLS: [u32; 2] = [0xFA01_9324, 0x37FA_9CFD];

// Verified `anim.rpf` human `FacialTranslation` (`0x364D_3BDB`) lip DOF IDs (shared across male &
// female rigs: `lucia@moods@layering`, `jason@moods@layering`, `gf_kissyface_01`, `gf_flirtyhigh_base_01`,
// `gf_lipbite_02`, `gm_closedeyespucker_01`).
const LIP_FUNNEL_UL: u32 = 0x3CCC_960B;
const LIP_FUNNEL_UR: u32 = 0xC560_CD5A;
const LIP_FUNNEL_LL: u32 = 0x8004_659D;
const LIP_FUNNEL_LR: u32 = 0xEC20_33EF;

const LIP_PUSH_UL: u32 = 0x7B67_F060;
const LIP_PUSH_UR: u32 = 0xFE27_E5DD;
const LIP_PUSH_LL: u32 = 0x2D4D_B96C;
const LIP_PUSH_LR: u32 = 0xFAD2_D740;

const LIP_PUCKER_UL: u32 = 0xBC11_FCBE;
const LIP_PUCKER_UR: u32 = 0x19D6_49D2;
const LIP_PUCKER_LL: u32 = 0xC20A_6996;
const LIP_PUCKER_LR: u32 = 0xEA1A_CBAF;

const LIP_UPPER_LIFT_L: u32 = 0x9E7C_5DA4;
const LIP_UPPER_LIFT_R: u32 = 0x69C8_6D97;
const LIP_LOWER_DEPRESS_L: u32 = 0x5683_3078;
const LIP_LOWER_DEPRESS_R: u32 = 0x3F1E_068A;

const LIP_CORNER_SMILE_L: u32 = 0x922D_157A;
const LIP_CORNER_SMILE_R: u32 = 0xDAA5_FD3F;
const LIP_CORNER_STRETCH_L: u32 = 0xD7BE_E4C8;
const LIP_CORNER_STRETCH_R: u32 = 0xDC52_15F2;
const LIP_CORNER_DEPRESS_L: u32 = 0x26E4_995A;
const LIP_CORNER_DEPRESS_R: u32 = 0xB9BA_D2EF;

const LIP_LOWER_TUCK_L: u32 = 0x993E_9DFD;
const LIP_LOWER_TUCK_R: u32 = 0xA5B3_2220;
const LIP_LOWER_TUCK_C: u32 = 0x960E_1EE5;

const LIP_SHAPE_LOWER_A: u32 = 0xD04D_851C;
const LIP_SHAPE_LOWER_B: u32 = 0xB4DA_2A8B;

/// Verified `FacialTranslation` Vec2 jaw control (`format == 3`: `[x, y]`, negative Y = jaw open).
const DOF_JAW_VEC2: u32 = 0xFFA7_2C3E;

/// Verified `FacialTranslation` lip-contact / seal controls (`anim.rpf`): clamped to `0.0` during
/// Grills Mouth-Open Preview so idle closed-mouth seal never fights jaw opening.
const LIP_SEAL_CONTROLS: [u32; 4] = [0x2B0A_AF63, 0x5919_A1A2, 0x7C41_602E, 0x9443_172B];

const GRILLS_BLEND_MS: f32 = 180.0;
const GRILLS_JAW_OPEN_Y: f32 = -0.50;
const GRILLS_UPPER_LIFT: f32 = 0.42;
const GRILLS_LOWER_DEPRESS: f32 = 0.36;
const GRILLS_SMILE: f32 = 0.28;
const GRILLS_STRETCH: f32 = 0.32;
const MAX_GRILLS_SKELS: usize = 4;

const MAX_TRACKED_FACES: usize = 64;
const MAX_LIP_DOFS: usize = 36;

/// Verified `crFrameData` 12-byte DOF table entry (`0x1401CFE60` `crFrame::FindDof`).
#[repr(C)]
#[derive(Clone, Copy)]
struct CrFrameDofEntry {
    id_hash: u32,
    track_type: u32,
    format: u8,
    pad: u8,
    dword_offset: u16,
}

#[derive(Clone, Copy, PartialEq)]
struct TrackedFace {
    skel: usize,
    lips: LipSculpt,
}

/// Lock-free seqlock slot so the animation thread (`hook_expr_process_all`) NEVER contends with
/// `refresh_tracked_faces()` and NEVER drops a single frame (zero lip twitching!).
struct AtomicFaceSlot {
    seq: AtomicU32,
    skel: AtomicUsize,
    fullness: AtomicU32,
    upper_lip: AtomicU32,
    lower_lip: AtomicU32,
    width: AtomicU32,
    corners: AtomicU32,
    preset: AtomicU8,
}

impl AtomicFaceSlot {
    const fn new() -> Self {
        Self {
            seq: AtomicU32::new(0),
            skel: AtomicUsize::new(0),
            fullness: AtomicU32::new(0),
            upper_lip: AtomicU32::new(0),
            lower_lip: AtomicU32::new(0),
            width: AtomicU32::new(0),
            corners: AtomicU32::new(0),
            preset: AtomicU8::new(0),
        }
    }

    #[inline]
    fn write(&self, skel: usize, lips: LipSculpt) {
        let s = self.seq.load(Ordering::Relaxed);
        self.seq.store(s.wrapping_add(1), Ordering::Release);
        std::sync::atomic::fence(Ordering::Release);
        self.skel.store(skel, Ordering::Relaxed);
        self.fullness.store(lips.fullness.to_bits(), Ordering::Relaxed);
        self.upper_lip.store(lips.upper_lip.to_bits(), Ordering::Relaxed);
        self.lower_lip.store(lips.lower_lip.to_bits(), Ordering::Relaxed);
        self.width.store(lips.width.to_bits(), Ordering::Relaxed);
        self.corners.store(lips.corners.to_bits(), Ordering::Relaxed);
        self.preset.store(preset_to_u8(lips.preset), Ordering::Relaxed);
        self.seq.store(s.wrapping_add(2), Ordering::Release);
    }

    #[inline]
    fn read_if_skel(&self, want_skel: usize) -> Option<TrackedFace> {
        for _ in 0..4 {
            let s1 = self.seq.load(Ordering::Acquire);
            if (s1 & 1) != 0 {
                std::hint::spin_loop();
                continue;
            }
            let skel = self.skel.load(Ordering::Relaxed);
            if skel != want_skel {
                let s2 = self.seq.load(Ordering::Acquire);
                if s1 == s2 {
                    return None;
                }
                continue;
            }
            let lips = LipSculpt {
                preset: u8_to_preset(self.preset.load(Ordering::Relaxed)),
                fullness: f32::from_bits(self.fullness.load(Ordering::Relaxed)),
                upper_lip: f32::from_bits(self.upper_lip.load(Ordering::Relaxed)),
                lower_lip: f32::from_bits(self.lower_lip.load(Ordering::Relaxed)),
                width: f32::from_bits(self.width.load(Ordering::Relaxed)),
                corners: f32::from_bits(self.corners.load(Ordering::Relaxed)),
            };
            std::sync::atomic::fence(Ordering::Acquire);
            let s2 = self.seq.load(Ordering::Acquire);
            if s1 == s2 {
                return Some(TrackedFace { skel, lips });
            }
        }
        None
    }
}

#[inline]
fn preset_to_u8(p: LipShapePreset) -> u8 {
    LipShapePreset::ALL
        .iter()
        .position(|&x| x == p)
        .unwrap_or(0) as u8
}

#[inline]
fn u8_to_preset(v: u8) -> LipShapePreset {
    LipShapePreset::ALL
        .get(v as usize)
        .copied()
        .unwrap_or(LipShapePreset::Natural)
}

static ORIG_EXPR_PROCESS_ALL: AtomicUsize = AtomicUsize::new(0);
static HAS_ACTIVE_LIPS: AtomicBool = AtomicBool::new(false);
static ACTIVE_COUNT: AtomicUsize = AtomicUsize::new(0);
static TRACKED_SLOTS: [AtomicFaceSlot; MAX_TRACKED_FACES] =
    [const { AtomicFaceSlot::new() }; MAX_TRACKED_FACES];
static LOG_BUDGET: AtomicU32 = AtomicU32::new(10);

// Lock-free Grills Mouth-Open preview state (driven smoothly from `wardrobe_studio::tick` whenever
// the player focuses/slides `Teeth / Grills`, works on Stock AND Custom presets & Wardrobe clones).
static GRILLS_WEIGHT_BITS: AtomicU32 = AtomicU32::new(0);
static GRILLS_LAST_TICK_MS: AtomicU64 = AtomicU64::new(0);
static GRILLS_SKELS: [AtomicUsize; MAX_GRILLS_SKELS] = [const { AtomicUsize::new(0) }; MAX_GRILLS_SKELS];
static GRILLS_LOG_BUDGET: AtomicU32 = AtomicU32::new(6);

/// Smoothly opens or closes the player / Wardrobe preview ped's mouth so Teeth / Grills are
/// clearly visible while browsing `Teeth / Grills` in Body Studio.
pub fn set_grills_preview(active: bool, target_skels: &[usize], now_ms: u64) {
    let prev_ms = GRILLS_LAST_TICK_MS.swap(now_ms, Ordering::Relaxed);
    let dt_ms = if prev_ms == 0 || now_ms.saturating_sub(prev_ms) > 250 {
        16.0
    } else {
        now_ms.saturating_sub(prev_ms) as f32
    };
    let cur = f32::from_bits(GRILLS_WEIGHT_BITS.load(Ordering::Relaxed));
    let step = (dt_ms / GRILLS_BLEND_MS).clamp(0.0, 1.0);
    let next = if active {
        (cur + step).min(1.0)
    } else {
        (cur - step).max(0.0)
    };
    let next_clean = if next < 0.001 { 0.0 } else { next };

    if next_clean > 0.0 {
        let mut written = 0usize;
        for &sk in target_skels {
            if written >= MAX_GRILLS_SKELS {
                break;
            }
            if is_valid_ptr(sk) {
                GRILLS_SKELS[written].store(sk, Ordering::Release);
                written += 1;
            }
        }
        // When fading back down after leaving Body Studio (`target_skels` may be empty), keep the
        // previously registered player/preview skeletons until `next_clean` reaches `0.0`.
        if !target_skels.is_empty() {
            for i in written..MAX_GRILLS_SKELS {
                GRILLS_SKELS[i].store(0, Ordering::Release);
            }
        }
    } else {
        for slot in &GRILLS_SKELS {
            slot.store(0, Ordering::Release);
        }
    }
    GRILLS_WEIGHT_BITS.store(next_clean.to_bits(), Ordering::Release);
}

/// Immediately releases the Grills Mouth-Open preview (used on full Wardrobe exit).
pub fn clear_grills_preview_immediate() {
    GRILLS_WEIGHT_BITS.store(0, Ordering::Release);
    GRILLS_LAST_TICK_MS.store(0, Ordering::Relaxed);
    for slot in &GRILLS_SKELS {
        slot.store(0, Ordering::Release);
    }
}

#[inline]
fn grills_weight_for_skel(skel: usize) -> f32 {
    let bits = GRILLS_WEIGHT_BITS.load(Ordering::Acquire);
    if bits == 0 {
        return 0.0;
    }
    let w = f32::from_bits(bits);
    if w <= 0.001 {
        return 0.0;
    }
    for slot in &GRILLS_SKELS {
        if slot.load(Ordering::Acquire) == skel {
            return w;
        }
    }
    0.0
}

/// Refreshes the active `(ped, crSkeleton*, LipSculpt)` lock-free table from the script-thread
/// ped scanner. Updates in-place with per-slot seqlocks so the animation thread NEVER blocks or
/// drops a frame.
pub fn refresh_tracked_faces(entries: &[(usize, usize, LipSculpt)]) {
    let mut count = 0usize;
    for &(_ped, skel, lips) in entries.iter() {
        if count >= MAX_TRACKED_FACES {
            break;
        }
        if is_valid_ptr(skel) && !lips.is_neutral() {
            // Skip redundant seqlock writes when unchanged to keep cache lines completely quiet.
            let same = TRACKED_SLOTS[count]
                .read_if_skel(skel)
                .is_some_and(|prev| prev.lips == lips);
            if !same {
                TRACKED_SLOTS[count].write(skel, lips);
            }
            count += 1;
        }
    }
    let prev_count = ACTIVE_COUNT.load(Ordering::Relaxed);
    ACTIVE_COUNT.store(count, Ordering::Release);
    for i in count..prev_count.min(MAX_TRACKED_FACES) {
        TRACKED_SLOTS[i].write(0, LipSculpt::default());
    }
    HAS_ACTIVE_LIPS.store(count > 0, Ordering::Release);
}

#[inline]
fn lookup_tracked_face(skel: usize) -> Option<TrackedFace> {
    let n = ACTIVE_COUNT.load(Ordering::Acquire).min(MAX_TRACKED_FACES);
    for i in 0..n {
        if let Some(hit) = TRACKED_SLOTS[i].read_if_skel(skel) {
            return Some(hit);
        }
    }
    None
}

#[inline]
fn push_one(out: &mut [(u32, f32); MAX_LIP_DOFS], len: &mut usize, hash: u32, delta: f32) {
    if delta.abs() < 0.002 {
        return;
    }
    if let Some(existing) = out[..*len].iter_mut().find(|(h, _)| *h == hash) {
        existing.1 = (existing.1 + delta).clamp(-1.0, 1.0);
    } else if *len < MAX_LIP_DOFS {
        out[*len] = (hash, delta.clamp(-1.0, 1.0));
        *len += 1;
    }
}

#[inline]
fn push_pair(out: &mut [(u32, f32); MAX_LIP_DOFS], len: &mut usize, l: u32, r: u32, delta: f32) {
    if delta.abs() < 0.002 {
        return;
    }
    push_one(out, len, l, delta);
    push_one(out, len, r, delta);
}

/// Converts a user's `LipSculpt` sliders into concrete verified `anim.rpf`
/// `(FacialTranslation_id, target_weight)` controls.
fn compute_lip_deltas(lips: LipSculpt) -> ([(u32, f32); MAX_LIP_DOFS], usize) {
    let mut out = [(0u32, 0.0f32); MAX_LIP_DOFS];
    let mut len = 0usize;

    // 1. Overall Lip Fullness (+ = plump / pillowy protrusion + funnel;
    //    - = thinner / tucked / tightened lips).
    //    NOTE: Do NOT write `LIP_SEAL_1..4` here — `LIP_SEAL` clamps lips shut against
    //    `LIP_UPPER_LIFT`/`LIP_LOWER_DEPRESS` and idle breathing micro-expressions, causing visible
    //    lip twitching in `FaceEngine`.
    let f = lips.fullness.clamp(-1.0, 1.5);
    if f > 0.0 {
        let s = f / 1.5;
        push_pair(&mut out, &mut len, LIP_PUSH_UL, LIP_PUSH_UR, (0.78 * s).min(1.0));
        push_pair(&mut out, &mut len, LIP_PUSH_LL, LIP_PUSH_LR, (0.85 * s).min(1.0));
        push_pair(&mut out, &mut len, LIP_FUNNEL_UL, LIP_FUNNEL_UR, (0.58 * s).min(1.0));
        push_pair(&mut out, &mut len, LIP_FUNNEL_LL, LIP_FUNNEL_LR, (0.64 * s).min(1.0));
    } else if f < 0.0 {
        let m = -f;
        push_pair(&mut out, &mut len, LIP_PUCKER_UL, LIP_PUCKER_UR, m * 0.65);
        push_pair(&mut out, &mut len, LIP_PUCKER_LL, LIP_PUCKER_LR, m * 0.65);
        push_pair(&mut out, &mut len, LIP_LOWER_TUCK_L, LIP_LOWER_TUCK_R, m * 0.55);
        push_one(&mut out, &mut len, LIP_LOWER_TUCK_C, -m * 0.42);
    }

    // 2. Upper Lip Shape (+ = fuller Cupid's bow & upper lip protrusion; - = flatter/thinner upper lip).
    let u = lips.upper_lip.clamp(-1.0, 1.5);
    if u > 0.0 {
        let s = u / 1.5;
        push_pair(&mut out, &mut len, LIP_PUSH_UL, LIP_PUSH_UR, 0.55 * s);
        push_pair(&mut out, &mut len, LIP_FUNNEL_UL, LIP_FUNNEL_UR, 0.45 * s);
        push_pair(&mut out, &mut len, LIP_UPPER_LIFT_L, LIP_UPPER_LIFT_R, 0.16 * s);
    } else if u < 0.0 {
        let m = -u;
        push_pair(&mut out, &mut len, LIP_PUCKER_UL, LIP_PUCKER_UR, m * 0.65);
        push_pair(&mut out, &mut len, LIP_UPPER_LIFT_L, LIP_UPPER_LIFT_R, -m * 0.20);
    }

    // 3. Lower Lip Shape (+ = fuller/rounder lower lip; - = tighter/tucked lower lip).
    let l = lips.lower_lip.clamp(-1.0, 1.5);
    if l > 0.0 {
        let s = l / 1.5;
        push_pair(&mut out, &mut len, LIP_PUSH_LL, LIP_PUSH_LR, 0.60 * s);
        push_pair(&mut out, &mut len, LIP_FUNNEL_LL, LIP_FUNNEL_LR, 0.50 * s);
        push_pair(&mut out, &mut len, LIP_LOWER_DEPRESS_L, LIP_LOWER_DEPRESS_R, 0.14 * s);
        push_one(&mut out, &mut len, LIP_SHAPE_LOWER_A, 0.22 * s);
        push_one(&mut out, &mut len, LIP_SHAPE_LOWER_B, 0.20 * s);
    } else if l < 0.0 {
        let m = -l;
        push_pair(&mut out, &mut len, LIP_LOWER_TUCK_L, LIP_LOWER_TUCK_R, m * 0.65);
        push_one(&mut out, &mut len, LIP_LOWER_TUCK_C, -m * 0.48);
        push_pair(&mut out, &mut len, LIP_PUCKER_LL, LIP_PUCKER_LR, m * 0.50);
    }

    // 4. Mouth Width (+ = wider mouth corners; - = narrower / bow-shaped mouth).
    let w = lips.width.clamp(-1.0, 1.0);
    if w > 0.0 {
        push_pair(&mut out, &mut len, LIP_CORNER_STRETCH_L, LIP_CORNER_STRETCH_R, w * 0.68);
    } else if w < 0.0 {
        let m = -w;
        push_pair(&mut out, &mut len, LIP_PUCKER_UL, LIP_PUCKER_UR, m * 0.55);
        push_pair(&mut out, &mut len, LIP_PUCKER_LL, LIP_PUCKER_LR, m * 0.55);
        push_pair(&mut out, &mut len, LIP_FUNNEL_UL, LIP_FUNNEL_UR, m * 0.25);
        push_pair(&mut out, &mut len, LIP_FUNNEL_LL, LIP_FUNNEL_LR, m * 0.25);
    }

    // 5. Lip Corners (+ = upturned soft smile; - = downturned / pouty corners).
    let c = lips.corners.clamp(-1.0, 1.0);
    if c > 0.0 {
        push_pair(&mut out, &mut len, LIP_CORNER_SMILE_L, LIP_CORNER_SMILE_R, c * 0.62);
        push_pair(&mut out, &mut len, LIP_CORNER_STRETCH_L, LIP_CORNER_STRETCH_R, c * 0.20);
    } else if c < 0.0 {
        let m = -c;
        push_pair(&mut out, &mut len, LIP_CORNER_SMILE_L, LIP_CORNER_SMILE_R, -m * 0.45);
        push_pair(&mut out, &mut len, LIP_CORNER_DEPRESS_L, LIP_CORNER_DEPRESS_R, m * 0.55);
    }

    (out, len)
}

/// Binary search matching `crFrame::FindDof` (`0x1401CFE60`), sorted by `(track_type, id_hash)`.
#[inline]
fn find_crframe_dof(
    entries: &[CrFrameDofEntry],
    track_type: u32,
    id_hash: u32,
) -> Option<CrFrameDofEntry> {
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

/// Strictly idempotent (`f(f(x)) == f(x)` for ALL `x`), jitter-free blend of a persistent lip
/// morph weight onto a live `crFrame` DOF:
/// - Calling `ProcessAll` multiple times (up to 9x per frame in the Xbox title) NEVER accumulates drift or
///   jumps across zero when idle facial animations oscillate around `0.0`.
/// - Stronger active animations (speech, kissing, VISF oral) cleanly win when larger in magnitude.
#[inline]
fn blend_lip_dof(cur: f32, target: f32) -> f32 {
    if !cur.is_finite() {
        return target.clamp(-1.0, 1.0);
    }
    if target >= 0.0 {
        cur.max(target).clamp(-1.0, 1.0)
    } else {
        cur.min(target).clamp(-1.0, 1.0)
    }
}

unsafe fn inject_face_dofs(
    frame_proxy: usize,
    lips_opt: Option<LipSculpt>,
    grills_w: f32,
    skel: usize,
) {
    let Some(cr_frame) = (unsafe { rd::<usize>(frame_proxy + 0x20) }).filter(|&p| is_valid_ptr(p))
    else {
        return;
    };
    let (Some(dof_values), Some(desc)) =
        (unsafe { rd::<usize>(cr_frame) }, unsafe { rd::<usize>(cr_frame + 0x08) })
    else {
        return;
    };
    if !is_valid_ptr(dof_values) || !is_valid_ptr(desc) {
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

    let entries = unsafe {
        std::slice::from_raw_parts(entries_ptr as *const CrFrameDofEntry, num_entries as usize)
    };
    let (deltas, dlen) = lips_opt
        .map(compute_lip_deltas)
        .unwrap_or(([(0u32, 0.0f32); MAX_LIP_DOFS], 0));
    let do_grills = grills_w > 0.001;
    if dlen == 0 && !do_grills {
        return;
    }

    // 1. Enable Rockstar's FaceEngine facial expression layer weights (`genericcontrol` = 1.0).
    let mut ctrl_hits = 0usize;
    for &id in &FACE_ENABLE_CONTROLS {
        if let Some(e) = find_crframe_dof(entries, TRACK_GENERIC_CONTROL, id) {
            if e.format == 4 || e.format == 3 {
                let ptr = (dof_values + usize::from(e.dword_offset) * 4) as *mut f32;
                let cur = unsafe { ptr.read_unaligned() };
                let next = if cur.is_finite() { cur.max(1.0) } else { 1.0 };
                unsafe { ptr.write_unaligned(next) };
                ctrl_hits += 1;
            }
        }
    }

    // 2. Write all matched `FacialTranslation` persistent lip sculpt DOFs idempotently.
    let mut hits = 0usize;
    for &(id, target) in &deltas[..dlen] {
        if let Some(e) = find_crframe_dof(entries, TRACK_FACIAL_TRANSLATION, id) {
            if e.format == 4 || e.format == 3 {
                let ptr = (dof_values + usize::from(e.dword_offset) * 4) as *mut f32;
                let cur = unsafe { ptr.read_unaligned() };
                unsafe { ptr.write_unaligned(blend_lip_dof(cur, target)) };
                hits += 1;
            }
        }
    }

    // 3. When inspecting `Teeth / Grills` in Body Studio, smoothly open jaw + part lips idempotently
    //    using Rockstar's verified `FaceEngine` DOFs (`0xFFA7_2C3E` Jaw Vec2 + upper/lower lip part).
    if do_grills {
        let w = grills_w.clamp(0.0, 1.0);
        let mut g_hits = 0usize;
        if let Some(e) = find_crframe_dof(entries, TRACK_FACIAL_TRANSLATION, DOF_JAW_VEC2) {
            let ptr = (dof_values + usize::from(e.dword_offset) * 4) as *mut f32;
            let jaw_target = (GRILLS_JAW_OPEN_Y * w).clamp(-1.0, 0.0);
            if e.format == 3 {
                let cur_y = unsafe { ptr.add(1).read_unaligned() };
                unsafe {
                    ptr.write_unaligned(0.0);
                    ptr.add(1).write_unaligned(blend_lip_dof(cur_y, jaw_target));
                }
                g_hits += 1;
            } else if e.format == 4 {
                let cur_y = unsafe { ptr.read_unaligned() };
                unsafe { ptr.write_unaligned(blend_lip_dof(cur_y, jaw_target)) };
                g_hits += 1;
            }
        }
        let grills_scalars: [(u32, f32); 8] = [
            (LIP_UPPER_LIFT_L, GRILLS_UPPER_LIFT * w),
            (LIP_UPPER_LIFT_R, GRILLS_UPPER_LIFT * w),
            (LIP_LOWER_DEPRESS_L, GRILLS_LOWER_DEPRESS * w),
            (LIP_LOWER_DEPRESS_R, GRILLS_LOWER_DEPRESS * w),
            (LIP_CORNER_SMILE_L, GRILLS_SMILE * w),
            (LIP_CORNER_SMILE_R, GRILLS_SMILE * w),
            (LIP_CORNER_STRETCH_L, GRILLS_STRETCH * w),
            (LIP_CORNER_STRETCH_R, GRILLS_STRETCH * w),
        ];
        for &(id, target) in &grills_scalars {
            if let Some(e) = find_crframe_dof(entries, TRACK_FACIAL_TRANSLATION, id) {
                if e.format == 4 || e.format == 3 {
                    let ptr = (dof_values + usize::from(e.dword_offset) * 4) as *mut f32;
                    let cur = unsafe { ptr.read_unaligned() };
                    unsafe { ptr.write_unaligned(blend_lip_dof(cur, target)) };
                    g_hits += 1;
                }
            }
        }
        // Release idle closed-mouth lip seal idempotently (`min(cur, 1.0 - w)` -> `0.0` at full open).
        let max_seal = (1.0 - w).clamp(0.0, 1.0);
        for &id in &LIP_SEAL_CONTROLS {
            if let Some(e) = find_crframe_dof(entries, TRACK_FACIAL_TRANSLATION, id) {
                if e.format == 4 || e.format == 3 {
                    let ptr = (dof_values + usize::from(e.dword_offset) * 4) as *mut f32;
                    let cur = unsafe { ptr.read_unaligned() };
                    let next = if cur.is_finite() { cur.min(max_seal) } else { 0.0 };
                    unsafe { ptr.write_unaligned(next) };
                }
            }
        }
        if g_hits > 0
            && w >= 0.95
            && GRILLS_LOG_BUDGET
                .try_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_sub(1))
                .is_ok()
        {
            tracing::info!(
                "vi_body [face_lips]: GRILLS-OPEN skel={skel:#x} entries={num_entries} ctrl={ctrl_hits}/2 grills_dofs={g_hits}/9 jaw={:.2}",
                GRILLS_JAW_OPEN_Y * w,
            );
        }
    }

    if let Some(lips) = lips_opt {
        if hits > 0
            && LOG_BUDGET
                .try_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_sub(1))
                .is_ok()
        {
            tracing::info!(
                "vi_body [face_lips]: MATCH skel={skel:#x} entries={num_entries} ctrl={ctrl_hits}/2 dofs_hit={hits}/{dlen} (preset={:?}, f={:+.2} u={:+.2} l={:+.2} w={:+.2} c={:+.2})",
                lips.preset,
                lips.fullness,
                lips.upper_lip,
                lips.lower_lip,
                lips.width,
                lips.corners,
            );
        }
    }
}

unsafe extern "system" fn hook_expr_process_all(
    exprs: usize,
    frame_proxy: usize,
    ctx: usize,
    scratch: usize,
    mode_tag: u32,
    extra: usize,
) -> usize {
    let any_lips = HAS_ACTIVE_LIPS.load(Ordering::Acquire);
    let any_grills = GRILLS_WEIGHT_BITS.load(Ordering::Acquire) != 0;
    if (any_lips || any_grills) && is_valid_ptr(frame_proxy) {
        let skel = unsafe { rd::<usize>(frame_proxy + 0x08) }.unwrap_or(0);
        if skel != 0 {
            let lips_opt = if any_lips {
                lookup_tracked_face(skel).map(|e| e.lips)
            } else {
                None
            };
            let grills_w = if any_grills {
                grills_weight_for_skel(skel)
            } else {
                0.0
            };
            if lips_opt.is_some() || grills_w > 0.001 {
                unsafe { inject_face_dofs(frame_proxy, lips_opt, grills_w, skel) };
            }
        }
    }

    let orig_addr = ORIG_EXPR_PROCESS_ALL.load(Ordering::Acquire);
    if orig_addr != 0 {
        let orig: unsafe extern "system" fn(usize, usize, usize, usize, u32, usize) -> usize =
            unsafe { std::mem::transmute(orig_addr) };
        unsafe { orig(exprs, frame_proxy, ctx, scratch, mode_tag, extra) }
    } else {
        0
    }
}

pub fn install(game_base: usize) {
    match unsafe {
        detour::detour_or_chain(
            game_base + RVA_EXPR_PROCESS_ALL,
            ENTRY_EXPR_PROCESS_ALL,
            &[],
            hook_expr_process_all as *const () as usize,
            &ORIG_EXPR_PROCESS_ALL,
        )
    } {
        Ok(mode) => tracing::info!(
            "vi_body: FaceEngine crExpressions::ProcessAll lip sculpt hook placed (+{RVA_EXPR_PROCESS_ALL:#x}, {mode})"
        ),
        Err(e) => tracing::warn!(
            "vi_body: FaceEngine crExpressions::ProcessAll lip sculpt hook FAILED: {e}"
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use body_core::LipShapePreset;

    #[test]
    fn lip_deltas_are_zero_for_neutral_and_symmetric_for_presets() {
        let (_, n) = compute_lip_deltas(LipSculpt::default());
        assert_eq!(n, 0);

        let mut lips = LipSculpt::default();
        lips.apply_preset(LipShapePreset::FullPlump, false);
        let (deltas, len) = compute_lip_deltas(lips);
        assert!(len >= 8, "FullPlump should drive >=8 lip controls, got {len}");
        for &(h, v) in &deltas[..len] {
            assert_ne!(h, 0);
            assert!(v.is_finite() && v.abs() > 0.001 && v >= -1.0 && v <= 1.0);
        }
    }

    #[test]
    fn crframe_dof_entry_layout_and_idempotent_blend() {
        assert_eq!(std::mem::size_of::<CrFrameDofEntry>(), 12);
        for cur in [-0.8f32, -0.05, 0.0, 0.25, 0.75] {
            for target in [-0.6f32, 0.55] {
                let once = blend_lip_dof(cur, target);
                let twice = blend_lip_dof(once, target);
                assert!(
                    (once - twice).abs() < 1e-6,
                    "blend_lip_dof must be strictly idempotent for cur={cur}, target={target}: {once} vs {twice}"
                );
            }
        }
        assert!((blend_lip_dof(0.0, 0.55) - 0.55).abs() < 1e-5);
        assert!((blend_lip_dof(0.75, 0.55) - 0.75).abs() < 1e-5);
        assert!((blend_lip_dof(-0.02, 0.55) - 0.55).abs() < 1e-5);
    }

    #[test]
    fn lockfree_face_slot_roundtrips_without_tearing() {
        let slot = AtomicFaceSlot::new();
        let mut lips = LipSculpt::default();
        lips.apply_preset(LipShapePreset::FullPlump, false);
        slot.write(0x1_32d1_ec30, lips);
        assert!(slot.read_if_skel(0xdead_beef).is_none());
        let got = slot.read_if_skel(0x1_32d1_ec30).expect("matching skel");
        assert_eq!(got.skel, 0x1_32d1_ec30);
        assert_eq!(got.lips, lips);
    }

    #[test]
    fn grills_mouth_open_preview_ramps_smoothly_and_clears() {
        clear_grills_preview_immediate();
        let skel = 0x0000_0001_2345_0000usize;
        assert_eq!(grills_weight_for_skel(skel), 0.0);

        set_grills_preview(true, &[skel], 1000);
        set_grills_preview(true, &[skel], 1090);
        let mid = grills_weight_for_skel(skel);
        assert!(mid > 0.4 && mid < 0.9, "expected mid-ramp weight, got {mid}");
        assert_eq!(grills_weight_for_skel(0x0000_0001_9999_0000), 0.0);

        set_grills_preview(true, &[skel], 1250);
        assert!((grills_weight_for_skel(skel) - 1.0).abs() < 1e-5);

        set_grills_preview(false, &[], 1450);
        assert_eq!(grills_weight_for_skel(skel), 0.0);
    }
}
