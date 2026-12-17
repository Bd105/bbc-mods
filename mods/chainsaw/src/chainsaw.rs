//! Core Chainsaw Weapon controller running safely on the Xbox title's script thread (`RVA_NATIVES_LOCK`).
//!
//! - **Classic classic retro / San Andreas two-handed chainsaw stance**: carried low by the right hip
//!   at idle/walk/run with left hand gripping the top wrap-around bar and right hand on the rear trigger
//!   handle via exact 2-bone analytical arm IK (`anim.rs`), lifting smoothly to mid-torso forward thrust
//!   when holding `RT` / `LMB`, and sweeping wide across crowds on `LT + RT` / `RMB + LMB`.
//! - **native in-game Gore & Dismemberment**: probes the victim's live limb/head bone positions against
//!   the spinning 52.3 cm blade bar, feeds real `WEAPON_SHOTGUN_DOUBLE` trauma + hit bone into
//!   `APPLY_DAMAGE_TO_PED` (`0x04BE_15B0`), severs limbs via `dismember_ped_bone` (`CPedDamageCalculator`
//!   `0x01F9_DE60 -> 0x01F9_ED70`) and decapitates via `EXPLODE_PED_HEAD` (`0x04BE_85F0`), plus triggers
//!   real `core` (`ff8de976d00cde0c`) arterial blood fountains & vehicle sparks!

use std::sync::{Mutex, OnceLock};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering};

use crate::anim::{self, SawAnimMode, SawPoseParams};
use crate::{audio, dualsense, haptics, icon};
use crate::math::{Vec3, closest_segment_to_vertical_capsule, joaat32, smoothstep};
use crate::rva::{
    BASE, ENT_KIND_OFF, GORE_BONE_HEAD, INPUT_ACCURATE_AIM, INPUT_AIM, INPUT_ATTACK, INPUT_ATTACK2,
    INPUT_MELEE_ATTACK, INPUT_MELEE_ATTACK_HEAVY, INPUT_MELEE_ATTACK_LIGHT, INPUT_MELEE_BLOCK,
    INPUT_MELEE_COUNTER, INPUT_MELEE_GRAPPLE, INPUT_MELEE_GRAPPLE_ATTACK, INPUT_THROW,
    INPUT_THROW_GRENADE, INPUT_WEAPON_SPECIAL, INPUT_WEAPON_SPECIAL_TWO, LIMB_BIT_HEAD,
    LIMB_BIT_L_CALF, LIMB_BIT_L_FOREARM, LIMB_BIT_L_THIGH, LIMB_BIT_L_UPPERARM, LIMB_BIT_R_CALF,
    LIMB_BIT_R_FOREARM, LIMB_BIT_R_THIGH, LIMB_BIT_R_UPPERARM, RVA_PED_POOL, RVA_VEHICLE_POOL,
    WEAPON_MELEE_CROWBAR, WEAPON_MELEE_MACHETE, WEAPON_MELEE_SLEDGEHAMMER, WEAPON_SHOTGUN_DOUBLE,
    WEAPONSPEC_MELEE_CLEAVER_01A, WEAPONSPEC_MELEE_CROWBAR_01A, WEAPONSPEC_MELEE_MACHETE_DEFAULT,
    WEAPONSPEC_MELEE_SLEDGEHAMMER_01A, WEAPONSPEC_UNARMED_DEFAULT, WheelGrantState,
    apply_damage_to_ped, create_chainsaw_cobject_sync, destroy_object_native,
    disable_control_direct, disable_player_firing, ensure_weapon_equipped_on_wheel,
    entity_bone_world_pos, entity_forward, entity_interior_location, entity_right, entity_up,
    entity_world_pos, execute_dismemberment, for_each_pool_item, get_control_normal,
    get_disabled_control_normal, has_current_script_handler, has_named_ptfx_asset_loaded,
    is_blocking_uiapp_active, is_game_paused, is_gameplay_camera_active, is_live_cobject,
    is_ped_dead_or_dying, is_ped_in_vehicle, is_screen_faded_in, is_screen_faded_out,
    is_weapon_equipped_on_wheel, local_player_ped, ped_current_weapon_entity_ref16,
    ped_selected_weapon_hash, rd, request_chainsaw_model_stream, request_named_ptfx_asset,
    restore_weapon_permanent_flag, restore_weapon_wheel_tag, set_cobject_matrix,
    set_current_ped_weapon, set_entity_visible_ref16, set_pad_shake, set_weapon_spec_wheel_tag,
    spawn_ptfx_at_coord,
};
use crate::sdk::{self, now_ms};

// ============================================================================
// Direct Zero-Latency XInput + Mouse Polling (matches `intimacy/src/gamepad.rs`)
// ============================================================================

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct XInputGamepad {
    buttons: u16,
    left_trigger: u8,
    right_trigger: u8,
    thumb_lx: i16,
    thumb_ly: i16,
    thumb_rx: i16,
    thumb_ry: i16,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct XInputState {
    packet_number: u32,
    gamepad: XInputGamepad,
}

type XInputGetStateFn = unsafe extern "system" fn(u32, *mut XInputState) -> u32;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn LoadLibraryA(name: *const std::ffi::c_char) -> usize;
    fn GetProcAddress(module: usize, name: *const std::ffi::c_char) -> usize;
    fn GetCurrentProcessId() -> u32;
}

#[link(name = "user32")]
unsafe extern "system" {
    fn GetAsyncKeyState(vkey: i32) -> i16;
    fn GetForegroundWindow() -> usize;
    fn GetWindowThreadProcessId(hwnd: usize, process_id: *mut u32) -> u32;
}

fn is_game_window_foreground() -> bool {
    unsafe {
        let hwnd = GetForegroundWindow();
        if hwnd == 0 {
            return false;
        }
        let mut fg_pid = 0u32;
        GetWindowThreadProcessId(hwnd, &mut fg_pid);
        fg_pid != 0 && fg_pid == GetCurrentProcessId()
    }
}

static XINPUT_FN: OnceLock<Option<XInputGetStateFn>> = OnceLock::new();
static CONNECTED_PAD_SLOT: AtomicU32 = AtomicU32::new(u32::MAX);
static LAST_PAD_PROBE_MS: AtomicU64 = AtomicU64::new(0);

fn xinput_get_state_fn() -> Option<XInputGetStateFn> {
    *XINPUT_FN.get_or_init(|| {
        for dll in [
            b"xinput1_4.dll\0".as_slice(),
            b"xinput1_3.dll\0",
            b"xinput9_1_0.dll\0",
        ] {
            unsafe {
                let h = LoadLibraryA(dll.as_ptr() as *const std::ffi::c_char);
                if h != 0 {
                    let p = GetProcAddress(h, b"XInputGetState\0".as_ptr() as *const std::ffi::c_char);
                    if p != 0 {
                        return Some(std::mem::transmute::<usize, XInputGetStateFn>(p));
                    }
                }
            }
        }
        None
    })
}

/// Polls connected Xbox controllers (`RT`, `LT`, `B`) AND mouse (`LMB`, `RMB`) directly so
/// revving & sawing work with zero latency even while the game's native weapon/melee inputs are locked.
/// Strictly gated on game-window focus (no background/desktop clicks) and ignores controller attack/aim
/// while `LB` (Weapon Wheel) is held.
/// Caches the connected slot and only re-probes disconnected XInput slots every 500 ms so KB/M
/// players never hit Windows' slow disconnected-HID enumeration on every frame.
/// Returns `(connected, attack_0_1, aim_0_1)`.
fn poll_direct_pad_and_mouse(now: u64) -> (bool, f32, f32) {
    if !is_game_window_foreground() {
        return (false, 0.0, 0.0);
    }

    let mut connected = false;
    let mut atk = 0.0f32;
    let mut aim = 0.0f32;

    let read_pad_state = |st: &XInputState, atk: &mut f32, aim: &mut f32| {
        // Ignore attack/aim while LB (Weapon Wheel) is held
        if (st.gamepad.buttons & 0x0100) != 0 {
            return;
        }
        let rt = if st.gamepad.right_trigger > 24 {
            (st.gamepad.right_trigger - 24) as f32 / 231.0
        } else {
            0.0
        };
        let lt = if st.gamepad.left_trigger > 24 {
            (st.gamepad.left_trigger - 24) as f32 / 231.0
        } else {
            0.0
        };
        let btn_b = if (st.gamepad.buttons & 0x2000) != 0 { 1.0 } else { 0.0 };
        *atk = (*atk).max(rt).max(btn_b);
        *aim = (*aim).max(lt);
    };

    if let Some(f) = xinput_get_state_fn() {
        let cached = CONNECTED_PAD_SLOT.load(Ordering::Relaxed);
        if cached < 4 {
            let mut st = XInputState::default();
            if unsafe { f(cached, &mut st) } == 0 {
                connected = true;
                read_pad_state(&st, &mut atk, &mut aim);
            } else {
                CONNECTED_PAD_SLOT.store(u32::MAX, Ordering::Relaxed);
                LAST_PAD_PROBE_MS.store(now, Ordering::Relaxed);
            }
        } else {
            let last_probe = LAST_PAD_PROBE_MS.load(Ordering::Relaxed);
            if last_probe == 0 || now.saturating_sub(last_probe) >= 500 {
                LAST_PAD_PROBE_MS.store(now, Ordering::Relaxed);
                for idx in 0..4u32 {
                    let mut st = XInputState::default();
                    if unsafe { f(idx, &mut st) } == 0 {
                        CONNECTED_PAD_SLOT.store(idx, Ordering::Relaxed);
                        connected = true;
                        read_pad_state(&st, &mut atk, &mut aim);
                        break;
                    }
                }
            }
        }
    }

    let lmb = unsafe { (GetAsyncKeyState(0x01) as u16 & 0x8000) != 0 };
    let rmb = unsafe { (GetAsyncKeyState(0x02) as u16 & 0x8000) != 0 };
    if lmb {
        atk = 1.0;
    }
    if rmb {
        aim = 1.0;
    }

    (connected, atk.clamp(0.0, 1.0), aim.clamp(0.0, 1.0))
}

// ============================================================================
// Live Mod Settings Switches (Pause Menu -> Mod Settings -> Chainsaw)
// ============================================================================

