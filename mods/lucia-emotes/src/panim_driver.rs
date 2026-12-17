//! Solo `.panim` Runtime Skeleton Pose Driver for Lucia & Female Swaps.
//!
//! Hooks `crSkeleton::PoseAndUpdateFused` (`0x04DA_5740`) and `crSkeleton::Update` (`0x04DA_4DB0`)
//! via safe chaining (`detour_or_chain`), strictly inactive unless a Custom `.panim` solo pose is
//! playing! Preserves existing live bone scales (`dst + 0x20`) so VI CBBE (`vi_body.dll`) morphs
//! stay 100% intact, transfers `SKEL_ROOT` motion onto `SKEL_Pelvis` + `SKEL_Spine_Root`, rebuilds
//! object matrices via `RVA_COMPUTE_BONE_OBJ` (`0x04DA_5AE0`), and applies live spring-damper
//! breast & buttock jiggle physics (`SEC_L/R_*_Breast` + `BM/MH_L/R_Butt`)!

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use crate::catalog::{ActorClip, SoloPanimPose};
use crate::config;
use crate::detour;
use crate::math::{Quat, Vec3, joaat32, pack_world_pos};
use crate::rva::{
    ENT_FWD_OFF, ENT_POS_OFF, ENT_RIGHT_OFF, ENT_UP_OFF, ENTRY_CR_SKELETON_POSE_UPDATE,
    ENTRY_CR_SKELETON_UPDATE, RVA_COMPUTE_BONE_OBJ, RVA_CR_SKELETON_POSE_UPDATE,
    RVA_CR_SKELETON_UPDATE, base, bone_index_from_tag, entity_skeleton, is_ped_live, is_valid_ptr,
    rd,
};
use crate::sdk;

static ORIG_SKEL_UPDATE: AtomicUsize = AtomicUsize::new(0);
static ORIG_POSE_UPDATE: AtomicUsize = AtomicUsize::new(0);
static ACTIVE: AtomicBool = AtomicBool::new(false);
static TARGET_SKEL: AtomicUsize = AtomicUsize::new(0);

const BM_L_BREAST_TAG: u32 = 0xDD55_D570;
const SEC_L_FULL_BREAST_TAG: u32 = 0xB9F6_05FE;
const SEC_L_MID_BREAST_TAG: u32 = 0x357C_CAC0;
const BM_R_BREAST_TAG: u32 = 0xEBAC_0423;
const SEC_R_FULL_BREAST_TAG: u32 = 0x9588_B38E;
const SEC_R_MID_BREAST_TAG: u32 = 0xC20A_F69B;

const BM_PELVIS_REAR_TAG: u32 = 0x3AC8_C682;
const BM_L_BUTT_TAG: u32 = 0xB2A7_CDA2;
const MH_L_BUTT_TAG: u32 = 0x3082_960E;
const BM_R_BUTT_TAG: u32 = 0x3BCC_5A51;
const MH_R_BUTT_TAG: u32 = 0xA6CB_B422;

const HELPER_RESET_BONES: &[&str] = &[
    "EO_L_Foot", "EO_R_Foot", "EO_L_Toe", "EO_R_Toe",
    "BM_L_Foot", "BM_R_Foot", "BM_L_Metatarsals", "BM_R_Metatarsals",
    "BM_L_Sole", "BM_R_Sole", "BM_L_ToeCrease", "BM_R_ToeCrease",
    "MH_L_HeelFoot", "MH_R_HeelFoot",
    "MH_L_Toe", "MH_R_Toe",
    "MH_L_WristVolumeTop", "MH_L_WristVolumeSide", "MH_L_WristVolumeLow",
    "MH_R_WristVolumeTop", "MH_R_WristVolumeSide", "MH_R_WristVolumeLow",
    "BM_L_Forearm", "BM_R_Forearm", "BM_L_Calf", "BM_R_Calf",
];

#[derive(Clone, Copy)]
struct ResolvedBone {
    track_idx: usize,
    bone_idx: i32,
    bone_hash: u32,
    q_def: Quat,
    t_def: Vec3,
}

#[derive(Clone, Copy)]
struct HelperBoneDef {
    bone_idx: i32,
    q_def: Quat,
    t_def: Vec3,
}

#[derive(Clone, Copy)]
struct BreastSideRig {
    bm_idx: i32,
    full: HelperBoneDef,
    mid: HelperBoneDef,
}

#[derive(Clone, Copy, Default)]
struct Spring3 {
    x: Vec3,
    v: Vec3,
}

