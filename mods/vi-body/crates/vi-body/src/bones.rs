//! Multiplicative Runtime Skeleton Bone Sculpting (`crSkeleton::PoseAndUpdateFused` + `crSkeleton::Update`).
//!
//! Designed specifically to **compose cleanly on top of VISF (VI Sex Framework)**:
//! - Chains onto `0x04DA_5740` (`PoseAndUpdateFused`) and `0x04DA_4DB0` (`Update`) via `detour_or_chain`.
//! - Calls `orig(...)` FIRST so the Xbox title AND VISF complete their full skeleton pose, erect penis posing
//!   (`[1.45, 1.15, 1.15]`), oral mouth-lock, and breast/butt jiggle physics.
//! - Then multiplies the user's preset bone scales cleanly onto the live local transforms and
//!   re-propagates exact parent -> child object transforms (`obj_base`) ONLY for the touched bones!
//!
//! Verified bone tags (`bodygenitalsgen_mr1_000` & `ambient_femalebody` `packs.rpf@0x45449F70`):
//! - Jason Penis Chain: `MH_C_PenisBase` (`0x0D37_6C19`) -> `01` (`0xF543_6868`) -> `02` (`0x0A25_922C`)
//!   -> `03` (`0x18D0_AF82`) -> `Head` (`0x1465_A28F`) -> `Tip` (`0x54EE_A5B9`)
//! - Jason Scrotum/Balls: `MH_C_Scrotum` (`0x1C71_2675`), `MH_L_Testicle` (`0x0742_3B04`), `MH_R_Testicle` (`0x7258_9B5E`)
//! - Optional Female/Universal Hyper Bones: `BM_L/R_Breast`, `BM_L/R_Butt`, `MH_L/R_Butt`, `BM_Stomach`, `BM_L/R_Thigh`.

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use body_core::{BodyPreset, BoneSculpt, GarmentRefitConfig};

use crate::detour;
use crate::rva::{
    ENTRY_CR_SKELETON_POSE_UPDATE, ENTRY_CR_SKELETON_UPDATE, RVA_CR_SKELETON_POSE_UPDATE,
    RVA_CR_SKELETON_UPDATE, Vec3, bone_index_from_tag, is_valid_ptr, rd,
};
use crate::state;

// Verified joaat32 bone hashes:
const PENIS_CHAIN_TAGS: [u32; 6] = [
    0x0D37_6C19, // MH_C_PenisBase
    0xF543_6868, // MH_C_Penis01
    0x0A25_922C, // MH_C_Penis02
    0x18D0_AF82, // MH_C_Penis03
    0x1465_A28F, // MH_C_PenisHead
    0x54EE_A5B9, // MH_C_PenisTip
];
const SCROTUM_TAGS: [u32; 3] = [
    0x1C71_2675, // MH_C_Scrotum
    0x0742_3B04, // MH_L_Testicle
    0x7258_9B5E, // MH_R_Testicle
];
const BREAST_TAGS: [u32; 2] = [0xDD55_D570, 0xEBAC_0423]; // BM_L_Breast, BM_R_Breast
// Verified skinned children of BM_L/R_Breast in `ambient_femalebody` (must propagate in topological order!):
// Level 1 (children of BM_L/R_Breast): SEC_L/R_Full_Breast, BM_L/R_Top_Breast
// Level 2 (children of SEC_L/R_Full_Breast): SEC_L/R_Mid_Breast, BM_L/R_Bot_Breast
const BREAST_CHILD_L1_TAGS: [u32; 4] = [0xB9F6_05FE, 0x9588_B38E, 0xD162_4A07, 0xEC1E_6328];
const BREAST_CHILD_L2_TAGS: [u32; 4] = [0x357C_CAC0, 0xC20A_F69B, 0x15B4_A0CF, 0x5E8B_E823];
const BUTT_TAGS: [u32; 4] = [0xB2A7_CDA2, 0x3BCC_5A51, 0x3082_960E, 0xA6CB_B422]; // BM_L/R_Butt -> MH_L/R_Butt
const WAIST_TAGS: [u32; 3] = [0xE855_6444, 0x142C_5DE5, 0x798B_726C]; // BM_Stomach, BM_StomachUpper, BM_Stomach_low
const WAIST_CHILD_TAGS: [u32; 2] = [0x793B_3153, 0x2E24_BC32]; // BM_Stomach_L_low, BM_Stomach_R_low (children of BM_Stomach_low)
const THIGH_TAGS: [u32; 2] = [0xC8C4_8A54, 0x8C7B_2AD1]; // BM_L_Thigh, BM_R_Thigh (verified in packs.rpf@0x45449F70)
const THIGH_CHILD_L_TAGS: [u32; 2] = [0x5705_BDD7, 0x2419_545A]; // BM_L_ThighInner, MH_L_Thigh (children of BM_L_Thigh)
const THIGH_CHILD_R_TAGS: [u32; 2] = [0x948E_8A84, 0xA686_292D]; // BM_R_ThighInner, MH_R_Thigh (children of BM_R_Thigh)
const CALF_TAGS: [u32; 2] = [0x4DA2_EA0D, 0x3F7B_E8FD]; // BM_L_Calf, BM_R_Calf (verified in lucia.glb & LOD0_Body_Shapes_Female)
const CALF_CHILD_L_TAGS: [u32; 4] = [
    0xDD2D_EB3C, // MH_L_Calf
    0xE0F5_36E8, // MH_L_Knee
    0x0FDC_B412, // MH_L_KneeCrease
    0x272A_3B40, // BM_L_AnkleCounter
];
const CALF_CHILD_R_TAGS: [u32; 4] = [
    0x3713_8050, // MH_R_Calf
    0x6138_68BD, // MH_R_Knee
    0xD42F_2067, // MH_R_KneeCrease
    0x34BE_9009, // BM_R_AnkleCounter
];

