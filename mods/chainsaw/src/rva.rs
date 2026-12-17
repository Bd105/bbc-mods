//! Disassembly-verified the Xbox title (`game_scarlett_master.exe` 1.0.2.1) RVAs and safe engine wrappers
//! for the Native Chainsaw Weapon plugin DLL (`chainsaw.dll`).

#![allow(dead_code)]

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use crate::math::{Vec3, pack_world_pos, unpack_world_pos};
use crate::sdk::{is_valid_ptr, safe_read_bytes};

pub static BASE: AtomicUsize = AtomicUsize::new(0);
static PROLOGUES_OK: AtomicBool = AtomicBool::new(false);

// ============================================================================
// Chainsaw Prop & Weapon Constants (Verified from RPF9 / game_scarlett_master.exe)
// ============================================================================

/// Real the Xbox title chainsaw prop: `levels.rpf/ed4f9b6204cf1190.rpf/cbdefcae0147919b.zft` (`prop_am_chainsaw_01a`).
pub const CHAINSAW_PROP_MM64: u64 = 0xCBDE_FCAE_0147_919B;
pub const CHAINSAW_PROP_JOAAT: u32 = 0x3344_7BDE;

/// Backing native Weapon Wheel standalone melee weapons (verified in `packs.rpf/weapon_metadata.rpf`):
/// - Sledgehammer (`WEAPON_MELEE_SLEDGEHAMMER` `0xE5A9_3A13`, spec `WEAPONSPEC_MELEE_SLEDGEHAMMER_01A` = `0x027D_F103`)
/// - Machete (`WEAPON_MELEE_MACHETE` `0x2895_0C71`, spec `WEAPONSPEC_MELEE_MACHETE_DEFAULT` = `0xED6E_6008`)
/// - Cleaver (`WEAPON_MELEE_MACHETE` `0x2895_0C71`, spec `WEAPONSPEC_MELEE_CLEAVER_01A` = `0xD5B2_8DE0`)
/// - Crowbar (`WEAPON_MELEE_CROWBAR` `0x0365_E128`, spec `WEAPONSPEC_MELEE_CROWBAR_01A` = `0xD39B_ACD9`)
pub const WEAPON_MELEE_MACHETE: u32 = 0x2895_0C71;
pub const WEAPONSPEC_MELEE_MACHETE_DEFAULT: u32 = 0xED6E_6008;
pub const WEAPONSPEC_MELEE_CLEAVER_01A: u32 = 0xD5B2_8DE0;
pub const WEAPON_MELEE_SLEDGEHAMMER: u32 = 0xE5A9_3A13;
pub const WEAPONSPEC_MELEE_SLEDGEHAMMER_01A: u32 = 0x027D_F103;
pub const WEAPON_SLEDGEHAMMER_LABEL: u32 = 0x027D_F103;
pub const WEAPON_MELEE_CROWBAR: u32 = 0x0365_E128;
pub const WEAPONSPEC_MELEE_CROWBAR_01A: u32 = 0xD39B_ACD9;
pub const WEAPON_UNARMED: u32 = 0xA271_9263;
/// `joaat("WEAPONSPEC_UNARMED_DEFAULT") = 0x5595_784F` — live `CWeaponInventoryComponent` Fists spec.
pub const WEAPONSPEC_UNARMED_DEFAULT: u32 = 0x5595_784F;

/// Verified `CWeaponInfo + 0x370` (`WheelTags`) JOAAT hashes (`DoesWeaponItemMatchWheelTags` `0x01A1_B4E0`).
pub const WHEEL_TAG_MELEE: u32 = 0x3B8F_078A;
pub const WHEEL_TAG_KNIFE: u32 = 0xB6A0_8329;
pub const WHEEL_TAG_LONGARM: u32 = 0x92D6_2A42;
/// High-gore / dismemberment-capable weapon hashes verified from `common.rpf/1a9a85e971ae50c0.xml`
/// (both positive `i32` so `APPLY_DAMAGE_TO_PED`'s `cmovnsl` accepts them natively!).
pub const WEAPON_SHOTGUN_DOUBLE: u32 = 0x7771_0C3E;
pub const WEAPON_SHOTGUN_PUMPACTION: u32 = 0x2469_0BAA;

/// Exact the Xbox title `ResolvePedBoundId` (`0x0016_A100`) head bone tag verified inside `EXPLODE_PED_HEAD` (`0x144BE8618`).
pub const GORE_BONE_HEAD: u32 = 0x8133_DE19;

/// Verified the Xbox title lowercase JOAAT `InputType` hashes (`.rdata 0x619010C`).
pub const INPUT_ATTACK: u32 = 0x07CE_1E61; // RT / LMB
pub const INPUT_ATTACK2: u32 = 0x0283_C582; // Secondary attack / throw
pub const INPUT_AIM: u32 = 0xF84F_A74F; // LT / RMB
pub const INPUT_ACCURATE_AIM: u32 = 0x406A_DFAE;
pub const INPUT_THROW: u32 = 0xA2CA_DE62;
pub const INPUT_THROW_GRENADE: u32 = 0x0AF9_9998;
pub const INPUT_MELEE_ATTACK: u32 = 0xB2F3_77E8; // Primary melee attack (B / F / close RT!)
pub const INPUT_MELEE_ATTACK_LIGHT: u32 = 0x215B_D5F2;
pub const INPUT_MELEE_ATTACK_HEAVY: u32 = 0x72C2_88E6;
pub const INPUT_MELEE_BLOCK: u32 = 0xB5EE_EFB7;
pub const INPUT_MELEE_GRAPPLE: u32 = 0x2277_FAE9;
pub const INPUT_MELEE_GRAPPLE_ATTACK: u32 = 0xADEA_F48C;
pub const INPUT_MELEE_COUNTER: u32 = 0xEF3A_81B7;
pub const INPUT_WEAPON_SPECIAL: u32 = 0x7339_01F3;
pub const INPUT_WEAPON_SPECIAL_TWO: u32 = 0x50BA_1A77;

/// Verified `CInventory` grant & weapon-wheel equip reason hashes.
const INV_GRANT_REASON_DEFAULT: u32 = 0xBC94_03C8;
const INV_EQUIP_WEAPON_REASON: u32 = 0x7F13_EB4A;

// ============================================================================
// Core Tick, Skeleton, & Entity RVAs (1.0.2.1)
// ============================================================================

pub const RVA_CR_SKELETON_UPDATE: usize = 0x04DA_4DB0;
pub const ENTRY_CR_SKELETON_UPDATE: &[u8] = &[0x56, 0x57, 0x48, 0x83, 0xEC, 0x28];

pub const RVA_CR_SKELETON_POSE_UPDATE: usize = 0x04DA_5740;
pub const ENTRY_CR_SKELETON_POSE_UPDATE: &[u8] =
    &[0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53];

/// `crSkeleton::ComputeUnremappedBoneObjectTransform(crSkeleton*, Transform48* out, i32 bone_idx)` (`0x144DA5AE0`).
/// Needed to rebuild `part1+` clothing/attachment bones whose parents have `parent_slot == -1` cleanly!
pub const RVA_COMPUTE_BONE_OBJ: usize = 0x04DA_5AE0;
pub const ENTRY_COMPUTE_BONE_OBJ: &[u8] = &[0x56, 0x57, 0x48, 0x81, 0xEC, 0xA8, 0x00, 0x00, 0x00];

/// `CAnimDirectorComponentSecMo::SyncNodeFlags(ctx, node)` (`0x142BA5D80`, 17-byte RIP-free prologue).
/// Switches `crmtNodeCloth` on the player's shirt/sleeves into pure skeleton-skinned mode while the
/// Chainsaw IK pose is active so sleeves track the IK'd arms instead of hanging in vanilla idle pose!
pub const RVA_SECMO_SYNC_NODE_FLAGS: usize = 0x02BA_5D80;
pub const ENTRY_SECMO_SYNC_NODE_FLAGS: &[u8] = &[
    0x56, 0x57, 0x53, 0x48, 0x83, 0xEC, 0x30, 0x48, 0x89, 0xCF, 0x48, 0x89, 0xD6, 0x48, 0x8B, 0x4A,
    0x40,
];

/// `CAnimDirectorComponentSecMo::InitNodeFlags(ctx, node)` (`0x142BA64C0`, 14-byte RIP-free prologue).
pub const RVA_SECMO_INIT_NODE_FLAGS: usize = 0x02BA_64C0;
pub const ENTRY_SECMO_INIT_NODE_FLAGS: &[u8] =
    &[0x56, 0x57, 0x55, 0x53, 0x48, 0x83, 0xEC, 0x28, 0x48, 0x8B, 0x19, 0x48, 0x89, 0xD6];

/// `sysCriticalSectionToken::Lock` (`0x140004B40`, stops strictly before `gs:[0x58]` TLS patch).
pub const RVA_CRIT_LOCK: usize = 0x0000_4B40;
pub const ENTRY_CRIT_LOCK: &[u8] =
    &[0x41, 0x57, 0x41, 0x56, 0x56, 0x57, 0x55, 0x53, 0x48, 0x83, 0xEC, 0x28];

pub const RVA_UNLOCK: usize = 0x04D9_DAB0;
pub const ENTRY_UNLOCK: &[u8] = &[0x48, 0x8B, 0x01, 0xFF, 0x49, 0x10];
pub const RVA_NATIVES_LOCK: usize = 0x0AAD_44E0;

pub const RVA_GET_CURRENT_SCRIPT_HANDLER: usize = 0x00A5_4D90;
pub const ENTRY_GET_CURRENT_SCRIPT_HANDLER: &[u8] =
    &[0x56, 0x48, 0x83, 0xEC, 0x30, 0x48, 0x8D, 0x74, 0x24, 0x2C];

pub const RVA_GET_ENTITY_SKELETON: usize = 0x04E2_58A0;
pub const ENTRY_GET_ENTITY_SKELETON: &[u8] =
    &[0x56, 0x48, 0x83, 0xEC, 0x20, 0x48, 0x89, 0xCE, 0xE8, 0x43, 0x00, 0x00];

pub const RVA_GET_BONE_IDX_FROM_TAG: usize = 0x0007_46E0;
pub const ENTRY_GET_BONE_IDX_FROM_TAG: &[u8] =
    &[0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53];

pub const RVA_GET_ENTITY_BONE_POS: usize = 0x00AA_A700;
pub const ENTRY_GET_ENTITY_BONE_POS: &[u8] =
    &[0x41, 0x56, 0x56, 0x57, 0x53, 0x48, 0x83, 0xEC, 0x58, 0x4C, 0x89, 0xC6];

pub const RVA_ENTITY_TO_REF16: usize = 0x002A_6520;
pub const ENTRY_ENTITY_TO_REF16: &[u8] = &[0x41, 0x56, 0x56, 0x57, 0x53, 0x48, 0x83, 0xEC, 0x38];

pub const RVA_SET_ENTITY_COLLISION: usize = 0x0208_33E0;
pub const ENTRY_SET_ENTITY_COLLISION: &[u8] = &[0x56, 0x57, 0x55, 0x53, 0x48, 0x83, 0xEC, 0x28];

pub const RVA_SET_ENTITY_VISIBLE: usize = 0x03C2_59A0;
pub const ENTRY_SET_ENTITY_VISIBLE: &[u8] =
    &[0x56, 0x53, 0x48, 0x83, 0xEC, 0x38, 0x48, 0x8B, 0x01, 0x48];

pub const RVA_SET_ENTITY_MATRIX_FAST: usize = 0x0011_D0A0;
pub const ENTRY_SET_ENTITY_MATRIX_FAST: &[u8] =
    &[0xC5, 0xFC, 0x10, 0x02, 0xC5, 0xFC, 0x10, 0x4A, 0x20, 0xC5];

// ============================================================================
// Model Streaming & Synchronous CObject Creation RVAs (1.0.2.1)
// ============================================================================

pub const RVA_LOOKUP_MODEL_BY_KEY: usize = 0x000B_F810;
pub const ENTRY_LOOKUP_MODEL_BY_KEY: &[u8] =
    &[0x56, 0x57, 0x55, 0x53, 0x48, 0x85, 0xC9, 0x74, 0x4B, 0x44];

pub const RVA_MODEL_REQ_REQUEST: usize = 0x016F_74F0;
pub const ENTRY_MODEL_REQ_REQUEST: &[u8] =
    &[0x56, 0x57, 0x53, 0x48, 0x83, 0xEC, 0x60, 0x48, 0x89, 0xD3];

pub const RVA_MODEL_REQ_HAS_LOADED: usize = 0x0207_8B00;
pub const ENTRY_MODEL_REQ_HAS_LOADED: &[u8] =
    &[0x0F, 0xB6, 0x41, 0x14, 0x83, 0xF8, 0x01, 0x75, 0x09, 0x48];

pub const RVA_STR_REQ_MODEL: usize = 0x007A_0F90;
pub const ENTRY_STR_REQ_MODEL: &[u8] =
    &[0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54, 0x56, 0x57];

pub const RVA_STR_REQ_HAS_LOADED: usize = 0x0530_80E0;
pub const ENTRY_STR_REQ_HAS_LOADED: &[u8] =
    &[0x0F, 0xB7, 0x01, 0xA9, 0xFF, 0x3F, 0x00, 0x00, 0x0F, 0x85];

pub const RVA_MODEL_HAS_LOADED: usize = 0x04F1_6110;
pub const ENTRY_MODEL_HAS_LOADED: &[u8] =
    &[0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54];

pub const RVA_STR_REQ_TAG: usize = 0x0AAE_B6EC;

pub const RVA_COBJ_DATA_INIT: usize = 0x0068_DE80;
pub const ENTRY_COBJ_DATA_INIT: &[u8] =
    &[0x56, 0x57, 0x53, 0x48, 0x83, 0xEC, 0x20, 0xC5, 0xFA, 0x10];

pub const RVA_COBJ_CREATE_SYNC: usize = 0x00BE_1DF0;
pub const ENTRY_COBJ_CREATE_SYNC: &[u8] =
    &[0x41, 0x57, 0x41, 0x56, 0x56, 0x57, 0x55, 0x53, 0x48, 0x81];

pub const RVA_COBJ_ADD_WORLD_SYNC: usize = 0x00BA_2920;
pub const ENTRY_COBJ_ADD_WORLD_SYNC: &[u8] =
    &[0x41, 0x56, 0x56, 0x57, 0x55, 0x53, 0x48, 0x83, 0xEC, 0x50];

pub const RVA_GAMEWORLD_ADD: usize = 0x0509_C0B0;
pub const ENTRY_GAMEWORLD_ADD: &[u8] =
    &[0x48, 0x83, 0xEC, 0x58, 0x31, 0xC0, 0x44, 0x88];

pub const RVA_QUEUE_DESTROY_OBJECT: usize = 0x009E_A7E0;
pub const ENTRY_QUEUE_DESTROY_OBJECT: &[u8] =
    &[0x56, 0x48, 0x83, 0xEC, 0x20, 0x48, 0x89, 0xCE, 0x8B, 0x89];

pub const RVA_COBJECT_VTABLE: usize = 0x0633_E180;

// ============================================================================
// Inventory & Weapon Management RVAs (1.0.2.1)
// ============================================================================

pub const RVA_GET_LOCAL_INVENTORY: usize = 0x00D0_C870;
pub const ENTRY_GET_LOCAL_INVENTORY: &[u8] =
    &[0x48, 0x8B, 0x05, 0xC1, 0xA5, 0xE4, 0x09, 0x48, 0x85, 0xC0];