impl Spring3 {
    fn step(&mut self, drive: Vec3, dt: f32, omega: f32, zeta: f32, max_disp: f32) -> Vec3 {
        let accel = drive
            .sub(self.x.scale(omega * omega))
            .sub(self.v.scale(2.0 * zeta * omega));
        self.v = self.v.add(accel.scale(dt));
        self.x = self.x.add(self.v.scale(dt));
        let len = self.x.len();
        if len > max_disp && len.is_finite() {
            self.x = self.x.scale(max_disp / len);
            self.v = self.v.scale(0.5);
        }
        if !self.x.x.is_finite() || !self.x.y.is_finite() || !self.x.z.is_finite() {
            self.x = Vec3::ZERO;
            self.v = Vec3::ZERO;
        }
        self.x
    }
}

struct JiggleState {
    initialized: bool,
    last_frame: u64,
    prev_chest_pos: [Vec3; 2],
    prev_chest_vel: [Vec3; 2],
    breast_full: [Spring3; 2],
    breast_mid: [Spring3; 2],
    prev_pelvis_pos: Vec3,
    prev_pelvis_vel: Vec3,
    butt_spring: [Spring3; 2],
}

impl JiggleState {
    const fn new() -> Self {
        Self {
            initialized: false,
            last_frame: u64::MAX,
            prev_chest_pos: [Vec3::ZERO; 2],
            prev_chest_vel: [Vec3::ZERO; 2],
            breast_full: [Spring3 { x: Vec3::ZERO, v: Vec3::ZERO }; 2],
            breast_mid: [Spring3 { x: Vec3::ZERO, v: Vec3::ZERO }; 2],
            prev_pelvis_pos: Vec3::ZERO,
            prev_pelvis_vel: Vec3::ZERO,
            butt_spring: [Spring3 { x: Vec3::ZERO, v: Vec3::ZERO }; 2],
        }
    }

    fn reset(&mut self) {
        self.initialized = false;
        self.last_frame = u64::MAX;
        self.prev_chest_vel = [Vec3::ZERO; 2];
        self.breast_full = [Spring3::default(); 2];
        self.breast_mid = [Spring3::default(); 2];
        self.prev_pelvis_vel = Vec3::ZERO;
        self.butt_spring = [Spring3::default(); 2];
    }
}

struct SoloState {
    ped: usize,
    skel: usize,
    anchor: Vec3,
    anchor_yaw: f32,
    fps: f32,
    frame_count: u32,
    looping: bool,
    time_secs: f32,
    prev_time_secs: f32,
    blend: f32,
    last_dt: f32,
    sim_frame: u64,
    clip: Option<ActorClip>,
    resolved: Vec<ResolvedBone>,
    prev_clip: Option<ActorClip>,
    prev_resolved: Vec<ResolvedBone>,
    prev_root_offset: Vec3,
    reset_helpers: Vec<HelperBoneDef>,
    breast_rig: [Option<BreastSideRig>; 2],
    butt_parent_idx: i32,
    butt_bones: [Option<HelperBoneDef>; 4],
    jiggle: JiggleState,
}

static STATE: Mutex<SoloState> = Mutex::new(SoloState {
    ped: 0,
    skel: 0,
    anchor: Vec3::ZERO,
    anchor_yaw: 0.0,
    fps: 30.0,
    frame_count: 1,
    looping: true,
    time_secs: 0.0,
    prev_time_secs: 0.0,
    blend: 1.0,
    last_dt: 1.0 / 60.0,
    sim_frame: 0,
    clip: None,
    resolved: Vec::new(),
    prev_clip: None,
    prev_resolved: Vec::new(),
    prev_root_offset: Vec3::ZERO,
    reset_helpers: Vec::new(),
    breast_rig: [None, None],
    butt_parent_idx: -1,
    butt_bones: [None; 4],
    jiggle: JiggleState::new(),
});

#[inline]
fn smoothstep(t: f32) -> f32 {
    let u = t.clamp(0.0, 1.0);
    u * u * (3.0 - 2.0 * u)
}