// Verified joaat32 hashes of the Xbox title garment surface helper bones (`GM_U01_*` / `GM_L01_*`),
// extracted directly from Tier-0 Mandy, Vicky, Lucia & Jason drawables.
const GM_CHEST_TAGS: [u32; 14] = [
    0x08DB_422A, // GM_U01_C_Spine3_CB
    0xC600_3C71, // GM_U01_C_Spine3_CF
    0x2941_258A, // GM_U01_C_Spine3_L
    0xE111_0DA7, // GM_U01_C_Spine3_LB
    0xA99D_9ED1, // GM_U01_C_Spine3_LF
    0xBA95_C82D, // GM_U01_C_Spine3_R
    0xE496_F77B, // GM_U01_C_Spine3_RB
    0x89AF_41A1, // GM_U01_C_Spine3_RF
    0x059A_7019, // GM_U01_C_Spine4_CB
    0x2EB1_C24B, // GM_U01_C_Spine4_CF
    0xA14F_0DE8, // GM_U01_C_Spine4_LB
    0x7833_BBB2, // GM_U01_C_Spine4_LF
    0x83D9_CBCA, // GM_U01_C_Spine4_RB
    0xFA1B_B840, // GM_U01_C_Spine4_RF
];
const GM_BUTT_TAGS: [u32; 19] = [
    0xBDED_D60A, // GM_L01_C_Pelvis_CB
    0x8376_6110, // GM_L01_C_Pelvis_CF
    0x8BAD_F193, // GM_L01_C_Pelvis_CM
    0x0A7C_E8FC, // GM_L01_C_Pelvis_L
    0x29C4_ED06, // GM_L01_C_Pelvis_LB
    0xD66A_C637, // GM_L01_C_Pelvis_LF
    0x0418_DC40, // GM_L01_C_Pelvis_R
    0x8149_E39F, // GM_L01_C_Pelvis_RB
    0x67FC_B109, // GM_L01_C_Pelvis_RF
    0x5356_65EF, // GM_L01_L_ThighButt_CB
    0xDA7B_373C, // GM_L01_R_ThighButt_CB
    0xEEB0_086D, // GM_U01_C_Pelvis_CB
    0x3555_15BA, // GM_U01_C_Pelvis_CF
    0x648C_66BD, // GM_U01_C_Pelvis_L
    0xDADE_5CFD, // GM_U01_C_Pelvis_LB
    0x11B1_4AAA, // GM_U01_C_Pelvis_LF
    0x196D_D081, // GM_U01_C_Pelvis_R
    0x9096_4682, // GM_U01_C_Pelvis_RB
    0x6694_F290, // GM_U01_C_Pelvis_RF
];
const GM_WAIST_TAGS: [u32; 16] = [
    0x7047_A415, // GM_U01_C_Spine0_CB
    0x3348_AA18, // GM_U01_C_Spine0_CF
    0x0DF7_3A31, // GM_U01_C_Spine0_L
    0x78BA_3D1E, // GM_U01_C_Spine0_LB
    0xFC28_C3FD, // GM_U01_C_Spine0_LF
    0x47A5_ADA9, // GM_U01_C_Spine0_R
    0xD4A0_2434, // GM_U01_C_Spine0_RB
    0x9DB6_B662, // GM_U01_C_Spine0_RF
    0x9A81_4FB8, // GM_U01_C_Spine1_CB
    0xEADF_7073, // GM_U01_C_Spine1_CF
    0x35D2_3A11, // GM_U01_C_Spine1_L
    0x089D_5760, // GM_U01_C_Spine1_LB
    0x3043_26AB, // GM_U01_C_Spine1_LF
    0xC4BF_D7EA, // GM_U01_C_Spine1_R
    0x4727_C048, // GM_U01_C_Spine1_RB
    0x0FA6_5146, // GM_U01_C_Spine1_RF
];
const GM_THIGH_TAGS: [u32; 14] = [
    0x3D81_3B04, // GM_L01_L_Thigh01_CB
    0x2676_0D26, // GM_L01_L_Thigh01_CF
    0x8412_0770, // GM_L01_L_Thigh01_I
    0x3CF5_F935, // GM_L01_L_Thigh01_O
    0xC81E_7A66, // GM_L01_R_Thigh01_CB
    0xFFDF_E9E8, // GM_L01_R_Thigh01_CF
    0xEAEF_D679, // GM_L01_R_Thigh01_I
    0x392D_72F7, // GM_L01_R_Thigh01_O
    0xE6F7_F08E, // GM_U01_L_Thigh01_CB
    0xA00C_62B8, // GM_U01_L_Thigh01_CF
    0xC1C7_4946, // GM_U01_L_Thigh01_O
    0xD30C_BB8B, // GM_U01_R_Thigh01_CB
    0x76AF_02E1, // GM_U01_R_Thigh01_CF
    0x5D3F_9F0D, // GM_U01_R_Thigh01_O
];
const GM_CALF_TAGS: [u32; 16] = [
    0x8183_951C, // GM_L01_L_Calf01_CB
    0x3736_0082, // GM_L01_L_Calf01_CF
    0x070F_36EB, // GM_L01_L_Calf01_I
    0x957F_53CD, // GM_L01_L_Calf01_O
    0xB0A1_E01E, // GM_L01_R_Calf01_CB
    0x09BD_9254, // GM_L01_R_Calf01_CF
    0x5A98_092A, // GM_L01_R_Calf01_I
    0x3E04_5007, // GM_L01_R_Calf01_O
    0x3A31_03EF, // GM_L01_L_Calf02_CB
    0xF12D_71E5, // GM_L01_L_Calf02_CF
    0x2A7B_DFAE, // GM_L01_L_Calf02_I
    0x4AAC_A00B, // GM_L01_L_Calf02_O
    0xFD7C_89FF, // GM_L01_R_Calf02_CB
    0xC993_A22E, // GM_L01_R_Calf02_CF
    0x8DBA_B996, // GM_L01_R_Calf02_I
    0xBB8A_954D, // GM_L01_R_Calf02_O
];

