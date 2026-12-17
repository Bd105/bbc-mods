//! Native the Xbox title ped worn-piece inspection and atomic clothing composer (`1.0.2.1`).

#![allow(dead_code)]

use std::collections::BTreeMap;

use crate::rva::{
    ENT_HANDLE_OFF, ENT_KIND_OFF, ENT_POS_OFF, JASON_MODEL_KEY, LUCIA_MODEL_KEY, MANDY_MODEL_KEY,
    ProtagSlot, RVA_CB_NOOP, RVA_CB1_COPY, RVA_CB1_INVOKE, RVA_CB2_COPY, RVA_CB2_INVOKE,
    RVA_COMP_MUL, RVA_COMP_POOL, RVA_COMP_TABLE, RVA_GET_PED_COMP, RVA_GET_PED_FLAGS,
    RVA_GET_REQ_INFO, RVA_ITEM_DEF, RVA_PED_POOL, RVA_REQ_ADD, RVA_REQ_ALLOC, RVA_REQ_ATTACH,
    RVA_REQ_INIT, RVA_REQ_REMOVE, RVA_REQ_SUBMIT, VICKI_MODEL_KEY, base, is_valid_ptr, joaat_lower,
    ped_model_key, rd,
};

pub const BASE_VARIANT: u32 = 0x44E2_1C90; // joaat("base")

// Verified grooming / salon slots (never includes Heads, EYES, bodyuppers, bodylowers, SKINTONE, nipples, genitals, or clothes).
pub const SLOT_HAIR: u32 = 0x864B_03AE; // joaat("hair")
pub const SLOT_HAIRCOLOR: u32 = 0x83BC_550A; // joaat("haircolor")
pub const SLOT_BEARD: u32 = 0x44D2_709F; // joaat("beard")
pub const SLOT_BEARDCOLOR: u32 = 0x435C_1AA9; // joaat("beardcolor")
pub const SLOT_MAKEUP_EYES: u32 = 0xD45C_C3CE; // joaat("makeupfacefull") — 66 the Xbox title salon Makeup OutfitDefs
pub const SLOT_MAKEUP_LIPS: u32 = 0xA9B1_6C2E; // Lip gloss / finish — 66 the Xbox title salon Makeup OutfitDefs
pub const SLOT_MAKEUP_LIP_LINER: u32 = 0xA755_7DF9; // Lip liner / base (ov=0xdca820f7)
pub const SLOT_MAKEUP: u32 = 0x53A1_EC2C; // joaat("makeup")
pub const SLOT_MAKEUP_FACE: u32 = 0xDE33_F3D3; // joaat("makeupface")
pub const SLOT_MAKEUP_FULL: u32 = 0xAD3E_B62B; // joaat("makeupfull")
pub const SLOT_MAKEUP_BLUSH: u32 = 0x8397_3CBA; // joaat("makeupblush")
pub const SLOT_MAKEUP_EYELINER: u32 = 0x424F_80A0; // joaat("makeupeyeliner")
pub const SLOT_MAKEUP_EYESHADOW: u32 = 0x8CBF_FD53; // joaat("makeupeyeshadow")
pub const SLOT_MAKEUP_LIPSTICK: u32 = 0x9F7C_E58F; // joaat("makeuplipstick")
pub const SLOT_MAKEUP_BROWS: u32 = 0x0242_A48F; // joaat("makeupbrows")
pub const SLOT_BROWS: u32 = joaat_lower(b"brows");
pub const SLOT_BROWSCOLOR: u32 = 0xBC5D_1108; // joaat("browscolor")
pub const SLOT_MAKEUP_LASHES: u32 = 0x637B_C818; // joaat("makeuplashes")
pub const SLOT_LASHES: u32 = joaat_lower(b"lashes");
pub const SLOT_LASHESCOLOR: u32 = 0xBB5A_1E47; // joaat("lashescolor")
pub const SLOT_MAKEUP_LASHES_COLOR: u32 = 0xB451_C220; // joaat("makeuplashescolor")
pub const SLOT_FINGERNAILS: u32 = joaat_lower(b"fingernails");
pub const SLOT_TOENAILS: u32 = joaat_lower(b"toenails");