fn read_bone_default(skel: usize, bone_idx: i32) -> (Quat, Vec3) {
    let part0_count = unsafe { rd::<i32>(skel + 0x1D0) }.unwrap_or(0);
    let sd0 = unsafe { rd::<usize>(skel + 0x18) }.unwrap_or(0);
    let bones_ptr = if is_valid_ptr(sd0) {
        unsafe { rd::<usize>(sd0 + 0x28) }.unwrap_or(0)
    } else {
        0
    };
    if bone_idx >= 0 && bone_idx < part0_count && is_valid_ptr(bones_ptr) {
        let rec = bones_ptr + (bone_idx as usize) * 0x50;
        let q = unsafe { rd::<[f32; 4]>(rec) }.unwrap_or([0.0, 0.0, 0.0, 1.0]);
        let t = unsafe { rd::<[f32; 3]>(rec + 0x10) }.unwrap_or([0.0, 0.0, 0.0]);
        (Quat::new(q[0], q[1], q[2], q[3]).normalize(), Vec3::new(t[0], t[1], t[2]))
    } else {
        (Quat::IDENTITY, Vec3::ZERO)
    }
}

fn resolve_helper_by_tag(skel: usize, tag: u32) -> Option<HelperBoneDef> {
    let bone_idx = bone_index_from_tag(skel, tag)?;
    let (q_def, t_def) = read_bone_default(skel, bone_idx);
    Some(HelperBoneDef { bone_idx, q_def, t_def })
}

fn resolve_tracks(skel: usize, clip: &ActorClip) -> Vec<ResolvedBone> {
    let mut out = Vec::with_capacity(clip.tracks.len());
    for (ti, tr) in clip.tracks.iter().enumerate() {
        if let Some(bone_idx) = bone_index_from_tag(skel, tr.bone_hash) {
            let (q_def, t_def) = read_bone_default(skel, bone_idx);
            out.push(ResolvedBone {
                track_idx: ti,
                bone_idx,
                bone_hash: tr.bone_hash,
                q_def,
                t_def,
            });
        }
    }
    out
}

pub fn is_active() -> bool {
    ACTIVE.load(Ordering::Acquire)
}

pub fn start_pose(ped: usize, anchor: Vec3, anchor_yaw: f32, pose: &SoloPanimPose, crossfade: bool) -> bool {
    let Some(skel) = entity_skeleton(ped) else {
        return false;
    };
    let Ok(mut st) = STATE.lock() else {
        return false;
    };

    let resolved = resolve_tracks(skel, &pose.actor);
    if resolved.is_empty() {
        return false;
    }

    if crossfade && st.clip.is_some() && st.skel == skel {
        let sblend = smoothstep(st.blend);
        let cur_off = st
            .clip
            .as_ref()
            .map(|c| st.prev_root_offset.lerp(c.root_offset, sblend))
            .unwrap_or(pose.actor.root_offset);
        st.prev_clip = st.clip.take();
        st.prev_resolved = std::mem::take(&mut st.resolved);
        st.prev_time_secs = st.time_secs;
        st.prev_root_offset = cur_off;
        st.blend = 0.0;
    } else {
        st.anchor = anchor;
        st.anchor_yaw = anchor_yaw;
        st.prev_clip = None;
        st.prev_resolved.clear();
        st.prev_root_offset = pose.actor.root_offset;
        st.blend = 1.0;
        st.jiggle.reset();
    }

    st.ped = ped;
    st.skel = skel;
    st.fps = pose.fps;
    st.frame_count = pose.frame_count.max(1);
    st.looping = pose.looping;
    st.time_secs = 0.0;
    st.clip = Some(pose.actor.clone());
    st.resolved = resolved;
    st.reset_helpers = HELPER_RESET_BONES
        .iter()
        .filter_map(|name| resolve_helper_by_tag(skel, joaat32(name)))
        .collect();

    let resolve_breast = |bm: u32, full: u32, mid: u32| -> Option<BreastSideRig> {
        Some(BreastSideRig {
            bm_idx: bone_index_from_tag(skel, bm)?,
            full: resolve_helper_by_tag(skel, full)?,
            mid: resolve_helper_by_tag(skel, mid)?,
        })
    };
    st.breast_rig = [
        resolve_breast(BM_L_BREAST_TAG, SEC_L_FULL_BREAST_TAG, SEC_L_MID_BREAST_TAG),
        resolve_breast(BM_R_BREAST_TAG, SEC_R_FULL_BREAST_TAG, SEC_R_MID_BREAST_TAG),
    ];
    st.butt_parent_idx = bone_index_from_tag(skel, BM_PELVIS_REAR_TAG)
        .or_else(|| bone_index_from_tag(skel, joaat32("SKEL_Pelvis")))
        .unwrap_or(-1);
    st.butt_bones = [
        resolve_helper_by_tag(skel, BM_L_BUTT_TAG),
        resolve_helper_by_tag(skel, MH_L_BUTT_TAG),
        resolve_helper_by_tag(skel, BM_R_BUTT_TAG),
        resolve_helper_by_tag(skel, MH_R_BUTT_TAG),
    ];

    TARGET_SKEL.store(skel, Ordering::Release);
    ACTIVE.store(true, Ordering::Release);
    true
}