pub const RVA_GET_PED_INVENTORY: usize = 0x004D_D470;
pub const ENTRY_GET_PED_INVENTORY: &[u8] =
    &[0x48, 0x83, 0xEC, 0x28, 0xE8, 0x17, 0x00, 0x00, 0x00, 0x48];

pub const RVA_ITEM_CATALOG_PTR: usize = 0x099A_9F98;
pub const RVA_ITEM_DEF_DB_PTR: usize = 0x0ABB_75A0;

pub const RVA_ITEM_DEF_MGR_FIND: usize = 0x00B1_ED80;
pub const ENTRY_ITEM_DEF_MGR_FIND: &[u8] =
    &[0x56, 0x57, 0x48, 0x83, 0xEC, 0x28, 0x89, 0xD6, 0x48, 0x89];

pub const RVA_ITEM_CATALOG_FIND: usize = 0x00B4_9020;
pub const ENTRY_ITEM_CATALOG_FIND: &[u8] =
    &[0x41, 0x56, 0x56, 0x57, 0x53, 0x48, 0x83, 0xEC, 0x28, 0x44];

pub const RVA_INV_GRANT_CATALOG_ITEM: usize = 0x02ED_5D60;
pub const ENTRY_INV_GRANT_CATALOG_ITEM: &[u8] =
    &[0x41, 0x56, 0x56, 0x57, 0x53, 0x48, 0x83, 0xEC, 0x28, 0x44];

pub const RVA_INV_ADD_ITEM_AUTO: usize = 0x02EC_47E0;
pub const ENTRY_INV_ADD_ITEM_AUTO: &[u8] =
    &[0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54, 0x56, 0x57];

pub const RVA_FIND_WEAPON_SPEC: usize = 0x011F_FE60;
pub const ENTRY_FIND_WEAPON_SPEC: &[u8] =
    &[0x48, 0x83, 0xEC, 0x28, 0xE8, 0x27, 0x19, 0xE8, 0xFE, 0x48];

pub const RVA_FIND_WEAPON_ITEM: usize = 0x01AE_EB20;
pub const ENTRY_FIND_WEAPON_ITEM: &[u8] =
    &[0x41, 0x56, 0x56, 0x57, 0x55, 0x53, 0x48, 0x81, 0xEC, 0xD0];

pub const RVA_EQUIP_WEAPON_IN_INV: usize = 0x0179_4CB0;
pub const ENTRY_EQUIP_WEAPON_IN_INV: &[u8] =
    &[0x41, 0x56, 0x56, 0x57, 0x55, 0x53, 0x48, 0x83, 0xEC, 0x50];

pub const RVA_INV_FILTER_BIT01: usize = 0x04FA_9440;
pub const ENTRY_INV_FILTER_BIT01: &[u8] =
    &[0x56, 0x57, 0x53, 0x48, 0x83, 0xEC, 0x20, 0x48, 0x89, 0xCF];

/// `CLocalizedText::Resolve` (`0x00C3_F3E0`): Scaleform / `fwui` / Weapon Wheel localized text resolver
/// (calls `0x00C3_F5D0 -> 0x0375_80D0` directly, bypassing `bbc_mods`'s `0x0375_D280` hook).
/// 17 bytes, 0 RIP-relative instructions.
pub const RVA_LOCALIZED_TEXT_RESOLVE: usize = 0x00C3_F3E0;
pub const ENTRY_LOCALIZED_TEXT_RESOLVE: &[u8] = &[
    0x41, 0x56, 0x56, 0x57, 0x55, 0x53, 0x48, 0x83, 0xEC, 0x50, 0x48, 0x89, 0xCE, 0x48, 0x8B, 0x49,
    0x10,
];

pub const RVA_INV_ADD_ITEM_DIRECT: usize = 0x02ED_1540;
pub const ENTRY_INV_ADD_ITEM_DIRECT: &[u8] =
    &[0xE9, 0x0B, 0x00, 0x00, 0x00, 0xCC, 0xCC, 0xCC, 0xCC, 0xCC];
pub const RVA_INV_ADD_ITEM_OP_VTABLE: usize = 0x0655_D0F0;
pub const RVA_INV_ADD_ITEM_OP_DTOR: usize = 0x02ED_1FC0;
pub const ENTRY_INV_ADD_ITEM_OP_DTOR: &[u8] =
    &[0x41, 0x56, 0x56, 0x57, 0x53, 0x48, 0x83, 0xEC, 0x28, 0x48];
pub const RVA_INV_GRANT_OP_VTABLE: usize = 0x0655_D180;

pub const RVA_SET_CURRENT_PED_WEAPON: usize = 0x04AA_2E50;
pub const ENTRY_SET_CURRENT_PED_WEAPON: &[u8] =
    &[0x41, 0x57, 0x41, 0x56, 0x56, 0x57, 0x55, 0x53, 0x48, 0x83];

pub const RVA_GET_CUR_WPN_ENT: usize = 0x0213_CE40;
pub const ENTRY_GET_CUR_WPN_ENT: &[u8] =
    &[0x56, 0x57, 0x48, 0x83, 0xEC, 0x28, 0x48, 0x85, 0xD2, 0x48];

pub const RVA_GET_CUR_PED_WPN: usize = 0x0213_CCD0;
pub const ENTRY_GET_CUR_PED_WPN: &[u8] =
    &[0x41, 0x57, 0x41, 0x56, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53];

pub const PED_WEAPON_MGR_OFF: usize = 0x10B8;
pub const WEAPON_MGR_SELECTED_HASH_OFF: usize = 0x368;

// ============================================================================
// Controls, Combat, Damage, Ragdoll, Rumble & Native PTFX RVAs (1.0.2.1)
// ============================================================================

pub const RVA_DISABLE_CONTROL_ACTION: usize = 0x04BE_D290;
pub const ENTRY_DISABLE_CONTROL_ACTION: &[u8] =
    &[0x41, 0x57, 0x41, 0x56, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53];

pub const RVA_DISABLE_RELATED_CONTROLS: usize = 0x04BE_D5A0;
pub const ENTRY_DISABLE_RELATED_CONTROLS: &[u8] =
    &[0x56, 0x57, 0x53, 0x48, 0x83, 0xEC, 0x30, 0x89, 0xD6];

pub const RVA_DISABLE_PLAYER_FIRING: usize = 0x0451_2980;
pub const ENTRY_DISABLE_PLAYER_FIRING: &[u8] =
    &[0x53, 0x48, 0x83, 0xEC, 0x20, 0x89, 0xD3];

pub const RVA_IS_CONTROL_PRESSED: usize = 0x00B1_AFB0;
pub const ENTRY_IS_CONTROL_PRESSED: &[u8] =
    &[0x56, 0x57, 0x53, 0x48, 0x83, 0xEC, 0x40, 0x89, 0xD6, 0xE8];

pub const RVA_GET_CONTROL_NORMAL: usize = 0x00A3_3560;
pub const ENTRY_GET_CONTROL_NORMAL: &[u8] =
    &[0x56, 0x57, 0x53, 0x48, 0x83, 0xEC, 0x40, 0x89, 0xD6, 0xE8];

// Disassembly-verified `CControl` / `ioValue` helpers from `0x140A33560` & `0x144DB86A0`
// allowing reading analog `[0.0, 1.0]` trigger/button values WITH `IO_READ_DISABLED` (`0x08`) set!
pub const RVA_GET_CONTROL_MGR: usize = 0x00A3_35D0;
pub const ENTRY_GET_CONTROL_MGR: &[u8] =
    &[0x85, 0xC9, 0x75, 0x07, 0x31, 0xC9, 0xE9, 0x15, 0x00, 0x00];
pub const RVA_LOOKUP_INPUT: usize = 0x00B1_B050;
pub const ENTRY_LOOKUP_INPUT: &[u8] =
    &[0x41, 0x56, 0x56, 0x57, 0x53, 0x48, 0x83, 0xEC, 0x28, 0x48];
pub const RVA_GET_INPUT_ENTRY: usize = 0x0501_BDA0;
pub const ENTRY_GET_INPUT_ENTRY: &[u8] =
    &[0x56, 0x48, 0x83, 0xEC, 0x20, 0x44, 0x89, 0xC8, 0x44, 0x0F];
pub const RVA_GET_IO_VALUE: usize = 0x0501_BC50;
pub const ENTRY_GET_IO_VALUE: &[u8] =
    &[0x48, 0x85, 0xC9, 0x74, 0x0D, 0xF6, 0x81, 0x58, 0x01, 0x00];
pub const RVA_IO_VALUE_GET_NORM: usize = 0x0501_BC80;
pub const ENTRY_IO_VALUE_GET_NORM: &[u8] =
    &[0x48, 0x83, 0xEC, 0x28, 0x41, 0x89, 0xD0, 0x31, 0xD2, 0xE8];
pub const RVA_CTRL_NORM_FLAGS: usize = 0x0A9B_3F50;
/// Direct unhooked `CControl` entry lookup (`0x14501BDD0`) & inner disable (`0x14198C900`) called by
/// `INPUT_DISABLE` (`0x14198C8A0`), plus static disable reason (`0x14A9B3F54`). Allows suppressing
/// the backing Machete's melee/aim/throw inputs cleanly even when `classic_mode.free_combat` is on!
pub const RVA_LOOKUP_ENTRY_DIRECT: usize = 0x0501_BDD0;
pub const ENTRY_LOOKUP_ENTRY_DIRECT: &[u8] =
    &[0x66, 0x45, 0x85, 0xC0, 0x48, 0x89, 0xC8, 0x0F, 0x95, 0xC1];
pub const RVA_INNER_DISABLE_INPUT: usize = 0x0198_C900;
pub const ENTRY_INNER_DISABLE_INPUT: &[u8] =
    &[0x56, 0x57, 0x53, 0x48, 0x83, 0xEC, 0x30, 0x48, 0x89, 0xCE];
pub const RVA_CTRL_DISABLE_REASON: usize = 0x0A9B_3F54;

pub const RVA_SET_PAD_SHAKE: usize = 0x04BD_F010;
pub const ENTRY_SET_PAD_SHAKE: &[u8] =
    &[0x56, 0x57, 0x48, 0x83, 0xEC, 0x28, 0x41, 0x81, 0xF8, 0x00];

/// the Xbox title `ioPad::ApplyEffects` (`0x140C16250`) and its `.rdata` vtable slot (`0x1465F1CF0`,
/// patched by Vodka/Larp's PlayStation adaptive-trigger hook). `+0x48` / `+0x4C` hold L2 / R2
/// after deadzone (`f32` in `0.0..=1.0`).
pub const RVA_PAD_APPLY: usize = 0x00C1_6250;
pub const ENTRY_PAD_APPLY: &[u8] = &[0x41, 0x57, 0x41, 0x56, 0x56];
pub const RVA_PAD_APPLY_SLOT: usize = 0x065F_1CF0;
pub const PAD_LEFT_TRIGGER_OFF: usize = 0x48;
pub const PAD_RIGHT_TRIGGER_OFF: usize = 0x4C;

/// Verified in-image `.rdata` `ioEffect` vtables whose `vtable[1]` returns the effect kind (`2`, `3`, `5`, `8`).
pub const RVA_EFFECT_VTBL_OFF: usize = 0x065F_0AD0;
pub const RVA_EFFECT_VTBL_FEEDBACK: usize = 0x065F_0AF0;
pub const RVA_EFFECT_VTBL_VIBRATION: usize = 0x065F_0B30;
pub const RVA_EFFECT_VTBL_SLOPE: usize = 0x065F_0B90;

pub const RVA_APPLY_DAMAGE_TO_PED: usize = 0x04BE_15B0;
pub const ENTRY_APPLY_DAMAGE_TO_PED: &[u8] =
    &[0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54, 0x56, 0x57];

pub const RVA_EXPLODE_PED_HEAD: usize = 0x04BE_85F0;
pub const ENTRY_EXPLODE_PED_HEAD: &[u8] =
    &[0x41, 0x56, 0x56, 0x57, 0x53, 0x48, 0x81, 0xEC, 0x08, 0x03];

// Verified exact `EXPLODE_PED_HEAD` (`0x144BE85F0`) gore/dismemberment sub-functions for ANY limb bone:
pub const RVA_RESOLVE_PED_BOUND_ID: usize = 0x0016_A100;
pub const ENTRY_RESOLVE_PED_BOUND_ID: &[u8] =
    &[0x41, 0x56, 0x56, 0x57, 0x53, 0x48, 0x83, 0xEC, 0x28, 0x48];
pub const RVA_INIT_WPN_REF: usize = 0x050E_1440;
pub const ENTRY_INIT_WPN_REF: &[u8] =
    &[0x56, 0x57, 0x48, 0x83, 0xEC, 0x28, 0xC5, 0xF8, 0x57, 0xC0];
pub const RVA_DMG_CALC_INIT: usize = 0x01F9_DE60;
pub const ENTRY_DMG_CALC_INIT: &[u8] =
    &[0x41, 0x57, 0x41, 0x56, 0x56, 0x57, 0x55, 0x53, 0x48, 0x81];
pub const RVA_DMG_CALC_SET_VICTIM: usize = 0x026C_F470;
pub const ENTRY_DMG_CALC_SET_VICTIM: &[u8] =
    &[0x56, 0x57, 0x48, 0x83, 0xEC, 0x28, 0x48, 0x8D, 0x7C, 0x24];
pub const RVA_DMG_RESP_INIT: usize = 0x01CA_4000;
pub const ENTRY_DMG_RESP_INIT: &[u8] =
    &[0x41, 0x56, 0x56, 0x57, 0x53, 0x48, 0x83, 0xEC, 0x38, 0xC5];
pub const RVA_DMG_CALC_APPLY: usize = 0x01F9_ED70;
pub const ENTRY_DMG_CALC_APPLY: &[u8] =
    &[0x56, 0x57, 0x48, 0x81, 0xEC, 0x88, 0x00, 0x00, 0x00, 0x48];
pub const RVA_PED_IS_NET_OR_SYNC: usize = 0x0506_D5A0;
pub const ENTRY_PED_IS_NET_OR_SYNC: &[u8] =
    &[0x89, 0xC8, 0x25, 0x00, 0x00, 0x3E, 0x00, 0x3D, 0x00, 0x00];
pub const RVA_DMG_RESP_GET_EVENT: usize = 0x0087_1920;
pub const ENTRY_DMG_RESP_GET_EVENT: &[u8] =
    &[0x56, 0x57, 0x48, 0x83, 0xEC, 0x28, 0x48, 0x8B, 0x01, 0x48];
pub const RVA_PED_SYNC_DMG_EVENT: usize = 0x0087_1790;
pub const ENTRY_PED_SYNC_DMG_EVENT: &[u8] =
    &[0x56, 0x48, 0x83, 0xEC, 0x20, 0x48, 0x89, 0xD6, 0xE8, 0x63];
pub const RVA_DMG_RESP_DTOR: usize = 0x0055_7E50;
pub const ENTRY_DMG_RESP_DTOR: &[u8] =
    &[0xE9, 0xBB, 0x7A, 0xD4, 0x04, 0xCC, 0xCC, 0xCC, 0xCC, 0xCC];
pub const RVA_GAME_DMG_CLOCK: usize = 0x0ABB_EF40;
/// `sm_GameClock.frameCount` (`0x14ABBEF44`, verified in `GET_FRAME_COUNT` `0x143E85700`).
pub const RVA_GAME_FRAME_COUNT: usize = 0x0ABB_EF44;

