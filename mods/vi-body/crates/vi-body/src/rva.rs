//! Verified the Xbox title (Xbox Series X build 1.0.2.1) RVAs, memory access helpers,
//! ped pool iteration, skeleton lookups, and 4-character identification (Mandy/Vicky/Lucia/Jason).

#![allow(dead_code)]

use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};

use body_core::CharacterSlot;

pub static BASE: AtomicUsize = AtomicUsize::new(0);
pub static TLS_INDEX: AtomicU32 = AtomicU32::new(u32::MAX);

// --- Verified detours (all prologues byte-verified against `game_scarlett_master.exe` 1.0.2.1) ---
pub const RVA_APPLY_BODYSHAPE: usize = 0x0118_2D30;
pub const RVA_APPLY_BODYSHAPE_FLOATS: usize = 0x0118_3650;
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

/// Verified 1.0.2.1 native GPU skin-overlay streaming & compositing hooks (Cellulite / Stretchmarks / Tanlines).
pub const RVA_STREAM_SKIN_OV_BATCH: usize = 0x0278_AA20;
pub const ENTRY_STREAM_SKIN_OV_BATCH: &[u8] = &[
    0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53, 0xB8, 0x48, 0x17, 0x00,
    0x00,
];

pub const RVA_COLLECT_SKIN_OVERLAYS: usize = 0x027B_EDF0;
pub const ENTRY_COLLECT_SKIN_OVERLAYS: &[u8] = &[
    0x55, 0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54, 0x56, 0x57, 0x53, 0x48, 0x81, 0xEC, 0x78,
    0x08, 0x00, 0x00,
];

pub const RVA_BUILD_SKIN_OVERLAYS: usize = 0x027B_F6C0;
pub const ENTRY_BUILD_SKIN_OVERLAYS: &[u8] = &[
    0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53, 0x48, 0x81, 0xEC, 0x78,
    0x07, 0x00, 0x00,
];

pub const RVA_COLLECT_SKIN_OVERLAYS_ALT: usize = 0x00FA_1350;
pub const ENTRY_COLLECT_SKIN_OVERLAYS_ALT: &[u8] = &[
    0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54, 0x56, 0x57, 0x53, 0x48, 0x81, 0xEC, 0x70, 0x08,
    0x00, 0x00,
];

pub const RVA_BUILD_SKIN_OVERLAYS_ALT: usize = 0x00FA_1B30;
pub const ENTRY_BUILD_SKIN_OVERLAYS_ALT: &[u8] = &[
    0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53, 0x48, 0x81, 0xEC, 0xD8,
    0x00, 0x00, 0x00,
];

