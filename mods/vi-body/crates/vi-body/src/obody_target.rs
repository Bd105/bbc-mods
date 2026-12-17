//! Stare-at-NPC camera targeting for VI OBody.
//!
//! Chains a read-only hook onto `camManager::PropagateFrame` (`0x00F5_1CB0`, zero conflict with
//! `first-person` or `VISF`) to capture the live camera ray `(pos, fwd)` every frame, then finds
//! the female NPC under the player's center gaze with `WorldProbe` line-of-sight validation.

use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering};

use body_core::CharacterSlot;

use crate::detour;
use crate::rva::{
    self, ENTRY_PROPAGATE_FRAME, RVA_PROPAGATE_FRAME, Vec3, entity_bone_world_pos,
    entity_is_visible, has_line_of_sight, is_ped_dead_or_dying, is_valid_ptr, rd, unpack_world_pos,
};

const F_RIGHT: usize = 0x00;
const F_FORWARD: usize = 0x10;
const F_POS: usize = 0x30;

const SKEL_PELVIS: u32 = 0x8133_DE19;
const SKEL_HEAD: u32 = 0x34C5_3E77;

/// Cosine of the max look half-angle (~22 degrees around screen center for smooth 1st & 3rd-person targeting).
const MIN_LOOK_COS: f32 = 0.9272;

static ORIG_PROPAGATE_FRAME: AtomicUsize = AtomicUsize::new(0);
static HAS_CAM: AtomicBool = AtomicBool::new(false);
static CAM_POS_X: AtomicU32 = AtomicU32::new(0);
static CAM_POS_Y: AtomicU32 = AtomicU32::new(0);
static CAM_POS_Z: AtomicU32 = AtomicU32::new(0);
static CAM_FWD_X: AtomicU32 = AtomicU32::new(0);
static CAM_FWD_Y: AtomicU32 = AtomicU32::new(0x3F80_0000);
static CAM_FWD_Z: AtomicU32 = AtomicU32::new(0);
static CAM_RIGHT_X: AtomicU32 = AtomicU32::new(0x3F80_0000);
static CAM_RIGHT_Y: AtomicU32 = AtomicU32::new(0);
static CAM_RIGHT_Z: AtomicU32 = AtomicU32::new(0);

/// Read-only snapshot of the latest live camera `(pos, fwd, right)` from `PropagateFrame`.
pub fn live_camera_frame() -> Option<(Vec3, Vec3, Vec3)> {
    if !HAS_CAM.load(Ordering::Acquire) {
        return None;
    }
    let pos = Vec3::new(
        f32::from_bits(CAM_POS_X.load(Ordering::Relaxed)),
        f32::from_bits(CAM_POS_Y.load(Ordering::Relaxed)),
        f32::from_bits(CAM_POS_Z.load(Ordering::Relaxed)),
    );
    let fwd = Vec3::new(
        f32::from_bits(CAM_FWD_X.load(Ordering::Relaxed)),
        f32::from_bits(CAM_FWD_Y.load(Ordering::Relaxed)),
        f32::from_bits(CAM_FWD_Z.load(Ordering::Relaxed)),
    );
    let right = Vec3::new(
        f32::from_bits(CAM_RIGHT_X.load(Ordering::Relaxed)),
        f32::from_bits(CAM_RIGHT_Y.load(Ordering::Relaxed)),
        f32::from_bits(CAM_RIGHT_Z.load(Ordering::Relaxed)),
    );
    if !pos.x.is_finite() || !fwd.x.is_finite() || !right.x.is_finite() {
        return None;
    }
    Some((pos, fwd, right))
}

#[derive(Clone, Debug)]
pub struct TargetedPed {
    pub ped: usize,
    pub handle: u32,
    pub model_key: u64,
    pub is_male: bool,
    pub is_player: bool,
    pub story_slot: Option<CharacterSlot>,
    pub display_name: String,
}