// Exact the Xbox title `CDismembermentMgr` physical limb & head severing engine (1.0.2.1):
// Verified at `0x144C93E10..0x144C94579`, `0x1433A8B20..0x1433A9C30`, `0x141BFC6F0`, `0x141B77B50`!
pub const RVA_DISMEMBERMENT_MGR: usize = 0x0AB5_6D88;
pub const RVA_DISMEMBER_REQ_CTOR: usize = 0x01BF_C6F0;
pub const ENTRY_DISMEMBER_REQ_CTOR: &[u8] =
    &[0x56, 0x48, 0x83, 0xEC, 0x20, 0xC4, 0xE2, 0x79, 0x18, 0x05];
pub const RVA_DISMEMBER_SET_BIT: usize = 0x01B7_7B50;
pub const ENTRY_DISMEMBER_SET_BIT: &[u8] =
    &[0xB8, 0x01, 0x00, 0x00, 0x00, 0xC4, 0xE2, 0xE9, 0xF7, 0xC0];
pub const RVA_DISMEMBERMENT_EXECUTE: usize = 0x033A_8E00;
pub const ENTRY_DISMEMBERMENT_EXECUTE: &[u8] =
    &[0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54, 0x56, 0x57];

// Exact the Xbox title `CDismembermentMgr` limb bit indices verified from `0x1433A8B20` & `0x143BB65EF`:
pub const LIMB_BIT_HEAD: u32 = 0; // BND_HEAD (full decapitation / head explosion)
pub const LIMB_BIT_L_HAND: u32 = 3; // BND_L_HAND
pub const LIMB_BIT_L_FOREARM: u32 = 4; // BND_L_FOREARM
pub const LIMB_BIT_L_UPPERARM: u32 = 5; // BND_L_UPPERARM
pub const LIMB_BIT_R_HAND: u32 = 6; // BND_R_HAND
pub const LIMB_BIT_R_FOREARM: u32 = 7; // BND_R_FOREARM
pub const LIMB_BIT_R_UPPERARM: u32 = 8; // BND_R_UPPERARM
pub const LIMB_BIT_L_FOOT: u32 = 9; // BND_L_FOOT
pub const LIMB_BIT_L_CALF: u32 = 10; // BND_L_CALF
pub const LIMB_BIT_L_THIGH: u32 = 11; // BND_L_THIGH
pub const LIMB_BIT_R_FOOT: u32 = 12; // BND_R_FOOT
pub const LIMB_BIT_R_CALF: u32 = 13; // BND_R_CALF
pub const LIMB_BIT_R_THIGH: u32 = 14; // BND_R_THIGH

pub const RVA_APPLY_PED_DAMAGE_PACK: usize = 0x04BE_F5A0;
pub const ENTRY_APPLY_PED_DAMAGE_PACK: &[u8] =
    &[0x48, 0x83, 0xEC, 0x38, 0x48, 0x85, 0xC9, 0x74, 0x13, 0x31];

pub const RVA_REQ_NAMED_PTFX: usize = 0x0446_BB40;
pub const ENTRY_REQ_NAMED_PTFX: &[u8] =
    &[0x56, 0x48, 0x83, 0xEC, 0x60, 0x89, 0xCE, 0xE8, 0x24, 0xE8];

pub const RVA_HAS_NAMED_PTFX: usize = 0x0446_CA30;
pub const ENTRY_HAS_NAMED_PTFX: &[u8] =
    &[0x48, 0x83, 0xEC, 0x28, 0xE8, 0xE7, 0x70, 0x51, 0xFE, 0x48];

pub const RVA_USE_PTFX_ASSET: usize = 0x03C2_1790;
pub const ENTRY_USE_PTFX_ASSET: &[u8] =
    &[0x56, 0x48, 0x83, 0xEC, 0x20, 0x89, 0xCE, 0xE8, 0xD4, 0x8B];

pub const RVA_START_PTFX_NL_COORD: usize = 0x03C2_30B0;
pub const ENTRY_START_PTFX_NL_COORD: &[u8] =
    &[0x56, 0x48, 0x81, 0xEC, 0x90, 0x00, 0x00, 0x00, 0xC4, 0xC1];

// ============================================================================
// Globals, Pools & Entity Offsets (1.0.2.1)
// ============================================================================

pub const RVA_PLAYER_PED: usize = 0x0AB5_6E38;
pub const RVA_PED_POOL: usize = 0x0ABB_6918;
pub const RVA_OBJECT_POOL: usize = 0x0ABB_E2E8;
pub const RVA_VEHICLE_POOL: usize = 0x0A95_1410;

pub const RVA_UI_FRONTEND_ACTIVE: usize = 0x0984_8C01;
pub const RVA_USER_PAUSE: usize = 0x0ABB_E2E0;
pub const RVA_MENU_PAUSE: usize = 0x0ABB_E2E1;
pub const RVA_SYS_PAUSE: usize = 0x0744_6278;

/// Verified camera director globals (`custom-radio/src/game_bridge.rs`):
/// during cutscenes, switches, loading intros, and studio UIApps, `dominant != gameplay`.
pub const RVA_CAM_GAMEPLAY_DIRECTOR: usize = 0x099F_ECE8;
pub const RVA_CAM_DOMINANT_DIRECTOR: usize = 0x098C_14E8;

/// Verified screen fade natives (`another-life/src/rva.rs` & 1.0.2.1 disassembly).
pub const RVA_IS_SCREEN_FADED_OUT: usize = 0x04F8_62F0;
pub const ENTRY_IS_SCREEN_FADED_OUT: &[u8] =
    &[0x48, 0x83, 0xEC, 0x28, 0xE8, 0x27, 0x00, 0x00, 0x00];
pub const RVA_IS_SCREEN_FADED_IN: usize = 0x04F6_1CE0;
pub const ENTRY_IS_SCREEN_FADED_IN: &[u8] =
    &[0x48, 0x83, 0xEC, 0x28, 0xE8, 0x37, 0x46, 0x02, 0x00];

/// Verified vehicle & mortality checks (`custom-radio/src/game_bridge.rs` & `another-life/src/rva.rs`).
pub const RVA_GET_VEHICLE_PED_IS_IN: usize = 0x04DD_7510;
pub const ENTRY_GET_VEHICLE_PED_IS_IN: &[u8] =
    &[0x48, 0x83, 0xEC, 0x28, 0xE8, 0x27, 0x00, 0x00, 0x00];
pub const RVA_IS_PED_DEAD_OR_DYING: usize = 0x04E2_3920;
pub const ENTRY_IS_PED_DEAD_OR_DYING: &[u8] =
    &[0x48, 0x83, 0xEC, 0x28, 0xE8, 0x17, 0x00, 0x00, 0x00, 0x83];

/// Verified `g_UiAppMgr` singleton (`another-life/src/rva.rs`, entries at `+0x20`, count `u16` at `+0x28`,
/// stride 16 `{ u32 hash, u32 pad, usize ptr }`, state byte `[ptr + 0x3A]` = `2` active / `3` transitioning).
/// Note: `pause_menu` (`0x01C4_6AD2`) is intentionally excluded here because `is_game_paused()` already mutes
/// audio/haptics while preserving `rt.equipped` cleanly across Pause Menu open/close transitions.
pub const RVA_UIAPP_MGR_PTR: usize = 0x0999_ABD8;
const BLOCKING_UIAPP_HASHES: &[u32] = &[
    0x8646_B488, // map
    0xC44A_10D7, // cellphone
    0x4CE0_2008, // shop_menu / wardrobe
    0x2848_F83F, // generic_dynamic_list (Character Creator / Salon / etc.)
];

const RVA_MAP_COUNT: usize = 0x076D_5CD4;
const RVA_MAP_BUCKETS: usize = 0x076D_5CD8;
const RVA_IN_USE: usize = 0x076D_5CC0;
const RVA_RECORDS: usize = 0x076D_5C98;
const RVA_STRIDE: usize = 0x076D_5CA0;
const BUCKET_STRIDE: usize = 0x58;
const NO_MODEL: u32 = 0x003F_FFFF;

pub const ENT_KIND_OFF: usize = 0x30;
pub const ENT_RIGHT_OFF: usize = 0x40;
pub const ENT_FWD_OFF: usize = 0x50;
pub const ENT_UP_OFF: usize = 0x60;
pub const ENT_POS_OFF: usize = 0x70;
pub const ENT_ID_OFF: usize = 0x9C;
pub const ENT_INTERIOR_LOC_OFF: usize = 0xA0;

// ============================================================================
// Memory Helpers & Prologue Verification
// ============================================================================

#[inline]
pub fn rd<T: Copy>(addr: usize) -> Option<T> {
    if !is_valid_ptr(addr) {
        return None;
    }
    Some(unsafe { std::ptr::read_unaligned(addr as *const T) })
}

#[inline]
pub fn game_frame_count() -> u32 {
    let b = BASE.load(Ordering::Relaxed);
    if b == 0 {
        return 0;
    }
    rd::<u32>(b + RVA_GAME_FRAME_COUNT).unwrap_or(0)
}

#[inline]
pub unsafe fn wr<T: Copy>(addr: usize, val: T) {
    if is_valid_ptr(addr) {
        unsafe { std::ptr::write_unaligned(addr as *mut T, val) };
    }
}

fn check_bytes(addr: usize, expected: &[u8]) -> bool {
    let mut buf = [0u8; 16];
    let n = expected.len().min(buf.len());
    safe_read_bytes(addr, &mut buf[..n]) && buf[..n] == expected[..n]
}

/// Returns true if `addr` matches `expected` OR already starts with a valid x64 detour jump
/// (`E9 rel32`, `FF 25 rel32`, `48 B8 imm64; FF E0`, or `49 BB imm64; 41 FF E3`) placed earlier.
fn check_bytes_or_detoured(addr: usize, expected: &[u8]) -> bool {
    if check_bytes(addr, expected) {
        return true;
    }
    let mut head = [0u8; 12];
    if safe_read_bytes(addr, &mut head) {
        head[0] == 0xE9
            || (head[0] == 0xFF && head[1] == 0x25)
            || (head[0] == 0x48 && head[1] == 0xB8 && head[10] == 0xFF && head[11] == 0xE0)
            || (head[0] == 0x49 && head[1] == 0xBB && head[10] == 0x41 && head[11] == 0xFF)
    } else {
        false
    }
}