/// Verified 1.0.2.1 Mode 4 GPU skin-overlay packer (`0x140AD13A0`, called from `0x140AD0C10` inside
/// `BuildSkinOvTexDesc` `0x1410D5320`) + read-only `CSkinTone` (`0x1427BE5E0`) / `CSkinBase`
/// (`0x1427BE570`) record lookups for live chromophore calibration (`0x141922500`).
pub const RVA_PACK_MODE4_OVERLAYS: usize = 0x00AD_13A0;
pub const ENTRY_PACK_MODE4_OVERLAYS: &[u8] = &[
    0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53, 0x48, 0x83, 0xEC, 0x38,
];
/// Verified 1.0.2.1 Mode 5 GPU skin-overlay packer (`0x140AD25D0`, called at `0x140AD0C84` right
/// after `PackMode4Overlays`, writes `0x5C`-byte Mode 5 records with `delta_chromo` at `+0x00..+0x0B`).
pub const RVA_PACK_MODE5_OVERLAYS: usize = 0x00AD_25D0;
pub const ENTRY_PACK_MODE5_OVERLAYS: &[u8] = &[
    0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53, 0x48, 0x81, 0xEC, 0xE8,
    0x00, 0x00, 0x00,
];
/// Verified 1.0.2.1 Mode 7 GPU skin-roughness overlay packer (`0x140AD1D90`, called from
/// `0x140AD0C10`, writes 48-byte roughness overlay record at `out_buf + (offset_packed >> 16)`).
pub const RVA_PACK_MODE7_OVERLAYS: usize = 0x00AD_1D90;
pub const ENTRY_PACK_MODE7_OVERLAYS: &[u8] = &[
    0x41, 0x57, 0x41, 0x56, 0x41, 0x54, 0x56, 0x57, 0x53, 0x48, 0x81, 0xEC, 0xC8, 0x00, 0x00, 0x00,
];
/// Verified 1.0.2.1 `CPedDecoration` / `PS_DecorationBlend` pipeline RVAs for native
/// Layer-0 head facepaint (renders cleanly under all retail makeup on both genders):
/// - `RVA_PED_DECO_STORE_PTR` (`0x08F0_2DD8`): global `CPedDecorationStore*` (`+0x0C` count, `+0x10` arr).
/// - `RVA_LOOKUP_TEXTURE_BY_HASH` (`0x04F6_6960`): thread-safe read-only texture store lookup `(u64) -> *const u32`.
/// - `RVA_COLLECT_PED_DECORATIONS` (`0x0278_EF10`): collects `(dec_hash, opacity)` pairs per worn item.
/// - `RVA_FIND_PED_DECORATION` (`0x025D_C910`): binary-searches `CPedDecoration` (`0xE0` stride) by hash.
/// - `RVA_CAN_SKIP_DECO_BAKE` (`0x00C8_E6B0`): fast-path skip check for single-decoration pass.
/// - `RVA_PED_DECO_COMPOSE` (`0x00C8_E2D0`): populates `ped_comp + 0x120` streamed decoration list.
/// - `RVA_APPLY_PED_DECORATIONS` (`0x0374_5230`): actual render compositor that builds the ped's `Entry24` deco list.
/// - `RVA_GET_ITEM_TAG_HASHES` (`0x03E4_6150`): reads tag `0xD9F1_087B` decoration hashes inside `ApplyPedDecorations`.
/// - `RVA_ENQUEUE_DECO_BAKE` (`0x025D_A200`): single bake-queue submitter (`0x158`-byte requests in `[mgr+0x08]`).
/// - `RVA_UPDATE_DECO_JOBS` (`0x0023_1120`): streams textures, validates RTs, merges layers, emits GPU jobs.
/// - `RVA_RENDER_DECORATION_BLEND` (`0x0152_98E0`): uploads `0x130`-byte GPU layers & dispatches `PS_DecorationBlend`.
pub const RVA_PED_DECO_STORE_PTR: usize = 0x08F0_2DD8;
pub const RVA_LOOKUP_TEXTURE_BY_HASH: usize = 0x04F6_6960;

pub const RVA_COLLECT_PED_DECORATIONS: usize = 0x0278_EF10;
pub const ENTRY_COLLECT_PED_DECORATIONS: &[u8] = &[
    0x55, 0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54, 0x56, 0x57, 0x53,
];

pub const RVA_FIND_PED_DECORATION: usize = 0x025D_C910;
pub const ENTRY_FIND_PED_DECORATION: &[u8] = &[0x56, 0x41, 0x89, 0xC9, 0x48, 0x89, 0xD0];

pub const RVA_CAN_SKIP_DECO_BAKE: usize = 0x00C8_E6B0;
pub const ENTRY_CAN_SKIP_DECO_BAKE: &[u8] = &[0x56, 0x57, 0x53, 0x48, 0x83, 0xEC, 0x20];

pub const RVA_PED_DECO_COMPOSE: usize = 0x00C8_E2D0;
pub const ENTRY_PED_DECO_COMPOSE: &[u8] = &[
    0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53, 0x48, 0x83, 0xEC, 0x58,
];

pub const RVA_APPLY_PED_DECORATIONS: usize = 0x0374_5230;
pub const ENTRY_APPLY_PED_DECORATIONS: &[u8] = &[
    0x55, 0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54, 0x56, 0x57, 0x53,
];

pub const RVA_GET_ITEM_TAG_HASHES: usize = 0x03E4_6150;
pub const ENTRY_GET_ITEM_TAG_HASHES: &[u8] = &[
    0x41, 0x57, 0x41, 0x56, 0x56, 0x57, 0x55, 0x53, 0x48, 0x83, 0xEC, 0x28,
];

pub const RVA_ENQUEUE_DECO_BAKE: usize = 0x025D_A200;
pub const ENTRY_ENQUEUE_DECO_BAKE: &[u8] = &[
    0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53, 0x48, 0x83, 0xEC, 0x78,
];

pub const RVA_UPDATE_DECO_JOBS: usize = 0x0023_1120;
pub const ENTRY_UPDATE_DECO_JOBS: &[u8] = &[
    0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53,
];

pub const RVA_RENDER_DECORATION_BLEND: usize = 0x0152_98E0;
pub const ENTRY_RENDER_DECORATION_BLEND: &[u8] = &[
    0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53,
];

