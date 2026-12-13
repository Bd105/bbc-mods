//! Verified GTA 6 (Xbox Series X build 1.0.2.1) RVAs, memory access helpers,
//! ped pool iteration, skeleton lookups, and 4-character identification (Mandy/Vicky/Lucia/Jason).

#![allow(dead_code)]

use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};

use body_core::CharacterSlot;

pub static BASE: AtomicUsize = AtomicUsize::new(0);
pub static TLS_INDEX: AtomicU32 = AtomicU32::new(u32::MAX);

// --- Verified detours (all prologues byte-verified against `game_scarlett_master.exe` 1.0.2.1) ---
pub const RVA_APPLY_BODYSHAPE: usize = 0x0118_2D30;
pub const ENTRY_APPLY_BODYSHAPE: &[u8] = &[
    0x41, 0x56, 0x56, 0x57, 0x53, 0x48, 0x83, 0xEC, 0x28, 0x83, 0xB9, 0x60, 0x01, 0x00, 0x00, 0x00,
];

pub const RVA_LOOKUP_FLEX31266: usize = 0x03E4_95E0;
pub const ENTRY_LOOKUP_FLEX31266: &[u8] = &[
    0x41, 0x56, 0x56, 0x57, 0x53, 0x48, 0x83, 0xEC, 0x28, 0x89, 0xCF, 0x44, 0x89, 0xCB, 0x44, 0x89,
    0xC6,
];

pub const RVA_CR_SKELETON_POSE_UPDATE: usize = 0x04DA_5740;
pub const ENTRY_CR_SKELETON_POSE_UPDATE: &[u8] =
    &[0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53];

pub const RVA_CR_SKELETON_UPDATE: usize = 0x04DA_4DB0;
pub const ENTRY_CR_SKELETON_UPDATE: &[u8] = &[0x56, 0x57, 0x48, 0x83, 0xEC, 0x28];

pub const RVA_PROPAGATE_FRAME: usize = 0x00F5_1CB0;
pub const ENTRY_PROPAGATE_FRAME: &[u8] = &[0x56, 0x57, 0x48, 0x81, 0xEC, 0xF8, 0x00, 0x00, 0x00];

pub const RVA_SCR_UPDATE_ALL: usize = 0x03DE_C110;
pub const ENTRY_SCR_UPDATE_ALL: &[u8] = &[
    0x41, 0x57, 0x41, 0x56, 0x56, 0x57, 0x53, 0x48, 0x81, 0xEC, 0xA0, 0x00, 0x00, 0x00,
];

pub const RVA_TEXT_LOOKUP: usize = 0x0375_D280;
pub const ENTRY_TEXT_LOOKUP: &[u8] =
    &[0x56, 0x57, 0x53, 0x48, 0x83, 0xEC, 0x40, 0x45, 0x31, 0xC9, 0x31, 0xF6];

/// Every-frame main-thread streaming-safe tick (`0x140C4CE10`, verified against 1.0.2.1 & VISF).
/// Safe window for `RVA_LOAD_LOOK` (`0x145BAFA20`) with zero `[0x14764B400 + 0x0C]` worker race.
/// 11-byte entry (`sub rsp, 0x28; mov rax, [rip + 0x08D5DF15]`), RIP-relative disp32 at offset 7.
pub const RVA_EVERY_FRAME_STREAM: usize = 0x00C4_CE10;
pub const ENTRY_EVERY_FRAME_STREAM: &[u8] =
    &[0x48, 0x83, 0xEC, 0x28, 0x48, 0x8B, 0x05, 0x15, 0xDF, 0xD5, 0x08];
pub const RIP_REL_EVERY_FRAME_STREAM: &[usize] = &[7];

/// Verified 1.0.2.1 look streaming functions (shared with VISF / `swap/wears.rs`).
pub const RVA_DEFAULT_LOOK: usize = 0x05B5_6080;
pub const ENTRY_DEFAULT_LOOK: &[u8] = &[0x56, 0x57, 0x55, 0x53, 0x48, 0x83, 0xEC, 0x28];
pub const RVA_LOAD_LOOK: usize = 0x05BA_FA20;
pub const ENTRY_LOAD_LOOK: &[u8] = &[0x41, 0x56, 0x56, 0x57, 0x55, 0x53, 0x48, 0x83, 0xEC, 0x70];