pub fn verify_all_entries(base: usize) -> bool {
    let checks: &[(&str, usize, &[u8])] = &[
        ("crSkeleton::Update", RVA_CR_SKELETON_UPDATE, ENTRY_CR_SKELETON_UPDATE),
        ("crSkeleton::PoseAndUpdateFused", RVA_CR_SKELETON_POSE_UPDATE, ENTRY_CR_SKELETON_POSE_UPDATE),
        ("ComputeUnremappedBoneObj", RVA_COMPUTE_BONE_OBJ, ENTRY_COMPUTE_BONE_OBJ),
        ("SecMoSyncNodeFlags", RVA_SECMO_SYNC_NODE_FLAGS, ENTRY_SECMO_SYNC_NODE_FLAGS),
        ("SecMoInitNodeFlags", RVA_SECMO_INIT_NODE_FLAGS, ENTRY_SECMO_INIT_NODE_FLAGS),
        ("IsScreenFadedOut", RVA_IS_SCREEN_FADED_OUT, ENTRY_IS_SCREEN_FADED_OUT),
        ("IsScreenFadedIn", RVA_IS_SCREEN_FADED_IN, ENTRY_IS_SCREEN_FADED_IN),
        ("GetVehiclePedIsIn", RVA_GET_VEHICLE_PED_IS_IN, ENTRY_GET_VEHICLE_PED_IS_IN),
        ("IsPedDeadOrDying", RVA_IS_PED_DEAD_OR_DYING, ENTRY_IS_PED_DEAD_OR_DYING),
        ("CritLock", RVA_CRIT_LOCK, ENTRY_CRIT_LOCK),
        ("Unlock", RVA_UNLOCK, ENTRY_UNLOCK),
        ("GetCurrentScriptHandler", RVA_GET_CURRENT_SCRIPT_HANDLER, ENTRY_GET_CURRENT_SCRIPT_HANDLER),
        ("GetEntitySkeleton", RVA_GET_ENTITY_SKELETON, ENTRY_GET_ENTITY_SKELETON),
        ("GetBoneIdxFromTag", RVA_GET_BONE_IDX_FROM_TAG, ENTRY_GET_BONE_IDX_FROM_TAG),
        ("GetEntityBonePos", RVA_GET_ENTITY_BONE_POS, ENTRY_GET_ENTITY_BONE_POS),
        ("EntityToRef16", RVA_ENTITY_TO_REF16, ENTRY_ENTITY_TO_REF16),
        ("SetEntityCollision", RVA_SET_ENTITY_COLLISION, ENTRY_SET_ENTITY_COLLISION),
        ("SetEntityVisible", RVA_SET_ENTITY_VISIBLE, ENTRY_SET_ENTITY_VISIBLE),
        ("SetEntityMatrixFast", RVA_SET_ENTITY_MATRIX_FAST, ENTRY_SET_ENTITY_MATRIX_FAST),
        ("LookupModelByKey", RVA_LOOKUP_MODEL_BY_KEY, ENTRY_LOOKUP_MODEL_BY_KEY),
        ("ModelReqRequest", RVA_MODEL_REQ_REQUEST, ENTRY_MODEL_REQ_REQUEST),
        ("ModelReqHasLoaded", RVA_MODEL_REQ_HAS_LOADED, ENTRY_MODEL_REQ_HAS_LOADED),
        ("StrReqModel", RVA_STR_REQ_MODEL, ENTRY_STR_REQ_MODEL),
        ("StrReqIsRequested", RVA_STR_REQ_HAS_LOADED, ENTRY_STR_REQ_HAS_LOADED),
        ("ModelHasLoaded", RVA_MODEL_HAS_LOADED, ENTRY_MODEL_HAS_LOADED),
        ("CObjDataInit", RVA_COBJ_DATA_INIT, ENTRY_COBJ_DATA_INIT),
        ("CObjCreateSync", RVA_COBJ_CREATE_SYNC, ENTRY_COBJ_CREATE_SYNC),
        ("CObjAddWorldSync", RVA_COBJ_ADD_WORLD_SYNC, ENTRY_COBJ_ADD_WORLD_SYNC),
        ("GameWorldAdd", RVA_GAMEWORLD_ADD, ENTRY_GAMEWORLD_ADD),
        ("QueueDestroyObject", RVA_QUEUE_DESTROY_OBJECT, ENTRY_QUEUE_DESTROY_OBJECT),
        ("GetLocalInventory", RVA_GET_LOCAL_INVENTORY, ENTRY_GET_LOCAL_INVENTORY),
        ("GetPedInventory", RVA_GET_PED_INVENTORY, ENTRY_GET_PED_INVENTORY),
        ("ItemDefMgrFind", RVA_ITEM_DEF_MGR_FIND, ENTRY_ITEM_DEF_MGR_FIND),
        ("ItemCatalogFind", RVA_ITEM_CATALOG_FIND, ENTRY_ITEM_CATALOG_FIND),
        ("InvGrantCatalogItem", RVA_INV_GRANT_CATALOG_ITEM, ENTRY_INV_GRANT_CATALOG_ITEM),
        ("InvAddItemAuto", RVA_INV_ADD_ITEM_AUTO, ENTRY_INV_ADD_ITEM_AUTO),
        ("FindWeaponSpec", RVA_FIND_WEAPON_SPEC, ENTRY_FIND_WEAPON_SPEC),
        ("FindWeaponItem", RVA_FIND_WEAPON_ITEM, ENTRY_FIND_WEAPON_ITEM),
        ("EquipWeaponInInv", RVA_EQUIP_WEAPON_IN_INV, ENTRY_EQUIP_WEAPON_IN_INV),
        ("InvFilterBit01", RVA_INV_FILTER_BIT01, ENTRY_INV_FILTER_BIT01),
        ("LocalizedTextResolve", RVA_LOCALIZED_TEXT_RESOLVE, ENTRY_LOCALIZED_TEXT_RESOLVE),
        ("InvAddItemDirect", RVA_INV_ADD_ITEM_DIRECT, ENTRY_INV_ADD_ITEM_DIRECT),
        ("InvAddItemOpDtor", RVA_INV_ADD_ITEM_OP_DTOR, ENTRY_INV_ADD_ITEM_OP_DTOR),
        ("SetCurrentPedWeapon", RVA_SET_CURRENT_PED_WEAPON, ENTRY_SET_CURRENT_PED_WEAPON),
        ("GetCurWpnEnt", RVA_GET_CUR_WPN_ENT, ENTRY_GET_CUR_WPN_ENT),
        ("GetCurPedWpn", RVA_GET_CUR_PED_WPN, ENTRY_GET_CUR_PED_WPN),
        ("DisableControlAction", RVA_DISABLE_CONTROL_ACTION, ENTRY_DISABLE_CONTROL_ACTION),
        ("DisableRelatedControls", RVA_DISABLE_RELATED_CONTROLS, ENTRY_DISABLE_RELATED_CONTROLS),
        ("DisablePlayerFiring", RVA_DISABLE_PLAYER_FIRING, ENTRY_DISABLE_PLAYER_FIRING),
        ("IsControlPressed", RVA_IS_CONTROL_PRESSED, ENTRY_IS_CONTROL_PRESSED),
        ("GetControlNormal", RVA_GET_CONTROL_NORMAL, ENTRY_GET_CONTROL_NORMAL),
        ("GetControlMgr", RVA_GET_CONTROL_MGR, ENTRY_GET_CONTROL_MGR),
        ("LookupInput", RVA_LOOKUP_INPUT, ENTRY_LOOKUP_INPUT),
        ("GetInputEntry", RVA_GET_INPUT_ENTRY, ENTRY_GET_INPUT_ENTRY),
        ("GetIoValue", RVA_GET_IO_VALUE, ENTRY_GET_IO_VALUE),
        ("IoValueGetNorm", RVA_IO_VALUE_GET_NORM, ENTRY_IO_VALUE_GET_NORM),
        ("LookupEntryDirect", RVA_LOOKUP_ENTRY_DIRECT, ENTRY_LOOKUP_ENTRY_DIRECT),
        ("InnerDisableInput", RVA_INNER_DISABLE_INPUT, ENTRY_INNER_DISABLE_INPUT),
        ("SetPadShake", RVA_SET_PAD_SHAKE, ENTRY_SET_PAD_SHAKE),
        ("ApplyDamageToPed", RVA_APPLY_DAMAGE_TO_PED, ENTRY_APPLY_DAMAGE_TO_PED),
        ("ExplodePedHead", RVA_EXPLODE_PED_HEAD, ENTRY_EXPLODE_PED_HEAD),
        ("ResolvePedBoundId", RVA_RESOLVE_PED_BOUND_ID, ENTRY_RESOLVE_PED_BOUND_ID),
        ("InitWpnRef", RVA_INIT_WPN_REF, ENTRY_INIT_WPN_REF),
        ("DmgCalcInit", RVA_DMG_CALC_INIT, ENTRY_DMG_CALC_INIT),
        ("DmgCalcSetVictim", RVA_DMG_CALC_SET_VICTIM, ENTRY_DMG_CALC_SET_VICTIM),
        ("DmgRespInit", RVA_DMG_RESP_INIT, ENTRY_DMG_RESP_INIT),
        ("DmgCalcApply", RVA_DMG_CALC_APPLY, ENTRY_DMG_CALC_APPLY),
        ("PedIsNetOrSync", RVA_PED_IS_NET_OR_SYNC, ENTRY_PED_IS_NET_OR_SYNC),
        ("DmgRespGetEvent", RVA_DMG_RESP_GET_EVENT, ENTRY_DMG_RESP_GET_EVENT),
        ("PedSyncDmgEvent", RVA_PED_SYNC_DMG_EVENT, ENTRY_PED_SYNC_DMG_EVENT),
        ("DmgRespDtor", RVA_DMG_RESP_DTOR, ENTRY_DMG_RESP_DTOR),
        ("DismemberReqCtor", RVA_DISMEMBER_REQ_CTOR, ENTRY_DISMEMBER_REQ_CTOR),
        ("DismemberSetBit", RVA_DISMEMBER_SET_BIT, ENTRY_DISMEMBER_SET_BIT),
        ("DismembermentExecute", RVA_DISMEMBERMENT_EXECUTE, ENTRY_DISMEMBERMENT_EXECUTE),
        ("ApplyPedDamagePack", RVA_APPLY_PED_DAMAGE_PACK, ENTRY_APPLY_PED_DAMAGE_PACK),
        ("ReqNamedPtfx", RVA_REQ_NAMED_PTFX, ENTRY_REQ_NAMED_PTFX),
        ("HasNamedPtfx", RVA_HAS_NAMED_PTFX, ENTRY_HAS_NAMED_PTFX),
        ("UsePtfxAsset", RVA_USE_PTFX_ASSET, ENTRY_USE_PTFX_ASSET),
        ("StartPtfxNonLoopedCoord", RVA_START_PTFX_NL_COORD, ENTRY_START_PTFX_NL_COORD),
    ];

    let mut ok = 0usize;
    for (name, rva, entry) in checks {
        let passed = if *rva == RVA_CRIT_LOCK {
            // VODKA/LARP may patch `0x4B40` (`sysCriticalSectionToken::Lock`) inline or via detour;
            // verify either the prologue/detour OR the exact `call 0x4B40` callsite at `0x0198_C8B9`.
            let ok_lock = check_bytes_or_detoured(base + *rva, entry)
                || check_bytes(base + 0x0198_C8B9, &[0xE8, 0x82, 0x82, 0x67, 0xFE]);
            if ok_lock && !check_bytes(base + *rva, entry) {
                let mut live = [0u8; 8];
                let _ = safe_read_bytes(base + *rva, &mut live);
                tracing::info!(
                    "chainsaw: CritLock (+0x4b40) host-patched ({live:02X?}); callsite 0x198c8b9 verified"
                );
            }
            ok_lock
        } else if *rva == RVA_DISABLE_CONTROL_ACTION
            || *rva == RVA_DISABLE_RELATED_CONTROLS
            || *rva == RVA_DISABLE_PLAYER_FIRING
            || *rva == RVA_CR_SKELETON_UPDATE
            || *rva == RVA_CR_SKELETON_POSE_UPDATE
            || *rva == RVA_SECMO_SYNC_NODE_FLAGS
            || *rva == RVA_SECMO_INIT_NODE_FLAGS
            || *rva == RVA_UNLOCK
            || *rva == RVA_LOCALIZED_TEXT_RESOLVE
            || *rva == RVA_QUEUE_DESTROY_OBJECT
        {
            check_bytes_or_detoured(base + *rva, entry)
        } else {
            check_bytes(base + *rva, entry)
        };
        if passed {
            ok += 1;
        } else {
            let mut live = [0u8; 8];
            let _ = safe_read_bytes(base + *rva, &mut live);
            tracing::warn!("chainsaw: prologue mismatch for {name} (+{rva:#x}, live={live:02X?})");
        }
    }
    let all_ok = ok == checks.len();
    PROLOGUES_OK.store(all_ok, Ordering::Release);
    tracing::info!("chainsaw: verified {ok}/{} engine RVAs", checks.len());
    all_ok
}

pub fn prologues_verified() -> bool {
    PROLOGUES_OK.load(Ordering::Acquire)
}

/// Returns true iff the current script thread owns a valid `CGameScriptHandler` (`0x00A5_4D90 != NULL`).
pub fn has_current_script_handler() -> bool {
    if !prologues_verified() {
        return false;
    }
    let b = BASE.load(Ordering::Acquire);
    let f: extern "win64" fn() -> usize =
        unsafe { std::mem::transmute(b + RVA_GET_CURRENT_SCRIPT_HANDLER) };
    is_valid_ptr(f())
}

// ============================================================================
// Pause, Player, Skeleton, and Entity Helpers
// ============================================================================

pub fn is_game_paused() -> bool {
    let b = BASE.load(Ordering::Acquire);
    if b == 0 {
        return true;
    }
    let fe = rd::<u8>(b + RVA_UI_FRONTEND_ACTIVE).unwrap_or(0) != 0;
    let up = rd::<u8>(b + RVA_USER_PAUSE).unwrap_or(0) != 0;
    let mp = rd::<u8>(b + RVA_MENU_PAUSE).unwrap_or(0) != 0;
    let sp = rd::<u32>(b + RVA_SYS_PAUSE).unwrap_or(0) != 0;
    fe || up || mp || sp
}

pub fn is_screen_faded_out() -> bool {
    if !prologues_verified() {
        return true;
    }
    let b = BASE.load(Ordering::Acquire);
    let f: extern "win64" fn() -> u8 = unsafe { std::mem::transmute(b + RVA_IS_SCREEN_FADED_OUT) };
    f() != 0
}

pub fn is_screen_faded_in() -> bool {
    if !prologues_verified() {
        return false;
    }
    let b = BASE.load(Ordering::Acquire);
    let f: extern "win64" fn() -> u8 = unsafe { std::mem::transmute(b + RVA_IS_SCREEN_FADED_IN) };
    f() != 0
}

/// Returns true only when the live dominant camera director IS the gameplay camera director
/// (false during boot, loading, cutscenes, character switches, and studio UIApp cameras).
pub fn is_gameplay_camera_active() -> bool {
    let b = BASE.load(Ordering::Acquire);
    if b == 0 {
        return false;
    }
    let dom = rd::<usize>(b + RVA_CAM_DOMINANT_DIRECTOR).unwrap_or(0);
    let gp = rd::<usize>(b + RVA_CAM_GAMEPLAY_DIRECTOR).unwrap_or(0);
    is_valid_ptr(dom) && is_valid_ptr(gp) && dom == gp
}

/// Returns true if any blocking UIApp (Pause Menu, Map, Phone, Shop/Wardrobe, Creator/Salon)
/// is active (`state == 2`) or transitioning (`state == 3`).
pub fn is_blocking_uiapp_active() -> bool {
    let b = BASE.load(Ordering::Acquire);
    if b == 0 {
        return true;
    }
    let Some(mgr) = crate::sdk::safe_read::<usize>(b + RVA_UIAPP_MGR_PTR).filter(|&p| is_valid_ptr(p)) else {
        return false;
    };
    let Some(entries) = crate::sdk::safe_read::<usize>(mgr + 0x20).filter(|&p| is_valid_ptr(p)) else {
        return false;
    };
    let count = crate::sdk::safe_read::<u16>(mgr + 0x28).unwrap_or(0) as usize;
    if count == 0 || count > 256 {
        return false;
    }
    for i in 0..count {
        let Some(h) = crate::sdk::safe_read::<u32>(entries + i * 16) else {
            break;
        };
        if !BLOCKING_UIAPP_HASHES.contains(&h) {
            continue;
        }
        if let Some(app) = crate::sdk::safe_read::<usize>(entries + i * 16 + 8).filter(|&p| is_valid_ptr(p))
            && let Some(st) = crate::sdk::safe_read::<u8>(app + 0x3A)
            && (st == 2 || st == 3)
        {
            return true;
        }
    }
    false
}

pub fn is_ped_in_vehicle(ped: usize) -> bool {
    if !prologues_verified() || !is_valid_ptr(ped) {
        return false;
    }
    let Some(ped_id) = rd::<u32>(ped + ENT_ID_OFF).filter(|&h| h != 0) else {
        return false;
    };
    let b = BASE.load(Ordering::Acquire);
    let f: extern "win64" fn(u32) -> usize =
        unsafe { std::mem::transmute(b + RVA_GET_VEHICLE_PED_IS_IN) };
    is_valid_ptr(f(ped_id))
}

pub fn is_ped_dead_or_dying(ped: usize) -> bool {
    if !prologues_verified() || !is_valid_ptr(ped) {
        return false;
    }
    let Some(ped_id) = rd::<u32>(ped + ENT_ID_OFF).filter(|&h| h != 0) else {
        return false;
    };
    let b = BASE.load(Ordering::Acquire);
    let f: extern "win64" fn(u32) -> u8 =
        unsafe { std::mem::transmute(b + RVA_IS_PED_DEAD_OR_DYING) };
    f(ped_id) != 0
}

pub fn local_player_ped() -> Option<usize> {
    let b = BASE.load(Ordering::Acquire);
    if b == 0 {
        return None;
    }
    let ped = rd::<usize>(b + RVA_PLAYER_PED)?;
    if is_valid_ptr(ped) { Some(ped) } else { None }
}

pub fn entity_world_pos(ent: usize) -> Option<Vec3> {
    let raw = rd::<[u32; 4]>(ent + ENT_POS_OFF)?;
    let v = unpack_world_pos(raw);
    if v.is_finite() && v.len_sq() > 1.0 && v.x.abs() < 20_000.0 && v.y.abs() < 20_000.0 {
        Some(v)
    } else {
        None
    }
}

pub fn entity_forward(ent: usize) -> Vec3 {
    let f = rd::<[f32; 4]>(ent + ENT_FWD_OFF).unwrap_or([0.0, 1.0, 0.0, 0.0]);
    Vec3::new(f[0], f[1], f[2]).normalize_or(Vec3::new(0.0, 1.0, 0.0))
}

pub fn entity_right(ent: usize) -> Vec3 {
    let r = rd::<[f32; 4]>(ent + ENT_RIGHT_OFF).unwrap_or([1.0, 0.0, 0.0, 0.0]);
    Vec3::new(r[0], r[1], r[2]).normalize_or(Vec3::new(1.0, 0.0, 0.0))
}

pub fn entity_up(ent: usize) -> Vec3 {
    let u = rd::<[f32; 4]>(ent + ENT_UP_OFF).unwrap_or([0.0, 0.0, 1.0, 0.0]);
    Vec3::new(u[0], u[1], u[2]).normalize_or(Vec3::UP)
}

pub fn entity_interior_location(ent: usize) -> u32 {
    if !is_valid_ptr(ent) {
        return 0xFFFC_FFFF;
    }
    match rd::<u32>(ent + ENT_INTERIOR_LOC_OFF).unwrap_or(0xFFFC_FFFF) {
        0 => 0xFFFC_FFFF,
        loc => loc,
    }
}

pub fn entity_skeleton(ent: usize) -> Option<usize> {
    if !prologues_verified() || !is_valid_ptr(ent) {
        return None;
    }
    let b = BASE.load(Ordering::Acquire);
    let f: extern "win64" fn(usize) -> usize =
        unsafe { std::mem::transmute(b + RVA_GET_ENTITY_SKELETON) };
    let skel = f(ent);
    if is_valid_ptr(skel) { Some(skel) } else { None }
}

pub fn bone_index_from_tag(skel: usize, tag_joaat: u32) -> i32 {
    if !prologues_verified() || !is_valid_ptr(skel) {
        return -1;
    }
    let b = BASE.load(Ordering::Acquire);
    let f: extern "win64" fn(usize, u32, *mut i32) -> u8 =
        unsafe { std::mem::transmute(b + RVA_GET_BONE_IDX_FROM_TAG) };
    let mut out = -1i32;
    let ok = f(skel, tag_joaat, &mut out);
    if ok != 0 && out >= 0 { out } else { -1 }
}