pub const GROOMING_SLOTS: &[u32] = &[
    SLOT_HAIR,
    SLOT_HAIRCOLOR,
    SLOT_BEARD,
    SLOT_BEARDCOLOR,
    SLOT_MAKEUP_EYES,
    SLOT_MAKEUP_LIPS,
    SLOT_MAKEUP_LIP_LINER,
    SLOT_MAKEUP,
    SLOT_MAKEUP_FACE,
    SLOT_MAKEUP_FULL,
    SLOT_MAKEUP_BLUSH,
    SLOT_MAKEUP_EYELINER,
    SLOT_MAKEUP_EYESHADOW,
    SLOT_MAKEUP_LIPSTICK,
    SLOT_MAKEUP_BROWS,
    SLOT_BROWS,
    SLOT_BROWSCOLOR,
    SLOT_MAKEUP_LASHES,
    SLOT_LASHES,
    SLOT_LASHESCOLOR,
    SLOT_MAKEUP_LASHES_COLOR,
    SLOT_FINGERNAILS,
    SLOT_TOENAILS,
];

pub const MAKEUP_SLOTS: &[u32] = &[
    SLOT_MAKEUP_EYES,
    SLOT_MAKEUP_LIPS,
    SLOT_MAKEUP_LIP_LINER,
    SLOT_MAKEUP,
    SLOT_MAKEUP_FACE,
    SLOT_MAKEUP_FULL,
    SLOT_MAKEUP_BLUSH,
    SLOT_MAKEUP_EYELINER,
    SLOT_MAKEUP_EYESHADOW,
    SLOT_MAKEUP_LIPSTICK,
    SLOT_MAKEUP_BROWS,
    SLOT_MAKEUP_LASHES,
    SLOT_MAKEUP_LASHES_COLOR,
];

pub const NAIL_SLOTS: &[u32] = &[SLOT_FINGERNAILS, SLOT_TOENAILS];

/// Outer clothing slots (used only to detect whether the ped is clothed vs stripped mid-shower).
const CLOTHING_CHECK_SLOTS: &[u32] = &[
    0xB717_4333, // T-Shirts
    0x3F50_F104, // Tank Tops
    0x1B3E_549C, // Shirts
    0x70D4_BE6A, // Hoodies
    0xB82D_0DBA, // Jackets
    0xE067_789F, // Dress
    0xA292_6F9B, // Dresses
    0x8024_7D56, // Jumpsuits
    0xF2A8_5059, // Bodysuits
    0x1D4C_528A, // Pants
    0x9173_11A8, // Shorts
    0xA0E3_AB7F, // Skirts
    0x1FA3_2872, // Swimsuit
    0xA997_270C, // Bras
    0x768B_C00A, // Undies
    0xD7C6_BADD, // Shoes
    0x777E_C6EF, // Boots
];

#[inline]
pub fn is_grooming_slot(slot: u32) -> bool {
    GROOMING_SLOTS.contains(&slot)
}

#[inline]
pub fn is_makeup_slot(slot: u32) -> bool {
    MAKEUP_SLOTS.contains(&slot)
}

#[inline]
pub fn is_nail_slot(slot: u32) -> bool {
    NAIL_SLOTS.contains(&slot)
}