const MAX_TRACKED_SKELS: usize = 64;

#[derive(Clone, Copy)]
struct TrackedSkel {
    skel: usize,
    is_male: bool,
    bones: BoneSculpt,
    gm_chest_scale: f32,
    gm_butt_scale: f32,
    gm_waist_scale: f32,
    gm_thigh_scale: f32,
    gm_calf_scale: f32,
    penis_idx: [i32; 6],
    scrotum_idx: [i32; 3],
    breast_idx: [i32; 2],
    breast_child_l1_idx: [i32; 4],
    breast_child_l2_idx: [i32; 4],
    butt_idx: [i32; 4],
    waist_idx: [i32; 3],
    waist_child_idx: [i32; 2],
    thigh_idx: [i32; 2],
    thigh_child_l_idx: [i32; 2],
    thigh_child_r_idx: [i32; 2],
    calf_idx: [i32; 2],
    calf_child_l_idx: [i32; 4],
    calf_child_r_idx: [i32; 4],
    gm_chest_idx: [i32; 14],
    gm_butt_idx: [i32; 19],
    gm_waist_idx: [i32; 16],
    gm_thigh_idx: [i32; 14],
    gm_calf_idx: [i32; 16],
}

static ORIG_POSE_UPDATE: AtomicUsize = AtomicUsize::new(0);
static ORIG_SKEL_UPDATE: AtomicUsize = AtomicUsize::new(0);
static HAS_ACTIVE_BONES: AtomicBool = AtomicBool::new(false);
static TRACKED: Mutex<Vec<TrackedSkel>> = Mutex::new(Vec::new());

/// Computes per-zone `GM_*` garment-surface radial outward offset in meters (NOT uniform scale!).
/// Surface helper bones (`GM_U01_*`, `GM_L01_*`) sit on the body surface relative to their parent
/// spine/pelvis/thigh bone — translating them radially outward along their parent-relative offset
/// expands fabric smoothly without creating box-wing pivot distortion.
pub fn garment_zone_offsets_m(preset: &BodyPreset, refit: &GarmentRefitConfig) -> [f32; 5] {
    if !refit.enabled {
        return [0.0; 5];
    }
    let uncapped_excess = |id: &str| -> f32 {
        if !preset.uncapped {
            return 0.0;
        }
        (preset.get_morph(id) - 1.0).max(0.0)
    };
    let chest = (uncapped_excess("gcbreasts") * 0.012
        + uncapped_excess("gcplasticbreasts") * 0.012
        + uncapped_excess("gcweightchest") * 0.006
        + (preset.bones.breast_bone_scale - 1.0).max(0.0) * 0.024
        + refit.chest_push.clamp(0.0, 1.0) * 0.012)
        .clamp(0.0, 0.025);
    let butt = (uncapped_excess("gcbutt") * 0.010
        + uncapped_excess("gcweightbutt") * 0.008
        + uncapped_excess("gchipwidth") * 0.008
        + (preset.bones.butt_bone_scale - 1.0).max(0.0) * 0.024
        + refit.butt_push.clamp(0.0, 1.0) * 0.012)
        .clamp(0.0, 0.025);
    let waist = (uncapped_excess("gcweightbelly") * 0.008
        + uncapped_excess("gcweightmuffin") * 0.008
        + (preset.bones.waist_bone_scale - 1.0) * 0.018
        + refit.waist_push.clamp(0.0, 1.0) * 0.010)
        .clamp(-0.010, 0.020);
    let thigh = (uncapped_excess("gcweightthigh") * 0.008
        + (preset.bones.thigh_bone_scale - 1.0).max(0.0) * 0.020
        + refit.thigh_push.clamp(0.0, 1.0) * 0.010)
        .clamp(0.0, 0.020);
    let calf = (uncapped_excess("gcweightcalf") * 0.008
        + (preset.bones.calf_bone_scale - 1.0).max(0.0) * 0.018
        + refit.thigh_push.clamp(0.0, 1.0) * 0.006)
        .clamp(0.0, 0.018);
    [chest, butt, waist, thigh, calf]
}

pub fn needs_garment_refit(preset: &BodyPreset, refit: &GarmentRefitConfig) -> bool {
    let o = garment_zone_offsets_m(preset, refit);
    o.iter().any(|&v| v.abs() > 0.0005)
}