pub fn entity_bone_world_pos(ent: usize, tag_joaat: u32) -> Option<Vec3> {
    if !prologues_verified() || !is_valid_ptr(ent) {
        return None;
    }
    #[repr(align(16))]
    struct Aligned4([f32; 4]);
    let mut out = Aligned4([0.0; 4]);
    let b = BASE.load(Ordering::Acquire);
    let f: extern "win64" fn(usize, u32, *mut [f32; 4]) -> u8 =
        unsafe { std::mem::transmute(b + RVA_GET_ENTITY_BONE_POS) };
    if f(ent, tag_joaat, &mut out.0) == 0 {
        return None;
    }
    let v = Vec3::new(out.0[0], out.0[1], out.0[2]);
    if v.is_finite() && v.len_sq() > 1.0 { Some(v) } else { None }
}

pub fn entity_to_ref16(ent: usize) -> Option<[u64; 2]> {
    if !prologues_verified() || !is_valid_ptr(ent) {
        return None;
    }
    #[repr(align(16))]
    struct Ref16([u64; 2]);
    let mut out = Ref16([0, 0]);
    let b = BASE.load(Ordering::Acquire);
    let f: extern "win64" fn(usize, *mut [u64; 2], u32) =
        unsafe { std::mem::transmute(b + RVA_ENTITY_TO_REF16) };
    f(ent, &mut out.0, 2);
    if out.0[0] != 0 || out.0[1] != 0 {
        Some(out.0)
    } else {
        None
    }
}

pub fn is_live_cobject(ent: usize) -> bool {
    if !is_valid_ptr(ent) {
        return false;
    }
    let b = BASE.load(Ordering::Acquire);
    if b == 0 {
        return false;
    }
    let Some(pool) = rd::<usize>(b + RVA_OBJECT_POOL) else { return false };
    if !is_valid_ptr(pool) {
        return false;
    }
    let (Some(storage), Some(stride), Some(count), Some(flags_ptr), Some(live_mask)) = (
        rd::<usize>(pool),
        rd::<u32>(pool + 0x08),
        rd::<u32>(pool + 0x0C),
        rd::<usize>(pool + 0x28),
        rd::<u32>(pool + 0x30),
    ) else {
        return false;
    };
    let stride = stride as usize;
    let count = count as usize;
    if !is_valid_ptr(storage) || !is_valid_ptr(flags_ptr) || stride == 0 || stride > 0x10000 || ent < storage {
        return false;
    }
    let off = ent - storage;
    if off % stride != 0 {
        return false;
    }
    let idx = off / stride;
    if idx >= count {
        return false;
    }
    let Some(fl) = rd::<u32>(flags_ptr + idx * 4) else {
        return false;
    };
    if (!fl & live_mask) != 0 {
        return false;
    }
    rd::<usize>(ent) == Some(b + RVA_COBJECT_VTABLE)
}

/// Sets a live `CObject`'s full orthonormal 3D basis `(col0, col1, col2)` and world position `pos`
/// via the game's `CEntity::SetMatrix` (`0x0011_D0A0`) so the renderer and spatial bounds track it smoothly.
pub fn set_cobject_matrix(ent: usize, col0: Vec3, col1: Vec3, col2: Vec3, pos: Vec3) -> bool {
    if !prologues_verified() || !is_live_cobject(ent) || !pos.is_finite() {
        return false;
    }
    #[repr(C, align(32))]
    struct Mat34VPacked {
        r: [f32; 4],
        f: [f32; 4],
        u: [f32; 4],
        p: [u32; 4],
    }
    let mtx = Mat34VPacked {
        r: [col0.x, col0.y, col0.z, 0.0],
        f: [col1.x, col1.y, col1.z, 0.0],
        u: [col2.x, col2.y, col2.z, 0.0],
        p: pack_world_pos(pos),
    };
    let b = BASE.load(Ordering::Acquire);
    let set_mtx: extern "win64" fn(usize, *const Mat34VPacked, u8, u8, u8) =
        unsafe { std::mem::transmute(b + RVA_SET_ENTITY_MATRIX_FAST) };
    set_mtx(ent, &mtx, 1, 0, 0);
    true
}

pub fn set_entity_collision(ent: usize, enable: bool) {
    if !prologues_verified() || !is_valid_ptr(ent) {
        return;
    }
    let b = BASE.load(Ordering::Acquire);
    let f: extern "win64" fn(usize, u8, u8, u8) =
        unsafe { std::mem::transmute(b + RVA_SET_ENTITY_COLLISION) };
    f(ent, u8::from(enable), 0, 1);
}

pub fn set_entity_visible_ref16(ref16: [u64; 2], visible: bool) {
    if !prologues_verified() || (ref16[0] == 0 && ref16[1] == 0) {
        return;
    }
    #[repr(align(16))]
    struct AlignedRef([u64; 2]);
    let r = AlignedRef(ref16);
    let b = BASE.load(Ordering::Acquire);
    let f: extern "win64" fn(*const [u64; 2], u8) =
        unsafe { std::mem::transmute(b + RVA_SET_ENTITY_VISIBLE) };
    f(&r.0, u8::from(visible));
}

pub fn destroy_object_native(cobj: usize) -> bool {
    if !prologues_verified() || !is_live_cobject(cobj) {
        return false;
    }
    let b = BASE.load(Ordering::Acquire);
    let f: extern "win64" fn(usize) -> u8 =
        unsafe { std::mem::transmute(b + RVA_QUEUE_DESTROY_OBJECT) };
    f(cobj) != 0
}

// ============================================================================
// Pool Walker (`fwPool`)
// ============================================================================

pub fn for_each_pool_item<F: FnMut(usize, usize)>(pool_global_rva: usize, max_visit: usize, mut cb: F) {
    let b = BASE.load(Ordering::Acquire);
    if b == 0 {
        return;
    }
    let Some(pool) = rd::<usize>(b + pool_global_rva) else { return };
    if !is_valid_ptr(pool) {
        return;
    }
    let (Some(storage), Some(stride), Some(count), Some(flags_ptr), Some(live_mask)) = (
        rd::<usize>(pool),
        rd::<u32>(pool + 0x08),
        rd::<u32>(pool + 0x0C),
        rd::<usize>(pool + 0x28),
        rd::<u32>(pool + 0x30),
    ) else {
        return;
    };
    let stride = stride as usize;
    let count = (count as usize).min(max_visit);
    if !is_valid_ptr(storage) || !is_valid_ptr(flags_ptr) || stride == 0 || stride > 0x10000 || count == 0 {
        return;
    }
    for i in 0..count {
        let Some(fl) = rd::<u32>(flags_ptr + i * 4) else {
            break;
        };
        if (!fl & live_mask) != 0 {
            continue;
        }
        let item = storage + i * stride;
        if is_valid_ptr(item) {
            cb(i, item);
        }
    }
}

// ============================================================================
// Model Streaming & Synchronous CObject Creation (`prop_am_chainsaw_01a`)
// ============================================================================

struct PinnedModelReq {
    ityp_req: [u8; 0x20],
    drawable_req: u32,
    drawable_requested: bool,
    logged_ready: bool,
}

static CHAINSAW_STREAM_REQ: Mutex<Option<Box<PinnedModelReq>>> = Mutex::new(None);
static CHAINSAW_MODEL_READY: AtomicBool = AtomicBool::new(false);

pub fn model_key_lookup(mm64: u64, allow_non_resident: bool) -> Option<(u32, usize)> {
    if !prologues_verified() || mm64 == 0 {
        return None;
    }
    let b = BASE.load(Ordering::Acquire);
    let lookup_fn: extern "win64" fn(u64, *mut u32, u8) -> usize =
        unsafe { std::mem::transmute(b + RVA_LOOKUP_MODEL_BY_KEY) };
    let mut out_idx: u32 = NO_MODEL;
    let mi = lookup_fn(mm64, &mut out_idx, u8::from(allow_non_resident));
    if is_valid_ptr(mi) && (out_idx & NO_MODEL) != NO_MODEL {
        Some((out_idx & NO_MODEL, mi))
    } else {
        None
    }
}

pub fn model_idx_has_loaded(model_idx: u32) -> bool {
    if !prologues_verified() || (model_idx & NO_MODEL) == NO_MODEL {
        return false;
    }
    let b = BASE.load(Ordering::Acquire);
    let f: extern "win64" fn(u32) -> u8 = unsafe { std::mem::transmute(b + RVA_MODEL_HAS_LOADED) };
    f(model_idx) != 0
}

/// Two-stage TLS-free streaming for `prop_am_chainsaw_01a` (`0xCBDE_FCAE_0147_919B`):
/// Stage 1 mounts its `.ityp` via `CModelRequest::Request` (`0x016F_74F0`).
/// Stage 2 streams its `.zft` drawable & textures into VRAM via `strModelRequest::Request` (`0x007A_0F90`).
pub fn request_chainsaw_model_stream() -> bool {
    if CHAINSAW_MODEL_READY.load(Ordering::Acquire) {
        return true;
    }
    if !prologues_verified() {
        return false;
    }
    let Ok(mut guard) = CHAINSAW_STREAM_REQ.try_lock() else {
        return false;
    };
    let b = BASE.load(Ordering::Acquire);
    let slot = guard.get_or_insert_with(|| {
        let mut s = Box::new(PinnedModelReq {
            ityp_req: [0u8; 0x20],
            drawable_req: 0,
            drawable_requested: false,
            logged_ready: false,
        });
        unsafe {
            std::ptr::write_unaligned(s.ityp_req.as_mut_ptr().add(0x08) as *mut u16, 1u16);
        }
        let req_fn: extern "win64" fn(*mut u8, u64) -> u8 =
            unsafe { std::mem::transmute(b + RVA_MODEL_REQ_REQUEST) };
        let ok = req_fn(s.ityp_req.as_mut_ptr(), CHAINSAW_PROP_MM64) != 0;
        tracing::info!(
            "chainsaw[stream]: Stage1 CModelRequest(prop_am_chainsaw_01a=0x{CHAINSAW_PROP_MM64:016X}) -> ok={ok} mode={}",
            s.ityp_req[0x14]
        );
        s
    });

    if let Some((model_idx, mi)) = model_key_lookup(CHAINSAW_PROP_MM64, false) {
        if !slot.drawable_requested {
            let is_req_fn: extern "win64" fn(*const u32) -> u8 =
                unsafe { std::mem::transmute(b + RVA_STR_REQ_HAS_LOADED) };
            if is_req_fn(&slot.drawable_req) == 0 {
                let zero_u32: u32 = 0;
                let zero_u128: [u8; 16] = [0u8; 16];
                let str_req_fn: extern "win64" fn(
                    *mut u32,
                    *const u32,
                    usize,
                    *const u32,
                    u8,
                    u8,
                    u8,
                    *const [u8; 16],
                ) = unsafe { std::mem::transmute(b + RVA_STR_REQ_MODEL) };
                str_req_fn(
                    &mut slot.drawable_req,
                    &model_idx,
                    b + RVA_STR_REQ_TAG,
                    &zero_u32,
                    0x16,
                    1,
                    0,
                    &zero_u128,
                );
            }
            slot.drawable_requested = true;
            tracing::info!(
                "chainsaw[stream]: Stage2 StrReqModel(idx={model_idx}, flags=0x16) -> handle=0x{:04X}",
                slot.drawable_req
            );
        }
        // For props (`type != 5 && type != 6`), `CModelInfo::HasLoaded` always returns 0!
        // Readiness is verified via `CModelRequest::HasLoaded` (`0x0207_8B00`) + Stage-2 `(handle & 0x8000) != 0`.
        let model_type = rd::<u8>(mi + 0x99).unwrap_or(0) & 7;
        if model_type == 5 || model_type == 6 {
            return model_idx_has_loaded(model_idx);
        }
        let req_has_loaded_fn: extern "win64" fn(*const u8) -> u8 =
            unsafe { std::mem::transmute(b + RVA_MODEL_REQ_HAS_LOADED) };
        let s1_ready = req_has_loaded_fn(slot.ityp_req.as_ptr()) != 0;
        let s2_ready = slot.drawable_requested && (slot.drawable_req & 0x8000) != 0;
        if s1_ready && s2_ready {
            if !slot.logged_ready {
                slot.logged_ready = true;
                tracing::info!(
                    "chainsaw[stream]: PROP READY! prop_am_chainsaw_01a idx={model_idx} type={model_type} handle=0x{:04X}",
                    slot.drawable_req
                );
            }
            CHAINSAW_MODEL_READY.store(true, Ordering::Release);
            return true;
        }
    }
    false
}

/// Synchronously spawns a live `CObject` of `prop_am_chainsaw_01a` in `interior_loc`.
pub fn create_chainsaw_cobject_sync(pos: Vec3, fwd: Vec3, interior_loc: u32) -> Option<usize> {
    if !prologues_verified() || !pos.is_finite() {
        return None;
    }
    if !request_chainsaw_model_stream() {
        return None;
    }
    let Some((model_idx, _mi)) = model_key_lookup(CHAINSAW_PROP_MM64, false) else {
        CHAINSAW_MODEL_READY.store(false, Ordering::Release);
        return None;
    };

    let f = Vec3::new(fwd.x, fwd.y, 0.0).normalize_or(Vec3::new(0.0, 1.0, 0.0));
    let r = Vec3::new(f.y, -f.x, 0.0).normalize_or(Vec3::new(1.0, 0.0, 0.0));

    #[repr(C, align(16))]
    struct CObjCreateData([u8; 0xA0]);
    let mut data = CObjCreateData([0u8; 0xA0]);
    let b = BASE.load(Ordering::Acquire);

    unsafe {
        let init_fn: extern "win64" fn(*mut u8, u32, u32) -> *mut u8 =
            std::mem::transmute(b + RVA_COBJ_DATA_INIT);
        let create_fn: extern "win64" fn(*const u8, u8) -> usize =
            std::mem::transmute(b + RVA_COBJ_CREATE_SYNC);
        let add_world_fn: extern "win64" fn(usize, *const u8) =
            std::mem::transmute(b + RVA_COBJ_ADD_WORLD_SYNC);
        let gameworld_add_fn: extern "win64" fn(usize, u32, u8, u8) =
            std::mem::transmute(b + RVA_GAMEWORLD_ADD);

        let dp = data.0.as_mut_ptr();
        init_fn(dp, model_idx, 4);
        std::ptr::write_unaligned(dp.add(0x00) as *mut [f32; 4], [r.x, r.y, 0.0, 0.0]);
        std::ptr::write_unaligned(dp.add(0x10) as *mut [f32; 4], [f.x, f.y, 0.0, 0.0]);
        std::ptr::write_unaligned(dp.add(0x20) as *mut [f32; 4], [0.0, 0.0, 1.0, 0.0]);
        std::ptr::write_unaligned(dp.add(0x30) as *mut [f32; 4], [pos.x, pos.y, pos.z, 0.0]);
        std::ptr::write_unaligned(dp.add(0x40) as *mut u8, 2u8);
        std::ptr::write_unaligned(dp.add(0x50) as *mut u64, CHAINSAW_PROP_MM64);
        std::ptr::write_unaligned(dp.add(0x68) as *mut f32, 1.0f32);

        let cobj = create_fn(dp, 1);
        if !is_live_cobject(cobj) {
            return None;
        }
        add_world_fn(cobj, dp);
        if !is_live_cobject(cobj) {
            return None;
        }
        gameworld_add_fn(cobj, interior_loc, 0, 0);
        if !is_live_cobject(cobj) {
            return None;
        }
        // Disable physics collision so the chainsaw never pushes or trips the player!
        set_entity_collision(cobj, false);
        tracing::info!(
            "chainsaw[spawn]: spawned live prop_am_chainsaw_01a CObject {cobj:#x} (idx={model_idx}, int=0x{interior_loc:08X})"
        );
        Some(cobj)
    }
}