pub fn slot_label(slot: u32) -> &'static str {
    match slot {
        SLOT_HAIR => "Hair",
        SLOT_HAIRCOLOR => "HairColor",
        SLOT_BEARD => "Beard",
        SLOT_BEARDCOLOR => "BeardColor",
        SLOT_MAKEUP_EYES | SLOT_MAKEUP | SLOT_MAKEUP_FACE | SLOT_MAKEUP_FULL => "MakeupFace",
        SLOT_MAKEUP_LIPS => "LipGloss",
        SLOT_MAKEUP_LIP_LINER => "LipLiner",
        SLOT_MAKEUP_BLUSH => "MakeupBlush",
        SLOT_MAKEUP_EYELINER => "MakeupEyeliner",
        SLOT_MAKEUP_EYESHADOW => "MakeupEyeshadow",
        SLOT_MAKEUP_LIPSTICK => "Lips",
        SLOT_MAKEUP_BROWS | SLOT_BROWS => "Brows",
        SLOT_BROWSCOLOR => "BrowsColor",
        SLOT_MAKEUP_LASHES | SLOT_LASHES => "Lashes",
        SLOT_LASHESCOLOR | SLOT_MAKEUP_LASHES_COLOR => "LashesColor",
        SLOT_FINGERNAILS => "Fingernails",
        SLOT_TOENAILS => "Toenails",
        _ => "Other",
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WornPiece {
    pub item: u32,
    pub variant: u32,
    pub slot: u32,
}

#[derive(Clone, Copy, Debug)]
pub struct Step {
    pub item: u32,
    pub variant: u32,
    pub add: bool,
}

/// Verified 3D body-hair slots edited by `vi_body` (excluded from clothing-change diff so
/// adjusting pubic/armpit hair in Body Studio never looks like a clothing change).
const BODY_HAIR_SLOTS: &[u32] = &[
    0x8C8F_5410, // genitalhair
    0xA228_CC57, // bodyhair
    0x13CF_4B00, // armpithair
];

/// Full 42-slot wearable clothing/underwear/footwear/headwear/accessory set (`wardrobe.rs`).
const ALL_CLOTHING_SLOTS: &[u32] = &[
    0xB717_4333, 0x3F50_F104, 0x1B3E_549C, 0x70D4_BE6A, 0xB82D_0DBA,
    0xAC64_1C9A, 0x690F_FEE0, 0x96B7_9275, 0xE067_789F, 0xAC82_AD6B,
    0xA292_6F9B, 0x8024_7D56, 0xA90A_E93C, 0xBCFE_AD6C, 0xF2A8_5059,
    0xE06D_30CE, 0x485E_E834, 0x1F46_FAEE, 0x1B2A_E76C, 0x1D4C_528A,
    0x9173_11A8, 0xA0E3_AB7F, 0xD7C6_BADD, 0x777E_C6EF, 0x7B42_0F92,
    0xA997_270C, 0x3459_6CE1, 0xB26E_035D, 0x1FA3_2872, 0x768B_C00A,
    0x4E34_7DC1, 0x284F_1925, 0xE42F_A6F7, 0x7FE8_4E9E, 0xD49A_5421,
    0xB8F8_D0AE, 0x7939_AA29, 0xB448_9362, 0x9925_C067, 0x2A22_B906,
    0xA6D1_34C6, 0xEABE_0032,
];

pub fn count_clothing_pieces(worn_list: &[WornPiece]) -> usize {
    worn_list
        .iter()
        .filter(|w| CLOTHING_CHECK_SLOTS.contains(&w.slot))
        .count()
}

/// Extracts all worn clothing/accessory pieces (`slot -> (item, variant)`) so swapping one
/// garment for another (even with identical piece count!) is detected reliably.
pub fn extract_clothing_map(worn_list: &[WornPiece]) -> BTreeMap<u32, (u32, u32)> {
    let mut map = BTreeMap::new();
    for w in worn_list {
        if ALL_CLOTHING_SLOTS.contains(&w.slot) && !BODY_HAIR_SLOTS.contains(&w.slot) {
            map.insert(w.slot, (w.item, w.variant));
        }
    }
    map
}

fn unpack_world_pos(ped: usize) -> Option<[f32; 3]> {
    let raw = rd::<[u32; 4]>(ped + ENT_POS_OFF)?;
    let lx = f32::from_bits(raw[0]);
    let ly = f32::from_bits(raw[1]);
    let z = f32::from_bits(raw[2]);
    let sx = (raw[3] & 0xFFFF) as i16 as f32;
    let sy = (raw[3] >> 16) as i16 as f32;
    Some([lx + sx * 32.0, ly + sy * 32.0, z])
}

/// Returns `[player_ped]` plus any nearby same-protagonist Wardrobe preview clone ped (<= 25m)
/// so grooming restores inside Safehouse Wardrobe update both the real player ped AND preview ped.
pub fn target_peds_for_protag(player_ped: usize, protag: ProtagSlot) -> Vec<usize> {
    let mut out = vec![player_ped];
    let b = base();
    if b == 0 {
        return out;
    }
    let Some(pool) = rd::<usize>(b + RVA_PED_POOL) else {
        return out;
    };
    let (Some(items), Some(stride), Some(count), Some(gen_ptr), Some(mask)) = (
        rd::<usize>(pool),
        rd::<u32>(pool + 8),
        rd::<u32>(pool + 0x0C),
        rd::<usize>(pool + 0x28),
        rd::<u32>(pool + 0x30),
    ) else {
        return out;
    };
    if !is_valid_ptr(items) || !is_valid_ptr(gen_ptr) || stride == 0 {
        return out;
    }
    let p0 = unpack_world_pos(player_ped);
    let n = (count as usize).min(2048);
    for idx in 0..n {
        let Some(g) = rd::<u32>(gen_ptr + idx * 4) else { continue };
        if (mask & !g) != 0 {
            continue;
        }
        let ped = items + idx * (stride as usize);
        if ped == player_ped || rd::<u8>(ped + ENT_KIND_OFF) != Some(3) {
            continue;
        }
        let Some(k) = ped_model_key(ped) else { continue };
        let same_rig = match protag {
            ProtagSlot::Jason => k == JASON_MODEL_KEY,
            ProtagSlot::Lucia | ProtagSlot::Mandy | ProtagSlot::Vicky => {
                matches!(k, LUCIA_MODEL_KEY | MANDY_MODEL_KEY | VICKI_MODEL_KEY)
            }
        };
        if !same_rig {
            continue;
        }
        let near = match (p0, unpack_world_pos(ped)) {
            (Some(a), Some(b)) => {
                let dx = a[0] - b[0];
                let dy = a[1] - b[1];
                let dz = a[2] - b[2];
                (dx * dx + dy * dy + dz * dz) <= 25.0 * 25.0
            }
            _ => true,
        };
        if near {
            out.push(ped);
        }
    }
    out
}

pub fn item_def_ptr(item: u32) -> Option<usize> {
    if item == 0 {
        return None;
    }
    let b = base();
    if b == 0 {
        return None;
    }
    let f: extern "win64" fn(u8, u32) -> usize = unsafe { std::mem::transmute(b + RVA_ITEM_DEF) };
    let def = f(0, item);
    if is_valid_ptr(def) { Some(def) } else { None }
}

pub fn item_def_exists(item: u32) -> bool {
    item_def_ptr(item).is_some()
}

pub fn item_def_slot(item: u32) -> Option<u32> {
    let def = item_def_ptr(item)?;
    rd::<u32>(def + 0x18)
}

/// Reads every currently worn piece from a ped's `CPedVariation` component (`+0x160` count, `+0x168` pages).
pub fn worn(ped: usize) -> Vec<WornPiece> {
    let b = base();
    let mut out = Vec::new();
    if b == 0 || !is_valid_ptr(ped) {
        return out;
    }
    let Some(handle) = rd::<u32>(ped + ENT_HANDLE_OFF) else {
        return out;
    };
    if (handle & 0x3E_0000) != 0x6_0000 {
        return out;
    }
    let (Some(mul), Some(table), Some(pool)) = (
        rd::<u32>(b + RVA_COMP_MUL),
        rd::<usize>(b + RVA_COMP_TABLE),
        rd::<usize>(b + RVA_COMP_POOL),
    ) else {
        return out;
    };
    let idx = ((handle & 0x1_FFFF).wrapping_mul(mul)).wrapping_add(7) as usize;
    let Some(e) = rd::<u16>(table + idx * 2).filter(|&e| e != 0xFFFF) else {
        return out;
    };
    let (Some(stride), Some(first)) = (rd::<u64>(pool + 0x78), rd::<u64>(pool + 0x70)) else {
        return out;
    };
    let v = (e as u64).wrapping_mul(stride).wrapping_add(first) as usize;
    if !is_valid_ptr(v) {
        return out;
    }
    let count = rd::<u32>(v + 0x160).unwrap_or(0).min(400) as usize;
    for i in 0..count {
        let Some(page) = rd::<usize>(v + 0x168 + (i / 3) * 8) else {
            break;
        };
        let Some(item) = rd::<usize>(page + (i % 3) * 0x28 + 8) else {
            continue;
        };
        if let Some(w) = rd::<[u32; 4]>(item) {
            out.push(WornPiece {
                item: w[0],
                variant: w[1],
                slot: w[3],
            });
        }
    }
    out
}

/// Applies removals and additions in ONE atomic game clothing request (verified 1.0.2.1 sequence).
/// Must be called on a script thread while holding `RVA_NATIVES_LOCK`.
pub fn put_pieces_atomic(ped: usize, steps: &[Step]) -> Result<(), u8> {
    if steps.is_empty() {
        return Ok(());
    }
    let b = base();
    if b == 0 || !is_valid_ptr(ped) {
        return Err(1);
    }
    let Some(ped_handle) = rd::<u32>(ped + ENT_HANDLE_OFF) else {
        return Err(1);
    };
    unsafe {
        let get_comp: extern "win64" fn(u32) -> usize = std::mem::transmute(b + RVA_GET_PED_COMP);
        let comp = get_comp(ped_handle);
        if comp < 0x1_0000 {
            return Err(2);
        }
        let get_flags: extern "win64" fn(u32) -> usize = std::mem::transmute(b + RVA_GET_PED_FLAGS);
        let fl = get_flags(ped_handle);
        if fl >= 0x1_0000 {
            let b94 = rd::<u8>(fl + 0x94).unwrap_or(0);
            let b120 = rd::<u8>(fl + 0x120).unwrap_or(0);
            if (b94 & 0x80) != 0 || (b120 & 0x80) != 0 {
                return Err(3);
            }
        }
        let get_info: extern "win64" fn(u32) -> usize = std::mem::transmute(b + RVA_GET_REQ_INFO);
        let info = get_info(ped_handle);
        if info < 0x1_0000 {
            return Err(5);
        }
        let req_flags = rd::<u8>(info + 0x2A).unwrap_or(0);

        let pool = rd::<usize>(b + RVA_PED_POOL).unwrap_or(0);
        if pool < 0x1_0000 {
            return Err(6);
        }
        let (Some(pool_base), Some(pool_stride), Some(pool_flags)) = (
            rd::<usize>(pool),
            rd::<u32>(pool + 0x08),
            rd::<usize>(pool + 0x28),
        ) else {
            return Err(6);
        };
        if pool_stride == 0 || ped < pool_base || pool_flags < 0x1_0000 {
            return Err(6);
        }
        let idx = (ped - pool_base) / (pool_stride as usize);
        let Some(slot_word) = rd::<u32>(pool_flags + idx * 4) else {
            return Err(6);
        };
        let guid = (slot_word & 0x07FE_0000) | ((idx as u32) & 0x1_FFFF);

        let req_alloc: extern "win64" fn(*mut u32, *mut [u8; 24], u8) =
            std::mem::transmute(b + RVA_REQ_ALLOC);
        let req_init: extern "win64" fn(u32) = std::mem::transmute(b + RVA_REQ_INIT);
        let req_attach: extern "win64" fn(usize, u32) = std::mem::transmute(b + RVA_REQ_ATTACH);
        let req_remove: extern "win64" fn(u32, u32) = std::mem::transmute(b + RVA_REQ_REMOVE);
        let req_add: extern "win64" fn(*const [u32; 2], u32, u32, u32) =
            std::mem::transmute(b + RVA_REQ_ADD);
        let req_submit: extern "win64" fn(u32, u8, *const [usize; 4], *const [usize; 4]) =
            std::mem::transmute(b + RVA_REQ_SUBMIT);

        let mut req_id = 0xFFFF_FFFFu32;
        let mut tmp = [0u8; 24];
        req_alloc(&mut req_id, &mut tmp, req_flags);
        if (req_id as u16) == 0xFFFF {
            return Err(7);
        }
        req_init(req_id);
        req_attach(ped, req_id);
        for s in steps.iter().filter(|s| !s.add) {
            req_remove(s.item, req_id);
        }
        for s in steps.iter().filter(|s| s.add) {
            let var = if s.variant == 0 { BASE_VARIANT } else { s.variant };
            let pair = [s.item, var];
            req_add(&pair, req_id, 0, 0);
        }

        let ctx1: [u32; 2] = [guid, req_id];
        let ctx2: u32 = req_id;
        let cb1: [usize; 4] = [
            ctx1.as_ptr() as usize,
            b + RVA_CB1_INVOKE,
            b + RVA_CB1_COPY,
            b + RVA_CB_NOOP,
        ];
        let cb2: [usize; 4] = [
            (&ctx2 as *const u32) as usize,
            b + RVA_CB2_INVOKE,
            b + RVA_CB2_COPY,
            b + RVA_CB_NOOP,
        ];
        req_submit(req_id, 1, &cb1, &cb2);
        Ok(())
    }
}