pub static ENABLED: AtomicBool = AtomicBool::new(true);
pub static AUTO_GRANT: AtomicBool = AtomicBool::new(true);
pub static GORE_VFX_ON: AtomicBool = AtomicBool::new(true);
pub const RUMBLE_NAMES: &[&str] = &["Off", "Low", "Medium", "High"];
const RUMBLE_SCALES: &[f32] = &[0.0, 0.32, 0.62, 1.00];
pub static RUMBLE_CHOICE: AtomicUsize = AtomicUsize::new(1); // 0=Off, 1=Low (default), 2=Medium, 3=High
pub static DS_HAPTICS_CHOICE: AtomicUsize = AtomicUsize::new(2); // 0=Off, 1=Low, 2=Medium, 3=High
pub static DS_TRIGGERS_ON: AtomicBool = AtomicBool::new(true);
pub static VOLUME_CHOICE: AtomicUsize = AtomicUsize::new(2); // 0=Off, 1=Low, 2=Medium, 3=High
pub static SLOT_CHOICE: AtomicUsize = AtomicUsize::new(0); // 0=Standalone (Sledgehammer spec, keeps Knife!), 1=Machete, 2=Cleaver, 3=Crowbar, 4=Knife (Legacy)
pub static WEDGE_CHOICE: AtomicUsize = AtomicUsize::new(0); // 0=Melee Wedge (Default), 1=Longarm Wedge
pub static EQUIP_NOW_REQ: AtomicBool = AtomicBool::new(false);
static GAMEPLAY_READY_SEEN: AtomicBool = AtomicBool::new(false);

/// Returns true only after the player has entered interactive freeroam at least once this session.
/// Used to ignore stale `chainsaw.equip_now = 1` persisted in `mods.ini` during initial plugin load.
pub fn has_entered_gameplay() -> bool {
    GAMEPLAY_READY_SEEN.load(Ordering::Acquire)
}

pub const HAPTICS_NAMES: &[&str] = &["Off", "Low", "Medium", "High"];
pub const VOLUME_NAMES: &[&str] = &["Off", "Low", "Medium", "High"];
pub const SLOT_NAMES: &[&str] = &[
    "Standalone (Default)",
    "Sledgehammer Slot",
    "Cleaver Slot",
    "Crowbar Slot",
    "Knife Slot (Legacy)",
];
pub const WEDGE_NAMES: &[&str] = &["Melee Wedge (Default)", "Longarm Wedge"];

// Verified weapon + UI text label hashes (`weapon_metadata.rpf` & `8756a159d58e61f7.json`)
const WEAPON_MELEE_KNIFE: u32 = 0xDB21_AC8C;
const WEAPON_MELEE_KNIFE_FOLDING: u32 = 0xDCB2_C88F;
const WEAPONSPEC_MELEE_KNIFE_DEFAULT: u32 = 0x6B99_2EEE; // "Hunting Knife"
const KNIFE_LABELS: &[u32] = &[
    0x6B99_2EEE, // Hunting Knife
    0x6A30_89E9, // Knife
    0x4969_611C, // Combat Knife
    0x3DEF_9F33, // Switchblade
    0xBB98_E9A9, // EDC Knife
    0xA17B_7528, // Survival Knife
];

/// Verified victim `SKEL_*` limb & head bones mapped directly to `CDismembermentMgr` limb bits!
const VICTIM_BONES: &[(u32, u32, u32, bool)] = &[
    // (query_bone_tag, dmg_bone_tag, dismember_limb_bit, is_head)
    (joaat32("SKEL_Head"), GORE_BONE_HEAD, LIMB_BIT_HEAD, true),
    (joaat32("SKEL_Neck0"), GORE_BONE_HEAD, LIMB_BIT_HEAD, true),
    (joaat32("SKEL_L_Forearm"), joaat32("SKEL_L_Forearm"), LIMB_BIT_L_FOREARM, false),
    (joaat32("SKEL_R_Forearm"), joaat32("SKEL_R_Forearm"), LIMB_BIT_R_FOREARM, false),
    (joaat32("SKEL_L_UpperArm"), joaat32("SKEL_L_UpperArm"), LIMB_BIT_L_UPPERARM, false),
    (joaat32("SKEL_R_UpperArm"), joaat32("SKEL_R_UpperArm"), LIMB_BIT_R_UPPERARM, false),
    (joaat32("SKEL_L_Calf"), joaat32("SKEL_L_Calf"), LIMB_BIT_L_CALF, false),
    (joaat32("SKEL_R_Calf"), joaat32("SKEL_R_Calf"), LIMB_BIT_R_CALF, false),
    (joaat32("SKEL_L_Thigh"), joaat32("SKEL_L_Thigh"), LIMB_BIT_L_THIGH, false),
    (joaat32("SKEL_R_Thigh"), joaat32("SKEL_R_Thigh"), LIMB_BIT_R_THIGH, false),
    (joaat32("SKEL_Spine3"), joaat32("SKEL_Spine3"), LIMB_BIT_R_UPPERARM, false),
];

/// Verified `core` (`ff8de976d00cde0c`, `joaat("core") == 0xC27BFEA1`) blood, gore & spark PTFX names!
const PTFX_ASSET_CORE: u32 = joaat32("core");
const FX_ARTERIAL_SPURT: u32 = joaat32("blood_compound_fracture_arterial_spurt");
const FX_BLADED_SPRAY: u32 = joaat32("blood_impact_entry_bladed_weapon_blood_spray");
const FX_BLADED_SQUIRT: u32 = joaat32("blood_impact_entry_bladed_weapon_squirt_01");
const FX_BLADED_SPLASH: u32 = joaat32("blood_impact_entry_bladed_weapon_splash");
const FX_SHARP_TRAIL: u32 = joaat32("blood_entry_melee_sharp_weapon_spurt_trail");
const FX_HEAD_BURST: u32 = joaat32("blood_impact_melee_blunt_head_burst");
const FX_SPARK_DIR: u32 = joaat32("sparks_directional");
const FX_SPARK_BURST: u32 = joaat32("sparks_starbursts");
const FX_EXHAUST_SMOKE: u32 = joaat32("veh_exhaust_misfire");

/// Measured RAGE model-space coordinates of `prop_am_chainsaw_01a` (`cbdefcae0147919b.zft`, meters):
/// - Forward along guide bar = `-X_local`, Right (blade side) = `+Y_local`, Up (top handle) = `+Z_local`
/// - Rear throttle handle grip: `( 0.220,  0.000, 0.105)`
/// - Top wrap-around handle:    `(-0.040, -0.020, 0.275)`
/// - Starter pull-cord handle:  `( 0.080, -0.115, 0.140)` (left-rear side of motor housing)
/// - Guide bar base (clutch):   `(-0.106,  0.089, 0.050)`
/// - Guide bar tip (nose):      `(-0.629,  0.089, 0.085)` (52.3 cm cutting blade!)
/// - Exhaust muffler:           `(-0.050, -0.110, 0.100)`
const LOCAL_REAR_GRIP: Vec3 = Vec3::new(0.220, 0.000, 0.105);
const LOCAL_TOP_HANDLE: Vec3 = Vec3::new(-0.040, -0.020, 0.275);
const LOCAL_PULL_CORD: Vec3 = Vec3::new(0.080, -0.115, 0.140);
const LOCAL_BLADE_BASE: Vec3 = Vec3::new(-0.106, 0.089, 0.050);
const LOCAL_BLADE_TIP: Vec3 = Vec3::new(-0.629, 0.089, 0.085);
const LOCAL_EXHAUST: Vec3 = Vec3::new(-0.050, -0.110, 0.100);

const PULL_START_MS: u64 = 850;
const SAW_TICK_COOLDOWN_MS: u64 = 70; // ~14 saw bites/sec
const PED_DAMAGE_PER_TICK: u32 = 42;

#[derive(Clone, Copy)]
struct BackingSlot {
    weapon_hash: u32,
    alt_weapon_hash: u32,
    spec_hash: u32,
    labels: &'static [u32],
    orig_name: &'static str,
    is_knife_slot: bool,
    spec_only_match: bool,
}

const SLOTS: [BackingSlot; 5] = [
    BackingSlot {
        weapon_hash: WEAPON_MELEE_MACHETE,
        alt_weapon_hash: 0,
        spec_hash: WEAPONSPEC_MELEE_MACHETE_DEFAULT,
        labels: &[WEAPONSPEC_MELEE_MACHETE_DEFAULT],
        orig_name: "Standalone (Machete Spec)",
        is_knife_slot: false,
        spec_only_match: true,
    },
    BackingSlot {
        weapon_hash: WEAPON_MELEE_SLEDGEHAMMER,
        alt_weapon_hash: 0,
        spec_hash: WEAPONSPEC_MELEE_SLEDGEHAMMER_01A,
        labels: &[WEAPONSPEC_MELEE_SLEDGEHAMMER_01A],
        orig_name: "Sledgehammer",
        is_knife_slot: false,
        spec_only_match: false,
    },
    BackingSlot {
        weapon_hash: WEAPON_MELEE_MACHETE,
        alt_weapon_hash: 0,
        spec_hash: WEAPONSPEC_MELEE_CLEAVER_01A,
        labels: &[WEAPONSPEC_MELEE_CLEAVER_01A],
        orig_name: "Cleaver",
        is_knife_slot: false,
        spec_only_match: true,
    },
    BackingSlot {
        weapon_hash: WEAPON_MELEE_CROWBAR,
        alt_weapon_hash: 0,
        spec_hash: WEAPONSPEC_MELEE_CROWBAR_01A,
        labels: &[WEAPONSPEC_MELEE_CROWBAR_01A],
        orig_name: "Crowbar",
        is_knife_slot: false,
        spec_only_match: false,
    },
    BackingSlot {
        weapon_hash: WEAPON_MELEE_KNIFE,
        alt_weapon_hash: WEAPON_MELEE_KNIFE_FOLDING,
        spec_hash: WEAPONSPEC_MELEE_KNIFE_DEFAULT,
        labels: KNIFE_LABELS,
        orig_name: "Knife",
        is_knife_slot: true,
        spec_only_match: false,
    },
];

struct PedHitTracker {
    ped: usize,
    last_hit_ms: u64,
    hit_count: u32,
    severed_mask: u32,
}