// ============================================================================
// Weapon Wheel & Inventory Helpers
// ============================================================================

/// Returns the player's currently equipped weapon hash from `CPedWeaponManager` (`ped + 0x10B8`, `+0x368`).
pub fn ped_selected_weapon_hash(ped: usize) -> u32 {
    if !is_valid_ptr(ped) {
        return 0;
    }
    if let Some(wmgr) = rd::<usize>(ped + PED_WEAPON_MGR_OFF).filter(|&p| is_valid_ptr(p)) {
        let h = rd::<u32>(wmgr + WEAPON_MGR_SELECTED_HASH_OFF).unwrap_or(0);
        if h != 0 {
            return h;
        }
    }
    if let Some(ref16) = entity_to_ref16(ped) {
        #[repr(align(16))]
        struct AlignedRef([u64; 2]);
        let r = AlignedRef(ref16);
        let mut out_hash: u32 = 0;
        let b = BASE.load(Ordering::Acquire);
        let f: extern "win64" fn(*const [u64; 2], *mut u32, u32, u8) -> u8 =
            unsafe { std::mem::transmute(b + RVA_GET_CUR_PED_WPN) };
        if f(&r.0, &mut out_hash, 0, 0) != 0 && out_hash != 0 {
            return out_hash;
        }
    }
    0
}

/// Returns the `EntityRef16` of the ped's currently held `CWeaponObject` (attach point 0 = right hand).
pub fn ped_current_weapon_entity_ref16(ped: usize) -> Option<[u64; 2]> {
    if !prologues_verified() || !is_valid_ptr(ped) {
        return None;
    }
    #[repr(align(16))]
    struct Ref16([u64; 2]);
    let mut out = Ref16([0, 0]);
    let b = BASE.load(Ordering::Acquire);
    let f: extern "win64" fn(*mut [u64; 2], usize, u32) =
        unsafe { std::mem::transmute(b + RVA_GET_CUR_WPN_ENT) };
    f(&mut out.0, ped, 0);
    if out.0[0] != 0 || out.0[1] != 0 {
        Some(out.0)
    } else {
        None
    }
}

fn get_ped_or_local_inventory(ped: usize) -> Option<usize> {
    let b = BASE.load(Ordering::Acquire);
    if let Some(handle) = rd::<u32>(ped + ENT_ID_OFF) {
        let get_ped_inv: extern "win64" fn(u32) -> usize =
            unsafe { std::mem::transmute(b + RVA_GET_PED_INVENTORY) };
        let inv = get_ped_inv(handle);
        if is_valid_ptr(inv) {
            return Some(inv);
        }
    }
    let get_local_inv: extern "win64" fn() -> usize =
        unsafe { std::mem::transmute(b + RVA_GET_LOCAL_INVENTORY) };
    let inv = get_local_inv();
    if is_valid_ptr(inv) { Some(inv) } else { None }
}

pub fn item_def_mgr_find(item_hash: u32) -> Option<usize> {
    if !prologues_verified() || item_hash == 0 {
        return None;
    }
    let b = BASE.load(Ordering::Acquire);
    let db = rd::<usize>(b + RVA_ITEM_DEF_DB_PTR)?;
    if !is_valid_ptr(db) {
        return None;
    }
    let f: extern "win64" fn(usize, u32) -> usize =
        unsafe { std::mem::transmute(b + RVA_ITEM_DEF_MGR_FIND) };
    let def = f(db, item_hash);
    if is_valid_ptr(def) { Some(def) } else { None }
}

pub fn item_catalog_find(item_hash: u32) -> bool {
    if !prologues_verified() || item_hash == 0 {
        return false;
    }
    let b = BASE.load(Ordering::Acquire);
    let Some(cat) = rd::<usize>(b + RVA_ITEM_CATALOG_PTR) else { return false };
    if !is_valid_ptr(cat) {
        return false;
    }
    let f: extern "win64" fn(usize, u32, u8, u8) -> usize =
        unsafe { std::mem::transmute(b + RVA_ITEM_CATALOG_FIND) };
    is_valid_ptr(f(cat, item_hash, 1, 0))
}

pub fn find_weapon_spec(spec_hash: u32) -> Option<usize> {
    if !prologues_verified() || spec_hash == 0 {
        return None;
    }
    let b = BASE.load(Ordering::Acquire);
    let f: extern "win64" fn(u32) -> usize =
        unsafe { std::mem::transmute(b + RVA_FIND_WEAPON_SPEC) };
    let spec = f(spec_hash);
    if is_valid_ptr(spec) { Some(spec) } else { None }
}

/// Permanent static `WheelTags` arrays matching the game's `DoesWeaponItemMatchWheelTags` (`0x01A1_B4E0`):
/// - Knife/Melee wedge (`['MELEE', 'KNIFE']` — identical to `WEAPON_MELEE_KNIFE`, satisfies both ANY & ALL filters!)
/// - Longarm wedge (`['LONGARM']`)
static KNIFE_MELEE_WHEEL_TAGS: [u32; 2] = [WHEEL_TAG_MELEE, WHEEL_TAG_KNIFE];
static LONGARM_WHEEL_TAGS: [u32; 1] = [WHEEL_TAG_LONGARM];

struct SavedWheelTags {
    info_addr: usize,
    orig_cap: u32,
    orig_cnt: u32,
    orig_ptr: usize,
}

static PATCHED_WHEEL_TAG: Mutex<Option<SavedWheelTags>> = Mutex::new(None);
static PATCHED_FLAG81_INFO: Mutex<Option<(usize, u32)>> = Mutex::new(None);

/// Restores any modified `CWeaponInfo + 0x370/0x374/0x378` Weapon Wheel tag array back to stock.
pub fn restore_weapon_wheel_tag() {
    if let Ok(mut guard) = PATCHED_WHEEL_TAG.lock() {
        if let Some(saved) = guard.take() {
            if is_valid_ptr(saved.info_addr) {
                unsafe {
                    wr::<u32>(saved.info_addr + 0x370, saved.orig_cap);
                    wr::<u32>(saved.info_addr + 0x374, saved.orig_cnt);
                    wr::<usize>(saved.info_addr + 0x378, saved.orig_ptr);
                }
            }
        }
    }
}

/// Restores any cleared `WeaponFlag 0x81` (`CWeaponInfo + 0x358`) back to its original value.
pub fn restore_weapon_permanent_flag() {
    if let Ok(mut guard) = PATCHED_FLAG81_INFO.lock() {
        if let Some((addr, orig_flags)) = guard.take() {
            if is_valid_ptr(addr) {
                unsafe { wr::<u32>(addr, orig_flags) };
            }
        }
    }
}

/// Assigns a standalone weapon spec's `CWeaponInfo + 0x370/0x374/0x378` (`WheelTags`):
/// - `want_longarm = false`: `['MELEE', 'KNIFE']` (places it directly inside the Bottom-Left Melee/Knife wedge alongside Hunting Knife!)
/// - `want_longarm = true`: `['LONGARM']` (places it in the Bottom Longarm wedge)
pub fn set_weapon_spec_wheel_tag(spec_hash: u32, want_longarm: bool) -> bool {
    restore_weapon_wheel_tag();
    if spec_hash == 0 {
        return false;
    }
    let Some(spec) = find_weapon_spec(spec_hash) else {
        return false;
    };
    let Some(info) = rd::<usize>(spec + 0x10).filter(|&p| is_valid_ptr(p)) else {
        return false;
    };
    let Some(orig_cap) = rd::<u32>(info + 0x370) else { return false };
    let Some(orig_cnt) = rd::<u32>(info + 0x374) else { return false };
    let Some(orig_ptr) = rd::<usize>(info + 0x378).filter(|&p| is_valid_ptr(p)) else {
        return false;
    };
    if let Ok(mut guard) = PATCHED_WHEEL_TAG.lock() {
        *guard = Some(SavedWheelTags {
            info_addr: info,
            orig_cap,
            orig_cnt,
            orig_ptr,
        });
    }
    let (new_cnt, new_ptr, label) = if want_longarm {
        (1u32, LONGARM_WHEEL_TAGS.as_ptr() as usize, "LONGARM")
    } else {
        (2u32, KNIFE_MELEE_WHEEL_TAGS.as_ptr() as usize, "MELEE+KNIFE")
    };
    unsafe {
        wr::<u32>(info + 0x370, new_cnt);
        wr::<u32>(info + 0x374, new_cnt);
        wr::<usize>(info + 0x378, new_ptr);
    }
    tracing::info!(
        "chainsaw[wheel]: set spec=0x{spec_hash:08X} CWeaponInfo={info:#x} WheelTags -> [{label}] (cnt={new_cnt}, orig_cnt={orig_cnt})"
    );
    true
}

/// Makes a standalone pickup melee weapon (e.g. Machete/Sledgehammer/Crowbar) permanently holsterable
/// alongside the Hunting Knife (so switching to Fists/Knife NEVER drops or removes it from the wheel!):
/// 1. Clears `WeaponFlag 0x81` (`DropOnHolster`, `CWeaponInfo + 0x358 & 0x02`) BEFORE item creation.
/// 2. Raises `CWeaponInventoryComponent + 0x244` (`CInventory + 0x3D4`, `MaxStowableMelee`) from `1` -> `>= 2`
///    so `CanEquipWeapon` (`0x0161_4B50`) allows BOTH Hunting Knife AND Chainsaw simultaneously.
/// 3. Clears `WeaponFlag 0x81` on any live `CWeaponItem + 0x84` (`*(usize*)(inv_item + 0x78) + 0x84`)
///    in case `CWeaponItem` already copied the flags before our patch ran.
pub fn make_standalone_weapon_permanent(inv: usize, spec_hash: u32) {
    if !prologues_verified() || !is_valid_ptr(inv) || spec_hash == 0 {
        return;
    }
    // 1. Clear DropOnHolster (`Flag 0x81`, bit 0x02 at CWeaponInfo + 0x358)
    if let Some(spec) = find_weapon_spec(spec_hash)
        && let Some(info) = rd::<usize>(spec + 0x10).filter(|&p| is_valid_ptr(p))
        && let Some(flags) = rd::<u32>(info + 0x358)
        && (flags & 0x02) != 0
    {
        if let Ok(mut guard) = PATCHED_FLAG81_INFO.lock() {
            if guard.is_none() {
                *guard = Some((info + 0x358, flags));
            }
        }
        unsafe { wr::<u32>(info + 0x358, flags & !0x02) };
        tracing::info!(
            "chainsaw[inv]: cleared DropOnHolster Flag 0x81 on CWeaponInfo={info:#x} (+0x358: 0x{flags:08X} -> 0x{:08X})",
            flags & !0x02
        );
    }

    // 2. Raise MaxStowableMelee (`CInventory + 0x190 + 0x244 = CInventory + 0x3D4`) to >= 2
    let cap_addr = inv + 0x190 + 0x244;
    if let Some(cur_cap) = rd::<u32>(cap_addr)
        && cur_cap < 2
    {
        unsafe { wr::<u32>(cap_addr, 2) };
        tracing::info!(
            "chainsaw[inv]: raised MaxStowableMelee (inv={inv:#x}+0x3D4) {cur_cap} -> 2 (Knife + Chainsaw coexist)"
        );
    }

    // 3. Also clear Flag 0x81 on any already-created live `CWeaponItem + 0x84`
    for (fa, fb) in [(1, -1), (-1, 2)] {
        if let Some(item) = find_weapon_item_in_inv(inv, spec_hash, fa, fb)
            && let Some(wpn_item) = rd::<usize>(item + 0x78).filter(|&p| is_valid_ptr(p))
            && let Some(item_flags) = rd::<u32>(wpn_item + 0x84)
            && (item_flags & 0x02) != 0
        {
            unsafe { wr::<u32>(wpn_item + 0x84, item_flags & !0x02) };
            tracing::info!(
                "chainsaw[inv]: cleared DropOnHolster Flag 0x81 on live CWeaponItem={wpn_item:#x} (+0x84: 0x{item_flags:08X} -> 0x{:08X})",
                item_flags & !0x02
            );
        }
    }
}

/// Checks if `spec_hash` is currently equipped on the Weapon Wheel (`FindWeaponItem(1, -1)` + `InvFilterBit01`).
pub fn is_weapon_equipped_on_wheel(ped: usize, spec_hash: u32) -> bool {
    if !prologues_verified() || !is_valid_ptr(ped) || spec_hash == 0 {
        return false;
    }
    let Some(inv) = get_ped_or_local_inventory(ped) else {
        return false;
    };
    if let Some(item) = find_weapon_item_in_inv(inv, spec_hash, 1, -1) {
        let eq_id = rd::<u32>(item + 0x58).unwrap_or(0);
        eq_id != 0 && inv_filter_bit01(item, inv)
    } else {
        false
    }
}

/// Queries `CWeaponInventoryComponent::FindItem` (`inv + 0x190`, `0x01AE_EB20`):
/// - `(1, -1)` finds equipped Weapon Wheel items (`item + 0x58 == inv->GetId()`).
/// - `(-1, 2)` finds unequipped/stowed items (`item + 0x58 == 0`).
pub fn find_weapon_item_in_inv(
    inv: usize,
    spec_hash: u32,
    filter_a: i32,
    filter_b: i32,
) -> Option<usize> {
    if !prologues_verified() || !is_valid_ptr(inv) || spec_hash == 0 {
        return None;
    }
    let b = BASE.load(Ordering::Acquire);
    let f: extern "win64" fn(usize, *const u32, *const i32, *const i32) -> usize =
        unsafe { std::mem::transmute(b + RVA_FIND_WEAPON_ITEM) };
    let item = f(inv + 0x190, &spec_hash, &filter_a, &filter_b);
    if is_valid_ptr(item) { Some(item) } else { None }
}

/// Checks the game's exact Weapon Wheel `InvFilterBit01` (`0x04FA_9440`) predicate on `item`.
pub fn inv_filter_bit01(item: usize, inv: usize) -> bool {
    if !prologues_verified() || !is_valid_ptr(item) || !is_valid_ptr(inv) {
        return false;
    }
    let b = BASE.load(Ordering::Acquire);
    let f: extern "win64" fn(usize, usize) -> u8 =
        unsafe { std::mem::transmute(b + RVA_INV_FILTER_BIT01) };
    f(item, inv) != 0
}