// --- Direct game calls ---
pub const RVA_GET_ENT_TBL: usize = 0x04D9_FA40;
pub const RVA_EXPR_COMP_IDX: usize = 0x0ABC_3B18;
pub const RVA_RIG_PARENT_IDX: usize = 0x099A_9FE8;
pub const RVA_RIG_COMP_IDX: usize = 0x0A95_DF30;
pub const RVA_SET_EXPR_FLOAT: usize = 0x04F8_2240;
pub const RVA_SET_RIG_FLOAT: usize = 0x04F9_5310;

pub const RVA_GET_ENTITY_SKELETON: usize = 0x04E2_58A0;
pub const RVA_GET_BONE_IDX_FROM_TAG: usize = 0x0007_46E0;
pub const RVA_GET_ENTITY_BONE_POS: usize = 0x00AA_A700;

pub const RVA_PUT_PIECE: usize = 0x0385_0C10;
pub const RVA_LOCK: usize = 0x0000_4B40;
pub const RVA_UNLOCK: usize = 0x04D9_DAB0;
pub const RVA_NATIVES_LOCK: usize = 0x0AAD_44E0;

pub const RVA_FEED_POST_TYPE1: usize = 0x0225_C6F0;
pub const RVA_FEED_GUARD: usize = 0x074F_6B00;
pub const RVA_FEED_OBJ_PTR: usize = 0x078A_EF28;

// --- Globals ---
pub const RVA_PLAYER_PED: usize = 0x0AB5_6E38;
pub const RVA_PED_POOL: usize = 0x0ABB_6918;
pub const RVA_COMP_MUL: usize = 0x0ABB_EECC;
pub const RVA_COMP_TABLE: usize = 0x0ABB_EED8;
pub const RVA_COMP_POOL: usize = 0x0ABB_EEE8;

const RVA_MAP_COUNT: usize = 0x076D_5CD4;
const RVA_MAP_BUCKETS: usize = 0x076D_5CD8;
const RVA_IN_USE: usize = 0x076D_5CC0;
const RVA_RECORDS: usize = 0x076D_5C98;
const RVA_STRIDE: usize = 0x076D_5CA0;
const BUCKET_STRIDE: usize = 0x58;
const NO_MODEL: u32 = 0x003F_FFFF;

// --- Verified character model keys & body piece IDs ---
pub const MANDY_MODEL_KEY: u64 = 0x9546_0BFD_B390_7738;
pub const VICKI_MODEL_KEY: u64 = 0x6307_3D1E_E4A0_783A;
pub const LUCIA_MODEL_KEY: u64 = 0x6B13_B6B4_3F95_9856;
pub const JASON_MODEL_KEY: u64 = 0xFBF1_DAE4_1545_B75D;
/// Dancer ped model (`packs.rpf@3a60010`): defines Mandy's exact skin-tone-matched `fr1` nipples
/// (`0x768f_20fb`) and `FEM_GENITALS` (`0x1ee1_efb2`, lower diffuse identical to Mandy's `bodylowers`).
pub const MANDY_TONE_MODEL_KEY: u64 = 0x60C2_ED33_168C_A0AB;
/// Vicki-tone nude pack (`packs.rpf@42a1010`): defines Vicki's exact tanned `FEM_GENITALS` (`0x0d0f_4c0d`).
pub const VICKI_GENITALS_MODEL_KEY: u64 = 0x701B_45EC_E9EE_F895;
/// Where a model record keeps the hash its outfits are filed under (`swap/wears.rs`).
const RECORD_WARDROBE_OFF: usize = 0x21C;

pub const MANDY_BODYUPPERS: u32 = 0x806B_7D17;
pub const MANDY_BODYLOWERS: u32 = 0x2D33_8191;
pub const MANDY_NIPPLES: u32 = 0x768F_20FB;

pub const VICKI_BODYUPPERS: u32 = 0x0E90_6361;
pub const VICKI_BODYLOWERS: u32 = 0x322B_75C7;
pub const VICKI_NIPPLES: u32 = 0xC4F3_ABEA;
pub const VICKI_AREOLAS: u32 = 0xB6EB_5CA8;

pub const LUCIA_BODYUPPERS: &[u32] = &[0x492E_EE75, 0x5CA5_6403, 0x6675_A3A8];
pub const LUCIA_BODYLOWERS: &[u32] = &[0x07D2_7AF3, 0xC692_BC3F, 0x06BE_D6F8, 0xDC18_0DCE];