/// Verified 1.0.2.1 per-frame ped shader instance updater (`0x1450B59F0`, updates `3b316b01` at
/// `owner + 0x20`, including native sweat at `owner + 0x8C`) + dirty-flag helper (`0x1450B6BD0`).
pub const RVA_UPDATE_PED_SHADER_INSTANCE: usize = 0x050B_59F0;
pub const ENTRY_UPDATE_PED_SHADER_INSTANCE: &[u8] = &[
    0x41, 0x57, 0x41, 0x56, 0x56, 0x57, 0x55, 0x53, 0x48, 0x81, 0xEC, 0x08, 0x01, 0x00, 0x00,
];
pub const RVA_MARK_INSTANCE_BUF_DIRTY: usize = 0x050B_6BD0;
pub const RVA_LOOKUP_SKIN_TONE_RECORD: usize = 0x027B_E5E0;
pub const RVA_LOOKUP_SKIN_BASE_RECORD: usize = 0x027B_E570;

/// Verified 1.0.2.1 strand-hair color & length resolver (`0x1453FFD00`) + color/matmap validators.
pub const RVA_RESOLVE_STRAND_HAIR: usize = 0x053F_FD00;
pub const ENTRY_RESOLVE_STRAND_HAIR: &[u8] = &[
    0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53, 0x48, 0x83, 0xEC, 0x38,
];
pub const RVA_VALIDATE_HAIR_COLOR: usize = 0x0087_4610;
pub const RVA_VALIDATE_HAIR_MATMAP: usize = 0x0053_E4C0;

/// Verified 1.0.2.1 ped variation composer (`0x142791FA0`, 19-byte RIP-free prologue) and sole
/// piece asset resolver (`0x142790680`, 14-byte RIP-free prologue, sole caller of `ResolveTex`
/// `0x14257FF60`) for player-isolated `EyeColor` (`SLOT_EYES`) and `HeadEthnicity` (`SLOT_HEADS`).
pub const RVA_COMPOSE_VARIATION: usize = 0x0279_1FA0;
pub const ENTRY_COMPOSE_VARIATION: &[u8] = &[
    0x55, 0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54, 0x56, 0x57, 0x53, 0x48, 0x81, 0xEC, 0x98,
    0x01, 0x00, 0x00,
];
pub const RVA_RESOLVE_PIECE_ASSETS: usize = 0x0279_0680;
pub const ENTRY_RESOLVE_PIECE_ASSETS: &[u8] = &[
    0x41, 0x57, 0x41, 0x56, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53, 0x48, 0x83, 0xEC, 0x50,
];
pub const RVA_ITEM_DEF_LOOKUP: usize = 0x0006_5FB0;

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
pub const RVA_GET_PED_COMP: usize = 0x00FE_83B0;
pub const RVA_IS_PED_DEAD_OR_DYING: usize = 0x04E2_3920;

/// `aiTaskTree::UpdateTask(tree, task, dt) -> i32` (`0x14044BE70`, 12-byte RIP-free prologue).
/// Used to gently hold ONLY the single targeted OBody NPC in place while browsing presets.
pub const RVA_AI_TASK_UPDATE: usize = 0x0044_BE70;
pub const ENTRY_AI_TASK_UPDATE: &[u8] =
    &[0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53];

/// Verified synchronous physics `WorldProbe` raycast primitives (1.0.2.1).
pub const RVA_WORLD_PROBE_CTOR: usize = 0x051A_E520;
pub const RVA_WORLD_PROBE_GET: usize = 0x04FE_BB80;
pub const RVA_WORLD_PROBE_SET_SE: usize = 0x051A_E4B0;
pub const RVA_WORLD_PROBE_SET_RES: usize = 0x04F6_5500;
pub const RVA_WORLD_PROBE_SUBMIT: usize = 0x0141_ABE0;
pub const WORLD_PROBE_FLAGS_MAP: u64 = 0x0004;
pub const WORLD_PROBE_TYPE_FLAGS: u64 = 0x0040_0000;

/// Verified the Xbox title `CUIAppManager` & native `generic_dynamic_list` (`0x2848_F83F`) UIApp RVAs (1.0.2.1).
pub const RVA_UIAPP_MGR_PTR: usize = 0x0999_ABD8;
pub const RVA_UIAPP_IS_ACTIVE: usize = 0x0006_E5D0;
pub const RVA_LAUNCH_UIAPP_BY_HASH_WITH_ENTRY: usize = 0x01DB_5050;
pub const RVA_REQUEST_UIAPP_TRANSITION: usize = 0x044D_0A50;
pub const RVA_UIAPP_CLOSE_BY_HASH: usize = 0x0230_8A30;
pub const RVA_UIAPP_CLOSE: usize = 0x022F_D260;
pub const RVA_PLAY_SOUND_FRONTEND: usize = 0x043D_D870;