/// Updates the active skeleton table from the script-thread scanner (called every ~150 ms or on preset change).
pub fn refresh_tracked_skeletons(
    entries: &[(usize, bool, BodyPreset)],
    refit: &GarmentRefitConfig,
) {
    let mut next: Vec<TrackedSkel> = Vec::with_capacity(entries.len().min(MAX_TRACKED_SKELS));
    for (skel, is_male, preset) in entries.iter().take(MAX_TRACKED_SKELS) {
        let skel = *skel;
        let is_male = *is_male;
        let bones = preset.bones;
        let gm = garment_zone_offsets_m(preset, refit);
        let gm_active = gm.iter().any(|&v| v.abs() > 0.0005);
        if !is_valid_ptr(skel) || (bones.is_neutral() && !gm_active) {
            continue;
        }
        let mut penis_idx = [-1i32; 6];
        let mut scrotum_idx = [-1i32; 3];
        let mut breast_idx = [-1i32; 2];
        let mut breast_child_l1_idx = [-1i32; 4];
        let mut breast_child_l2_idx = [-1i32; 4];
        let mut butt_idx = [-1i32; 4];
        let mut waist_idx = [-1i32; 3];
        let mut waist_child_idx = [-1i32; 2];
        let mut thigh_idx = [-1i32; 2];
        let mut thigh_child_l_idx = [-1i32; 2];
        let mut thigh_child_r_idx = [-1i32; 2];
        let mut calf_idx = [-1i32; 2];
        let mut calf_child_l_idx = [-1i32; 4];
        let mut calf_child_r_idx = [-1i32; 4];
        let mut gm_chest_idx = [-1i32; 14];
        let mut gm_butt_idx = [-1i32; 19];
        let mut gm_waist_idx = [-1i32; 16];
        let mut gm_thigh_idx = [-1i32; 14];
        let mut gm_calf_idx = [-1i32; 16];

        if is_male {
            for (i, &tag) in PENIS_CHAIN_TAGS.iter().enumerate() {
                penis_idx[i] = bone_index_from_tag(skel, tag).unwrap_or(-1);
            }
            for (i, &tag) in SCROTUM_TAGS.iter().enumerate() {
                scrotum_idx[i] = bone_index_from_tag(skel, tag).unwrap_or(-1);
            }
        }
        if !is_male {
            for (i, &tag) in BREAST_TAGS.iter().enumerate() {
                breast_idx[i] = bone_index_from_tag(skel, tag).unwrap_or(-1);
            }
            for (i, &tag) in BREAST_CHILD_L1_TAGS.iter().enumerate() {
                breast_child_l1_idx[i] = bone_index_from_tag(skel, tag).unwrap_or(-1);
            }
            for (i, &tag) in BREAST_CHILD_L2_TAGS.iter().enumerate() {
                breast_child_l2_idx[i] = bone_index_from_tag(skel, tag).unwrap_or(-1);
            }
        }
        for (i, &tag) in BUTT_TAGS.iter().enumerate() {
            butt_idx[i] = bone_index_from_tag(skel, tag).unwrap_or(-1);
        }
        for (i, &tag) in WAIST_TAGS.iter().enumerate() {
            waist_idx[i] = bone_index_from_tag(skel, tag).unwrap_or(-1);
        }
        for (i, &tag) in WAIST_CHILD_TAGS.iter().enumerate() {
            waist_child_idx[i] = bone_index_from_tag(skel, tag).unwrap_or(-1);
        }
        for (i, &tag) in THIGH_TAGS.iter().enumerate() {
            thigh_idx[i] = bone_index_from_tag(skel, tag).unwrap_or(-1);
        }
        for (i, &tag) in THIGH_CHILD_L_TAGS.iter().enumerate() {
            thigh_child_l_idx[i] = bone_index_from_tag(skel, tag).unwrap_or(-1);
        }
        for (i, &tag) in THIGH_CHILD_R_TAGS.iter().enumerate() {
            thigh_child_r_idx[i] = bone_index_from_tag(skel, tag).unwrap_or(-1);
        }
        for (i, &tag) in CALF_TAGS.iter().enumerate() {
            calf_idx[i] = bone_index_from_tag(skel, tag).unwrap_or(-1);
        }
        for (i, &tag) in CALF_CHILD_L_TAGS.iter().enumerate() {
            calf_child_l_idx[i] = bone_index_from_tag(skel, tag).unwrap_or(-1);
        }
        for (i, &tag) in CALF_CHILD_R_TAGS.iter().enumerate() {
            calf_child_r_idx[i] = bone_index_from_tag(skel, tag).unwrap_or(-1);
        }
        if gm_active {
            for (i, &tag) in GM_CHEST_TAGS.iter().enumerate() {
                gm_chest_idx[i] = bone_index_from_tag(skel, tag).unwrap_or(-1);
            }
            for (i, &tag) in GM_BUTT_TAGS.iter().enumerate() {
                gm_butt_idx[i] = bone_index_from_tag(skel, tag).unwrap_or(-1);
            }
            for (i, &tag) in GM_WAIST_TAGS.iter().enumerate() {
                gm_waist_idx[i] = bone_index_from_tag(skel, tag).unwrap_or(-1);
            }
            for (i, &tag) in GM_THIGH_TAGS.iter().enumerate() {
                gm_thigh_idx[i] = bone_index_from_tag(skel, tag).unwrap_or(-1);
            }
            for (i, &tag) in GM_CALF_TAGS.iter().enumerate() {
                gm_calf_idx[i] = bone_index_from_tag(skel, tag).unwrap_or(-1);
            }
        }

        next.push(TrackedSkel {
            skel,
            is_male,
            bones,
            gm_chest_scale: gm[0],
            gm_butt_scale: gm[1],
            gm_waist_scale: gm[2],
            gm_thigh_scale: gm[3],
            gm_calf_scale: gm[4],
            penis_idx,
            scrotum_idx,
            breast_idx,
            breast_child_l1_idx,
            breast_child_l2_idx,
            butt_idx,
            waist_idx,
            waist_child_idx,
            thigh_idx,
            thigh_child_l_idx,
            thigh_child_r_idx,
            calf_idx,
            calf_child_l_idx,
            calf_child_r_idx,
            gm_chest_idx,
            gm_butt_idx,
            gm_waist_idx,
            gm_thigh_idx,
            gm_calf_idx,
        });
    }
    let any = !next.is_empty();
    if let Ok(mut g) = TRACKED.lock() {
        *g = next;
    }
    HAS_ACTIVE_BONES.store(any, Ordering::Release);
}

