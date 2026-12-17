//! Verified GTA VI (`game_scarlett_master.exe` 1.0.2.1) RVAs, prologue guards, safe memory
//! readers, Lucia / female-swap detection, native `STREAMING` + `TASK_SCRIPTED_ANIMATION` wrappers,
//! `crSkeleton` helpers, and UIApp checks.

#![allow(dead_code)]

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use crate::math::{Vec3, unpack_world_pos};

pub static BASE: AtomicUsize = AtomicUsize::new(0);
static PROLOGUES_OK: AtomicBool = AtomicBool::new(false);

#[inline]
pub fn base() -> usize {
    BASE.load(Ordering::Acquire)
}

#[inline]
pub fn prologues_verified() -> bool {
    PROLOGUES_OK.load(Ordering::Acquire)
}

#[inline]
pub fn is_valid_ptr(p: usize) -> bool {
    p >= 0x1_0000 && p < 0x0000_7FFF_FFFF_0000
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetCurrentProcess() -> isize;
    fn ReadProcessMemory(
        process: isize,
        address: *const u8,
        buffer: *mut u8,
        size: usize,
        read: *mut usize,
    ) -> i32;
}

/// Safe memory read via `ReadProcessMemory` so a stale/GC-moved script pointer returns `None` instead of faulting.
pub fn read_safe<T: Copy + Default>(at: usize) -> Option<T> {
    if !is_valid_ptr(at) {
        return None;
    }
    let mut v = T::default();
    let mut got = 0usize;
    let ok = unsafe {
        ReadProcessMemory(
            GetCurrentProcess(),
            at as *const u8,
            (&mut v as *mut T).cast::<u8>(),
            std::mem::size_of::<T>(),
            &mut got,
        )
    };
    (ok != 0 && got == std::mem::size_of::<T>()).then_some(v)
}

#[inline]
pub unsafe fn rd<T: Copy>(addr: usize) -> Option<T> {
    if !is_valid_ptr(addr) {
        return None;
    }
    Some(unsafe { std::ptr::read_unaligned(addr as *const T) })
}

#[inline]
pub unsafe fn wr<T: Copy>(addr: usize, val: T) {
    if is_valid_ptr(addr) {
        unsafe { std::ptr::write_unaligned(addr as *mut T, val) };
    }
}

#[inline]
pub fn check_bytes_or_hooked(addr: usize, expected: &[u8]) -> bool {
    if !is_valid_ptr(addr) || expected.is_empty() {
        return false;
    }
    let cur = unsafe { std::slice::from_raw_parts(addr as *const u8, expected.len()) };
    cur == expected
        || cur[0] == 0xE9
        || (cur.len() >= 6 && cur[0..6] == [0xFF, 0x25, 0, 0, 0, 0])
}

// ============================================================================
// Core Locks & Script Thread Tick
// ============================================================================

pub const RVA_LOCK: usize = 0x0000_4B40;
pub const RVA_UNLOCK: usize = 0x04D9_DAB0;
pub const ENTRY_UNLOCK: &[u8] = &[0x48, 0x8B, 0x01, 0xFF, 0x49, 0x10];
pub const RVA_NATIVES_LOCK: usize = 0x0AAD_44E0;

// ============================================================================
// Entities, Player & Protagonist Detection
// ============================================================================

pub const RVA_PLAYER_PED: usize = 0x0AB5_6E38;
pub const RVA_PED_POOL: usize = 0x0ABB_6918;
pub const RVA_VEHICLE_POOL: usize = 0x0ABB_E8C8;

pub const ENT_MODEL_INFO_OFF: usize = 0x20;
pub const ENT_KIND_OFF: usize = 0x30;
pub const ENT_RIGHT_OFF: usize = 0x40;
pub const ENT_FWD_OFF: usize = 0x50;
pub const ENT_UP_OFF: usize = 0x60;
pub const ENT_POS_OFF: usize = 0x70;
pub const ENT_HANDLE_OFF: usize = 0x9C;

pub const LUCIA_MODEL_KEY: u64 = 0x6B13_B6B4_3F95_9856;
pub const JASON_MODEL_KEY: u64 = 0xFBF1_DAE4_1545_B75D;
pub const MANDY_MODEL_KEY: u64 = 0x9546_0BFD_B390_7738;
pub const VICKI_MODEL_KEY: u64 = 0x6307_3D1E_E4A0_783A;

/// `BM_L_Breast` bone tag present on female (`fr1`) skeletons, absent on male (`mr1`) skeletons.
pub const BM_L_BREAST_TAG: u32 = 0xDD55_D570;

pub const RVA_IS_PED_DEAD_OR_DYING: usize = 0x04E2_3920;
pub const RVA_GET_PED_VEHICLE: usize = 0x04DD_7510;
pub const RVA_ENTITY_TO_REF16: usize = 0x002A_6520;
pub const ENTRY_ENTITY_TO_REF16: &[u8] = &[0x41, 0x56, 0x56, 0x57, 0x53, 0x48, 0x83, 0xEC, 0x38];
pub const RVA_FREEZE_ENTITY: usize = 0x03C3_2630;
pub const ENTRY_FREEZE_ENTITY: &[u8] = &[0x41, 0x56, 0x56, 0x57, 0x55, 0x53, 0x48, 0x83, 0xEC, 0x30];