unsafe extern "system" fn hook_propagate_frame(frame: usize) {
    if is_valid_ptr(frame) {
        if let (Some(f), Some(raw_pos)) = (
            unsafe { rd::<[f32; 3]>(frame + F_FORWARD) },
            unsafe { rd::<[u32; 4]>(frame + F_POS) },
        ) {
            let fwd = Vec3::new(f[0], f[1], f[2]);
            let len = fwd.len();
            let pos = unpack_world_pos(raw_pos);
            if len > 0.25
                && fwd.x.is_finite()
                && fwd.y.is_finite()
                && fwd.z.is_finite()
                && pos.x.is_finite()
                && pos.y.is_finite()
                && pos.z.is_finite()
            {
                let nf = fwd.scale(1.0 / len);
                CAM_POS_X.store(pos.x.to_bits(), Ordering::Relaxed);
                CAM_POS_Y.store(pos.y.to_bits(), Ordering::Relaxed);
                CAM_POS_Z.store(pos.z.to_bits(), Ordering::Relaxed);
                CAM_FWD_X.store(nf.x.to_bits(), Ordering::Relaxed);
                CAM_FWD_Y.store(nf.y.to_bits(), Ordering::Relaxed);
                CAM_FWD_Z.store(nf.z.to_bits(), Ordering::Relaxed);
                if let Some(r) = unsafe { rd::<[f32; 3]>(frame + F_RIGHT) } {
                    let rv = Vec3::new(r[0], r[1], r[2]);
                    let rlen = rv.len();
                    if rlen > 0.25 && rv.x.is_finite() && rv.y.is_finite() && rv.z.is_finite() {
                        let nr = rv.scale(1.0 / rlen);
                        CAM_RIGHT_X.store(nr.x.to_bits(), Ordering::Relaxed);
                        CAM_RIGHT_Y.store(nr.y.to_bits(), Ordering::Relaxed);
                        CAM_RIGHT_Z.store(nr.z.to_bits(), Ordering::Relaxed);
                    }
                }
                HAS_CAM.store(true, Ordering::Release);
            }
        }
    }

    let orig = ORIG_PROPAGATE_FRAME.load(Ordering::Acquire);
    if orig != 0 {
        let f: unsafe extern "system" fn(usize) = unsafe { std::mem::transmute(orig) };
        unsafe { f(frame) };
    }
}

pub fn install(base_addr: usize) {
    match unsafe {
        detour::detour_or_chain(
            base_addr + RVA_PROPAGATE_FRAME,
            ENTRY_PROPAGATE_FRAME,
            &[],
            hook_propagate_frame as *const () as usize,
            &ORIG_PROPAGATE_FRAME,
        )
    } {
        Ok(mode) => tracing::info!("vi_body [obody]: PropagateFrame camera hook placed ({mode})"),
        Err(e) => tracing::warn!("vi_body [obody]: PropagateFrame camera hook failed: {e}"),
    }
}

pub fn live_camera() -> Option<(Vec3, Vec3)> {
    if !HAS_CAM.load(Ordering::Acquire) {
        return None;
    }
    let pos = Vec3::new(
        f32::from_bits(CAM_POS_X.load(Ordering::Relaxed)),
        f32::from_bits(CAM_POS_Y.load(Ordering::Relaxed)),
        f32::from_bits(CAM_POS_Z.load(Ordering::Relaxed)),
    );
    let fwd = Vec3::new(
        f32::from_bits(CAM_FWD_X.load(Ordering::Relaxed)),
        f32::from_bits(CAM_FWD_Y.load(Ordering::Relaxed)),
        f32::from_bits(CAM_FWD_Z.load(Ordering::Relaxed)),
    );
    (fwd.len() > 0.25).then_some((pos, fwd.normalize()))
}

