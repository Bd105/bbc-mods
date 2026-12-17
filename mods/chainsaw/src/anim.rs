//! Two-handed Chainsaw skeletal choreography with **exact analytical 2-bone Arm IK**,
//! **object-space Spine, Head Counter-Rotation & Clavicle Drive**, **shoulder/elbow/wrist helper
//! smoothing**, and **exact `0x144DA5740`-matching object-matrix rebuild** (`part0` + `part1+`
//! clothing/attachment bones).
//!
//! Hooked into the game's `crSkeleton::PoseAndUpdateFused` (`0x04DA_5740`) and `crSkeleton::Update`
//! (`0x04DA_4DB0`):
//! - Runs the full posture measurement, additive spine/clavicle/head deltas, 2-bone arm IK, and
//!   shoulder/elbow/wrist helper cleanup **once per frame inside `PoseAndUpdateFused`** on the
//!   untouched vanilla pose, caching the resulting absolute local quaternions.
//! - Makes subsequent `crSkeleton::Update` calls in the same frame **100% idempotent** (re-writes
//!   the cached local quaternions — zero cumulative spine/clavicle stacking!).
//! - Rebuilds object matrices using the game's exact `0x144DA5740` algorithm (`get_bone_parent` +
//!   `RVA_COMPUTE_BONE_OBJ` `0x04DA_5AE0` for `parent_slot == -1`) instead of `0x04DA_4DB0`, so
//!   `part1+` clothing/shirt/attachment bones never snap to entity origin `(0, 0, 0)`.

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use crate::math::{Quat, Vec3, joaat32, smoothstep};
use crate::rva::{BASE, RVA_COMPUTE_BONE_OBJ, bone_index_from_tag, entity_skeleton, rd};
use crate::sdk::{is_valid_ptr, now_ms};

pub static ORIG_SKEL_UPDATE: AtomicUsize = AtomicUsize::new(0);
pub static ORIG_POSE_UPDATE: AtomicUsize = AtomicUsize::new(0);
pub static ORIG_SECMO_SYNC_NODE_FLAGS: AtomicUsize = AtomicUsize::new(0);
pub static ORIG_SECMO_INIT_NODE_FLAGS: AtomicUsize = AtomicUsize::new(0);

static ACTIVE: AtomicBool = AtomicBool::new(false);
static PLAYER_PED: AtomicUsize = AtomicUsize::new(0);
static PLAYER_SKEL: AtomicUsize = AtomicUsize::new(0);

/// Live character-object-space posture measured once per frame from the player's untouched
/// vanilla skeleton (`obj_base`) inside `hook_pose_and_update_fused` BEFORE any chainsaw deltas.
#[derive(Clone, Copy, Debug)]
pub struct MeasuredPosture {
    pub sh_mid: Vec3,
    pub pelvis: Vec3,
    pub stand_sh_z: f32,
    pub crouch_w: f32,
}

static MEASURED_POSTURE: Mutex<MeasuredPosture> = Mutex::new(MeasuredPosture {
    sh_mid: Vec3::new(0.0, 0.0, 0.42),
    pelvis: Vec3::ZERO,
    stand_sh_z: 0.42,
    crouch_w: 0.0,
});

const BONE_PELVIS: u32 = joaat32("SKEL_Pelvis");
const BONE_SPINE1: u32 = joaat32("SKEL_Spine1");
const BONE_SPINE2: u32 = joaat32("SKEL_Spine2");
const BONE_HEAD: u32 = joaat32("SKEL_Head");
const BONE_L_CLAV: u32 = joaat32("SKEL_L_Clavicle");
const BONE_L_UPPER: u32 = joaat32("SKEL_L_UpperArm");
const BONE_L_FORE: u32 = joaat32("SKEL_L_Forearm");
const BONE_L_HAND: u32 = joaat32("SKEL_L_Hand");
const BONE_R_CLAV: u32 = joaat32("SKEL_R_Clavicle");
const BONE_R_UPPER: u32 = joaat32("SKEL_R_UpperArm");
const BONE_R_FORE: u32 = joaat32("SKEL_R_Forearm");
const BONE_R_HAND: u32 = joaat32("SKEL_R_Hand");

const TRACKED_HASHES: [u32; 12] = [
    BONE_SPINE1,  // 0
    BONE_SPINE2,  // 1
    BONE_HEAD,    // 2
    BONE_L_CLAV,  // 3
    BONE_L_UPPER, // 4
    BONE_L_FORE,  // 5
    BONE_L_HAND,  // 6
    BONE_R_CLAV,  // 7
    BONE_R_UPPER, // 8
    BONE_R_FORE,  // 9
    BONE_R_HAND,  // 10
    BONE_PELVIS,  // 11
];

const BONE_WATCH_ROOT: u32 = joaat32("Watch_Root");

/// Live skeleton anchor bones used to re-project root-parented accessories (`Watch_Root` and any
/// `part1+` accessory bones with `parent_idx <= 0`) from the untouched pre-IK pose onto the post-IK
/// pose so wristwatches and root-parented wearables never float at the hip while holding the chainsaw.
const ANCHOR_DEFS: [(&str, u32); 14] = [
    // 0..6: wrist / hand / forearm (strict candidate set for Watch_Root so hip-level idle never grabs spine)
    ("RB_L_Wrist01", joaat32("RB_L_Wrist01")),
    ("RB_R_Wrist01", joaat32("RB_R_Wrist01")),
    ("SKEL_L_Hand", joaat32("SKEL_L_Hand")),
    ("SKEL_R_Hand", joaat32("SKEL_R_Hand")),
    ("SKEL_L_Forearm", joaat32("SKEL_L_Forearm")),
    ("SKEL_R_Forearm", joaat32("SKEL_R_Forearm")),
    // 6..14: upper arm / head / neck / upper torso (additional candidates for non-watch part1+ root accessories)
    ("SKEL_L_UpperArm", joaat32("SKEL_L_UpperArm")),
    ("SKEL_R_UpperArm", joaat32("SKEL_R_UpperArm")),
    ("SKEL_Head", joaat32("SKEL_Head")),
    ("SKEL_Neck0", joaat32("SKEL_Neck0")),
    ("SKEL_Spine6", joaat32("SKEL_Spine6")),
    ("SKEL_Spine4", joaat32("SKEL_Spine4")),
    ("SKEL_Spine3", joaat32("SKEL_Spine3")),
    ("SKEL_Spine2", joaat32("SKEL_Spine2")),
];
const WATCH_ANCHOR_COUNT: usize = 6;
const MAX_ROOT_ACCESSORIES: usize = 32;
const ACCESSORY_SNAP_MAX_DIST_SQ: f32 = 0.28 * 0.28;

#[derive(Clone)]
struct RootAccessoryBone {
    bone_idx: i32,
    parent_idx: i32,
    is_watch: bool,
    name: String,
}

#[derive(Clone, Copy)]
struct BoneBindDef {
    bone_idx: i32,
    q_def: Quat,
}