// ============================================================================
// Native Animation Streaming & Task Execution (`anim.rpf`)
// ============================================================================

pub const RVA_GET_CURRENT_SCRIPT_HANDLER: usize = 0x00A5_4D90;
pub const ENTRY_GET_CURRENT_SCRIPT_HANDLER: &[u8] =
    &[0x56, 0x48, 0x83, 0xEC, 0x30, 0x48, 0x8D, 0x74, 0x24, 0x2C];
pub const RVA_DOES_ANIM_DICT_EXIST: usize = 0x0446_D550;
pub const ENTRY_DOES_ANIM_DICT_EXIST: &[u8] =
    &[0x56, 0x48, 0x83, 0xEC, 0x30, 0x85, 0xC9, 0x74, 0x5E, 0x48];
pub const RVA_REQUEST_ANIM_DICT: usize = 0x0446_BE10;
pub const ENTRY_REQUEST_ANIM_DICT: &[u8] =
    &[0x56, 0x57, 0x48, 0x83, 0xEC, 0x68, 0x85, 0xC9, 0x0F, 0x84];
pub const RVA_HAS_ANIM_DICT_LOADED: usize = 0x0446_CCC0;
pub const ENTRY_HAS_ANIM_DICT_LOADED: &[u8] =
    &[0x56, 0x57, 0x48, 0x83, 0xEC, 0x28, 0x85, 0xC9, 0x0F, 0x84];
pub const RVA_REMOVE_ANIM_DICT: usize = 0x0446_C130;
pub const ENTRY_REMOVE_ANIM_DICT: &[u8] =
    &[0x56, 0x48, 0x83, 0xEC, 0x30, 0x85, 0xC9, 0x0F, 0x84, 0x8B];
pub const RVA_GET_ANIM_CLIP: usize = 0x0139_6220;
pub const ENTRY_GET_ANIM_CLIP: &[u8] =
    &[0x41, 0x56, 0x56, 0x57, 0x55, 0x53, 0x48, 0x83, 0xEC, 0x40];
pub const RVA_TASK_SCRIPTED_ANIM: usize = 0x044F_2930;
pub const ENTRY_TASK_SCRIPTED_ANIM: &[u8] =
    &[0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54, 0x56, 0x57];
pub const RVA_STOP_ANIM_TASK: usize = 0x044E_C5A0;
pub const ENTRY_STOP_ANIM_TASK: &[u8] =
    &[0x41, 0x57, 0x41, 0x56, 0x56, 0x57, 0x53, 0x48, 0x83, 0xEC, 0x60];
pub const RVA_CLEAR_PED_TASKS: usize = 0x044F_75D0;
pub const ENTRY_CLEAR_PED_TASKS: &[u8] =
    &[0x56, 0x48, 0x83, 0xEC, 0x20, 0x48, 0x85, 0xC9, 0x74, 0x3E, 0x48, 0x89];
pub const RVA_CLEAR_PED_TASKS_IMM_REAL: usize = 0x01C9_7670;
pub const ENTRY_CLEAR_PED_TASKS_IMM_REAL: &[u8] =
    &[0x56, 0x53, 0x48, 0x83, 0xEC, 0x38, 0x48, 0x8B, 0x01, 0x48, 0x8B, 0x49];

// ============================================================================
// Skeleton, Expressions & Solo `.panim` Driver RVAs
// ============================================================================

pub const RVA_GET_ENTITY_SKELETON: usize = 0x04E2_58A0;
pub const RVA_GET_BONE_IDX_FROM_TAG: usize = 0x0007_46E0;
pub const RVA_CR_SKELETON_UPDATE: usize = 0x04DA_4DB0;
pub const ENTRY_CR_SKELETON_UPDATE: &[u8] = &[0x56, 0x57, 0x48, 0x83, 0xEC, 0x28];
pub const RVA_CR_SKELETON_POSE_UPDATE: usize = 0x04DA_5740;
pub const ENTRY_CR_SKELETON_POSE_UPDATE: &[u8] =
    &[0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53];
pub const RVA_COMPUTE_BONE_OBJ: usize = 0x04DA_5AE0;
pub const ENTRY_COMPUTE_BONE_OBJ: &[u8] = &[0x56, 0x57, 0x48, 0x81, 0xEC, 0xA8, 0x00, 0x00, 0x00];
pub const RVA_CR_EXPR_PROCESS_ALL: usize = 0x0011_B580;
pub const ENTRY_CR_EXPR_PROCESS_ALL: &[u8] = &[
    0x55, 0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54, 0x56, 0x57, 0x53, 0x48, 0x83, 0xEC, 0x78,
];