pub fn stop() {
    ACTIVE.store(false, Ordering::Release);
    TARGET_SKEL.store(0, Ordering::Release);
    if let Ok(mut st) = STATE.lock() {
        st.ped = 0;
        st.skel = 0;
        st.clip = None;
        st.prev_clip = None;
        st.resolved.clear();
        st.prev_resolved.clear();
        st.jiggle.reset();
    }
}

pub fn advance_clock(dt_secs: f32) {
    if !ACTIVE.load(Ordering::Acquire) {
        return;
    }
    let dt = dt_secs.clamp(0.001, 0.05);
    if let Ok(mut st) = STATE.lock() {
        st.time_secs += dt;
        st.last_dt = dt;
        st.sim_frame = st.sim_frame.wrapping_add(1);
        if st.blend < 1.0 {
            st.blend = (st.blend + dt / 0.35).min(1.0);
        }
    }
}

fn frame_cursor(time_secs: f32, fps: f32, frame_count: u32, looping: bool) -> (usize, usize, f32) {
    let fc = frame_count.max(1) as usize;
    if fc == 1 || fps <= 0.0 {
        return (0, 0, 0.0);
    }
    let max_f = (fc - 1) as f32;
    let f = if looping {
        (time_secs * fps).rem_euclid(fc as f32)
    } else {
        (time_secs * fps).clamp(0.0, max_f)
    };
    let f0 = (f.floor() as usize) % fc;
    let f1 = if looping { (f0 + 1) % fc } else { (f0 + 1).min(fc - 1) };
    (f0, f1, f - f.floor())
}

unsafe fn anchor_ped_matrix(ped: usize, skel: usize, world_pos: Vec3, world_yaw: f32) {
    let (s, c) = world_yaw.sin_cos();
    let right = [c, s, 0.0, 0.0f32];
    let fwd = [-s, c, 0.0, 0.0f32];
    let up = [0.0, 0.0, 1.0, 0.0f32];
    let pos_packed = pack_world_pos(world_pos);
    unsafe {
        std::ptr::write_unaligned((ped + ENT_RIGHT_OFF) as *mut [f32; 4], right);
        std::ptr::write_unaligned((ped + ENT_FWD_OFF) as *mut [f32; 4], fwd);
        std::ptr::write_unaligned((ped + ENT_UP_OFF) as *mut [f32; 4], up);
        std::ptr::write_unaligned((ped + ENT_POS_OFF) as *mut [u32; 4], pos_packed);
        if let Some(pm) = rd::<usize>(skel + 0x08).filter(|&p| is_valid_ptr(p)) {
            std::ptr::write_unaligned(pm as *mut [f32; 4], right);
            std::ptr::write_unaligned((pm + 0x10) as *mut [f32; 4], fwd);
            std::ptr::write_unaligned((pm + 0x20) as *mut [f32; 4], up);
            std::ptr::write_unaligned((pm + 0x30) as *mut [u32; 4], pos_packed);
        }
    }
}

unsafe fn get_bone_parent(bone_idx: i32, part0_count: i32, part0_parents: usize, extra_parents: usize) -> i32 {
    if bone_idx < part0_count {
        if is_valid_ptr(part0_parents) {
            unsafe { rd::<i16>(part0_parents + (bone_idx as usize) * 2).unwrap_or(-1) as i32 }
        } else {
            -1
        }
    } else if is_valid_ptr(extra_parents) {
        let rel = (bone_idx - part0_count) as usize;
        unsafe { rd::<i16>(extra_parents + rel * 2).unwrap_or(-1) as i32 }
    } else {
        -1
    }
}