/// Evaluates how tightly the camera ray `(cam_pos, cam_fwd)` points at a vertical segment `a..b`
/// (pelvis to head). Returns `Some((score, dist_m, best_point))` if inside `max_dist` & look cone.
pub fn score_gaze_segment(
    cam_pos: Vec3,
    cam_fwd: Vec3,
    seg_a: Vec3,
    seg_b: Vec3,
    max_dist: f32,
) -> Option<(f32, f32, Vec3)> {
    let mut best_cos = -1.0f32;
    let mut best_dist = f32::MAX;
    let mut best_pt = seg_a;

    // Sample 5 points along pelvis -> torso -> chest -> neck -> head so staring anywhere on the
    // NPC's body locks onto her smoothly regardless of camera pitch or distance.
    for step in 0..=4 {
        let t = (step as f32) * 0.25;
        let pt = Vec3::new(
            seg_a.x + (seg_b.x - seg_a.x) * t,
            seg_a.y + (seg_b.y - seg_a.y) * t,
            seg_a.z + (seg_b.z - seg_a.z) * t,
        );
        let to = pt.sub(cam_pos);
        let dist = to.len();
        if dist < 0.30 || dist > max_dist {
            continue;
        }
        let cos = to.dot(cam_fwd) / dist;
        if cos > best_cos {
            best_cos = cos;
            best_dist = dist;
            best_pt = pt;
        }
    }

    if best_cos < MIN_LOOK_COS {
        return None;
    }
    let angle_rad = best_cos.clamp(-1.0, 1.0).acos();
    let score = angle_rad * 1.5 + 0.015 * best_dist;
    Some((score, best_dist, best_pt))
}

/// Resolves a clean human-readable display name for a targeted ped.
pub fn friendly_ped_name(
    story_slot: Option<CharacterSlot>,
    model_key: u64,
    handle: u32,
    is_player: bool,
) -> String {
    if let Some(slot) = story_slot {
        return if is_player {
            format!("{} (You)", slot.display_name())
        } else {
            slot.display_name().to_owned()
        };
    }
    // Verified named female story & Vice City club/Fappages peds (`fappages.rs` & `ped-catalog.json`).
    let known: Option<&'static str> = match model_key {
        0x60C2_ED33_168C_A0AB => Some("Pricilla Pace"),
        0x79E5_A547_7516_F1E9 => Some("MonaLi$a"),
        0xEF81_C48F_4BD4_0ADD => Some("Lexi Campbell"),
        0x8382_622E_1338_4057 => Some("Zaria"),
        0xB6EE_C4DA_6504_E422 => Some("Vanessa"),
        0xC08C_2357_A7BA_2B0B => Some("Jada"),
        0x1115_7F0F_C768_263A => Some("Malena"),
        0x2D01_873C_887F_0976 => Some("Nicole"),
        0xB246_49C8_DECE_C7CE => Some("Serena"),
        0x83B2_F7D6_6155_D398 => Some("Bae-Luxe"),
        0x607D_06DA_3E30_8A2C => Some("Roxy"),
        0x34E7_08A2_3009_DDB6 => Some("Bailey"),
        0x1CFD_DD90_2C5B_AB4F => Some("Blair"),
        0x04B8_082F_7F65_B609 => Some("Mia"),
        0xE51C_07D4_7574_E857 => Some("Ali"),
        0xE964_8A99_E287_0F62 => Some("Andrea"),
        _ => None,
    };
    if let Some(nm) = known {
        return nm.to_owned();
    }
    if is_player {
        return "Player".to_owned();
    }
    let id = ((handle.wrapping_mul(2654435761) >> 24) % 99) + 1;
    format!("Female NPC #{id:02}")
}