// Strand Hair (`smhGroomInstance`) & Secondary Motion (`SecMo`) RVAs
// Verified in `mods/intimacy/src/rva.rs` against `game_scarlett_master.exe` 1.0.2.1.
pub const RVA_SMH_UPDATE_BBOX: usize = 0x04ED_DD90;
pub const ENTRY_SMH_UPDATE_BBOX: &[u8] = &[
    0x41, 0x57, 0x41, 0x56, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53, 0x48, 0x81, 0xEC, 0x90, 0x00, 0x00, 0x00,
];
pub const RVA_SMH_PACK_BBOX: usize = 0x04ED_E010;
pub const ENTRY_SMH_PACK_BBOX: &[u8] = &[
    0xC5, 0xF8, 0x28, 0x02, 0xC5, 0xE8, 0x57, 0xD2, 0xC4, 0xC1, 0x78, 0x28, 0x08,
];
pub const RVA_SMH_COMPUTE_BBOX: usize = 0x04ED_E150;
pub const ENTRY_SMH_COMPUTE_BBOX: &[u8] = &[
    0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53,
];
pub const RVA_SMH_BUILD_SIM_DISPATCH: usize = 0x051F_C540;
pub const ENTRY_SMH_BUILD_SIM_DISPATCH: &[u8] = &[
    0x41, 0x57, 0x41, 0x56, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53, 0x48, 0x83, 0xEC, 0x60,
];
pub const RVA_SECMO_SYNC_NODE_FLAGS: usize = 0x02BA_5D80;
pub const ENTRY_SECMO_SYNC_NODE_FLAGS: &[u8] = &[
    0x56, 0x57, 0x53, 0x48, 0x83, 0xEC, 0x30, 0x48, 0x89, 0xCF, 0x48, 0x89, 0xD6, 0x48, 0x8B, 0x4A, 0x40,
];
pub const RVA_SECMO_INIT_NODE_FLAGS: usize = 0x02BA_64C0;
pub const ENTRY_SECMO_INIT_NODE_FLAGS: &[u8] = &[
    0x56, 0x57, 0x55, 0x53, 0x48, 0x83, 0xEC, 0x28, 0x48, 0x8B, 0x19, 0x48, 0x89, 0xD6,
];
pub const RVA_ANIM_DIR_UPDATE_MOTION: usize = 0x04EE_CDC0;
pub const ENTRY_ANIM_DIR_UPDATE_MOTION: &[u8] = &[
    0x41, 0x56, 0x56, 0x57, 0x53, 0x48, 0x83, 0xEC, 0x78,
];
pub const RVA_SECMO_COMP_TYPE: usize = 0x0AB8_3D80;

// ============================================================================
// Native UI, Wheel, Input & Prompts
// ============================================================================

pub const RVA_TEXT_LOOKUP: usize = 0x0375_D280;
pub const ENTRY_TEXT_LOOKUP: &[u8] = &[
    0x56, 0x57, 0x53, 0x48, 0x83, 0xEC, 0x40, 0x45, 0x31, 0xC9, 0x31, 0xF6,
];
pub const RVA_UI_EVENT: usize = 0x056B_6B10;
pub const ENTRY_UI_EVENT: &[u8] = &[0x41, 0x56, 0x56, 0x57, 0x53];
pub const RVA_UI_REPLY: usize = 0x0230_C540;
pub const ENTRY_UI_REPLY: &[u8] = &[0x56, 0x57, 0x53, 0x48, 0x83, 0xEC, 0x40];
pub const RVA_UI_REFRESH_FIELD: usize = 0x044D_1200;
pub const ENTRY_UI_REFRESH_FIELD: &[u8] = &[0x56, 0x57, 0x48, 0x83, 0xEC, 0x28, 0x48, 0x89];
pub const RVA_UI_REFRESH_OBJECT: usize = 0x044D_11D0;
pub const ENTRY_UI_REFRESH_OBJECT: &[u8] = &[0x56, 0x57, 0x48, 0x83, 0xEC, 0x28, 0x48, 0x89];
pub const RVA_UI_PUSH_EVENT: usize = 0x01B9_6760;
pub const ENTRY_UI_PUSH_EVENT: &[u8] = &[0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54];
pub const RVA_PAD_SET_BUTTON: usize = 0x0439_EEB0;
pub const ENTRY_PAD_SET_BUTTON: &[u8] = &[0xB8, 0x01, 0x00, 0x00, 0x00, 0xC4, 0xE2, 0x69, 0xF7, 0xC0];
pub const RVA_UITEXT_REFRESH: usize = 0x00B8_51E0;
pub const ENTRY_UITEXT_REFRESH: &[u8] = &[0x56, 0x48, 0x83, 0xEC, 0x20, 0x48, 0x89, 0xCE];
pub const RVA_WIDGET_SET_VISIBLE: usize = 0x00B8_44A0;
pub const ENTRY_WIDGET_SET_VISIBLE: &[u8] = &[
    0x56, 0x48, 0x83, 0xEC, 0x20, 0x38, 0x91, 0x54, 0x01, 0x00, 0x00,
];
pub const RVA_WIDGET_SET_ALPHA: usize = 0x0194_F690;
pub const ENTRY_WIDGET_SET_ALPHA: &[u8] = &[
    0x56, 0x48, 0x83, 0xEC, 0x20, 0x38, 0x91, 0x57, 0x01, 0x00, 0x00,
];
pub const RVA_WIDGET_APPLY_STYLE: usize = 0x0066_9EF0;
pub const ENTRY_WIDGET_APPLY_STYLE: &[u8] = &[
    0x56, 0x53, 0x48, 0x83, 0xEC, 0x28, 0x89, 0xD3, 0x48, 0x89, 0xCE,
];
pub const RVA_WIDGET_INVALIDATE: usize = 0x0076_C100;
pub const ENTRY_WIDGET_INVALIDATE: &[u8] = &[
    0x56, 0x57, 0x53, 0x48, 0x83, 0xEC, 0x20, 0x8B, 0x81, 0x4C, 0x01, 0x00, 0x00,
];
// Verified native UI widget clone/insert helpers (identical to `bbc-mods/src/pause_entries.rs`).
pub const RVA_AS_CONTAINER: usize = 0x0059_3240;
pub const RVA_CLONE_REGISTRY: usize = 0x0697_35F0;
pub const RVA_DEEP_CLONE: usize = 0x019D_49E0;
pub const RVA_INIT_WIDGET: usize = 0x0195_C2C0;
pub const RVA_ASSIGN_UNIQUE_ID: usize = 0x0066_BD60;
pub const RVA_INSERT_CHILD: usize = 0x0199_8580;
pub const RVA_DESTROY_WIDGET: usize = 0x006B_9A90;
pub const VT_TEXT: usize = 0x061A_2C90;
pub const VT_TRAPEZOID: usize = 0x061A_3690;
pub const VT_PANEL: usize = 0x0631_0470;