pub const GENERIC_DYNAMIC_LIST_APP_HASH: u32 = 0x2848_F83F;
pub const PAUSE_MENU_APP_HASH: u32 = 0x01C4_6AD2;
pub const MAP_APP_HASH: u32 = 0x8646_B488;
pub const CELLPHONE_APP_HASH: u32 = 0xC44A_10D7;
pub const SHOP_MENU_APP_HASH: u32 = 0x4CE0_2008;

/// Verified Pure-C++ `rage::parStructure`, `UIDataModel`, and `rage::fwuiDynamicList` RVAs (1.0.2.1).
pub const RVA_PAR_MANAGER_PTR: usize = 0x0ABC_D240;
pub const RVA_PAR_REGISTER_STATIC: usize = 0x00C8_84B0;
pub const RVA_PAR_ATTR_BINDING_RW: usize = 0x0686_4BD0;
pub const RVA_PAR_ATTR_BINDING_RW_VTABLE: usize = 0x061B_5A60;
pub const RVA_UI_DATAMODEL_MGR_PTR: usize = 0x09E2_4DA8;
pub const RVA_CREATE_PAR_DATAMODEL_NODE: usize = 0x014E_7310;
pub const RVA_PAR_DATAMODEL_BIND: usize = 0x01B1_8240;
pub const RVA_UI_DATAMODEL_REGISTER_ROOT: usize = 0x01B1_8260;
pub const RVA_UI_DATAMODEL_BUILD_PATH: usize = 0x0038_77D0;
pub const RVA_UI_DATAMODEL_NOTIFY_PROP: usize = 0x0078_7A70;
pub const RVA_DYNAMIC_LIST_GET_PAR_STRUCT: usize = 0x058B_30C0;
pub const RVA_DYNAMIC_LIST_CTOR: usize = 0x05BD_CD10;
pub const RVA_DYNAMIC_LIST_VTABLE: usize = 0x0662_5810;
pub const RVA_PURECALL_STUB: usize = 0x05F4_0510;
pub const RVA_DYNAMIC_LIST_RESIZE: usize = 0x05BA_9AB0;
pub const RVA_DYNAMIC_LIST_SET_ELEMENT: usize = 0x0230_E370;
pub const RVA_DYNAMIC_LIST_GET_SLOT: usize = 0x0230_3950;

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
/// Universal 4-skin-tone `fr1` nude pack (`packs.rpf@123e010`): defines Light Cau (`0x1ee1_efb2`),
/// Deep Brown (`0xcda1_a082`), Olive Latina (`0x2b55_a578`), and Fair Asian (`0xf4e0_c036`).
pub const ALL_TONES_NUDE_MODEL_KEY: u64 = 0x0C33_6006_DF26_28F4;

/// `REQ_APPLY(CPed*, u32 req_id, void* cb_ok, void* cb_fail) -> u8` (`0x1427782F0`, verified 1.0.2.1).
pub const RVA_REQ_APPLY: usize = 0x0277_82F0;
pub const ENTRY_REQ_APPLY: &[u8] = &[
    0x41, 0x56, 0x56, 0x57, 0x55, 0x53, 0x48, 0x81, 0xEC, 0x80, 0x00, 0x00, 0x00,
];
/// `APPLY_OUTFIT(CPed*, const Look12*, u8 mode, ...) -> u8` (`0x142778520`, verified 1.0.2.1).
pub const RVA_APPLY_OUTFIT: usize = 0x0277_8520;
pub const ENTRY_APPLY_OUTFIT: &[u8] = &[
    0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53, 0x48, 0x81, 0xEC, 0x08,
    0x01, 0x00, 0x00,
];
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
pub const ENT_FLAGS_OFF: usize = 0x34;
pub const ENT_RIGHT_OFF: usize = 0x40;
pub const ENT_FWD_OFF: usize = 0x50;
pub const ENT_UP_OFF: usize = 0x60;
pub const ENT_POS_OFF: usize = 0x70;
pub const ENT_HANDLE_OFF: usize = 0x9C;

/// `CBaseModelInfo` / `CPedModelInfo` verified offsets (`0x1433AB076..0x1433AB0A2`, `0x144EAD9F0`).
pub const MI_KEY64_OFF: usize = 0x60;
pub const MI_SPECIES_OFF: usize = 0x264;
pub const MI_GENDER_FLAGS_OFF: usize = 0x294;
const SPECIES_HUMAN_HASH: u32 = 0xF6A7_0676;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PedGender {
    Female,
    Male,
    NonHumanoid,
}

impl PedGender {
    #[inline]
    pub fn is_female(self) -> bool {
        matches!(self, Self::Female)
    }
    #[inline]
    pub fn is_male(self) -> bool {
        matches!(self, Self::Male)
    }
}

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