struct ChainsawRuntime {
    equipped: bool,
    equipped_at_ms: u64,
    freeroam_ready_since_ms: u64,
    last_seen_ped: usize,
    was_faded_or_cutscene: bool,
    disarm_pending_until_ms: u64,
    last_disarm_attempt_ms: u64,
    auto_grant_disarm_until_ms: u64,
    last_tick_ms: u64,
    last_grant_attempt_ms: u64,
    last_wheel_verify_ms: u64,
    last_icon_attempt_ms: u64,
    granted_slot_idx: Option<usize>,
    granted_ped: usize,
    pending_equip_now: bool,
    labeled_slot_idx: Option<usize>,
    icon_synced_slot: Option<usize>,
    wedge_synced_key: Option<(usize, usize)>,
    cobj: usize,
    cobj_interior_loc: u32,
    hidden_wpn_ref16: Option<[u64; 2]>,
    ptfx_requested: bool,
    ptfx_loaded: bool,
    throttle_smooth: f32,
    aim_smooth: f32,
    contact_kick: f32,
    sweep_phase: f32,
    combo_t: f32,
    walk_phase: f32,
    speed_smooth: f32,
    prev_ped_pos: Vec3,
    has_prev_ped_pos: bool,
    // Exponentially smoothed chainsaw pose for buttery transitions between stances
    pose_init: bool,
    cur_grip_obj: Vec3,
    cur_yaw: f32,
    cur_pitch: f32,
    cur_roll: f32,
    cur_twist_deg: f32,
    cur_lean_deg: f32,
    was_crouching: bool,
    last_exhaust_ms: u64,
    last_blood_vfx_ms: u64,
    last_spark_ms: u64,
    last_rumble_ms: u64,
    last_diag_ms: u64,
    last_hb_ms: u64,
    equipped_ticks: u64,
    last_logged_wpn: u32,
    ped_hits: Vec<PedHitTracker>,
    hit_peds: Vec<(usize, Vec3, f32)>,
}

static RT: Mutex<ChainsawRuntime> = Mutex::new(ChainsawRuntime {
    equipped: false,
    equipped_at_ms: 0,
    freeroam_ready_since_ms: 0,
    last_seen_ped: 0,
    was_faded_or_cutscene: true,
    disarm_pending_until_ms: 0,
    last_disarm_attempt_ms: 0,
    auto_grant_disarm_until_ms: 0,
    last_tick_ms: 0,
    last_grant_attempt_ms: 0,
    last_wheel_verify_ms: 0,
    last_icon_attempt_ms: 0,
    granted_slot_idx: None,
    granted_ped: 0,
    pending_equip_now: false,
    labeled_slot_idx: None,
    icon_synced_slot: None,
    wedge_synced_key: None,
    cobj: 0,
    cobj_interior_loc: 0xFFFC_FFFF,
    hidden_wpn_ref16: None,
    ptfx_requested: false,
    ptfx_loaded: false,
    throttle_smooth: 0.0,
    aim_smooth: 0.0,
    contact_kick: 0.0,
    sweep_phase: 0.0,
    combo_t: 0.0,
    walk_phase: 0.0,
    speed_smooth: 0.0,
    prev_ped_pos: Vec3::ZERO,
    has_prev_ped_pos: false,
    pose_init: false,
    cur_grip_obj: Vec3::new(0.20, 0.11, -0.34),
    cur_yaw: -0.42,
    cur_pitch: -0.26,
    cur_roll: -0.17,
    cur_twist_deg: -8.0,
    cur_lean_deg: 0.0,
    was_crouching: false,
    last_exhaust_ms: 0,
    last_blood_vfx_ms: 0,
    last_spark_ms: 0,
    last_rumble_ms: 0,
    last_diag_ms: 0,
    last_hb_ms: 0,
    equipped_ticks: 0,
    last_logged_wpn: 0,
    ped_hits: Vec::new(),
    hit_peds: Vec::new(),
});

pub fn apply_volume_setting() {
    let v = match VOLUME_CHOICE.load(Ordering::Acquire) {
        0 => 0.0,
        1 => 0.30,
        2 => 0.62,
        _ => 0.92,
    };
    audio::set_volume(v);
}

pub fn apply_haptics_setting() {
    let g = match DS_HAPTICS_CHOICE.load(Ordering::Acquire) {
        0 => 0.0,
        1 => 0.45,
        2 => 0.80,
        _ => 1.15,
    };
    haptics::set_gain(g);
}

pub fn on_ds_triggers_changed() {
    if !DS_TRIGGERS_ON.load(Ordering::Acquire) {
        dualsense::release_triggers(BASE.load(Ordering::Acquire));
    }
}

/// Lock-free hot-path check used by `CLocalizedText::Resolve` (`0x00C3_F3E0`) so Scaleform /
/// `fwui` / Weapon Wheel renders `"Chainsaw"` instead of `"Machete"` / `"Sledgehammer"`.
#[inline]
pub fn is_active_label_hash(hash: u32) -> bool {
    if hash == 0 || !ENABLED.load(Ordering::Relaxed) {
        return false;
    }
    let idx = SLOT_CHOICE.load(Ordering::Relaxed).min(SLOTS.len() - 1);
    SLOTS[idx].labels.contains(&hash)
}

pub fn refresh_dynamic_labels() {
    let enabled = ENABLED.load(Ordering::Acquire);
    let active_idx = SLOT_CHOICE.load(Ordering::Acquire).min(SLOTS.len() - 1);
    for (idx, s) in SLOTS.iter().enumerate() {
        let text = if enabled && idx == active_idx {
            Some("Chainsaw")
        } else {
            None
        };
        for &lbl in s.labels {
            sdk::set_dynamic_label(lbl, text);
        }
    }
}

pub fn shutdown_active() {
    if let Ok(mut rt) = RT.lock() {
        teardown_equipped_silent(&mut rt);
        rt.icon_synced_slot = None;
        rt.wedge_synced_key = None;
        rt.pending_equip_now = false;
        rt.disarm_pending_until_ms = 0;
        rt.auto_grant_disarm_until_ms = 0;
    }
    icon::restore_all_icons();
    restore_weapon_wheel_tag();
    restore_weapon_permanent_flag();
    anim::stop_all();
    audio::hard_silence();
    haptics::set_state(false, true, 0.0, 0, 0.0);
    dualsense::release_triggers(BASE.load(Ordering::Acquire));
}

pub fn invalidate_wheel_config() {
    if let Ok(mut rt) = RT.lock() {
        rt.wedge_synced_key = None;
        rt.icon_synced_slot = None;
    }
}

fn teardown_equipped_inner(rt: &mut ChainsawRuntime, silent: bool) {
    disable_player_firing(0, false);
    if rt.cobj != 0 {
        if is_live_cobject(rt.cobj) {
            let _ = destroy_object_native(rt.cobj);
        }
        rt.cobj = 0;
    }
    if let Some(ref16) = rt.hidden_wpn_ref16.take() {
        set_entity_visible_ref16(ref16, true);
    }
    rt.equipped = false;
    rt.throttle_smooth = 0.0;
    rt.aim_smooth = 0.0;
    rt.contact_kick = 0.0;
    rt.combo_t = 0.0;
    rt.walk_phase = 0.0;
    rt.speed_smooth = 0.0;
    rt.has_prev_ped_pos = false;
    rt.pose_init = false;
    rt.was_crouching = false;
    rt.ped_hits.clear();
    anim::stop_all();
    if silent {
        audio::hard_silence();
        haptics::set_state(false, true, 0.0, 0, 0.0);
    } else {
        audio::set_state(false, false, 0.0, 0);
        haptics::set_state(false, false, 0.0, 0, 0.0);
    }
    dualsense::release_triggers(BASE.load(Ordering::Acquire));
}

fn teardown_equipped(rt: &mut ChainsawRuntime) {
    teardown_equipped_inner(rt, false);
}

fn teardown_equipped_silent(rt: &mut ChainsawRuntime) {
    teardown_equipped_inner(rt, true);
}

/// Finds the victim's live limb/head bone closest to the chainsaw blade contact point.
/// Returns `(dmg_bone_hash, dismember_limb_bit, is_head, bone_world_pos)`.
fn closest_victim_gore_bone(victim: usize, contact_pt: Vec3) -> (u32, u32, bool, Vec3) {
    let mut best_hash = joaat32("SKEL_R_UpperArm");
    let mut best_bit = LIMB_BIT_R_UPPERARM;
    let mut best_is_head = false;
    let mut best_pos = contact_pt;
    let mut best_d2 = f32::MAX;

    for &(query_tag, dmg_tag, limb_bit, is_head) in VICTIM_BONES {
        if let Some(bpos) = entity_bone_world_pos(victim, query_tag) {
            let d2 = bpos.sub(contact_pt).len_sq();
            if d2 < best_d2 {
                best_d2 = d2;
                best_hash = dmg_tag;
                best_bit = limb_bit;
                best_is_head = is_head;
                best_pos = bpos;
            }
        }
    }
    (best_hash, best_bit, best_is_head, best_pos)
}