#[derive(Clone, Copy)]
struct Quat {
    x: f32,
    y: f32,
    z: f32,
    w: f32,
}

impl Quat {
    #[inline]
    fn from_arr(a: [f32; 4]) -> Self {
        let len = (a[0] * a[0] + a[1] * a[1] + a[2] * a[2] + a[3] * a[3]).sqrt();
        if len > 1e-6 {
            Self { x: a[0] / len, y: a[1] / len, z: a[2] / len, w: a[3] / len }
        } else {
            Self { x: 0.0, y: 0.0, z: 0.0, w: 1.0 }
        }
    }

    #[inline]
    fn mul(self, b: Self) -> Self {
        Self {
            x: self.w * b.x + self.x * b.w + self.y * b.z - self.z * b.y,
            y: self.w * b.y - self.x * b.z + self.y * b.w + self.z * b.x,
            z: self.w * b.z + self.x * b.y - self.y * b.x + self.z * b.w,
            w: self.w * b.w - self.x * b.x - self.y * b.y - self.z * b.z,
        }
    }

    #[inline]
    fn rotate_vec(self, v: Vec3) -> Vec3 {
        let uv = Vec3::new(
            self.y * v.z - self.z * v.y,
            self.z * v.x - self.x * v.z,
            self.x * v.y - self.y * v.x,
        );
        let uuv = Vec3::new(
            self.y * uv.z - self.z * uv.y,
            self.z * uv.x - self.x * uv.z,
            self.x * uv.y - self.y * uv.x,
        );
        v.add(uv.scale(2.0 * self.w)).add(uuv.scale(2.0))
    }
}

#[inline]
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

/// Multiplies local scale of `bone_idx` by `mult` and updates its object transform from its parent's live `obj` transform.
unsafe fn scale_single_bone(
    pose_buf: usize,
    obj_base: usize,
    remap_base: usize,
    total_bones: i32,
    active_slots: i32,
    part0_count: i32,
    part0_parents: usize,
    extra_parents: usize,
    bone_idx: i32,
    mult: [f32; 3],
) {
    if bone_idx < 0 || bone_idx >= total_bones {
        return;
    }
    let sl = unsafe { rd::<i16>(remap_base + (bone_idx as usize) * 2) }.unwrap_or(-1);
    if sl < 0 || (sl as i32) >= active_slots {
        return;
    }
    let lp = pose_buf + (sl as usize) * 0x30;
    let ls_r = unsafe { rd::<[f32; 4]>(lp + 0x20) }.unwrap_or([1.0, 1.0, 1.0, 0.0]);
    let new_ls = [
        (ls_r[0] * mult[0]).clamp(0.25, 3.0),
        (ls_r[1] * mult[1]).clamp(0.25, 3.0),
        (ls_r[2] * mult[2]).clamp(0.25, 3.0),
        ls_r[3],
    ];
    unsafe { std::ptr::write_unaligned((lp + 0x20) as *mut [f32; 4], new_ls) };

    // Update object transform (`obj_base + sl * 0x30`) using parent's live object transform.
    let pidx = unsafe { get_bone_parent(bone_idx, part0_count, part0_parents, extra_parents) };
    let psl = if pidx >= 0 && pidx < total_bones {
        unsafe { rd::<i16>(remap_base + (pidx as usize) * 2) }.unwrap_or(-1)
    } else {
        -1
    };
    let dst = obj_base + (sl as usize) * 0x30;
    if psl >= 0 && (psl as i32) < active_slots {
        let pp = obj_base + (psl as usize) * 0x30;
        let pq = Quat::from_arr(unsafe { rd::<[f32; 4]>(pp) }.unwrap_or([0.0, 0.0, 0.0, 1.0]));
        let pt_r = unsafe { rd::<[f32; 3]>(pp + 0x10) }.unwrap_or([0.0; 3]);
        let ps_r = unsafe { rd::<[f32; 3]>(pp + 0x20) }.unwrap_or([1.0; 3]);
        let lq = Quat::from_arr(unsafe { rd::<[f32; 4]>(lp) }.unwrap_or([0.0, 0.0, 0.0, 1.0]));
        let lt_r = unsafe { rd::<[f32; 3]>(lp + 0x10) }.unwrap_or([0.0; 3]);

        let oq = pq.mul(lq);
        let scaled_lt = Vec3::new(ps_r[0] * lt_r[0], ps_r[1] * lt_r[1], ps_r[2] * lt_r[2]);
        let ot = Vec3::new(pt_r[0], pt_r[1], pt_r[2]).add(pq.rotate_vec(scaled_lt));
        let os = [ps_r[0] * new_ls[0], ps_r[1] * new_ls[1], ps_r[2] * new_ls[2], 0.0];
        unsafe {
            std::ptr::write_unaligned(dst as *mut [f32; 4], [oq.x, oq.y, oq.z, oq.w]);
            std::ptr::write_unaligned((dst + 0x10) as *mut [f32; 4], [ot.x, ot.y, ot.z, 0.0]);
            std::ptr::write_unaligned((dst + 0x20) as *mut [f32; 4], os);
        }
    } else {
        let cur_os = unsafe { rd::<[f32; 4]>(dst + 0x20) }.unwrap_or([1.0, 1.0, 1.0, 0.0]);
        let os = [
            (cur_os[0] * mult[0]).clamp(0.25, 3.0),
            (cur_os[1] * mult[1]).clamp(0.25, 3.0),
            (cur_os[2] * mult[2]).clamp(0.25, 3.0),
            cur_os[3],
        ];
        unsafe { std::ptr::write_unaligned((dst + 0x20) as *mut [f32; 4], os) };
    }
}