const SECTOR_SIZE: f32 = 32.0;

/// Unpacks RAGE 9's 16-byte sector world position (`x + sx*32, y + sy*32, z`, verified live in VISF).
#[inline]
pub fn unpack_world_pos(raw: [u32; 4]) -> Vec3 {
    let lx = f32::from_bits(raw[0]);
    let ly = f32::from_bits(raw[1]);
    let z = f32::from_bits(raw[2]);
    let sx = (raw[3] & 0xFFFF) as i16 as f32;
    let sy = (raw[3] >> 16) as i16 as f32;
    Vec3::new(lx + sx * SECTOR_SIZE, ly + sy * SECTOR_SIZE, z)
}

#[inline]
pub fn pack_world_pos(v: Vec3) -> [u32; 4] {
    let sx = (v.x / SECTOR_SIZE).floor() as i32;
    let sy = (v.y / SECTOR_SIZE).floor() as i32;
    let lx = v.x - (sx as f32) * SECTOR_SIZE;
    let ly = v.y - (sy as f32) * SECTOR_SIZE;
    let packed_sec = ((sx as i16 as u16) as u32) | (((sy as i16 as u16) as u32) << 16);
    [lx.to_bits(), ly.to_bits(), v.z.to_bits(), packed_sec]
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

/// Calls `GetEntityBonePosition(ent, tag, &mut out) -> u8` (`0x140AAA700`).
pub fn entity_bone_world_pos(ent: usize, tag: u32) -> Option<Vec3> {
    let b = base();
    if b == 0 || !is_valid_ptr(ent) {
        return None;
    }
    #[repr(align(16))]
    struct Aligned4([f32; 4]);
    let mut out = Aligned4([0.0; 4]);
    let f: unsafe extern "system" fn(usize, u32, *mut [f32; 4]) -> u8 =
        unsafe { std::mem::transmute(b + RVA_GET_ENTITY_BONE_POS) };
    let ok = unsafe { f(ent, tag, &mut out.0) };
    (ok != 0 && out.0[0].is_finite() && out.0[1].is_finite() && out.0[2].is_finite())
        .then_some(Vec3::new(out.0[0], out.0[1], out.0[2]))
}

/// Returns the ped's `CPedModelInfo` 64-bit model key (`[CBaseModelInfo + 0x60]`).
pub fn ped_model_key64(ped: usize) -> Option<u64> {
    let mi = unsafe { rd::<usize>(ped + ENT_MODEL_INFO_OFF)? };
    if !is_valid_ptr(mi) {
        return None;
    }
    unsafe { rd::<u64>(mi + MI_KEY64_OFF) }.filter(|&k| k != 0)
}

/// Classifies any live `CPed*` using the game's exact verified `CPedModelInfo` checks
/// (`0x1433AB076..0x1433AB0A2` & `0x144EAD9F0`):
/// - `[mi + 0x264]` (`species`): `0` or `0xF6A7_0676` = human, anything else = animal/non-human.
/// - `[mi + 0x294]` bit 2 (`0x04`): `0` = Female (`0x6D15_5A1B`), `1` = Male (`0x1C2B_2213`).
pub fn ped_gender(ped: usize) -> PedGender {
    let Some(mi) = (unsafe { rd::<usize>(ped + ENT_MODEL_INFO_OFF) }).filter(|&p| is_valid_ptr(p)) else {
        return PedGender::NonHumanoid;
    };
    let species = unsafe { rd::<u32>(mi + MI_SPECIES_OFF) }.unwrap_or(1);
    if species != 0 && species != SPECIES_HUMAN_HASH {
        return PedGender::NonHumanoid;
    }
    let flags = unsafe { rd::<u8>(mi + MI_GENDER_FLAGS_OFF) }.unwrap_or(0);
    if (flags & 0x04) != 0 {
        PedGender::Male
    } else {
        PedGender::Female
    }
}

#[inline]
pub fn entity_is_visible(ent: usize) -> bool {
    is_valid_ptr(ent) && (unsafe { rd::<u32>(ent + ENT_FLAGS_OFF) }.unwrap_or(0) & 1) != 0
}

pub fn is_ped_dead_or_dying(ped: usize) -> bool {
    let b = base();
    if b == 0 || !is_valid_ptr(ped) {
        return true;
    }
    let Some(handle) = (unsafe { rd::<u32>(ped + ENT_HANDLE_OFF) }) else {
        return true;
    };
    let f: unsafe extern "system" fn(u32) -> u8 =
        unsafe { std::mem::transmute(b + RVA_IS_PED_DEAD_OR_DYING) };
    unsafe { f(handle) != 0 }
}

/// Resolves a live ped's `CPedVariation` / `ped_cloth_comp` pointer (`0x140FE83B0`, slot `+7`).
pub fn get_ped_cloth_comp(ped: usize) -> Option<usize> {
    let b = base();
    if b == 0 || !is_valid_ptr(ped) {
        return None;
    }
    let handle = unsafe { rd::<u32>(ped + ENT_HANDLE_OFF)? };
    let f: unsafe extern "system" fn(u32) -> usize =
        unsafe { std::mem::transmute(b + RVA_GET_PED_COMP) };
    let comp = unsafe { f(handle) };
    is_valid_ptr(comp).then_some(comp)
}

/// Verifies a previously captured `(ped, handle)` is still live in `RVA_PED_POOL`.
pub fn is_ped_handle_live(ped: usize, expected_handle: u32) -> bool {
    let b = base();
    if b == 0 || !is_valid_ptr(ped) {
        return false;
    }
    unsafe {
        let Some(pool) = rd::<usize>(b + RVA_PED_POOL) else { return false };
        let (Some(items), Some(stride), Some(count), Some(gen_ptr), Some(mask)) = (
            rd::<usize>(pool),
            rd::<u32>(pool + 8),
            rd::<u32>(pool + 0x0C),
            rd::<usize>(pool + 0x28),
            rd::<u32>(pool + 0x30),
        ) else {
            return false;
        };
        if !is_valid_ptr(items) || !is_valid_ptr(gen_ptr) || stride == 0 || ped < items {
            return false;
        }
        let off = ped - items;
        if off % (stride as usize) != 0 {
            return false;
        }
        let idx = off / (stride as usize);
        if idx >= (count as usize) {
            return false;
        }
        let Some(g) = rd::<u32>(gen_ptr + idx * 4) else { return false };
        (mask & !g) == 0
            && rd::<u8>(ped + ENT_KIND_OFF) == Some(3)
            && rd::<u32>(ped + ENT_HANDLE_OFF) == Some(expected_handle)
    }
}

/// Synchronous `WorldProbe` raycast against static map/wall geometry (`WORLD_PROBE_FLAGS_MAP = 0x4`).
/// Returns `true` if no static wall blocks the segment `start -> end`.
pub fn has_line_of_sight(start: Vec3, end: Vec3) -> bool {
    let b = base();
    if b == 0
        || !start.x.is_finite()
        || !start.y.is_finite()
        || !start.z.is_finite()
        || !end.x.is_finite()
        || !end.y.is_finite()
        || !end.z.is_finite()
    {
        return true;
    }
    #[repr(C, align(16))]
    struct ProbeDesc([u8; 0x520]);
    #[repr(C, align(16))]
    struct ProbeHit([u8; 0x40]);
    #[repr(C, align(16))]
    struct AlignedVec4([f32; 4]);

    let mut desc = ProbeDesc([0u8; 0x520]);
    let mut hit = ProbeHit([0u8; 0x40]);
    let s4 = AlignedVec4([start.x, start.y, start.z, 0.0]);
    let e4 = AlignedVec4([end.x, end.y, end.z, 0.0]);

    let ctor: unsafe extern "system" fn(*mut u8) = unsafe { std::mem::transmute(b + RVA_WORLD_PROBE_CTOR) };
    let get_probe: unsafe extern "system" fn(*mut u8) -> *mut u8 =
        unsafe { std::mem::transmute(b + RVA_WORLD_PROBE_GET) };
    let set_se: unsafe extern "system" fn(*mut u8, *const AlignedVec4, *const AlignedVec4) =
        unsafe { std::mem::transmute(b + RVA_WORLD_PROBE_SET_SE) };
    let set_res: unsafe extern "system" fn(*mut u8, *mut u8, u32, u32) =
        unsafe { std::mem::transmute(b + RVA_WORLD_PROBE_SET_RES) };
    let submit: unsafe extern "system" fn(*mut u8, u64, u64, u64) -> i32 =
        unsafe { std::mem::transmute(b + RVA_WORLD_PROBE_SUBMIT) };

    unsafe {
        std::ptr::write_unaligned(hit.0.as_mut_ptr().add(0x20) as *mut u64, 0xFFFF_FFFF_0000_0000u64);
        std::ptr::write_unaligned(hit.0.as_mut_ptr().add(0x28) as *mut u16, 0xFFFFu16);
        ctor(desc.0.as_mut_ptr());
        let probe = get_probe(desc.0.as_mut_ptr());
        set_se(probe, &s4, &e4);
        set_res(probe, hit.0.as_mut_ptr(), 1, 0);
        let hits = submit(desc.0.as_mut_ptr(), WORLD_PROBE_FLAGS_MAP, WORLD_PROBE_TYPE_FLAGS, 0);
        hits == 0
    }
}

/// Checks whether a the Xbox title native `UIApp` (`app_hash`) is currently active (`0x14006E5D0`).
pub fn is_uiapp_active(app_hash: u32) -> bool {
    let b = base();
    if b == 0 {
        return false;
    }
    let Some(mgr) = (unsafe { rd::<usize>(b + RVA_UIAPP_MGR_PTR) }).filter(|&p| is_valid_ptr(p)) else {
        return false;
    };
    let entries = unsafe { rd::<usize>(mgr + 0x20) }.unwrap_or(0);
    let count = unsafe { rd::<u16>(mgr + 0x28) }.unwrap_or(0);
    if !is_valid_ptr(entries) || count == 0 {
        return false;
    }
    let f: unsafe extern "system" fn(usize, u16, u32) -> u8 =
        unsafe { std::mem::transmute(b + RVA_UIAPP_IS_ACTIVE) };
    unsafe { f(entries, count, app_hash) != 0 }
}

/// Finds a registered `UIApp*` inside `g_UIAppMgr`'s sorted array (`+0x20`, stride 16: `{u32 hash, u32 pad, usize ptr}`).
pub fn find_uiapp_ptr(app_hash: u32) -> Option<usize> {
    let b = base();
    if b == 0 {
        return None;
    }
    let mgr = unsafe { rd::<usize>(b + RVA_UIAPP_MGR_PTR)? };
    if !is_valid_ptr(mgr) {
        return None;
    }
    let entries = unsafe { rd::<usize>(mgr + 0x20)? };
    let count = unsafe { rd::<u16>(mgr + 0x28)? } as usize;
    if !is_valid_ptr(entries) || count == 0 || count > 256 {
        return None;
    }
    for i in 0..count {
        let h = unsafe { rd::<u32>(entries + i * 16)? };
        if h == app_hash {
            let ptr = unsafe { rd::<usize>(entries + i * 16 + 8)? };
            return is_valid_ptr(ptr).then_some(ptr);
        }
    }
    None
}

/// Launches a native in-game `UIApp` via `UIAPPS::LAUNCH_UIAPP_BY_HASH_WITH_ENTRY` (`0x141DB5050`).
pub fn launch_uiapp(app_hash: u32, entry_hash: u32) -> u32 {
    let b = base();
    if b == 0 {
        return 3;
    }
    let f: unsafe extern "system" fn(u32, u32) -> u32 =
        unsafe { std::mem::transmute(b + RVA_LAUNCH_UIAPP_BY_HASH_WITH_ENTRY) };
    unsafe { f(app_hash, entry_hash) }
}

/// Requests a state transition on an active `UIApp` (`0x1444D0A50`).
pub fn request_uiapp_transition(app_hash: u32, trans_hash: u32) -> bool {
    let b = base();
    if b == 0 {
        return false;
    }
    let f: unsafe extern "system" fn(u32, u32) -> u8 =
        unsafe { std::mem::transmute(b + RVA_REQUEST_UIAPP_TRANSITION) };
    unsafe { f(app_hash, trans_hash) != 0 }
}

/// Reads a `UIApp`'s live state byte (`[app + 0x3A]`: `1` = closed/idle, `2` = active, `3` = transitioning).
pub fn uiapp_state(app_hash: u32) -> Option<u8> {
    let app = find_uiapp_ptr(app_hash)?;
    unsafe { rd::<u8>(app + 0x3A) }
}

/// Thread-safe Rockstar `UIAppMgr::CloseAllAppsExcept(mgr, exempt_hash, immediate, force)` (`0x142308A30`).
/// Passing `exempt_hash = 0` closes ALL active UIApps (including `generic_dynamic_list`) safely on the UI thread.
pub fn close_all_uiapps_except(exempt_hash: u32, immediate: bool, force: bool) -> bool {
    let b = base();
    if b == 0 {
        return false;
    }
    let Some(mgr) = (unsafe { rd::<usize>(b + RVA_UIAPP_MGR_PTR) }).filter(|&p| is_valid_ptr(p)) else {
        return false;
    };
    let f: unsafe extern "win64" fn(usize, u32, u8, u8) =
        unsafe { std::mem::transmute(b + RVA_UIAPP_CLOSE_BY_HASH) };
    unsafe { f(mgr, exempt_hash, u8::from(immediate), u8::from(force)) };
    true
}

/// Closes a native in-game `UIApp` cleanly: first tries `REQUEST_UIAPP_TRANSITION_BY_HASH(app_hash, back)`,
/// and falls back to `UIAppMgr::CloseAllAppsExcept(mgr, 0, immediate=1, force=1)` if transition fails.
pub fn close_uiapp(app_hash: u32) -> bool {
    const TRANS_BACK: u32 = 0x3741_8674;
    if request_uiapp_transition(app_hash, TRANS_BACK) {
        return true;
    }
    close_all_uiapps_except(0, true, true)
}

/// Plays a native in-game frontend UI sound (`0x1443DD870`).
pub fn play_sound_frontend(sound_hash: u32, soundset: &'static std::ffi::CStr) {
    let b = base();
    if b == 0 {
        return;
    }
    let f: unsafe extern "system" fn(u32, *const i8, u32) =
        unsafe { std::mem::transmute(b + RVA_PLAY_SOUND_FRONTEND) };
    unsafe { f(sound_hash, soundset.as_ptr(), 0) };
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

/// Streams Lucia's shared `fr1` genitals + Mandy-tone (`@3a60010`) + universal 4-skin-tone
/// (`@123e010`) nude packs onto an ambient / stripper / Pester female ped's model number.
/// Must ONLY be called on the main-thread streaming-safe window (`RVA_EVERY_FRAME_STREAM`).
pub fn preload_ambient_female_nude_packs(target_ped: usize) {
    let b = base();
    if b == 0 {
        return;
    }
    unsafe {
        if std::slice::from_raw_parts((b + RVA_DEFAULT_LOOK) as *const u8, ENTRY_DEFAULT_LOOK.len())
            != ENTRY_DEFAULT_LOOK
            || std::slice::from_raw_parts((b + RVA_LOAD_LOOK) as *const u8, ENTRY_LOAD_LOOK.len())
                != ENTRY_LOAD_LOOK
        {
            return;
        }
    }
    let Some(target_num) = ped_model_number(target_ped) else {
        return;
    };
    unsafe {
        let default_look: extern "win64" fn(*mut u8, u32, u32) =
            std::mem::transmute(b + RVA_DEFAULT_LOOK);
        let load_look: extern "win64" fn(*mut u8, u32, *const u8, u8) =
            std::mem::transmute(b + RVA_LOAD_LOOK);

        let stream_pack = |label: &str, key: u64, max_looks: usize| {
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
                if pack_num != target_num {
                    let out_p: &'static mut [u8; 0x40] = Box::leak(Box::new([0u8; 0x40]));
                    load_look(out_p.as_mut_ptr(), pack_num, kept.as_ptr(), 1);
                }
                count += 1;
            }
            tracing::info!(
                "vi_body [obody/naked]: requested {label} ({count} looks) stream onto pack={pack_num} & target={target_num}"
            );
        };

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
        }
        stream_pack("Mandy-tone nude pack (packs.rpf@3a60010)", MANDY_TONE_MODEL_KEY, 64);
        stream_pack("all-tones fr1 (packs.rpf@123e010)", ALL_TONES_NUDE_MODEL_KEY, 16);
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

/// Walks the verified the Xbox title ped pool (`0x14ABB6918`) and calls `f(ped, handle, pos, model_key, gender, story_slot)`
/// for every live humanoid `CPed` (player, story NPCs, strippers, and ambient street/beach NPCs).
pub fn for_each_live_human_ped<F: FnMut(usize, u32, Vec3, u64, PedGender, Option<CharacterSlot>)>(mut f: F) {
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
            let gender = ped_gender(ped);
            if matches!(gender, PedGender::NonHumanoid) {
                continue;
            }
            let handle = rd::<u32>(ped + ENT_HANDLE_OFF).unwrap_or(0);
            let model_key = ped_model_key64(ped).unwrap_or(0);
            let slot = identify_ped(ped);
            if let Some(pos) = entity_world_pos(ped) {
                f(ped, handle, pos, model_key, gender, slot);
            }
        }
    }
}

/// Walks the verified the Xbox title ped pool (`0x14ABB6918`) and calls `f(ped, pos, slot)` for every live
/// Mandy, Vicky, Lucia, or Jason ped (including the player).
pub fn for_each_tracked_ped<F: FnMut(usize, Vec3, CharacterSlot)>(mut f: F) {
    for_each_live_human_ped(|ped, _, pos, _, _, slot| {
        if let Some(s) = slot {
            f(ped, pos, s);
        }
    });
}

/// Posts a native in-game Type 1 on-screen feed toast (`0x14225C6F0`, exact VISF-verified ABI).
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