pub const RVA_UI_FRONTEND_ACTIVE: usize = 0x0984_8C01;
pub const RVA_USER_PAUSE: usize = 0x0ABB_E2E0;
pub const RVA_UIAPP_MGR_PTR: usize = 0x0999_ABD8;
pub const RVA_UIAPP_IS_ACTIVE: usize = 0x0006_E5D0;
pub const PAUSE_MENU_APP_HASH: u32 = 0x01C4_6AD2;
pub const MAP_APP_HASH: u32 = 0x8646_B488;
pub const CELLPHONE_APP_HASH: u32 = 0xC44A_10D7;
pub const SHOP_MENU_APP_HASH: u32 = 0x4CE0_2008;
pub const GENERIC_DYNAMIC_LIST_APP_HASH: u32 = 0x2848_F83F;

// Scaleform RawImage icons (verified in `custom-radio/src/icons.rs` + binary disassembly of `0x03E4_2300`)
pub const RVA_TILED_TEX_STREAM_REQ: usize = 0x03E4_2300;
pub const ENTRY_TILED_TEX_STREAM_REQ: &[u8] = &[
    0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53, 0x48, 0x83, 0xEC, 0x58,
];
pub const RVA_FIND_TILED_TEX: usize = 0x04F6_6960;
pub const ENTRY_FIND_TILED_TEX: &[u8] = &[0x56, 0x48, 0x83, 0xEC, 0x20];
pub const RVA_LOAD_TILED_IMAGE: usize = 0x0403_7A10;
pub const ENTRY_LOAD_TILED_IMAGE: &[u8] = &[
    0x41, 0x56, 0x56, 0x57, 0x53, 0x48, 0x83, 0xEC, 0x58, 0x48, 0x89, 0xCF, 0x4C, 0x89, 0xC1,
];
pub const RVA_RAW_IMAGE_CREATE: usize = 0x0455_94F0;
pub const ENTRY_RAW_IMAGE_CREATE: &[u8] = &[
    0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53, 0x48, 0x83, 0xEC, 0x48,
];

// ============================================================================
// Startup Verification
// ============================================================================