/// Translates a `GM_*` garment-surface helper bone radially outward along its parent-relative
/// local translation vector (leaving rotation and scale `[1,1,1]` untouched — zero wing distortion!).
unsafe fn push_gm_bone_radially(
    pose_buf: usize,
    obj_base: usize,
    remap_base: usize,
    total_bones: i32,
    active_slots: i32,
    part0_count: i32,
    part0_parents: usize,
    extra_parents: usize,
    bone_idx: i32,
    push_m: f32,
) {
    if bone_idx < 0 || bone_idx >= total_bones || push_m.abs() < 1e-4 {
        return;
    }
    let sl = unsafe { rd::<i16>(remap_base + (bone_idx as usize) * 2) }.unwrap_or(-1);
    if sl < 0 || (sl as i32) >= active_slots {
        return;
    }
    let lp = pose_buf + (sl as usize) * 0x30;
    let lt_r = unsafe { rd::<[f32; 4]>(lp + 0x10) }.unwrap_or([0.0; 4]);
    let len = (lt_r[0] * lt_r[0] + lt_r[1] * lt_r[1] + lt_r[2] * lt_r[2]).sqrt();
    if len < 0.015 {
        return;
    }
    let scale = ((len + push_m) / len).clamp(0.80, 1.35);
    let new_lt = [lt_r[0] * scale, lt_r[1] * scale, lt_r[2] * scale, lt_r[3]];
    unsafe { std::ptr::write_unaligned((lp + 0x10) as *mut [f32; 4], new_lt) };

    let pidx = unsafe { get_bone_parent(bone_idx, part0_count, part0_parents, extra_parents) };
    let psl = if pidx >= 0 && pidx < total_bones {
        unsafe { rd::<i16>(remap_base + (pidx as usize) * 2) }.unwrap_or(-1)
    } else {
        -1
    };
    let dst = obj_base + (sl as usize) * 0x30;
    if psl >= 0 && (psl as i32) < active_slots {
        let pp = obj_base + (psl as usize) * 0x30;
        let pq = Quat::from_arr(unsafe { rd::<[f32; 4]>(pp) }.unwrap_or([0.0, 0.0, 0.0, 1.0]));
        let pt_r = unsafe { rd::<[f32; 3]>(pp + 0x10) }.unwrap_or([0.0; 3]);
        let ps_r = unsafe { rd::<[f32; 3]>(pp + 0x20) }.unwrap_or([1.0; 3]);
        let scaled_lt = Vec3::new(ps_r[0] * new_lt[0], ps_r[1] * new_lt[1], ps_r[2] * new_lt[2]);
        let ot = Vec3::new(pt_r[0], pt_r[1], pt_r[2]).add(pq.rotate_vec(scaled_lt));
        unsafe { std::ptr::write_unaligned((dst + 0x10) as *mut [f32; 4], [ot.x, ot.y, ot.z, 0.0]) };
    }
}