#[derive(Clone, Copy)]
struct WristRollRig {
    hand_q_def: Quat,
    wrist03: Option<BoneBindDef>,
    wrist02: Option<BoneBindDef>,
    wrist01: Option<BoneBindDef>,
    mh_wrist: Option<BoneBindDef>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SawAnimMode {
    Inactive,
    PullStart,
    HoldIdle,
    StationaryCombo,
    SawThrust,
    WideSweep,
}

#[derive(Clone, Copy, Debug)]
pub struct SawPoseParams {
    pub mode: SawAnimMode,
    pub target_r_hand_obj: Vec3,
    pub target_l_hand_obj: Vec3,
    pub pole_r_obj: Vec3,
    pub pole_l_obj: Vec3,
    /// Upper-body twist in degrees (`+` = chest turns right toward `+X`, `-` = turns left toward `-X`).
    pub torso_twist_deg: f32,
    /// Upper-body forward lean in degrees (`+` = lean forward toward `+Y`, `-` = lean back).
    pub torso_lean_deg: f32,
    /// Right clavicle shoulder drive (`-1.0` = yank back/up on starter cord, `+1.0` = reach forward).
    pub r_clav_drive: f32,
    /// Left clavicle shoulder drive (`-1.0` = pull back, `+1.0` = reach forward/across).
    pub l_clav_drive: f32,
}

struct AnimState {
    mode: SawAnimMode,
    equip_started_ms: u64,
    mode_started_ms: u64,
    params: SawPoseParams,
    cached_ped: usize,
    cached_skel: usize,
    cached_total_bones: i32,
    cached_num_parts: u32,
    bone_indices: [i32; 12],
    anchor_indices: [i32; 14],
    root_accessories: Vec<RootAccessoryBone>,
    logged_accessories: bool,
    l_wrist: Option<WristRollRig>,
    r_wrist: Option<WristRollRig>,
    /// Exact final local `(q, optional t)` computed by `hook_pose_and_update_fused` this frame,
    /// re-applied idempotently by `hook_skeleton_update` so additive deltas never stack!
    cached_locals: Vec<(i32, Quat, Option<Vec3>)>,
}

static STATE: Mutex<AnimState> = Mutex::new(AnimState {
    mode: SawAnimMode::Inactive,
    equip_started_ms: 0,
    mode_started_ms: 0,
    params: SawPoseParams {
        mode: SawAnimMode::Inactive,
        target_r_hand_obj: Vec3::new(0.18, 0.11, 0.04),
        target_l_hand_obj: Vec3::new(0.08, 0.34, 0.14),
        pole_r_obj: Vec3::new(0.85, -0.45, -0.65),
        pole_l_obj: Vec3::new(-0.85, -0.35, -0.60),
        torso_twist_deg: 0.0,
        torso_lean_deg: 0.0,
        r_clav_drive: 0.0,
        l_clav_drive: 0.0,
    },
    cached_ped: 0,
    cached_skel: 0,
    cached_total_bones: 0,
    cached_num_parts: 0,
    bone_indices: [-1; 12],
    anchor_indices: [-1; 14],
    root_accessories: Vec::new(),
    logged_accessories: false,
    l_wrist: None,
    r_wrist: None,
    cached_locals: Vec::new(),
});

pub fn measured_posture() -> MeasuredPosture {
    MEASURED_POSTURE
        .try_lock()
        .map(|g| *g)
        .unwrap_or(MeasuredPosture {
            sh_mid: Vec3::new(0.0, 0.0, 0.42),
            pelvis: Vec3::ZERO,
            stand_sh_z: 0.42,
            crouch_w: 0.0,
        })
}

/// Reads the bind-pose default local quaternion from `crSkeletonData` (`[skel + 0x18] + 0x28`, stride `0x50`).
fn read_bone_default_q(skel: usize, bone_idx: i32) -> Quat {
    let part0_count = rd::<i32>(skel + 0x1D0).unwrap_or(0);
    let sd0 = rd::<usize>(skel + 0x18).unwrap_or(0);
    let bones_ptr = if is_valid_ptr(sd0) {
        rd::<usize>(sd0 + 0x28).unwrap_or(0)
    } else {
        0
    };
    if bone_idx >= 0 && bone_idx < part0_count && is_valid_ptr(bones_ptr) {
        let rec = bones_ptr + (bone_idx as usize) * 0x50;
        let q = rd::<[f32; 4]>(rec).unwrap_or([0.0, 0.0, 0.0, 1.0]);
        Quat::new(q[0], q[1], q[2], q[3]).normalize()
    } else {
        Quat::IDENTITY
    }
}

fn resolve_bind_def(skel: usize, name: &str) -> Option<BoneBindDef> {
    let idx = bone_index_from_tag(skel, joaat32(name));
    if idx < 0 {
        return None;
    }
    Some(BoneBindDef {
        bone_idx: idx,
        q_def: read_bone_default_q(skel, idx),
    })
}

fn resolve_wrist_rig(skel: usize, side: &str, hand_idx: i32) -> Option<WristRollRig> {
    if hand_idx < 0 {
        return None;
    }
    Some(WristRollRig {
        hand_q_def: read_bone_default_q(skel, hand_idx),
        wrist03: resolve_bind_def(skel, &format!("RB_{side}_Wrist03")),
        wrist02: resolve_bind_def(skel, &format!("RB_{side}_Wrist02")),
        wrist01: resolve_bind_def(skel, &format!("RB_{side}_Wrist01")),
        mh_wrist: resolve_bind_def(skel, &format!("MH_{side}_Wrist")),
    })
}

#[inline]
fn extract_twist_x_rad(dq: Quat) -> f32 {
    let (x, w) = if dq.w < 0.0 { (-dq.x, -dq.w) } else { (dq.x, dq.w) };
    2.0 * x.atan2(w)
}

fn is_skipped_root_part1_name(lower: &str) -> bool {
    lower.starts_with("oh_")
        || lower.starts_with("ik_")
        || lower.starts_with("xh_")
        || lower.starts_with("ch_")
        || lower.starts_with("wh_")
        || lower.starts_with("camera_")
        || lower.starts_with("capsule_")
        || lower.starts_with("fb_retargeting")
        || lower.contains("ground")
        || lower.contains("mover")
        || lower.contains("facing")
        || lower.contains("facial")
        || lower.contains("flipper")
        || lower.contains("flipflop")
        || lower.contains("foot")
        || lower.contains("toe")
        || lower.contains("heel")
}

/// Scans `part0` for `Watch_Root` (`parent = SKEL_ROOT`) and `part1+` attached drawable skeletons
/// for any root-parented (`parent_idx <= 0`) accessory bones that RAGE's expressions position
/// relative to `SKEL_ROOT` before `PoseAndUpdateFused`.
fn resolve_root_accessories(skel: usize) -> (i32, u32, Vec<RootAccessoryBone>) {
    let part0_count = rd::<i32>(skel + 0x1D0).unwrap_or(0);
    let total_bones = rd::<i32>(skel + 0x1D4).unwrap_or(0);
    let num_parts = rd::<u32>(skel + 0x14).unwrap_or(0);
    let mut out = Vec::new();
    if total_bones <= 0 || num_parts == 0 {
        return (total_bones, num_parts, out);
    }

    let sd0 = rd::<usize>(skel + 0x18).unwrap_or(0);
    let part0_parents = if is_valid_ptr(sd0) {
        rd::<usize>(sd0 + 0x40).unwrap_or(0)
    } else {
        0
    };
    let extra_parents = rd::<usize>(skel + 0x198).unwrap_or(0);

    // 1. Always check `Watch_Root` (570 in female / equivalent in male): its parent is `SKEL_ROOT` (0),
    //    with child `Watch_Case` (571), so our arm IK leaves it behind at the hip unless re-projected!
    let watch_idx = bone_index_from_tag(skel, BONE_WATCH_ROOT);
    if watch_idx >= 0 && watch_idx < total_bones {
        let p_idx = unsafe { get_bone_parent(watch_idx, part0_count, part0_parents, extra_parents) };
        if p_idx <= 0 {
            out.push(RootAccessoryBone {
                bone_idx: watch_idx,
                parent_idx: p_idx,
                is_watch: true,
                name: "Watch_Root".to_owned(),
            });
        }
    }

    // 2. Scan `part1+` attached wearable/accessory skeletons for any bone with `parent_idx <= 0`.
    let mut cum_idx = 0i32;
    let parts_capped = (num_parts as usize).min(32);
    for p in 0..parts_capped {
        let sd = rd::<usize>(skel + 0x18 + p * 8).unwrap_or(0);
        if !is_valid_ptr(sd) {
            break;
        }
        let cnt = rd::<u16>(sd + 0x6C).unwrap_or(0) as i32;
        if p >= 1 && cnt > 0 && out.len() < MAX_ROOT_ACCESSORIES {
            let bones_ptr = rd::<usize>(sd + 0x28).unwrap_or(0);
            for k in 0..cnt {
                if out.len() >= MAX_ROOT_ACCESSORIES {
                    break;
                }
                let bone_idx = cum_idx + k;
                if bone_idx < part0_count || bone_idx >= total_bones {
                    continue;
                }
                let parent_idx =
                    unsafe { get_bone_parent(bone_idx, part0_count, part0_parents, extra_parents) };
                if parent_idx > 0 {
                    continue;
                }

                let mut name_str: Option<String> = None;
                if is_valid_ptr(bones_ptr) {
                    let rec = bones_ptr + (k as usize) * 0x50;
                    let name_ptr = crate::sdk::safe_read::<usize>(rec + 0x30).unwrap_or(0);
                    if is_valid_ptr(name_ptr) {
                        let mut buf = [0u8; 64];
                        let mut len = 0usize;
                        while len < buf.len() {
                            let Some(ch) = crate::sdk::safe_read::<u8>(name_ptr + len) else {
                                break;
                            };
                            if ch == 0 {
                                break;
                            }
                            buf[len] = ch;
                            len += 1;
                        }
                        if len > 0
                            && let Ok(s) = std::str::from_utf8(&buf[..len])
                        {
                            name_str = Some(s.to_owned());
                        }
                    }
                }

                let name = name_str.unwrap_or_else(|| format!("part1_bone_{bone_idx}"));
                let lower = name.to_ascii_lowercase();
                if is_skipped_root_part1_name(&lower) {
                    continue;
                }
                out.push(RootAccessoryBone {
                    bone_idx,
                    parent_idx,
                    is_watch: lower.contains("watch"),
                    name,
                });
            }
        }
        cum_idx += cnt;
    }

    (total_bones, num_parts, out)
}

#[inline]
fn capture_rigid_offset(
    acc_pre_q: Quat,
    acc_pre_t: Vec3,
    anc_pre_q: Quat,
    anc_pre_t: Vec3,
) -> (Quat, Vec3) {
    let anc_qn = anc_pre_q.normalize();
    let rel_q = anc_qn.conj().mul(acc_pre_q.normalize()).normalize();
    let rel_t = anc_qn.conj().rotate_vec(acc_pre_t.sub(anc_pre_t));
    (rel_q, rel_t)
}

#[inline]
fn project_rigid_to_parent_local(
    rel_q: Quat,
    rel_t: Vec3,
    anc_post_q: Quat,
    anc_post_t: Vec3,
    parent_q: Quat,
    parent_t: Vec3,
    parent_s: Vec3,
) -> Option<(Quat, Vec3)> {
    let anc_qn = anc_post_q.normalize();
    let acc_post_q = anc_qn.mul(rel_q).normalize();
    let acc_post_t = anc_post_t.add(anc_qn.rotate_vec(rel_t));

    let pq_n = parent_q.normalize();
    let q_loc = pq_n.conj().mul(acc_post_q).normalize();
    let delta_t = pq_n.conj().rotate_vec(acc_post_t.sub(parent_t));
    let t_loc = Vec3::new(
        if parent_s.x.abs() > 1e-4 { delta_t.x / parent_s.x } else { delta_t.x },
        if parent_s.y.abs() > 1e-4 { delta_t.y / parent_s.y } else { delta_t.y },
        if parent_s.z.abs() > 1e-4 { delta_t.z / parent_s.z } else { delta_t.z },
    );
    if q_loc.is_finite() && t_loc.is_finite() {
        Some((q_loc, t_loc))
    } else {
        None
    }
}

pub fn set_equipped(ped: usize, params: SawPoseParams) {
    if params.mode == SawAnimMode::Inactive || !is_valid_ptr(ped) {
        stop_all();
        return;
    }
    let Some(skel) = entity_skeleton(ped) else {
        return;
    };
    PLAYER_PED.store(ped, Ordering::Release);
    PLAYER_SKEL.store(skel, Ordering::Release);

    let Ok(mut st) = STATE.lock() else { return };
    if st.cached_ped != ped || st.cached_skel != skel {
        for (i, &h) in TRACKED_HASHES.iter().enumerate() {
            st.bone_indices[i] = bone_index_from_tag(skel, h);
        }
        for (i, &(_, h)) in ANCHOR_DEFS.iter().enumerate() {
            st.anchor_indices[i] = bone_index_from_tag(skel, h);
        }
        let (tot, nparts, accs) = resolve_root_accessories(skel);
        st.cached_total_bones = tot;
        st.cached_num_parts = nparts;
        st.root_accessories = accs;
        st.logged_accessories = false;
        st.l_wrist = resolve_wrist_rig(skel, "L", st.bone_indices[6]);
        st.r_wrist = resolve_wrist_rig(skel, "R", st.bone_indices[10]);
        st.cached_locals.clear();
        st.cached_ped = ped;
        st.cached_skel = skel;
        // Reset standing shoulder baseline on character switch (Jason <-> Lucia)
        if let Ok(mut mp) = MEASURED_POSTURE.lock() {
            mp.stand_sh_z = 0.42;
            mp.crouch_w = 0.0;
        }
    }
    let now = now_ms();
    if st.mode == SawAnimMode::Inactive {
        st.equip_started_ms = now;
        st.cached_locals.clear();
        st.logged_accessories = false;
    }
    if st.mode != params.mode {
        st.mode = params.mode;
        st.mode_started_ms = now;
    }
    st.params = params;
    ACTIVE.store(true, Ordering::Release);
}

pub fn stop_all() {
    ACTIVE.store(false, Ordering::Release);
    PLAYER_PED.store(0, Ordering::Release);
    if let Ok(mut st) = STATE.lock() {
        st.mode = SawAnimMode::Inactive;
        st.params.mode = SawAnimMode::Inactive;
        st.cached_locals.clear();
    }
}

#[inline]
unsafe fn read_slot_qt(base: usize, slot: i16) -> (Quat, Vec3) {
    let p = base + (slot as usize) * 0x30;
    let q = rd::<[f32; 4]>(p).unwrap_or([0.0, 0.0, 0.0, 1.0]);
    let t = rd::<[f32; 4]>(p + 0x10).unwrap_or([0.0; 4]);
    (
        Quat::new(q[0], q[1], q[2], q[3]).normalize(),
        Vec3::new(t[0], t[1], t[2]),
    )
}

#[inline]
unsafe fn write_local_q(pose_buf: usize, slot: i16, q: Quat) -> Quat {
    let qn = q.normalize();
    let p = pose_buf + (slot as usize) * 0x30;
    unsafe {
        std::ptr::write_unaligned(p as *mut [f32; 4], [qn.x, qn.y, qn.z, qn.w]);
    }
    qn
}

#[inline]
unsafe fn write_local_qt(pose_buf: usize, slot: i16, q: Quat, t: Vec3) -> (Quat, Vec3) {
    let qn = q.normalize();
    let p = pose_buf + (slot as usize) * 0x30;
    unsafe {
        std::ptr::write_unaligned(p as *mut [f32; 4], [qn.x, qn.y, qn.z, qn.w]);
        // Preserve +0x1C (t_w / flags) and +0x20..+0x2F (local scale) untouched!
        std::ptr::write_unaligned((p + 0x10) as *mut [f32; 3], [t.x, t.y, t.z]);
    }
    (qn, t)
}

#[inline]
unsafe fn read_slot_qts(base: usize, slot: i16) -> (Quat, Vec3, Vec3) {
    let p = base + (slot as usize) * 0x30;
    let q = rd::<[f32; 4]>(p).unwrap_or([0.0, 0.0, 0.0, 1.0]);
    let t = rd::<[f32; 4]>(p + 0x10).unwrap_or([0.0; 4]);
    let s = rd::<[f32; 4]>(p + 0x20).unwrap_or([1.0, 1.0, 1.0, 0.0]);
    (
        Quat::new(q[0], q[1], q[2], q[3]).normalize(),
        Vec3::new(t[0], t[1], t[2]),
        Vec3::new(s[0], s[1], s[2]),
    )
}

/// Exact translation of `0x144DA5A50(skel, bone_idx)`: reads the skeletonData parent index
/// for both `part0` (`bone_idx < part0_count`) and attached `part1+` clothing/drawable bones (`[skel + 0x198]`).
#[inline]
unsafe fn get_bone_parent(bone_idx: i32, part0_count: i32, part0_parents: usize, extra_parents: usize) -> i32 {
    if bone_idx < part0_count {
        if is_valid_ptr(part0_parents) {
            rd::<i16>(part0_parents + (bone_idx as usize) * 2).unwrap_or(-1) as i32
        } else {
            -1
        }
    } else if is_valid_ptr(extra_parents) {
        let rel = (bone_idx - part0_count) as usize;
        rd::<i16>(extra_parents + rel * 2).unwrap_or(-1) as i32
    } else {
        -1
    }
}

/// Exact replica of `0x144DA5740`'s (`crSkeleton::PoseAndUpdateFused`) object-matrix rebuild pass
/// over `start_bone..end_bone`. Unlike `crSkeleton::Update` (`0x04DA_4DB0`), this handles
/// `parent_slot == -1` via `RVA_COMPUTE_BONE_OBJ` (`0x04DA_5AE0`) so `part1+` clothing/shirt/
/// attachment/hair bones inherit live transforms cleanly and NEVER snap to entity origin `(0, 0, 0)`!
unsafe fn rebuild_object_matrices_range(skel: usize, start_bone: i32, end_bone: i32) {
    let (Some(pose_buf), Some(part0_count), Some(total_bones), Some(active_slots)) = (
        rd::<usize>(skel),
        rd::<i32>(skel + 0x1D0),
        rd::<i32>(skel + 0x1D4),
        rd::<i32>(skel + 0x1D8),
    ) else {
        return;
    };
    if !is_valid_ptr(pose_buf) || total_bones <= 0 || active_slots <= 0 {
        return;
    }
    let start = start_bone.clamp(0, total_bones);
    let end = end_bone.clamp(start, total_bones);
    if start >= end {
        return;
    }
    let sd0 = rd::<usize>(skel + 0x18).unwrap_or(0);
    let part0_parents = if is_valid_ptr(sd0) {
        rd::<usize>(sd0 + 0x40).unwrap_or(0)
    } else {
        0
    };
    let extra_parents = rd::<usize>(skel + 0x198).unwrap_or(0);

    let n = active_slots as usize;
    let root_obj_ptr = pose_buf + n * 0x30;
    let obj_base = root_obj_ptr + 0x30;
    let remap_base = pose_buf + n * 0x60 + 0x30;

    let b = BASE.load(Ordering::Acquire);
    let compute_unremapped: Option<unsafe extern "win64" fn(usize, *mut [f32; 12], i32)> = if b != 0 {
        Some(unsafe { std::mem::transmute(b + RVA_COMPUTE_BONE_OBJ) })
    } else {
        None
    };

    #[repr(C, align(16))]
    struct Aligned12([f32; 12]);

    let r0 = rd::<[f32; 4]>(root_obj_ptr).unwrap_or([0.0, 0.0, 0.0, 1.0]);
    let r1 = rd::<[f32; 4]>(root_obj_ptr + 0x10).unwrap_or([0.0; 4]);
    let r2 = rd::<[f32; 4]>(root_obj_ptr + 0x20).unwrap_or([1.0, 1.0, 1.0, 0.0]);
    let root_q = Quat::new(r0[0], r0[1], r0[2], r0[3]);
    let root_t = Vec3::new(r1[0], r1[1], r1[2]);
    let root_s = Vec3::new(r2[0], r2[1], r2[2]);

    for bone_idx in start..end {
        let slot = rd::<i16>(remap_base + (bone_idx as usize) * 2).unwrap_or(-1);
        if slot < 0 || (slot as i32) >= active_slots {
            continue;
        }
        let local_ptr = pose_buf + (slot as usize) * 0x30;
        let lq_r = rd::<[f32; 4]>(local_ptr).unwrap_or([0.0, 0.0, 0.0, 1.0]);
        let lt_r = rd::<[f32; 4]>(local_ptr + 0x10).unwrap_or([0.0; 4]);
        let ls_r = rd::<[f32; 4]>(local_ptr + 0x20).unwrap_or([1.0, 1.0, 1.0, 0.0]);
        let lq = Quat::new(lq_r[0], lq_r[1], lq_r[2], lq_r[3]);
        let lt = Vec3::new(lt_r[0], lt_r[1], lt_r[2]);
        let ls = Vec3::new(ls_r[0], ls_r[1], ls_r[2]);

        let parent_idx = unsafe { get_bone_parent(bone_idx, part0_count, part0_parents, extra_parents) };
        let (pq, pt, ps) = if parent_idx < 0 || parent_idx >= total_bones {
            (root_q, root_t, root_s)
        } else {
            let pslot = rd::<i16>(remap_base + (parent_idx as usize) * 2).unwrap_or(-1);
            if pslot >= 0 && (pslot as i32) < active_slots {
                let pp = obj_base + (pslot as usize) * 0x30;
                let p0 = rd::<[f32; 4]>(pp).unwrap_or([0.0, 0.0, 0.0, 1.0]);
                let p1 = rd::<[f32; 4]>(pp + 0x10).unwrap_or([0.0; 4]);
                let p2 = rd::<[f32; 4]>(pp + 0x20).unwrap_or([1.0, 1.0, 1.0, 0.0]);
                (
                    Quat::new(p0[0], p0[1], p0[2], p0[3]),
                    Vec3::new(p1[0], p1[1], p1[2]),
                    Vec3::new(p2[0], p2[1], p2[2]),
                )
            } else if let Some(f) = compute_unremapped {
                let mut tmp = Aligned12([0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 0.0]);
                unsafe { f(skel, &mut tmp.0, parent_idx) };
                (
                    Quat::new(tmp.0[0], tmp.0[1], tmp.0[2], tmp.0[3]),
                    Vec3::new(tmp.0[4], tmp.0[5], tmp.0[6]),
                    Vec3::new(tmp.0[8], tmp.0[9], tmp.0[10]),
                )
            } else {
                (Quat::IDENTITY, Vec3::ZERO, Vec3::new(1.0, 1.0, 1.0))
            }
        };

        let oq = pq.mul(lq);
        let scaled_lt = Vec3::new(ps.x * lt.x, ps.y * lt.y, ps.z * lt.z);
        let ot = pt.add(pq.rotate_vec(scaled_lt));
        let os = Vec3::new(ps.x * ls.x, ps.y * ls.y, ps.z * ls.z);

        let dst = obj_base + (slot as usize) * 0x30;
        unsafe {
            std::ptr::write_unaligned(dst as *mut [f32; 4], [oq.x, oq.y, oq.z, oq.w]);
            std::ptr::write_unaligned((dst + 0x10) as *mut [f32; 4], [ot.x, ot.y, ot.z, 0.0]);
            std::ptr::write_unaligned((dst + 0x20) as *mut [f32; 4], [os.x, os.y, os.z, 0.0]);
        }
    }
}

/// Applies an exact character-object-space rotation delta `dq_obj` to `slot`'s local quaternion
/// without depending on RAGE's bone-local rest axis convention, returning the written local quat.
#[inline]
unsafe fn apply_obj_delta(pose_buf: usize, obj_base: usize, slot: i16, dq_obj: Quat) -> Option<Quat> {
    if slot < 0 {
        return None;
    }
    let (q_loc, _) = unsafe { read_slot_qt(pose_buf, slot) };
    let (q_obj, _) = unsafe { read_slot_qt(obj_base, slot) };
    let q_loc_delta = q_obj.conj().mul(dq_obj).mul(q_obj);
    Some(unsafe { write_local_q(pose_buf, slot, q_loc.mul(q_loc_delta)) })
}

/// Exact analytical Law-of-Cosines 2-bone Arm IK in character object space (`+X` right, `+Y` fwd, `+Z` up).
/// Returns `Some((q_upper_out, q_fore_out))` written to `pose_buf`.
unsafe fn solve_two_bone_arm_ik(
    pose_buf: usize,
    obj_base: usize,
    clav_slot: i16,
    upper_slot: i16,
    fore_slot: i16,
    hand_slot: i16,
    target_obj: Vec3,
    pole_hint: Vec3,
    weight: f32,
) -> Option<(Quat, Quat)> {
    if clav_slot < 0 || upper_slot < 0 || fore_slot < 0 || hand_slot < 0 || weight <= 0.001 {
        return None;
    }

    let (q_clav_obj, _) = unsafe { read_slot_qt(obj_base, clav_slot) };
    let (q_upper_obj, s_pos) = unsafe { read_slot_qt(obj_base, upper_slot) };
    let (q_fore_obj, e_pos) = unsafe { read_slot_qt(obj_base, fore_slot) };
    let (_, w_pos) = unsafe { read_slot_qt(obj_base, hand_slot) };

    let (q_upper_loc_cur, _) = unsafe { read_slot_qt(pose_buf, upper_slot) };
    let (q_fore_loc_cur, _) = unsafe { read_slot_qt(pose_buf, fore_slot) };

    let u_vec = e_pos.sub(s_pos);
    let f_vec = w_pos.sub(e_pos);
    let l1 = u_vec.len();
    let l2 = f_vec.len();
    if l1 < 0.08 || l2 < 0.08 || l1 > 0.70 || l2 > 0.70 {
        return None;
    }

    let to_tgt = target_obj.sub(s_pos);
    let raw_d = to_tgt.len();
    let min_d = (l1 - l2).abs() + 0.03;
    let max_d = (l1 + l2) * 0.985;
    let d = raw_d.clamp(min_d, max_d);
    let dir = to_tgt.normalize_or(Vec3::FWD);

    let cos_a = ((l1 * l1 + d * d - l2 * l2) / (2.0 * l1 * d)).clamp(-0.999, 0.999);
    let sin_a = (1.0 - cos_a * cos_a).max(0.0).sqrt();

    let bend_raw = pole_hint.sub(dir.scale(pole_hint.dot(dir)));
    let bend_dir = bend_raw.normalize_or(Vec3::new(0.0, 0.0, -1.0));

    let e_target = s_pos
        .add(dir.scale(l1 * cos_a))
        .add(bend_dir.scale(l1 * sin_a));

    let u_cur = u_vec.scale(1.0 / l1);
    let u_des = e_target.sub(s_pos).normalize_or(u_cur);
    let dq_s_obj = Quat::from_to(u_cur, u_des);
    let q_upper_obj_new = dq_s_obj.mul(q_upper_obj).normalize();
    let q_upper_loc_new = q_clav_obj.conj().mul(q_upper_obj_new).normalize();

    let f_cur = f_vec.scale(1.0 / l2);
    let f_after_s = dq_s_obj.rotate_vec(f_cur);
    let f_des = target_obj.sub(e_target).normalize_or(f_after_s);
    let dq_e_obj = Quat::from_to(f_after_s, f_des);
    let q_fore_obj_mid = dq_s_obj.mul(q_fore_obj).normalize();
    let q_fore_obj_new = dq_e_obj.mul(q_fore_obj_mid).normalize();
    let q_fore_loc_new = q_upper_obj_new.conj().mul(q_fore_obj_new).normalize();

    let q_u_out = if weight >= 0.999 {
        q_upper_loc_new
    } else {
        q_upper_loc_cur.slerp(q_upper_loc_new, weight)
    };
    let q_f_out = if weight >= 0.999 {
        q_fore_loc_new
    } else {
        q_fore_loc_cur.slerp(q_fore_loc_new, weight)
    };

    let qu = unsafe { write_local_q(pose_buf, upper_slot, q_u_out) };
    let qf = unsafe { write_local_q(pose_buf, fore_slot, q_f_out) };
    Some((qu, qf))
}

/// Runs ONCE per frame inside `hook_pose_and_update_fused` on the untouched vanilla skeleton:
/// 1. Measures true pre-mod `sh_mid` & `pelvis` for smooth, flap-free crouch detection
/// 2. Applies spine/clavicle deltas -> rebuilds `part0` object matrices
/// 3. Applies head counter-rotation + 2-bone arm IK + shoulder/elbow/wrist helper cleanup
/// 4. Saves final local quaternions in `st.cached_locals` and rebuilds ALL `0..total_bones`
///    (`part0` + `part1+` clothing/shirt/attachment bones) with `RVA_COMPUTE_BONE_OBJ`!
unsafe fn solve_and_apply_chainsaw_pose(skel: usize) {
    if !ACTIVE.load(Ordering::Relaxed)
        || skel != PLAYER_SKEL.load(Ordering::Relaxed)
        || !is_valid_ptr(skel)
    {
        return;
    }
    let Ok(mut st) = STATE.try_lock() else { return };
    if st.mode == SawAnimMode::Inactive {
        return;
    }

    let (Some(pose_buf), Some(part0_count), Some(total_bones), Some(active_slots)) = (
        rd::<usize>(skel),
        rd::<i32>(skel + 0x1D0),
        rd::<i32>(skel + 0x1D4),
        rd::<i32>(skel + 0x1D8),
    ) else {
        return;
    };
    if !is_valid_ptr(pose_buf) || total_bones <= 0 || active_slots <= 0 {
        return;
    }

    // Re-scan root-parented accessories (`Watch_Root` + `part1+` bones with `parent <= 0`) whenever
    // the player equips/swaps outfits, watches, or accessories mid-session.
    let num_parts = rd::<u32>(skel + 0x14).unwrap_or(0);
    if total_bones != st.cached_total_bones || num_parts != st.cached_num_parts {
        let (tot, nparts, accs) = resolve_root_accessories(skel);
        st.cached_total_bones = tot;
        st.cached_num_parts = nparts;
        st.root_accessories = accs;
        st.logged_accessories = false;
    }

    let n = active_slots as usize;
    let root_obj_ptr = pose_buf + n * 0x30;
    let obj_base = root_obj_ptr + 0x30;
    let remap_base = pose_buf + n * 0x60 + 0x30;

    let slot_for_bone = |idx: i32| -> i16 {
        if idx < 0 || idx >= total_bones {
            return -1;
        }
        let s = rd::<i16>(remap_base + (idx as usize) * 2).unwrap_or(-1);
        if s >= 0 && (s as i32) < active_slots { s } else { -1 }
    };

    // 0. Snapshot every root-parented accessory (`Watch_Root` and `part1+` bones with `parent <= 0`)
    //    in its nearest live anchor bone's untouched pre-IK frame BEFORE we modify spine/arms!
    #[derive(Clone, Copy)]
    struct SnappedAcc {
        acc_idx: usize,
        anchor_slot_idx: usize,
        rel_q: Quat,
        rel_t: Vec3,
        dist_m: f32,
    }
    let mut snapped: [Option<SnappedAcc>; MAX_ROOT_ACCESSORIES] = [None; MAX_ROOT_ACCESSORIES];
    let mut snapped_len = 0usize;
    if !st.root_accessories.is_empty() {
        let mut anc_pre: [Option<(Quat, Vec3)>; 14] = [None; 14];
        for (ai, &abone) in st.anchor_indices.iter().enumerate() {
            let aslot = slot_for_bone(abone);
            if aslot >= 0 {
                let qt = unsafe { read_slot_qt(obj_base, aslot) };
                if qt.1.is_finite() {
                    anc_pre[ai] = Some(qt);
                }
            }
        }
        for (acc_i, acc) in st.root_accessories.iter().enumerate() {
            if snapped_len >= MAX_ROOT_ACCESSORIES {
                break;
            }
            let aslot = slot_for_bone(acc.bone_idx);
            if aslot < 0 {
                continue;
            }
            let (q_acc_pre, t_acc_pre) = unsafe { read_slot_qt(obj_base, aslot) };
            // Unused `Watch_Root` rests at bind floor `(0, 0, -0.968)`; skip non-finite / floor-parked bones.
            if !t_acc_pre.is_finite() || t_acc_pre.len_sq() < 1e-6 || t_acc_pre.z < -0.88 {
                continue;
            }
            let max_anc = if acc.is_watch { WATCH_ANCHOR_COUNT } else { ANCHOR_DEFS.len() };
            let mut best_ai: Option<usize> = None;
            let mut best_d2 = ACCESSORY_SNAP_MAX_DIST_SQ;
            for ai in 0..max_anc {
                if let Some((_, anc_t)) = anc_pre[ai] {
                    let d2 = t_acc_pre.sub(anc_t).len_sq();
                    if d2 < best_d2 {
                        best_d2 = d2;
                        best_ai = Some(ai);
                    }
                }
            }
            if let Some(ai) = best_ai
                && let Some((anc_q, anc_t)) = anc_pre[ai]
            {
                let (rel_q, rel_t) = capture_rigid_offset(q_acc_pre, t_acc_pre, anc_q, anc_t);
                snapped[snapped_len] = Some(SnappedAcc {
                    acc_idx: acc_i,
                    anchor_slot_idx: ai,
                    rel_q,
                    rel_t,
                    dist_m: best_d2.sqrt(),
                });
                snapped_len += 1;
            }
        }
    }

    let b_spine1 = st.bone_indices[0];
    let b_spine2 = st.bone_indices[1];
    let b_head = st.bone_indices[2];
    let b_l_clav = st.bone_indices[3];
    let b_l_upper = st.bone_indices[4];
    let b_l_fore = st.bone_indices[5];
    let b_l_hand = st.bone_indices[6];
    let b_r_clav = st.bone_indices[7];
    let b_r_upper = st.bone_indices[8];
    let b_r_fore = st.bone_indices[9];
    let b_r_hand = st.bone_indices[10];
    let b_pelvis = st.bone_indices[11];

    let s_spine1 = slot_for_bone(b_spine1);
    let s_spine2 = slot_for_bone(b_spine2);
    let s_head = slot_for_bone(b_head);
    let s_l_clav = slot_for_bone(b_l_clav);
    let s_l_upper = slot_for_bone(b_l_upper);
    let s_l_fore = slot_for_bone(b_l_fore);
    let s_l_hand = slot_for_bone(b_l_hand);
    let s_r_clav = slot_for_bone(b_r_clav);
    let s_r_upper = slot_for_bone(b_r_upper);
    let s_r_fore = slot_for_bone(b_r_fore);
    let s_r_hand = slot_for_bone(b_r_hand);
    let s_pelvis = slot_for_bone(b_pelvis);

    // 1. Measure live pre-mod 3D shoulder midpoint & pelvis ONCE per frame from vanilla pose!
    //    Uses a gentle upright EMA (never a one-way max() ratchet) + pelvis drop gating so
    //    normal standing/walking NEVER false-triggers crouch.
    if s_l_upper >= 0 && s_r_upper >= 0 {
        let (_, l_sh) = unsafe { read_slot_qt(obj_base, s_l_upper) };
        let (_, r_sh) = unsafe { read_slot_qt(obj_base, s_r_upper) };
        let sh_mid = l_sh.add(r_sh).scale(0.5);
        let pelvis = if s_pelvis >= 0 {
            unsafe { read_slot_qt(obj_base, s_pelvis) }.1
        } else {
            Vec3::ZERO
        };
        if sh_mid.is_finite()
            && sh_mid.x.abs() < 0.65
            && sh_mid.y.abs() < 0.75
            && sh_mid.z > -0.60
            && sh_mid.z < 0.95
            && let Ok(mut mp) = MEASURED_POSTURE.try_lock()
        {
            // Smoothly track upright standing shoulder Z (Jason ~0.40-0.44m, Lucia ~0.37-0.41m)
            if pelvis.z > -0.04 && sh_mid.z > 0.35 && sh_mid.z < 0.49 && (sh_mid.y - pelvis.y) < 0.15 {
                mp.stand_sh_z = (mp.stand_sh_z + (sh_mid.z - mp.stand_sh_z) * 0.04).clamp(0.37, 0.47);
            }
            let sh_drop = (mp.stand_sh_z - sh_mid.z).max(0.0);
            let drop_w = smoothstep((sh_drop - 0.09) / 0.12);
            let pelvis_w = smoothstep((-0.045 - pelvis.z) / 0.055);
            let target_crouch = (drop_w * pelvis_w).clamp(0.0, 1.0);
            mp.sh_mid = sh_mid;
            mp.pelvis = pelvis;
            mp.crouch_w += (target_crouch - mp.crouch_w) * 0.20;
        }
    }

    let now = now_ms();
    let equip_s = now.saturating_sub(st.equip_started_ms) as f32 * 0.001;
    let w = smoothstep(equip_s / 0.16);
    if w <= 0.001 {
        st.cached_locals.clear();
        return;
    }

    let p = st.params;
    let twist_rad = p.torso_twist_deg.clamp(-32.0, 32.0).to_radians() * w;
    let lean_rad = p.torso_lean_deg.clamp(-14.0, 22.0).to_radians() * w;

    st.cached_locals.clear();

    // 2. Object-space torso twist & forward lean distributed smoothly across Spine1 & Spine2
    for (b_idx, s_slot, frac) in [(b_spine1, s_spine1, 0.52f32), (b_spine2, s_spine2, 0.48f32)] {
        let dq_twist = Quat::from_axis_angle(Vec3::UP, -twist_rad * frac);
        let dq_lean = Quat::from_axis_angle(Vec3::RIGHT, -lean_rad * frac);
        if let Some(q) = unsafe { apply_obj_delta(pose_buf, obj_base, s_slot, dq_twist.mul(dq_lean)) } {
            st.cached_locals.push((b_idx, q, None));
        }
    }

    // 3. Subtle clavicle protraction & elevation so shoulders roll naturally with slashes & pull-start
    let r_drv = p.r_clav_drive.clamp(-1.0, 1.0) * w;
    if r_drv.abs() > 0.01 {
        let dq_r_clav = Quat::from_axis_angle(Vec3::UP, r_drv * 8.0f32.to_radians())
            .mul(Quat::from_axis_angle(Vec3::FWD, r_drv.min(0.0) * 10.0f32.to_radians()));
        if let Some(q) = unsafe { apply_obj_delta(pose_buf, obj_base, s_r_clav, dq_r_clav) } {
            st.cached_locals.push((b_r_clav, q, None));
        }
    }
    let l_drv = p.l_clav_drive.clamp(-1.0, 1.0) * w;
    if l_drv.abs() > 0.01 {
        let dq_l_clav = Quat::from_axis_angle(Vec3::UP, -l_drv * 8.0f32.to_radians());
        if let Some(q) = unsafe { apply_obj_delta(pose_buf, obj_base, s_l_clav, dq_l_clav) } {
            st.cached_locals.push((b_l_clav, q, None));
        }
    }

    // 4. Rebuild `part0` object matrices cleanly (exact `0x144DA5740` pass, NOT `0x04DA_4DB0`!)
    //    so head counter-rotation & 2-bone Arm IK read exact post-spine shoulder positions!
    let p0_end = if part0_count > 0 { part0_count.min(total_bones) } else { total_bones };
    unsafe { rebuild_object_matrices_range(skel, 0, p0_end) };

    // 5. Counter-rotate `SKEL_Head` in object space so gaze stays locked forward on target
    if s_head >= 0 && (twist_rad.abs() > 0.005 || lean_rad.abs() > 0.005) {
        let dq_head = Quat::from_axis_angle(Vec3::UP, twist_rad * 0.55)
            .mul(Quat::from_axis_angle(Vec3::RIGHT, lean_rad * 0.45));
        if let Some(q) = unsafe { apply_obj_delta(pose_buf, obj_base, s_head, dq_head) } {
            st.cached_locals.push((b_head, q, None));
        }
    }

    // 6. Exact 2-bone analytical IK for BOTH arms with stance-aware elbow poles
    if let Some((qu, qf)) = unsafe {
        solve_two_bone_arm_ik(
            pose_buf,
            obj_base,
            s_l_clav,
            s_l_upper,
            s_l_fore,
            s_l_hand,
            p.target_l_hand_obj,
            p.pole_l_obj,
            w,
        )
    } {
        st.cached_locals.push((b_l_upper, qu, None));
        st.cached_locals.push((b_l_fore, qf, None));
    }
    if let Some((qu, qf)) = unsafe {
        solve_two_bone_arm_ik(
            pose_buf,
            obj_base,
            s_r_clav,
            s_r_upper,
            s_r_fore,
            s_r_hand,
            p.target_r_hand_obj,
            p.pole_r_obj,
            w,
        )
    } {
        st.cached_locals.push((b_r_upper, qu, None));
        st.cached_locals.push((b_r_fore, qf, None));
    }

    // 7. Relax `SKEL_L/R_Hand` toward their true `crSkeletonData` bind default (`hand_q_def`, NOT
    //    raw `Quat::IDENTITY`) and distribute forearm pronation twist cleanly across `RB_*_Wrist03..01`!
    //    (Leave `RB_*_Shoulder*` / `BM_*_Forearm` / `MH_*_Elbow*` untouched so bicep/deltoid anatomy
    //    stays smooth; `hook_secmo_sync_node_flags` handles T-shirt sleeve skinning natively!)
    let l_wrist = st.l_wrist;
    let r_wrist = st.r_wrist;
    let axis_x = Vec3::new(1.0, 0.0, 0.0);
    for (b_hand, s_hand, wrig_opt) in [
        (b_l_hand, s_l_hand, l_wrist),
        (b_r_hand, s_r_hand, r_wrist),
    ] {
        if s_hand < 0 {
            continue;
        }
        let hand_q_def = wrig_opt.map(|r| r.hand_q_def).unwrap_or(Quat::IDENTITY);
        let (q_h, _) = unsafe { read_slot_qt(pose_buf, s_hand) };
        let q_hand_out = unsafe { write_local_q(pose_buf, s_hand, q_h.slerp(hand_q_def, 0.78 * w)) };
        st.cached_locals.push((b_hand, q_hand_out, None));

        if let Some(wrig) = wrig_opt {
            let dq = wrig.hand_q_def.conj().mul(q_hand_out).normalize();
            let twist = extract_twist_x_rad(dq);
            for (b_opt, frac) in [
                (wrig.wrist03, 0.25f32),
                (wrig.wrist02, 0.50f32),
                (wrig.wrist01, 0.75f32),
                (wrig.mh_wrist, 0.90f32),
            ] {
                if let Some(bdef) = b_opt {
                    let ws = slot_for_bone(bdef.bone_idx);
                    if ws >= 0 {
                        let target_q = bdef.q_def.mul(Quat::from_axis_angle(axis_x, twist * frac)).normalize();
                        let (q_cur, _) = unsafe { read_slot_qt(pose_buf, ws) };
                        let q_out = unsafe { write_local_q(pose_buf, ws, q_cur.slerp(target_q, w)) };
                        st.cached_locals.push((bdef.bone_idx, q_out, None));
                    }
                }
            }
        }
    }

    // 8. Exact object-matrix rebuild over ALL `0..total_bones` (`part0` + `part1+` clothing!)
    //    so all anchor bones (`RB_*_Wrist01`, `SKEL_*_Hand`, `SKEL_Head`, `SKEL_Spine*`) have final post-IK matrices.
    unsafe { rebuild_object_matrices_range(skel, 0, total_bones) };

    // 9. Re-project snapped root-parented accessories (`Watch_Root` + `part1+` bones with `parent <= 0`)
    //    onto their anchor's post-IK transform and rebuild `min_acc_idx..total_bones` so `Watch_Case`
    //    and any attached accessory children ride locked to the wrist/body with zero floating!
    if snapped_len > 0 {
        let r0 = rd::<[f32; 4]>(root_obj_ptr).unwrap_or([0.0, 0.0, 0.0, 1.0]);
        let r1 = rd::<[f32; 4]>(root_obj_ptr + 0x10).unwrap_or([0.0; 4]);
        let r2 = rd::<[f32; 4]>(root_obj_ptr + 0x20).unwrap_or([1.0, 1.0, 1.0, 0.0]);
        let root_q = Quat::new(r0[0], r0[1], r0[2], r0[3]);
        let root_t = Vec3::new(r1[0], r1[1], r1[2]);
        let root_s = Vec3::new(r2[0], r2[1], r2[2]);

        let b = BASE.load(Ordering::Acquire);
        let compute_unremapped: Option<unsafe extern "win64" fn(usize, *mut [f32; 12], i32)> =
            if b != 0 {
                Some(unsafe { std::mem::transmute(b + RVA_COMPUTE_BONE_OBJ) })
            } else {
                None
            };
        #[repr(C, align(16))]
        struct Aligned12([f32; 12]);

        let mut min_acc_idx = total_bones;
        let should_log = !st.logged_accessories;
        let mut log_items: Vec<String> = if should_log { Vec::new() } else { Vec::new() };

        for i in 0..snapped_len {
            let Some(sn) = snapped[i] else { continue };
            let acc_bone_idx = st.root_accessories[sn.acc_idx].bone_idx;
            let acc_parent_idx = st.root_accessories[sn.acc_idx].parent_idx;
            let acc_slot = slot_for_bone(acc_bone_idx);
            let anc_slot = slot_for_bone(st.anchor_indices[sn.anchor_slot_idx]);
            if acc_slot < 0 || anc_slot < 0 {
                continue;
            }
            let (anc_post_q, anc_post_t) = unsafe { read_slot_qt(obj_base, anc_slot) };
            let (pq, pt, ps) = if acc_parent_idx < 0 || acc_parent_idx >= total_bones {
                (root_q, root_t, root_s)
            } else {
                let pslot = slot_for_bone(acc_parent_idx);
                if pslot >= 0 {
                    unsafe { read_slot_qts(obj_base, pslot) }
                } else if let Some(f) = compute_unremapped {
                    let mut tmp =
                        Aligned12([0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 0.0]);
                    unsafe { f(skel, &mut tmp.0, acc_parent_idx) };
                    (
                        Quat::new(tmp.0[0], tmp.0[1], tmp.0[2], tmp.0[3]),
                        Vec3::new(tmp.0[4], tmp.0[5], tmp.0[6]),
                        Vec3::new(tmp.0[8], tmp.0[9], tmp.0[10]),
                    )
                } else {
                    (Quat::IDENTITY, Vec3::ZERO, Vec3::new(1.0, 1.0, 1.0))
                }
            };

            if let Some((q_loc, t_loc)) =
                project_rigid_to_parent_local(sn.rel_q, sn.rel_t, anc_post_q, anc_post_t, pq, pt, ps)
            {
                let (qw, tw) = unsafe { write_local_qt(pose_buf, acc_slot, q_loc, t_loc) };
                st.cached_locals.push((acc_bone_idx, qw, Some(tw)));
                if acc_bone_idx < min_acc_idx {
                    min_acc_idx = acc_bone_idx;
                }
                if should_log {
                    log_items.push(format!(
                        "{}[{}]->{}({:.1}cm)",
                        st.root_accessories[sn.acc_idx].name,
                        acc_bone_idx,
                        ANCHOR_DEFS[sn.anchor_slot_idx].0,
                        sn.dist_m * 100.0
                    ));
                }
            }
        }

        if min_acc_idx < total_bones {
            unsafe { rebuild_object_matrices_range(skel, min_acc_idx, total_bones) };
        }
        if should_log {
            st.logged_accessories = true;
            tracing::info!(
                "chainsaw[acc]: bound {}/{} root accessories (total_bones={total_bones}, parts={num_parts}): [{}]",
                log_items.len(),
                st.root_accessories.len(),
                log_items.join(", ")
            );
        }
    } else if !st.logged_accessories {
        st.logged_accessories = true;
        tracing::info!(
            "chainsaw[acc]: 0/{} root accessories active within 28cm (total_bones={total_bones}, parts={num_parts})",
            st.root_accessories.len()
        );
    }
}

/// Idempotent re-application for subsequent `crSkeleton::Update` calls in the same frame:
/// writes our cached absolute local `(q, optional t)` (ZERO additive stacking!) and rebuilds all
/// `0..total_bones` (`part0` + `part1+` clothing & accessories) using `0x144DA5740`'s exact pass!
unsafe fn reapply_cached_pose_and_rebuild(skel: usize) -> bool {
    if !ACTIVE.load(Ordering::Relaxed)
        || skel != PLAYER_SKEL.load(Ordering::Relaxed)
        || !is_valid_ptr(skel)
    {
        return false;
    }
    let Ok(st) = STATE.try_lock() else { return false };
    if st.mode == SawAnimMode::Inactive || st.cached_locals.is_empty() {
        return false;
    }
    let (Some(pose_buf), Some(total_bones), Some(active_slots)) = (
        rd::<usize>(skel),
        rd::<i32>(skel + 0x1D4),
        rd::<i32>(skel + 0x1D8),
    ) else {
        return false;
    };
    if !is_valid_ptr(pose_buf) || total_bones <= 0 || active_slots <= 0 {
        return false;
    }
    let n = active_slots as usize;
    let remap_base = pose_buf + n * 0x60 + 0x30;
    for &(bone_idx, q, t_opt) in &st.cached_locals {
        if bone_idx >= 0 && bone_idx < total_bones {
            let slot = rd::<i16>(remap_base + (bone_idx as usize) * 2).unwrap_or(-1);
            if slot >= 0 && (slot as i32) < active_slots {
                if let Some(t) = t_opt {
                    unsafe { write_local_qt(pose_buf, slot, q, t) };
                } else {
                    unsafe { write_local_q(pose_buf, slot, q) };
                }
            }
        }
    }
    drop(st);
    unsafe { rebuild_object_matrices_range(skel, 0, total_bones) };
    true
}

pub unsafe extern "win64" fn hook_skeleton_update(skel: usize) {
    if unsafe { reapply_cached_pose_and_rebuild(skel) } {
        return;
    }
    let orig = ORIG_SKEL_UPDATE.load(Ordering::Acquire);
    if orig != 0 {
        let f: unsafe extern "win64" fn(usize) = unsafe { std::mem::transmute(orig) };
        unsafe { f(skel) };
    }
}

pub unsafe extern "win64" fn hook_pose_and_update_fused(skel: usize, frame_data: usize, remap: usize) {
    let orig = ORIG_POSE_UPDATE.load(Ordering::Acquire);
    if orig != 0 {
        let f: unsafe extern "win64" fn(usize, usize, usize) = unsafe { std::mem::transmute(orig) };
        unsafe { f(skel, frame_data, remap) };
    }

    unsafe { solve_and_apply_chainsaw_pose(skel) };
}

/// Returns the `CAnimDirectorComponentSecMo*` if this SecMo callback belongs to the player ped
/// while the Chainsaw is actively equipped (`ACTIVE == true`).
#[inline]
fn secmo_active_player_comp(ctx: usize) -> Option<usize> {
    if !ACTIVE.load(Ordering::Relaxed) || !is_valid_ptr(ctx) {
        return None;
    }
    let comp = rd::<usize>(ctx).filter(|&p| is_valid_ptr(p))?;
    let anim_dir = rd::<usize>(comp + 0x08).filter(|&p| is_valid_ptr(p))?;
    let ent = rd::<usize>(anim_dir)?;
    let player = PLAYER_PED.load(Ordering::Relaxed);
    if player != 0 && ent == player {
        Some(comp)
    } else {
        None
    }
}

/// Detour of `CAnimDirectorComponentSecMo::SyncNodeFlags(ctx, node)` (`0x02BA_5D80`).
/// Temporarily switches `crmtNodeCloth` / `crmtNodeSecondaryMotion` into pure GPU skeleton-skinned
/// mode (`+0x1F0 &= !0x7C`, `+0x184/+0x188 = 3.0`, `+0x18C = 0.0`) ONLY for the player ped while
/// holding the Chainsaw, then immediately restores the exact original component fields.
/// This makes shirt/jacket sleeves skin directly to our live IK arm bones instead of simulating
/// against the pre-IK vanilla Machete idle pose (arms down at sides)!
pub unsafe extern "win64" fn hook_secmo_sync_node_flags(ctx: usize, node: usize) {
    let orig_addr = ORIG_SECMO_SYNC_NODE_FLAGS.load(Ordering::Acquire);
    if orig_addr == 0 {
        return;
    }
    let orig: unsafe extern "win64" fn(usize, usize) = unsafe { std::mem::transmute(orig_addr) };
    if let Some(comp) = secmo_active_player_comp(ctx) {
        unsafe {
            let p_1f0 = (comp + 0x1F0) as *mut u8;
            let p_184 = (comp + 0x184) as *mut f32;
            let p_188 = (comp + 0x188) as *mut f32;
            let p_18c = (comp + 0x18C) as *mut f32;
            let orig_1f0 = p_1f0.read();
            let orig_184 = p_184.read_unaligned();
            let orig_188 = p_188.read_unaligned();
            let orig_18c = p_18c.read_unaligned();
            p_1f0.write(orig_1f0 & !0x7C);
            p_184.write_unaligned(3.0f32);
            p_188.write_unaligned(3.0f32);
            p_18c.write_unaligned(0.0f32);
            orig(ctx, node);
            p_1f0.write(orig_1f0);
            p_184.write_unaligned(orig_184);
            p_188.write_unaligned(orig_188);
            p_18c.write_unaligned(orig_18c);
        }
    } else {
        unsafe { orig(ctx, node) };
    }
}

/// Detour of `CAnimDirectorComponentSecMo::InitNodeFlags(ctx, node)` (`0x02BA_64C0`).
/// Ensures outfit/cloth rebuilds while holding the Chainsaw also initialize in pure skinned mode.
pub unsafe extern "win64" fn hook_secmo_init_node_flags(ctx: usize, node: usize) {
    let orig_addr = ORIG_SECMO_INIT_NODE_FLAGS.load(Ordering::Acquire);
    if orig_addr == 0 {
        return;
    }
    let orig: unsafe extern "win64" fn(usize, usize) = unsafe { std::mem::transmute(orig_addr) };
    if let Some(comp) = secmo_active_player_comp(ctx) {
        unsafe {
            let p_1f0 = (comp + 0x1F0) as *mut u8;
            let orig_1f0 = p_1f0.read();
            p_1f0.write(orig_1f0 & !0x7C);
            orig(ctx, node);
            p_1f0.write(orig_1f0);
        }
    } else {
        unsafe { orig(ctx, node) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rigid_accessory_reprojection_matches_rebuild_math() {
        // Pre-IK wrist at hip level, watch rigidly offset by 3.5 cm from wrist
        let anc_pre_q = Quat::from_euler_deg(15.0, -25.0, 40.0);
        let anc_pre_t = Vec3::new(-0.24, 0.04, 0.02);
        let true_rel_q = Quat::from_euler_deg(10.0, 0.0, -90.0);
        let true_rel_t = Vec3::new(0.035, -0.012, 0.008);

        let acc_pre_q = anc_pre_q.mul(true_rel_q).normalize();
        let acc_pre_t = anc_pre_t.add(anc_pre_q.rotate_vec(true_rel_t));

        let (rel_q, rel_t) = capture_rigid_offset(acc_pre_q, acc_pre_t, anc_pre_q, anc_pre_t);
        assert!(rel_t.sub(true_rel_t).len() < 1e-5);

        // Post-IK wrist lifted up to chainsaw top handle with non-trivial parent (SKEL_ROOT) transform
        let anc_post_q = Quat::from_euler_deg(-60.0, 35.0, 110.0);
        let anc_post_t = Vec3::new(0.08, 0.34, 0.38);
        let parent_q = Quat::from_euler_deg(0.0, 0.0, 22.0);
        let parent_t = Vec3::new(0.01, -0.02, -0.032);
        let parent_s = Vec3::new(1.02, 0.98, 1.05);

        let (q_loc, t_loc) = project_rigid_to_parent_local(
            rel_q, rel_t, anc_post_q, anc_post_t, parent_q, parent_t, parent_s,
        )
        .expect("projection must succeed");

        // Reconstruct via exact `rebuild_object_matrices_range` formula
        let rebuilt_q = parent_q.mul(q_loc).normalize();
        let scaled_lt = Vec3::new(parent_s.x * t_loc.x, parent_s.y * t_loc.y, parent_s.z * t_loc.z);
        let rebuilt_t = parent_t.add(parent_q.rotate_vec(scaled_lt));

        let expected_q = anc_post_q.mul(true_rel_q).normalize();
        let expected_t = anc_post_t.add(anc_post_q.rotate_vec(true_rel_t));

        assert!(
            rebuilt_t.sub(expected_t).len() < 1e-4,
            "pos mismatch: got {rebuilt_t:?}, expected {expected_t:?}"
        );
        let qdot = (rebuilt_q.x * expected_q.x
            + rebuilt_q.y * expected_q.y
            + rebuilt_q.z * expected_q.z
            + rebuilt_q.w * expected_q.w)
            .abs();
        assert!(qdot > 0.9999, "quat mismatch: dot={qdot}");
    }

    #[test]
    fn skipped_part1_root_filter_keeps_wearables_and_skips_helpers() {
        assert!(!is_skipped_root_part1_name("watch_root"));
        assert!(!is_skipped_root_part1_name("bracelet_l_01"));
        assert!(!is_skipped_root_part1_name("necklace_chain_root"));
        assert!(!is_skipped_root_part1_name("part1_bone_612"));
        assert!(is_skipped_root_part1_name("oh_facingdir"));
        assert!(is_skipped_root_part1_name("fb_retargeting_jaw"));
        assert!(is_skipped_root_part1_name("flipflop_l_foot"));
        assert!(is_skipped_root_part1_name("camera_attach_helper"));
    }
}