pub const JASON_BODYUPPERS: &[u32] = &[0x3799_C88D, 0xB9BA_B173, 0x2DFA_D671];
pub const JASON_BODYLOWERS: &[u32] = &[0xA653_999B, 0x2578_9079, 0x6D06_9BF3, 0xE13A_2B84];

pub const ENT_MODEL_INFO_OFF: usize = 0x20;
pub const ENT_KIND_OFF: usize = 0x30;
pub const ENT_RIGHT_OFF: usize = 0x40;
pub const ENT_FWD_OFF: usize = 0x50;
pub const ENT_UP_OFF: usize = 0x60;
pub const ENT_POS_OFF: usize = 0x70;
pub const ENT_HANDLE_OFF: usize = 0x9C;

#[inline]
pub fn base() -> usize {
    BASE.load(Ordering::Acquire)
}

#[inline]
pub fn is_valid_ptr(addr: usize) -> bool {
    addr >= 0x1_0000 && addr < 0x0000_7FFF_FFFF_0000
}

#[inline]
pub unsafe fn rd<T: Copy>(addr: usize) -> Option<T> {
    if !is_valid_ptr(addr) {
        return None;
    }
    Some(unsafe { (addr as *const T).read_unaligned() })
}

#[inline]
pub unsafe fn wr<T: Copy>(addr: usize, val: T) {
    if is_valid_ptr(addr) {
        unsafe { (addr as *mut T).write_unaligned(val) };
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Vec3 {
    pub x: f32,
    pub y: f32,
    pub z: f32,
}

impl Vec3 {
    pub const ZERO: Self = Self { x: 0.0, y: 0.0, z: 0.0 };
    #[inline]
    pub fn new(x: f32, y: f32, z: f32) -> Self {
        Self { x, y, z }
    }
    #[inline]
    pub fn add(self, o: Self) -> Self {
        Self::new(self.x + o.x, self.y + o.y, self.z + o.z)
    }
    #[inline]
    pub fn sub(self, o: Self) -> Self {
        Self::new(self.x - o.x, self.y - o.y, self.z - o.z)
    }
    #[inline]
    pub fn scale(self, s: f32) -> Self {
        Self::new(self.x * s, self.y * s, self.z * s)
    }
    #[inline]
    pub fn dot(self, o: Self) -> f32 {
        self.x * o.x + self.y * o.y + self.z * o.z
    }
    #[inline]
    pub fn cross(self, o: Self) -> Self {
        Self::new(
            self.y * o.z - self.z * o.y,
            self.z * o.x - self.x * o.z,
            self.x * o.y - self.y * o.x,
        )
    }
    #[inline]
    pub fn len(self) -> f32 {
        self.dot(self).sqrt()
    }
    #[inline]
    pub fn normalize(self) -> Self {
        let l = self.len();
        if l > 1e-6 { self.scale(1.0 / l) } else { Self::new(0.0, 1.0, 0.0) }
    }
    #[inline]
    pub fn dist(self, o: Self) -> f32 {
        self.sub(o).len()
    }
}

/// Unpacks GTA 6's quantized 32-bit fixed-point world coordinates (`[u32; 4]`) to meters (`Vec3`).
#[inline]
pub fn unpack_world_pos(raw: [u32; 4]) -> Vec3 {
    const SCALE: f32 = 1.0 / 65536.0;
    Vec3::new(
        (raw[0] as i32) as f32 * SCALE,
        (raw[1] as i32) as f32 * SCALE,
        (raw[2] as i32) as f32 * SCALE,
    )
}

#[inline]
pub fn pack_world_pos(v: Vec3) -> [u32; 4] {
    const SCALE: f32 = 65536.0;
    [
        (v.x * SCALE).round() as i32 as u32,
        (v.y * SCALE).round() as i32 as u32,
        (v.z * SCALE).round() as i32 as u32,
        0,
    ]
}

pub fn local_player_ped() -> Option<usize> {
    let b = base();
    if b == 0 {
        return None;
    }
    let p = unsafe { rd::<usize>(b + RVA_PLAYER_PED)? };
    is_valid_ptr(p).then_some(p)
}

pub fn entity_world_pos(ent: usize) -> Option<Vec3> {
    let raw = unsafe { rd::<[u32; 4]>(ent + ENT_POS_OFF)? };
    Some(unpack_world_pos(raw))
}

pub fn entity_yaw(ent: usize) -> f32 {
    unsafe {
        let ry = rd::<f32>(ent + ENT_RIGHT_OFF + 4).unwrap_or(0.0);
        let fy = rd::<f32>(ent + ENT_FWD_OFF + 4).unwrap_or(1.0);
        ry.atan2(fy)
    }
}

/// Returns the orbit camera yaw angle (radians) that places `cam_pos = look_at + (sin(yaw), cos(yaw)) * dist`
/// directly in front of `ent` facing their face/front.
pub fn entity_front_yaw(ent: usize) -> f32 {
    unsafe {
        let fx = rd::<f32>(ent + ENT_FWD_OFF).unwrap_or(0.0);
        let fy = rd::<f32>(ent + ENT_FWD_OFF + 4).unwrap_or(1.0);
        fx.atan2(fy)
    }
}

pub fn entity_skeleton(ent: usize) -> Option<usize> {
    let b = base();
    if b == 0 || !is_valid_ptr(ent) {
        return None;
    }
    let f: unsafe extern "system" fn(usize) -> usize =
        unsafe { std::mem::transmute(b + RVA_GET_ENTITY_SKELETON) };
    let skel = unsafe { f(ent) };
    is_valid_ptr(skel).then_some(skel)
}

/// Calls `crSkeleton::GetBoneIndexFromTag(skel, tag, &mut out) -> bool` (`0x1400746E0`).
pub fn bone_index_from_tag(skel: usize, tag: u32) -> Option<i32> {
    let b = base();
    if b == 0 || !is_valid_ptr(skel) {
        return None;
    }
    let f: unsafe extern "system" fn(usize, u32, *mut i32) -> u8 =
        unsafe { std::mem::transmute(b + RVA_GET_BONE_IDX_FROM_TAG) };
    let mut idx = -1i32;
    let ok = unsafe { f(skel, tag, &mut idx) };
    (ok != 0 && idx >= 0).then_some(idx)
}

pub fn lookup_model(key: u64) -> Option<(u32, usize)> {
    let b = base();
    if b == 0 || key == 0 {
        return None;
    }
    unsafe {
        let buckets = u64::from(rd::<u32>(b + RVA_MAP_COUNT)?);
        if buckets == 0 {
            return None;
        }
        let bucket = b + RVA_MAP_BUCKETS + (key % buckets) as usize * BUCKET_STRIDE;
        let entries = (rd::<u32>(bucket + 4)? as usize).min(1 << 20);
        let keys = rd::<usize>(bucket + 8)?;
        let numbers = rd::<usize>(bucket + 0x18)?;
        let idx = (0..entries).find(|&i| rd::<u64>(keys + i * 8) == Some(key))?;
        let number = rd::<u32>(numbers + idx * 4)? & NO_MODEL;
        if number == NO_MODEL {
            return None;
        }
        let in_use = rd::<usize>(b + RVA_IN_USE)?;
        if (rd::<u8>(in_use + (number >> 3) as usize)? >> (number & 7)) & 1 == 0 {
            return None;
        }
        let records = rd::<usize>(b + RVA_RECORDS)?;
        let stride = rd::<u32>(b + RVA_STRIDE)? as usize;
        let record = rd::<usize>(records + number as usize * stride)?;
        is_valid_ptr(record).then_some((number, record))
    }
}

pub fn lookup_model_record(key: u64) -> Option<usize> {
    lookup_model(key).map(|(_, rec)| rec)
}

/// Resolves the model table index (`model_number`) for a live `CPed*` by matching its `CBaseModelInfo*`.
pub fn ped_model_number(ped: usize) -> Option<u32> {
    let b = base();
    if b == 0 || !is_valid_ptr(ped) {
        return None;
    }
    let want_rec = unsafe { rd::<usize>(ped + ENT_MODEL_INFO_OFF)? };
    if !is_valid_ptr(want_rec) {
        return None;
    }
    for key in [LUCIA_MODEL_KEY, MANDY_MODEL_KEY, VICKI_MODEL_KEY, JASON_MODEL_KEY] {
        if let Some((num, rec)) = lookup_model(key) {
            if rec == want_rec {
                return Some(num);
            }
        }
    }
    unsafe {
        let records = rd::<usize>(b + RVA_RECORDS)?;
        let stride = rd::<u32>(b + RVA_STRIDE)? as usize;
        let in_use = rd::<usize>(b + RVA_IN_USE)?;
        if stride == 0 || !is_valid_ptr(records) || !is_valid_ptr(in_use) {
            return None;
        }
        for num in 0..32_768u32 {
            if (rd::<u8>(in_use + (num >> 3) as usize)? >> (num & 7)) & 1 == 0 {
                continue;
            }
            if rd::<usize>(records + (num as usize) * stride) == Some(want_rec) {
                return Some(num);
            }
        }
    }
    None
}

/// Requests streaming of the character-matched `fr1` nude body/genital/nipple/areola packs onto
/// `target_ped`'s `model_idx` (and source pack models) via `RVA_LOAD_LOOK` on the main-thread
/// streaming-safe window (`0x140C4CE10`).
///
/// Never streams `packs.rpf@123e010` for Mandy so Mandy's `@3a60010` `h3` normal map stays intact.
pub fn preload_female_nude_packs(target_ped: usize, slot: CharacterSlot) {
    let b = base();
    if b == 0 || matches!(slot, CharacterSlot::Jason) {
        return;
    }
    unsafe {
        if std::slice::from_raw_parts((b + RVA_DEFAULT_LOOK) as *const u8, ENTRY_DEFAULT_LOOK.len())
            != ENTRY_DEFAULT_LOOK
            || std::slice::from_raw_parts((b + RVA_LOAD_LOOK) as *const u8, ENTRY_LOAD_LOOK.len())
                != ENTRY_LOAD_LOOK
        {
            tracing::warn!("vi_body [naked]: DefaultLook/LoadLook prologue mismatch; skipping pack preload");
            return;
        }
    }
    let Some(target_num) = ped_model_number(target_ped)
        .or_else(|| lookup_model(LUCIA_MODEL_KEY).map(|(n, _)| n))
    else {
        tracing::warn!("vi_body [naked]: could not resolve model number for nude pack preload");
        return;
    };

    unsafe {
        let default_look: extern "win64" fn(*mut u8, u32, u32) =
            std::mem::transmute(b + RVA_DEFAULT_LOOK);
        let load_look: extern "win64" fn(*mut u8, u32, *const u8, u8) =
            std::mem::transmute(b + RVA_LOAD_LOOK);

        let stream_pack = |label: &str, key: u64, max_looks: usize, also_onto_src: bool| {
            let Some((pack_num, pack_rec)) = lookup_model(key) else { return };
            let filed = rd::<u32>(pack_rec + RECORD_WARDROBE_OFF).unwrap_or(0);
            let mut count = 0usize;
            let mut first = 0u32;
            while count < max_looks {
                let mut l = [0u8; 16];
                default_look(l.as_mut_ptr(), pack_num, count as u32);
                let id = u32::from_le_bytes([l[0], l[1], l[2], l[3]]);
                let under = u32::from_le_bytes([l[4], l[5], l[6], l[7]]);
                if (filed != 0 && under != filed) || (count > 0 && id == first) {
                    break;
                }
                if count == 0 {
                    first = id;
                }
                let kept: &'static mut [u8; 16] = Box::leak(Box::new(l));
                let out_t: &'static mut [u8; 0x40] = Box::leak(Box::new([0u8; 0x40]));
                load_look(out_t.as_mut_ptr(), target_num, kept.as_ptr(), 1);
                if also_onto_src && pack_num != target_num {
                    let out_p: &'static mut [u8; 0x40] = Box::leak(Box::new([0u8; 0x40]));
                    load_look(out_p.as_mut_ptr(), pack_num, kept.as_ptr(), 1);
                }
                count += 1;
            }
            tracing::info!(
                "vi_body [naked]: requested {label} ({count} looks) stream onto pack={pack_num} & target={target_num}"
            );
        };

        // 1) Lucia's looks on BOTH `lucia_num` and `target_num`: streams shared
        //    `bodygenitalsgen_fr1_008` mesh + normal map (`h3=0x5091e86de6196bc3`) + pubic hair `0x1058_a252`.
        if let Some((lucia_num, _)) = lookup_model(LUCIA_MODEL_KEY) {
            for idx in 0..4u32 {
                let mut look = [0u8; 16];
                default_look(look.as_mut_ptr(), lucia_num, idx);
                let kept: &'static mut [u8; 16] = Box::leak(Box::new(look));
                let out_l: &'static mut [u8; 0x40] = Box::leak(Box::new([0u8; 0x40]));
                load_look(out_l.as_mut_ptr(), lucia_num, kept.as_ptr(), 1);
                if target_num != lucia_num {
                    let out_t: &'static mut [u8; 0x40] = Box::leak(Box::new([0u8; 0x40]));
                    load_look(out_t.as_mut_ptr(), target_num, kept.as_ptr(), 1);
                }
            }
            tracing::info!(
                "vi_body [naked]: requested Lucia fr1 nude pieces stream onto lucia={lucia_num} & target={target_num}"
            );
        }

        match slot {
            CharacterSlot::Mandy => {
                // Mandy-tone nude pack (`packs.rpf@3a60010`: `0x768f_20fb` nipples + `0x1ee1_efb2` Base genitals).
                stream_pack("Mandy-tone nude pack (packs.rpf@3a60010)", MANDY_TONE_MODEL_KEY, 64, true);
            }
            CharacterSlot::Vicky => {
                // Vicki's chest/areola/stage pack (`packs.rpf@3c74010`) + bespoke tanned genitals (`packs.rpf@42a1010`).
                stream_pack("Vicki chest pack (packs.rpf@3c74010)", VICKI_MODEL_KEY, 128, true);
                stream_pack("Vicki-tan genitals (packs.rpf@42a1010)", VICKI_GENITALS_MODEL_KEY, 16, true);
            }
            CharacterSlot::Lucia | CharacterSlot::Jason => {}
        }
    }
}

/// Inspects a live ped's worn variation pieces (`CPedVariation` slot `+7`, `+0x160` count, `+0x168` pages)
/// to distinguish Lucia-as-Lucia from Lucia-swapped-to-Mandy or Lucia-swapped-to-Vicky.
pub fn ped_worn_contains_any(ped: usize, targets: &[u32]) -> bool {
    let b = base();
    if b == 0 || !is_valid_ptr(ped) {
        return false;
    }
    unsafe {
        let Some(handle) = rd::<u32>(ped + ENT_HANDLE_OFF) else { return false };
        if (handle & 0x3E_0000) != 0x6_0000 {
            return false;
        }
        let (Some(mul), Some(table), Some(pool)) = (
            rd::<u32>(b + RVA_COMP_MUL),
            rd::<usize>(b + RVA_COMP_TABLE),
            rd::<usize>(b + RVA_COMP_POOL),
        ) else {
            return false;
        };
        let idx = ((handle & 0x1_FFFF).wrapping_mul(mul)).wrapping_add(7) as usize;
        let Some(entry) = rd::<u16>(table + idx * 2).filter(|&e| e != 0xFFFF) else {
            return false;
        };
        let (Some(stride), Some(first)) = (rd::<u64>(pool + 0x78), rd::<u64>(pool + 0x70)) else {
            return false;
        };
        let v = (entry as u64).wrapping_mul(stride).wrapping_add(first) as usize;
        if !is_valid_ptr(v) {
            return false;
        }
        let count = rd::<u32>(v + 0x160).unwrap_or(0).min(400) as usize;
        for i in 0..count {
            let Some(page) = rd::<usize>(v + 0x168 + (i / 3) * 8) else { break };
            let Some(item) = rd::<usize>(page + (i % 3) * 0x28 + 8) else { continue };
            if let Some(piece_id) = rd::<u32>(item) {
                if targets.contains(&piece_id) {
                    return true;
                }
            }
        }
        false
    }
}

/// Identifies whether a live `CPed*` is Mandy, Vicky, Lucia, or Jason — supporting BOTH
/// genuine world/VISF/cutscene NPC models (`cs_mandy`, `cs_vicki`) AND Lucia-model character swaps!
pub fn identify_ped(ped: usize) -> Option<CharacterSlot> {
    if !is_valid_ptr(ped) {
        return None;
    }
    let model_rec = unsafe { rd::<usize>(ped + ENT_MODEL_INFO_OFF)? };
    if !is_valid_ptr(model_rec) {
        return None;
    }
    if lookup_model_record(JASON_MODEL_KEY) == Some(model_rec) {
        return Some(CharacterSlot::Jason);
    }
    if lookup_model_record(MANDY_MODEL_KEY) == Some(model_rec) {
        return Some(CharacterSlot::Mandy);
    }
    if lookup_model_record(VICKI_MODEL_KEY) == Some(model_rec) {
        return Some(CharacterSlot::Vicky);
    }
    if lookup_model_record(LUCIA_MODEL_KEY) == Some(model_rec) {
        if ped_worn_contains_any(ped, &[MANDY_BODYUPPERS, MANDY_BODYLOWERS, MANDY_NIPPLES]) {
            return Some(CharacterSlot::Mandy);
        }
        if ped_worn_contains_any(ped, &[VICKI_BODYUPPERS, VICKI_BODYLOWERS, VICKI_NIPPLES, VICKI_AREOLAS]) {
            return Some(CharacterSlot::Vicky);
        }
        return Some(CharacterSlot::Lucia);
    }
    None
}

/// Walks the verified GTA 6 ped pool (`0x14ABB6918`) and calls `f(ped, pos, slot)` for every live
/// Mandy, Vicky, Lucia, or Jason ped (including the player).
pub fn for_each_tracked_ped<F: FnMut(usize, Vec3, CharacterSlot)>(mut f: F) {
    let b = base();
    if b == 0 {
        return;
    }
    unsafe {
        let Some(pool) = rd::<usize>(b + RVA_PED_POOL) else { return };
        if !is_valid_ptr(pool) {
            return;
        }
        let (Some(items), Some(stride), Some(count), Some(gen_ptr), Some(mask)) = (
            rd::<usize>(pool),
            rd::<u32>(pool + 8),
            rd::<u32>(pool + 0x0C),
            rd::<usize>(pool + 0x28),
            rd::<u32>(pool + 0x30),
        ) else {
            return;
        };
        if !is_valid_ptr(items) || !is_valid_ptr(gen_ptr) || stride == 0 || count > 2048 {
            return;
        }
        for i in 0..(count as usize) {
            let Some(g) = rd::<u32>(gen_ptr + i * 4) else { break };
            if (mask & !g) != 0 {
                continue;
            }
            let ped = items + i * (stride as usize);
            if !is_valid_ptr(ped) || rd::<u8>(ped + ENT_KIND_OFF) != Some(3) {
                continue;
            }
            if let Some(slot) = identify_ped(ped) {
                if let Some(pos) = entity_world_pos(ped) {
                    f(ped, pos, slot);
                }
            }
        }
    }
}

/// Posts a native GTA 6 Type 1 on-screen feed toast (`0x14225C6F0`, exact VISF-verified ABI).
/// MUST be called from a game script thread (`hook_scr_update_all`).
pub unsafe fn post_feed_toast(title: &str, body: &str, duration_secs: f32) -> bool {
    let b = base();
    if b == 0 {
        return false;
    }
    let Some(guard) = (unsafe { rd::<i32>(b + RVA_FEED_GUARD) }) else {
        return false;
    };
    // MSVC thread-safe static guard: 0 = uninit, -1 = initializing, any other value = built.
    if ((guard.wrapping_add(1)) & !1) == 0 {
        return false;
    }
    let Some(feed_obj) = (unsafe { rd::<usize>(b + RVA_FEED_OBJ_PTR) }) else {
        return false;
    };
    if !is_valid_ptr(feed_obj) {
        return false;
    }
    let Ok(c_title) = std::ffi::CString::new(title.replace('\0', "")) else {
        return false;
    };
    let Ok(c_body) = std::ffi::CString::new(body.replace('\0', "")) else {
        return false;
    };

    #[repr(C, align(16))]
    struct FeedMsgType1 {
        raw: [u8; 0x70],
    }
    let mut msg = FeedMsgType1 { raw: [0u8; 0x70] };
    unsafe {
        let p = msg.raw.as_mut_ptr();
        std::ptr::write_unaligned(p.add(0x48) as *mut u32, 1u32);
        std::ptr::write_unaligned(p.add(0x4C) as *mut f32, duration_secs.clamp(1.5, 15.0));
        std::ptr::write_unaligned(p.add(0x60) as *mut *const i8, c_title.as_ptr());
        std::ptr::write_unaligned(p.add(0x68) as *mut *const i8, c_body.as_ptr());

        let post: unsafe extern "system" fn(usize, *const FeedMsgType1) =
            std::mem::transmute(b + RVA_FEED_POST_TYPE1);
        post(feed_obj, &msg);
    }
    true
}