/// Calls Rockstar's native `EquipWeaponInInventory` (`0x0179_4CB0`, `inv + 0x190`), setting
/// `item + 0x58 = inv->GetId()` so non-SIDEARM Weapon Wheel wedges (Melee/Longarm) include it!
pub fn equip_weapon_item_on_wheel(inv: usize, item: usize) -> u32 {
    if !prologues_verified() || !is_valid_ptr(inv) || !is_valid_ptr(item) {
        return 0;
    }
    let b = BASE.load(Ordering::Acquire);
    let mut out_op_id: u32 = 0;
    let f: extern "win64" fn(usize, *mut u32, usize, u64, u32) =
        unsafe { std::mem::transmute(b + RVA_EQUIP_WEAPON_IN_INV) };
    f(inv + 0x190, &mut out_op_id, item, 0u64, INV_EQUIP_WEAPON_REASON);
    out_op_id
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WheelGrantState {
    NotReady,
    QueuedAdd,
    QueuedEquip,
    EquippedOnWheel,
}

/// Ensures `spec_hash` is BOTH present in `CInventory` AND equipped on the Weapon Wheel
/// (`item + 0x58 == inv->GetId()`, verified live via `InvFilterBit01` `0x04FA_9440`)!
///
/// 1. If `FindWeaponItem(1, -1)` returns a live item passing `InvFilterBit01` -> `EquippedOnWheel`!
/// 2. Else if `FindWeaponItem(-1, 2)` returns a stowed item -> calls `EquipWeaponInInventory`
///    (`0x0179_4CB0`) to move it onto the Weapon Wheel (`QueuedEquip`).
/// 3. Else -> calls `AddItemAutoResolve` (`0x02EC_47E0`) to add it (`QueuedAdd`).
pub fn ensure_weapon_equipped_on_wheel(
    ped: usize,
    weapon_hash: u32,
    spec_hash: u32,
) -> WheelGrantState {
    if !prologues_verified() || !is_valid_ptr(ped) || spec_hash == 0 {
        return WheelGrantState::NotReady;
    }
    let Some(inv) = get_ped_or_local_inventory(ped) else {
        return WheelGrantState::NotReady;
    };

    // Always clear DropOnHolster (`Flag 0x81`) and raise `MaxStowableMelee` BEFORE adding/equipping!
    make_standalone_weapon_permanent(inv, spec_hash);

    // Step 1: Already equipped on the Weapon Wheel?
    if let Some(item) = find_weapon_item_in_inv(inv, spec_hash, 1, -1) {
        let eq_id = rd::<u32>(item + 0x58).unwrap_or(0);
        let pass = inv_filter_bit01(item, inv);
        if pass && eq_id != 0 {
            tracing::info!(
                "chainsaw[inv]: CONFIRMED EQUIPPED ON WEAPON WHEEL (spec=0x{spec_hash:08X}, item={item:#x}, eq_inv_id=0x{eq_id:08X}, filter01={pass})"
            );
            return WheelGrantState::EquippedOnWheel;
        }
    }

    // Step 2: Present in inventory as stowed/unequipped (`item + 0x58 == 0`)? Equip it onto the Weapon Wheel!
    if let Some(stowed) = find_weapon_item_in_inv(inv, spec_hash, -1, 2) {
        let op_id = equip_weapon_item_on_wheel(inv, stowed);
        tracing::info!(
            "chainsaw[inv]: EquipWeaponInInventory(inv={inv:#x}, spec=0x{spec_hash:08X}, item={stowed:#x}) -> op_id=0x{op_id:08X}"
        );
        return WheelGrantState::QueuedEquip;
    }

    // Step 3: Not in inventory yet -> add it via AddItemAutoResolve (then Step 2 equips it on next poll!)
    if grant_weapon_to_ped_inventory(ped, weapon_hash, spec_hash) {
        WheelGrantState::QueuedAdd
    } else {
        WheelGrantState::NotReady
    }
}

/// Grants a standalone weapon item into the player's real `CInventory`.
/// Primary path: Rockstar's `CInventory::AddItemAutoResolve` (`0x02EC_47E0`) with `WEAPONSPEC_*`.
pub fn grant_weapon_to_ped_inventory(ped: usize, weapon_hash: u32, spec_hash: u32) -> bool {
    if !prologues_verified() || !is_valid_ptr(ped) {
        return false;
    }
    let Some(inv) = get_ped_or_local_inventory(ped) else {
        return false;
    };
    let b = BASE.load(Ordering::Acquire);

    // 1. Primary path: `CInventory::AddItemAutoResolve` (`0x02EC_47E0`) using `WEAPONSPEC_*` first!
    for candidate in [spec_hash, weapon_hash] {
        if candidate == 0 {
            continue;
        }
        let def_ok = item_def_mgr_find(candidate).is_some();
        let spec_ok = find_weapon_spec(candidate).is_some();
        if def_ok {
            let mut out_op_id: u32 = 0;
            let flag: u8 = 0;
            let add_auto: extern "win64" fn(usize, *mut u32, u32, i64, u32, *const u8) =
                unsafe { std::mem::transmute(b + RVA_INV_ADD_ITEM_AUTO) };
            add_auto(
                inv,
                &mut out_op_id,
                candidate,
                1,
                INV_GRANT_REASON_DEFAULT,
                &flag,
            );
            tracing::info!(
                "chainsaw[inv]: AddItemAutoResolve(inv={inv:#x}, item=0x{candidate:08X}, def={def_ok}, spec={spec_ok}) -> op_id=0x{out_op_id:08X}"
            );
            if out_op_id != 0 {
                return true;
            }
        }
    }

    // 2. Fallback: direct `CAddItemOp` (`0x02ED_1540`)
    for candidate in [spec_hash, weapon_hash] {
        if candidate != 0 && item_def_mgr_find(candidate).is_some() {
            #[repr(C, align(16))]
            struct AddItemOp([u8; 0x1D0]);
            let mut op = AddItemOp([0u8; 0x1D0]);
            let mut out_op_id: u32 = 0;
            unsafe {
                let p = op.0.as_mut_ptr();
                std::ptr::write_unaligned(p.add(0x00) as *mut usize, b + RVA_INV_ADD_ITEM_OP_VTABLE);
                std::ptr::write_unaligned(p.add(0x10) as *mut u32, INV_GRANT_REASON_DEFAULT);
                std::ptr::write_unaligned(p.add(0x14) as *mut u8, 1u8);
                std::ptr::write_unaligned(p.add(0x18) as *mut u32, candidate);
                std::ptr::write_unaligned(p.add(0x1C) as *mut u32, 0u32);
                std::ptr::write_unaligned(p.add(0x20) as *mut i64, 1i64);
                std::ptr::write_unaligned(p.add(0x30) as *mut u64, 4u64);
                std::ptr::write_unaligned(p.add(0x38) as *mut usize, p.add(0x40) as usize);
                std::ptr::write_unaligned(p.add(0x120) as *mut u64, 4u64);
                std::ptr::write_unaligned(p.add(0x128) as *mut usize, p.add(0x130) as usize);
                let add_fn: extern "win64" fn(usize, *mut u32, *const u8, u8) =
                    std::mem::transmute(b + RVA_INV_ADD_ITEM_DIRECT);
                let dtor_fn: extern "win64" fn(*mut u8) =
                    std::mem::transmute(b + RVA_INV_ADD_ITEM_OP_DTOR);
                add_fn(inv, &mut out_op_id, p, 0);
                dtor_fn(p);
                tracing::info!(
                    "chainsaw[inv]: AddItemDirect(item=0x{candidate:08X}) -> op_id=0x{out_op_id:08X}"
                );
                if out_op_id != 0 {
                    return true;
                }
            }
        }
    }

    // 3. Fallback: `CGrantCatalogItemOp` (`0x02ED_5D60`)
    for candidate in [spec_hash, weapon_hash] {
        if candidate != 0 && item_catalog_find(candidate) {
            #[repr(C, align(16))]
            struct GrantOp([u8; 0x30]);
            let mut op = GrantOp([0u8; 0x30]);
            let mut out_op_id: u32 = 0;
            unsafe {
                let p = op.0.as_mut_ptr();
                std::ptr::write_unaligned(p.add(0x00) as *mut usize, b + RVA_INV_GRANT_OP_VTABLE);
                std::ptr::write_unaligned(p.add(0x08) as *mut u64, 0u64);
                std::ptr::write_unaligned(p.add(0x10) as *mut u32, INV_GRANT_REASON_DEFAULT);
                std::ptr::write_unaligned(p.add(0x14) as *mut u8, 0u8);
                std::ptr::write_unaligned(p.add(0x18) as *mut u32, candidate);
                std::ptr::write_unaligned(p.add(0x1C) as *mut u32, 0x1_FFFFu32);
                let grant_fn: extern "win64" fn(usize, *mut u32, *const u8, u8) =
                    std::mem::transmute(b + RVA_INV_GRANT_CATALOG_ITEM);
                grant_fn(inv, &mut out_op_id, p, 0);
                tracing::info!(
                    "chainsaw[inv]: GrantCatalogItem(hash=0x{candidate:08X}) -> op_id=0x{out_op_id:08X}"
                );
                return out_op_id != 0;
            }
        }
    }

    false
}

/// Equips a weapon in the player's inventory immediately (`SET_CURRENT_PED_WEAPON` `0x04AA_2E50`).
pub fn set_current_ped_weapon(ped: usize, weapon_hash: u32, force_in_hand: bool) {
    if !prologues_verified() || !is_valid_ptr(ped) {
        return;
    }
    let b = BASE.load(Ordering::Acquire);
    let f: extern "win64" fn(usize, u32, u8, u32, u8, u8, u32) =
        unsafe { std::mem::transmute(b + RVA_SET_CURRENT_PED_WEAPON) };
    f(ped, weapon_hash, u8::from(force_in_hand), 0, 0, 0, 0);
}

// ============================================================================
// Controls, Combat, Ragdoll, Rumble & Native PTFX Wrappers
// ============================================================================

pub fn disable_control_action(pad_idx: i32, control_hash: u32, disable_related: bool) {
    if !prologues_verified() {
        return;
    }
    let b = BASE.load(Ordering::Acquire);
    let f: extern "win64" fn(i32, u32, u8) =
        unsafe { std::mem::transmute(b + RVA_DISABLE_CONTROL_ACTION) };
    f(pad_idx, control_hash, u8::from(disable_related));
}

/// Calls the game's `DISABLE_RELATED_CONTROLS(pad_idx, control_hash)` (`0x04BE_D5A0`), blocking EVERY
/// action bound to the same physical trigger/button (e.g., all RT/LMB melee + combat actions at once).
pub fn disable_related_controls(pad_idx: i32, control_hash: u32) {
    if !prologues_verified() {
        return;
    }
    let b = BASE.load(Ordering::Acquire);
    let f: extern "win64" fn(i32, u32) =
        unsafe { std::mem::transmute(b + RVA_DISABLE_RELATED_CONTROLS) };
    f(pad_idx, control_hash);
}

/// Disables `control_hash` (and optionally all related controls sharing the same physical trigger/button)
/// directly on the Xbox title's `CControl` map (`0x14198C900` inside `Lock(map+8)` / `Unlock(map+8)`),
/// bypassing `classic_mode.free_combat`'s script-level input-disable hooks cleanly while leaving
/// Classic Mode 100% untouched for every other weapon!
pub fn disable_control_direct(pad_idx: i32, control_hash: u32, disable_related: bool) {
    if !prologues_verified() || control_hash == 0 {
        return;
    }
    let b = BASE.load(Ordering::Acquire);
    let get_mgr: extern "win64" fn(i32) -> usize =
        unsafe { std::mem::transmute(b + RVA_GET_CONTROL_MGR) };
    let mgr = get_mgr(pad_idx);
    if !is_valid_ptr(mgr) {
        return;
    }

    let map = mgr + 0x2C0;
    let lookup_id: extern "win64" fn(usize, *mut [u8; 4], u32) =
        unsafe { std::mem::transmute(b + RVA_LOOKUP_INPUT) };
    let mut key = [0u8; 4];
    lookup_id(map, &mut key, control_hash);
    let key_id = u16::from_le_bytes([key[0], key[1]]);
    let key_flag = key[2];
    if key_id == 0 {
        return;
    }

    let lock_fn: extern "win64" fn(usize) = unsafe { std::mem::transmute(b + RVA_CRIT_LOCK) };
    let unlock_fn: extern "win64" fn(usize) = unsafe { std::mem::transmute(b + RVA_UNLOCK) };
    let lookup_entry: extern "win64" fn(usize, u8, u16, u8) -> usize =
        unsafe { std::mem::transmute(b + RVA_LOOKUP_ENTRY_DIRECT) };
    let inner_disable: extern "win64" fn(usize, usize, usize, u8) =
        unsafe { std::mem::transmute(b + RVA_INNER_DISABLE_INPUT) };

    let lock_ptr = map + 0x08;
    lock_fn(lock_ptr);
    if let (Some(input_map), Some(sub_idx)) = (rd::<usize>(map + 0x48), rd::<u8>(map + 0x2785))
        && is_valid_ptr(input_map)
    {
        let entry = lookup_entry(input_map, sub_idx, key_id, key_flag);
        if is_valid_ptr(entry) {
            inner_disable(map, entry, b + RVA_CTRL_DISABLE_REASON, u8::from(disable_related));
        }
    }
    unlock_fn(lock_ptr);
}

/// Calls the game's `DISABLE_PLAYER_FIRING(player_id, toggle)` (`0x0451_2980`), setting bit 6 (`0x40`)
/// on `CPlayerInfo + 0x100A` so the held Knife/melee weapon CANNOT swing or stab!
pub fn disable_player_firing(player_id: i32, toggle: bool) {
    if !prologues_verified() {
        return;
    }
    let b = BASE.load(Ordering::Acquire);
    let f: extern "win64" fn(i32, u8) =
        unsafe { std::mem::transmute(b + RVA_DISABLE_PLAYER_FIRING) };
    f(player_id, u8::from(toggle));
}

/// Reads the real analog `[0.0, 1.0]` value of a control EVEN WHILE DISABLED by calling the game's
/// `CControl`/`ioValue` chain (`0x140A33560`) with bit 3 (`0x08` = `IO_READ_DISABLED`, verified at
/// `0x144DB86AB: andl $0x8, %eax`) set! Works natively on BOTH Xbox controller AND KB/M.
pub fn get_disabled_control_normal(pad_idx: i32, control_hash: u32) -> f32 {
    if !prologues_verified() || control_hash == 0 {
        return 0.0;
    }
    let b = BASE.load(Ordering::Acquire);
    let get_mgr: extern "win64" fn(i32) -> usize =
        unsafe { std::mem::transmute(b + RVA_GET_CONTROL_MGR) };
    let mgr = get_mgr(pad_idx);
    if !is_valid_ptr(mgr) {
        return 0.0;
    }

    let lookup: extern "win64" fn(usize, *mut [u8; 4], u32) =
        unsafe { std::mem::transmute(b + RVA_LOOKUP_INPUT) };
    let mut key = [0u8; 4];
    lookup(mgr + 0x2C0, &mut key, control_hash);
    let key_id = u16::from_le_bytes([key[0], key[1]]);
    let key_flag = key[2];

    let Some(input_map) = rd::<usize>(mgr + 0x308) else { return 0.0 };
    let Some(sub_idx) = rd::<u8>(mgr + 0x2A45) else { return 0.0 };
    if !is_valid_ptr(input_map) {
        return 0.0;
    }

    let get_entry: extern "win64" fn(usize, u8, *mut usize, u16, u8) =
        unsafe { std::mem::transmute(b + RVA_GET_INPUT_ENTRY) };
    let mut entry_ptr: usize = 0;
    get_entry(input_map, sub_idx, &mut entry_ptr, key_id, key_flag);
    if !is_valid_ptr(entry_ptr) {
        return 0.0;
    }

    let get_io: extern "win64" fn(usize) -> usize =
        unsafe { std::mem::transmute(b + RVA_GET_IO_VALUE) };
    let io_val = get_io(entry_ptr);
    if !is_valid_ptr(io_val) {
        return 0.0;
    }

    let get_norm: extern "win64" fn(usize, u32) -> f32 =
        unsafe { std::mem::transmute(b + RVA_IO_VALUE_GET_NORM) };
    let flags = rd::<u32>(b + RVA_CTRL_NORM_FLAGS).unwrap_or(0) | 0x08;
    get_norm(io_val, flags).clamp(0.0, 1.0)
}

pub fn get_control_normal(pad_idx: i32, control_hash: u32) -> f32 {
    if !prologues_verified() {
        return 0.0;
    }
    let b = BASE.load(Ordering::Acquire);
    let f: extern "win64" fn(i32, u32) -> f32 =
        unsafe { std::mem::transmute(b + RVA_GET_CONTROL_NORMAL) };
    f(pad_idx, control_hash).clamp(0.0, 1.0)
}

pub fn set_pad_shake(pad_idx: i32, duration_ms: i32, intensity: i32) {
    if !prologues_verified() {
        return;
    }
    let b = BASE.load(Ordering::Acquire);
    let f: extern "win64" fn(i32, i32, i32) =
        unsafe { std::mem::transmute(b + RVA_SET_PAD_SHAKE) };
    f(pad_idx, duration_ms.clamp(10, 500), intensity.clamp(0, 255));
}

/// Calls the game's real `APPLY_DAMAGE_TO_PED` (`0x04BE_15B0`) with exact verified argument order:
/// - `arg2 (r8d)` = `bone_hash` (e.g., `SKEL_Spine3`, `SKEL_L_Forearm`, `GORE_BONE_HEAD`, or `u32::MAX` for generic)
/// - `arg3 (r9)`  = aligned `attacker_ref16` (local player ped!)
/// - `arg5`       = `weapon_hash` (must be positive `i32` like `WEAPON_SHOTGUN_DOUBLE` `0x7771_0C3E` or `WEAPON_MELEE_MACHETE` `0x2895_0C71`!)
pub fn apply_damage_to_ped(
    victim: usize,
    attacker: usize,
    damage: u32,
    bone_hash: u32,
    weapon_hash: u32,
    armor_first: bool,
) {
    if !prologues_verified() || !is_valid_ptr(victim) || damage == 0 {
        return;
    }
    #[repr(align(16))]
    struct AlignedRef([u64; 2]);
    let att_ref = AlignedRef(entity_to_ref16(attacker).unwrap_or([0, 0]));
    let b = BASE.load(Ordering::Acquire);
    let f: extern "win64" fn(usize, u32, u32, *const [u64; 2], u8, i32) =
        unsafe { std::mem::transmute(b + RVA_APPLY_DAMAGE_TO_PED) };
    f(
        victim,
        damage,
        bone_hash,
        &att_ref.0,
        u8::from(armor_first),
        weapon_hash as i32,
    );
}

/// Calls the game's native `EXPLODE_PED_HEAD(ped, weapon_hash)` (`0x04BE_85F0`), triggering real
/// `vfx_gore_meshes` decapitation, arterial blood spray, and floor blood pool.
pub fn explode_ped_head(victim: usize, weapon_hash: u32) {
    if !prologues_verified() || !is_valid_ptr(victim) {
        return;
    }
    let b = BASE.load(Ordering::Acquire);
    let f: extern "win64" fn(usize, u32) =
        unsafe { std::mem::transmute(b + RVA_EXPLODE_PED_HEAD) };
    f(victim, weapon_hash);
}

/// Exact generalized replica of the game's `EXPLODE_PED_HEAD` (`0x144BE85F0`) targeting ANY `SKEL_*`
/// limb or head bone (`SKEL_L_Forearm`, `SKEL_R_Forearm`, `SKEL_L_UpperArm`, `SKEL_R_UpperArm`,
/// `SKEL_L_Calf`, `SKEL_R_Calf`, `SKEL_L_Hand`, `SKEL_R_Hand`, or `GORE_BONE_HEAD`).
/// Feeds `damage` (default `1000.0`) + `WEAPON_SHOTGUN_DOUBLE` directly into `CPedDamageCalculator`
/// (`0x01F9_DE60` -> `0x026C_F470` -> `0x01CA_4000` -> `0x01F9_ED70`) so the game's native
/// `CDismemberment` engine severs the limb with real `vfx_gore_meshes` stumps, blood jets, and pools!
pub fn dismember_ped_bone(victim: usize, bone_hash: u32, weapon_hash: u32, damage: f32) {
    if !prologues_verified() || !is_valid_ptr(victim) || bone_hash == 0 {
        return;
    }
    let b = BASE.load(Ordering::Acquire);

    #[repr(C, align(16))]
    struct AlignedBuf<const N: usize>([u8; N]);

    let mut bound_out: u64 = 0;
    let mut wpn_block = AlignedBuf([0u8; 0x30]); // [0..8] = {0, weapon_hash}, [8..0x28] = init_wpn_ref out
    let mut wpn_copy1 = AlignedBuf([0u8; 0x20]);
    let mut wpn_copy2 = AlignedBuf([0u8; 0x20]);
    let mut calc_buf = AlignedBuf([0u8; 0x120]);
    let mut resp_buf = AlignedBuf([0u8; 0x200]);
    let zero_vec = AlignedBuf([0u8; 0x10]);

    unsafe {
        let resolve_bound: extern "win64" fn(*mut u64, usize, u32) =
            std::mem::transmute(b + RVA_RESOLVE_PED_BOUND_ID);
        let init_wpn: extern "win64" fn(*mut u8, u32) =
            std::mem::transmute(b + RVA_INIT_WPN_REF);
        let calc_init: extern "win64" fn(*mut u8, usize, f32, *const u8, u64, u8, *const u8) =
            std::mem::transmute(b + RVA_DMG_CALC_INIT);
        let calc_set_victim: extern "win64" fn(*mut u8, usize) =
            std::mem::transmute(b + RVA_DMG_CALC_SET_VICTIM);
        let resp_init: extern "win64" fn(*mut u8, usize, u32, *const u8) =
            std::mem::transmute(b + RVA_DMG_RESP_INIT);
        let calc_apply: extern "win64" fn(*mut u8, usize, *mut u8, usize, f32, u64, *const u8) =
            std::mem::transmute(b + RVA_DMG_CALC_APPLY);
        let is_sync: extern "win64" fn(u32) -> u8 =
            std::mem::transmute(b + RVA_PED_IS_NET_OR_SYNC);
        let resp_get_ev: extern "win64" fn(*mut u8) -> usize =
            std::mem::transmute(b + RVA_DMG_RESP_GET_EVENT);
        let sync_ev: extern "win64" fn(u32, usize) =
            std::mem::transmute(b + RVA_PED_SYNC_DMG_EVENT);
        let resp_dtor: extern "win64" fn(*mut u8) =
            std::mem::transmute(b + RVA_DMG_RESP_DTOR);

        resolve_bound(&mut bound_out, victim, bone_hash);

        let wp = wpn_block.0.as_mut_ptr();
        std::ptr::write_unaligned(wp.add(0x00) as *mut u32, 0u32);
        std::ptr::write_unaligned(wp.add(0x04) as *mut u32, weapon_hash);
        init_wpn(wp.add(0x08), 0);

        // Two independent 24-byte weapon ref copies (exact match to 0x144BE8645..0x144BE86C6)
        std::ptr::copy_nonoverlapping(wp, wpn_copy1.0.as_mut_ptr(), 24);
        std::ptr::copy_nonoverlapping(wp, wpn_copy2.0.as_mut_ptr(), 24);

        // Exact `rdx = 0` as in `EXPLODE_PED_HEAD` (`0x144BE868C: xor %edx, %edx`)
        calc_init(
            calc_buf.0.as_mut_ptr(),
            0,
            damage,
            wpn_copy1.0.as_ptr(),
            bound_out,
            0,
            zero_vec.0.as_ptr(),
        );
        calc_set_victim(calc_buf.0.as_mut_ptr(), victim);

        let dmg_clock = rd::<u32>(b + RVA_GAME_DMG_CLOCK).unwrap_or(0);
        resp_init(resp_buf.0.as_mut_ptr(), 0, dmg_clock, wpn_copy2.0.as_ptr());

        // Exact `resp + 0xE0` offset verified at `0x144BE86B8` (`0xB8`) & `0x144BE86D5` (`0x198`, diff = `0xE0`)!
        calc_apply(
            calc_buf.0.as_mut_ptr(),
            victim,
            resp_buf.0.as_mut_ptr().add(0xE0),
            0,
            f32::MAX,
            0,
            zero_vec.0.as_ptr(),
        );

        if let Some(eid) = rd::<u32>(victim + ENT_ID_OFF)
            && is_sync(eid) != 0
        {
            let ev = resp_get_ev(resp_buf.0.as_mut_ptr());
            if ev != 0 {
                sync_ev(eid, ev);
            }
        }
        resp_dtor(resp_buf.0.as_mut_ptr());
    }
}

/// Computes the game's exact `fwPool` handle for a live `CPed*`, matching `0x1433A8E50..0x1433A8E8C`:
/// `(idx & 0x1FFFF) | (flags[idx] & 0x07FE_0000)`.
pub fn ped_pool_handle(ped: usize) -> Option<u32> {
    if !is_valid_ptr(ped) {
        return None;
    }
    let b = BASE.load(Ordering::Acquire);
    if b == 0 {
        return None;
    }
    let pool = rd::<usize>(b + RVA_PED_POOL)?;
    if !is_valid_ptr(pool) {
        return None;
    }
    let storage = rd::<usize>(pool)?;
    let stride = rd::<u32>(pool + 0x08)? as usize;
    let count = rd::<u32>(pool + 0x0C)? as usize;
    let flags_ptr = rd::<usize>(pool + 0x28)?;
    let live_mask = rd::<u32>(pool + 0x30)?;
    if !is_valid_ptr(storage)
        || !is_valid_ptr(flags_ptr)
        || stride == 0
        || stride > 0x10000
        || ped < storage
    {
        return None;
    }
    let off = ped - storage;
    if off % stride != 0 {
        return None;
    }
    let idx = off / stride;
    if idx >= count {
        return None;
    }
    let fl = rd::<u32>(flags_ptr + idx * 4)?;
    if (!fl & live_mask) != 0 {
        return None;
    }
    Some(((idx as u32) & 0x1_FFFF) | (fl & 0x07FE_0000))
}

/// Directly invokes the game's native `CDismembermentMgr::ExecuteDismemberment` (`0x033A_8E00`)
/// bypassing weapon-type filters (`req[+0x6E] = 1` force flag verified at `0x1433A8EDD`),
/// physically severing every bit in `limb_bits` (`LIMB_BIT_HEAD`, `LIMB_BIT_*_UPPERARM`,
/// `LIMB_BIT_*_FOREARM`, `LIMB_BIT_*_THIGH`, `LIMB_BIT_*_CALF`, etc.) with real
/// `vfx_gore_meshes` stumps, flying severed limbs, and arterial blood!
pub fn execute_dismemberment(
    victim: usize,
    attacker: usize,
    limb_bits: &[u32],
    impulse: Vec3,
    spin: Vec3,
) -> bool {
    if !prologues_verified() || limb_bits.is_empty() {
        return false;
    }
    let b = BASE.load(Ordering::Acquire);
    let Some(mgr) = rd::<usize>(b + RVA_DISMEMBERMENT_MGR).filter(|&p| is_valid_ptr(p)) else {
        return false;
    };
    let Some(victim_handle) = ped_pool_handle(victim) else {
        return false;
    };
    let attacker_handle = ped_pool_handle(attacker).unwrap_or(0x1_FFFF);

    #[repr(C, align(16))]
    struct DismemberReq([u8; 0x80]);
    let mut req = DismemberReq([0u8; 0x80]);

    unsafe {
        let ctor: extern "win64" fn(*mut u8) =
            std::mem::transmute(b + RVA_DISMEMBER_REQ_CTOR);
        let set_bit: extern "win64" fn(*mut u8, u32) =
            std::mem::transmute(b + RVA_DISMEMBER_SET_BIT);
        let execute: extern "win64" fn(usize, *mut u8) -> u8 =
            std::mem::transmute(b + RVA_DISMEMBERMENT_EXECUTE);

        let rp = req.0.as_mut_ptr();
        ctor(rp);
        std::ptr::write_unaligned(rp.add(0x00) as *mut u32, victim_handle);
        std::ptr::write_unaligned(rp.add(0x04) as *mut u32, attacker_handle);
        std::ptr::write_unaligned(rp.add(0x08) as *mut u32, 0x1_FFFFu32);
        std::ptr::write_unaligned(rp.add(0x10) as *mut [f32; 4], [impulse.x, impulse.y, impulse.z, 0.0]);
        std::ptr::write_unaligned(rp.add(0x20) as *mut [f32; 4], [spin.x, spin.y, spin.z, 0.0]);
        for &bit in limb_bits {
            set_bit(rp, bit);
        }
        // +0x68 already set to 0xE4DF_46D5 by ctor; +0x6C = gore FX enabled; +0x6D = 0 (full sever);
        // +0x6E = 1 (force bypass `CanPedBeDismembered` check at 0x1433A8EDD)!
        std::ptr::write_unaligned(rp.add(0x6C) as *mut u8, 1u8);
        std::ptr::write_unaligned(rp.add(0x6D) as *mut u8, 0u8);
        std::ptr::write_unaligned(rp.add(0x6E) as *mut u8, 1u8);

        execute(mgr, rp) != 0
    }
}

/// Applies native wound/blood splatter decal packs onto a ped (`APPLY_PED_DAMAGE_PACK` `0x04BE_F5A0`).
pub fn apply_ped_damage_pack(ped: usize, pack_hash: u32, damage: f32, mult: f32) {
    if !prologues_verified() || !is_valid_ptr(ped) || pack_hash == 0 {
        return;
    }
    let b = BASE.load(Ordering::Acquire);
    let f: extern "win64" fn(usize, u32, f32, f32) =
        unsafe { std::mem::transmute(b + RVA_APPLY_PED_DAMAGE_PACK) };
    f(ped, pack_hash, damage, mult);
}

pub fn request_named_ptfx_asset(asset_hash: u32) {
    if !prologues_verified() || asset_hash == 0 || !has_current_script_handler() {
        return;
    }
    let b = BASE.load(Ordering::Acquire);
    let f: extern "win64" fn(u32) = unsafe { std::mem::transmute(b + RVA_REQ_NAMED_PTFX) };
    f(asset_hash);
}

pub fn has_named_ptfx_asset_loaded(asset_hash: u32) -> bool {
    if !prologues_verified() || asset_hash == 0 || !has_current_script_handler() {
        return false;
    }
    let b = BASE.load(Ordering::Acquire);
    let f: extern "win64" fn(u32) -> u8 = unsafe { std::mem::transmute(b + RVA_HAS_NAMED_PTFX) };
    f(asset_hash) != 0
}

/// Spawns a real the Xbox title non-looped PTFX effect at exact world coordinates (`0x03C2_1790` + `0x03C2_30B0`).
/// Both `pos` and `rot` are 16-byte aligned as required by `vmovaps` at `0x143C230B8`/`0x143C230ED`.
pub fn spawn_ptfx_at_coord(asset_hash: u32, effect_hash: u32, pos: Vec3, rot: Vec3, scale: f32) -> bool {
    if !prologues_verified() || asset_hash == 0 || effect_hash == 0 || !pos.is_finite() || !has_current_script_handler() {
        return false;
    }
    #[repr(C, align(16))]
    struct Vec4A([f32; 4]);
    let p4 = Vec4A([pos.x, pos.y, pos.z, 0.0]);
    let r4 = Vec4A([rot.x, rot.y, rot.z, 0.0]);
    let b = BASE.load(Ordering::Acquire);
    let use_asset: extern "win64" fn(u32) = unsafe { std::mem::transmute(b + RVA_USE_PTFX_ASSET) };
    let start_fx: extern "win64" fn(u32, *const [f32; 4], *const [f32; 4], f32, u8, u8, u8, u32) -> u8 =
        unsafe { std::mem::transmute(b + RVA_START_PTFX_NL_COORD) };
    use_asset(asset_hash);
    start_fx(effect_hash, &p4.0, &r4.0, scale, 0, 0, 0, 0) != 0
}