pub fn verify_prologues(b: usize) -> bool {
    let checks: &[(&str, usize, &[u8])] = &[
        ("Unlock", RVA_UNLOCK, ENTRY_UNLOCK),
        ("EntityToRef16", RVA_ENTITY_TO_REF16, ENTRY_ENTITY_TO_REF16),
        ("FreezeEntity", RVA_FREEZE_ENTITY, ENTRY_FREEZE_ENTITY),
        ("GetScriptHandler", RVA_GET_CURRENT_SCRIPT_HANDLER, ENTRY_GET_CURRENT_SCRIPT_HANDLER),
        ("DoesAnimDictExist", RVA_DOES_ANIM_DICT_EXIST, ENTRY_DOES_ANIM_DICT_EXIST),
        ("RequestAnimDict", RVA_REQUEST_ANIM_DICT, ENTRY_REQUEST_ANIM_DICT),
        ("HasAnimDictLoaded", RVA_HAS_ANIM_DICT_LOADED, ENTRY_HAS_ANIM_DICT_LOADED),
        ("GetAnimClip", RVA_GET_ANIM_CLIP, ENTRY_GET_ANIM_CLIP),
        ("TaskScriptedAnim", RVA_TASK_SCRIPTED_ANIM, ENTRY_TASK_SCRIPTED_ANIM),
        ("StopAnimTask", RVA_STOP_ANIM_TASK, ENTRY_STOP_ANIM_TASK),
        ("ClearPedTasks", RVA_CLEAR_PED_TASKS, ENTRY_CLEAR_PED_TASKS),
        ("ClearPedTasksImmReal", RVA_CLEAR_PED_TASKS_IMM_REAL, ENTRY_CLEAR_PED_TASKS_IMM_REAL),
        ("crSkeleton::Update", RVA_CR_SKELETON_UPDATE, ENTRY_CR_SKELETON_UPDATE),
        ("crSkeleton::PoseUpdate", RVA_CR_SKELETON_POSE_UPDATE, ENTRY_CR_SKELETON_POSE_UPDATE),
        ("crExpressions::ProcessAll", RVA_CR_EXPR_PROCESS_ALL, ENTRY_CR_EXPR_PROCESS_ALL),
        ("smhGroom::UpdateBBox", RVA_SMH_UPDATE_BBOX, ENTRY_SMH_UPDATE_BBOX),
        ("smhGroom::PackBBox", RVA_SMH_PACK_BBOX, ENTRY_SMH_PACK_BBOX),
        ("smhGroom::ComputeBBox", RVA_SMH_COMPUTE_BBOX, ENTRY_SMH_COMPUTE_BBOX),
        ("smhGroom::BuildSimDispatch", RVA_SMH_BUILD_SIM_DISPATCH, ENTRY_SMH_BUILD_SIM_DISPATCH),
        ("SecMo::SyncNodeFlags", RVA_SECMO_SYNC_NODE_FLAGS, ENTRY_SECMO_SYNC_NODE_FLAGS),
        ("SecMo::InitNodeFlags", RVA_SECMO_INIT_NODE_FLAGS, ENTRY_SECMO_INIT_NODE_FLAGS),
        ("AnimDir::UpdateSecMo", RVA_ANIM_DIR_UPDATE_MOTION, ENTRY_ANIM_DIR_UPDATE_MOTION),
        ("TextLookup", RVA_TEXT_LOOKUP, ENTRY_TEXT_LOOKUP),
        ("UiEvent", RVA_UI_EVENT, ENTRY_UI_EVENT),
        ("UiReply", RVA_UI_REPLY, ENTRY_UI_REPLY),
        ("UiRefreshField", RVA_UI_REFRESH_FIELD, ENTRY_UI_REFRESH_FIELD),
        ("UiRefreshObject", RVA_UI_REFRESH_OBJECT, ENTRY_UI_REFRESH_OBJECT),
        ("UiPushEvent", RVA_UI_PUSH_EVENT, ENTRY_UI_PUSH_EVENT),
        ("PadSetButton", RVA_PAD_SET_BUTTON, ENTRY_PAD_SET_BUTTON),
        ("UITextRefresh", RVA_UITEXT_REFRESH, ENTRY_UITEXT_REFRESH),
        ("WidgetSetVisible", RVA_WIDGET_SET_VISIBLE, ENTRY_WIDGET_SET_VISIBLE),
        ("WidgetSetAlpha", RVA_WIDGET_SET_ALPHA, ENTRY_WIDGET_SET_ALPHA),
        ("WidgetApplyStyle", RVA_WIDGET_APPLY_STYLE, ENTRY_WIDGET_APPLY_STYLE),
        ("WidgetInvalidate", RVA_WIDGET_INVALIDATE, ENTRY_WIDGET_INVALIDATE),
    ];
    let mut ok = true;
    for &(name, rva, entry) in checks {
        if !check_bytes_or_hooked(b + rva, entry) {
            crate::sdk::log(&format!("lucia_emotes: prologue mismatch for {name} @ +{rva:#010x}"));
            ok = false;
        }
    }
    PROLOGUES_OK.store(ok, Ordering::Release);
    ok
}

// ============================================================================
// Entity, Protagonist & UI State Helpers
// ============================================================================

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct EntityRef16 {
    pub lo: u64,
    pub hi: u64,
}

pub fn local_player_ped() -> Option<usize> {
    let b = base();
    if b == 0 {
        return None;
    }
    let p = read_safe::<usize>(b + RVA_PLAYER_PED)?;
    is_valid_ptr(p).then_some(p)
}