unsafe fn rebuild_object_matrices_range(skel: usize, start_bone: i32, end_bone: i32) {
    let (Some(pose_buf), Some(part0_count), Some(total_bones), Some(active_slots)) = (
        unsafe { rd::<usize>(skel) },
        unsafe { rd::<i32>(skel + 0x1D0) },
        unsafe { rd::<i32>(skel + 0x1D4) },
        unsafe { rd::<i32>(skel + 0x1D8) },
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
    let sd0 = unsafe { rd::<usize>(skel + 0x18) }.unwrap_or(0);
    let part0_parents = if is_valid_ptr(sd0) {
        unsafe { rd::<usize>(sd0 + 0x40) }.unwrap_or(0)
    } else {
        0
    };
    let extra_parents = unsafe { rd::<usize>(skel + 0x198) }.unwrap_or(0);

    let n = active_slots as usize;
    let root_obj_ptr = pose_buf + n * 0x30;
    let obj_base = root_obj_ptr + 0x30;
    let remap_base = pose_buf + n * 0x60 + 0x30;

    let b = base();
    let compute_unremapped: Option<unsafe extern "win64" fn(usize, *mut [f32; 12], i32)> = if b != 0 {
        Some(unsafe { std::mem::transmute(b + RVA_COMPUTE_BONE_OBJ) })
    } else {
        None
    };

    #[repr(C, align(16))]
    struct Aligned12([f32; 12]);

    for bone_idx in start..end {
        let slot = unsafe { rd::<i16>(remap_base + (bone_idx as usize) * 2) }.unwrap_or(-1);
        if slot < 0 || (slot as i32) >= active_slots {
            continue;
        }
        let local_ptr = pose_buf + (slot as usize) * 0x30;
        let lq_r = unsafe { rd::<[f32; 4]>(local_ptr) }.unwrap_or([0.0, 0.0, 0.0, 1.0]);
        let lt_r = unsafe { rd::<[f32; 4]>(local_ptr + 0x10) }.unwrap_or([0.0; 4]);
        let ls_r = unsafe { rd::<[f32; 4]>(local_ptr + 0x20) }.unwrap_or([1.0, 1.0, 1.0, 0.0]);
        let lq = Quat::new(lq_r[0], lq_r[1], lq_r[2], lq_r[3]);
        let lt = Vec3::new(lt_r[0], lt_r[1], lt_r[2]);
        let ls = Vec3::new(ls_r[0], ls_r[1], ls_r[2]);

        let parent_idx = unsafe { get_bone_parent(bone_idx, part0_count, part0_parents, extra_parents) };
        let (pq, pt, ps) = if parent_idx < 0 || parent_idx >= total_bones {
            let p0 = unsafe { rd::<[f32; 4]>(root_obj_ptr) }.unwrap_or([0.0, 0.0, 0.0, 1.0]);
            let p1 = unsafe { rd::<[f32; 4]>(root_obj_ptr + 0x10) }.unwrap_or([0.0; 4]);
            let p2 = unsafe { rd::<[f32; 4]>(root_obj_ptr + 0x20) }.unwrap_or([1.0, 1.0, 1.0, 0.0]);
            (
                Quat::new(p0[0], p0[1], p0[2], p0[3]),
                Vec3::new(p1[0], p1[1], p1[2]),
                Vec3::new(p2[0], p2[1], p2[2]),
            )
        } else {
            let pslot = unsafe { rd::<i16>(remap_base + (parent_idx as usize) * 2) }.unwrap_or(-1);
            if pslot >= 0 && (pslot as i32) < active_slots {
                let pp = obj_base + (pslot as usize) * 0x30;
                let p0 = unsafe { rd::<[f32; 4]>(pp) }.unwrap_or([0.0, 0.0, 0.0, 1.0]);
                let p1 = unsafe { rd::<[f32; 4]>(pp + 0x10) }.unwrap_or([0.0; 4]);
                let p2 = unsafe { rd::<[f32; 4]>(pp + 0x20) }.unwrap_or([1.0, 1.0, 1.0, 0.0]);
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

unsafe fn apply_jiggle_physics(skel: usize, st: &mut SoloState) {
    if !config::panim_jiggle_enabled() {
        return;
    }
    let (Some(pose_buf), Some(total_bones), Some(active_slots)) = (
        unsafe { rd::<usize>(skel) },
        unsafe { rd::<i32>(skel + 0x1D4) },
        unsafe { rd::<i32>(skel + 0x1D8) },
    ) else {
        return;
    };
    if !is_valid_ptr(pose_buf) || total_bones <= 0 || active_slots <= 0 {
        return;
    }
    let n = active_slots as usize;
    let obj_base = pose_buf + n * 0x30 + 0x30;
    let remap_base = pose_buf + n * 0x60 + 0x30;
    let dt = st.last_dt.clamp(0.004, 0.05);
    let step_now = st.jiggle.last_frame != st.sim_frame;
    if step_now {
        st.jiggle.last_frame = st.sim_frame;
    }

    let read_obj = |bidx: i32| -> Option<(Quat, Vec3)> {
        if bidx < 0 || bidx >= total_bones {
            return None;
        }
        let slot = unsafe { rd::<i16>(remap_base + (bidx as usize) * 2) }?;
        if slot < 0 || (slot as i32) >= active_slots {
            return None;
        }
        let p = obj_base + (slot as usize) * 0x30;
        let q = unsafe { rd::<[f32; 4]>(p)? };
        let t = unsafe { rd::<[f32; 3]>(p + 0x10)? };
        Some((Quat::new(q[0], q[1], q[2], q[3]).normalize(), Vec3::new(t[0], t[1], t[2])))
    };

    let write_local_rot_trans = |def: HelperBoneDef, dq: Quat, dt_loc: Vec3| {
        if def.bone_idx < 0 || def.bone_idx >= total_bones {
            return;
        }
        let slot = unsafe { rd::<i16>(remap_base + (def.bone_idx as usize) * 2) }.unwrap_or(-1);
        if slot < 0 || (slot as i32) >= active_slots {
            return;
        }
        let dst = pose_buf + (slot as usize) * 0x30;
        let q_new = def.q_def.mul(dq).normalize();
        let t_new = def.t_def.add(dt_loc);
        let t_w = unsafe { rd::<f32>(dst + 0x1C) }.unwrap_or(0.0);
        unsafe {
            std::ptr::write_unaligned(dst as *mut [f32; 4], [q_new.x, q_new.y, q_new.z, q_new.w]);
            std::ptr::write_unaligned((dst + 0x10) as *mut [f32; 4], [t_new.x, t_new.y, t_new.z, t_w]);
        }
    };

    let world_g = Vec3::new(0.0, 0.0, -9.81);
    let rest_g_chest = Vec3::new(-9.81, 0.0, 0.0);
    let axis_x = Vec3::new(1.0, 0.0, 0.0);
    let axis_z = Vec3::new(0.0, 0.0, 1.0);

    // 1) Breast coupled spring-damper physics (`SEC_L/R_Full_Breast` & `SEC_L/R_Mid_Breast`)
    for side in 0..2 {
        let Some(rig) = st.breast_rig[side] else { continue };
        let Some((bm_q, bm_t)) = read_obj(rig.bm_idx) else { continue };
        if !st.jiggle.initialized {
            st.jiggle.prev_chest_pos[side] = bm_t;
            continue;
        }
        let (x_full, x_mid) = if step_now {
            let vel = bm_t.sub(st.jiggle.prev_chest_pos[side]).scale(1.0 / dt);
            let acc_obj = vel.sub(st.jiggle.prev_chest_vel[side]).scale(1.0 / dt);
            st.jiggle.prev_chest_pos[side] = bm_t;
            st.jiggle.prev_chest_vel[side] = vel;
            let acc_loc = bm_q.conj().rotate_vec(acc_obj);
            let g_delta = bm_q.conj().rotate_vec(world_g).sub(rest_g_chest);
            let drive = g_delta.scale(0.32).sub(acc_loc.scale(0.85));
            let om = if side == 0 { 14.5 } else { 15.3 };
            let xf = st.jiggle.breast_full[side].step(drive, dt, om, 0.23, 0.032);
            let xm = st.jiggle.breast_mid[side].step(drive.scale(1.25), dt, om + 4.0, 0.20, 0.022);
            (xf, xm)
        } else {
            (st.jiggle.breast_full[side].x, st.jiggle.breast_mid[side].x)
        };
        let dq_full = Quat::from_axis_angle(axis_z, (x_full.x * 8.5).clamp(-0.32, 0.32))
            .mul(Quat::from_axis_angle(axis_x, (x_full.z * 7.0).clamp(-0.24, 0.24)));
        let dq_mid = Quat::from_axis_angle(axis_z, (x_mid.x * 7.0).clamp(-0.25, 0.25));
        write_local_rot_trans(rig.full, dq_full, x_full.scale(0.45));
        write_local_rot_trans(rig.mid, dq_mid, x_mid.scale(0.35));
    }

    // 2) Buttock spring-damper physics (`BM/MH_L/R_Butt`)
    if let Some((pq, pt)) = read_obj(st.butt_parent_idx) {
        if !st.jiggle.initialized {
            st.jiggle.prev_pelvis_pos = pt;
        } else {
            let (bl, br) = if step_now {
                let vel = pt.sub(st.jiggle.prev_pelvis_pos).scale(1.0 / dt);
                let acc_obj = vel.sub(st.jiggle.prev_pelvis_vel).scale(1.0 / dt);
                st.jiggle.prev_pelvis_pos = pt;
                st.jiggle.prev_pelvis_vel = vel;
                let acc_loc = pq.conj().rotate_vec(acc_obj);
                let drive = acc_loc.scale(-0.70);
                let xl = st.jiggle.butt_spring[0].step(drive, dt, 16.0, 0.25, 0.026);
                let xr = st.jiggle.butt_spring[1].step(drive, dt, 16.8, 0.24, 0.026);
                (xl, xr)
            } else {
                (st.jiggle.butt_spring[0].x, st.jiggle.butt_spring[1].x)
            };
            let side_x = [bl, bl, br, br];
            for (i, b_opt) in st.butt_bones.iter().enumerate() {
                let Some(def) = *b_opt else { continue };
                let x = side_x[i];
                let dq = Quat::from_axis_angle(axis_z, (x.x * 5.0).clamp(-0.18, 0.18));
                write_local_rot_trans(def, dq, x.scale(0.50));
            }
        }
    }

    st.jiggle.initialized = true;
}

unsafe fn apply_solo_pose(skel: usize, st: &mut SoloState) {
    let Some(clip) = st.clip.as_ref() else {
        return;
    };
    if st.skel != skel || !is_ped_live(st.ped) {
        return;
    }

    let sblend = smoothstep(st.blend);
    let interp_off = st.prev_root_offset.lerp(clip.root_offset, sblend);
    let world_pos = st.anchor.add(interp_off.rotate_z(st.anchor_yaw));
    let world_yaw = st.anchor_yaw + clip.root_yaw;
    unsafe { anchor_ped_matrix(st.ped, skel, world_pos, world_yaw) };

    let (Some(pose_buf), Some(total_bones), Some(active_slots)) = (
        unsafe { rd::<usize>(skel) },
        unsafe { rd::<i32>(skel + 0x1D4) },
        unsafe { rd::<i32>(skel + 0x1D8) },
    ) else {
        return;
    };
    if !is_valid_ptr(pose_buf) || total_bones <= 0 || active_slots <= 0 {
        return;
    }

    let remap_base = pose_buf + (active_slots as usize) * 0x60 + 0x30;
    let (f0, f1, alpha) = frame_cursor(st.time_secs, st.fps, st.frame_count, st.looping);

    let sample_bone = |rb: &ResolvedBone| -> (Option<Quat>, Option<Vec3>) {
        let (mut q, mut t) = clip.tracks[rb.track_idx].sample(f0, f1, alpha);
        if sblend < 0.999 {
            if let Some(prev) = st.prev_clip.as_ref() {
                if let Some(prb) = st.prev_resolved.iter().find(|p| p.bone_idx == rb.bone_idx) {
                    let pfc = prev.tracks[prb.track_idx].rot.as_ref().map_or(1, |v| v.len() as u32);
                    let (pf0, pf1, pa) = frame_cursor(st.prev_time_secs, st.fps, pfc, true);
                    let (pq, pt) = prev.tracks[prb.track_idx].sample(pf0, pf1, pa);
                    if let (Some(a), Some(b)) = (pq, q) {
                        q = Some(a.slerp(b, sblend));
                    }
                    if let (Some(a), Some(b)) = (pt, t) {
                        t = Some(a.lerp(b, sblend));
                    }
                }
            }
        }
        (q, t)
    };

    let h_root = joaat32("SKEL_ROOT");
    let h_pelvis = joaat32("SKEL_Pelvis");
    let h_spine_root = joaat32("SKEL_Spine_Root");

    let mut root_q_rel = Quat::IDENTITY;
    let mut root_t_rel = Vec3::ZERO;
    if let Some(root_rb) = st.resolved.iter().find(|r| r.bone_hash == h_root) {
        let (rq, rt) = sample_bone(root_rb);
        let q_anim = rq.unwrap_or(root_rb.q_def).normalize();
        let t_anim = rt.unwrap_or(root_rb.t_def);
        let q_def_inv = root_rb.q_def.normalize().conj();
        root_q_rel = q_def_inv.mul(q_anim).normalize();
        root_t_rel = q_def_inv.rotate_vec(t_anim.sub(root_rb.t_def));
    }

    // Write local rotation + translation while PRESERVING existing live bone scale (`dst + 0x20`)
    // so VI CBBE (`vi_body.dll`) body morphs remain 100% intact!
    for rb in &st.resolved {
        if rb.bone_idx < 0 || rb.bone_idx >= total_bones {
            continue;
        }
        let slot = unsafe { rd::<i16>(remap_base + (rb.bone_idx as usize) * 2) }.unwrap_or(-1);
        if slot < 0 || (slot as i32) >= active_slots {
            continue;
        }
        let (q_final, t_final) = if rb.bone_hash == h_root {
            (rb.q_def.normalize(), rb.t_def)
        } else {
            let (q_tgt, t_tgt) = sample_bone(rb);
            let q_base = q_tgt.unwrap_or(rb.q_def).normalize();
            let t_base = t_tgt.unwrap_or(rb.t_def);
            if rb.bone_hash == h_pelvis || rb.bone_hash == h_spine_root {
                (root_q_rel.mul(q_base).normalize(), root_t_rel.add(root_q_rel.rotate_vec(t_base)))
            } else {
                (q_base, t_base)
            }
        };
        let dst = pose_buf + (slot as usize) * 0x30;
        let t_w = unsafe { rd::<f32>(dst + 0x1C) }.unwrap_or(0.0);
        unsafe {
            std::ptr::write_unaligned(dst as *mut [f32; 4], [q_final.x, q_final.y, q_final.z, q_final.w]);
            std::ptr::write_unaligned((dst + 0x10) as *mut [f32; 4], [t_final.x, t_final.y, t_final.z, t_w]);
        }
    }

    for &h in &st.reset_helpers {
        if h.bone_idx < 0 || h.bone_idx >= total_bones {
            continue;
        }
        let slot = unsafe { rd::<i16>(remap_base + (h.bone_idx as usize) * 2) }.unwrap_or(-1);
        if slot < 0 || (slot as i32) >= active_slots {
            continue;
        }
        let dst = pose_buf + (slot as usize) * 0x30;
        let t_w = unsafe { rd::<f32>(dst + 0x1C) }.unwrap_or(0.0);
        unsafe {
            std::ptr::write_unaligned(dst as *mut [f32; 4], [h.q_def.x, h.q_def.y, h.q_def.z, h.q_def.w]);
            std::ptr::write_unaligned((dst + 0x10) as *mut [f32; 4], [h.t_def.x, h.t_def.y, h.t_def.z, t_w]);
        }
    }

    let part0 = unsafe { rd::<i32>(skel + 0x1D0) }.unwrap_or(0);
    let split = part0.clamp(0, total_bones);
    unsafe {
        rebuild_object_matrices_range(skel, 0, split);
        apply_jiggle_physics(skel, st);
        rebuild_object_matrices_range(skel, 0, total_bones);
    }
}

extern "win64" fn hook_pose_update(skel: usize, frame_data: usize, map: usize) {
    let orig: extern "win64" fn(usize, usize, usize) =
        unsafe { std::mem::transmute(ORIG_POSE_UPDATE.load(Ordering::Acquire)) };
    orig(skel, frame_data, map);

    if ACTIVE.load(Ordering::Acquire) && skel != 0 && skel == TARGET_SKEL.load(Ordering::Relaxed) {
        if let Ok(mut st) = STATE.lock() {
            unsafe { apply_solo_pose(skel, &mut st) };
        }
    }
}

extern "win64" fn hook_skel_update(skel: usize) {
    if ACTIVE.load(Ordering::Acquire) && skel != 0 && skel == TARGET_SKEL.load(Ordering::Relaxed) {
        if let Ok(mut st) = STATE.lock() {
            unsafe { apply_solo_pose(skel, &mut st) };
            return;
        }
    }
    let orig: extern "win64" fn(usize) =
        unsafe { std::mem::transmute(ORIG_SKEL_UPDATE.load(Ordering::Acquire)) };
    orig(skel);
}

pub fn install(b: usize) -> usize {
    let mut placed = 0usize;
    match unsafe {
        detour::detour_or_chain(
            b + RVA_CR_SKELETON_POSE_UPDATE,
            ENTRY_CR_SKELETON_POSE_UPDATE,
            &[],
            hook_pose_update as *const () as usize,
            &ORIG_POSE_UPDATE,
        )
    } {
        Ok(mode) => {
            placed += 1;
            sdk::log(&format!("lucia_emotes[panim]: hooked crSkeleton::PoseUpdate ({mode})"));
        }
        Err(e) => sdk::log(&format!("lucia_emotes[panim]: FAILED PoseUpdate: {e}")),
    }
    match unsafe {
        detour::detour_or_chain(
            b + RVA_CR_SKELETON_UPDATE,
            ENTRY_CR_SKELETON_UPDATE,
            &[],
            hook_skel_update as *const () as usize,
            &ORIG_SKEL_UPDATE,
        )
    } {
        Ok(mode) => {
            placed += 1;
            sdk::log(&format!("lucia_emotes[panim]: hooked crSkeleton::Update ({mode})"));
        }
        Err(e) => sdk::log(&format!("lucia_emotes[panim]: FAILED Update: {e}")),
    }
    placed
}