/// Main per-frame script-thread tick invoked under `RVA_NATIVES_LOCK`.
/// Returns `true` when executed on a valid script-handler thread (so `hook_unlock` locks
/// out the remaining ~50–100 `RVA_NATIVES_LOCK` unlocks in the same frame).
pub fn tick_script_thread() -> bool {
    if !has_current_script_handler() {
        return false;
    }
    let Ok(mut rt) = RT.try_lock() else { return false };
    let now = now_ms();
    let dt = if rt.last_tick_ms == 0 {
        0.016
    } else {
        (now.saturating_sub(rt.last_tick_ms) as f32 * 0.001).clamp(0.001, 0.08)
    };
    rt.last_tick_ms = now;

    if !ENABLED.load(Ordering::Acquire) {
        if rt.equipped {
            teardown_equipped(&mut rt);
        }
        if rt.labeled_slot_idx.is_some() {
            refresh_dynamic_labels();
            rt.labeled_slot_idx = None;
        }
        if rt.icon_synced_slot.is_some() {
            icon::restore_all_icons();
            rt.icon_synced_slot = None;
        }
        if rt.wedge_synced_key.is_some() {
            restore_weapon_wheel_tag();
            restore_weapon_permanent_flag();
            rt.wedge_synced_key = None;
        }
        return true;
    }

    let slot_idx = SLOT_CHOICE.load(Ordering::Acquire).min(SLOTS.len() - 1);
    let wedge_idx = WEDGE_CHOICE.load(Ordering::Acquire).min(WEDGE_NAMES.len() - 1);
    let slot = SLOTS[slot_idx];

    if rt.labeled_slot_idx != Some(slot_idx) {
        refresh_dynamic_labels();
        rt.labeled_slot_idx = Some(slot_idx);
    }

    // Bind native Scaleform 256x256 Chainsaw icon onto the active slot's `g_ItemDefDb + 0x110` entry!
    if rt.icon_synced_slot != Some(slot_idx) && now.saturating_sub(rt.last_icon_attempt_ms) >= 1_500
    {
        rt.last_icon_attempt_ms = now;
        let candidates = if slot.spec_only_match {
            [slot.spec_hash, 0, 0]
        } else if slot.alt_weapon_hash != 0 {
            [slot.spec_hash, slot.weapon_hash, slot.alt_weapon_hash]
        } else {
            [slot.spec_hash, slot.weapon_hash, 0]
        };
        if icon::sync_weapon_icon(true, &candidates) {
            rt.icon_synced_slot = Some(slot_idx);
        }
    }

    // Sync Weapon Wheel wedge (`['MELEE', 'KNIFE']` for Bottom-Left Melee/Knife wedge default,
    // or `['LONGARM']` for Bottom Longarm wedge) for all standalone slots!
    if rt.wedge_synced_key != Some((slot_idx, wedge_idx)) {
        if slot.is_knife_slot {
            restore_weapon_wheel_tag();
            rt.wedge_synced_key = Some((slot_idx, wedge_idx));
        } else if set_weapon_spec_wheel_tag(slot.spec_hash, wedge_idx == 1) {
            rt.wedge_synced_key = Some((slot_idx, wedge_idx));
        }
    }

    if is_game_paused() {
        audio::set_state(rt.equipped, true, 0.0, 0);
        haptics::set_state(rt.equipped, true, 0.0, 0, 0.0);
        dualsense::release_triggers(BASE.load(Ordering::Acquire));
        return true;
    }

    let Some(ped) = local_player_ped() else {
        rt.freeroam_ready_since_ms = 0;
        rt.was_faded_or_cutscene = true;
        rt.disarm_pending_until_ms = 0;
        rt.auto_grant_disarm_until_ms = 0;
        if rt.equipped {
            teardown_equipped_silent(&mut rt);
        } else {
            audio::hard_silence();
            haptics::set_state(false, true, 0.0, 0, 0.0);
            dualsense::release_triggers(BASE.load(Ordering::Acquire));
        }
        return true;
    };
    let Some(ped_pos) = entity_world_pos(ped) else {
        rt.freeroam_ready_since_ms = 0;
        rt.was_faded_or_cutscene = true;
        if rt.equipped {
            teardown_equipped_silent(&mut rt);
        } else {
            audio::hard_silence();
            haptics::set_state(false, true, 0.0, 0, 0.0);
            dualsense::release_triggers(BASE.load(Ordering::Acquire));
        }
        return true;
    };

    // Gate strictly on active, visible, interactive on-foot freeroam:
    // never spawn prop, play pull-start rev, or poll inputs during boot/loading fades,
    // intro/story cutscenes, character switches, Character Creator/Wardrobe/Phone/Map UIApps,
    // inside vehicles, or while dead/dying.
    let faded_out = is_screen_faded_out() || !is_screen_faded_in();
    let gameplay_cam = is_gameplay_camera_active();
    let blocking_ui = is_blocking_uiapp_active();
    let in_vehicle = is_ped_in_vehicle(ped);
    let dead_or_dying = is_ped_dead_or_dying(ped);

    if faded_out || !gameplay_cam || blocking_ui || in_vehicle || dead_or_dying {
        rt.freeroam_ready_since_ms = 0;
        if faded_out || !gameplay_cam || blocking_ui || dead_or_dying {
            rt.was_faded_or_cutscene = true;
        }
        if rt.equipped {
            tracing::info!(
                "chainsaw: silent teardown (faded_out={faded_out}, gameplay_cam={gameplay_cam}, blocking_ui={blocking_ui}, in_veh={in_vehicle}, dead={dead_or_dying})"
            );
            teardown_equipped_silent(&mut rt);
        } else {
            audio::hard_silence();
            haptics::set_state(false, true, 0.0, 0, 0.0);
            dualsense::release_triggers(BASE.load(Ordering::Acquire));
        }
        return true;
    }

    if EQUIP_NOW_REQ.swap(false, Ordering::AcqRel) {
        rt.pending_equip_now = true;
        rt.last_grant_attempt_ms = 0;
        rt.disarm_pending_until_ms = 0;
        rt.auto_grant_disarm_until_ms = 0;
    }

    let selected_wpn_pre = ped_selected_weapon_hash(ped);
    let want_equipped_pre = (slot.spec_hash != 0 && selected_wpn_pre == slot.spec_hash)
        || (!slot.spec_only_match && selected_wpn_pre == slot.weapon_hash)
        || (slot.alt_weapon_hash != 0 && selected_wpn_pre == slot.alt_weapon_hash);

    // Spawn / character-switch / post-fade disarm guard:
    // Because clearing `DropOnHolster` lets saves or protagonist switches preserve the standalone
    // backing weapon (`0xED6E_6008`) as Jason's/Lucia's selected weapon on tick 1, immediately
    // holster back to Unarmed (`WEAPONSPEC_UNARMED_DEFAULT`) before equipping or revving!
    if ped != rt.last_seen_ped || (rt.was_faded_or_cutscene && !rt.equipped) {
        let prev_ped = rt.last_seen_ped;
        let from_fade = rt.was_faded_or_cutscene;
        rt.last_seen_ped = ped;
        rt.was_faded_or_cutscene = false;
        rt.auto_grant_disarm_until_ms = 0;
        if want_equipped_pre && !rt.pending_equip_now {
            rt.disarm_pending_until_ms = now + 2_500;
            rt.last_disarm_attempt_ms = now;
            set_current_ped_weapon(ped, WEAPONSPEC_UNARMED_DEFAULT, true);
            tracing::info!(
                "chainsaw[spawn-guard]: ped={ped:#x} (prev={prev_ped:#x}, from_fade={from_fade}) spawned holding 0x{selected_wpn_pre:08X}; holstering to Unarmed"
            );
            return true;
        }
    }

    if rt.disarm_pending_until_ms > now {
        if !want_equipped_pre {
            rt.disarm_pending_until_ms = 0;
            tracing::info!(
                "chainsaw[spawn-guard]: holstered cleanly (selected=0x{selected_wpn_pre:08X})"
            );
        } else {
            if now.saturating_sub(rt.last_disarm_attempt_ms) >= 150 {
                rt.last_disarm_attempt_ms = now;
                set_current_ped_weapon(ped, WEAPONSPEC_UNARMED_DEFAULT, true);
            }
            return true;
        }
    }

    if rt.freeroam_ready_since_ms == 0 {
        rt.freeroam_ready_since_ms = now;
        return true;
    }
    if now.saturating_sub(rt.freeroam_ready_since_ms) < 1_500 {
        // Also catch delayed save/character-switch weapon restoration (e.g. Jason's loadout
        // script equipping 0xED6E_6008 200-800 ms after fade-in) before freeroam settles.
        if want_equipped_pre && !rt.equipped && !rt.pending_equip_now {
            rt.disarm_pending_until_ms = now + 2_500;
            rt.last_disarm_attempt_ms = now;
            set_current_ped_weapon(ped, WEAPONSPEC_UNARMED_DEFAULT, true);
            tracing::info!(
                "chainsaw[spawn-guard]: delayed settle equip 0x{selected_wpn_pre:08X} on ped={ped:#x}; holstering to Unarmed"
            );
        }
        return true;
    }
    GAMEPLAY_READY_SEEN.store(true, Ordering::Release);

    let model_ready = request_chainsaw_model_stream();
    if !rt.ptfx_requested {
        request_named_ptfx_asset(PTFX_ASSET_CORE);
        rt.ptfx_requested = true;
    }

    // Periodic lightweight guard: if a cutscene/mission ever stripped the standalone Chainsaw from
    // the Weapon Wheel, seamlessly re-grant & re-equip it onto the wheel.
    if AUTO_GRANT.load(Ordering::Acquire)
        && !slot.is_knife_slot
        && rt.granted_slot_idx == Some(slot_idx)
        && rt.granted_ped == ped
        && now.saturating_sub(rt.last_wheel_verify_ms) >= 3_000
    {
        rt.last_wheel_verify_ms = now;
        if !is_weapon_equipped_on_wheel(ped, slot.spec_hash) {
            tracing::info!(
                "chainsaw[inv]: standalone weapon 0x{:08X} missing from wheel; re-equipping",
                slot.spec_hash
            );
            rt.granted_slot_idx = None;
        }
    }

    if (AUTO_GRANT.load(Ordering::Acquire) || rt.pending_equip_now)
        && !slot.is_knife_slot
        && (rt.granted_slot_idx != Some(slot_idx) || rt.granted_ped != ped)
        && now.saturating_sub(rt.last_grant_attempt_ms) >= 450
    {
        rt.last_grant_attempt_ms = now;
        match ensure_weapon_equipped_on_wheel(ped, slot.weapon_hash, slot.spec_hash) {
            WheelGrantState::EquippedOnWheel => {
                rt.granted_slot_idx = Some(slot_idx);
                rt.granted_ped = ped;
                if !want_equipped_pre {
                    rt.auto_grant_disarm_until_ms = 0;
                }
                tracing::info!(
                    "chainsaw: standalone Weapon Wheel weapon READY '{}' (ped={ped:#x}, spec=0x{:08X}, wpn=0x{:08X})",
                    slot.orig_name,
                    slot.spec_hash,
                    slot.weapon_hash
                );
            }
            WheelGrantState::QueuedAdd | WheelGrantState::QueuedEquip => {
                if !rt.equipped && !rt.pending_equip_now {
                    rt.auto_grant_disarm_until_ms = now + 900;
                }
            }
            WheelGrantState::NotReady => {}
        }
    }

    if rt.pending_equip_now
        && (slot.is_knife_slot || (rt.granted_slot_idx == Some(slot_idx) && rt.granted_ped == ped))
    {
        rt.pending_equip_now = false;
        set_current_ped_weapon(ped, slot.spec_hash, true);
    }

    let selected_wpn = ped_selected_weapon_hash(ped);
    if selected_wpn != rt.last_logged_wpn {
        rt.last_logged_wpn = selected_wpn;
        tracing::info!(
            "chainsaw: player selected weapon 0x{selected_wpn:08X} (backing=0x{:08X}/0x{:08X}/spec=0x{:08X}, model_ready={model_ready})",
            slot.weapon_hash,
            slot.alt_weapon_hash,
            slot.spec_hash
        );
    }
    let want_equipped = (slot.spec_hash != 0 && selected_wpn == slot.spec_hash)
        || (!slot.spec_only_match && selected_wpn == slot.weapon_hash)
        || (slot.alt_weapon_hash != 0 && selected_wpn == slot.alt_weapon_hash);

    // If `EquipWeaponInInventory` during background auto-grant auto-selected the weapon into
    // the player's hands, immediately holster it back to Unarmed instead of spawning/revving!
    if want_equipped && !rt.equipped && !rt.pending_equip_now && rt.auto_grant_disarm_until_ms > now
    {
        rt.auto_grant_disarm_until_ms = 0;
        rt.disarm_pending_until_ms = now + 2_000;
        rt.last_disarm_attempt_ms = now;
        set_current_ped_weapon(ped, WEAPONSPEC_UNARMED_DEFAULT, true);
        tracing::info!(
            "chainsaw[spawn-guard]: auto-grant selected 0x{selected_wpn:08X} into hand; holstering to Unarmed"
        );
        return true;
    }

    if !want_equipped {
        if rt.equipped {
            tracing::info!("chainsaw: unequipped (selected=0x{selected_wpn:08X})");
            teardown_equipped(&mut rt);
        }
        return true;
    }

    if !rt.equipped {
        rt.equipped = true;
        rt.equipped_at_ms = now;
        rt.throttle_smooth = 0.0;
        rt.aim_smooth = 0.0;
        rt.contact_kick = 0.0;
        rt.sweep_phase = 0.0;
        rt.combo_t = 0.0;
        rt.walk_phase = 0.0;
        rt.speed_smooth = 0.0;
        rt.prev_ped_pos = ped_pos;
        rt.has_prev_ped_pos = true;
        rt.pose_init = false;
        rt.was_crouching = false;
        rt.ped_hits.clear();
        apply_volume_setting();
        apply_haptics_setting();
        audio::trigger_pull_start();
        haptics::trigger_pull_start();
        tracing::info!(
            "chainsaw: EQUIPPED via native Weapon Wheel (slot='{}', model_ready={model_ready})",
            slot.orig_name
        );
    }

    // 1. Hide the backing weapon mesh (Knife/Machete/Sledgehammer/Bat) so ONLY the chainsaw renders!
    if let Some(wpn_ref) = ped_current_weapon_entity_ref16(ped) {
        set_entity_visible_ref16(wpn_ref, false);
        rt.hidden_wpn_ref16 = Some(wpn_ref);
    }

    // 2. Spawn/keep `prop_am_chainsaw_01a` live in the player's current interior/exterior
    let ped_int = entity_interior_location(ped);
    let need_respawn =
        rt.cobj == 0 || !is_live_cobject(rt.cobj) || rt.cobj_interior_loc != ped_int;
    if need_respawn && model_ready {
        if rt.cobj != 0 && is_live_cobject(rt.cobj) {
            let _ = destroy_object_native(rt.cobj);
        }
        rt.cobj = 0;
        let pfwd = entity_forward(ped);
        if let Some(new_cobj) = create_chainsaw_cobject_sync(ped_pos, pfwd, ped_int) {
            rt.cobj = new_cobj;
            rt.cobj_interior_loc = ped_int;
        }
    }

    // Sample the attack & aim the game already mapped (DualSense/DualShock R2/L2, Xbox RT/LT, or mouse)
    // before the disables below zero them for the knife swing.
    let presample_atk = get_control_normal(0, INPUT_ATTACK)
        .max(get_control_normal(0, INPUT_ATTACK2))
        .max(get_control_normal(0, INPUT_MELEE_ATTACK))
        .max(get_control_normal(0, INPUT_MELEE_ATTACK_LIGHT))
        .max(get_control_normal(0, INPUT_MELEE_ATTACK_HEAVY));
    let presample_aim = get_control_normal(0, INPUT_AIM).max(get_control_normal(0, INPUT_ACCURATE_AIM));

    // 3. Hard-block ALL vanilla Machete/Knife firing, aim-throw (`RT Throw`), and melee actions
    //    directly via the game's internal `CControl` disable helper (`0x0198_C900`) so it works cleanly
    //    even when `classic_mode.free_combat = 1` (leaving Classic Mode 100% intact for all other weapons!).
    //    - `disable_related = true` ONLY on trigger/aim/throw/attack hashes so RT/LT/LMB/RMB never
    //      swing or show/trigger `RT Throw`, while Jump/Sprint/Crouch/Weapon Wheel stay untouched.
    for ctrl in [
        INPUT_ATTACK,
        INPUT_ATTACK2,
        INPUT_AIM,
        INPUT_ACCURATE_AIM,
        INPUT_THROW,
        INPUT_THROW_GRENADE,
        INPUT_MELEE_ATTACK,
        INPUT_MELEE_ATTACK_LIGHT,
        INPUT_MELEE_ATTACK_HEAVY,
    ] {
        disable_control_direct(0, ctrl, true);
    }
    for ctrl in [
        INPUT_MELEE_BLOCK,
        INPUT_MELEE_GRAPPLE,
        INPUT_MELEE_GRAPPLE_ATTACK,
        INPUT_MELEE_COUNTER,
        INPUT_WEAPON_SPECIAL,
        INPUT_WEAPON_SPECIAL_TWO,
    ] {
        disable_control_direct(0, ctrl, false);
    }

    // Read real analog RT/LT/B + LMB/RMB via XInput/Win32, the game's CControl, and DualSense/DualShock `ioPad`.
    let (pad_conn, direct_atk, direct_aim) = poll_direct_pad_and_mouse(now);
    let (ps_pad, ps_r2, ps_l2) = dualsense::read_triggers();
    let poll_game = |ctrl: u32| -> f32 {
        get_disabled_control_normal(0, ctrl).max(get_control_normal(0, ctrl))
    };
    let game_atk = poll_game(INPUT_ATTACK)
        .max(poll_game(INPUT_MELEE_ATTACK))
        .max(poll_game(INPUT_MELEE_ATTACK_LIGHT))
        .max(poll_game(INPUT_MELEE_ATTACK_HEAVY))
        .max(presample_atk)
        .max(ps_r2);
    let game_aim = poll_game(INPUT_AIM)
        .max(presample_aim)
        .max(ps_l2);
    let raw_attack = direct_atk.max(game_atk);
    let raw_aim = direct_aim.max(game_aim);

    rt.equipped_ticks = rt.equipped_ticks.saturating_add(1);
    if now.saturating_sub(rt.last_hb_ms) >= 3_000 {
        rt.last_hb_ms = now;
        tracing::info!(
            "chainsaw[hb]: ticks={} pad_conn={pad_conn} ps_pad={ps_pad} ps_r2={ps_r2:.2} ps_l2={ps_l2:.2} ds_usb={} direct_atk={direct_atk:.2} game_atk={game_atk:.2} thr={:.2} direct_aim={direct_aim:.2}",
            rt.equipped_ticks,
            haptics::is_usb_connected(),
            rt.throttle_smooth
        );
    }

    let equip_elapsed = now.saturating_sub(rt.equipped_at_ms);
    let in_pull_start = equip_elapsed < PULL_START_MS;

    // Measure actual player horizontal locomotion speed for gait sway & stationary-vs-moving attack!
    if rt.has_prev_ped_pos {
        let dx = ped_pos.x - rt.prev_ped_pos.x;
        let dy = ped_pos.y - rt.prev_ped_pos.y;
        let step_d = (dx * dx + dy * dy).sqrt();
        if step_d < 4.0 {
            let inst_spd = (step_d / dt).min(9.0);
            rt.speed_smooth += (inst_spd - rt.speed_smooth) * (8.0 * dt).min(1.0);
        }
    }
    rt.prev_ped_pos = ped_pos;
    rt.has_prev_ped_pos = true;

    let move_w = smoothstep((rt.speed_smooth - 0.18) / 1.40);
    let sprint_w = smoothstep((rt.speed_smooth - 2.80) / 2.20);
    if move_w > 0.02 {
        rt.walk_phase =
            (rt.walk_phase + dt * (4.4 + rt.speed_smooth.min(5.5) * 1.15)) % std::f32::consts::TAU;
    }

    let target_thr = if in_pull_start { 0.0 } else { raw_attack };
    let target_aim = if in_pull_start { 0.0 } else { raw_aim };
    rt.throttle_smooth += (target_thr - rt.throttle_smooth) * (10.0 * dt).min(1.0);
    rt.aim_smooth += (target_aim - rt.aim_smooth) * (9.0 * dt).min(1.0);
    rt.contact_kick = (rt.contact_kick - 4.8 * dt).max(0.0);

    let anim_mode = if in_pull_start {
        SawAnimMode::PullStart
    } else if rt.throttle_smooth > 0.20 && rt.aim_smooth > 0.25 {
        rt.sweep_phase = (rt.sweep_phase + dt * 5.2) % std::f32::consts::TAU;
        SawAnimMode::WideSweep
    } else if rt.throttle_smooth > 0.16 && rt.speed_smooth < 0.70 {
        rt.combo_t = (rt.combo_t + dt * 1.45) % 3.0;
        SawAnimMode::StationaryCombo
    } else if rt.throttle_smooth > 0.16 {
        SawAnimMode::SawThrust
    } else {
        rt.combo_t = 0.0;
        SawAnimMode::HoldIdle
    };

    // =========================================================================
    // 4. Classic classic retro / San Andreas Two-Handed Chainsaw Choreography
    //    Anchored to live 3D shoulder midpoint (`sh_mid`) with smooth crouch adaptation
    //    so standing, crouching, stealth-walk, and Jason/Lucia all track with zero lag!
    // =========================================================================
    let posture = anim::measured_posture();
    let sh_mid = posture.sh_mid;
    let crouch_w = posture.crouch_w;
    let is_crouching = if rt.was_crouching {
        crouch_w > 0.35
    } else {
        crouch_w > 0.65
    };
    if is_crouching != rt.was_crouching {
        rt.was_crouching = is_crouching;
        tracing::info!(
            "chainsaw[crouch]: {} crouch (w={crouch_w:.2}, sh=({:.2},{:.2},{:.2}), pelvis_z={:.2}, stand_z={:.2})",
            if is_crouching { "ENTER" } else { "EXIT" },
            sh_mid.x,
            sh_mid.y,
            sh_mid.z,
            posture.pelvis.z,
            posture.stand_sh_z
        );
    }

    let t_s = now as f32 * 0.001;

    // All `tgt_rel_grip` coordinates below are offsets relative to live 3D `sh_mid`!
    let mut tgt_rel_grip: Vec3;
    let tgt_yaw: f32;
    let mut tgt_pitch: f32;
    let tgt_roll: f32;
    let tgt_twist_deg: f32;
    let mut tgt_lean_deg: f32;
    let mut r_clav_drive: f32 = 0.0;
    let mut l_clav_drive: f32 = 0.0;
    let mut pole_l = Vec3::new(-0.85, -0.30, -0.65);
    let mut pole_r = Vec3::new(0.85, -0.45, -0.70);

    match anim_mode {
        SawAnimMode::PullStart => {
            // Left hand cradles the saw nose angled up & slightly inward while right hand yanks the cord!
            let mode_s = equip_elapsed as f32 * 0.001;
            let yank = if (0.04..0.52).contains(&mode_s) {
                ((mode_s - 0.04) / 0.48 * std::f32::consts::PI).sin()
            } else {
                0.0
            };
            let bark_jump = if (0.48..0.80).contains(&mode_s) {
                ((mode_s - 0.48) / 0.32 * std::f32::consts::PI).sin()
            } else {
                0.0
            };
            tgt_rel_grip = Vec3::new(
                0.16 + 0.01 * crouch_w,
                0.15 + 0.04 * crouch_w,
                -0.24 + 0.03 * bark_jump + 0.07 * crouch_w,
            );
            tgt_yaw = -0.42;
            tgt_pitch = 0.20 + 0.08 * bark_jump;
            tgt_roll = -0.24;
            tgt_twist_deg = 14.0 * yank - 6.0 * (1.0 - yank);
            tgt_lean_deg = 4.0 + 3.0 * yank;
            r_clav_drive = -1.0 * yank;
            l_clav_drive = 0.35;
            pole_l = Vec3::new(-0.85, -0.35, -0.55);
            let settle = smoothstep((mode_s - 0.50) / 0.28);
            pole_r = Vec3::new(0.70, -0.80, 0.35).lerp(Vec3::new(0.85, -0.45, -0.65), settle);
        }
        SawAnimMode::HoldIdle => {
            // Classic classic retro `IDLE_csaw`: heavy low right-hip cross-body carry when standing,
            // smoothly tucking higher & forward clear of knees/ground when crouching!
            let breath = (t_s * 2.3).sin();
            let sway_x = rt.walk_phase.sin() * 0.026 * move_w * (1.0 - 0.35 * crouch_w);
            let sway_z = (rt.walk_phase * 2.0).cos() * 0.020 * move_w * (1.0 - 0.35 * crouch_w);
            let sway_roll = rt.walk_phase.sin() * 0.095 * move_w * (1.0 - 0.35 * crouch_w);
            let aim_g = rt.aim_smooth;

            tgt_rel_grip = Vec3::new(
                0.20 - 0.05 * aim_g + sway_x - 0.03 * sprint_w + 0.01 * crouch_w,
                0.11 + 0.05 * aim_g + 0.015 * sprint_w + 0.045 * crouch_w,
                -0.34 + 0.14 * aim_g + 0.010 * breath * (1.0 - move_w) + sway_z
                    - 0.03 * sprint_w
                    + 0.15 * crouch_w * (1.0 - 0.55 * aim_g),
            );
            tgt_yaw = -0.42 * (1.0 - 0.55 * aim_g) - 0.12 * sprint_w + 0.08 * crouch_w;
            tgt_pitch = -0.26 * (1.0 - 0.80 * aim_g) + 0.02 * breath - 0.10 * sprint_w
                + 0.19 * crouch_w * (1.0 - 0.70 * aim_g);
            tgt_roll = -0.17 * (1.0 - 0.45 * aim_g) + sway_roll;
            tgt_twist_deg = -8.0 + 4.0 * aim_g + 3.5 * rt.walk_phase.sin() * move_w;
            tgt_lean_deg = -1.0 + 7.0 * aim_g + 4.0 * sprint_w;
            l_clav_drive = 0.25 * aim_g;
            r_clav_drive = 0.20 * aim_g;
            pole_l = Vec3::new(-0.85, -0.30, -0.65 + 0.20 * aim_g);
            pole_r = Vec3::new(0.85, -0.45, -0.70 + 0.20 * aim_g);
        }
        SawAnimMode::StationaryCombo => {
            // Classic classic retro / San Andreas 3-beat weighted chainsaw combo (`CSAW_1 / 2 / 3`):
            // When crouched, keeps low wind-ups clear of knees & floor while slicing upward!
            let beat = rt.combo_t.floor() as i32;
            let f = rt.combo_t.fract();
            let cy = 0.035 * crouch_w;
            let cz_mid = 0.045 * crouch_w;
            let cz_low = 0.140 * crouch_w;
            match beat {
                0 => {
                    let u = smoothstep(f);
                    tgt_rel_grip = Vec3::new(0.17, 0.13 + cy, -0.24 + cz_mid)
                        .lerp(Vec3::new(0.06, 0.20 + cy, -0.14 + 0.02 * crouch_w), u);
                    tgt_yaw = 0.36 + (-0.58 - 0.36) * u;
                    tgt_pitch = (-0.16 + 0.10 * crouch_w)
                        + (0.14 - (-0.16 + 0.10 * crouch_w)) * u;
                    tgt_roll = 0.14 + (-0.28 - 0.14) * u;
                    tgt_twist_deg = 16.0 + (-22.0 - 16.0) * u;
                    tgt_lean_deg = 10.0;
                    r_clav_drive = 0.55 * u;
                    l_clav_drive = 0.35 * (1.0 - u);
                }
                1 => {
                    let u = smoothstep(f);
                    tgt_rel_grip = Vec3::new(0.06, 0.20 + cy, -0.14 + 0.02 * crouch_w)
                        .lerp(Vec3::new(0.17, 0.12 + cy, -0.23 + cz_mid), u);
                    tgt_yaw = -0.58 + (0.42 - -0.58) * u;
                    tgt_pitch = 0.14 + ((-0.16 + 0.10 * crouch_w) - 0.14) * u;
                    tgt_roll = -0.28 + (0.28 - -0.28) * u;
                    tgt_twist_deg = -22.0 + (20.0 - -22.0) * u;
                    tgt_lean_deg = 11.0;
                    r_clav_drive = 0.45 * (1.0 - u);
                    l_clav_drive = 0.65 * u;
                }
                _ => {
                    let dip_pitch = -0.30 + 0.16 * crouch_w;
                    let start_pitch = -0.16 + 0.10 * crouch_w;
                    if f < 0.32 {
                        let u = smoothstep(f / 0.32);
                        tgt_rel_grip = Vec3::new(0.17, 0.12 + cy, -0.23 + cz_mid)
                            .lerp(Vec3::new(0.15, 0.12 + cy, -0.34 + cz_low), u);
                        tgt_yaw = 0.42 + (-0.24 - 0.42) * u;
                        tgt_pitch = start_pitch + (dip_pitch - start_pitch) * u;
                        tgt_roll = 0.28 + (-0.10 - 0.28) * u;
                        tgt_twist_deg = 20.0 + (-8.0 - 20.0) * u;
                        tgt_lean_deg = 11.0 + 4.0 * u;
                        r_clav_drive = 0.20;
                        l_clav_drive = 0.35;
                    } else if f < 0.78 {
                        let u = smoothstep((f - 0.32) / 0.46);
                        tgt_rel_grip = Vec3::new(0.15, 0.12 + cy, -0.34 + cz_low)
                            .lerp(Vec3::new(0.12, 0.18 + cy, -0.10 + 0.02 * crouch_w), u);
                        tgt_yaw = -0.24 + (-0.10 - -0.24) * u;
                        tgt_pitch = dip_pitch + (0.26 - dip_pitch) * u;
                        tgt_roll = -0.10 + (0.08 - -0.10) * u;
                        tgt_twist_deg = -8.0 + (-4.0 - -8.0) * u;
                        tgt_lean_deg = 15.0 + (6.0 - 15.0) * u;
                        r_clav_drive = 0.65 * u;
                        l_clav_drive = 0.65 * u;
                    } else {
                        let u = smoothstep((f - 0.78) / 0.22);
                        tgt_rel_grip = Vec3::new(0.12, 0.18 + cy, -0.10 + 0.02 * crouch_w)
                            .lerp(Vec3::new(0.17, 0.13 + cy, -0.24 + cz_mid), u);
                        tgt_yaw = -0.10 + (0.36 - -0.10) * u;
                        tgt_pitch = 0.26 + (start_pitch - 0.26) * u;
                        tgt_roll = 0.08 + (0.14 - 0.08) * u;
                        tgt_twist_deg = -4.0 + (16.0 - -4.0) * u;
                        tgt_lean_deg = 6.0 + 4.0 * u;
                        r_clav_drive = 0.30;
                        l_clav_drive = 0.40;
                    }
                }
            }
            pole_l = Vec3::new(-0.95, -0.35, -0.35);
            pole_r = Vec3::new(0.95, -0.45, -0.40);
        }
        SawAnimMode::SawThrust => {
            // Classic GTA San Andreas moving-attack override: forward-braced grinding lunge
            // (adapts cleanly to crouch-walking too!)
            let thrust = smoothstep((rt.throttle_smooth - 0.12) / 0.88);
            let plunge = (t_s * 19.0).sin() * thrust;
            let weave = (t_s * 10.5).sin() * thrust;
            let bob_z = (rt.walk_phase * 2.0).cos() * 0.015 * move_w;
            tgt_rel_grip = Vec3::new(
                0.15 + 0.016 * weave,
                0.15 + 0.045 * thrust + 0.028 * plunge + 0.04 * crouch_w,
                -0.22 + 0.05 * thrust + bob_z + 0.05 * crouch_w,
            );
            tgt_yaw = -0.14 + 0.11 * weave;
            tgt_pitch = -0.05 + 0.06 * plunge + 0.08 * crouch_w;
            tgt_roll = -0.10 + 0.07 * weave;
            tgt_twist_deg = -5.0 + 6.0 * weave;
            tgt_lean_deg = 12.0 * thrust + 3.0;
            r_clav_drive = 0.55 * thrust;
            l_clav_drive = 0.55 * thrust;
            pole_l = Vec3::new(-0.95, -0.35, -0.38);
            pole_r = Vec3::new(0.95, -0.45, -0.42);
        }
        SawAnimMode::WideSweep => {
            // Wide heavy crowd-shred arc (`LT + RT` / `RMB + LMB`) with reach-safe right-side pull-in!
            let s = rt.sweep_phase.sin();
            let c = rt.sweep_phase.cos();
            tgt_rel_grip = Vec3::new(
                0.13 + 0.05 * s,
                0.16 - 0.04 * s.max(0.0) + 0.03 * crouch_w,
                -0.19 + 0.015 * c + 0.04 * crouch_w,
            );
            tgt_yaw = -0.07 + 0.62 * s; // ~ -40 deg .. +32 deg
            tgt_pitch = -0.06 + 0.07 * c + 0.08 * crouch_w;
            tgt_roll = 0.26 * s;
            tgt_twist_deg = 24.0 * s;
            tgt_lean_deg = 11.0;
            r_clav_drive = 0.50 * (-s).max(0.0) + 0.20;
            l_clav_drive = 0.60 * s.max(0.0) + 0.20;
            pole_l = Vec3::new(-0.95, -0.35, -0.35);
            pole_r = Vec3::new(0.95, -0.45, -0.40);
        }
        SawAnimMode::Inactive => {
            tgt_rel_grip = Vec3::new(0.20, 0.11, -0.34);
            tgt_yaw = -0.42;
            tgt_pitch = -0.26;
            tgt_roll = -0.17;
            tgt_twist_deg = -8.0;
            tgt_lean_deg = 0.0;
        }
    }

    // Crouch posture refinement:
    // - Prevent additive forward spine lean from double-folding an already-crouched torso
    // - Raise elbow poles cleanly above crouched thighs so elbows never clip knees!
    if crouch_w > 0.001 {
        if tgt_lean_deg > 0.0 {
            tgt_lean_deg *= 1.0 - 0.70 * crouch_w;
        }
        pole_l = Vec3::new(
            pole_l.x - 0.12 * crouch_w,
            pole_l.y,
            (pole_l.z + 0.38 * crouch_w).min(-0.10),
        );
        if anim_mode != SawAnimMode::PullStart {
            pole_r = Vec3::new(
                pole_r.x + 0.12 * crouch_w,
                pole_r.y,
                (pole_r.z + 0.38 * crouch_w).min(-0.10),
            );
        }
    }

    // Contact bite recoil kickback + torso brace when blade chews through flesh or metal!
    let bite_chatter = (t_s * 115.0).sin() * rt.contact_kick;
    tgt_rel_grip = tgt_rel_grip.add(Vec3::new(
        0.008 * bite_chatter,
        -0.022 * rt.contact_kick,
        0.018 * rt.contact_kick + 0.006 * bite_chatter,
    ));
    tgt_pitch += 0.06 * rt.contact_kick;
    tgt_lean_deg += 3.5 * rt.contact_kick * (1.0 - 0.60 * crouch_w);

    // Smoothly interpolate stance offsets relative to live `sh_mid` for weighty inertia between
    // modes while tracking standing <-> crouching vertical/forward motion with ZERO lag!
    let blend = if !rt.pose_init {
        rt.pose_init = true;
        1.0
    } else {
        (14.0 * dt).min(1.0)
    };
    rt.cur_grip_obj = rt.cur_grip_obj.lerp(tgt_rel_grip, blend);
    rt.cur_yaw += (tgt_yaw - rt.cur_yaw) * blend;
    rt.cur_pitch += (tgt_pitch - rt.cur_pitch) * blend;
    rt.cur_roll += (tgt_roll - rt.cur_roll) * blend;
    rt.cur_twist_deg += (tgt_twist_deg - rt.cur_twist_deg) * blend;
    rt.cur_lean_deg += (tgt_lean_deg - rt.cur_lean_deg) * blend;

    let (sy, cy) = rt.cur_yaw.sin_cos();
    let (sp, cp) = rt.cur_pitch.sin_cos();
    let fwd_obj = Vec3::new(sy * cp, cy * cp, sp).normalize_or(Vec3::FWD);
    let right_flat = fwd_obj.cross(Vec3::UP).normalize_or(Vec3::RIGHT);
    let up_flat = right_flat.cross(fwd_obj).normalize_or(Vec3::UP);
    let (sr, cr) = rt.cur_roll.sin_cos();
    let right_obj = right_flat
        .scale(cr)
        .add(up_flat.scale(-sr))
        .normalize_or(right_flat);
    let up_obj = right_obj.cross(fwd_obj).normalize_or(up_flat);

    // 2-stroke physical vibration jitter in object space
    let vib_m = 0.0018 + 0.0040 * rt.throttle_smooth + 0.0095 * rt.contact_kick;
    let vib_obj = right_obj
        .scale((t_s * 68.0).sin() * vib_m)
        .add(up_obj.scale((t_s * 83.0).cos() * vib_m));
    let grip_obj = sh_mid.add(rt.cur_grip_obj).add(vib_obj);

    // Exact right-handed orthonormal basis in character object space (`det = +1`):
    //   local -X = blade forward -> col0 = -fwd_obj
    //   local +Y = blade right   -> col1 = +right_obj
    //   local +Z = top handle up -> col2 = +up_obj
    let col0_obj = fwd_obj.scale(-1.0);
    let col1_obj = right_obj;
    let col2_obj = up_obj;

    let origin_obj = grip_obj
        .sub(col0_obj.scale(LOCAL_REAR_GRIP.x))
        .sub(col1_obj.scale(LOCAL_REAR_GRIP.y))
        .sub(col2_obj.scale(LOCAL_REAR_GRIP.z));

    let local_to_obj = |lp: Vec3| -> Vec3 {
        origin_obj
            .add(col0_obj.scale(lp.x))
            .add(col1_obj.scale(lp.y))
            .add(col2_obj.scale(lp.z))
    };

    // Exact 3D IK handle targets in character object space:
    let top_handle_obj = local_to_obj(LOCAL_TOP_HANDLE);
    let target_l_hand_obj = top_handle_obj;
    let target_r_hand_obj = if in_pull_start {
        // Crisp single-yank starter cord pull synced to the Vice City ignition bark,
        // then snapping cleanly back onto the rear throttle handle!
        let mode_s = equip_elapsed as f32 * 0.001;
        let pull = if (0.04..0.52).contains(&mode_s) {
            ((mode_s - 0.04) / 0.48 * std::f32::consts::PI).sin()
        } else {
            0.0
        };
        let settle = smoothstep((mode_s - 0.50) / 0.28);
        let cord_pos = local_to_obj(LOCAL_PULL_CORD)
            .add(Vec3::new(0.26 * pull, -0.18 * pull, 0.22 * pull));
        cord_pos.lerp(grip_obj, settle)
    } else {
        grip_obj
    };

    // Drive spine, head counter-rotation, clavicles, and BOTH arms with exact 2-bone analytical IK!
    anim::set_equipped(
        ped,
        SawPoseParams {
            mode: anim_mode,
            target_r_hand_obj,
            target_l_hand_obj,
            pole_r_obj: pole_r,
            pole_l_obj: pole_l,
            torso_twist_deg: rt.cur_twist_deg,
            torso_lean_deg: rt.cur_lean_deg,
            r_clav_drive,
            l_clav_drive,
        },
    );

    // Transform the EXACT same object-space chainsaw matrix into world space (zero-lag hand lock!)
    let ped_right = entity_right(ped);
    let ped_fwd = entity_forward(ped);
    let ped_up = entity_up(ped);

    let obj_dir_to_world = |v: Vec3| -> Vec3 {
        ped_right
            .scale(v.x)
            .add(ped_fwd.scale(v.y))
            .add(ped_up.scale(v.z))
    };
    let obj_pt_to_world = |v: Vec3| -> Vec3 { ped_pos.add(obj_dir_to_world(v)) };

    let col0_w = obj_dir_to_world(col0_obj).normalize_or(ped_fwd.scale(-1.0));
    let col1_w = obj_dir_to_world(col1_obj).normalize_or(ped_right);
    let col2_w = obj_dir_to_world(col2_obj).normalize_or(ped_up);
    let origin_w = obj_pt_to_world(origin_obj);

    if rt.cobj != 0 && is_live_cobject(rt.cobj) {
        let _ = set_cobject_matrix(rt.cobj, col0_w, col1_w, col2_w, origin_w);
    }

    let blade_base = obj_pt_to_world(local_to_obj(LOCAL_BLADE_BASE));
    let blade_tip = obj_pt_to_world(local_to_obj(LOCAL_BLADE_TIP));
    let exhaust_pos = obj_pt_to_world(local_to_obj(LOCAL_EXHAUST));
    let gore_vfx_on = GORE_VFX_ON.load(Ordering::Acquire);
    if gore_vfx_on && !rt.ptfx_loaded {
        rt.ptfx_loaded = has_named_ptfx_asset_loaded(PTFX_ASSET_CORE);
    }
    let ptfx_ready = gore_vfx_on && rt.ptfx_loaded;

    // 2-stroke exhaust smoke puffs when revving high
    if ptfx_ready
        && !in_pull_start
        && rt.throttle_smooth > 0.55
        && now.saturating_sub(rt.last_exhaust_ms) >= 180
    {
        rt.last_exhaust_ms = now;
        let _ = spawn_ptfx_at_coord(PTFX_ASSET_CORE, FX_EXHAUST_SMOKE, exhaust_pos, Vec3::ZERO, 0.25);
    }

    // =========================================================================
    // 5. Continuous Blade Hit Detection, Native Gore/Dismemberment & Blood VFX!
    // =========================================================================
    let mut contact_mode: u32 = 0;

    if !in_pull_start && rt.throttle_smooth > 0.18 {
        rt.ped_hits.retain(|h| now.saturating_sub(h.last_hit_ms) < 8_000);

        let blade_mid = blade_base.lerp(blade_tip, 0.5);
        rt.hit_peds.clear();
        let mut peds_scanned: usize = 0;
        let mut nearest_ped_dist: f32 = 999.0;
        let mut nearest_blade_dist: f32 = 999.0;
        for_each_pool_item(RVA_PED_POOL, 2048, |_idx, target| {
            if target == ped {
                return;
            }
            if rd::<u8>(target + ENT_KIND_OFF).unwrap_or(0) != 3 {
                return;
            }
            let Some(tpos) = entity_world_pos(target) else {
                return;
            };
            peds_scanned += 1;
            let dist_mid = tpos.dist(blade_mid);
            if dist_mid < nearest_ped_dist {
                nearest_ped_dist = dist_mid;
            }
            if dist_mid > 3.2 {
                return;
            }
            let cap_bot = Vec3::new(tpos.x, tpos.y, tpos.z - 0.95);
            let cap_top = Vec3::new(tpos.x, tpos.y, tpos.z + 0.90);
            let (contact_pt, d2) =
                closest_segment_to_vertical_capsule(blade_base, blade_tip, cap_bot, cap_top);
            let d = d2.sqrt();
            if d < nearest_blade_dist {
                nearest_blade_dist = d;
            }
            if d2 <= 0.65 * 0.65 {
                rt.hit_peds.push((target, contact_pt, d));
            }
        });

        if now.saturating_sub(rt.last_diag_ms) >= 1_000 {
            rt.last_diag_ms = now;
            tracing::info!(
                "chainsaw[saw]: raw_atk={raw_attack:.2} thr={:.2} mode={anim_mode:?} peds_scanned={peds_scanned} nearest_m={nearest_ped_dist:.2} blade_d={nearest_blade_dist:.2} hits={} ptfx_ready={ptfx_ready}",
                rt.throttle_smooth,
                rt.hit_peds.len()
            );
        }

        let cur_throttle = rt.throttle_smooth;
        for hit_idx in 0..rt.hit_peds.len() {
            let (victim, contact_pt, _blade_d) = rt.hit_peds[hit_idx];
            contact_mode = 1;
            rt.contact_kick = 1.0;

            let entry_idx = if let Some(i) = rt.ped_hits.iter().position(|h| h.ped == victim) {
                i
            } else {
                rt.ped_hits.push(PedHitTracker {
                    ped: victim,
                    last_hit_ms: 0,
                    hit_count: 0,
                    severed_mask: 0,
                });
                rt.ped_hits.len() - 1
            };

            let prev_hits = rt.ped_hits[entry_idx].hit_count;
            let tick_cd = if prev_hits > 8 { 250 } else { SAW_TICK_COOLDOWN_MS };
            if now.saturating_sub(rt.ped_hits[entry_idx].last_hit_ms) >= tick_cd {
                rt.ped_hits[entry_idx].last_hit_ms = now;
                rt.ped_hits[entry_idx].hit_count = rt.ped_hits[entry_idx].hit_count.saturating_add(1);
                let hit_count = rt.ped_hits[entry_idx].hit_count;
                let mut severed_mask = rt.ped_hits[entry_idx].severed_mask;

                // Probe the victim's real limb/head bone closest to the spinning chainsaw bar!
                let (gore_bone, limb_bit, is_head, bone_pos) =
                    closest_victim_gore_bone(victim, contact_pt);
                let dmg = ((PED_DAMAGE_PER_TICK as f32) * (0.75 + 0.65 * cur_throttle)) as u32;

                // 1. Apply real native shotgun-class trauma with exact hit bone & player attribution!
                apply_damage_to_ped(
                    victim,
                    ped,
                    dmg.max(28),
                    gore_bone,
                    WEAPON_SHOTGUN_DOUBLE,
                    false,
                );

                // 2. Direct the Xbox title `CDismembermentMgr::ExecuteDismemberment` (`0x033A_8E00`):
                //    Physically severs limbs & explodes heads with real `vfx_gore_meshes` stumps,
                //    flying severed chunks, and arterial blood!
                if gore_vfx_on {
                    let imp = ped_fwd.scale(5.0).add(ped_up.scale(2.0));
                    let spin = ped_right.scale(4.0);
                    let mut to_sever: [u32; 2] = [0; 2];
                    let mut to_sever_len: usize = 0;

                    if is_head && (severed_mask & (1 << LIMB_BIT_HEAD)) == 0 {
                        to_sever[to_sever_len] = LIMB_BIT_HEAD;
                        to_sever_len += 1;
                    } else if hit_count == 1 || hit_count == 2 {
                        if (severed_mask & (1 << limb_bit)) == 0 {
                            to_sever[to_sever_len] = limb_bit;
                            to_sever_len += 1;
                        }
                    } else if hit_count == 3 {
                        // Sever opposite arm!
                        let opp = if limb_bit == LIMB_BIT_R_UPPERARM || limb_bit == LIMB_BIT_R_FOREARM {
                            LIMB_BIT_L_UPPERARM
                        } else {
                            LIMB_BIT_R_UPPERARM
                        };
                        if (severed_mask & (1 << opp)) == 0 {
                            to_sever[to_sever_len] = opp;
                            to_sever_len += 1;
                        }
                    } else if hit_count == 4 {
                        // Sever legs during sustained sawing!
                        for leg in [LIMB_BIT_R_THIGH, LIMB_BIT_L_THIGH] {
                            if (severed_mask & (1 << leg)) == 0 {
                                to_sever[to_sever_len] = leg;
                                to_sever_len += 1;
                            }
                        }
                    } else if hit_count == 5 && (severed_mask & (1 << LIMB_BIT_HEAD)) == 0 {
                        // Finisher decapitation!
                        to_sever[to_sever_len] = LIMB_BIT_HEAD;
                        to_sever_len += 1;
                    }

                    let severed_now = to_sever_len > 0;
                    if severed_now {
                        haptics::trigger_sever_kick();
                        let bits = &to_sever[..to_sever_len];
                        let ok = execute_dismemberment(victim, ped, bits, imp, spin);
                        for &b in bits {
                            severed_mask |= 1 << b;
                        }
                        rt.ped_hits[entry_idx].severed_mask = severed_mask;
                        tracing::info!(
                            "chainsaw[gore]: ExecuteDismemberment ped={victim:#x} bits={bits:?} hit={hit_count} -> ok={ok}"
                        );
                        if ptfx_ready && bits.contains(&LIMB_BIT_HEAD) {
                            let _ = spawn_ptfx_at_coord(
                                PTFX_ASSET_CORE,
                                FX_HEAD_BURST,
                                bone_pos,
                                Vec3::ZERO,
                                1.50,
                            );
                        }
                    }

                    // 3. Continuous high-pressure `core` arterial blood fountain & bladed spray
                    //    (globally rate-capped at ~11 Hz across crowds so drawcalls never spike!).
                    if ptfx_ready && (severed_now || now.saturating_sub(rt.last_blood_vfx_ms) >= 85) {
                        rt.last_blood_vfx_ms = now;
                        let primary_fx = match hit_count % 4 {
                            0 => FX_ARTERIAL_SPURT,
                            1 => FX_BLADED_SPRAY,
                            2 => FX_BLADED_SPLASH,
                            _ => FX_SHARP_TRAIL,
                        };
                        let _ = spawn_ptfx_at_coord(
                            PTFX_ASSET_CORE,
                            primary_fx,
                            contact_pt,
                            Vec3::ZERO,
                            1.45,
                        );
                        if hit_count <= 5 {
                            let _ = spawn_ptfx_at_coord(
                                PTFX_ASSET_CORE,
                                FX_BLADED_SQUIRT,
                                bone_pos,
                                Vec3::ZERO,
                                1.35,
                            );
                        }
                    }
                }
            }
        }

        // Vehicle metallic spark grinding when not cutting a ped
        if contact_mode == 0 {
            let mut spark_pt: Option<Vec3> = None;
            for_each_pool_item(RVA_VEHICLE_POOL, 512, |_idx, veh| {
                if spark_pt.is_some() {
                    return;
                }
                if rd::<u8>(veh + ENT_KIND_OFF).unwrap_or(0) != 2 {
                    return;
                }
                let Some(vpos) = entity_world_pos(veh) else {
                    return;
                };
                let dx = (blade_tip.x - vpos.x).abs();
                let dy = (blade_tip.y - vpos.y).abs();
                let dz = (blade_tip.z - vpos.z).abs();
                if dx * dx + dy * dy <= 2.15 * 2.15 && dz <= 1.15 {
                    spark_pt = Some(blade_tip);
                }
            });

            if let Some(sp) = spark_pt {
                contact_mode = 2;
                rt.contact_kick = 0.85;
                if ptfx_ready && now.saturating_sub(rt.last_spark_ms) >= 60 {
                    rt.last_spark_ms = now;
                    let fx = if (now / 60) % 2 == 0 { FX_SPARK_DIR } else { FX_SPARK_BURST };
                    let _ = spawn_ptfx_at_coord(PTFX_ASSET_CORE, fx, sp, Vec3::ZERO, 1.30);
                }
            }
        }
    }

    // 6. Controller rumble (Off / Low / Medium / High) + DualSense USB HD Haptics + DualSense Adaptive Triggers
    let rumble_idx = RUMBLE_CHOICE.load(Ordering::Acquire);
    if rumble_idx > 0 && now.saturating_sub(rt.last_rumble_ms) >= 70 {
        let base_intensity = if in_pull_start {
            65.0
        } else if contact_mode != 0 {
            240.0
        } else if rt.throttle_smooth > 0.20 {
            55.0 + 115.0 * rt.throttle_smooth
        } else {
            0.0
        };
        let scale = RUMBLE_SCALES[rumble_idx.min(RUMBLE_SCALES.len() - 1)];
        let intensity = (base_intensity * scale).round().clamp(0.0, 255.0) as i32;
        if intensity > 0 {
            rt.last_rumble_ms = now;
            set_pad_shake(0, 85, intensity);
        }
    }

    let wide_sweep = matches!(anim_mode, SawAnimMode::WideSweep);
    let sweep_pan = if wide_sweep { rt.sweep_phase.sin() } else { 0.0 };
    haptics::set_state(true, false, rt.throttle_smooth, contact_mode, sweep_pan);
    dualsense::update_triggers(
        BASE.load(Ordering::Acquire),
        dualsense::classify_trigger_state(
            true,
            DS_TRIGGERS_ON.load(Ordering::Acquire),
            in_pull_start,
            rt.throttle_smooth,
            contact_mode,
            wide_sweep,
        ),
    );

    // 7. Push real-time RPM + contact load to the 48 kHz 2-stroke audio synthesizer thread
    audio::set_state(true, false, rt.throttle_smooth, contact_mode);
    true
}