pub fn is_ped_live(ped: usize) -> bool {
    let b = base();
    if b == 0 || !is_valid_ptr(ped) {
        return false;
    }
    let Some(pool) = read_safe::<usize>(b + RVA_PED_POOL) else { return false };
    let (Some(items), Some(stride), Some(count), Some(gen_ptr), Some(mask)) = (
        read_safe::<usize>(pool),
        read_safe::<u32>(pool + 8),
        read_safe::<u32>(pool + 0x0C),
        read_safe::<usize>(pool + 0x28),
        read_safe::<u32>(pool + 0x30),
    ) else {
        return false;
    };
    if !is_valid_ptr(items) || stride == 0 || ped < items {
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
    let Some(g) = read_safe::<u32>(gen_ptr + idx * 4) else { return false };
    (mask & !g) == 0 && read_safe::<u8>(ped + ENT_KIND_OFF) == Some(3)
}

pub fn is_vehicle_live(veh: usize) -> bool {
    let b = base();
    if b == 0 || !is_valid_ptr(veh) {
        return false;
    }
    let Some(pool) = read_safe::<usize>(b + RVA_VEHICLE_POOL) else { return false };
    let (Some(items), Some(stride), Some(count), Some(gen_ptr), Some(mask)) = (
        read_safe::<usize>(pool),
        read_safe::<u32>(pool + 8),
        read_safe::<u32>(pool + 0x0C),
        read_safe::<usize>(pool + 0x28),
        read_safe::<u32>(pool + 0x30),
    ) else {
        return false;
    };
    if !is_valid_ptr(items) || stride == 0 || veh < items {
        return false;
    }
    let off = veh - items;
    if off % (stride as usize) != 0 {
        return false;
    }
    let idx = off / (stride as usize);
    if idx >= (count as usize) {
        return false;
    }
    let Some(g) = read_safe::<u32>(gen_ptr + idx * 4) else { return false };
    (mask & !g) == 0
}

pub fn entity_world_pos(ent: usize) -> Option<Vec3> {
    let raw = read_safe::<[u32; 4]>(ent + ENT_POS_OFF)?;
    let p = unpack_world_pos(raw);
    (p.x.is_finite() && p.y.is_finite() && p.z.is_finite()).then_some(p)
}

pub fn entity_yaw(ent: usize) -> f32 {
    let ry = read_safe::<f32>(ent + ENT_RIGHT_OFF + 4).unwrap_or(0.0);
    let fy = read_safe::<f32>(ent + ENT_FWD_OFF + 4).unwrap_or(1.0);
    ry.atan2(fy)
}

pub fn entity_skeleton(ent: usize) -> Option<usize> {
    let b = base();
    if b == 0 || !is_valid_ptr(ent) {
        return None;
    }
    let f: unsafe extern "win64" fn(usize) -> usize = unsafe { std::mem::transmute(b + RVA_GET_ENTITY_SKELETON) };
    let skel = unsafe { f(ent) };
    is_valid_ptr(skel).then_some(skel)
}

pub fn bone_index_from_tag(skel: usize, tag: u32) -> Option<i32> {
    let b = base();
    if b == 0 || !is_valid_ptr(skel) {
        return None;
    }
    let f: unsafe extern "win64" fn(usize, u32, *mut i32) -> u8 =
        unsafe { std::mem::transmute(b + RVA_GET_BONE_IDX_FROM_TAG) };
    let mut idx = -1i32;
    let ok = unsafe { f(skel, tag, &mut idx) };
    (ok != 0 && idx >= 0).then_some(idx)
}

/// Returns `true` strictly for Lucia (`LUCIA_MODEL_KEY`), Character-Swapped female cast members
/// (Mandy / Vicki / etc. running on Lucia's model or their own female archetype), or any playable
/// female (`fr1`) skeleton with `BM_L_Breast`. Always returns `false` for Jason (`JASON_MODEL_KEY`).
pub fn is_playable_female_ped(ped: usize) -> bool {
    if !is_ped_live(ped) {
        return false;
    }
    let model_key = read_safe::<usize>(ped + ENT_MODEL_INFO_OFF)
        .and_then(|mi| read_safe::<u64>(mi + 0x60))
        .unwrap_or(0);
    if model_key == JASON_MODEL_KEY {
        return false;
    }
    if matches!(model_key, LUCIA_MODEL_KEY | MANDY_MODEL_KEY | VICKI_MODEL_KEY) {
        return true;
    }
    // Fallback for any custom female character swap via `fr1` breast bone check.
    entity_skeleton(ped)
        .and_then(|skel| bone_index_from_tag(skel, BM_L_BREAST_TAG))
        .is_some()
}

pub fn is_ped_dead_or_dying(ped: usize) -> bool {
    let b = base();
    if b == 0 || !is_ped_live(ped) {
        return true;
    }
    let Some(ped_ref) = read_safe::<u32>(ped + ENT_HANDLE_OFF) else {
        return true;
    };
    let f: unsafe extern "win64" fn(u32) -> u8 = unsafe { std::mem::transmute(b + RVA_IS_PED_DEAD_OR_DYING) };
    unsafe { f(ped_ref) != 0 }
}

pub fn ped_current_vehicle(ped: usize) -> Option<usize> {
    let b = base();
    if b == 0 || !is_ped_live(ped) {
        return None;
    }
    let ped_ref = read_safe::<u32>(ped + ENT_HANDLE_OFF)?;
    let f: unsafe extern "win64" fn(u32) -> usize = unsafe { std::mem::transmute(b + RVA_GET_PED_VEHICLE) };
    let veh = unsafe { f(ped_ref) };
    (is_valid_ptr(veh) && is_vehicle_live(veh)).then_some(veh)
}

pub fn is_ui_app_active(app_hash: u32) -> bool {
    let b = base();
    if b == 0 {
        return false;
    }
    let Some(mgr) = read_safe::<usize>(b + RVA_UIAPP_MGR_PTR).filter(|&p| is_valid_ptr(p)) else {
        return false;
    };
    let f: unsafe extern "win64" fn(usize, u32) -> u8 =
        unsafe { std::mem::transmute(b + RVA_UIAPP_IS_ACTIVE) };
    unsafe { f(mgr, app_hash) != 0 }
}

pub fn is_blocking_ui_open() -> bool {
    let b = base();
    if b == 0 {
        return true;
    }
    if read_safe::<u8>(b + RVA_UI_FRONTEND_ACTIVE).unwrap_or(0) != 0 {
        return true;
    }
    if read_safe::<u8>(b + RVA_USER_PAUSE).unwrap_or(0) != 0 {
        return true;
    }
    is_ui_app_active(PAUSE_MENU_APP_HASH)
        || is_ui_app_active(MAP_APP_HASH)
        || is_ui_app_active(CELLPHONE_APP_HASH)
        || is_ui_app_active(SHOP_MENU_APP_HASH)
        || is_ui_app_active(GENERIC_DYNAMIC_LIST_APP_HASH)
}

// ============================================================================
// Script-Thread Native Wrappers (Caller MUST Hold `RVA_NATIVES_LOCK`)
// ============================================================================

pub unsafe fn entity_to_ref16_locked(ent: usize) -> Option<EntityRef16> {
    let b = base();
    if b == 0 || !is_valid_ptr(ent) {
        return None;
    }
    let f: unsafe extern "win64" fn(usize, *mut EntityRef16, u32) =
        unsafe { std::mem::transmute(b + RVA_ENTITY_TO_REF16) };
    let mut out = EntityRef16::default();
    unsafe { f(ent, &mut out, 2) };
    ((out.lo | out.hi) != 0).then_some(out)
}

/// Freezes or unfreezes an entity's physics (`FREEZE_ENTITY_POSITION`, `0x143C32630`).
///
/// Binary-verified (`0x141A33B62` / `0x141171251` -> `0x144F61F00`): for peds (`kind == 3`),
/// `FREEZE_ENTITY_POSITION` keys its freeze token by `(active_scrThread_id, 0x48391B87)` where
/// `0x144F61F00` reads `[thread_block + 0x1478]`. Calling freeze/unfreeze from arbitrary script
/// threads inside `hook_unlock` creates mismatched thread tokens and leaves the ped permanently
/// frozen (running in place). Temporarily zeroing `[thread_block + 0x1478]` around the call pins
/// both freeze and unfreeze to `tid == 0` (matching `scrThread::UpdateAll`), guaranteeing clean unfreeze.
pub unsafe fn freeze_entity_locked(ent: usize, frozen: bool) {
    let b = base();
    if b == 0 || !is_valid_ptr(ent) {
        return;
    }
    let Some(r16) = (unsafe { entity_to_ref16_locked(ent) }) else {
        return;
    };
    let tb = thread_block();
    let saved_thr = if is_valid_ptr(tb) {
        let p = (tb + 0x1478) as *mut usize;
        let prev = unsafe { std::ptr::read_unaligned(p) };
        unsafe { std::ptr::write_unaligned(p, 0) };
        Some((p, prev))
    } else {
        None
    };
    let f: unsafe extern "win64" fn(*const EntityRef16, u8) =
        unsafe { std::mem::transmute(b + RVA_FREEZE_ENTITY) };
    unsafe { f(&r16, u8::from(frozen)) };
    if let Some((p, prev)) = saved_thr {
        unsafe { std::ptr::write_unaligned(p, prev) };
    }
}

pub unsafe fn has_current_script_handler_locked() -> bool {
    let b = base();
    if b == 0 {
        return false;
    }
    let f: unsafe extern "win64" fn() -> usize =
        unsafe { std::mem::transmute(b + RVA_GET_CURRENT_SCRIPT_HANDLER) };
    is_valid_ptr(unsafe { f() })
}

pub unsafe fn does_anim_dict_exist_locked(dict_hash: u32) -> bool {
    let b = base();
    if b == 0 || dict_hash == 0 {
        return false;
    }
    let f: unsafe extern "win64" fn(u32) -> u8 =
        unsafe { std::mem::transmute(b + RVA_DOES_ANIM_DICT_EXIST) };
    unsafe { f(dict_hash) != 0 }
}

pub unsafe fn request_anim_dict_locked(dict_hash: u32) {
    let b = base();
    if b == 0 || dict_hash == 0 || !unsafe { has_current_script_handler_locked() } {
        return;
    }
    let f: unsafe extern "win64" fn(u32) = unsafe { std::mem::transmute(b + RVA_REQUEST_ANIM_DICT) };
    unsafe { f(dict_hash) };
}

pub unsafe fn has_anim_dict_loaded_locked(dict_hash: u32) -> bool {
    let b = base();
    if b == 0 || dict_hash == 0 || !unsafe { has_current_script_handler_locked() } {
        return false;
    }
    let f: unsafe extern "win64" fn(u32) -> u8 =
        unsafe { std::mem::transmute(b + RVA_HAS_ANIM_DICT_LOADED) };
    unsafe { f(dict_hash) != 0 }
}

pub unsafe fn remove_anim_dict_locked(dict_hash: u32) {
    let b = base();
    if b == 0 || dict_hash == 0 {
        return;
    }
    let f: unsafe extern "win64" fn(u32) = unsafe { std::mem::transmute(b + RVA_REMOVE_ANIM_DICT) };
    unsafe { f(dict_hash) };
}

pub unsafe fn get_anim_clip_locked(dict_hash: u32, clip_hash: u32) -> usize {
    let b = base();
    if b == 0 || dict_hash == 0 || clip_hash == 0 {
        return 0;
    }
    let f: unsafe extern "win64" fn(u32, u32, u32) -> usize =
        unsafe { std::mem::transmute(b + RVA_GET_ANIM_CLIP) };
    unsafe { f(dict_hash, clip_hash, 1) }
}

#[repr(C, align(16))]
struct ScriptedAnimParams {
    raw: [u8; 0x90],
}

pub unsafe fn task_scripted_anim_locked(
    ped: usize,
    dict_hash: u32,
    clip_hash: u32,
    duration_ms: i32,
    flags1: u64,
    flags2: u64,
    blend_in_sec: f32,
    blend_out_sec: f32,
) -> Option<usize> {
    let b = base();
    if b == 0 || !is_valid_ptr(ped) || dict_hash == 0 || clip_hash == 0 {
        return None;
    }
    let clip_ptr = unsafe { get_anim_clip_locked(dict_hash, clip_hash) };
    if !is_valid_ptr(clip_ptr) {
        return None;
    }
    let ent_ref = unsafe { entity_to_ref16_locked(ped)? };
    let mut params = ScriptedAnimParams { raw: [0u8; 0x90] };
    unsafe {
        let p = params.raw.as_mut_ptr();
        std::ptr::write_unaligned(p.add(0x08) as *mut u32, dict_hash);
        std::ptr::write_unaligned(p.add(0x0C) as *mut u32, clip_hash);
        std::ptr::write_unaligned(p.add(0x10) as *mut f32, 0.0f32);
        std::ptr::write_unaligned(p.add(0x14) as *mut f32, 1.0f32);
        std::ptr::write_unaligned(p.add(0x18) as *mut f32, 1.0f32);
        std::ptr::write_unaligned(p.add(0x1C) as *mut u32, 0u32);
        std::ptr::write_unaligned(p.add(0x20) as *mut f32, blend_in_sec);
        std::ptr::write_unaligned(p.add(0x24) as *mut f32, blend_out_sec);
        std::ptr::write_unaligned(p.add(0x28) as *mut i32, duration_ms);
        std::ptr::write_unaligned(p.add(0x38) as *mut u64, flags1);
        std::ptr::write_unaligned(p.add(0x40) as *mut u64, flags2);
        std::ptr::write_unaligned(p.add(0x50) as *mut f32, blend_out_sec);
    }
    let f: unsafe extern "win64" fn(*const EntityRef16, *const ScriptedAnimParams) =
        unsafe { std::mem::transmute(b + RVA_TASK_SCRIPTED_ANIM) };
    unsafe { f(&ent_ref, &params) };
    Some(clip_ptr)
}

pub unsafe fn stop_anim_task_locked(ped: usize, dict_hash: u32, clip_hash: u32, blend_out_delta: f32) -> bool {
    let b = base();
    if b == 0 || !is_ped_live(ped) || dict_hash == 0 || clip_hash == 0 {
        return false;
    }
    let Some(ent_ref) = (unsafe { entity_to_ref16_locked(ped) }) else {
        return false;
    };
    let f: unsafe extern "win64" fn(*const EntityRef16, u32, u32, f32) =
        unsafe { std::mem::transmute(b + RVA_STOP_ANIM_TASK) };
    unsafe { f(&ent_ref, dict_hash, clip_hash, blend_out_delta) };
    true
}

pub unsafe fn clear_ped_tasks_real_locked(ped: usize) -> bool {
    let b = base();
    if b == 0 || !is_ped_live(ped) {
        return false;
    }
    let f: unsafe extern "win64" fn(usize) = unsafe { std::mem::transmute(b + RVA_CLEAR_PED_TASKS) };
    unsafe { f(ped) };
    true
}

pub unsafe fn clear_ped_tasks_immediately_real_locked(ped: usize, force_idle_motion: bool) -> bool {
    let b = base();
    if b == 0 || !is_ped_live(ped) {
        return false;
    }
    let Some(ent_ref) = (unsafe { entity_to_ref16_locked(ped) }) else {
        return false;
    };
    let f: unsafe extern "win64" fn(*const EntityRef16, u8, u8) =
        unsafe { std::mem::transmute(b + RVA_CLEAR_PED_TASKS_IMM_REAL) };
    unsafe { f(&ent_ref, 0, u8::from(force_idle_motion)) };
    true
}

// ============================================================================
// Game TLS / Script Context / Natives Lock Inspection
// ============================================================================

pub fn thread_block() -> usize {
    let Some(index) = crate::sdk::title_tls_index() else {
        return 0;
    };
    let tls: usize;
    unsafe {
        std::arch::asm!("mov {}, qword ptr gs:[0x58]", out(reg) tls, options(nostack, readonly, preserves_flags));
    }
    if tls == 0 {
        0
    } else {
        read_safe::<usize>(tls + (index as usize) * 8).unwrap_or(0)
    }
}

pub fn script_ctx() -> usize {
    let b = thread_block();
    if b == 0 {
        0
    } else {
        read_safe::<usize>(b + 0x1470).unwrap_or(0)
    }
}

pub fn holds_natives_lock() -> bool {
    let b = thread_block();
    let Some(id) = (b != 0).then(|| read_safe::<u32>(b + 0x1454)).flatten() else {
        return false;
    };
    id != u32::MAX && read_safe::<u64>(base() + RVA_NATIVES_LOCK).is_some_and(|w| (w >> 32) as u32 == id)
}