/// Applies multiplicative bone scaling to a tracked skeleton right after the Xbox title (and VISF) finish posing.
unsafe fn apply_bones_to_skel(skel: usize, entry: &TrackedSkel) {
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
    let n = active_slots as usize;
    let obj_base = pose_buf + n * 0x30 + 0x30;
    let remap_base = pose_buf + n * 0x60 + 0x30;
    let sd0 = unsafe { rd::<usize>(skel + 0x18) }.unwrap_or(0);
    let part0_parents = if is_valid_ptr(sd0) {
        unsafe { rd::<usize>(sd0 + 0x40) }.unwrap_or(0)
    } else {
        0
    };
    let extra_parents = unsafe { rd::<usize>(skel + 0x198) }.unwrap_or(0);
    let b = &entry.bones;

    // 1. Male Genitals (Jason): scale `MH_C_PenisBase` by `[length, girth, girth]`,
    //    keep `Penis01..03` at `[1,1,1]` (propagating parent scale down without ballooning!),
    //    scale `PenisHead` by `penis_head`, and propagate `PenisTip`!
    if entry.is_male {
        let penis_changed = (b.penis_length - 1.0).abs() > 0.005
            || (b.penis_girth - 1.0).abs() > 0.005
            || (b.penis_head - 1.0).abs() > 0.005;
        if penis_changed && entry.penis_idx[0] >= 0 {
            let l = b.penis_length.clamp(0.45, 2.50);
            let g = b.penis_girth.clamp(0.50, 2.20);
            let h = b.penis_head.clamp(0.60, 2.00);
            let mults: [[f32; 3]; 6] = [
                [l, g, g],       // MH_C_PenisBase
                [1.0, 1.0, 1.0], // MH_C_Penis01
                [1.0, 1.0, 1.0], // MH_C_Penis02
                [1.0, 1.0, 1.0], // MH_C_Penis03
                [h, h, h],       // MH_C_PenisHead
                [1.0, 1.0, 1.0], // MH_C_PenisTip
            ];
            for (i, &bidx) in entry.penis_idx.iter().enumerate() {
                if bidx >= 0 {
                    unsafe {
                        scale_single_bone(
                            pose_buf,
                            obj_base,
                            remap_base,
                            total_bones,
                            active_slots,
                            part0_count,
                            part0_parents,
                            extra_parents,
                            bidx,
                            mults[i],
                        );
                    }
                }
            }
        }

        if (b.scrotum_size - 1.0).abs() > 0.005 {
            let s = b.scrotum_size.clamp(0.50, 2.20);
            // Scale `MH_C_Scrotum` ONLY if present, then re-propagate testicles at `[1,1,1]` so
            // they inherit scrotum scale cleanly without squaring; if `Scrotum` absent, scale testicles directly.
            let has_scrotum = entry.scrotum_idx[0] >= 0;
            if has_scrotum {
                unsafe {
                    scale_single_bone(
                        pose_buf, obj_base, remap_base, total_bones, active_slots,
                        part0_count, part0_parents, extra_parents, entry.scrotum_idx[0], [s, s, s],
                    );
                }
            }
            let test_m = if has_scrotum { [1.0, 1.0, 1.0] } else { [s, s, s] };
            for &bidx in &entry.scrotum_idx[1..] {
                if bidx >= 0 {
                    unsafe {
                        scale_single_bone(
                            pose_buf, obj_base, remap_base, total_bones, active_slots,
                            part0_count, part0_parents, extra_parents, bidx, test_m,
                        );
                    }
                }
            }
        }
    }

    // 2. Optional Hyper Body Bones (only runs when user explicitly moves a hyper slider away from 1.0).
    //    Always re-propagates skinned child bones in strict parent -> child topological order at `[1,1,1]`
    //    so every vertex skinned to child bones inherits the parent's scale cleanly without compounding!
    if !entry.is_male && (b.breast_bone_scale - 1.0).abs() > 0.005 {
        let s = b.breast_bone_scale.clamp(0.55, 2.20);
        for &bidx in &entry.breast_idx {
            if bidx >= 0 {
                unsafe {
                    scale_single_bone(
                        pose_buf, obj_base, remap_base, total_bones, active_slots,
                        part0_count, part0_parents, extra_parents, bidx, [s, s, s],
                    );
                }
            }
        }
        for &bidx in &entry.breast_child_l1_idx {
            if bidx >= 0 {
                unsafe {
                    scale_single_bone(
                        pose_buf, obj_base, remap_base, total_bones, active_slots,
                        part0_count, part0_parents, extra_parents, bidx, [1.0, 1.0, 1.0],
                    );
                }
            }
        }
        for &bidx in &entry.breast_child_l2_idx {
            if bidx >= 0 {
                unsafe {
                    scale_single_bone(
                        pose_buf, obj_base, remap_base, total_bones, active_slots,
                        part0_count, part0_parents, extra_parents, bidx, [1.0, 1.0, 1.0],
                    );
                }
            }
        }
    }
    if (b.butt_bone_scale - 1.0).abs() > 0.005 {
        let s = b.butt_bone_scale.clamp(0.55, 2.20);
        // BM_L_Butt (0) -> MH_L_Butt (2), BM_R_Butt (1) -> MH_R_Butt (3):
        // Scale BM_L/R_Butt by [s,s,s], then propagate child MH_L/R_Butt at [1,1,1] (prevents s^2 squaring!).
        let has_bm_l = entry.butt_idx[0] >= 0;
        let has_bm_r = entry.butt_idx[1] >= 0;
        for &bidx in &entry.butt_idx[0..2] {
            if bidx >= 0 {
                unsafe {
                    scale_single_bone(
                        pose_buf, obj_base, remap_base, total_bones, active_slots,
                        part0_count, part0_parents, extra_parents, bidx, [s, s, s],
                    );
                }
            }
        }
        if entry.butt_idx[2] >= 0 {
            let m = if has_bm_l { [1.0, 1.0, 1.0] } else { [s, s, s] };
            unsafe {
                scale_single_bone(
                    pose_buf, obj_base, remap_base, total_bones, active_slots,
                    part0_count, part0_parents, extra_parents, entry.butt_idx[2], m,
                );
            }
        }
        if entry.butt_idx[3] >= 0 {
            let m = if has_bm_r { [1.0, 1.0, 1.0] } else { [s, s, s] };
            unsafe {
                scale_single_bone(
                    pose_buf, obj_base, remap_base, total_bones, active_slots,
                    part0_count, part0_parents, extra_parents, entry.butt_idx[3], m,
                );
            }
        }
    }
    if (b.waist_bone_scale - 1.0).abs() > 0.005 {
        let s = b.waist_bone_scale.clamp(0.65, 1.60);
        for &bidx in &entry.waist_idx {
            if bidx >= 0 {
                unsafe {
                    scale_single_bone(
                        pose_buf, obj_base, remap_base, total_bones, active_slots,
                        part0_count, part0_parents, extra_parents, bidx, [1.0, s, s],
                    );
                }
            }
        }
        let child_m = if entry.waist_idx[2] >= 0 { [1.0, 1.0, 1.0] } else { [1.0, s, s] };
        for &bidx in &entry.waist_child_idx {
            if bidx >= 0 {
                unsafe {
                    scale_single_bone(
                        pose_buf, obj_base, remap_base, total_bones, active_slots,
                        part0_count, part0_parents, extra_parents, bidx, child_m,
                    );
                }
            }
        }
    }
    if (b.thigh_bone_scale - 1.0).abs() > 0.005 {
        let s = b.thigh_bone_scale.clamp(0.65, 1.80);
        for &bidx in &entry.thigh_idx {
            if bidx >= 0 {
                unsafe {
                    scale_single_bone(
                        pose_buf, obj_base, remap_base, total_bones, active_slots,
                        part0_count, part0_parents, extra_parents, bidx, [1.0, s, s],
                    );
                }
            }
        }
        let child_l_m = if entry.thigh_idx[0] >= 0 { [1.0, 1.0, 1.0] } else { [1.0, s, s] };
        for &bidx in &entry.thigh_child_l_idx {
            if bidx >= 0 {
                unsafe {
                    scale_single_bone(
                        pose_buf, obj_base, remap_base, total_bones, active_slots,
                        part0_count, part0_parents, extra_parents, bidx, child_l_m,
                    );
                }
            }
        }
        let child_r_m = if entry.thigh_idx[1] >= 0 { [1.0, 1.0, 1.0] } else { [1.0, s, s] };
        for &bidx in &entry.thigh_child_r_idx {
            if bidx >= 0 {
                unsafe {
                    scale_single_bone(
                        pose_buf, obj_base, remap_base, total_bones, active_slots,
                        part0_count, part0_parents, extra_parents, bidx, child_r_m,
                    );
                }
            }
        }
    }
    if (b.calf_bone_scale - 1.0).abs() > 0.005 {
        let s = b.calf_bone_scale.clamp(0.65, 1.80);
        // Verified against `LOD0_Body_Shapes_Female`: BM_L/R_Calf local X is shin length (1.0),
        // local Y & Z are radial calf girth! Scale BM_L/R_Calf by [1.0, s, s], then re-propagate
        // skinned children (MH_L/R_Calf, MH_L/R_Knee, MH_L/R_KneeCrease, BM_L/R_AnkleCounter) at [1,1,1].
        for &bidx in &entry.calf_idx {
            if bidx >= 0 {
                unsafe {
                    scale_single_bone(
                        pose_buf, obj_base, remap_base, total_bones, active_slots,
                        part0_count, part0_parents, extra_parents, bidx, [1.0, s, s],
                    );
                }
            }
        }
        let child_l_m = if entry.calf_idx[0] >= 0 { [1.0, 1.0, 1.0] } else { [1.0, s, s] };
        for &bidx in &entry.calf_child_l_idx {
            if bidx >= 0 {
                unsafe {
                    scale_single_bone(
                        pose_buf, obj_base, remap_base, total_bones, active_slots,
                        part0_count, part0_parents, extra_parents, bidx, child_l_m,
                    );
                }
            }
        }
        let child_r_m = if entry.calf_idx[1] >= 0 { [1.0, 1.0, 1.0] } else { [1.0, s, s] };
        for &bidx in &entry.calf_child_r_idx {
            if bidx >= 0 {
                unsafe {
                    scale_single_bone(
                        pose_buf, obj_base, remap_base, total_bones, active_slots,
                        part0_count, part0_parents, extra_parents, bidx, child_r_m,
                    );
                }
            }
        }
    }

    // 3. Live Garment Surface Helper-Bone Refit (`GM_U01_*` / `GM_L01_*`):
    //    Translates garment surface helper bones radially outward (preserving [1,1,1] scale)
    //    so worn clothes expand smoothly without angular box-wing distortion!
    let push_gm_zone = |indices: &[i32], push_m: f32| {
        if push_m.abs() <= 0.0005 {
            return;
        }
        for &bidx in indices {
            if bidx >= 0 {
                unsafe {
                    push_gm_bone_radially(
                        pose_buf, obj_base, remap_base, total_bones, active_slots,
                        part0_count, part0_parents, extra_parents, bidx, push_m,
                    );
                }
            }
        }
    };
    push_gm_zone(&entry.gm_chest_idx, entry.gm_chest_scale);
    push_gm_zone(&entry.gm_butt_idx, entry.gm_butt_scale);
    push_gm_zone(&entry.gm_waist_idx, entry.gm_waist_scale);
    push_gm_zone(&entry.gm_thigh_idx, entry.gm_thigh_scale);
    push_gm_zone(&entry.gm_calf_idx, entry.gm_calf_scale);
}