/// Finds the female NPC the player is currently staring at (validated with `WorldProbe` LOS).
pub fn find_stared_female_npc(max_dist: f32) -> Option<TargetedPed> {
    let (cam_pos, cam_fwd) = live_camera()?;
    let player = rva::local_player_ped();
    let max_d = max_dist.clamp(4.0, 25.0);

    struct Cand {
        score: f32,
        los_pt: Vec3,
        target: TargetedPed,
    }
    let mut cands: Vec<Cand> = Vec::new();
    let mut fem_seen: u32 = 0;

    rva::for_each_live_human_ped(|ped, handle, pos, model_key, gender, story_slot| {
        if player == Some(ped) {
            return;
        }
        let is_female = story_slot.map_or(gender.is_female(), |s| !s.is_male());
        if !is_female {
            return;
        }
        if !entity_is_visible(ped) || is_ped_dead_or_dying(ped) {
            return;
        }
        fem_seen += 1;
        if pos.dist(cam_pos) > max_d + 2.0 {
            return;
        }
        let pelvis = entity_bone_world_pos(ped, SKEL_PELVIS).unwrap_or(pos);
        let head = entity_bone_world_pos(ped, SKEL_HEAD)
            .unwrap_or_else(|| Vec3::new(pos.x, pos.y, pos.z + 0.72));
        if let Some((score, _dist, best_pt)) = score_gaze_segment(cam_pos, cam_fwd, pelvis, head, max_d)
        {
            let display_name = friendly_ped_name(story_slot, model_key, handle, false);
            cands.push(Cand {
                score,
                los_pt: best_pt,
                target: TargetedPed {
                    ped,
                    handle,
                    model_key,
                    is_male: false,
                    is_player: false,
                    story_slot,
                    display_name,
                },
            });
        }
    });

    cands.sort_by(|a, b| a.score.total_cmp(&b.score));
    let cand_count = cands.len();
    for c in cands.into_iter().take(4) {
        // Pull the LOS endpoint slightly back toward camera so we don't hit the NPC's own floor/wall backing.
        let dir = c.los_pt.sub(cam_pos);
        let d = dir.len();
        let end = if d > 0.35 {
            cam_pos.add(dir.scale((d - 0.25) / d))
        } else {
            c.los_pt
        };
        if has_line_of_sight(cam_pos, end) {
            tracing::info!(
                "vi_body [obody/target]: locked {:?} ped={:#x} model={:#018x} dist={:.2}m (fem_seen={fem_seen}, cands={cand_count})",
                c.target.display_name,
                c.target.ped,
                c.target.model_key,
                d
            );
            return Some(c.target);
        }
    }
    tracing::info!(
        "vi_body [obody/target]: no stared female NPC (cam=({:.1},{:.1},{:.1}) fwd=({:.2},{:.2},{:.2}) fem_seen={fem_seen} cands={cand_count})",
        cam_pos.x, cam_pos.y, cam_pos.z, cam_fwd.x, cam_fwd.y, cam_fwd.z
    );
    None
}

/// Builds a `TargetedPed` for the local player if the player is currently female (`Lucia` / `Mandy` / `Vicky`).
pub fn target_local_female_player() -> Option<TargetedPed> {
    let ped = rva::local_player_ped()?;
    let gender = rva::ped_gender(ped);
    let story_slot = rva::identify_ped(ped);
    let is_female = story_slot.map_or(gender.is_female(), |s| !s.is_male());
    if !is_female {
        return None;
    }
    let handle = unsafe { rd::<u32>(ped + rva::ENT_HANDLE_OFF) }.unwrap_or(0);
    let model_key = rva::ped_model_key64(ped).unwrap_or(0);
    let display_name = friendly_ped_name(story_slot, model_key, handle, true);
    Some(TargetedPed {
        ped,
        handle,
        model_key,
        is_male: false,
        is_player: true,
        story_slot,
        display_name,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gaze_prefers_centered_npc_and_rejects_behind() {
        let cam_pos = Vec3::new(0.0, 0.0, 1.5);
        let cam_fwd = Vec3::new(0.0, 1.0, 0.0);

        let center = score_gaze_segment(
            cam_pos,
            cam_fwd,
            Vec3::new(0.0, 4.0, 1.0),
            Vec3::new(0.0, 4.0, 1.7),
            12.0,
        );
        let offset = score_gaze_segment(
            cam_pos,
            cam_fwd,
            Vec3::new(0.6, 4.0, 1.0),
            Vec3::new(0.6, 4.0, 1.7),
            12.0,
        );
        let behind = score_gaze_segment(
            cam_pos,
            cam_fwd,
            Vec3::new(0.0, -4.0, 1.0),
            Vec3::new(0.0, -4.0, 1.7),
            12.0,
        );
        let too_far = score_gaze_segment(
            cam_pos,
            cam_fwd,
            Vec3::new(0.0, 18.0, 1.0),
            Vec3::new(0.0, 18.0, 1.7),
            12.0,
        );

        assert!(center.is_some());
        assert!(offset.is_some());
        assert!(center.unwrap().0 < offset.unwrap().0);
        assert!(behind.is_none());
        assert!(too_far.is_none());
    }

    #[test]
    fn rage9_sector_world_pos_roundtrips() {
        let p = Vec3::new(-2221.13, -5450.35, 3.43);
        let back = rva::unpack_world_pos(rva::pack_world_pos(p));
        assert!(back.dist(p) < 1e-4, "{back:?} vs {p:?}");
    }
}