fn find_tracked(skel: usize) -> Option<TrackedSkel> {
    if !HAS_ACTIVE_BONES.load(Ordering::Acquire) || !state::is_enabled() {
        return None;
    }
    let g = TRACKED.try_lock().ok()?;
    g.iter().find(|t| t.skel == skel).copied()
}

unsafe extern "system" fn hook_pose_update(skel: usize, frame_data: usize, map: usize) {
    let orig = ORIG_POSE_UPDATE.load(Ordering::Acquire);
    if orig != 0 {
        let f: unsafe extern "system" fn(usize, usize, usize) = unsafe { std::mem::transmute(orig) };
        unsafe { f(skel, frame_data, map) };
    }
    if let Some(entry) = find_tracked(skel) {
        unsafe { apply_bones_to_skel(skel, &entry) };
    }
}

unsafe extern "system" fn hook_skel_update(skel: usize) {
    let orig = ORIG_SKEL_UPDATE.load(Ordering::Acquire);
    if orig != 0 {
        let f: unsafe extern "system" fn(usize) = unsafe { std::mem::transmute(orig) };
        unsafe { f(skel) };
    }
    if let Some(entry) = find_tracked(skel) {
        unsafe { apply_bones_to_skel(skel, &entry) };
    }
}

pub fn install(base_addr: usize) {
    match unsafe {
        detour::detour_or_chain(
            base_addr + RVA_CR_SKELETON_POSE_UPDATE,
            ENTRY_CR_SKELETON_POSE_UPDATE,
            &[],
            hook_pose_update as *const () as usize,
            &ORIG_POSE_UPDATE,
        )
    } {
        Ok(mode) => tracing::info!("vi_body: crSkeleton::PoseAndUpdateFused hook placed ({mode})"),
        Err(e) => tracing::warn!("vi_body: crSkeleton::PoseAndUpdateFused hook failed: {e}"),
    }

    match unsafe {
        detour::detour_or_chain(
            base_addr + RVA_CR_SKELETON_UPDATE,
            ENTRY_CR_SKELETON_UPDATE,
            &[],
            hook_skel_update as *const () as usize,
            &ORIG_SKEL_UPDATE,
        )
    } {
        Ok(mode) => tracing::info!("vi_body: crSkeleton::Update hook placed ({mode})"),
        Err(e) => tracing::warn!("vi_body: crSkeleton::Update hook failed: {e}"),
    }
}
