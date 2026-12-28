//! Classic Mode: free-roam combat and karma mods (executable base `0x140000000`).
//!
//! Off by default unless enabled via environment variables:
//! - `BBC_MOD_FREE_KARMA=1`:
//!   Protects reputation (`Temperament`) and the partner's `Relationship` score from
//!   all negative events (rampages / killing NPCs), prevents permanent relationship
//!   breakdown or Irredeemable lockout, and cleans existing negative/Irredeemable
//!   saves on load so you can get the good ending while playing classic style.
//! - `BBC_MOD_FREE_COMBAT=1`:
//!   Removes restricted-area shooting/weapon lockouts (neighborhoods, clubs like
//!   nightclubs, safehouses, interiors) and allows aiming at, shooting,
//!   and killing non-essential protected/unkillable NPCs while keeping essential
//!   NPCs protected (the local player, both protagonists, active squad/group companions,
//!   and `REL_PLAYER_ALLY` mission allies).
//! - `BBC_MOD_KILL_ALLIES=1` (optional, requires `BBC_MOD_FREE_COMBAT=1`):
//!   Also allows shooting `REL_PLAYER_ALLY` NPCs (still keeps player, both protagonists,
//!   and active squad/group companions protected).

use std::cell::Cell;
use std::collections::HashSet;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

// ============================================================================
// Verified RVAs (the executable, preferred base 0x140000000)
// ============================================================================

// --- Part A: reputation (Temperament) & Relationship ---
const G_TEMPERAMENT_MGR_RVA: usize = 0x0a94_b7a8;
const G_TUNABLE_CTX_RVA: usize = 0x0aae_3b70;

const TEMP_APPLY_EVENT_RVA: usize = 0x0284_8910;
const TEMP_APPLY_EVENT_ENTRY: [u8; 19] = [
    0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53,
    0x48, 0x81, 0xec, 0x58, 0x01, 0x00, 0x00,
];

const TEMP_LOOKUP_CFG_RVA: usize = 0x0284_8630;
const TEMP_GET_TIER_RVA: usize = 0x051c_cc70;
const TEMP_ADJUST_DELTA_RVA: usize = 0x0284_8cb0;
const TEMP_FIND_ENTRY_RVA: usize = 0x01b3_6c20;

const REL_APPLY_EVENT_RVA: usize = 0x0285_2070;
const REL_APPLY_EVENT_ENTRY: [u8; 19] = [
    0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53,
    0x48, 0x81, 0xec, 0xd8, 0x00, 0x00, 0x00,
];

const REL_APPLY_EVENT2_RVA: usize = 0x0285_2360;
const REL_APPLY_EVENT2_ENTRY: [u8; 19] = [
    0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53,
    0x48, 0x81, 0xec, 0xe8, 0x00, 0x00, 0x00,
];

const REL_SET_SCORE_RVA: usize = 0x0285_1bd0;
const REL_SET_SCORE_ENTRY: [u8; 12] = [
    0x41, 0x56, 0x56, 0x57, 0x53,
    0x48, 0x81, 0xec, 0xd8, 0x00, 0x00, 0x00,
];

const REL_BREAK_RVA: usize = 0x0285_1f70;
const REL_BREAK_ENTRY: [u8; 9] = [
    0x56, 0x57,
    0x48, 0x81, 0xec, 0xd8, 0x00, 0x00, 0x00,
];

const REL_LOCK_RVA: usize = 0x0285_2000;
const REL_LOCK_ENTRY: [u8; 9] = [
    0x56, 0x57,
    0x48, 0x81, 0xec, 0xd8, 0x00, 0x00, 0x00,
];

const REL_GET_PHASE2_THRESHOLD_RVA: usize = 0x0285_1ee0;

const TEMP_SAVE_LOAD_RVA: usize = 0x0285_2bc0;
const TEMP_SAVE_LOAD_ENTRY: [u8; 16] = [
    0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53,
    0x48, 0x83, 0xec, 0x58,
];

const TUNABLE_HASH_RVA: usize = 0x01db_e9c0;
const TUNABLE_SALT_RVA: usize = 0x0001_9da0;
const TUNABLE_GET_I32_RVA: usize = 0x051c_ce80;
const TUNABLE_GET_F32_RVA: usize = 0x019b_ce10;

const TEMP_TUNABLE_NS: u32 = 0xb3d8_d3f0;
const TEMP_MAX_VALUE_HASH: u32 = 0x8c3c_a0d0;

const REL_TUNABLE_NS: u32 = 0xab13_47a3;
const REL_DROP_TIER_HASH: u32 = 0x9745_2f44;
const REL_RAISE_TIER_HASH: u32 = 0x3946_5b8f;

// Struct offsets on g_TemperamentMgr / CTemperamentData
const MGR_CONFIG_OFF: usize = 0x140;
const MGR_TEMP_BUCKETS_COUNT_OFF: usize = 0x148;
const MGR_TEMP_BUCKETS_PTR_OFF: usize = 0x150;
const MGR_REL_SCORE_OFF: usize = 0x17c;
const MGR_REL_JASON_METER_OFF: usize = 0x180;
const MGR_REL_LUCIA_METER_OFF: usize = 0x184;
const MGR_REL_MAX_OFF: usize = 0x188;
const MGR_REL_MIN_OFF: usize = 0x18c;
const MGR_REL_BROKEN_OFF: usize = 0x190;
const MGR_REL_LOCKED_OFF: usize = 0x191;
const CFG_TEMP_MAX_OFF: usize = 0x24;
const CFG_REL_BUCKETS_COUNT_OFF: usize = 0x78;
const CFG_REL_BUCKETS_PTR_OFF: usize = 0x80;
const TEMP_MODE_OFF: usize = 0x140;
const TEMP_VALUE_OFF: usize = 0x144;
const TEMP_STATE_OFF: usize = 0x148;
const TEMP_LOCKED_OFF: usize = 0x14d;
const TEMP_STATE_IRREDEEMABLE: i32 = 3;
const REL_SCORE_MAX: i32 = 100;

// --- Part B: Free Combat (Weapon/Area Lockouts & Non-Essential NPC Protection) ---
const PLAYER_PED_RVA: usize = 0x0ab5_6e38;

const GET_WEAPON_BLOCK_REASON_RVA: usize = 0x0063_2380;
const GET_WEAPON_BLOCK_REASON_ENTRY: [u8; 6] = [0x56, 0x57, 0x48, 0x83, 0xec, 0x28];

const DISABLE_PLAYER_FIRING_RVA: usize = 0x0451_2980;
const DISABLE_PLAYER_FIRING_ENTRY: [u8; 7] = [0x53, 0x48, 0x83, 0xec, 0x20, 0x89, 0xd3];

const DISABLE_CONTROL_ACTION_RVA: usize = 0x04be_d290;
const DISABLE_CONTROL_ACTION_ENTRY: [u8; 14] = [
    0x41, 0x57, 0x41, 0x56, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53,
    0x48, 0x83, 0xec, 0x30,
];

const DISABLE_RELATED_CONTROLS_RVA: usize = 0x04be_d5a0;
const DISABLE_RELATED_CONTROLS_ENTRY: [u8; 9] = [
    0x56, 0x57, 0x53, 0x48, 0x83, 0xec, 0x30, 0x89, 0xd6,
];

const CANNOT_FIRE_AT_PED_RVA: usize = 0x027f_e400;
const CANNOT_FIRE_AT_PED_ENTRY: [u8; 10] = [
    0x41, 0x56, 0x56, 0x57, 0x55, 0x53, 0x48, 0x83, 0xec, 0x30,
];

const IS_ENTITY_IMMUNE_RVA: usize = 0x0462_6d50;
const IS_ENTITY_IMMUNE_ENTRY: [u8; 14] = [
    0x41, 0x57, 0x41, 0x56, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53,
    0x48, 0x83, 0xec, 0x40,
];

const SET_ENTITY_INVINCIBLE_RVA: usize = 0x02b8_3ac0;
const SET_ENTITY_INVINCIBLE_ENTRY: [u8; 6] = [0x56, 0x53, 0x48, 0x83, 0xec, 0x48];

const SET_RESERVE_LOCKED_RVA: usize = 0x04be_0ed0;
const SET_RESERVE_LOCKED_ENTRY: [u8; 7] = [0x56, 0x57, 0x53, 0x48, 0x83, 0xec, 0x50];

const CAN_BE_DAMAGED_RVA: usize = 0x0195_ac80;
const CAN_BE_DAMAGED_ENTRY: [u8; 9] = [0x56, 0x57, 0x48, 0x83, 0xec, 0x38, 0x48, 0x89, 0xce];

const VOLUMELOCK_CHECK_MASK_RVA: usize = 0x0057_78d0;
const VOLUMELOCK_CHECK_MASK_ENTRY: [u8; 12] = [
    0x41, 0x56, 0x56, 0x57, 0x53, 0x48, 0x81, 0xec, 0xb8, 0x02, 0x00, 0x00,
];

const VOLUMELOCK_CHECK_BIT_RVA: usize = 0x04f6_8bd0;
const VOLUMELOCK_CHECK_BIT_ENTRY: [u8; 6] = [0x56, 0x57, 0x48, 0x83, 0xec, 0x58];

const CAN_EQUIP_WEAPON_RVA: usize = 0x0146_6850;
const CAN_EQUIP_WEAPON_ENTRY: [u8; 19] = [
    0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53,
    0x48, 0x81, 0xec, 0xd8, 0x00, 0x00, 0x00,
];

const VOLUMELOCK_ACCUMULATE_RVA: usize = 0x040f_3260;
const VOLUMELOCK_ACCUMULATE_ENTRY: [u8; 9] = [
    0x56, 0x57, 0x48, 0x83, 0xec, 0x28, 0x48, 0x89, 0xce,
];

const VOLUMELOCK_SPATIAL_RVA: usize = 0x0528_9370;
const VOLUMELOCK_SPATIAL_ENTRY: [u8; 13] = [
    0x48, 0x83, 0xec, 0x38, 0xc5, 0xf8, 0x28, 0x01, 0x48, 0x8d, 0x4c, 0x24, 0x20,
];

const CAN_STEAL_VEHICLE_RVA: usize = 0x040f_a440;
const CAN_STEAL_VEHICLE_ENTRY: [u8; 7] = [0x56, 0x57, 0x53, 0x48, 0x83, 0xec, 0x30];

const GET_WEAPON_BLOCK_INNER_RVA: usize = 0x0379_e800;
const GET_WEAPON_BLOCK_INNER_ENTRY: [u8; 8] = [0x56, 0x57, 0x55, 0x53, 0x48, 0x83, 0xec, 0x38];

const ZONE_COMBAT_BLOCK_RVA: usize = 0x008e_c540;
const ZONE_COMBAT_BLOCK_ENTRY: [u8; 13] = [
    0x41, 0x56, 0x56, 0x57, 0x55, 0x53, 0x48, 0x81, 0xec, 0x80, 0x00, 0x00, 0x00,
];

const CAN_FIRE_AT_TARGET_RVA: usize = 0x037b_5720;
const CAN_FIRE_AT_TARGET_ENTRY: [u8; 9] = [0x56, 0x57, 0x48, 0x83, 0xec, 0x28, 0x48, 0x89, 0xd6];

const CAN_ATTACK_TARGET_RVA: usize = 0x0379_e6e0;
const CAN_ATTACK_TARGET_ENTRY: [u8; 13] = [
    0x41, 0x56, 0x56, 0x57, 0x55, 0x53, 0x48, 0x83, 0xec, 0x30, 0x49, 0x89, 0xd6,
];

const SET_VEHICLE_LOCK_STATE_RVA: usize = 0x00fc_5030;
const SET_VEHICLE_LOCK_STATE_ENTRY: [u8; 16] = [
    0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53,
    0x48, 0x83, 0xec, 0x28,
];

/// `0x14012ac20`: "is gameplay condition 0x2c790e9c on" (looks the hash up in the condition set at
/// `[0x14999abd8]`). Its four callers are all weapon code: GetWeaponBlockReasonInner (reason 0x9, the
/// neighborhood no-weapons hold), the holster state at `0x1400b346c`, CPlayerInfo weapon state at
/// `0x14012abed`, and the HUD's combined restriction flag at `0x14073d41a`. FREE_COMBAT makes it answer
/// "off": `mov rax,[rip+0x986ffb1]` -> `xor eax,eax; ret; int3 x4`.
const NO_COMBAT_TAG_CHECK_RVA: usize = 0x0012_ac20;
const NO_COMBAT_TAG_CHECK_OLD: [u8; 7] = [0x48, 0x8b, 0x05, 0xb1, 0xff, 0x86, 0x09];
const NO_COMBAT_TAG_CHECK_NEW: [u8; 7] = [0x31, 0xc0, 0xc3, 0xcc, 0xcc, 0xcc, 0xcc];

/// `0x14089f650`: the player's "defensive" test, `fn(ped, flags_cb3) -> u8`, flags being
/// `[[CPlayerInfo+0x10a8]+0xcb3]`: bit 0x20 set and a record in `[comp19(ped)+0x88]` (the same list
/// that gave block reason 0x2e) -> defensive. The crosshair's sfSetTargetDefensive comes from it
/// (0x1427f24cc, a test run: defensive 1 while aiming), and so do 0x14089f610 / 0x1440fb720 /
/// 0x14089ea20, which the gun task's condition 0x1436fc660 reads. FREE_COMBAT: never for the player.
const DEFENSIVE_TEST_RVA: usize = 0x0089_f650;
const DEFENSIVE_TEST_ENTRY: [u8; 6] = [0x56, 0x57, 0x48, 0x83, 0xec, 0x28];
static ORIG_DEFENSIVE_TEST: AtomicUsize = AtomicUsize::new(0);

/// The three "defensive / keep the weapon down" answers of the player's targeting state
/// (`[CPlayerInfo+0x10a8]`, `[this+8]` = its ped), each `fn(this) -> u8`, 1 = held back:
/// - 0x14089f610: `[+0xcb1]&0x70`, `[+0xcb3]` bit 7, or 0x14089f650; read by the gun task's condition
///   0x1436fc660 (state 0x1d) and the targeting update 0x14089e63d.
/// - 0x14089ea20: `[+0xcb1]&0x60`, or 0x14089f650 / bit 7; read by 0x14089e64f / 0x14089e954.
/// - 0x1440fb720: the same plus task 0x15e with a record in comp19+0x88; read by 0x14089e661 /
///   0x14089e682 (targeting-allowed bits `[+0xcb2]` 0x04 / 0x08) and the weapon-raise value 0x142c7d470.
/// A test run: with only 0x14089f650 cleared the gun still stayed down (no crosshair).
const HOLD_BACK_RVAS: [(usize, &[u8], &str); 3] = [
    (0x0089_f610, &[0x53, 0x48, 0x83, 0xec, 0x20], "HoldBack_f610"),
    (0x0089_ea20, &[0x56, 0x57, 0x53, 0x48, 0x83, 0xec, 0x20], "HoldBack_ea20"),
    (0x040f_b720, &[0x56, 0x57, 0x53, 0x48, 0x83, 0xec, 0x20], "HoldBack_fb720"),
];
static ORIG_HOLD_BACK: [AtomicUsize; 3] = [const { AtomicUsize::new(0) }; 3];

/// 0x1427f23c0: the crosshair state for a ped, `fn(hud, ped, weapon, out_defensive *u8) -> u32`,
/// called by the crosshair model update 0x140bbb2a7; `*out` becomes the model's 0x89eba74c field
/// (0x140bbb9f8), shown as sfSetTargetDefensive = the blocked crosshair. Besides 0x14089f650 it sets
/// the byte from what is in front of the player (0x1427f2afd, 0x1427f33a3): a test run read 0 at
/// the aim, then 1 again 50 ms later. FREE_COMBAT: always 0 for the player. (The crosshair type
/// 0x797ef586 is the weapon's own, [weapon+0x10]+0x254 in 0x1405cb9b9: not the block.)
const RETICLE_STATE_RVA: usize = 0x027f_23c0;
const RETICLE_STATE_ENTRY: [u8; 19] = [
    0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53, 0x48, 0x81, 0xec, 0x58, 0x04, 0x00, 0x00,
];
static ORIG_RETICLE_STATE: AtomicUsize = AtomicUsize::new(0);

/// The control map's own "disable this input" (0x14198c8a0, 70 callers: scripts' DISABLE_CONTROL_ACTION
/// 0x144bed2e6 and the game's own code) and "disable it and its related inputs" (0x140e77590, 7 callers,
/// DISABLE_RELATED_CONTROLS 0x144bed5e3), both `fn(map, id *[u8;4], flag)`. An earlier version hooked only the two
/// script natives; in testing: the gun raises but will not fire. FREE_COMBAT: neither may disable a
/// combat input. `id` is what 0x140b1b050(map, &id, hash) gives for an input hash (u16 + u8, 0 = none).
const INPUT_DISABLE_RVA: usize = 0x0198_c8a0;
const INPUT_DISABLE_RELATED_RVA: usize = 0x00e7_7590;
const INPUT_DISABLE_ENTRY: [u8; 9] = [0x41, 0x56, 0x56, 0x57, 0x53, 0x48, 0x83, 0xec, 0x28];
const INPUT_ID_OF_HASH_RVA: usize = 0x00b1_b050;
static ORIG_INPUT_DISABLE: AtomicUsize = AtomicUsize::new(0);
static ORIG_INPUT_DISABLE_RELATED: AtomicUsize = AtomicUsize::new(0);
static COMBAT_INPUT_IDS: Mutex<Vec<(usize, Vec<u32>)>> = Mutex::new(Vec::new());
static CLUB_STAGE_INPUT_IDS: Mutex<Vec<(usize, Vec<u32>)>> = Mutex::new(Vec::new());

/// `0x140d66160`: `CanPedEnterVehicle(veh_comp, ped, allow_hard_lock, allow_break_in) -> u8`
/// (24 callers including `0x140971932` and the steal/break-in prompt check `0x1440f9bee`/`0x1440f9c05`).
const CAN_PED_ENTER_VEH_RVA: usize = 0x00d6_6160;
const CAN_PED_ENTER_VEH_ENTRY: [u8; 10] = [
    0x41, 0x56, 0x56, 0x57, 0x55, 0x53, 0x48, 0x83, 0xec, 0x20,
];

/// `0x140d66390`: `IsEntityBlockedByVolumeLockBit(entity, bit, ped) -> u8` (5 callers, invokes
/// `0x145289540` directly bypassing the player VolumeLock hooks):
/// - `0x140d662a0` (bits `0x12`, `0x13`: block breaking into/stealing locked vehicles in zone)
/// - `0x143848320` (bit `0x14`: block entering/stealing owned neighborhood vehicles in zone)
/// - `0x14205e4d0` (bit `0x15`: block entering protected `[vc+0x17] & 0x40` vehicles in zone)
/// - `0x14205e470` (bit `0x53`: block carjacking occupied vehicles in zone)
/// - `0x140566eee` (bit `0x09`: no violence)
const VEH_VOLUMELOCK_BIT_RVA: usize = 0x00d6_6390;
const VEH_VOLUMELOCK_BIT_ENTRY: [u8; 10] = [
    0x56, 0x57, 0x53, 0x48, 0x81, 0xec, 0x90, 0x02, 0x00, 0x00,
];

/// `0x140d66510`: `IsDoorUnlockedForPed(veh_comp, ped, lock_state) -> u8` (10 callers including
/// `CanPedEnterVehicle` `0x140d66160`, `TaskEnterVehicle` `0x1414dfe60`, `0x1414e1934`,
/// `0x1414e2cfd`, `0x14191fd80`, `0x1427fbb19`, `0x142d9ff29`, `0x144afa7a8`, `0x1457c5783`).
const IS_DOOR_UNLOCKED_FOR_PED_RVA: usize = 0x00d6_6510;
const IS_DOOR_UNLOCKED_FOR_PED_ENTRY: [u8; 12] = [
    0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53,
];

/// `0x141293330`: `IsPedLockedOutOfVehicle(veh, ped) -> u8` (checks `[vc+0xf54]/[vc+0xf58]`
/// per-ped lockout blacklist, `SET_VEHICLE_DOORS_LOCKED_FOR_PLAYER`; 4 callers including
/// `0x141951b50`).
const IS_PED_LOCKED_OUT_OF_VEH_RVA: usize = 0x0129_3330;
const IS_PED_LOCKED_OUT_OF_VEH_ENTRY: [u8; 7] = [
    0x56, 0x57, 0x53, 0x48, 0x83, 0xec, 0x20,
];

/// `0x14103cd40`: `CPlayerTargeting::UpdateLocks(this, pos_a, pos_b)` on `[CPlayerInfo + 0x10b0]`.
/// Probes VolumeLock zone configs directly via `0x14103d730 -> 0x14103db80 / 0x145289540`
/// (bits `0x05`, `0x37`, `0x3f..0x41`) and writes `[this+0x15f0..+0x15f2]`, bypassing the
/// player's accumulated area-lock words. Pre-setting `+0x15f0 = 1` before `orig` prevents
/// the `0 -> 1` transition at `0x14103cf42` from dispatching event `0x196` every frame.
const TARGETING_UPDATE_LOCKS_RVA: usize = 0x0103_cd40;
const TARGETING_UPDATE_LOCKS_ENTRY: [u8; 19] = [
    0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53,
    0x48, 0x81, 0xec, 0x18, 0x02, 0x00, 0x00,
];

/// `0x140fb9530`: `IsTargetInNoCombatZone(attacker, target, pos) -> u8` (4 callers including
/// bullet/weapon damage delivery `0x141a68d00` -> abort at `0x141a68e67 -> 0x141a694f5`, and
/// non-ped targeting in `0x140d1c240`).
const IS_TARGET_IN_NO_COMBAT_ZONE_RVA: usize = 0x00fb_9530;
const IS_TARGET_IN_NO_COMBAT_ZONE_ENTRY: [u8; 7] = [0x56, 0x57, 0x53, 0x48, 0x83, 0xec, 0x30];

/// `0x140d1c240`: `CanFireAtEntity(attacker, weapon_info, target) -> u8` (43 callers including
/// `0x14103cd40` x3, `0x1427f23c0`, and `0x144334350`). Rejects non-essential NPCs on ped traits,
/// friendly relationship, target `CPedFlags`, and VolumeLock bit `0x0c`.
const CAN_FIRE_AT_ENTITY_RVA: usize = 0x00d1_c240;
const CAN_FIRE_AT_ENTITY_ENTRY: [u8; 19] = [
    0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53,
    0x48, 0x81, 0xec, 0x98, 0x00, 0x00, 0x00,
];

/// `0x1417b34a0`: `GetWeaponUseCode(ped, use_b, no_shortcut, sel) -> u32` (18 callers including
/// gun-task state-5 `0x142c4afa0`, state-6 `0x142c4b420`, `0x1436fc660`, `0x14369d690`, and
/// `0x14089eb10`). Reads `[comp43 + 0x60..+0x6c]` populated by `0x144332550`. Code 1 = OK.
const GET_WEAPON_USE_CODE_RVA: usize = 0x017b_34a0;
const GET_WEAPON_USE_CODE_ENTRY: [u8; 14] = [
    0x41, 0x57, 0x41, 0x56, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53, 0x48, 0x83, 0xec, 0x50,
];

/// `0x142c4b2b0`: Gun-holding task FSM (`0x142c3d420`) blocked-state (state 6) enter:
/// `fn(task, ped)`. Log-only diagnostic for the local player.
const GUN_FSM_BLOCKED_ENTER_RVA: usize = 0x02c4_b2b0;
const GUN_FSM_BLOCKED_ENTER_ENTRY: [u8; 12] = [
    0x41, 0x57, 0x41, 0x56, 0x56, 0x57, 0x55, 0x53, 0x48, 0x83, 0xec, 0x28,
];

/// `0x141f86400`: Per-hit bullet ignore predicate `fn(target, attacker, hit_type, out_skip) -> u8`
/// (called by `0x142546e80` inside `CBullet::ProcessImpact` `0x142545a40`, and `0x144bbe800`).
/// When it returns 1 (or sets `*out_skip = 1`), the ped bullet-impact routine `0x142547110`
/// (blood, flinch, reaction) is skipped, making bullets appear to phase through the target.
const SHOULD_IGNORE_BULLET_HIT_RVA: usize = 0x01f8_6400;
const SHOULD_IGNORE_BULLET_HIT_ENTRY: [u8; 16] = [
    0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53,
    0x48, 0x83, 0xec, 0x38,
];

/// `0x14151a710`: `CHealthData::SetInvincible(hdata, u8 invincible)` — central invincibility
/// writer called by 4 paths (`0x140b44e50` XML config, `0x14151a630` health-config apply,
/// `0x144bbc750` companion invincibility, and `0x142b83ac0` `SET_ENTITY_INVINCIBLE`).
/// Entry is a single 6-byte instruction (`cmp byte ptr [rcx + 0x89], dl`) before `jne +1`.
const HEALTH_DATA_SET_INVINCIBLE_RVA: usize = 0x0151_a710;
const HEALTH_DATA_SET_INVINCIBLE_ENTRY: [u8; 6] = [0x38, 0x91, 0x89, 0x00, 0x00, 0x00];

/// `0x144bbc750`: `HealthSetCompanionInvincible(hdata, hc, u8 invincible)` — called on
/// companion/protagonist spawn (`0x14151a330 -> 0x14151a490`) and companion toggle
/// (`0x144bdfc80 -> 0x144bdfcfa`). Sets 5 anti-death locks (`[hdata+0xb4]=1` + reserve
/// masks, `[hdata+0x124]=0` `m_bCanDie`, reserve-0 death disable `0x142b82f30`, `[hc+0x14]`
/// bit 25 `0x2000000`, and `0x14151a710(hdata, 1)`); calling with `0` undoes all 5.
const HEALTH_SET_COMPANION_INVINCIBLE_RVA: usize = 0x04bb_c750;
const HEALTH_SET_COMPANION_INVINCIBLE_ENTRY: [u8; 7] = [0x56, 0x57, 0x53, 0x48, 0x83, 0xec, 0x20];

/// `0x144bdfc80`: `SetCompanionInvincible(slot: u32, vulnerable: u8)` — script/companion toggle
/// that applies all 3 locks together when `vulnerable == 0`: damage proofs `0x702` (`0x1457638a0`),
/// health anti-death locks (`0x144bbc750`), and ped config flag `0x1cf` (`0x141267370`).
const SET_COMPANION_INVINCIBLE_RVA: usize = 0x04bd_fc80;
const SET_COMPANION_INVINCIBLE_ENTRY: [u8; 9] = [
    0x56, 0x57, 0x53, 0x48, 0x83, 0xec, 0x20, 0x89, 0xd3,
];
const COMPANION_STATE_LOOKUP_RVA: usize = 0x04fc_d1c0; // fn(u32 slot) -> *const u8 (+0xcb == 1 active)
const COMPANION_SLOT_LOOKUP_RVA: usize = 0x0516_8730; // fn(u32 slot) -> *const u8 ([+0x38] -> ref)
const COMPANION_ENTRY_TO_PED_RVA: usize = 0x04fd_ec90; // fn(usize ref) -> CPed*

/// Three compiled copies of `CPlayerPedTargeting::LockOnScore(targeting, target, rec) -> f32`:
/// - `0x1427fe580` (vtbl `+0x188` `0x1427fc2d0`, script-registered target list)
/// - `0x142802490` (called by `0x142800e50`, primary nearby-ped targeting loop)
/// - `0x1428016a0` (called by `0x142801270`, secondary targeting loop)
/// All three reject targets carrying `CPedFlags` flag `0x34c` (`+0x79` / `+0x105` bit 4) with
/// score `0.0`, and share an identical 19-byte prologue. Their `74 4c` companion/protagonist
/// branch applies a `0.5f` (`0x145fc6edc`) floor/boost (`score > 0 ? min(score, 0.5f) : 0.5f`)
/// that keeps on-foot protagonists/squad members in the candidate list, so it is left intact.
/// Note: `rec` (arg3) is a pool record in copies #2/#3 and must never be dereferenced.
const LOCK_ON_SCORE_RVA: usize = 0x027f_e580;
const LOCK_ON_SCORE_POOL_RVA: usize = 0x0280_2490;
const LOCK_ON_SCORE_SEC_RVA: usize = 0x0280_16a0;
const LOCK_ON_SCORE_ENTRY: [u8; 19] = [
    0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53,
    0x48, 0x81, 0xec, 0xa8, 0x00, 0x00, 0x00,
];

/// `0x1427fea40`: `LockOnIsThreat(consider: u8, target: CEntity*, player: CPed*) -> u8`
/// (5 callers, all inside targeting: `0x1427fe60c`, `0x142800f40`, `0x14280132a`, `0x14280172b`,
/// `0x142802510`). Calls threat grader `0x1416b2240`, which checks `0x144fe0120` (`IsFriendly`)
/// at call site `0x1416b23b3` and `0x140c60f00` at `0x1416b23d0`.
const LOCK_ON_IS_THREAT_RVA: usize = 0x027f_ea40;
const LOCK_ON_IS_THREAT_ENTRY: [u8; 12] = [
    0x41, 0x57, 0x41, 0x56, 0x56, 0x57, 0x55, 0x53, 0x48, 0x83, 0xec, 0x38,
];
const GRADER_IS_FRIENDLY_CALLSITE_RVA: usize = 0x016b_23b3;
const GRADER_IS_FRIENDLY_CALLSITE_OLD: [u8; 5] = [0xe8, 0x68, 0xdd, 0x92, 0x03];
const IS_FRIENDLY_REL_RVA: usize = 0x04fe_0120;
const GRADER_SAME_GROUP_RVA: usize = 0x00c6_0f00;

/// `0x14103b570`: `FindWeaponSafetyBlockedTarget(targeting) -> CPed*`, called by
/// `CPlayerTargeting::UpdateWeaponSafetyLock` (`0x14103b2f0` at `0x14103b0ac`, immediately after
/// `UpdateLocks` `0x14103cd40`) and by `0x1440f7920` (crosshair `0x140bbb2f5` & auto-aim
/// `0x142528445`). Checks `CPedFlags` flag `0x347` (`+0x78`/`+0x104` bit 7), `CanFireAtEntity`
/// (`0x140d1c240` == 1), and `0x1401e7170(target, player) == 0`; when non-null, `0x14103b2f0`
/// sets `[targeting+0x15f3]=1`, `[weapon+0x11cc]=1`, and `[weapon+0x11cd]=1`, blocking
/// `IsTargetingBlocked` (`0x140d1bb00`), `CanFireWeapon` (`0x1403497a0` cases `0x0d`/`0x19`),
/// and `CTaskAimGunOnFoot::FireWeapon` (`0x141370470` -> dry-fire `0x14254b050`).
const FIND_WEAPON_SAFETY_BLOCKED_TARGET_RVA: usize = 0x0103_b570;
const FIND_WEAPON_SAFETY_BLOCKED_TARGET_ENTRY: [u8; 9] = [
    0x56, 0x57, 0x48, 0x83, 0xec, 0x28, 0x48, 0x89, 0xce,
];

/// `0x142813110`: `LockOnFriendlyFilter(target) -> u8`, called by `0x142812990` (vtable `+0x180`
/// on `CPlayerPedTargeting` `0x1462f8c80`, right before `LockOnScore`). Rejects any ped where
/// `target == player || IsPedInGroup(player, target) || IsFriendly(player, target, 0, 0, 0, 1)`.
/// 6-byte prologue stops before RIP-relative `mov rdi, [rip + 0x8343d1b]` at `+6`.
const LOCK_ON_FRIENDLY_FILTER_RVA: usize = 0x0281_3110;
const LOCK_ON_FRIENDLY_FILTER_ENTRY: [u8; 6] = [0x56, 0x57, 0x48, 0x83, 0xec, 0x38];

/// `0x1436f9a80`: `GunTaskFriendlyGate(task, ped) -> u8`, called by gun-action vtable
/// `0x1464c4330` methods `0x1436f8300` and `0x1436f8800` (action `0xd8f68cc`). Reads
/// `[targeting+0xf80]` / `[+0x4e0]` and returns `1` (blocked / `0x139`) on `IsFriendly`,
/// bypassing `CanFireAtEntity`.
const GUN_TASK_FRIENDLY_GATE_RVA: usize = 0x036f_9a80;
const GUN_TASK_FRIENDLY_GATE_ENTRY: [u8; 9] = [
    0x41, 0x56, 0x56, 0x57, 0x53, 0x48, 0x83, 0xec, 0x38,
];

/// `0x140d1b470`: `CanFireFriendlyGate(ped) -> u8`, called at `0x140d1af63` inside `0x140d1ac80`.
/// Checks VolumeLock bit 5 (`0x144f68bd0`), directly calls `IsFriendly(ped, [targeting+0x4e0])`
/// -> returns `0` (blocked), then calls `0x140d1b500` -> `0x140d1bb00` (`IsTargetingBlocked`).
const CAN_FIRE_FRIENDLY_GATE_RVA: usize = 0x00d1_b470;
const CAN_FIRE_FRIENDLY_GATE_ENTRY: [u8; 10] = [
    0x56, 0x48, 0x83, 0xec, 0x40, 0xc5, 0xf8, 0x28, 0x41, 0x70,
];
const IS_TARGETING_BLOCKED_WRAPPER_RVA: usize = 0x00d1_b500; // fn(CPed*) -> u8

/// `0x142528432`: direct `call 0x144fe0120` (`IsFriendly(player, target, 1, 1, 1, 1)`) inside
/// `FireBullet` auto-aim / bullet-snap helper `0x1425281c0` (note: `rcx=player`, `rdx=target`).
const FIRE_AIM_ASSIST_IS_FRIENDLY_CALLSITE_RVA: usize = 0x0252_8432;
const FIRE_AIM_ASSIST_IS_FRIENDLY_CALLSITE_OLD: [u8; 5] = [0xe8, 0xe9, 0x7c, 0xab, 0x02];

/// `0x1457638a0`: `SetCompanionProofs(dmg_comp, u8 enable)` — sets/clears damage-proof bits
/// 1, 8, 9, 10 (`0x702`, including bullet-proof bit 1). Tail-called directly by
/// `DamageProofsComp::Attach` (`0x141490900` -> `0x141490967`) and `SetCompanionInvincible`.
const SET_COMPANION_PROOFS_ENTRY: [u8; 8] = [0x56, 0x53, 0x48, 0x83, 0xec, 0x28, 0x89, 0xd3];

/// `0x141ba2310`: `CanBulletCollideWithEntity(entity) -> u8` — only 3 callers in the entire
/// executable, all 3 are the gun-bullet hit gates (`0x1425668c0`, `0x142566100`, `0x145893c80`).
/// Checks `CDamageProofsComponent` (`comp_0x4f` via `0x1452f71a0`/`0x1403ddb40`) bit 11 (`0x800`)
/// in permanent `+0x10` or transient `+0x14`. If set, returns `0` so bullets pass straight through.
const CAN_BULLET_COLLIDE_RVA: usize = 0x01ba_2310;
const CAN_BULLET_COLLIDE_ENTRY: [u8; 8] = [0x56, 0x48, 0x83, 0xec, 0x20, 0x40, 0xb6, 0x01];

/// `0x1425668c0`: `BulletHitPredicate1(target, shooter, bullet_info, radius_f32, pos, bound, mat, ammo) -> u8`
/// — called per raycast hit inside `BulletRaycast` (`0x141d5f0d0` at `0x141d5fac6`). Rejects peds
/// on `0x141ba2310`, entity flag bit `0x28` (`0x144fa4c80`), or `CPedFlags` `0x1d1` (`+0x4a/+0xd6 & 2`).
const BULLET_HIT_PREDICATE1_RVA: usize = 0x0256_68c0;
const BULLET_HIT_PREDICATE1_ENTRY: [u8; 16] = [
    0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53,
    0x48, 0x83, 0xec, 0x68,
];

/// `0x145893c80`: `CanBulletDamageEntity(bullet, hit, check_ignore) -> u8` — called at the top of
/// `ProcessBulletHit` (`0x143b054bb`); if `0`, aborts before `ProcessBulletImpact`. Checks the
/// shooter's ignore-entity array (`[comp_0x1e + 0xb8]` via `0x141ba22d0`), `[comp_0x1e + 0x280]`,
/// `0x141ba2310`, bullet flag bit 24 (`[bullet+0x20]`), and bullet damage (`[bullet+0x210] > 0`).
const CAN_BULLET_DAMAGE_ENTITY_RVA: usize = 0x0589_3c80;
const CAN_BULLET_DAMAGE_ENTITY_ENTRY: [u8; 12] = [
    0x41, 0x57, 0x41, 0x56, 0x56, 0x57, 0x55, 0x53, 0x48, 0x83, 0xec, 0x28,
];

/// `0x140540b00`: `CanEntityTakeDamage(entity, attacker, dmg_id, a4, a5, a6) -> u8` — calls
/// `0x1405419a0` (`CanEntityTakeDamageFromWeapon`), invoked by `0x140540a40` in `ProcessBulletImpact`
/// (`0x14251e08e`, with `attacker = NULL`) and 8 other callers. Rejects on `comp_0x4f` bit 0 (bullet
/// proof), bit 4 (`0x10` invincible), and `+0x18` (`1`/`2` damage-source restriction).
const CAN_ENTITY_TAKE_DAMAGE_RVA: usize = 0x0054_0b00;
const CAN_ENTITY_TAKE_DAMAGE_ENTRY: [u8; 12] = [
    0x41, 0x57, 0x41, 0x56, 0x56, 0x57, 0x55, 0x53, 0x48, 0x83, 0xec, 0x38,
];

/// `0x1414046b0`: `CWeaponDamageEvent::Apply(dmg_info, a2, a3)` — consumes bullet damage events
/// queued by `ProcessBulletImpact` (`0x14251d901 -> 0x1414036e0`). Aborts before
/// `ShouldIgnoreBulletHit` (`0x141f86400`) if `CPedFlags` `[+0x6a/+0xf6] & 4` is set.
const WEAPON_DAMAGE_EVENT_APPLY_RVA: usize = 0x0140_46b0;
const WEAPON_DAMAGE_EVENT_APPLY_ENTRY: [u8; 19] = [
    0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53,
    0x48, 0x81, 0xec, 0x68, 0x05, 0x00, 0x00,
];

/// `0x140d1bb00`: `IsTargetingBlocked(ped, weapon_slot) -> u8` — checks `[targeting + 0x15f0]`,
/// `+0x15f2`, `+0x15f3` (weapon safety lock), and `CanFireAtEntity` (`0x140d1c240`).
const IS_TARGETING_BLOCKED_RVA: usize = 0x00d1_bb00;
const IS_TARGETING_BLOCKED_ENTRY: [u8; 14] = [
    0x41, 0x57, 0x41, 0x56, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53, 0x48, 0x83, 0xec, 0x20,
];

/// `0x1403497a0`: `CanFireWeapon(ctx, case_id) -> u8` (`1` = blocked, `0` = allowed) — 36-case
/// (`0x00..=0x23`) trigger-pull gate evaluated and cached per frame by `0x145202190 -> 0x1452025c0`.
/// `[ctx+0x00]` = shooter ped, `[ctx+0x50]` = weapon, `[ctx+0x68]` = aim target entity.
const CAN_FIRE_WEAPON_RVA: usize = 0x0034_97a0;
const CAN_FIRE_WEAPON_ENTRY: [u8; 14] = [
    0x41, 0x57, 0x41, 0x56, 0x56, 0x57, 0x53, 0x48, 0x81, 0xec, 0x60, 0x01, 0x00, 0x00,
];

/// `0x140d1cc80`: `CanFireAtVehicle(attacker, vehicle, weapon_info) -> u8` — called by
/// `CanFireAtEntity` (`0x140d1c240`) for vehicle targets; rejects on vehicle flags (`+0x18 & 0x100001 == 1`)
/// or friendly occupants (`0x140d1cd50`).
const CAN_FIRE_AT_VEHICLE_RVA: usize = 0x00d1_cc80;
const CAN_FIRE_AT_VEHICLE_ENTRY: [u8; 13] = [
    0x41, 0x56, 0x56, 0x57, 0x55, 0x53, 0x48, 0x83, 0xec, 0x20, 0x48, 0x89, 0xcf,
];

/// `0x14151a630`: `ApplyHealthConfig(entity, health_cfg, reset)` — called lazily by
/// `CHealthData::Init` (`0x14151a330`), including mid-fight inside `CWeaponDamageEvent::Apply`;
/// can re-apply `SetEntityProofBit(comp_0x4f, 4, true)` (`0x10` invincible), `[hdata+0x89]`,
/// and `[hdata+0x124] = 0`.
const APPLY_HEALTH_CONFIG_RVA: usize = 0x0151_a630;
const APPLY_HEALTH_CONFIG_ENTRY: [u8; 13] = [
    0x41, 0x56, 0x56, 0x57, 0x55, 0x53, 0x48, 0x83, 0xec, 0x30, 0x48, 0x89, 0xcf,
];

/// `0x1403dd960`: `SetEntityProofBit(dmg_comp, bit_index, enable)` — sets or clears a single
/// proof bit in `[comp_0x4f + 0x10]` (e.g. bit 0 bullet-proof, bit 4 `0x10` invincible, bit 11 `0x800`).
const SET_ENTITY_PROOF_BIT_RVA: usize = 0x003d_d960;
const SET_ENTITY_PROOF_BIT_ENTRY: [u8; 14] = [
    0x44, 0x8b, 0x51, 0x10, 0x41, 0x0f, 0xb6, 0xc0, 0x41, 0xb9, 0x01, 0x00, 0x00, 0x00,
];

/// Nine player-aiming / gun-pose / aim-assist / targeting `call 0x144fe0120` (`IsFriendly`)
/// call sites (all verified `rcx = player`, `rdx = target`):
/// - `0x1404e952a` (in `0x1404e94b0`, 5 callers): weapon-aim-at-friendly hold/avoidance
/// - `0x141240ff1` (in `0x141240c80`): gun-aim task FSM full-aim check on `[targeting+0x4e0]`
/// - `0x14351f331` (in `0x14351f190`): aim-assist target picker discarding `[targeting+0x4e0]`
/// - `0x140dd5e68` (in `0x140dd5de0`): `CPlayerTargeting` reticle/aim-assist target validator
/// - `0x1443ffd80` (in `0x1443ffc40`): motion-tree anim condition ("IsAimingAtFriendly")
/// - `0x1436edcf4` (in `0x1436edb70`): gun-action friendly gate (sibling of `0x1436f9a80`, error `0x139`)
/// - `0x14103d139` & `0x14103d32f` (in `0x14103cd40`): `TargetingUpdateLocks` mid-frame friendly locks
/// - `0x1428054e0` (in `0x142805450`): `CPlayerPedTargeting` vehicle lock-on occupant check
const AIM_FRIENDLY_CALLSITES: &[(usize, [u8; 5], &str)] = &[
    (0x004e_952a, [0xe8, 0xf1, 0x6b, 0xaf, 0x04], "AimFriendlyCheck_04e952a"),
    (0x0124_0ff1, [0xe8, 0x2a, 0xf1, 0xd9, 0x03], "AimTaskFriendly_1240ff1"),
    (0x0351_f331, [0xe8, 0xea, 0x0d, 0xac, 0x01], "AimTargetPick_351f331"),
    (0x00dd_5e68, [0xe8, 0xb3, 0xa2, 0x20, 0x04], "ReticleAimFriendly_0dd5e68"),
    (0x043f_fd80, [0xe8, 0x9b, 0x03, 0xbe, 0x00], "AnimCondFriendly_43ffd80"),
    (0x036e_dcf4, [0xe8, 0x27, 0x24, 0x8f, 0x01], "GunActionFriendly_36edcf4"),
    (0x0103_d139, [0xe8, 0xe2, 0x2f, 0xfa, 0x03], "TgtLocksFriendly1_103d139"),
    (0x0103_d32f, [0xe8, 0xec, 0x2d, 0xfa, 0x03], "TgtLocksFriendly2_103d32f"),
    (0x0280_54e0, [0xe8, 0x3b, 0xac, 0x7d, 0x02], "LockOnVehFriendly_28054e0"),
];

// Game helper RVAs (read-only / state helpers)
const RESOLVE_ENTITY_HANDLE_RVA: usize = 0x0041_e240; // fn(u32 handle) -> CEntity*
const ENTITY_HAS_FLAG_BIT_RVA: usize = 0x04fa_4c80; // fn(CEntity*, u32 bit) -> u8
const GET_SHOOTER_BALLISTICS_COMP_RVA: usize = 0x0171_f960; // fn(u32 entityId) -> *const u8 (comp_0x1e)
const IN_ENTITY_PTR_ARRAY_RVA: usize = 0x01ba_22d0; // fn(arr: usize, count: u16, entity: usize) -> u8
/// Combat/bullet/invincible/pass-through proof bits on `CDamageProofsComponent` (`comp_0x4f` +0x10/+0x14):
/// bit 0 (bullet), 1 (fire), 2 (explosion), 3 (collision), 4 (invincible 0x10), 5 (melee 0x20),
/// 8..10 (companion proofs), 11 (bullet pass-through 0x800 in `0x141ba2310`).
const CLEARABLE_PROOF_BITS: u32 = 0x0f3f;
const IS_PROTAGONIST_PED_RVA: usize = 0x00e8_d610; // fn(CEntity*) -> u8 (both protagonists)
const IS_LOCAL_PLAYER_PED_RVA: usize = 0x04da_28f0; // fn(u32 entityId) -> u8
const IS_DEAD_OR_DYING_RVA: usize = 0x04e2_3920; // fn(u32 entityId) -> u8
const GET_PLAYER_INFO_RVA: usize = 0x04da_6540; // fn(u32 pedId) -> *mut u8 (CPlayerInfo*)
const GET_SAFEZONE_STATE_RVA: usize = 0x0506_9eb0; // fn(u32 pedId) -> *mut u8 (+0xb0 -> +0x7e = weapon ban)
const GET_PLAYER_GROUP_COMP_RVA: usize = 0x0522_6dc0; // fn(u32 pedId) -> *const u8
const IS_PED_IN_GROUP_RVA: usize = 0x039a_4d80; // fn(groupPtr, groupId, targetPed) -> u8
const GET_REL_GROUP_RVA: usize = 0x04fc_0450; // fn(CPed*) -> *const u8 (+0x10 = hash)
const GET_HEALTH_COMP_RVA: usize = 0x0504_9640; // fn(u32 entityId) -> *mut u8
const HEALTH_DATA_UNLOCK_RESERVES_RVA: usize = 0x0597_ffa0; // fn(CHealthData*) — unlocks all encrypted reserves + clears +0x88
const GET_DAMAGE_PROOFS_COMP_RVA: usize = 0x003d_db40; // fn(u32 entityId) -> *mut u8 (+0x10 = proof bits 1,8,9,10)
const SET_COMPANION_PROOFS_RVA: usize = 0x0576_38a0; // fn(*mut u8 comp, u8 enable) — sets/clears bits 1,8,9,10
const SET_PED_CONFIG_FLAG_RVA: usize = 0x0126_7370; // fn(CPed*, u32 flag, u8 enable)
const GET_PED_FLAGS_COMP_RVA: usize = 0x04ef_6280; // fn(u32 entityId) -> *mut u8
const GET_VEHICLE_COMP_RVA: usize = 0x04eb_3780; // fn(u32 entityId) -> *mut u8 (+0xf4c = eVehicleLockState)
const GET_VEHICLE_DOORS_COMP_RVA: usize = 0x04f1_bf10; // fn(u32 entityId) -> *mut u8 (+0x24 count, +0x30 array stride 0xc0, +0x40 lock_state)
/// `0x144db6340`: ECS slot `0x0d` getter (`fn(u32 veh_id) -> *mut u8`, nullable).
/// `+0xb9` is the `needs_key_clone` / anti-theft byte set by `0x1409f0bc5` and cleared at `0x1419b7c91`.
const GET_VEH_THEFT_COMP_RVA: usize = 0x04db_6340;
const GET_VEH_THEFT_COMP_ENTRY: [u8; 8] = [0x89, 0xc8, 0x25, 0x00, 0x00, 0x3e, 0x00, 0x3d];
const VEH_THEFT_NEEDS_KEY_OFF: usize = 0xb9;
/// `0x1450572a0`: ECS slot `0x12` getter (`fn(u32 veh_id) -> *mut u8`, nullable).
/// `+0x10` bit 13 (`0x2000`) is the immobilizer / missing-key bit armed by `0x140fc5030` on lock states `5`, `7`, and `20`.
const GET_VEH_SECURITY_COMP_RVA: usize = 0x0505_72a0;
const GET_VEH_SECURITY_COMP_ENTRY: [u8; 8] = [0x89, 0xc8, 0x25, 0x00, 0x00, 0x3e, 0x00, 0x3d];
const VEH_IMMOBILIZER_BIT: u32 = 0x2000;
/// `0x1457f6890`: `ClearVehImmobilizerBit(u32 veh_id)` — clears bit 13 (`0x2000`) on ECS slot `0x12`
/// and fires the component's state-change listener (`[comp+0x30](comp+0x18, 0xd)`).
const CLEAR_VEH_IMMOBILIZER_BIT_RVA: usize = 0x057f_6890;
const CLEAR_VEH_IMMOBILIZER_BIT_ENTRY: [u8; 9] = [0x48, 0x83, 0xec, 0x28, 0xe8, 0x07, 0x0a, 0x86, 0xff];
const GET_WEAPON_USE_COMP_RVA: usize = 0x0520_f7a0; // fn(u32 entityId) -> *const u8 (comp43: +0x10 flags, +0x60..+0x6c codes, +0x1c8 hold mode)
const UNPACK_ENTITY_POS_RVA: usize = 0x04dc_3790; // fn(*const [u8; 16], *mut [f32; 4])

const CARLOCK_LOCKED: u32 = 2; // Hard-locked (cannot enter or break in)
const CARLOCK_LOCKOUT_PLAYER_ONLY: u32 = 3; // Hard-locked for player only
const CARLOCK_CAN_BE_BROKEN_INTO: u32 = 7; // Vanilla stealable (break-in / steal minigame / missing key)
const CARLOCK_CANNOT_ENTER: u32 = 10; // Hard-locked (cannot enter)
const CARLOCK_PER_DOOR: u32 = 11; // Individual door lock states in CDoorsComp

/// Returns `true` for hard-locked vehicle states that prevent even vanilla break-in/stealing.
/// States `5`, `7`, and `20` (`CARLOCK_NEIGHBORHOOD`) already support vanilla break-in.
#[inline]
fn is_hard_locked_state(lock_state: u32) -> bool {
    matches!(lock_state, CARLOCK_LOCKED | CARLOCK_LOCKOUT_PLAYER_ONLY | CARLOCK_CANNOT_ENTER)
}

/// Returns `true` for lock states where `SetVehicleDoorLockState` (`0x140fc5030`, at `+0x42..+0x55`)
/// arms the immobilizer / missing-key bit (`0x2000`): `5`, `7`, and `20` (`0x14`).
#[inline]
fn lock_state_arms_immobilizer(lock_state: u32) -> bool {
    (lock_state & 0x1d) == 5 || lock_state == 20
}

/// Subset of `COMBAT_VOLUMELOCK_MASK` covering vehicle theft, break-in, neighborhood cars, and carjacking.
const VEHICLE_THEFT_VOLUMELOCK_MASK: [u32; 3] = [
    (1 << 0x11) | (1 << 0x12) | (1 << 0x13) | (1 << 0x14) | (1 << 0x15) | (1 << 0x18),
    (1 << (0x3e - 32)),
    (1 << (0x53 - 64)),
];

/// Verified 96-bit `VolumeLock` jump/climb/vault restriction bits from `CanJump` (`0x040DF180`),
/// `IsClimbingDisabled` (`0x009F5310`), `UpdatePedJumpClimbFlags` (`0x009F5028..0x009F50FF`), and
/// `JumpClimbVolumeLockMask` init (`0x05F02ED0`):
/// - word 1 (`+0x1C`): bits `0x21, 0x22, 0x23, 0x25, 0x26, 0x2B, 0x2C, 0x2E, 0x30, 0x35` (`0x0021_586E`)
/// - word 2 (`+0x20`): bits `0x47, 0x52, 0x55` (`0x0024_0080`)
/// Stripped ONLY while the player is clocked into a club stage shift (`bbc_mods::club_stage_unlock_active()`).
const CLUB_STAGE_VOLUMELOCK_MASK: [u32; 3] = [0, 0x0021_586e, 0x0024_0080];

/// Verified lowercase JOAAT `InputType` hashes for jumping, climbing, vaulting, and sprinting
/// kept enabled while clocked into a club stage shift so the player can climb onto the stage.
const CLUB_STAGE_MOVEMENT_INPUT_HASHES: &[u32] = &[
    0xd9d0_e1c0, // INPUT_JUMP
    0x8ffc_75d6, // INPUT_SPRINT
    0x71e5_e8ef, // INPUT_CLIMB
    0x0b52_4fdb, // INPUT_VAULT
];

/// 96-bit `VolumeLock` (`[CPlayerInfo + 0x1080] + 0x18..+0x24`) combat, weapon,
/// and vehicle-theft restriction bits verified from direct readers and callers:
/// - word 0: 0x05 (combat/weapon), 0x07 (hostile action), 0x09 (no violence/shooting),
///           0x0c (CanFireAtEntity target-zone ban), 0x0f (hostile action), 0x10 (melee/combat),
///           0x11 (no vehicle theft / car stealing), 0x12, 0x13 (no breaking into locked vehicles),
///           0x14 (no stealing neighborhood/owned vehicles), 0x15 (no stealing protected vehicles),
///           0x16 (weapon equip/wheel), 0x17 (weapon draw/holster),
///           0x18 (stealing/crime on dynamic entities), 0x1b (weapon item restricted)
/// - word 1: 0x2f (weapon/combat), 0x37 (targeting no-fire zone probe), 0x38, 0x39 (targeting/aim),
///           0x3a (weapon use), 0x3b (melee/aim/combat), 0x3e (robbing/carjacking peds),
///           0x3f (targeting target-zone probe)
/// - word 2: 0x40, 0x41 (targeting target-zone probe / weapon mask), 0x49 (weapon item restricted),
///           0x4a (UpdateCanFireReasons weapon-use block 0x1f), 0x51 (weapon restricted),
///           0x53 (no carjacking occupied vehicles)
const COMBAT_VOLUMELOCK_MASK: [u32; 3] = [
    (1 << 0x05)
        | (1 << 0x07)
        | (1 << 0x09)
        | (1 << 0x0c)
        | (1 << 0x0f)
        | (1 << 0x10)
        | (1 << 0x11)
        | (1 << 0x12)
        | (1 << 0x13)
        | (1 << 0x14)
        | (1 << 0x15)
        | (1 << 0x16)
        | (1 << 0x17)
        | (1 << 0x18)
        | (1 << 0x1b),
    (1 << (0x2f - 32))
        | (1 << (0x37 - 32))
        | (1 << (0x38 - 32))
        | (1 << (0x39 - 32))
        | (1 << (0x3a - 32))
        | (1 << (0x3b - 32))
        | (1 << (0x3e - 32))
        | (1 << (0x3f - 32)),
    (1 << (0x40 - 64))
        | (1 << (0x41 - 64))
        | (1 << (0x49 - 64))
        | (1 << (0x4a - 64))
        | (1 << (0x51 - 64))
        | (1 << (0x53 - 64)),
];

const ENTITY_TYPE_VEHICLE: u8 = 2;

const ENTITY_TYPE_OFF: usize = 0x30;
const ENTITY_TYPE_PED: u8 = 3;
const ENTITY_ID_OFF: usize = 0x9c;
const REL_PLAYER_ALLY_HASH: u32 = 0xa448_ef1c;

/// Verified lowercase JOAAT `InputType` hashes from `.rdata 0x146191240`
/// for weapon/shooting/melee controls only (movement, camera, UI, menus untouched).
const COMBAT_INPUT_HASHES: &[u32] = &[
    0x07ce_1e61, // [51]  INPUT_ATTACK
    0xf84f_a74f, // [52]  INPUT_AIM
    0xb238_fe0b, // [72]  INPUT_TOGGLE_HOLSTER
    0x09ad_d391, // [73]  INPUT_VEH_TOGGLE_HOLSTER
    0xac4b_d4f1, // [74]  INPUT_OPEN_WHEEL_MENU
    0xe30c_d707, // [89]  INPUT_RELOAD
    0x7384_6677, // [91]  INPUT_DETONATE
    0x7339_01f3, // [103] INPUT_WEAPON_SPECIAL
    0x50ba_1a77, // [104] INPUT_WEAPON_SPECIAL_TWO
    0xd7ca_fcef, // [162] INPUT_VEH_AIM
    0xf433_0038, // [163] INPUT_VEH_ATTACK
    0xee28_04d0, // [186] INPUT_VEH_PASSENGER_AIM
    0x27ad_4433, // [187] INPUT_VEH_PASSENGER_ATTACK
    0x889a_626f, // [189] INPUT_VEH_SELECT_NEXT_WEAPON
    0x0c97_bac7, // [190] INPUT_VEH_SELECT_PREV_WEAPON
    0x215b_d5f2, // [310] INPUT_MELEE_ATTACK_LIGHT
    0x72c2_88e6, // [311] INPUT_MELEE_ATTACK_HEAVY
    0xb5ee_efb7, // [315] INPUT_MELEE_BLOCK
    0x6070_d032, // [560] INPUT_QUICK_EQUIP_ITEM
];

// ============================================================================
// State & original function pointers
// ============================================================================

static BASE: AtomicUsize = AtomicUsize::new(0);
// Live switches (Mod Settings tab, bbc_mods::switches). The hooks are always in place; each one runs the
// game's own function untouched while its switch is off.
pub static KILL_ALLIES: AtomicBool = AtomicBool::new(false);
pub static KILL_ESSENTIAL: AtomicBool = AtomicBool::new(false);
pub static FREE_COMBAT_ON: AtomicBool = AtomicBool::new(false);
pub static STEAL_ANY_CAR_ON: AtomicBool = AtomicBool::new(false);
pub static FREE_KARMA_ON: AtomicBool = AtomicBool::new(false);
pub static RESET_KARMA_POSITIVE_ON: AtomicBool = AtomicBool::new(false);
static KARMA_RESET_APPLIED: AtomicBool = AtomicBool::new(false);

#[inline]
fn steal_any_car_active() -> bool {
    STEAL_ANY_CAR_ON.load(Ordering::Relaxed) || FREE_COMBAT_ON.load(Ordering::Relaxed)
}

static ORIG_TEMP_APPLY: AtomicUsize = AtomicUsize::new(0);
static ORIG_REL_APPLY: AtomicUsize = AtomicUsize::new(0);
static ORIG_REL_APPLY2: AtomicUsize = AtomicUsize::new(0);
static ORIG_REL_SET_SCORE: AtomicUsize = AtomicUsize::new(0);
static ORIG_REL_BREAK: AtomicUsize = AtomicUsize::new(0);
static ORIG_REL_LOCK: AtomicUsize = AtomicUsize::new(0);
static ORIG_TEMP_SAVE_LOAD: AtomicUsize = AtomicUsize::new(0);

static ORIG_WEAPON_BLOCK: AtomicUsize = AtomicUsize::new(0);
static ORIG_DISABLE_FIRING: AtomicUsize = AtomicUsize::new(0);
static ORIG_DISABLE_CTRL: AtomicUsize = AtomicUsize::new(0);
static ORIG_DISABLE_RELATED: AtomicUsize = AtomicUsize::new(0);
static ORIG_CANNOT_FIRE: AtomicUsize = AtomicUsize::new(0);
static ORIG_IS_IMMUNE: AtomicUsize = AtomicUsize::new(0);
static ORIG_SET_INVINCIBLE: AtomicUsize = AtomicUsize::new(0);
static ORIG_SET_RESERVE_LOCK: AtomicUsize = AtomicUsize::new(0);
static ORIG_CAN_BE_DAMAGED: AtomicUsize = AtomicUsize::new(0);
static ORIG_VOLUMELOCK_MASK: AtomicUsize = AtomicUsize::new(0);
static ORIG_VOLUMELOCK_BIT: AtomicUsize = AtomicUsize::new(0);
static ORIG_CAN_EQUIP_WEAPON: AtomicUsize = AtomicUsize::new(0);
static ORIG_VOLUMELOCK_ACCUM: AtomicUsize = AtomicUsize::new(0);
static ORIG_VOLUMELOCK_SPATIAL: AtomicUsize = AtomicUsize::new(0);
static ORIG_CAN_STEAL_VEH: AtomicUsize = AtomicUsize::new(0);
static ORIG_WEAPON_BLOCK_INNER: AtomicUsize = AtomicUsize::new(0);
static ORIG_ZONE_COMBAT_BLOCK: AtomicUsize = AtomicUsize::new(0);
static ORIG_CAN_FIRE_AT_TARGET: AtomicUsize = AtomicUsize::new(0);
static ORIG_CAN_ATTACK_TARGET: AtomicUsize = AtomicUsize::new(0);
static ORIG_SET_VEH_LOCK_STATE: AtomicUsize = AtomicUsize::new(0);
static ORIG_CAN_PED_ENTER_VEH: AtomicUsize = AtomicUsize::new(0);
static ORIG_VEH_VOLUMELOCK_BIT: AtomicUsize = AtomicUsize::new(0);
static ORIG_IS_DOOR_UNLOCKED_FOR_PED: AtomicUsize = AtomicUsize::new(0);
static ORIG_IS_PED_LOCKED_OUT_OF_VEH: AtomicUsize = AtomicUsize::new(0);
static ORIG_TARGETING_UPDATE_LOCKS: AtomicUsize = AtomicUsize::new(0);
static ORIG_IS_TARGET_IN_NO_COMBAT_ZONE: AtomicUsize = AtomicUsize::new(0);
static ORIG_CAN_FIRE_AT_ENTITY: AtomicUsize = AtomicUsize::new(0);
static ORIG_GET_WEAPON_USE_CODE: AtomicUsize = AtomicUsize::new(0);
static ORIG_GUN_FSM_BLOCKED_ENTER: AtomicUsize = AtomicUsize::new(0);
static ORIG_SHOULD_IGNORE_BULLET_HIT: AtomicUsize = AtomicUsize::new(0);
static ORIG_HEALTH_DATA_SET_INVINCIBLE: AtomicUsize = AtomicUsize::new(0);
static ORIG_HEALTH_SET_COMPANION_INVINCIBLE: AtomicUsize = AtomicUsize::new(0);
static ORIG_SET_COMPANION_INVINCIBLE: AtomicUsize = AtomicUsize::new(0);
static ORIG_LOCK_ON_SCORE: AtomicUsize = AtomicUsize::new(0);
static ORIG_LOCK_ON_SCORE_POOL: AtomicUsize = AtomicUsize::new(0);
static ORIG_LOCK_ON_SCORE_SEC: AtomicUsize = AtomicUsize::new(0);
static ORIG_LOCK_ON_IS_THREAT: AtomicUsize = AtomicUsize::new(0);
static ORIG_FIND_WEAPON_SAFETY_BLOCKED_TARGET: AtomicUsize = AtomicUsize::new(0);
static ORIG_LOCK_ON_FRIENDLY_FILTER: AtomicUsize = AtomicUsize::new(0);
static ORIG_GUN_TASK_FRIENDLY_GATE: AtomicUsize = AtomicUsize::new(0);
static ORIG_CAN_FIRE_FRIENDLY_GATE: AtomicUsize = AtomicUsize::new(0);
static ORIG_SET_COMPANION_PROOFS: AtomicUsize = AtomicUsize::new(0);
static ORIG_CAN_BULLET_COLLIDE: AtomicUsize = AtomicUsize::new(0);
static ORIG_BULLET_HIT_PREDICATE1: AtomicUsize = AtomicUsize::new(0);
static ORIG_CAN_BULLET_DAMAGE_ENTITY: AtomicUsize = AtomicUsize::new(0);
static ORIG_CAN_ENTITY_TAKE_DAMAGE: AtomicUsize = AtomicUsize::new(0);
static ORIG_WEAPON_DAMAGE_EVENT_APPLY: AtomicUsize = AtomicUsize::new(0);
static ORIG_IS_TARGETING_BLOCKED: AtomicUsize = AtomicUsize::new(0);
static ORIG_CAN_FIRE_WEAPON: AtomicUsize = AtomicUsize::new(0);
static ORIG_CAN_FIRE_AT_VEHICLE: AtomicUsize = AtomicUsize::new(0);
static ORIG_APPLY_HEALTH_CONFIG: AtomicUsize = AtomicUsize::new(0);
static ORIG_SET_ENTITY_PROOF_BIT: AtomicUsize = AtomicUsize::new(0);
static UNLOCKED_RESERVE_IDS: Mutex<Option<HashSet<u32>>> = Mutex::new(None);

thread_local! {
    static IN_LOCK_GRADE: Cell<bool> = const { Cell::new(false) };
}

struct LockGradeGuard(bool);

impl LockGradeGuard {
    fn enter() -> Self {
        let prev = IN_LOCK_GRADE.with(|f| f.replace(true));
        Self(prev)
    }
}

impl Drop for LockGradeGuard {
    fn drop(&mut self) {
        IN_LOCK_GRADE.with(|f| f.set(self.0));
    }
}

static LOGGED_KEYS: Mutex<Option<HashSet<(u8, u32)>>> = Mutex::new(None);
static LOG_COUNT: AtomicUsize = AtomicUsize::new(0);
const MAX_LOGS: usize = 400;

fn log_once(tag: u8, key: u32, msg: std::fmt::Arguments) {
    if LOG_COUNT.load(Ordering::Relaxed) >= MAX_LOGS {
        return;
    }
    let first = {
        let mut g = LOGGED_KEYS.lock().unwrap_or_else(|e| e.into_inner());
        g.get_or_insert_with(HashSet::new).insert((tag, key))
    };
    if first && LOG_COUNT.fetch_add(1, Ordering::Relaxed) < MAX_LOGS {
        tracing::info!("mod: freeroam: {msg}");
    }
}

#[inline]
unsafe fn rd<T: Copy>(addr: usize) -> T {
    unsafe { (addr as *const T).read_unaligned() }
}

#[inline]
unsafe fn wr<T: Copy>(addr: usize, val: T) {
    unsafe { (addr as *mut T).write_unaligned(val) }
}

fn env_on(name: &str) -> bool {
    std::env::var(name).is_ok_and(|v| {
        let s = v.trim();
        s == "1" || s.eq_ignore_ascii_case("true") || s.eq_ignore_ascii_case("yes")
    })
}

static PATCHES_READY: AtomicBool = AtomicBool::new(false);
static PATCH_LOCK: Mutex<()> = Mutex::new(());

/// Puts the no-combat condition check byte patch in or takes it out to match Free combat.
/// The patch lies inside one aligned 8-byte word and is swapped with a single atomic store, so a
/// thread running the code sees either the old or the new instruction, never half of each.
pub fn apply_patches() {
    if !PATCHES_READY.load(Ordering::Acquire) {
        return;
    }
    let _g = PATCH_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let base = BASE.load(Ordering::Acquire);
    let combat = FREE_COMBAT_ON.load(Ordering::Acquire);
    // SAFETY: verified game code RVA (old or new bytes compared before any store).
    unsafe {
        swap_code(
            base + NO_COMBAT_TAG_CHECK_RVA,
            &NO_COMBAT_TAG_CHECK_OLD,
            &NO_COMBAT_TAG_CHECK_NEW,
            combat,
            "no-combat condition check",
        );
    }
}

/// Writes `new` (want) or `old` (!want) at `addr` with one atomic store of the aligned word that holds it.
/// Does nothing when the bytes are neither (someone else's code) or already right.
unsafe fn swap_code(addr: usize, old: &[u8], new: &[u8], want: bool, name: &str) {
    use windows_sys::Win32::System::Diagnostics::Debug::FlushInstructionCache;
    use windows_sys::Win32::System::Memory::{PAGE_EXECUTE_READWRITE, VirtualProtect};
    use windows_sys::Win32::System::Threading::GetCurrentProcess;
    let len = old.len();
    let width = if len <= 2 { 2 } else { 8 };
    let word = addr & !(width - 1);
    let off = addr - word;
    if off + len > width {
        tracing::warn!("mod: freeroam: {name} does not fit one aligned word; left as it is");
        return;
    }
    // SAFETY: mapped game code at `addr`, `len` bytes.
    let cur = unsafe { std::slice::from_raw_parts(addr as *const u8, len) };
    let (from, to) = if want { (old, new) } else { (new, old) };
    if cur == to {
        return;
    }
    if cur != from {
        tracing::warn!("mod: freeroam: {name} at {addr:#x} holds unknown bytes {cur:02x?}; left as it is");
        return;
    }
    let mut prot = 0u32;
    // SAFETY: the word lies in mapped code; protection is given back below.
    if unsafe { VirtualProtect(word as *const _, width, PAGE_EXECUTE_READWRITE, &mut prot) } == 0 {
        tracing::warn!("mod: freeroam: {name}: code not writable");
        return;
    }
    // SAFETY: `word` is aligned to `width` and writable now.
    unsafe {
        if width == 2 {
            let a = std::sync::atomic::AtomicU16::from_ptr(word as *mut u16);
            let mut b = a.load(Ordering::Acquire).to_le_bytes();
            b[off..off + len].copy_from_slice(to);
            a.store(u16::from_le_bytes(b), Ordering::Release);
        } else {
            let a = std::sync::atomic::AtomicU64::from_ptr(word as *mut u64);
            let mut b = a.load(Ordering::Acquire).to_le_bytes();
            b[off..off + len].copy_from_slice(to);
            a.store(u64::from_le_bytes(b), Ordering::Release);
        }
        let mut back = 0u32;
        VirtualProtect(word as *const _, width, prot, &mut back);
        FlushInstructionCache(GetCurrentProcess(), word as *const _, width);
    }
    tracing::info!("mod: freeroam: {name} {}", if want { "patched in" } else { "taken out" });
}

fn place(
    base: usize,
    name: &str,
    rva: usize,
    displaced: &[u8],
    hook: usize,
    orig: &AtomicUsize,
) -> bool {
    // SAFETY: `rva` is in mapped `.text` and installed before title threads start.
    match bbc_mods::host::detour(base + rva, displaced, hook, orig) {
        Ok(()) => true,
        Err(e) => {
            tracing::warn!("mod: freeroam: failed to hook {name} (+{rva:#x}): {e}");
            false
        }
    }
}

fn place_call_site(
    base: usize,
    name: &str,
    rva: usize,
    old: &[u8; 5],
    hook: usize,
) -> bool {
    // SAFETY: `rva` is a verified 5-byte `E8 rel32` call site, patched before title threads start.
    match bbc_mods::host::call_site(base + rva, old, hook) {
        Ok(()) => true,
        Err(e) => {
            tracing::warn!("mod: freeroam: failed to redirect call site {name} (+{rva:#x}): {e}");
            false
        }
    }
}

/// Installs the classic-mode karma and/or free-combat hooks requested via env vars.
pub fn install(base: usize) {
    // BBC_MOD_CLASSIC_MODE=0: the mod is not put in at all (no hooks, no tab entries take effect).
    if std::env::var("BBC_MOD_CLASSIC_MODE").is_ok_and(|v| v.trim() == "0") {
        return;
    }
    BASE.store(base, Ordering::Release);
    LIFT_CALM_ZONES.store(!env_on("BBC_MOD_KEEP_AREA_LOCKS"), Ordering::Release);
    // Start values: the launcher's switches, then the choices saved from the Mod Settings tab (mods.ini).
    FREE_KARMA_ON.store(env_on("BBC_MOD_FREE_KARMA"), Ordering::Release);
    RESET_KARMA_POSITIVE_ON.store(env_on("BBC_MOD_RESET_KARMA_POSITIVE"), Ordering::Release);
    FREE_COMBAT_ON.store(env_on("BBC_MOD_FREE_COMBAT"), Ordering::Release);
    STEAL_ANY_CAR_ON.store(env_on("BBC_MOD_STEAL_ANY_CAR"), Ordering::Release);
    KILL_ALLIES.store(env_on("BBC_MOD_KILL_ALLIES"), Ordering::Release);
    KILL_ESSENTIAL.store(env_on("BBC_MOD_KILL_ESSENTIAL"), Ordering::Release);
    register_switches();
    let free_karma = FREE_KARMA_ON.load(Ordering::Acquire);
    let free_combat = FREE_COMBAT_ON.load(Ordering::Acquire);
    let steal_any_car = STEAL_ANY_CAR_ON.load(Ordering::Acquire);
    let kill_allies = KILL_ALLIES.load(Ordering::Acquire);
    let kill_essential = KILL_ESSENTIAL.load(Ordering::Acquire);

    {
        let mut ok = 0u32;
        ok += u32::from(place(
            base,
            "Temp_ApplyEvent",
            TEMP_APPLY_EVENT_RVA,
            &TEMP_APPLY_EVENT_ENTRY,
            hook_temp_apply_event as *const () as usize,
            &ORIG_TEMP_APPLY,
        ));
        ok += u32::from(place(
            base,
            "Rel_ApplyEvent",
            REL_APPLY_EVENT_RVA,
            &REL_APPLY_EVENT_ENTRY,
            hook_rel_apply_event as *const () as usize,
            &ORIG_REL_APPLY,
        ));
        ok += u32::from(place(
            base,
            "Rel_ApplyEvent2",
            REL_APPLY_EVENT2_RVA,
            &REL_APPLY_EVENT2_ENTRY,
            hook_rel_apply_event2 as *const () as usize,
            &ORIG_REL_APPLY2,
        ));
        ok += u32::from(place(
            base,
            "Rel_SetScore",
            REL_SET_SCORE_RVA,
            &REL_SET_SCORE_ENTRY,
            hook_rel_set_score as *const () as usize,
            &ORIG_REL_SET_SCORE,
        ));
        ok += u32::from(place(
            base,
            "Rel_Break",
            REL_BREAK_RVA,
            &REL_BREAK_ENTRY,
            hook_rel_break as *const () as usize,
            &ORIG_REL_BREAK,
        ));
        ok += u32::from(place(
            base,
            "Rel_Lock",
            REL_LOCK_RVA,
            &REL_LOCK_ENTRY,
            hook_rel_lock as *const () as usize,
            &ORIG_REL_LOCK,
        ));
        ok += u32::from(place(
            base,
            "Temp_SaveLoad",
            TEMP_SAVE_LOAD_RVA,
            &TEMP_SAVE_LOAD_ENTRY,
            hook_temp_save_load as *const () as usize,
            &ORIG_TEMP_SAVE_LOAD,
        ));
        tracing::info!("mod: freeroam: FREE_KARMA hooks placed ({ok}/7), on={free_karma}");
    }

    {
        let mut ok = 0u32;
        ok += u32::from(place(
            base,
            "GetWeaponBlockReason",
            GET_WEAPON_BLOCK_REASON_RVA,
            &GET_WEAPON_BLOCK_REASON_ENTRY,
            hook_get_weapon_block_reason as *const () as usize,
            &ORIG_WEAPON_BLOCK,
        ));
        ok += u32::from(place(
            base,
            "DISABLE_PLAYER_FIRING",
            DISABLE_PLAYER_FIRING_RVA,
            &DISABLE_PLAYER_FIRING_ENTRY,
            hook_disable_player_firing as *const () as usize,
            &ORIG_DISABLE_FIRING,
        ));
        ok += u32::from(place(
            base,
            "DISABLE_CONTROL_ACTION",
            DISABLE_CONTROL_ACTION_RVA,
            &DISABLE_CONTROL_ACTION_ENTRY,
            hook_disable_control_action as *const () as usize,
            &ORIG_DISABLE_CTRL,
        ));
        ok += u32::from(place(
            base,
            "DISABLE_RELATED_CONTROLS",
            DISABLE_RELATED_CONTROLS_RVA,
            &DISABLE_RELATED_CONTROLS_ENTRY,
            hook_disable_related_controls as *const () as usize,
            &ORIG_DISABLE_RELATED,
        ));
        ok += u32::from(place(
            base,
            "CannotFireAtPed",
            CANNOT_FIRE_AT_PED_RVA,
            &CANNOT_FIRE_AT_PED_ENTRY,
            hook_cannot_fire_at_ped as *const () as usize,
            &ORIG_CANNOT_FIRE,
        ));
        ok += u32::from(place(
            base,
            "IsEntityImmuneToDamageEvent",
            IS_ENTITY_IMMUNE_RVA,
            &IS_ENTITY_IMMUNE_ENTRY,
            hook_is_entity_immune as *const () as usize,
            &ORIG_IS_IMMUNE,
        ));
        ok += u32::from(place(
            base,
            "SetEntityInvincible",
            SET_ENTITY_INVINCIBLE_RVA,
            &SET_ENTITY_INVINCIBLE_ENTRY,
            hook_set_entity_invincible as *const () as usize,
            &ORIG_SET_INVINCIBLE,
        ));
        ok += u32::from(place(
            base,
            "Native_SetReserveLocked",
            SET_RESERVE_LOCKED_RVA,
            &SET_RESERVE_LOCKED_ENTRY,
            hook_set_reserve_locked as *const () as usize,
            &ORIG_SET_RESERVE_LOCK,
        ));
        ok += u32::from(place(
            base,
            "CanBeDamaged",
            CAN_BE_DAMAGED_RVA,
            &CAN_BE_DAMAGED_ENTRY,
            hook_can_be_damaged as *const () as usize,
            &ORIG_CAN_BE_DAMAGED,
        ));
        ok += u32::from(place(
            base,
            "VolumeLock_CheckMaskAtPos",
            VOLUMELOCK_CHECK_MASK_RVA,
            &VOLUMELOCK_CHECK_MASK_ENTRY,
            hook_volumelock_check_mask as *const () as usize,
            &ORIG_VOLUMELOCK_MASK,
        ));
        ok += u32::from(place(
            base,
            "VolumeLock_CheckBitAtPos",
            VOLUMELOCK_CHECK_BIT_RVA,
            &VOLUMELOCK_CHECK_BIT_ENTRY,
            hook_volumelock_check_bit as *const () as usize,
            &ORIG_VOLUMELOCK_BIT,
        ));
        ok += u32::from(place(
            base,
            "CanEquipWeapon",
            CAN_EQUIP_WEAPON_RVA,
            &CAN_EQUIP_WEAPON_ENTRY,
            hook_can_equip_weapon as *const () as usize,
            &ORIG_CAN_EQUIP_WEAPON,
        ));
        ok += u32::from(place(
            base,
            "VolumeLock_AccumulateForPlayer",
            VOLUMELOCK_ACCUMULATE_RVA,
            &VOLUMELOCK_ACCUMULATE_ENTRY,
            hook_volumelock_accumulate as *const () as usize,
            &ORIG_VOLUMELOCK_ACCUM,
        ));
        ok += u32::from(place(
            base,
            "VolumeLock_Spatial",
            VOLUMELOCK_SPATIAL_RVA,
            &VOLUMELOCK_SPATIAL_ENTRY,
            hook_volumelock_spatial as *const () as usize,
            &ORIG_VOLUMELOCK_SPATIAL,
        ));
        ok += u32::from(place(
            base,
            "CanPedStealVehicle",
            CAN_STEAL_VEHICLE_RVA,
            &CAN_STEAL_VEHICLE_ENTRY,
            hook_can_steal_vehicle as *const () as usize,
            &ORIG_CAN_STEAL_VEH,
        ));
        ok += u32::from(place(
            base,
            "GetWeaponBlockReasonInner",
            GET_WEAPON_BLOCK_INNER_RVA,
            &GET_WEAPON_BLOCK_INNER_ENTRY,
            hook_get_weapon_block_inner as *const () as usize,
            &ORIG_WEAPON_BLOCK_INNER,
        ));
        ok += u32::from(place(
            base,
            "ZoneCombatBlock",
            ZONE_COMBAT_BLOCK_RVA,
            &ZONE_COMBAT_BLOCK_ENTRY,
            hook_zone_combat_block as *const () as usize,
            &ORIG_ZONE_COMBAT_BLOCK,
        ));
        ok += u32::from(place(
            base,
            "CanFireWeaponAtTarget",
            CAN_FIRE_AT_TARGET_RVA,
            &CAN_FIRE_AT_TARGET_ENTRY,
            hook_can_fire_at_target as *const () as usize,
            &ORIG_CAN_FIRE_AT_TARGET,
        ));
        ok += u32::from(place(
            base,
            "CanAttackTarget",
            CAN_ATTACK_TARGET_RVA,
            &CAN_ATTACK_TARGET_ENTRY,
            hook_can_attack_target as *const () as usize,
            &ORIG_CAN_ATTACK_TARGET,
        ));
        ok += u32::from(place(
            base,
            "SetVehicleDoorLockState",
            SET_VEHICLE_LOCK_STATE_RVA,
            &SET_VEHICLE_LOCK_STATE_ENTRY,
            hook_set_vehicle_lock_state as *const () as usize,
            &ORIG_SET_VEH_LOCK_STATE,
        ));
        ok += u32::from(place(
            base,
            "CanPedEnterVehicle",
            CAN_PED_ENTER_VEH_RVA,
            &CAN_PED_ENTER_VEH_ENTRY,
            hook_can_ped_enter_veh as *const () as usize,
            &ORIG_CAN_PED_ENTER_VEH,
        ));
        ok += u32::from(place(
            base,
            "VehVolumeLockBit",
            VEH_VOLUMELOCK_BIT_RVA,
            &VEH_VOLUMELOCK_BIT_ENTRY,
            hook_veh_volumelock_bit as *const () as usize,
            &ORIG_VEH_VOLUMELOCK_BIT,
        ));
        ok += u32::from(place(
            base,
            "IsDoorUnlockedForPed",
            IS_DOOR_UNLOCKED_FOR_PED_RVA,
            &IS_DOOR_UNLOCKED_FOR_PED_ENTRY,
            hook_is_door_unlocked_for_ped as *const () as usize,
            &ORIG_IS_DOOR_UNLOCKED_FOR_PED,
        ));
        ok += u32::from(place(
            base,
            "IsPedLockedOutOfVehicle",
            IS_PED_LOCKED_OUT_OF_VEH_RVA,
            &IS_PED_LOCKED_OUT_OF_VEH_ENTRY,
            hook_is_ped_locked_out_of_veh as *const () as usize,
            &ORIG_IS_PED_LOCKED_OUT_OF_VEH,
        ));
        ok += u32::from(place(
            base,
            "DefensiveTest",
            DEFENSIVE_TEST_RVA,
            &DEFENSIVE_TEST_ENTRY,
            hook_defensive_test as *const () as usize,
            &ORIG_DEFENSIVE_TEST,
        ));
        let hooks: [usize; 3] = [
            hook_hold_back_0 as *const () as usize,
            hook_hold_back_1 as *const () as usize,
            hook_hold_back_2 as *const () as usize,
        ];
        for (i, (rva, entry, name)) in HOLD_BACK_RVAS.iter().enumerate() {
            ok += u32::from(place(base, name, *rva, entry, hooks[i], &ORIG_HOLD_BACK[i]));
        }
        ok += u32::from(place(
            base,
            "InputDisable",
            INPUT_DISABLE_RVA,
            &INPUT_DISABLE_ENTRY,
            hook_input_disable as *const () as usize,
            &ORIG_INPUT_DISABLE,
        ));
        ok += u32::from(place(
            base,
            "InputDisableRelated",
            INPUT_DISABLE_RELATED_RVA,
            &INPUT_DISABLE_ENTRY,
            hook_input_disable_related as *const () as usize,
            &ORIG_INPUT_DISABLE_RELATED,
        ));
        ok += u32::from(place(
            base,
            "ReticleState",
            RETICLE_STATE_RVA,
            &RETICLE_STATE_ENTRY,
            hook_reticle_state as *const () as usize,
            &ORIG_RETICLE_STATE,
        ));
        ok += u32::from(place(
            base,
            "TargetingUpdateLocks",
            TARGETING_UPDATE_LOCKS_RVA,
            &TARGETING_UPDATE_LOCKS_ENTRY,
            hook_targeting_update_locks as *const () as usize,
            &ORIG_TARGETING_UPDATE_LOCKS,
        ));
        ok += u32::from(place(
            base,
            "IsTargetInNoCombatZone",
            IS_TARGET_IN_NO_COMBAT_ZONE_RVA,
            &IS_TARGET_IN_NO_COMBAT_ZONE_ENTRY,
            hook_is_target_in_no_combat_zone as *const () as usize,
            &ORIG_IS_TARGET_IN_NO_COMBAT_ZONE,
        ));
        ok += u32::from(place(
            base,
            "CanFireAtEntity",
            CAN_FIRE_AT_ENTITY_RVA,
            &CAN_FIRE_AT_ENTITY_ENTRY,
            hook_can_fire_at_entity as *const () as usize,
            &ORIG_CAN_FIRE_AT_ENTITY,
        ));
        ok += u32::from(place(
            base,
            "GetWeaponUseCode",
            GET_WEAPON_USE_CODE_RVA,
            &GET_WEAPON_USE_CODE_ENTRY,
            hook_get_weapon_use_code as *const () as usize,
            &ORIG_GET_WEAPON_USE_CODE,
        ));
        ok += u32::from(place(
            base,
            "GunFsmBlockedEnter",
            GUN_FSM_BLOCKED_ENTER_RVA,
            &GUN_FSM_BLOCKED_ENTER_ENTRY,
            hook_gun_fsm_blocked_enter as *const () as usize,
            &ORIG_GUN_FSM_BLOCKED_ENTER,
        ));
        ok += u32::from(place(
            base,
            "ShouldIgnoreBulletHit",
            SHOULD_IGNORE_BULLET_HIT_RVA,
            &SHOULD_IGNORE_BULLET_HIT_ENTRY,
            hook_should_ignore_bullet_hit as *const () as usize,
            &ORIG_SHOULD_IGNORE_BULLET_HIT,
        ));
        ok += u32::from(place(
            base,
            "HealthDataSetInvincible",
            HEALTH_DATA_SET_INVINCIBLE_RVA,
            &HEALTH_DATA_SET_INVINCIBLE_ENTRY,
            hook_health_data_set_invincible as *const () as usize,
            &ORIG_HEALTH_DATA_SET_INVINCIBLE,
        ));
        ok += u32::from(place(
            base,
            "HealthSetCompanionInvincible",
            HEALTH_SET_COMPANION_INVINCIBLE_RVA,
            &HEALTH_SET_COMPANION_INVINCIBLE_ENTRY,
            hook_health_set_companion_invincible as *const () as usize,
            &ORIG_HEALTH_SET_COMPANION_INVINCIBLE,
        ));
        ok += u32::from(place(
            base,
            "SetCompanionInvincible",
            SET_COMPANION_INVINCIBLE_RVA,
            &SET_COMPANION_INVINCIBLE_ENTRY,
            hook_set_companion_invincible as *const () as usize,
            &ORIG_SET_COMPANION_INVINCIBLE,
        ));
        ok += u32::from(place(
            base,
            "LockOnScore",
            LOCK_ON_SCORE_RVA,
            &LOCK_ON_SCORE_ENTRY,
            hook_lock_on_score as *const () as usize,
            &ORIG_LOCK_ON_SCORE,
        ));
        ok += u32::from(place(
            base,
            "LockOnScore_Pool",
            LOCK_ON_SCORE_POOL_RVA,
            &LOCK_ON_SCORE_ENTRY,
            hook_lock_on_score_pool as *const () as usize,
            &ORIG_LOCK_ON_SCORE_POOL,
        ));
        ok += u32::from(place(
            base,
            "LockOnScore_Sec",
            LOCK_ON_SCORE_SEC_RVA,
            &LOCK_ON_SCORE_ENTRY,
            hook_lock_on_score_sec as *const () as usize,
            &ORIG_LOCK_ON_SCORE_SEC,
        ));
        ok += u32::from(place(
            base,
            "LockOnIsThreat",
            LOCK_ON_IS_THREAT_RVA,
            &LOCK_ON_IS_THREAT_ENTRY,
            hook_lock_on_is_threat as *const () as usize,
            &ORIG_LOCK_ON_IS_THREAT,
        ));
        ok += u32::from(place_call_site(
            base,
            "GraderIsFriendly",
            GRADER_IS_FRIENDLY_CALLSITE_RVA,
            &GRADER_IS_FRIENDLY_CALLSITE_OLD,
            hook_grader_is_friendly_site as *const () as usize,
        ));
        ok += u32::from(place(
            base,
            "FindWeaponSafetyBlockedTarget",
            FIND_WEAPON_SAFETY_BLOCKED_TARGET_RVA,
            &FIND_WEAPON_SAFETY_BLOCKED_TARGET_ENTRY,
            hook_find_weapon_safety_blocked_target as *const () as usize,
            &ORIG_FIND_WEAPON_SAFETY_BLOCKED_TARGET,
        ));
        ok += u32::from(place(
            base,
            "LockOnFriendlyFilter",
            LOCK_ON_FRIENDLY_FILTER_RVA,
            &LOCK_ON_FRIENDLY_FILTER_ENTRY,
            hook_lock_on_friendly_filter as *const () as usize,
            &ORIG_LOCK_ON_FRIENDLY_FILTER,
        ));
        ok += u32::from(place(
            base,
            "GunTaskFriendlyGate",
            GUN_TASK_FRIENDLY_GATE_RVA,
            &GUN_TASK_FRIENDLY_GATE_ENTRY,
            hook_gun_task_friendly_gate as *const () as usize,
            &ORIG_GUN_TASK_FRIENDLY_GATE,
        ));
        ok += u32::from(place(
            base,
            "CanFireFriendlyGate",
            CAN_FIRE_FRIENDLY_GATE_RVA,
            &CAN_FIRE_FRIENDLY_GATE_ENTRY,
            hook_can_fire_friendly_gate as *const () as usize,
            &ORIG_CAN_FIRE_FRIENDLY_GATE,
        ));
        ok += u32::from(place_call_site(
            base,
            "FireAimAssistIsFriendly",
            FIRE_AIM_ASSIST_IS_FRIENDLY_CALLSITE_RVA,
            &FIRE_AIM_ASSIST_IS_FRIENDLY_CALLSITE_OLD,
            hook_fire_aim_assist_is_friendly_site as *const () as usize,
        ));
        ok += u32::from(place(
            base,
            "SetCompanionProofs",
            SET_COMPANION_PROOFS_RVA,
            &SET_COMPANION_PROOFS_ENTRY,
            hook_set_companion_proofs as *const () as usize,
            &ORIG_SET_COMPANION_PROOFS,
        ));
        ok += u32::from(place(
            base,
            "CanBulletCollideWithEntity",
            CAN_BULLET_COLLIDE_RVA,
            &CAN_BULLET_COLLIDE_ENTRY,
            hook_can_bullet_collide as *const () as usize,
            &ORIG_CAN_BULLET_COLLIDE,
        ));
        ok += u32::from(place(
            base,
            "BulletHitPredicate1",
            BULLET_HIT_PREDICATE1_RVA,
            &BULLET_HIT_PREDICATE1_ENTRY,
            hook_bullet_hit_predicate1 as *const () as usize,
            &ORIG_BULLET_HIT_PREDICATE1,
        ));
        ok += u32::from(place(
            base,
            "CanBulletDamageEntity",
            CAN_BULLET_DAMAGE_ENTITY_RVA,
            &CAN_BULLET_DAMAGE_ENTITY_ENTRY,
            hook_can_bullet_damage_entity as *const () as usize,
            &ORIG_CAN_BULLET_DAMAGE_ENTITY,
        ));
        ok += u32::from(place(
            base,
            "CanEntityTakeDamage",
            CAN_ENTITY_TAKE_DAMAGE_RVA,
            &CAN_ENTITY_TAKE_DAMAGE_ENTRY,
            hook_can_entity_take_damage as *const () as usize,
            &ORIG_CAN_ENTITY_TAKE_DAMAGE,
        ));
        ok += u32::from(place(
            base,
            "CWeaponDamageEvent::Apply",
            WEAPON_DAMAGE_EVENT_APPLY_RVA,
            &WEAPON_DAMAGE_EVENT_APPLY_ENTRY,
            hook_weapon_damage_event_apply as *const () as usize,
            &ORIG_WEAPON_DAMAGE_EVENT_APPLY,
        ));
        ok += u32::from(place(
            base,
            "IsTargetingBlocked",
            IS_TARGETING_BLOCKED_RVA,
            &IS_TARGETING_BLOCKED_ENTRY,
            hook_is_targeting_blocked as *const () as usize,
            &ORIG_IS_TARGETING_BLOCKED,
        ));
        ok += u32::from(place(
            base,
            "CanFireWeapon",
            CAN_FIRE_WEAPON_RVA,
            &CAN_FIRE_WEAPON_ENTRY,
            hook_can_fire_weapon as *const () as usize,
            &ORIG_CAN_FIRE_WEAPON,
        ));
        ok += u32::from(place(
            base,
            "CanFireAtVehicle",
            CAN_FIRE_AT_VEHICLE_RVA,
            &CAN_FIRE_AT_VEHICLE_ENTRY,
            hook_can_fire_at_vehicle as *const () as usize,
            &ORIG_CAN_FIRE_AT_VEHICLE,
        ));
        ok += u32::from(place(
            base,
            "ApplyHealthConfig",
            APPLY_HEALTH_CONFIG_RVA,
            &APPLY_HEALTH_CONFIG_ENTRY,
            hook_apply_health_config as *const () as usize,
            &ORIG_APPLY_HEALTH_CONFIG,
        ));
        ok += u32::from(place(
            base,
            "SetEntityProofBit",
            SET_ENTITY_PROOF_BIT_RVA,
            &SET_ENTITY_PROOF_BIT_ENTRY,
            hook_set_entity_proof_bit as *const () as usize,
            &ORIG_SET_ENTITY_PROOF_BIT,
        ));
        let aim_friendly_hooks: [usize; 9] = [
            hook_aim_friendly_site_0 as *const () as usize,
            hook_aim_friendly_site_1 as *const () as usize,
            hook_aim_friendly_site_2 as *const () as usize,
            hook_aim_friendly_site_3 as *const () as usize,
            hook_aim_friendly_site_4 as *const () as usize,
            hook_aim_friendly_site_5 as *const () as usize,
            hook_aim_friendly_site_6 as *const () as usize,
            hook_aim_friendly_site_7 as *const () as usize,
            hook_aim_friendly_site_8 as *const () as usize,
        ];
        for (i, (rva, old, name)) in AIM_FRIENDLY_CALLSITES.iter().enumerate() {
            ok += u32::from(place_call_site(base, name, *rva, old, aim_friendly_hooks[i]));
        }
        PATCHES_READY.store(true, Ordering::Release);
        apply_patches();
        tracing::info!(
            "mod: freeroam: FREE_COMBAT hooks placed ({ok}/70) + 1 live patch, on={free_combat}, steal_any_car={steal_any_car}, kill_allies={kill_allies}, kill_essential={kill_essential}"
        );
    }
}

// ============================================================================
// Part A: reputation (Temperament) & Relationship hooks
// ============================================================================

/// Computes the exact signed delta that `CTemperamentData::ApplyTemperamentEvent`
/// would apply, using the game's own read-only lookup and `AdjustDelta` helpers.
unsafe fn temperament_signed_delta(base: usize, entry: usize, event_hash: u32, raw_delta: f32) -> Option<f32> {
    let mgr: usize = unsafe { rd(base + G_TEMPERAMENT_MGR_RVA) };
    if mgr == 0 {
        return None;
    }
    let cfg: usize = unsafe { rd(mgr + MGR_CONFIG_OFF) };
    if cfg == 0 {
        return None;
    }
    let count: u32 = unsafe { rd(cfg) };
    let table: usize = unsafe { rd(cfg + 8) };
    let mode: u32 = unsafe { rd(entry + TEMP_MODE_OFF) };

    let lookup_cfg: extern "C" fn(u32, usize, u32, u32) -> usize =
        unsafe { std::mem::transmute(base + TEMP_LOOKUP_CFG_RVA) };
    let ev_cfg = lookup_cfg(count, table, mode, event_hash);
    if ev_cfg == 0 {
        return None;
    }
    let cur_val: f32 = unsafe { rd(entry + TEMP_VALUE_OFF) };
    let get_tier: extern "C" fn(f32) -> i32 =
        unsafe { std::mem::transmute(base + TEMP_GET_TIER_RVA) };
    let tier = get_tier(cur_val);
    let flags: u32 = unsafe { rd(ev_cfg + 0x10) };

    let adjust_delta: extern "C" fn(usize, f32, u32, i32) -> f32 =
        unsafe { std::mem::transmute(base + TEMP_ADJUST_DELTA_RVA) };
    Some(adjust_delta(entry, raw_delta, flags, tier))
}

extern "C" fn hook_temp_apply_event(entry: usize, event_hash: u32, delta: f32) {
    // Live switch (Mod Settings): off = the game's own function, untouched.
    if !FREE_KARMA_ON.load(Ordering::Relaxed) {
        let o: extern "C" fn(usize, u32, f32) = unsafe { std::mem::transmute(ORIG_TEMP_APPLY.load(Ordering::Acquire)) };
        return o(entry, event_hash, delta);
    }
    let base = BASE.load(Ordering::Acquire);
    if entry != 0 {
        unsafe {
            // Never allow permanent Irredeemable state lock.
            if rd::<i32>(entry + TEMP_STATE_OFF) == TEMP_STATE_IRREDEEMABLE {
                wr::<i32>(entry + TEMP_STATE_OFF, 0);
            }
            let signed = temperament_signed_delta(base, entry, event_hash, delta).unwrap_or(delta);
            if signed < 0.0 {
                log_once(
                    1,
                    event_hash,
                    format_args!(
                        "blocked negative reputation event {event_hash:#010x} (raw={delta:.2}, adj={signed:.2})"
                    ),
                );
                return;
            }
        }
    }

    let before = if entry != 0 {
        unsafe { rd::<f32>(entry + TEMP_VALUE_OFF) }
    } else {
        0.0
    };
    let orig: extern "C" fn(usize, u32, f32) =
        unsafe { std::mem::transmute(ORIG_TEMP_APPLY.load(Ordering::Acquire)) };
    orig(entry, event_hash, delta);

    if entry != 0 {
        unsafe {
            let after = rd::<f32>(entry + TEMP_VALUE_OFF);
            if after < before {
                wr::<f32>(entry + TEMP_VALUE_OFF, before);
            }
            if rd::<i32>(entry + TEMP_STATE_OFF) == TEMP_STATE_IRREDEEMABLE {
                wr::<i32>(entry + TEMP_STATE_OFF, 0);
            }
        }
    }
}

/// SwissTable lookup matching `0x1428520a3..0x142852152` + tunable resolution
/// matching `0x1428521ce..0x142852206`. Returns `Some(signed_delta)` if found.
unsafe fn relationship_event_delta(base: usize, event_hash: u32) -> Option<i32> {
    let mgr: usize = unsafe { rd(base + G_TEMPERAMENT_MGR_RVA) };
    if mgr == 0 {
        return None;
    }
    let cfg: usize = unsafe { rd(mgr + MGR_CONFIG_OFF) };
    if cfg == 0 {
        return None;
    }
    let bucket_count: u32 = unsafe { rd(cfg + CFG_REL_BUCKETS_COUNT_OFF) };
    let buckets_ptr: usize = unsafe { rd(cfg + CFG_REL_BUCKETS_PTR_OFF) };
    if bucket_count == 0 || buckets_ptr == 0 {
        return None;
    }
    let mask = bucket_count.wrapping_sub(1);
    let h_lo = (event_hash & 0x7f) as u8;
    let mut b = (event_hash >> 7) & mask;
    let mut default_delta: Option<i32> = None;

    for _ in 0..bucket_count.min(4096) {
        let bucket = buckets_ptr + (b as usize) * 0x150;
        let mut saw_empty = false;
        for slot in 0..16usize {
            let ctrl: u8 = unsafe { rd(bucket + slot) };
            if ctrl == h_lo {
                let entry = bucket + 0x10 + slot * 20;
                if unsafe { rd::<u32>(entry) } == event_hash {
                    default_delta = Some(unsafe { rd::<i32>(entry + 4) });
                    break;
                }
            }
            if (ctrl & 0x80) != 0 {
                saw_empty = true;
            }
        }
        if default_delta.is_some() || saw_empty {
            break;
        }
        b = b.wrapping_add(1) & mask;
    }

    let def = default_delta?;
    let tunable_ctx: usize = unsafe { rd(base + G_TUNABLE_CTX_RVA) };
    if tunable_ctx == 0 {
        return Some(def);
    }
    let hash_fn: extern "C" fn(u32, u32) -> u32 =
        unsafe { std::mem::transmute(base + TUNABLE_HASH_RVA) };
    let salt_fn: extern "C" fn(u32, *mut u32) =
        unsafe { std::mem::transmute(base + TUNABLE_SALT_RVA) };
    let get_i32: extern "C" fn(u32, i32) -> i32 =
        unsafe { std::mem::transmute(base + TUNABLE_GET_I32_RVA) };

    let key_base = hash_fn(REL_TUNABLE_NS, event_hash);
    let ctx_id: u32 = unsafe { rd(tunable_ctx + 0x40) };
    let mut salt: u32 = 0;
    salt_fn(ctx_id, &mut salt);
    Some(get_i32(key_base.wrapping_add(salt), def))
}

unsafe fn current_rel_score(base: usize) -> Option<(usize, i32)> {
    let mgr: usize = unsafe { rd(base + G_TEMPERAMENT_MGR_RVA) };
    if mgr == 0 {
        None
    } else {
        Some((mgr, unsafe { rd(mgr + MGR_REL_SCORE_OFF) }))
    }
}

extern "C" fn hook_rel_apply_event(event_hash: u32) {
    // Live switch (Mod Settings): off = the game's own function, untouched.
    if !FREE_KARMA_ON.load(Ordering::Relaxed) {
        let o: extern "C" fn(u32) = unsafe { std::mem::transmute(ORIG_REL_APPLY.load(Ordering::Acquire)) };
        return o(event_hash);
    }
    let base = BASE.load(Ordering::Acquire);
    if let Some(delta) = unsafe { relationship_event_delta(base, event_hash) } {
        if delta < 0 {
            log_once(
                2,
                event_hash,
                format_args!("blocked negative Relationship event {event_hash:#010x} (delta={delta})"),
            );
            return;
        }
    }
    let before = unsafe { current_rel_score(base) };
    let orig: extern "C" fn(u32) =
        unsafe { std::mem::transmute(ORIG_REL_APPLY.load(Ordering::Acquire)) };
    orig(event_hash);
    if let Some((mgr, old_score)) = before {
        unsafe {
            let after: i32 = rd(mgr + MGR_REL_SCORE_OFF);
            if after < old_score {
                wr(mgr + MGR_REL_SCORE_OFF, old_score);
            }
        }
    }
}

extern "C" fn hook_rel_apply_event2(event_hash: u32, sub_hash: u32) {
    // Live switch (Mod Settings): off = the game's own function, untouched.
    if !FREE_KARMA_ON.load(Ordering::Relaxed) {
        let o: extern "C" fn(u32, u32) = unsafe { std::mem::transmute(ORIG_REL_APPLY2.load(Ordering::Acquire)) };
        return o(event_hash, sub_hash);
    }
    let base = BASE.load(Ordering::Acquire);
    if event_hash == REL_DROP_TIER_HASH {
        log_once(
            3,
            event_hash,
            format_args!("blocked Relationship tier drop ({event_hash:#010x}, sub={sub_hash:#010x})"),
        );
        return;
    }
    if event_hash != REL_RAISE_TIER_HASH {
        if let Some(delta) = unsafe { relationship_event_delta(base, event_hash) } {
            if delta < 0 {
                log_once(
                    3,
                    event_hash,
                    format_args!(
                        "blocked negative Relationship event2 {event_hash:#010x} (sub={sub_hash:#010x}, delta={delta})"
                    ),
                );
                return;
            }
        }
    }
    let before = unsafe { current_rel_score(base) };
    let orig: extern "C" fn(u32, u32) =
        unsafe { std::mem::transmute(ORIG_REL_APPLY2.load(Ordering::Acquire)) };
    orig(event_hash, sub_hash);
    if let Some((mgr, old_score)) = before {
        unsafe {
            let after: i32 = rd(mgr + MGR_REL_SCORE_OFF);
            if after < old_score {
                wr(mgr + MGR_REL_SCORE_OFF, old_score);
            }
        }
    }
}

extern "C" fn hook_rel_set_score(score: i32, reason_hash: u32) {
    // Live switch (Mod Settings): off = the game's own function, untouched.
    if !FREE_KARMA_ON.load(Ordering::Relaxed) {
        let o: extern "C" fn(i32, u32) = unsafe { std::mem::transmute(ORIG_REL_SET_SCORE.load(Ordering::Acquire)) };
        return o(score, reason_hash);
    }
    let base = BASE.load(Ordering::Acquire);
    if let Some((_, cur)) = unsafe { current_rel_score(base) } {
        if cur > 0 && score < cur {
            log_once(
                4,
                reason_hash,
                format_args!("blocked Relationship score drop {cur} -> {score} (reason={reason_hash:#010x})"),
            );
            return;
        }
    }
    let orig: extern "C" fn(i32, u32) =
        unsafe { std::mem::transmute(ORIG_REL_SET_SCORE.load(Ordering::Acquire)) };
    orig(score, reason_hash);
}

extern "C" fn hook_rel_break() {
    // Live switch (Mod Settings): off = the game's own function, untouched.
    if !FREE_KARMA_ON.load(Ordering::Relaxed) {
        let o: extern "C" fn() = unsafe { std::mem::transmute(ORIG_REL_BREAK.load(Ordering::Acquire)) };
        return o();
    }
    log_once(5, 0, format_args!("blocked permanent Relationship breakdown"));
}

extern "C" fn hook_rel_lock() {
    // Live switch (Mod Settings): off = the game's own function, untouched.
    if !FREE_KARMA_ON.load(Ordering::Relaxed) {
        let o: extern "C" fn() = unsafe { std::mem::transmute(ORIG_REL_LOCK.load(Ordering::Acquire)) };
        return o();
    }
    log_once(5, 1, format_args!("blocked permanent Relationship lock"));
}

/// Resolves the game's configured maximum positive Temperament (Reputation) value using the exact
/// same config/tunable lookup as `CTemperamentData::ApplyTemperamentEvent` (`0x142848b81..0x142848bc2`).
unsafe fn resolve_max_temperament(base: usize, mgr: usize) -> f32 {
    let cfg: usize = unsafe { rd(mgr + MGR_CONFIG_OFF) };
    let default_max = if cfg != 0 {
        unsafe { rd::<f32>(cfg + CFG_TEMP_MAX_OFF) }
    } else {
        100.0
    };
    let mut max_val = default_max;
    let tunable_ctx: usize = unsafe { rd(base + G_TUNABLE_CTX_RVA) };
    if tunable_ctx != 0 {
        let hash_fn: extern "C" fn(u32, u32) -> u32 =
            unsafe { std::mem::transmute(base + TUNABLE_HASH_RVA) };
        let salt_fn: extern "C" fn(u32, *mut u32) =
            unsafe { std::mem::transmute(base + TUNABLE_SALT_RVA) };
        let get_f32: extern "C" fn(u32, f32) -> f32 =
            unsafe { std::mem::transmute(base + TUNABLE_GET_F32_RVA) };
        let key_base = hash_fn(TEMP_TUNABLE_NS, TEMP_MAX_VALUE_HASH);
        let ctx_id: u32 = unsafe { rd(tunable_ctx + 0x40) };
        let mut salt: u32 = 0;
        salt_fn(ctx_id, &mut salt);
        max_val = get_f32(key_base.wrapping_add(salt), default_max);
    }
    if !max_val.is_finite() || max_val <= 0.0 {
        100.0
    } else {
        max_val
    }
}

/// Immediately resets Jason & Lucia's Relationship score to max (100, clearing broken/locked flags
/// and phase-2 contribution meters) and resets every character's Reputation/Temperament in
/// `g_TemperamentMgr` to max positive (clearing Irredeemable & lock flags).
/// Returns `Some((old_rel_score, chars_updated, max_temp))` on success.
pub fn reset_relationship_and_reputation_to_max() -> Option<(i32, usize, f32)> {
    let base = BASE.load(Ordering::Acquire);
    if base == 0 {
        return None;
    }
    unsafe {
        let mgr: usize = rd(base + G_TEMPERAMENT_MGR_RVA);
        if mgr == 0 {
            return None;
        }
        let old_score: i32 = rd(mgr + MGR_REL_SCORE_OFF);
        let old_broken: u8 = rd(mgr + MGR_REL_BROKEN_OFF);
        let old_locked: u8 = rd(mgr + MGR_REL_LOCKED_OFF);
        wr::<u8>(mgr + MGR_REL_BROKEN_OFF, 0);
        wr::<u8>(mgr + MGR_REL_LOCKED_OFF, 0);
        if rd::<i32>(mgr + MGR_REL_MAX_OFF) < REL_SCORE_MAX {
            wr::<i32>(mgr + MGR_REL_MAX_OFF, REL_SCORE_MAX);
        }
        if rd::<i32>(mgr + MGR_REL_MIN_OFF) > 0 {
            wr::<i32>(mgr + MGR_REL_MIN_OFF, 0);
        }
        // Use the game's own Rel_SetScore so HUD/scripts/telemetry also refresh cleanly.
        let orig_set = ORIG_REL_SET_SCORE.load(Ordering::Acquire);
        if orig_set != 0 {
            let set_fn: extern "C" fn(i32, u32) = std::mem::transmute(orig_set);
            set_fn(REL_SCORE_MAX, 0);
        } else {
            wr::<i32>(mgr + MGR_REL_SCORE_OFF, REL_SCORE_MAX);
        }
        // Ensure both Jason (+0x180) and Lucia (+0x184) satisfy phase-2's dual-contribution check.
        let get_thresh: extern "C" fn() -> i32 =
            std::mem::transmute(base + REL_GET_PHASE2_THRESHOLD_RVA);
        let thresh = get_thresh();
        if thresh > 0 {
            if rd::<i32>(mgr + MGR_REL_JASON_METER_OFF) < thresh {
                wr::<i32>(mgr + MGR_REL_JASON_METER_OFF, thresh);
            }
            if rd::<i32>(mgr + MGR_REL_LUCIA_METER_OFF) < thresh {
                wr::<i32>(mgr + MGR_REL_LUCIA_METER_OFF, thresh);
            }
        }

        // Reset every character's Temperament/Reputation entry in g_TemperamentMgr's SwissTable.
        let max_temp = resolve_max_temperament(base, mgr);
        let bucket_count: u32 = rd(mgr + MGR_TEMP_BUCKETS_COUNT_OFF);
        let buckets_ptr: usize = rd(mgr + MGR_TEMP_BUCKETS_PTR_OFF);
        let mut updated = 0usize;
        if buckets_ptr != 0 && bucket_count > 0 {
            for b in 0..bucket_count.min(4096) as usize {
                let bucket = buckets_ptr + b * 0x1710;
                for slot in 0..16usize {
                    let ctrl: u8 = rd(bucket + slot);
                    if (ctrl & 0x80) == 0 {
                        let slot_ptr = bucket + 0x10 + slot * 0x170;
                        let char_hash: u32 = rd(slot_ptr);
                        let entry = slot_ptr + 0x08;
                        let old_val: f32 = rd(entry + TEMP_VALUE_OFF);
                        let old_state: i32 = rd(entry + TEMP_STATE_OFF);
                        wr::<f32>(entry + TEMP_VALUE_OFF, max_temp);
                        wr::<i32>(entry + TEMP_STATE_OFF, 0);
                        wr::<u8>(entry + TEMP_LOCKED_OFF, 0);
                        updated += 1;
                        tracing::info!(
                            "mod: freeroam: reset reputation for {char_hash:#010x}: {old_val:.1} -> {max_temp:.1} (state {old_state} -> 0)"
                        );
                    }
                }
            }
        }
        KARMA_RESET_APPLIED.store(true, Ordering::Release);
        let new_score: i32 = rd(mgr + MGR_REL_SCORE_OFF);
        tracing::info!(
            "mod: freeroam: reset Relationship & Reputation to positive max (rel {old_score} -> {new_score}, broken {old_broken}->0, locked {old_locked}->0, chars={updated}, max_temp={max_temp:.1})"
        );
        Some((old_score, updated, max_temp))
    }
}

extern "C" fn hook_temp_save_load(save_data: usize) {
    let free_karma = FREE_KARMA_ON.load(Ordering::Relaxed);
    let reset_pos = RESET_KARMA_POSITIVE_ON.load(Ordering::Relaxed);
    // Live switches (Mod Settings): both off = the game's own function, untouched.
    if !free_karma && !reset_pos {
        let o: extern "C" fn(usize) = unsafe { std::mem::transmute(ORIG_TEMP_SAVE_LOAD.load(Ordering::Acquire)) };
        return o(save_data);
    }
    let orig: extern "C" fn(usize) =
        unsafe { std::mem::transmute(ORIG_TEMP_SAVE_LOAD.load(Ordering::Acquire)) };
    orig(save_data);

    if reset_pos {
        let _ = reset_relationship_and_reputation_to_max();
        return;
    }

    let base = BASE.load(Ordering::Acquire);
    unsafe {
        let mgr: usize = rd(base + G_TEMPERAMENT_MGR_RVA);
        if mgr != 0 {
            let broken = rd::<u8>(mgr + MGR_REL_BROKEN_OFF) != 0;
            let locked = rd::<u8>(mgr + MGR_REL_LOCKED_OFF) != 0;
            if broken || locked {
                wr::<u8>(mgr + MGR_REL_BROKEN_OFF, 0);
                wr::<u8>(mgr + MGR_REL_LOCKED_OFF, 0);
                if rd::<i32>(mgr + MGR_REL_MAX_OFF) < REL_SCORE_MAX {
                    wr::<i32>(mgr + MGR_REL_MAX_OFF, REL_SCORE_MAX);
                }
                let cur: i32 = rd(mgr + MGR_REL_SCORE_OFF);
                if cur < 36 {
                    wr::<i32>(mgr + MGR_REL_SCORE_OFF, 36);
                }
                tracing::info!("mod: freeroam: cleared broken/locked Relationship flags on save load");
            }
        }
        if save_data != 0 {
            let count: u32 = rd(save_data + 0x0c);
            let entries: usize = rd(save_data + 0x10);
            if entries != 0 && count > 0 {
                let find_entry: extern "C" fn(u32) -> usize =
                    std::mem::transmute(base + TEMP_FIND_ENTRY_RVA);
                for i in 0..count.min(16) as usize {
                    let char_hash: u32 = rd(entries + i * 0x20);
                    let entry = find_entry(char_hash);
                    if entry != 0 {
                        let old_val: f32 = rd(entry + TEMP_VALUE_OFF);
                        let old_state: i32 = rd(entry + TEMP_STATE_OFF);
                        let mut changed = false;
                        if old_state == TEMP_STATE_IRREDEEMABLE {
                            wr::<i32>(entry + TEMP_STATE_OFF, 0);
                            wr::<u8>(entry + TEMP_LOCKED_OFF, 0);
                            changed = true;
                        }
                        if old_val < 0.0 {
                            wr::<f32>(entry + TEMP_VALUE_OFF, 0.0);
                            changed = true;
                        }
                        if changed {
                            tracing::info!(
                                "mod: freeroam: healed loaded reputation for {char_hash:#010x} (val {old_val:.1} -> >=0.0, state {old_state} -> 0)"
                            );
                        }
                    }
                }
            }
        }
    }
}

// ============================================================================
// Part B: Free Combat (Weapon/Area Lockouts & Non-Essential NPC Protection)
// ============================================================================

#[inline]
fn is_combat_input_hash(hash: u32) -> bool {
    COMBAT_INPUT_HASHES.contains(&hash)
}

#[inline]
fn is_club_stage_movement_input_hash(hash: u32) -> bool {
    CLUB_STAGE_MOVEMENT_INPUT_HASHES.contains(&hash)
}

#[inline]
unsafe fn local_player_ped(base: usize) -> usize {
    unsafe { rd(base + PLAYER_PED_RVA) }
}

#[inline]
unsafe fn is_local_player_id(base: usize, entity_id: u32) -> bool {
    let f: extern "C" fn(u32) -> u8 =
        unsafe { std::mem::transmute(base + IS_LOCAL_PLAYER_PED_RVA) };
    f(entity_id) != 0
}

#[inline]
unsafe fn is_protagonist_ped(base: usize, entity: usize) -> bool {
    let f: extern "C" fn(usize) -> u8 =
        unsafe { std::mem::transmute(base + IS_PROTAGONIST_PED_RVA) };
    f(entity) != 0
}

/// Checks if `target` is in `player`'s active squad/companion group (`CPlayerGroup`),
/// matching `0x1427fe42d..0x1427fe4a4` and `0x1427fc940..0x1427fc973`.
unsafe fn is_in_player_group(base: usize, player: usize, target: usize) -> bool {
    if player == 0 || target == 0 {
        return false;
    }
    let player_id: u32 = unsafe { rd(player + ENTITY_ID_OFF) };
    let get_grp: extern "C" fn(u32) -> usize =
        unsafe { std::mem::transmute(base + GET_PLAYER_GROUP_COMP_RVA) };
    let grp_comp = get_grp(player_id);
    if grp_comp == 0 {
        return false;
    }
    let grp_mgr: usize = unsafe { rd(grp_comp + 8) };
    let grp_id: u32 = unsafe { rd(grp_comp + 0x680) };
    let is_member: extern "C" fn(usize, u32, usize) -> u8 =
        unsafe { std::mem::transmute(base + IS_PED_IN_GROUP_RVA) };
    is_member(grp_mgr, grp_id, target) != 0
}

/// Checks if `target` has relationship group `REL_PLAYER_ALLY` (`0xa448ef1c`),
/// matching `0x1427fe559..0x1427fe577`.
unsafe fn is_rel_player_ally(base: usize, target: usize) -> bool {
    if target == 0 {
        return false;
    }
    let get_rel: extern "C" fn(usize) -> usize =
        unsafe { std::mem::transmute(base + GET_REL_GROUP_RVA) };
    let rel = get_rel(target);
    rel != 0 && unsafe { rd::<u32>(rel + 0x10) } == REL_PLAYER_ALLY_HASH
}

/// Returns `true` if `target` MUST stay protected:
/// - Always protects the local player himself.
/// - By default, also protects both protagonists, active mission squad/group companions,
///   and `REL_PLAYER_ALLY` mission allies (unless `BBC_MOD_KILL_ALLIES=1`).
/// - When `BBC_MOD_KILL_ESSENTIAL=1` is set, all NPCs (including the other protagonist,
///   squad/group companions, and mission allies) can be targeted, damaged, and killed.
unsafe fn is_essential_ped(base: usize, player_hint: usize, target: usize) -> bool {
    if target == 0 {
        return true;
    }
    let player = if player_hint != 0 {
        player_hint
    } else {
        unsafe { local_player_ped(base) }
    };
    if target == player {
        return true;
    }
    let target_id: u32 = unsafe { rd(target + ENTITY_ID_OFF) };
    if unsafe { is_local_player_id(base, target_id) } {
        return true;
    }
    if KILL_ESSENTIAL.load(Ordering::Relaxed) {
        return false;
    }
    if unsafe { is_protagonist_ped(base, target) } {
        return true;
    }
    if unsafe { is_in_player_group(base, player, target) } {
        return true;
    }
    if !KILL_ALLIES.load(Ordering::Relaxed) && unsafe { is_rel_player_ally(base, target) } {
        return true;
    }
    false
}

/// Strips combat/bullet/invincible/pass-through proofs on `CDamageProofsComponent` (`comp_0x4f`:
/// `+0x10`, `+0x14`, `+0x18`) and bullet-ignore / damage-abort `CPedFlags` (`+0x4a/+0xd6 & 2`,
/// `+0x6a/+0xf6 & 4`) on a live non-essential ped. Returns `(old_f10, old_f14, old_f18)`.
unsafe fn clear_ped_proofs_and_bullet_flags(base: usize, entity_id: u32) -> (u32, u32, u32) {
    if unsafe { is_local_player_id(base, entity_id) } {
        return (0, 0, 0);
    }
    let get_proofs: extern "C" fn(u32) -> usize =
        unsafe { std::mem::transmute(base + GET_DAMAGE_PROOFS_COMP_RVA) };
    let dmg_comp = get_proofs(entity_id);
    let mut old_f10 = 0u32;
    let mut old_f14 = 0u32;
    let mut old_f18 = 0u32;
    if dmg_comp != 0 {
        unsafe {
            old_f10 = rd::<u32>(dmg_comp + 0x10);
            old_f14 = rd::<u32>(dmg_comp + 0x14);
            old_f18 = rd::<u32>(dmg_comp + 0x18);
            if (old_f10 & CLEARABLE_PROOF_BITS) != 0 {
                wr::<u32>(dmg_comp + 0x10, old_f10 & !CLEARABLE_PROOF_BITS);
            }
            if (old_f14 & CLEARABLE_PROOF_BITS) != 0 {
                wr::<u32>(dmg_comp + 0x14, old_f14 & !CLEARABLE_PROOF_BITS);
            }
            if old_f18 == 1 || old_f18 == 2 {
                wr::<u32>(dmg_comp + 0x18, 0);
            }
            if ((old_f10 | old_f14) & CLEARABLE_PROOF_BITS) != 0 || old_f18 == 1 || old_f18 == 2 {
                log_once(
                    81,
                    entity_id & 0x1ffff,
                    format_args!(
                        "cleared comp_0x4f proofs on NPC (entity_id={entity_id:#x}, f10={old_f10:#x}, f14={old_f14:#x}, f18={old_f18})"
                    ),
                );
            }
        }
    }
    let get_pf: extern "C" fn(u32) -> usize =
        unsafe { std::mem::transmute(base + GET_PED_FLAGS_COMP_RVA) };
    let pf = get_pf(entity_id);
    if pf != 0 {
        unsafe {
            let b4a: u8 = rd(pf + 0x4a);
            let bd6: u8 = rd(pf + 0xd6);
            let b6a: u8 = rd(pf + 0x6a);
            let bf6: u8 = rd(pf + 0xf6);
            if ((b4a | bd6) & 2) != 0 || ((b6a | bf6) & 4) != 0 {
                if (b4a & 2) != 0 {
                    wr::<u8>(pf + 0x4a, b4a & !2);
                }
                if (bd6 & 2) != 0 {
                    wr::<u8>(pf + 0xd6, bd6 & !2);
                }
                if (b6a & 4) != 0 {
                    wr::<u8>(pf + 0x6a, b6a & !4);
                }
                if (bf6 & 4) != 0 {
                    wr::<u8>(pf + 0xf6, bf6 & !4);
                }
                log_once(
                    82,
                    entity_id & 0x1ffff,
                    format_args!(
                        "cleared bullet-ignore CPedFlags on NPC (entity_id={entity_id:#x}, b4a={b4a:#x}, bd6={bd6:#x}, b6a={b6a:#x}, bf6={bf6:#x})"
                    ),
                );
            }
        }
    }
    (old_f10, old_f14, old_f18)
}

/// Clears `CHealthData::m_bInvincible` (`+0x89`/`+0x88`), unlocks all encrypted health
/// reserve masks via `0x14597ffa0`, clears `comp_0x4f` proofs and bullet-ignore `CPedFlags`,
/// and (under `KILL_ESSENTIAL`/`KILL_ALLIES`) strips companion anti-death locks
/// (`0x144bbc750(hd, hc, 0)`, damage proofs `0x1457638a0(comp, 0)`, and ped flag `0x1cf`).
unsafe fn clear_npc_invincibility(base: usize, entity: usize) -> (u32, u32, u32) {
    let entity_id: u32 = unsafe { rd(entity + ENTITY_ID_OFF) };
    if unsafe { is_local_player_id(base, entity_id) } {
        return (0, 0, 0);
    }
    let old_proofs @ (old_f10, _, _) = unsafe { clear_ped_proofs_and_bullet_flags(base, entity_id) };
    let get_health: extern "C" fn(u32) -> usize =
        unsafe { std::mem::transmute(base + GET_HEALTH_COMP_RVA) };
    let hc = get_health(entity_id);
    if hc == 0 {
        return old_proofs;
    }
    unsafe {
        let f17: u8 = rd(hc + 0x17);
        if (f17 & 2) != 0 {
            wr(hc + 0x17, f17 & !2);
        }
        let hdata: usize = rd(hc + 0x20);
        if hdata != 0 {
            let was_invinc = rd::<u8>(hdata + 0x89) != 0 || rd::<u8>(hdata + 0x88) != 0;
            if was_invinc {
                wr::<u8>(hdata + 0x89, 0);
                log_once(
                    10,
                    entity_id & 0x1ffff,
                    format_args!("cleared invincibility on NPC (entity_id={entity_id:#x})"),
                );
            }
            let strip_companion_locks =
                KILL_ESSENTIAL.load(Ordering::Relaxed) || KILL_ALLIES.load(Ordering::Relaxed);
            let first_unlock = if strip_companion_locks {
                let mut g = UNLOCKED_RESERVE_IDS.lock().unwrap_or_else(|e| e.into_inner());
                let set = g.get_or_insert_with(HashSet::new);
                if set.len() >= 4096 {
                    set.clear();
                }
                set.insert(entity_id)
            } else {
                false
            };
            let has_owner = rd::<usize>(hdata + 0xd20) != 0;
            let mut had_death_lock = false;
            if has_owner {
                let has_companion_proofs = (old_f10 & 0x702) != 0;
                if strip_companion_locks {
                    let hc14: u32 = rd(hc + 0x14);
                    let can_die: u8 = rd(hdata + 0x124);
                    let h_b0: i32 = rd(hdata + 0xb0);
                    let h_b4: i32 = rd(hdata + 0xb4);
                    had_death_lock = (hc14 & 0x0200_0000) != 0 || can_die == 0 || h_b4 < 6;
                    if had_death_lock || has_companion_proofs || first_unlock {
                        let orig_addr = ORIG_HEALTH_SET_COMPANION_INVINCIBLE.load(Ordering::Acquire);
                        let set_comp_inv: extern "C" fn(usize, usize, u8) = std::mem::transmute(
                            if orig_addr != 0 {
                                orig_addr
                            } else {
                                base + HEALTH_SET_COMPANION_INVINCIBLE_RVA
                            },
                        );
                        set_comp_inv(hdata, hc, 0);
                        let forced_can_die = if rd::<u8>(hdata + 0x124) == 0
                            && !is_local_player_id(base, entity_id)
                        {
                            wr::<u8>(hdata + 0x124, 1);
                            true
                        } else {
                            false
                        };
                        let set_ped_flag: extern "C" fn(usize, u32, u8) =
                            std::mem::transmute(base + SET_PED_CONFIG_FLAG_RVA);
                        set_ped_flag(entity, 0x1cf, 0);
                        if had_death_lock || has_companion_proofs || forced_can_die {
                            log_once(
                                72,
                                entity_id & 0x1ffff,
                                format_args!(
                                    "cleared companion anti-death locks on NPC (entity_id={entity_id:#x}, hc14_bit25={}, can_die={can_die}, forced_can_die={forced_can_die}, h_b0={h_b0}, h_b4={h_b4}, dmg_flags={old_f10:#x})",
                                    (hc14 & 0x0200_0000) != 0,
                                ),
                            );
                        }
                    }
                } else if has_companion_proofs {
                    log_once(
                        72,
                        entity_id & 0x1ffff,
                        format_args!(
                            "cleared companion damage proofs on NPC (entity_id={entity_id:#x}, dmg_flags={old_f10:#x})"
                        ),
                    );
                }
            }
            if (was_invinc || had_death_lock || first_unlock) && has_owner {
                let unlock_reserves: extern "C" fn(usize) =
                    std::mem::transmute(base + HEALTH_DATA_UNLOCK_RESERVES_RVA);
                unlock_reserves(hdata);
            }
        }
    }
    old_proofs
}

extern "C" fn hook_get_weapon_block_reason(ped: usize) -> u32 {
    // Live switch (Mod Settings): off = the game's own function, untouched.
    if !FREE_COMBAT_ON.load(Ordering::Relaxed) {
        let o: extern "C" fn(usize) -> u32 = unsafe { std::mem::transmute(ORIG_WEAPON_BLOCK.load(Ordering::Acquire)) };
        return o(ped);
    }
    let orig: extern "C" fn(usize) -> u32 =
        unsafe { std::mem::transmute(ORIG_WEAPON_BLOCK.load(Ordering::Acquire)) };
    let reason = orig(ped);
    if reason == 0 || ped == 0 {
        return reason;
    }
    let base = BASE.load(Ordering::Acquire);
    let ped_id: u32 = unsafe { rd(ped + ENTITY_ID_OFF) };
    if !unsafe { is_local_player_id(base, ped_id) } {
        return reason;
    }

    // Bypass area/interior/script weapon restrictions while preserving physical
    // states (dead/dying=0x08, swimming/climbing/ragdoll=0x0b..0x10, etc.).
    match reason {
        0x04 // CPedFlags +0x13/+0x9f bit 1 (no weapon use)
        | 0x09 // global gameplay tag 0x2c790e9c (local player, 0x14012ac20) -- seen in a test run
        | 0x0a // 0x140431bc0 per-ped weapon hold (local player) -- seen in a test run
        | 0x14 // Interior / venue weapon ban (0x7ec1e531)
        | 0x26 // CPlayerInfo safe-zone / neighborhood weapon ban
        | 0x2e // pending per-ped list (+0x88 != +0x90, 0x1450e1520) -- seen in a test run
        | 0x27 // CPedFlags +0x61/+0xed bit 2 (DisableWeaponUse)
        | 0x28 // CPlayerInfo +0x100a bit 6 (DISABLE_PLAYER_FIRING)
        => {
            log_once(
                11,
                reason,
                format_args!("bypassed weapon block reason {reason:#x} for player"),
            );
            0
        }
        _ => {
            log_once(
                12,
                reason,
                format_args!("preserved physical/state weapon block reason {reason:#x}"),
            );
            reason
        }
    }
}

extern "C" fn hook_disable_player_firing(player_idx: u8, disable: u8) {
    // Live switch (Mod Settings): off = the game's own function, untouched.
    if !FREE_COMBAT_ON.load(Ordering::Relaxed) {
        let o: extern "C" fn(u8, u8) = unsafe { std::mem::transmute(ORIG_DISABLE_FIRING.load(Ordering::Acquire)) };
        return o(player_idx, disable);
    }
    if disable != 0 {
        log_once(
            13,
            player_idx as u32,
            format_args!("blocked DISABLE_PLAYER_FIRING(player={player_idx}, true)"),
        );
        return;
    }
    let orig: extern "C" fn(u8, u8) =
        unsafe { std::mem::transmute(ORIG_DISABLE_FIRING.load(Ordering::Acquire)) };
    orig(player_idx, disable);
}

extern "C" fn hook_disable_control_action(pad_idx: i32, input_hash: u32, disable_related: u8) {
    let combat_on = FREE_COMBAT_ON.load(Ordering::Relaxed);
    let stage_on = bbc_mods::club_stage_unlock_active();
    // Live switch (Mod Settings): off = the game's own function, untouched.
    if !combat_on && !stage_on {
        let o: extern "C" fn(i32, u32, u8) = unsafe { std::mem::transmute(ORIG_DISABLE_CTRL.load(Ordering::Acquire)) };
        return o(pad_idx, input_hash, disable_related);
    }
    if pad_idx == 0 && combat_on && is_combat_input_hash(input_hash) {
        log_once(
            14,
            input_hash,
            format_args!("blocked DISABLE_CONTROL_ACTION for combat input {input_hash:#010x}"),
        );
        return;
    }
    if pad_idx == 0 && stage_on && is_club_stage_movement_input_hash(input_hash) {
        log_once(
            62,
            input_hash,
            format_args!("kept stage jump/climb input {input_hash:#010x} enabled while on club shift"),
        );
        return;
    }
    let orig: extern "C" fn(i32, u32, u8) =
        unsafe { std::mem::transmute(ORIG_DISABLE_CTRL.load(Ordering::Acquire)) };
    orig(pad_idx, input_hash, disable_related);
}

extern "C" fn hook_disable_related_controls(pad_idx: i32, input_hash: u32) {
    let combat_on = FREE_COMBAT_ON.load(Ordering::Relaxed);
    let stage_on = bbc_mods::club_stage_unlock_active();
    // Live switch (Mod Settings): off = the game's own function, untouched.
    if !combat_on && !stage_on {
        let o: extern "C" fn(i32, u32) = unsafe { std::mem::transmute(ORIG_DISABLE_RELATED.load(Ordering::Acquire)) };
        return o(pad_idx, input_hash);
    }
    if pad_idx == 0 && combat_on && is_combat_input_hash(input_hash) {
        log_once(
            15,
            input_hash,
            format_args!("blocked DISABLE_RELATED_CONTROLS for combat input {input_hash:#010x}"),
        );
        return;
    }
    if pad_idx == 0 && stage_on && is_club_stage_movement_input_hash(input_hash) {
        log_once(
            63,
            input_hash,
            format_args!("kept stage jump/climb related input {input_hash:#010x} enabled while on club shift"),
        );
        return;
    }
    let orig: extern "C" fn(i32, u32) =
        unsafe { std::mem::transmute(ORIG_DISABLE_RELATED.load(Ordering::Acquire)) };
    orig(pad_idx, input_hash);
}

extern "C" fn hook_cannot_fire_at_ped(player: usize, target: usize, check_trait: u8) -> u8 {
    // Live switch (Mod Settings): off = the game's own function, untouched.
    if !FREE_COMBAT_ON.load(Ordering::Relaxed) {
        let o: extern "C" fn(usize, usize, u8) -> u8 = unsafe { std::mem::transmute(ORIG_CANNOT_FIRE.load(Ordering::Acquire)) };
        return o(player, target, check_trait);
    }
    let orig: extern "C" fn(usize, usize, u8) -> u8 =
        unsafe { std::mem::transmute(ORIG_CANNOT_FIRE.load(Ordering::Acquire)) };
    let res = orig(player, target, check_trait);
    if res == 0 || target == 0 {
        return res;
    }
    let base = BASE.load(Ordering::Acquire);
    // Keep essential NPCs (both protagonists, active squad/group, mission allies) protected.
    if unsafe { is_essential_ped(base, player, target) } {
        return res;
    }
    // Reason 0x18 also covers special scripted anim 0x811f9939; 0x19 is non-combatant
    // trait 0x5efbd0be; 0x17 is REL_PLAYER_ALLY (if KILL_ALLIES=1). Allow firing!
    log_once(
        16,
        res as u32,
        format_args!("unblocked aiming/firing at non-essential NPC (reason={res:#x})"),
    );
    0
}

extern "C" fn hook_is_entity_immune(entity: usize, dmg_event: usize) -> u8 {
    // Live switch (Mod Settings): off = the game's own function, untouched.
    if !FREE_COMBAT_ON.load(Ordering::Relaxed) {
        let o: extern "C" fn(usize, usize) -> u8 = unsafe { std::mem::transmute(ORIG_IS_IMMUNE.load(Ordering::Acquire)) };
        return o(entity, dmg_event);
    }
    let base = BASE.load(Ordering::Acquire);
    if entity != 0 && unsafe { rd::<u8>(entity + ENTITY_TYPE_OFF) } == ENTITY_TYPE_PED {
        let entity_id: u32 = unsafe { rd(entity + ENTITY_ID_OFF) };
        let is_dead: extern "C" fn(u32) -> u8 =
            unsafe { std::mem::transmute(base + IS_DEAD_OR_DYING_RVA) };
        // Corpse parity: let dead/dying peds pass through the game's original IsEntityImmune.
        if is_dead(entity_id) == 0 && !unsafe { is_essential_ped(base, 0, entity) } {
            if KILL_ESSENTIAL.load(Ordering::Relaxed) {
                let protag = unsafe { is_protagonist_ped(base, entity) };
                let player = unsafe { local_player_ped(base) };
                let in_grp = unsafe { is_in_player_group(base, player, entity) };
                if protag || in_grp {
                    log_once(
                        66,
                        entity_id & 0x1ffff,
                        format_args!(
                            "IsEntityImmune reached for essential NPC (entity_id={entity_id:#x}, protag={protag}, in_grp={in_grp})"
                        ),
                    );
                }
            }
            unsafe { clear_npc_invincibility(base, entity) };
            return 0;
        }
    }
    let orig: extern "C" fn(usize, usize) -> u8 =
        unsafe { std::mem::transmute(ORIG_IS_IMMUNE.load(Ordering::Acquire)) };
    orig(entity, dmg_event)
}

extern "C" fn hook_set_entity_invincible(entity: usize, invincible: u8) {
    // Live switch (Mod Settings): off = the game's own function, untouched.
    if !FREE_COMBAT_ON.load(Ordering::Relaxed) {
        let o: extern "C" fn(usize, u8) = unsafe { std::mem::transmute(ORIG_SET_INVINCIBLE.load(Ordering::Acquire)) };
        return o(entity, invincible);
    }
    if invincible != 0 && entity != 0 {
        let base = BASE.load(Ordering::Acquire);
        if unsafe { rd::<u8>(entity + ENTITY_TYPE_OFF) } == ENTITY_TYPE_PED
            && !unsafe { is_essential_ped(base, 0, entity) }
        {
            log_once(
                18,
                unsafe { rd::<u32>(entity + ENTITY_ID_OFF) } & 0x1ffff,
                format_args!("blocked SetEntityInvincible(true) on non-essential NPC"),
            );
            return;
        }
    }
    let orig: extern "C" fn(usize, u8) =
        unsafe { std::mem::transmute(ORIG_SET_INVINCIBLE.load(Ordering::Acquire)) };
    orig(entity, invincible);
}

extern "C" fn hook_set_reserve_locked(entity: usize, reserve_id: u32, locked: u8) {
    // Live switch (Mod Settings): off = the game's own function, untouched.
    if !FREE_COMBAT_ON.load(Ordering::Relaxed) {
        let o: extern "C" fn(usize, u32, u8) = unsafe { std::mem::transmute(ORIG_SET_RESERVE_LOCK.load(Ordering::Acquire)) };
        return o(entity, reserve_id, locked);
    }
    if locked != 0 && entity != 0 {
        let base = BASE.load(Ordering::Acquire);
        if unsafe { rd::<u8>(entity + ENTITY_TYPE_OFF) } == ENTITY_TYPE_PED
            && !unsafe { is_essential_ped(base, 0, entity) }
        {
            log_once(
                19,
                reserve_id,
                format_args!("blocked health-reserve lock (reserve={reserve_id:#x}) on non-essential NPC"),
            );
            return;
        }
    }
    let orig: extern "C" fn(usize, u32, u8) =
        unsafe { std::mem::transmute(ORIG_SET_RESERVE_LOCK.load(Ordering::Acquire)) };
    orig(entity, reserve_id, locked);
}

extern "C" fn hook_can_be_damaged(entity: usize) -> u8 {
    // Live switch (Mod Settings): off = the game's own function, untouched.
    if !FREE_COMBAT_ON.load(Ordering::Relaxed) {
        let o: extern "C" fn(usize) -> u8 = unsafe { std::mem::transmute(ORIG_CAN_BE_DAMAGED.load(Ordering::Acquire)) };
        return o(entity);
    }
    let orig: extern "C" fn(usize) -> u8 =
        unsafe { std::mem::transmute(ORIG_CAN_BE_DAMAGED.load(Ordering::Acquire)) };
    let res = orig(entity);
    if res != 0 || entity == 0 {
        return res;
    }
    let base = BASE.load(Ordering::Acquire);
    if unsafe { rd::<u8>(entity + ENTITY_TYPE_OFF) } == ENTITY_TYPE_PED {
        let entity_id: u32 = unsafe { rd(entity + ENTITY_ID_OFF) };
        let is_dead: extern "C" fn(u32) -> u8 =
            unsafe { std::mem::transmute(base + IS_DEAD_OR_DYING_RVA) };
        if is_dead(entity_id) == 0 && !unsafe { is_essential_ped(base, 0, entity) } {
            unsafe { clear_npc_invincibility(base, entity) };
            log_once(
                20,
                entity_id & 0x1ffff,
                format_args!("overrode CanBeDamaged=false for alive NPC (entity_id={entity_id:#x})"),
            );
            return 1;
        }
    }
    res
}

/// FREE_COMBAT lifts ALL the locks of a "calm" zone (one whose lock set holds any combat bit: protagonist A's
/// neighborhood, clubs, safehouses), not only the combat list: a clean test run still
/// could not raise the gun while the neighborhood kept word0 bits 0,1,6,10,11,14,25,26,28, word1 45,55
/// and word2 0x43,0x53 on the player (0x43 asked just before aiming). Zones with no combat bit (mission
/// zones) keep every lock. The zone callback 0x1440f3260 COPIES one zone's 12-byte set (from its config
/// +0x6c / +0x78) into the player's, so each set seen there is one zone's. Off with
/// BBC_MOD_KEEP_AREA_LOCKS=1 (then only the combat list goes).
static LIFT_CALM_ZONES: AtomicBool = AtomicBool::new(true);

#[inline]
fn lock_mask(word: usize) -> u32 {
    COMBAT_VOLUMELOCK_MASK[word]
}

/// Calm-zone classification keeps the original combat list; F6's targeting bits only widen the stripping.
const CALM_ZONE_MASK: [u32; 3] = [
    (1 << 0x05) | (1 << 0x07) | (1 << 0x09) | (1 << 0x0f) | (1 << 0x10) | (1 << 0x11) | (1 << 0x12)
        | (1 << 0x13) | (1 << 0x16) | (1 << 0x17) | (1 << 0x18) | (1 << 0x1b),
    (1 << (0x2f - 32)) | (1 << (0x38 - 32)) | (1 << (0x39 - 32)) | (1 << (0x3a - 32))
        | (1 << (0x3b - 32)) | (1 << (0x3e - 32)),
    (1 << (0x49 - 64)) | (1 << (0x51 - 64)),
];

#[inline]
fn is_calm_zone_mask(m: [u32; 3]) -> bool {
    (0..3).any(|i| m[i] & CALM_ZONE_MASK[i] != 0)
}

/// Bits that mark a calm zone at a place: 0x09 no violence, 0x11 no car theft, 0x05 no weapons.
const CALM_ZONE_BITS: [u32; 3] = [0x09, 0x11, 0x05];

/// Is the zone the player (`entity_id`) stands in at `pos` a calm zone? Asks the game's own test.
fn calm_zone_for(pos: usize, entity_id: u32) -> bool {
    if !LIFT_CALM_ZONES.load(Ordering::Relaxed) {
        return false;
    }
    let orig: extern "C" fn(usize, u32, u32) -> u8 =
        unsafe { std::mem::transmute(ORIG_VOLUMELOCK_BIT.load(Ordering::Acquire)) };
    CALM_ZONE_BITS.iter().any(|&b| orig(pos, entity_id, b) != 0)
}

/// Same for a bare place (the spatial test, no entity).
fn calm_zone_at(pos: usize) -> bool {
    if !LIFT_CALM_ZONES.load(Ordering::Relaxed) {
        return false;
    }
    let orig: extern "C" fn(usize, u32) -> u8 =
        unsafe { std::mem::transmute(ORIG_VOLUMELOCK_SPATIAL.load(Ordering::Acquire)) };
    CALM_ZONE_BITS.iter().any(|&b| orig(pos, b) != 0)
}

#[inline]
fn is_combat_volumelock_bit(bit: u32) -> bool {
    let word = (bit >> 5) as usize;
    word < COMBAT_VOLUMELOCK_MASK.len() && (lock_mask(word) & (1u32 << (bit & 31))) != 0
}

#[inline]
fn is_vehicle_theft_volumelock_bit(bit: u32) -> bool {
    let word = (bit >> 5) as usize;
    word < VEHICLE_THEFT_VOLUMELOCK_MASK.len()
        && (VEHICLE_THEFT_VOLUMELOCK_MASK[word] & (1u32 << (bit & 31))) != 0
}

#[inline]
fn is_club_stage_volumelock_bit(bit: u32) -> bool {
    let word = (bit >> 5) as usize;
    word < CLUB_STAGE_VOLUMELOCK_MASK.len()
        && (CLUB_STAGE_VOLUMELOCK_MASK[word] & (1u32 << (bit & 31))) != 0
}

extern "C" fn hook_volumelock_check_mask(
    pos: usize,
    entity_id: u32,
    mask_ptr: *const [u32; 3],
    item: usize,
) -> u8 {
    let combat_on = FREE_COMBAT_ON.load(Ordering::Relaxed);
    let steal_on = STEAL_ANY_CAR_ON.load(Ordering::Relaxed);
    let stage_on = bbc_mods::club_stage_unlock_active();
    // Live switches (Mod Settings): off = the game's own function, untouched.
    if !combat_on && !steal_on && !stage_on {
        let o: extern "C" fn(usize, u32, *const [u32; 3], usize) -> u8 = unsafe { std::mem::transmute(ORIG_VOLUMELOCK_MASK.load(Ordering::Acquire)) };
        return o(pos, entity_id, mask_ptr, item);
    }
    let orig: extern "C" fn(usize, u32, *const [u32; 3], usize) -> u8 =
        unsafe { std::mem::transmute(ORIG_VOLUMELOCK_MASK.load(Ordering::Acquire)) };
    let res = orig(pos, entity_id, mask_ptr, item);
    if res == 0 || mask_ptr.is_null() {
        return res;
    }
    let base = BASE.load(Ordering::Acquire);
    if !unsafe { is_local_player_id(base, entity_id) } {
        return res;
    }
    if combat_on && calm_zone_for(pos, entity_id) {
        log_once(21, 0xca1a, format_args!("lifted a calm zone's item/weapon locks for player"));
        return 0;
    }
    let mask = unsafe { *mask_ptr };
    let mut strip = if combat_on {
        [lock_mask(0), lock_mask(1), lock_mask(2)]
    } else if steal_on {
        VEHICLE_THEFT_VOLUMELOCK_MASK
    } else {
        [0, 0, 0]
    };
    if stage_on {
        strip[0] |= CLUB_STAGE_VOLUMELOCK_MASK[0];
        strip[1] |= CLUB_STAGE_VOLUMELOCK_MASK[1];
        strip[2] |= CLUB_STAGE_VOLUMELOCK_MASK[2];
    }
    let filtered = [
        mask[0] & !strip[0],
        mask[1] & !strip[1],
        mask[2] & !strip[2],
    ];
    if filtered != mask {
        let key = mask[0] ^ mask[1].rotate_left(7) ^ mask[2].rotate_left(13);
        log_once(
            21,
            key,
            format_args!(
                "bypassed VolumeLock item/weapon/vehicle/stage mask [{:#x}, {:#x}, {:#x}] for player",
                mask[0], mask[1], mask[2]
            ),
        );
        if filtered == [0, 0, 0] {
            return 0;
        }
        return orig(pos, entity_id, &filtered, item);
    }
    let key = mask[0] ^ mask[1].rotate_left(7) ^ mask[2].rotate_left(13);
    log_once(
        22,
        key,
        format_args!(
            "preserved non-combat VolumeLock mask [{:#x}, {:#x}, {:#x}] for player",
            mask[0], mask[1], mask[2]
        ),
    );
    res
}

extern "C" fn hook_volumelock_check_bit(pos: usize, entity_id: u32, bit: u32) -> u8 {
    let combat_on = FREE_COMBAT_ON.load(Ordering::Relaxed);
    let steal_on = STEAL_ANY_CAR_ON.load(Ordering::Relaxed);
    let stage_on = bbc_mods::club_stage_unlock_active();
    // Live switches (Mod Settings): off = the game's own function, untouched.
    if !combat_on && !steal_on && !stage_on {
        let o: extern "C" fn(usize, u32, u32) -> u8 = unsafe { std::mem::transmute(ORIG_VOLUMELOCK_BIT.load(Ordering::Acquire)) };
        return o(pos, entity_id, bit);
    }
    let orig: extern "C" fn(usize, u32, u32) -> u8 =
        unsafe { std::mem::transmute(ORIG_VOLUMELOCK_BIT.load(Ordering::Acquire)) };
    let res = orig(pos, entity_id, bit);
    if res == 0 {
        return 0;
    }
    let base = BASE.load(Ordering::Acquire);
    if !unsafe { is_local_player_id(base, entity_id) } {
        return res;
    }
    if (combat_on && is_combat_volumelock_bit(bit))
        || (steal_on && is_vehicle_theft_volumelock_bit(bit))
        || (stage_on && is_club_stage_volumelock_bit(bit))
    {
        log_once(
            23,
            bit,
            format_args!("bypassed VolumeLock bit {bit:#x} for player"),
        );
        return 0;
    }
    if combat_on && calm_zone_for(pos, entity_id) {
        log_once(24, bit, format_args!("lifted calm-zone VolumeLock bit {bit:#x} for player"));
        return 0;
    }
    log_once(
        24,
        bit | 0x1000,
        format_args!("preserved VolumeLock bit {bit:#x} for player (not a calm zone)"),
    );
    res
}

extern "C" fn hook_can_equip_weapon(ped: usize, item: usize, params: usize) -> u8 {
    // Live switch (Mod Settings): off = the game's own function, untouched.
    if !FREE_COMBAT_ON.load(Ordering::Relaxed) {
        let o: extern "C" fn(usize, usize, usize) -> u8 = unsafe { std::mem::transmute(ORIG_CAN_EQUIP_WEAPON.load(Ordering::Acquire)) };
        return o(ped, item, params);
    }
    let base = BASE.load(Ordering::Acquire);
    let mut is_player = false;
    if ped != 0 {
        let ped_id: u32 = unsafe { rd(ped + ENTITY_ID_OFF) };
        if unsafe { is_local_player_id(base, ped_id) } {
            is_player = true;
            let get_flags: extern "C" fn(u32) -> usize =
                unsafe { std::mem::transmute(base + GET_PED_FLAGS_COMP_RVA) };
            let flags = get_flags(ped_id);
            if flags != 0 {
                unsafe {
                    let f58: u8 = rd(flags + 0x58);
                    let fe4: u8 = rd(flags + 0xe4);
                    if (f58 & 0x10) != 0 {
                        wr(flags + 0x58, f58 & !0x10);
                        log_once(
                            25,
                            0x58,
                            format_args!("cleared CPedFlags +0x58 bit 4 (weapon-equip ban) for player"),
                        );
                    }
                    if (fe4 & 0x10) != 0 {
                        wr(flags + 0xe4, fe4 & !0x10);
                        log_once(
                            25,
                            0xe4,
                            format_args!("cleared CPedFlags +0xe4 bit 4 (weapon-equip reset ban) for player"),
                        );
                    }
                }
            }
        }
    }

    let orig: extern "C" fn(usize, usize, usize) -> u8 =
        unsafe { std::mem::transmute(ORIG_CAN_EQUIP_WEAPON.load(Ordering::Acquire)) };
    let res = orig(ped, item, params);
    if res == 0 && is_player && item != 0 {
        let item_def: usize = unsafe { rd(item + 0x28) };
        if item_def != 0 {
            let item_hash: u32 = unsafe { rd(item_def + 0x20) };
            log_once(
                26,
                item_hash,
                format_args!("CanEquipWeapon still returned false for local player item {item_hash:#010x}"),
            );
        }
    }
    res
}

#[repr(C, align(16))]
struct Aligned16<T>(T);

/// Returns `true` if world XYZ at `pos_ptr` is within 30m of the local player ped.
unsafe fn pos_near_local_player(base: usize, pos_ptr: usize) -> bool {
    if pos_ptr == 0 {
        return false;
    }
    let player = unsafe { local_player_ped(base) };
    if player == 0 {
        return false;
    }
    let packed = Aligned16(unsafe { rd::<[u8; 16]>(player + 0x70) });
    let mut player_xyz = Aligned16([0.0f32; 4]);
    let unpack: extern "C" fn(*const [u8; 16], *mut [f32; 4]) =
        unsafe { std::mem::transmute(base + UNPACK_ENTITY_POS_RVA) };
    unpack(&packed.0, &mut player_xyz.0);

    let qx: f32 = unsafe { rd(pos_ptr) };
    let qy: f32 = unsafe { rd(pos_ptr + 4) };
    let qz: f32 = unsafe { rd(pos_ptr + 8) };
    let dx = qx - player_xyz.0[0];
    let dy = qy - player_xyz.0[1];
    let dz = qz - player_xyz.0[2];
    (dx * dx + dy * dy + dz * dz) <= 900.0 // 30m radius
}

/// Clears per-frame player weapon-use & vehicle-theft bans on `CPedFlags`,
/// `CPlayerInfo` (`DISABLE_PLAYER_FIRING`), and `[CPlayerInfo + 0x10c0]` safe-zone
/// weapon ban (`0x145069e80`) so all inlined & direct callers allow combat/stealing.
unsafe fn clear_player_combat_restrictions(base: usize) {
    let player = unsafe { local_player_ped(base) };
    if player == 0 {
        return;
    }
    let ped_id: u32 = unsafe { rd(player + ENTITY_ID_OFF) };
    let get_flags: extern "C" fn(u32) -> usize =
        unsafe { std::mem::transmute(base + GET_PED_FLAGS_COMP_RVA) };
    let flags = get_flags(ped_id);
    if flags != 0 {
        unsafe {
            let pairs: [(usize, u8, u32, &str); 10] = [
                (0x13, 0x02, 0x13, "CPedFlags +0x13 bit 1 (no weapon use)"),
                (0x9f, 0x02, 0x9f, "CPedFlags +0x9f bit 1 (no weapon use reset)"),
                (0x58, 0x10, 0x58, "CPedFlags +0x58 bit 4 (weapon-equip ban)"),
                (0xe4, 0x10, 0xe4, "CPedFlags +0xe4 bit 4 (weapon-equip reset ban)"),
                (0x61, 0x04, 0x61, "CPedFlags +0x61 bit 2 (DisableWeaponUse)"),
                (0xed, 0x04, 0xed, "CPedFlags +0xed bit 2 (DisableWeaponUse reset)"),
                (0x6f, 0x80, 0x6f, "CPedFlags +0x6f bit 7 (cannot steal vehicles)"),
                (0xfb, 0x80, 0xfb, "CPedFlags +0xfb bit 7 (cannot steal vehicles reset)"),
                (0x8d, 0x10, 0x8d, "CPedFlags +0x8d bit 4 (cannot break into locked vehicles)"),
                (0x119, 0x10, 0x119, "CPedFlags +0x119 bit 4 (cannot break into locked vehicles reset)"),
            ];
            for (off, bit, key, label) in pairs {
                let v: u8 = rd(flags + off);
                if (v & bit) != 0 {
                    wr(flags + off, v & !bit);
                    log_once(32, key, format_args!("cleared {label} for player"));
                }
            }
        }
    }
    let get_pi: extern "C" fn(u32) -> usize =
        unsafe { std::mem::transmute(base + GET_PLAYER_INFO_RVA) };
    let pi = get_pi(ped_id);
    if pi != 0 {
        unsafe {
            let f: u8 = rd(pi + 0x100a);
            if (f & 0x40) != 0 {
                wr(pi + 0x100a, f & !0x40);
                log_once(
                    32,
                    0x100a,
                    format_args!("cleared CPlayerInfo +0x100a bit 6 (DISABLE_PLAYER_FIRING)"),
                );
            }
        }
    }
    if pi != 0 {
        // [CPlayerInfo+0x10a8]+0xcb3: bit 0x20 (from area-lock bit 0x2f, 0x140d52115) and bit 0x80
        // both read as "defensive" by 0x14089f610 / 0x1440fb720 / 0x14089ea20.
        let tgt: usize = unsafe { rd(pi + 0x10a8) };
        if tgt != 0 {
            let f: u8 = unsafe { rd(tgt + 0xcb3) };
            if f & 0xa0 != 0 {
                unsafe { wr(tgt + 0xcb3, f & !0xa0) };
                log_once(32, 0xcb3, format_args!("cleared defensive bits {:#x} in the player's targeting state", f & 0xa0));
            }
        }
    }
    let get_sz: extern "C" fn(u32) -> usize =
        unsafe { std::mem::transmute(base + GET_SAFEZONE_STATE_RVA) };
    let sz = get_sz(ped_id);
    if sz != 0 && unsafe { rd::<u8>(sz + 0xd7) } == 0 {
        let sub: usize = unsafe { rd(sz + 0xb0) };
        if sub != 0 && unsafe { rd::<u8>(sub + 0x7e) } != 0 {
            unsafe { wr::<u8>(sub + 0x7e, 0) };
            log_once(
                32,
                0x10c0,
                format_args!("cleared safe-zone weapon ban ([CPlayerInfo+0x10c0] sub+0x7e)"),
            );
        }
    }
}

/// Clears only the vehicle-theft `CPedFlags` bits (`+0x6f`/`+0xfb` bit 7 and `+0x8d`/`+0x119` bit 4)
/// for the local player.
unsafe fn clear_player_vehicle_theft_flags(base: usize) {
    let player = unsafe { local_player_ped(base) };
    if player == 0 {
        return;
    }
    let ped_id: u32 = unsafe { rd(player + ENTITY_ID_OFF) };
    let get_flags: extern "C" fn(u32) -> usize =
        unsafe { std::mem::transmute(base + GET_PED_FLAGS_COMP_RVA) };
    let flags = get_flags(ped_id);
    if flags != 0 {
        unsafe {
            for (off, bit, key, label) in [
                (0x6fusize, 0x80u8, 0x6fu32, "CPedFlags +0x6f bit 7 (cannot steal vehicles)"),
                (0xfbusize, 0x80u8, 0xfbu32, "CPedFlags +0xfb bit 7 (cannot steal vehicles reset)"),
                (0x8dusize, 0x10u8, 0x8du32, "CPedFlags +0x8d bit 4 (cannot break into locked vehicles)"),
                (0x119usize, 0x10u8, 0x119u32, "CPedFlags +0x119 bit 4 (cannot break into locked vehicles reset)"),
            ] {
                let v: u8 = rd(flags + off);
                if (v & bit) != 0 {
                    wr(flags + off, v & !bit);
                    log_once(32, key, format_args!("cleared {label} for player"));
                }
            }
        }
    }
}

/// Hooks `0x1440f3260` (the single callback inside `CPlayerVolumeLockState::Update`
/// at `0x1440f2e00` that populates `[CPlayerInfo + 0x1080] + 0x18..+0x24`).
/// Stripping combat/weapon/vehicle-theft bits here cleanly covers ALL 111+ inlined
/// direct readers across the binary AND stops enter/exit events from firing.
extern "C" fn hook_volumelock_accumulate(ctx: usize, volume: usize) -> u8 {
    let combat_on = FREE_COMBAT_ON.load(Ordering::Relaxed);
    let steal_on = STEAL_ANY_CAR_ON.load(Ordering::Relaxed);
    let stage_on = bbc_mods::club_stage_unlock_active();
    if RESET_KARMA_POSITIVE_ON.load(Ordering::Relaxed) && !KARMA_RESET_APPLIED.load(Ordering::Acquire) {
        let _ = reset_relationship_and_reputation_to_max();
    }
    // Live switches (Mod Settings): off = the game's own function, untouched.
    if !combat_on && !steal_on && !stage_on {
        let o: extern "C" fn(usize, usize) -> u8 = unsafe { std::mem::transmute(ORIG_VOLUMELOCK_ACCUM.load(Ordering::Acquire)) };
        return o(ctx, volume);
    }
    let orig: extern "C" fn(usize, usize) -> u8 =
        unsafe { std::mem::transmute(ORIG_VOLUMELOCK_ACCUM.load(Ordering::Acquire)) };
    let ret = orig(ctx, volume);
    let base = BASE.load(Ordering::Acquire);
    if combat_on {
        unsafe { clear_player_combat_restrictions(base) };
    } else if steal_on {
        unsafe { clear_player_vehicle_theft_flags(base) };
    }
    if ctx == 0 {
        return ret;
    }
    unsafe {
        let mask_ptr: usize = rd(ctx + 0x10);
        if mask_ptr != 0 {
            let raw = [
                rd::<u32>(mask_ptr),
                rd::<u32>(mask_ptr + 4),
                rd::<u32>(mask_ptr + 8),
            ];
            if raw != [0, 0, 0] {
                let mut cleaned = if combat_on && LIFT_CALM_ZONES.load(Ordering::Relaxed) && is_calm_zone_mask(raw) {
                    [0, 0, 0]
                } else if combat_on {
                    [raw[0] & !lock_mask(0), raw[1] & !lock_mask(1), raw[2] & !lock_mask(2)]
                } else if steal_on {
                    [
                        raw[0] & !VEHICLE_THEFT_VOLUMELOCK_MASK[0],
                        raw[1] & !VEHICLE_THEFT_VOLUMELOCK_MASK[1],
                        raw[2] & !VEHICLE_THEFT_VOLUMELOCK_MASK[2],
                    ]
                } else {
                    raw
                };
                if stage_on {
                    cleaned[0] &= !CLUB_STAGE_VOLUMELOCK_MASK[0];
                    cleaned[1] &= !CLUB_STAGE_VOLUMELOCK_MASK[1];
                    cleaned[2] &= !CLUB_STAGE_VOLUMELOCK_MASK[2];
                }
                let key = raw[0] ^ raw[1].rotate_left(7) ^ raw[2].rotate_left(13);
                if cleaned != raw {
                    wr(mask_ptr, cleaned[0]);
                    wr(mask_ptr + 4, cleaned[1]);
                    wr(mask_ptr + 8, cleaned[2]);
                    log_once(
                        27,
                        key,
                        format_args!(
                            "stripped player VolumeLock mask [{:#010x}, {:#010x}, {:#010x}] -> [{:#010x}, {:#010x}, {:#010x}]",
                            raw[0], raw[1], raw[2], cleaned[0], cleaned[1], cleaned[2]
                        ),
                    );
                } else {
                    log_once(
                        28,
                        key,
                        format_args!(
                            "active non-combat player VolumeLock mask [{:#010x}, {:#010x}, {:#010x}]",
                            raw[0], raw[1], raw[2]
                        ),
                    );
                }
            }
        }
    }
    ret
}

extern "C" fn hook_volumelock_spatial(pos: usize, bit: u32) -> u8 {
    let combat_on = FREE_COMBAT_ON.load(Ordering::Relaxed);
    let steal_on = STEAL_ANY_CAR_ON.load(Ordering::Relaxed);
    let stage_on = bbc_mods::club_stage_unlock_active();
    // Live switches (Mod Settings): off = the game's own function, untouched.
    if !combat_on && !steal_on && !stage_on {
        let o: extern "C" fn(usize, u32) -> u8 = unsafe { std::mem::transmute(ORIG_VOLUMELOCK_SPATIAL.load(Ordering::Acquire)) };
        return o(pos, bit);
    }
    let orig: extern "C" fn(usize, u32) -> u8 =
        unsafe { std::mem::transmute(ORIG_VOLUMELOCK_SPATIAL.load(Ordering::Acquire)) };
    let res = orig(pos, bit);
    if res == 0 {
        return 0;
    }
    let base = BASE.load(Ordering::Acquire);
    if unsafe { pos_near_local_player(base, pos) } {
        if (combat_on && is_combat_volumelock_bit(bit))
            || (steal_on && is_vehicle_theft_volumelock_bit(bit))
            || (stage_on && is_club_stage_volumelock_bit(bit))
        {
            log_once(29, bit, format_args!("bypassed spatial VolumeLock bit {bit:#x} near player"));
            return 0;
        }
        if combat_on && calm_zone_at(pos) {
            log_once(29, bit | 0x1000, format_args!("lifted calm-zone spatial VolumeLock bit {bit:#x} near player"));
            return 0;
        }
    }
    res
}

extern "C" fn hook_can_steal_vehicle(ped: usize, veh: usize) -> u8 {
    // Live switches (Mod Settings): off = the game's own function, untouched.
    if !steal_any_car_active() {
        let o: extern "C" fn(usize, usize) -> u8 = unsafe { std::mem::transmute(ORIG_CAN_STEAL_VEH.load(Ordering::Acquire)) };
        return o(ped, veh);
    }
    let base = BASE.load(Ordering::Acquire);
    let mut is_player = false;
    if ped != 0 && veh != 0 && unsafe { rd::<u8>(veh + ENTITY_TYPE_OFF) } == ENTITY_TYPE_VEHICLE {
        let ped_id: u32 = unsafe { rd(ped + ENTITY_ID_OFF) };
        if unsafe { is_local_player_id(base, ped_id) } {
            is_player = true;
            unsafe { make_hard_locked_vehicle_stealable(base, veh) };
            unsafe { clear_player_vehicle_theft_flags(base) };
        }
    }

    let orig: extern "C" fn(usize, usize) -> u8 =
        unsafe { std::mem::transmute(ORIG_CAN_STEAL_VEH.load(Ordering::Acquire)) };
    let res = orig(ped, veh);
    if res == 0 && is_player && veh != 0 {
        let veh_id: u32 = unsafe { rd(veh + ENTITY_ID_OFF) };
        let get_vc: extern "C" fn(u32) -> usize =
            unsafe { std::mem::transmute(base + GET_VEHICLE_COMP_RVA) };
        let vc = get_vc(veh_id);
        let (lock_state, vc14_b22) = if vc != 0 {
            let ls: u32 = unsafe { rd(vc + 0xf4c) };
            let f14: u32 = unsafe { rd(vc + 0x14) };
            (ls, (f14 & (1 << 0x16)) != 0)
        } else {
            (0xffff_ffff, false)
        };
        let model_info: usize = unsafe { rd(veh + 0x20) };
        let m419_b6 = model_info != 0 && (unsafe { rd::<u8>(model_info + 0x419) } & 0x40) != 0;
        let has_flag: extern "C" fn(usize, u32) -> u8 =
            unsafe { std::mem::transmute(base + ENTITY_HAS_FLAG_BIT_RVA) };
        let ent_f16 = has_flag(veh, 0x16) != 0;
        let get_pi: extern "C" fn(u32) -> usize =
            unsafe { std::mem::transmute(base + GET_PLAYER_INFO_RVA) };
        let pi = get_pi(unsafe { rd::<u32>(ped + ENTITY_ID_OFF) });
        let vl11 = if pi != 0 {
            let vl: usize = unsafe { rd(pi + 0x1080) };
            vl != 0 && (unsafe { rd::<u8>(vl + 0x1a) } & 0x02) != 0
        } else {
            false
        };
        log_once(
            31,
            lock_state,
            format_args!(
                "CanPedStealVehicle still returned false for player (veh_id={veh_id:#x}, lock_state={lock_state}, vc14_b22={vc14_b22}, m419_b6={m419_b6}, ent_f16={ent_f16}, vl11={vl11})"
            ),
        );
    }
    res
}

/// Cached entry-byte verification for the vehicle immobilizer clear helpers (0=unchecked, 1=ok, 2=bad).
static IMMOBILIZER_HELPERS_STATE: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);

#[inline]
unsafe fn immobilizer_helpers_verified(base: usize) -> bool {
    match IMMOBILIZER_HELPERS_STATE.load(Ordering::Acquire) {
        1 => return true,
        2 => return false,
        _ => {}
    }
    let ok = base != 0
        && unsafe {
            std::slice::from_raw_parts((base + GET_VEH_THEFT_COMP_RVA) as *const u8, GET_VEH_THEFT_COMP_ENTRY.len())
                == GET_VEH_THEFT_COMP_ENTRY
                && std::slice::from_raw_parts(
                    (base + GET_VEH_SECURITY_COMP_RVA) as *const u8,
                    GET_VEH_SECURITY_COMP_ENTRY.len(),
                ) == GET_VEH_SECURITY_COMP_ENTRY
                && std::slice::from_raw_parts(
                    (base + CLEAR_VEH_IMMOBILIZER_BIT_RVA) as *const u8,
                    CLEAR_VEH_IMMOBILIZER_BIT_ENTRY.len(),
                ) == CLEAR_VEH_IMMOBILIZER_BIT_ENTRY
        };
    IMMOBILIZER_HELPERS_STATE.store(if ok { 1 } else { 2 }, Ordering::Release);
    if !ok {
        tracing::warn!("mod: freeroam: vehicle immobilizer helper bytes mismatched; leaving key-cloner flag untouched");
    }
    ok
}

/// Clears the engine's missing-key / immobilizer state on a vehicle while keeping its lock state
/// (`5`/`7`/`20`) intact so vanilla break-in still happens AND the engine can start without a Key Cloner.
/// Mirrors `0x1419b7c86..0x1419b7c9b` in the game executable (null-safe).
unsafe fn clear_vehicle_immobilizer(base: usize, veh: usize) {
    let veh_aligned = veh & !0xf;
    if veh_aligned == 0 || unsafe { rd::<u8>(veh_aligned + ENTITY_TYPE_OFF) } != ENTITY_TYPE_VEHICLE {
        return;
    }
    if !unsafe { immobilizer_helpers_verified(base) } {
        return;
    }
    let veh_id: u32 = unsafe { rd(veh_aligned + ENTITY_ID_OFF) };
    let mut cleared_key = false;
    let mut cleared_bit = false;
    let get_theft: extern "C" fn(u32) -> usize =
        unsafe { std::mem::transmute(base + GET_VEH_THEFT_COMP_RVA) };
    let theft = get_theft(veh_id);
    if theft != 0 && unsafe { rd::<u8>(theft + VEH_THEFT_NEEDS_KEY_OFF) } != 0 {
        unsafe { wr::<u8>(theft + VEH_THEFT_NEEDS_KEY_OFF, 0) };
        cleared_key = true;
    }
    let get_sec: extern "C" fn(u32) -> usize =
        unsafe { std::mem::transmute(base + GET_VEH_SECURITY_COMP_RVA) };
    let sec = get_sec(veh_id);
    if sec != 0 && (unsafe { rd::<u32>(sec + 0x10) } & VEH_IMMOBILIZER_BIT) != 0 {
        let clear_bit: extern "C" fn(u32) =
            unsafe { std::mem::transmute(base + CLEAR_VEH_IMMOBILIZER_BIT_RVA) };
        clear_bit(veh_id);
        cleared_bit = true;
    }
    if cleared_key || cleared_bit {
        log_once(
            41,
            veh_id & 0x1ffff,
            format_args!(
                "cleared vehicle immobilizer/key-clone flag (veh_id={veh_id:#x}, key_byte={cleared_key}, bit13={cleared_bit})"
            ),
        );
    }
}

/// Converts hard-locked vehicles (`CARLOCK_LOCKED = 2`, `CARLOCK_LOCKOUT_PLAYER_ONLY = 3`,
/// `CARLOCK_CANNOT_ENTER = 10`, or per-door `11` with doors in `{2, 3, 10}`) into vanilla
/// `CARLOCK_CAN_BE_BROKEN_INTO = 7` so the player can break in using normal vanilla mechanics,
/// AND clears the anti-theft immobilizer / key-cloner flag (`+0xb9` and bit 13 `0x2000`) so
/// broken-into vehicles (including `5`, `7`, and `20`) can actually be started without a Key Cloner.
unsafe fn make_hard_locked_vehicle_stealable(base: usize, veh: usize) {
    let veh_aligned = veh & !0xf;
    if veh_aligned == 0 || unsafe { rd::<u8>(veh_aligned + ENTITY_TYPE_OFF) } != ENTITY_TYPE_VEHICLE {
        return;
    }
    let veh_id: u32 = unsafe { rd(veh_aligned + ENTITY_ID_OFF) };
    let get_vc: extern "C" fn(u32) -> usize =
        unsafe { std::mem::transmute(base + GET_VEHICLE_COMP_RVA) };
    let vc = get_vc(veh_id);
    if vc != 0 {
        let cur: u32 = unsafe { rd(vc + 0xf4c) };
        if is_hard_locked_state(cur) {
            let set_lock: extern "C" fn(usize, u32, u8, u8) =
                unsafe { std::mem::transmute(ORIG_SET_VEH_LOCK_STATE.load(Ordering::Acquire)) };
            // Calling the original setter with `7` updates `[vc+0xf4c]` for vanilla break-in;
            // `clear_vehicle_immobilizer` below immediately clears the armed `0x2000` / `+0xb9` flags.
            set_lock(vc, CARLOCK_CAN_BE_BROKEN_INTO, 1, 0);
            log_once(
                38,
                (cur << 20) ^ (veh_id & 0x1ffff),
                format_args!("converted hard-locked vehicle to vanilla stealable (veh_id={veh_id:#x}, lock_state {cur} -> 7)"),
            );
        } else if cur == CARLOCK_PER_DOOR {
            let get_doors: extern "C" fn(u32) -> usize =
                unsafe { std::mem::transmute(base + GET_VEHICLE_DOORS_COMP_RVA) };
            let doors = get_doors(veh_id);
            if doors != 0 {
                let count: i32 = unsafe { rd(doors + 0x24) };
                let arr: usize = unsafe { rd(doors + 0x30) };
                if arr != 0 && count > 0 {
                    for i in 0..count.min(32) as usize {
                        let door = arr + i * 0xc0;
                        let dlock: u32 = unsafe { rd(door + 0x40) };
                        if is_hard_locked_state(dlock) {
                            unsafe { wr::<u32>(door + 0x40, CARLOCK_CAN_BE_BROKEN_INTO) };
                            log_once(
                                38,
                                (dlock << 20) ^ (veh_id & 0x1ffff) ^ 0x1000_0000,
                                format_args!("converted hard-locked door to vanilla stealable (veh_id={veh_id:#x}, door_lock {dlock} -> 7)"),
                            );
                        }
                    }
                }
            }
        }
    }
    unsafe { clear_vehicle_immobilizer(base, veh_aligned) };
}

extern "C" fn hook_get_weapon_block_inner(ped: usize, flags_ptr: usize) -> u32 {
    // Live switch (Mod Settings): off = the game's own function, untouched.
    if !FREE_COMBAT_ON.load(Ordering::Relaxed) {
        let o: extern "C" fn(usize, usize) -> u32 = unsafe { std::mem::transmute(ORIG_WEAPON_BLOCK_INNER.load(Ordering::Acquire)) };
        return o(ped, flags_ptr);
    }
    let orig: extern "C" fn(usize, usize) -> u32 =
        unsafe { std::mem::transmute(ORIG_WEAPON_BLOCK_INNER.load(Ordering::Acquire)) };
    let mut reason = orig(ped, flags_ptr);
    if reason == 0 || ped == 0 {
        return reason;
    }
    let base = BASE.load(Ordering::Acquire);
    let ped_id: u32 = unsafe { rd(ped + ENTITY_ID_OFF) };
    if !unsafe { is_local_player_id(base, ped_id) } {
        return reason;
    }
    // 0xa (0x140431bc0's transient equip/draw queue hold) returns before the physical checks
    // (swimming, climbing, ragdoll 0xb..0x10, etc.). Ask again with flags bit 0 (`test bpl,1`
    // at 0x14379e915) on a local copy so those mid-function physical checks still run; note that
    // bit 0 also shortcuts the tail (0x14379eb01..0x14379eb30 returns 0 or 0xc and skips the 0x2e
    // list check).
    if reason == 0x0a && flags_ptr != 0 {
        let mut flags: u32 = unsafe { rd::<u32>(flags_ptr) } | 1;
        reason = orig(ped, &mut flags as *mut u32 as usize);
        log_once(
            33,
            0x0a,
            format_args!("skipped GetWeaponBlockReasonInner hold 0xa for player (next answer {reason:#x})"),
        );
        if reason == 0 {
            return 0;
        }
    }
    match reason {
        0x04 // CPedFlags +0x13/+0x9f bit 1 (no weapon use)
        | 0x09 // global gameplay tag 0x2c790e9c (0x14012ac20), checked for the local player only
        | 0x0a // 0x140431bc0 per-ped weapon hold
        | 0x14 // Interior / venue weapon ban (venue tag 0x7ec1e531, 0x144ead890)
        | 0x15 // zone config +0xb1 bit 0 for a zone the ped stands in (0x141ff0920)
        | 0x26 // Safe-zone / neighborhood weapon ban (0x145069e80)
        | 0x2e // pending per-ped list (+0x88 != +0x90 on 0x1450e1520's component), task 0x89 not running
        | 0x27 // CPedFlags +0x61/+0xed bit 2 (DisableWeaponUse)
        | 0x28 // CPlayerInfo +0x100a bit 6 (DISABLE_PLAYER_FIRING)
        => {
            log_once(
                33,
                reason,
                format_args!("bypassed GetWeaponBlockReasonInner reason {reason:#x} for player"),
            );
            0
        }
        _ => {
            log_once(
                34,
                reason,
                format_args!("preserved GetWeaponBlockReasonInner reason {reason:#x} for player"),
            );
            reason
        }
    }
}

extern "C" fn hook_zone_combat_block(player: usize, target: usize) -> u32 {
    // Live switch (Mod Settings): off = the game's own function, untouched.
    if !FREE_COMBAT_ON.load(Ordering::Relaxed) {
        let o: extern "C" fn(usize, usize) -> u32 = unsafe { std::mem::transmute(ORIG_ZONE_COMBAT_BLOCK.load(Ordering::Acquire)) };
        return o(player, target);
    }
    let orig: extern "C" fn(usize, usize) -> u32 =
        unsafe { std::mem::transmute(ORIG_ZONE_COMBAT_BLOCK.load(Ordering::Acquire)) };
    let reason = orig(player, target);
    if reason == 0 || player == 0 {
        return reason;
    }
    let base = BASE.load(Ordering::Acquire);
    let player_id: u32 = unsafe { rd(player + ENTITY_ID_OFF) };
    if !unsafe { is_local_player_id(base, player_id) } {
        return reason;
    }
    if target != 0
        && unsafe { rd::<u8>(target + ENTITY_TYPE_OFF) } == ENTITY_TYPE_PED
        && unsafe { is_essential_ped(base, player, target) }
    {
        return reason;
    }
    log_once(
        35,
        reason,
        format_args!("bypassed ZoneCombatBlock reason {reason:#x} (no-violence / zone boundary) for player"),
    );
    0
}

extern "C" fn hook_can_fire_at_target(player: usize, target: usize, flags_ptr: usize) -> u32 {
    // Live switch (Mod Settings): off = the game's own function, untouched.
    if !FREE_COMBAT_ON.load(Ordering::Relaxed) {
        let o: extern "C" fn(usize, usize, usize) -> u32 = unsafe { std::mem::transmute(ORIG_CAN_FIRE_AT_TARGET.load(Ordering::Acquire)) };
        return o(player, target, flags_ptr);
    }
    let orig: extern "C" fn(usize, usize, usize) -> u32 =
        unsafe { std::mem::transmute(ORIG_CAN_FIRE_AT_TARGET.load(Ordering::Acquire)) };
    let reason = orig(player, target, flags_ptr);
    if reason == 0 || player == 0 {
        return reason;
    }
    let base = BASE.load(Ordering::Acquire);
    let player_id: u32 = unsafe { rd(player + ENTITY_ID_OFF) };
    if !unsafe { is_local_player_id(base, player_id) } {
        return reason;
    }
    if target != 0
        && unsafe { rd::<u8>(target + ENTITY_TYPE_OFF) } == ENTITY_TYPE_PED
        && !unsafe { is_essential_ped(base, player, target) }
    {
        match reason {
            0x05 | 0x06 | 0x07 | 0x18 | 0x29 | 0x2a => {
                log_once(
                    36,
                    reason,
                    format_args!("bypassed CanFireWeaponAtTarget reason {reason:#x} on non-essential NPC"),
                );
                return 0;
            }
            _ => {}
        }
    }
    reason
}

extern "C" fn hook_can_attack_target(
    player: usize,
    target: usize,
    a3: u32,
    a4: u8,
    a5: u8,
) -> u32 {
    // Live switch (Mod Settings): off = the game's own function, untouched.
    if !FREE_COMBAT_ON.load(Ordering::Relaxed) {
        let o: extern "C" fn(usize, usize, u32, u8, u8) -> u32 = unsafe { std::mem::transmute(ORIG_CAN_ATTACK_TARGET.load(Ordering::Acquire)) };
        return o(player, target, a3, a4, a5);
    }
    let orig: extern "C" fn(usize, usize, u32, u8, u8) -> u32 =
        unsafe { std::mem::transmute(ORIG_CAN_ATTACK_TARGET.load(Ordering::Acquire)) };
    let reason = orig(player, target, a3, a4, a5);
    if reason == 0 || player == 0 {
        return reason;
    }
    let base = BASE.load(Ordering::Acquire);
    let player_id: u32 = unsafe { rd(player + ENTITY_ID_OFF) };
    if !unsafe { is_local_player_id(base, player_id) } {
        return reason;
    }
    if target != 0
        && unsafe { rd::<u8>(target + ENTITY_TYPE_OFF) } == ENTITY_TYPE_PED
        && !unsafe { is_essential_ped(base, player, target) }
    {
        match reason {
            0x19 | 0x1a | 0x1b | 0x1c => {
                log_once(
                    37,
                    reason,
                    format_args!("bypassed CanAttackTarget reason {reason:#x} on non-essential NPC"),
                );
                return 0;
            }
            _ => {}
        }
    }
    reason
}

extern "C" fn hook_set_vehicle_lock_state(veh_comp: usize, lock_state: u32, flag: u8, skip_door_copy: u8) {
    // Live switches (Mod Settings): off = the game's own function, untouched.
    if !steal_any_car_active() {
        let o: extern "C" fn(usize, u32, u8, u8) = unsafe { std::mem::transmute(ORIG_SET_VEH_LOCK_STATE.load(Ordering::Acquire)) };
        return o(veh_comp, lock_state, flag, skip_door_copy);
    }
    // Preserve vanilla break-in lock states (5, 7, 20) and unlocked states.
    // Convert hard-locked states (2, 3, 10) into vanilla `7` (`CARLOCK_CAN_BE_BROKEN_INTO`),
    // then clear the armed immobilizer / missing-key state (`+0xb9` and bit 13 `0x2000`) so
    // stolen vehicles can be started without requiring a Key Cloner.
    let effective = if is_hard_locked_state(lock_state) {
        log_once(
            40,
            lock_state,
            format_args!("converted SetVehicleDoorLockState({lock_state} -> 7) for vanilla break-in stealing"),
        );
        CARLOCK_CAN_BE_BROKEN_INTO
    } else {
        lock_state
    };
    let orig: extern "C" fn(usize, u32, u8, u8) =
        unsafe { std::mem::transmute(ORIG_SET_VEH_LOCK_STATE.load(Ordering::Acquire)) };
    orig(veh_comp, effective, flag, skip_door_copy);
    if veh_comp != 0 && lock_state_arms_immobilizer(effective) {
        let base = BASE.load(Ordering::Acquire);
        let veh: usize = unsafe { rd(veh_comp + 0x8) };
        unsafe { clear_vehicle_immobilizer(base, veh) };
    }
}

extern "C" fn hook_can_ped_enter_veh(
    veh_comp: usize,
    ped: usize,
    allow_hard_lock: u8,
    allow_break_in: u8,
) -> u8 {
    let orig: extern "C" fn(usize, usize, u8, u8) -> u8 =
        unsafe { std::mem::transmute(ORIG_CAN_PED_ENTER_VEH.load(Ordering::Acquire)) };
    if !steal_any_car_active() {
        return orig(veh_comp, ped, allow_hard_lock, allow_break_in);
    }
    let base = BASE.load(Ordering::Acquire);
    if veh_comp != 0
        && ped != 0
        && unsafe { is_local_player_id(base, rd::<u32>(ped + ENTITY_ID_OFF)) }
    {
        let veh: usize = unsafe { rd(veh_comp + 0x8) };
        unsafe { make_hard_locked_vehicle_stealable(base, veh) };
    }
    orig(veh_comp, ped, allow_hard_lock, allow_break_in)
}

extern "C" fn hook_veh_volumelock_bit(entity: usize, bit: u32, ped: usize) -> u8 {
    let orig: extern "C" fn(usize, u32, usize) -> u8 =
        unsafe { std::mem::transmute(ORIG_VEH_VOLUMELOCK_BIT.load(Ordering::Acquire)) };
    let combat_on = FREE_COMBAT_ON.load(Ordering::Relaxed);
    let steal_on = steal_any_car_active();
    if !combat_on && !steal_on {
        return orig(entity, bit, ped);
    }
    let res = orig(entity, bit, ped);
    if res == 0 || ped == 0 {
        return res;
    }
    let base = BASE.load(Ordering::Acquire);
    if !unsafe { is_local_player_id(base, rd::<u32>(ped + ENTITY_ID_OFF)) } {
        return res;
    }
    let bypass = (steal_on && matches!(bit, 0x12 | 0x13 | 0x14 | 0x15 | 0x53))
        || (combat_on && bit == 0x09);
    if bypass {
        log_once(
            39,
            bit,
            format_args!("bypassed vehicle VolumeLock bit {bit:#x} for player (vanilla stealing enabled)"),
        );
        return 0;
    }
    res
}

extern "C" fn hook_is_door_unlocked_for_ped(veh_comp: usize, ped: usize, lock_state: u32) -> u8 {
    let orig: extern "C" fn(usize, usize, u32) -> u8 =
        unsafe { std::mem::transmute(ORIG_IS_DOOR_UNLOCKED_FOR_PED.load(Ordering::Acquire)) };
    if !steal_any_car_active() {
        return orig(veh_comp, ped, lock_state);
    }
    let base = BASE.load(Ordering::Acquire);
    let mut effective_lock = lock_state;
    if veh_comp != 0
        && ped != 0
        && unsafe { is_local_player_id(base, rd::<u32>(ped + ENTITY_ID_OFF)) }
        && (is_hard_locked_state(lock_state) || lock_state == CARLOCK_PER_DOOR)
    {
        let veh: usize = unsafe { rd(veh_comp + 0x8) };
        unsafe { make_hard_locked_vehicle_stealable(base, veh) };
        if is_hard_locked_state(lock_state) {
            effective_lock = CARLOCK_CAN_BE_BROKEN_INTO;
        }
    }
    orig(veh_comp, ped, effective_lock)
}

extern "C" fn hook_is_ped_locked_out_of_veh(veh: usize, ped: usize) -> u8 {
    let orig: extern "C" fn(usize, usize) -> u8 =
        unsafe { std::mem::transmute(ORIG_IS_PED_LOCKED_OUT_OF_VEH.load(Ordering::Acquire)) };
    if !steal_any_car_active() {
        return orig(veh, ped);
    }
    let base = BASE.load(Ordering::Acquire);
    if ped != 0 && unsafe { is_local_player_id(base, rd::<u32>(ped + ENTITY_ID_OFF)) } {
        if veh != 0 {
            unsafe { make_hard_locked_vehicle_stealable(base, veh) };
        }
        return 0;
    }
    orig(veh, ped)
}

// ============================================================================
// Probe (BBC_MOD_PROBE=1): who turns the crosshair into the blocked one
// ============================================================================
//
// 0x141f69f10 is the reticle's UI renderer flush: `[obj+0x158]` is the type it sends as
// `sfSetReticleType` (0x141f6a112). On its first call the probe puts a hardware write watch
// (DR0, 4 bytes) on that field in every thread of the process; each write then names the
// writing code and the return addresses on its stack. It also logs the area-lock masks the
// game builds at start (0x1492dd334, 0x1499aa0d4, 0x1491ace74) and the player's own.

const RETICLE_FLUSH_RVA: usize = 0x01f6_9f10;
const RETICLE_FLUSH_ENTRY: [u8; 6] = [0x56, 0x57, 0x48, 0x83, 0xec, 0x28];
const RETICLE_TYPE_OFF: usize = 0x158;
const PROBE_MASKS: [(usize, &str); 3] = [
    (0x092d_d334, "0x1492dd334 (0x14077cdc0)"),
    (0x099a_a0d4, "0x1499aa0d4 (0x1409f5140)"),
    (0x091a_ce74, "0x1491ace74 (0x14206d7f0)"),
];

/// `0x141420540`: the HUD binding's bool copy, `fn(src *u8, ?, mode, dst *u8, ..)`; with mode 0 it
/// stores `*src` (0x141420820) into `*dst` (0x141420557). The 16:10 run caught it writing the
/// crosshair's defensive / weapon-ready bytes; its `src` is where the game keeps the original.
const BIND_BOOL_RVA: usize = 0x0142_0540;
const BIND_BOOL_ENTRY: [u8; 7] = [0x56, 0x57, 0x53, 0x48, 0x83, 0xec, 0x30];
static ORIG_BIND_BOOL: AtomicUsize = AtomicUsize::new(0);
static PROBE_SRC: [AtomicUsize; 2] = [const { AtomicUsize::new(0) }; 2];

static ORIG_RETICLE_FLUSH: AtomicUsize = AtomicUsize::new(0);
static PROBE_OBJ: AtomicUsize = AtomicUsize::new(0);
static PROBE_CALLS: AtomicUsize = AtomicUsize::new(0);
static PROBE_LAST_TYPE: AtomicUsize = AtomicUsize::new(usize::MAX);
static PROBE_IMAGE_END: AtomicUsize = AtomicUsize::new(0);
static PROBE_SEEN: [AtomicUsize; 64] = [const { AtomicUsize::new(0) }; 64];

/// Title address as the exe's preferred base would put it (what the static notes use).
fn probe_va(a: usize) -> usize {
    a.wrapping_sub(BASE.load(Ordering::Relaxed)).wrapping_add(0x1_4000_0000)
}

pub fn install_probe(base: usize) {
    if !env_on("BBC_MOD_PROBE") {
        return;
    }
    BASE.store(base, Ordering::Release);
    // SAFETY: the mapped image's own PE header.
    let size: u32 = unsafe {
        let lfanew: u32 = rd(base + 0x3c);
        rd(base + lfanew as usize + 0x18 + 0x38)
    };
    PROBE_IMAGE_END.store(base + size as usize, Ordering::Release);
    let bind_ok = place(
        base,
        "HudBindBool",
        BIND_BOOL_RVA,
        &BIND_BOOL_ENTRY,
        hook_bind_bool as *const () as usize,
        &ORIG_BIND_BOOL,
    );
    tracing::info!("mod: probe: HUD bool copy hook placed: {bind_ok}");
    let ok = place(
        base,
        "ReticleFlush",
        RETICLE_FLUSH_RVA,
        &RETICLE_FLUSH_ENTRY,
        hook_reticle_flush as *const () as usize,
        &ORIG_RETICLE_FLUSH,
    );
    unsafe extern "system" fn on_step(
        info: *mut windows_sys::Win32::System::Diagnostics::Debug::EXCEPTION_POINTERS,
    ) -> i32 {
        use windows_sys::Win32::Foundation::EXCEPTION_SINGLE_STEP;
        use windows_sys::Win32::System::Diagnostics::Debug::{
            EXCEPTION_CONTINUE_EXECUTION, EXCEPTION_CONTINUE_SEARCH,
        };
        // SAFETY: the system passes the exception being dispatched and its context.
        let (rec, ctx) = unsafe { (&*(*info).ExceptionRecord, &mut *(*info).ContextRecord) };
        if rec.ExceptionCode != EXCEPTION_SINGLE_STEP || ctx.Dr6 & 0xf == 0 {
            return EXCEPTION_CONTINUE_SEARCH;
        }
        let dr6 = ctx.Dr6;
        let which = if dr6 & 1 != 0 {
            "type"
        } else if dr6 & 2 != 0 {
            "ready/defensive"
        } else if dr6 & 4 != 0 {
            "SOURCE of defensive"
        } else {
            "SOURCE of weapon-ready"
        };
        ctx.Dr6 = 0;
        let rip = ctx.Rip as usize;
        let obj = PROBE_OBJ.load(Ordering::Relaxed);
        // SAFETY: the watched fields of the live reticle object / the game's source bytes.
        let value: u32 = unsafe {
            if dr6 & 1 != 0 {
                rd(obj + RETICLE_TYPE_OFF)
            } else if dr6 & 2 != 0 {
                // 0x193 = sfSetTargetDefensive, 0x194 = sfIsWeaponReady
                rd::<u8>(obj + 0x193) as u32 | (rd::<u8>(obj + 0x194) as u32) << 8
            } else {
                let src = PROBE_SRC[if dr6 & 4 != 0 { 0 } else { 1 }].load(Ordering::Relaxed);
                rd::<u8>(src) as u32
            }
        };
        let key = rip ^ ((value as usize) << 48) ^ ((dr6 as usize & 0xf) << 40);
        let mut new_key = false;
        for slot in &PROBE_SEEN {
            match slot.compare_exchange(0, key, Ordering::AcqRel, Ordering::Acquire) {
                Ok(_) => {
                    new_key = true;
                    break;
                }
                Err(k) if k == key => break,
                Err(_) => {}
            }
        }
        if !new_key {
            return EXCEPTION_CONTINUE_EXECUTION;
        }
        let base = BASE.load(Ordering::Relaxed);
        let end = PROBE_IMAGE_END.load(Ordering::Relaxed);
        let mut stack = String::new();
        let mut n = 0;
        for i in 0..96usize {
            // SAFETY: the faulting thread's own stack, within its committed top.
            let q: usize = unsafe { rd(ctx.Rsp as usize + i * 8) };
            if q > base && q < end {
                stack.push_str(&format!(" {:#x}", probe_va(q)));
                n += 1;
                if n == 12 {
                    break;
                }
            }
        }
        tracing::info!(
            "mod: probe: reticle {which} written = {value:#x} by {:#x}; title addresses on the stack:{stack}",
            probe_va(rip)
        );
        EXCEPTION_CONTINUE_EXECUTION
    }
    // SAFETY: the handler reads the context and our statics only.
    unsafe {
        windows_sys::Win32::System::Diagnostics::Debug::AddVectoredExceptionHandler(1, Some(on_step));
    }
    tracing::info!("mod: probe: reticle write watch ready (hook placed: {ok})");
}

/// Puts write watches in every thread of this process but the caller: slot 0 = the type field
/// `addr` (DR0, 4 bytes) and the bool bytes (DR1, 8 bytes); slot 2/3 = one source byte `addr`.
fn probe_arm(addr: usize) -> usize {
    probe_arm_slot(0, addr)
}

fn probe_arm_slot(slot: u32, addr: usize) -> usize {
    use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::System::Diagnostics::Debug::{
        CONTEXT, CONTEXT_DEBUG_REGISTERS_AMD64, GetThreadContext, SetThreadContext,
    };
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, TH32CS_SNAPTHREAD, THREADENTRY32, Thread32First, Thread32Next,
    };
    use windows_sys::Win32::System::Threading::{
        GetCurrentProcessId, GetCurrentThreadId, OpenThread, ResumeThread, SuspendThread,
        THREAD_GET_CONTEXT, THREAD_SET_CONTEXT, THREAD_SUSPEND_RESUME,
    };
    let mut ids = Vec::with_capacity(512);
    // SAFETY: plain Win32 calls on this process's own threads.
    unsafe {
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0);
        if snap == INVALID_HANDLE_VALUE {
            return 0;
        }
        let mut te: THREADENTRY32 = std::mem::zeroed();
        te.dwSize = std::mem::size_of::<THREADENTRY32>() as u32;
        let pid = GetCurrentProcessId();
        let me = GetCurrentThreadId();
        if Thread32First(snap, &mut te) != 0 {
            loop {
                if te.th32OwnerProcessID == pid && te.th32ThreadID != me {
                    ids.push(te.th32ThreadID);
                }
                if Thread32Next(snap, &mut te) == 0 {
                    break;
                }
            }
        }
        CloseHandle(snap);
        let mut armed = 0;
        for id in ids {
            let h = OpenThread(THREAD_GET_CONTEXT | THREAD_SET_CONTEXT | THREAD_SUSPEND_RESUME, 0, id);
            if h.is_null() {
                continue;
            }
            // Nothing between suspend and resume allocates or locks.
            if SuspendThread(h) != u32::MAX {
                // GetThreadContext wants the block 16-byte aligned; windows-sys's CONTEXT is
                // only repr(C) (8), which made every call fail in the 16:00 run (0 threads).
                let mut ctx: Aligned16<CONTEXT> = std::mem::zeroed();
                ctx.0.ContextFlags = CONTEXT_DEBUG_REGISTERS_AMD64;
                if GetThreadContext(h, &mut ctx.0) != 0 {
                    if slot == 0 {
                        // DR0 = the type field; DR1 = the 8 bool bytes 0x190..0x197 (0x193
                        // defensive, 0x194 weapon ready), the object being 16-byte aligned.
                        ctx.0.Dr0 = addr as u64;
                        ctx.0.Dr1 = (addr - RETICLE_TYPE_OFF + 0x190) as u64;
                        ctx.0.Dr7 = (ctx.0.Dr7 & !(0xff << 16) & !0xf)
                            | 1 | (1 << 16) | (3 << 18) // DR0: write, 4 bytes
                            | 4 | (1 << 20) | (2 << 22); // DR1: write, 8 bytes
                    } else {
                        // DR2 / DR3: one byte, write.
                        let n = slot as u64;
                        if n == 2 {
                            ctx.0.Dr2 = addr as u64;
                        } else {
                            ctx.0.Dr3 = addr as u64;
                        }
                        ctx.0.Dr7 = (ctx.0.Dr7 & !(0xf << (16 + 4 * n)) & !(3 << (2 * n)))
                            | (1 << (2 * n)) | (1 << (16 + 4 * n));
                    }
                    if SetThreadContext(h, &ctx.0) != 0 {
                        armed += 1;
                    }
                }
                ResumeThread(h);
            }
            CloseHandle(h);
        }
        armed
    }
}

extern "C" fn hook_reticle_flush(obj: usize, movie: usize) {
    let orig: extern "C" fn(usize, usize) =
        unsafe { std::mem::transmute(ORIG_RETICLE_FLUSH.load(Ordering::Acquire)) };
    let calls = PROBE_CALLS.fetch_add(1, Ordering::Relaxed);
    if obj != 0 {
        let first = PROBE_OBJ.compare_exchange(0, obj, Ordering::AcqRel, Ordering::Acquire).is_ok();
        let watched = PROBE_OBJ.load(Ordering::Acquire);
        if obj != watched {
            log_once(51, obj as u32, format_args!("probe: a second reticle object {obj:#x} (watching {watched:#x})"));
        }
        if first || calls == 600 || calls == 6000 {
            let field = watched + RETICLE_TYPE_OFF;
            // Off the game's thread: the arming suspends every other thread in turn.
            std::thread::spawn(move || {
                let n = probe_arm(field);
                tracing::info!("mod: probe: write watch on reticle type {field:#x} set in {n} threads");
            });
            let base = BASE.load(Ordering::Acquire);
            for (rva, name) in PROBE_MASKS {
                let w: [u32; 3] = unsafe { [rd(base + rva), rd(base + rva + 4), rd(base + rva + 8)] };
                tracing::info!(
                    "mod: probe: area-lock mask {name} = [{:#010x}, {:#010x}, {:#010x}]",
                    w[0], w[1], w[2]
                );
            }
        }
        if obj == watched {
            let t: u32 = unsafe { rd(obj + RETICLE_TYPE_OFF) };
            if PROBE_LAST_TYPE.swap(t as usize, Ordering::AcqRel) != t as usize {
                let base = BASE.load(Ordering::Acquire);
                let player = unsafe { local_player_ped(base) };
                let mut lock = [0u32; 3];
                let mut tgt_locks = [0u8; 3];
                if player != 0 {
                    let get_pi: extern "C" fn(u32) -> usize =
                        unsafe { std::mem::transmute(base + GET_PLAYER_INFO_RVA) };
                    let pi = get_pi(unsafe { rd(player + ENTITY_ID_OFF) });
                    if pi != 0 {
                        let vl: usize = unsafe { rd(pi + 0x1080) };
                        if vl != 0 {
                            lock = unsafe { [rd(vl + 0x18), rd(vl + 0x1c), rd(vl + 0x20)] };
                        }
                        // Note: runs after `hook_targeting_update_locks` clears `+0x15f0..+0x15f2`,
                        // so this normally reads `[0, 0, 0]` (or a kept `+0x15f2` on an essential ped);
                        // tag 58 logs the raw pre-clear values.
                        let t10b0: usize = unsafe { rd(pi + 0x10b0) };
                        if t10b0 != 0 {
                            tgt_locks = unsafe {
                                [rd(t10b0 + 0x15f0), rd(t10b0 + 0x15f1), rd(t10b0 + 0x15f2)]
                            };
                        }
                    }
                }
                tracing::info!(
                    "mod: probe: reticle type now {t} (flags {:#x}, weapon ready {}, defensive {}); player area-lock [{:#010x}, {:#010x}, {:#010x}]; targeting locks [{}, {}, {}]",
                    unsafe { rd::<u32>(obj + 0x14c) },
                    unsafe { rd::<u8>(obj + 0x194) },
                    unsafe { rd::<u8>(obj + 0x193) },
                    lock[0], lock[1], lock[2],
                    tgt_locks[0], tgt_locks[1], tgt_locks[2]
                );
            }
        }
    }
    orig(obj, movie);
}

extern "C" fn hook_bind_bool(src: usize, b: usize, mode: usize, dst: usize, e: usize, f: usize) -> u32 {
    let orig: extern "C" fn(usize, usize, usize, usize, usize, usize) -> u32 =
        unsafe { std::mem::transmute(ORIG_BIND_BOOL.load(Ordering::Acquire)) };
    let obj = PROBE_OBJ.load(Ordering::Relaxed);
    if obj != 0 && (dst == obj + 0x193 || dst == obj + 0x194) && src != 0 && mode & 0xff == 0 {
        let i = if dst == obj + 0x193 { 0 } else { 1 };
        if PROBE_SRC[i].compare_exchange(0, src, Ordering::AcqRel, Ordering::Acquire).is_ok() {
            let what = if i == 0 { "defensive" } else { "weapon-ready" };
            let value: u8 = unsafe { rd(src) };
            tracing::info!(
                "mod: probe: crosshair {what} is copied from {src:#x} (value {value}, arg2 {b:#x}); watching it"
            );
            std::thread::spawn(move || {
                let n = probe_arm_slot(2 + i as u32, src);
                tracing::info!("mod: probe: write watch on the {what} source set in {n} threads");
            });
        } else if PROBE_SRC[i].load(Ordering::Relaxed) != src {
            log_once(52, src as u32, format_args!("probe: crosshair byte {dst:#x} also copied from {src:#x}"));
        }
    }
    orig(src, b, mode, dst, e, f)
}

extern "C" fn hook_defensive_test(ped: usize, flags: u32) -> u8 {
    // Live switch (Mod Settings): off = the game's own function, untouched.
    if !FREE_COMBAT_ON.load(Ordering::Relaxed) {
        let o: extern "C" fn(usize, u32) -> u8 = unsafe { std::mem::transmute(ORIG_DEFENSIVE_TEST.load(Ordering::Acquire)) };
        return o(ped, flags);
    }
    let orig: extern "C" fn(usize, u32) -> u8 =
        unsafe { std::mem::transmute(ORIG_DEFENSIVE_TEST.load(Ordering::Acquire)) };
    let res = orig(ped, flags);
    if res == 0 || ped == 0 {
        return res;
    }
    let base = BASE.load(Ordering::Acquire);
    if !unsafe { is_local_player_id(base, rd::<u32>(ped + ENTITY_ID_OFF)) } {
        return res;
    }
    log_once(53, flags, format_args!("cleared the player's defensive mode (flags {flags:#x})"));
    0
}

/// Shared body of the three hold-back hooks: the player's targeting state never holds the weapon back.
fn hold_back(i: usize, this: usize) -> u8 {
    let orig: extern "C" fn(usize) -> u8 =
        unsafe { std::mem::transmute(ORIG_HOLD_BACK[i].load(Ordering::Acquire)) };
    let res = orig(this);
    // Live switch (Mod Settings): off = the game's own answer, untouched.
    if !FREE_COMBAT_ON.load(Ordering::Relaxed) || res == 0 || this == 0 {
        return res;
    }
    let ped: usize = unsafe { rd(this + 8) };
    if ped == 0 {
        return res;
    }
    let base = BASE.load(Ordering::Acquire);
    if !unsafe { is_local_player_id(base, rd::<u32>(ped + ENTITY_ID_OFF)) } {
        return res;
    }
    log_once(54, i as u32, format_args!("released the player's weapon hold-back ({})", HOLD_BACK_RVAS[i].2));
    0
}

extern "C" fn hook_hold_back_0(this: usize) -> u8 {
    hold_back(0, this)
}

extern "C" fn hook_hold_back_1(this: usize) -> u8 {
    hold_back(1, this)
}

extern "C" fn hook_hold_back_2(this: usize) -> u8 {
    hold_back(2, this)
}

extern "C" fn hook_reticle_state(hud: usize, ped: usize, weapon: usize, out: *mut u8) -> u32 {
    // Live switch (Mod Settings): off = the game's own function, untouched.
    if !FREE_COMBAT_ON.load(Ordering::Relaxed) {
        let o: extern "C" fn(usize, usize, usize, *mut u8) -> u32 = unsafe { std::mem::transmute(ORIG_RETICLE_STATE.load(Ordering::Acquire)) };
        return o(hud, ped, weapon, out);
    }
    let orig: extern "C" fn(usize, usize, usize, *mut u8) -> u32 =
        unsafe { std::mem::transmute(ORIG_RETICLE_STATE.load(Ordering::Acquire)) };
    let state = orig(hud, ped, weapon, out);
    if !out.is_null() && ped != 0 && unsafe { *out } != 0 {
        let base = BASE.load(Ordering::Acquire);
        if unsafe { is_local_player_id(base, rd::<u32>(ped + ENTITY_ID_OFF)) } {
            unsafe { *out = 0 };
            log_once(55, state, format_args!("cleared the blocked (defensive) crosshair (state {state:#x})"));
        }
    }
    state
}

/// True if `id` (3 bytes at `id_ptr`) is one of the combat inputs in control map `map`.
fn is_combat_input_id(map: usize, id_ptr: *const u8) -> bool {
    if map == 0 || id_ptr.is_null() {
        return false;
    }
    let id: u32 = unsafe { rd::<u32>(id_ptr as usize) } & 0x00ff_ffff;
    if id == 0 {
        return false;
    }
    let mut g = COMBAT_INPUT_IDS.lock().unwrap_or_else(|e| e.into_inner());
    if !g.iter().any(|(m, _)| *m == map) {
        let base = BASE.load(Ordering::Acquire);
        let id_of: extern "C" fn(usize, *mut u32, u32) =
            unsafe { std::mem::transmute(base + INPUT_ID_OF_HASH_RVA) };
        let ids: Vec<u32> = COMBAT_INPUT_HASHES
            .iter()
            .map(|&h| {
                let mut out: u32 = 0;
                id_of(map, &mut out, h);
                out & 0x00ff_ffff
            })
            .filter(|&v| v != 0)
            .collect();
        tracing::info!("mod: freeroam: control map {map:#x}: {} combat inputs found", ids.len());
        g.push((map, ids));
    }
    g.iter().any(|(m, ids)| *m == map && ids.contains(&id))
}

/// True if `id` (3 bytes at `id_ptr`) is one of the club-stage jump/climb/vault/sprint inputs in `map`.
fn is_club_stage_input_id(map: usize, id_ptr: *const u8) -> bool {
    if map == 0 || id_ptr.is_null() {
        return false;
    }
    let id: u32 = unsafe { rd::<u32>(id_ptr as usize) } & 0x00ff_ffff;
    if id == 0 {
        return false;
    }
    let mut g = CLUB_STAGE_INPUT_IDS.lock().unwrap_or_else(|e| e.into_inner());
    if !g.iter().any(|(m, _)| *m == map) {
        let base = BASE.load(Ordering::Acquire);
        let id_of: extern "C" fn(usize, *mut u32, u32) =
            unsafe { std::mem::transmute(base + INPUT_ID_OF_HASH_RVA) };
        let ids: Vec<u32> = CLUB_STAGE_MOVEMENT_INPUT_HASHES
            .iter()
            .map(|&h| {
                let mut out: u32 = 0;
                id_of(map, &mut out, h);
                out & 0x00ff_ffff
            })
            .filter(|&v| v != 0)
            .collect();
        tracing::info!("mod: freeroam: control map {map:#x}: {} stage-movement inputs found", ids.len());
        g.push((map, ids));
    }
    g.iter().any(|(m, ids)| *m == map && ids.contains(&id))
}

extern "C" fn hook_input_disable(map: usize, id_ptr: *const u8, flag: u32) {
    let combat_on = FREE_COMBAT_ON.load(Ordering::Relaxed);
    let stage_on = bbc_mods::club_stage_unlock_active();
    // Live switch (Mod Settings): off = the game's own function, untouched.
    if !combat_on && !stage_on {
        let o: extern "C" fn(usize, *const u8, u32) = unsafe { std::mem::transmute(ORIG_INPUT_DISABLE.load(Ordering::Acquire)) };
        return o(map, id_ptr, flag);
    }
    if combat_on && is_combat_input_id(map, id_ptr) {
        let id: u32 = unsafe { rd::<u32>(id_ptr as usize) } & 0x00ff_ffff;
        log_once(56, id, format_args!("kept combat input {id:#x} enabled (game asked to disable it)"));
        return;
    }
    if stage_on && is_club_stage_input_id(map, id_ptr) {
        let id: u32 = unsafe { rd::<u32>(id_ptr as usize) } & 0x00ff_ffff;
        log_once(64, id, format_args!("kept stage jump/climb input {id:#x} enabled while on club shift"));
        return;
    }
    let orig: extern "C" fn(usize, *const u8, u32) =
        unsafe { std::mem::transmute(ORIG_INPUT_DISABLE.load(Ordering::Acquire)) };
    orig(map, id_ptr, flag);
}

extern "C" fn hook_input_disable_related(map: usize, id_ptr: *const u8, flag: u32) {
    let combat_on = FREE_COMBAT_ON.load(Ordering::Relaxed);
    let stage_on = bbc_mods::club_stage_unlock_active();
    // Live switch (Mod Settings): off = the game's own function, untouched.
    if !combat_on && !stage_on {
        let o: extern "C" fn(usize, *const u8, u32) = unsafe { std::mem::transmute(ORIG_INPUT_DISABLE_RELATED.load(Ordering::Acquire)) };
        return o(map, id_ptr, flag);
    }
    if combat_on && is_combat_input_id(map, id_ptr) {
        let id: u32 = unsafe { rd::<u32>(id_ptr as usize) } & 0x00ff_ffff;
        log_once(57, id, format_args!("kept combat input {id:#x} and its related inputs enabled"));
        return;
    }
    if stage_on && is_club_stage_input_id(map, id_ptr) {
        let id: u32 = unsafe { rd::<u32>(id_ptr as usize) } & 0x00ff_ffff;
        log_once(65, id, format_args!("kept stage jump/climb input {id:#x} and its related inputs enabled"));
        return;
    }
    let orig: extern "C" fn(usize, *const u8, u32) =
        unsafe { std::mem::transmute(ORIG_INPUT_DISABLE_RELATED.load(Ordering::Acquire)) };
    orig(map, id_ptr, flag);
}

/// Returns `(local_player_ped, [CPlayerInfo + 0x10b0])`, or `(0, 0)` if unavailable.
unsafe fn local_player_targeting_10b0(base: usize) -> (usize, usize) {
    let player = unsafe { local_player_ped(base) };
    if player == 0 {
        return (0, 0);
    }
    let ped_id: u32 = unsafe { rd(player + ENTITY_ID_OFF) };
    let get_pi: extern "C" fn(u32) -> usize =
        unsafe { std::mem::transmute(base + GET_PLAYER_INFO_RVA) };
    let pi = get_pi(ped_id);
    if pi == 0 {
        return (player, 0);
    }
    (player, unsafe { rd(pi + 0x10b0) })
}

/// Returns true if the current aim/lock target on `[CPlayerInfo + 0x10b0]` (`+0xf70`, `+0xf80`,
/// or `+0x4e0`) is an essential ped that must remain protected.
unsafe fn targeting_aims_at_essential_ped(base: usize, player: usize, targeting: usize) -> bool {
    if targeting == 0 || KILL_ESSENTIAL.load(Ordering::Relaxed) {
        return false;
    }
    for off in [0xf70usize, 0xf80usize, 0x4e0usize] {
        let target: usize = unsafe { rd(targeting + off) };
        if target != 0
            && unsafe { rd::<u8>(target + ENTITY_TYPE_OFF) } == ENTITY_TYPE_PED
            && unsafe { is_essential_ped(base, player, target) }
        {
            return true;
        }
    }
    false
}

extern "C" fn hook_targeting_update_locks(this: usize, pos_a: usize, pos_b: usize) {
    // Live switch (Mod Settings): off = the game's own function, untouched.
    if !FREE_COMBAT_ON.load(Ordering::Relaxed) {
        let o: extern "C" fn(usize, usize, usize) = unsafe { std::mem::transmute(ORIG_TARGETING_UPDATE_LOCKS.load(Ordering::Acquire)) };
        return o(this, pos_a, pos_b);
    }
    let orig: extern "C" fn(usize, usize, usize) =
        unsafe { std::mem::transmute(ORIG_TARGETING_UPDATE_LOCKS.load(Ordering::Acquire)) };
    let base = BASE.load(Ordering::Acquire);
    let (player, player_tgt) = unsafe { local_player_targeting_10b0(base) };
    if this == 0 || player_tgt == 0 || this != player_tgt {
        orig(this, pos_a, pos_b);
        return;
    }
    // Pre-set `+0x15f0 = 1` so `0x14103cd65` saves `dil = 1` and `0x14103cf42` does not
    // synthesize a `0 -> 1` transition event (`0x196`) every frame inside a restricted zone.
    unsafe { wr::<u8>(this + 0x15f0, 1) };
    orig(this, pos_a, pos_b);
    unsafe {
        let f0: u8 = rd(this + 0x15f0);
        let f1: u8 = rd(this + 0x15f1);
        let f2: u8 = rd(this + 0x15f2);
        let f3: u8 = rd(this + 0x15f3);
        let keep_essential = (f2 | f3) != 0 && targeting_aims_at_essential_ped(base, player, this);
        if (f0 | f1 | f2 | f3) != 0 {
            let key = (f0 as u32)
                | ((f1 as u32) << 8)
                | ((f2 as u32) << 16)
                | ((f3 as u32) << 24)
                | if keep_essential { 0x8000_0000 } else { 0 };
            log_once(
                58,
                key,
                format_args!(
                    "cleared player targeting zone/safety locks (+0x15f0..+0x15f3 = [{f0}, {f1}, {f2}, {f3}], keep_essential={keep_essential})"
                ),
            );
        }
        wr::<u8>(this + 0x15f0, 0);
        wr::<u8>(this + 0x15f1, 0);
        if !keep_essential {
            wr::<u8>(this + 0x15f2, 0);
            wr::<u8>(this + 0x15f3, 0);
        }
    }
}

extern "C" fn hook_is_target_in_no_combat_zone(attacker: usize, target: usize, pos: usize) -> u8 {
    // Live switch (Mod Settings): off = the game's own function, untouched.
    if !FREE_COMBAT_ON.load(Ordering::Relaxed) {
        let o: extern "C" fn(usize, usize, usize) -> u8 = unsafe { std::mem::transmute(ORIG_IS_TARGET_IN_NO_COMBAT_ZONE.load(Ordering::Acquire)) };
        return o(attacker, target, pos);
    }
    let orig: extern "C" fn(usize, usize, usize) -> u8 =
        unsafe { std::mem::transmute(ORIG_IS_TARGET_IN_NO_COMBAT_ZONE.load(Ordering::Acquire)) };
    let res = orig(attacker, target, pos);
    if res == 0 || attacker == 0 {
        return res;
    }
    let base = BASE.load(Ordering::Acquire);
    let attacker_id: u32 = unsafe { rd(attacker + ENTITY_ID_OFF) };
    if !unsafe { is_local_player_id(base, attacker_id) } {
        return res;
    }
    if target != 0
        && unsafe { rd::<u8>(target + ENTITY_TYPE_OFF) } == ENTITY_TYPE_PED
        && unsafe { is_essential_ped(base, attacker, target) }
    {
        return res;
    }
    let key = if target != 0 {
        unsafe { rd::<u32>(target + ENTITY_ID_OFF) & 0x1ffff }
    } else {
        0
    };
    log_once(
        59,
        key,
        format_args!("bypassed IsTargetInNoCombatZone for player (target_key={key:#x})"),
    );
    0
}

extern "C" fn hook_can_fire_at_entity(attacker: usize, weapon_info: usize, target: usize) -> u8 {
    // Live switch (Mod Settings): off = the game's own function, untouched.
    if !FREE_COMBAT_ON.load(Ordering::Relaxed) {
        let o: extern "C" fn(usize, usize, usize) -> u8 = unsafe { std::mem::transmute(ORIG_CAN_FIRE_AT_ENTITY.load(Ordering::Acquire)) };
        return o(attacker, weapon_info, target);
    }
    let orig: extern "C" fn(usize, usize, usize) -> u8 =
        unsafe { std::mem::transmute(ORIG_CAN_FIRE_AT_ENTITY.load(Ordering::Acquire)) };
    let res = orig(attacker, weapon_info, target);
    if attacker == 0 || target == 0 {
        return res;
    }
    let base = BASE.load(Ordering::Acquire);
    let attacker_id: u32 = unsafe { rd(attacker + ENTITY_ID_OFF) };
    if !unsafe { is_local_player_id(base, attacker_id) } {
        return res;
    }
    let target_type = unsafe { rd::<u8>(target + ENTITY_TYPE_OFF) };
    if target_type != ENTITY_TYPE_PED {
        if res == 0 && target_type != ENTITY_TYPE_VEHICLE {
            let target_id: u32 = unsafe { rd(target + ENTITY_ID_OFF) };
            log_once(
                60,
                (target_type as u32) << 24 | (target_id & 0x1ffff),
                format_args!(
                    "allowed CanFireAtEntity for non-ped entity (type={target_type}, entity_id={target_id:#x})"
                ),
            );
            return 1;
        }
        return res;
    }
    let target_id: u32 = unsafe { rd(target + ENTITY_ID_OFF) };
    if unsafe { is_essential_ped(base, attacker, target) } {
        return res;
    }
    let is_dead: extern "C" fn(u32) -> u8 =
        unsafe { std::mem::transmute(base + IS_DEAD_OR_DYING_RVA) };
    let dead = is_dead(target_id) != 0;
    if !dead {
        // Eagerly clear script invincibility, bullet/damage proofs (`CLEARABLE_PROOF_BITS`), and
        // companion anti-death locks / reserves as soon as the player aims at a live unlocked target.
        unsafe { clear_npc_invincibility(base, target) };
        if KILL_ESSENTIAL.load(Ordering::Relaxed) {
            let protag = unsafe { is_protagonist_ped(base, target) };
            let in_grp = unsafe { is_in_player_group(base, attacker, target) };
            if protag || in_grp {
                log_once(
                    65,
                    (target_id & 0x1ffff) | ((res as u32) << 20),
                    format_args!(
                        "aiming at essential NPC under KILL_ESSENTIAL (entity_id={target_id:#x}, protag={protag}, in_grp={in_grp}, orig_can_fire={res})"
                    ),
                );
            }
        }
    }
    if res != 0 {
        return res;
    }
    log_once(
        60,
        (target_id & 0x1ffff) | ((dead as u32) << 20),
        format_args!(
            "allowed CanFireAtEntity for non-essential NPC (entity_id={target_id:#x}, dead={dead})"
        ),
    );
    1
}

extern "C" fn hook_get_weapon_use_code(ped: usize, use_b: u8, no_shortcut: u8, sel: usize) -> u32 {
    // Live switch (Mod Settings): off = the game's own function, untouched.
    if !FREE_COMBAT_ON.load(Ordering::Relaxed) {
        let o: extern "C" fn(usize, u8, u8, usize) -> u32 = unsafe { std::mem::transmute(ORIG_GET_WEAPON_USE_CODE.load(Ordering::Acquire)) };
        return o(ped, use_b, no_shortcut, sel);
    }
    let orig: extern "C" fn(usize, u8, u8, usize) -> u32 =
        unsafe { std::mem::transmute(ORIG_GET_WEAPON_USE_CODE.load(Ordering::Acquire)) };
    let res = orig(ped, use_b, no_shortcut, sel);
    if res == 1 || ped == 0 {
        return res;
    }
    let base = BASE.load(Ordering::Acquire);
    let ped_id: u32 = unsafe { rd(ped + ENTITY_ID_OFF) };
    if !unsafe { is_local_player_id(base, ped_id) } {
        return res;
    }
    let get_comp: extern "C" fn(u32) -> usize =
        unsafe { std::mem::transmute(base + GET_WEAPON_USE_COMP_RVA) };
    let comp = get_comp(ped_id);
    let (a, b, c, d, hold, flags) = if comp != 0 {
        unsafe {
            (
                rd::<u32>(comp + 0x60),
                rd::<u32>(comp + 0x64),
                rd::<u32>(comp + 0x68),
                rd::<u32>(comp + 0x6c),
                rd::<u32>(comp + 0x1c8),
                rd::<u32>(comp + 0x10),
            )
        }
    } else {
        (0, 0, 0, 0, 0xffff_ffff, 0)
    };
    let bypass = match res {
        0x19 | 0x1f | 0x21 | 0x23 => true,
        0x1a => {
            let (player, player_tgt) = unsafe { local_player_targeting_10b0(base) };
            !unsafe { targeting_aims_at_essential_ped(base, player, player_tgt) }
        }
        _ => false,
    };
    // Omit `flags` from the dedup key so transient bit flips do not burn `MAX_LOGS`.
    let mut key = res;
    key = key.wrapping_mul(0x0100_0193) ^ a;
    key = key.wrapping_mul(0x0100_0193) ^ b;
    key = key.wrapping_mul(0x0100_0193) ^ c;
    key = key.wrapping_mul(0x0100_0193) ^ d;
    key = key.wrapping_mul(0x0100_0193) ^ hold;
    if bypass {
        log_once(
            61,
            key,
            format_args!(
                "bypassed GetWeaponUseCode {res:#x} -> 1 for player (A={a:#x}, B={b:#x}, C={c:#x}, D={d:#x}, hold={hold}, flags={flags:#x})"
            ),
        );
        1
    } else {
        log_once(
            62,
            key,
            format_args!(
                "preserved GetWeaponUseCode {res:#x} for player (A={a:#x}, B={b:#x}, C={c:#x}, D={d:#x}, hold={hold}, flags={flags:#x})"
            ),
        );
        res
    }
}

extern "C" fn hook_gun_fsm_blocked_enter(task: usize, ped: usize) {
    // Live switch (Mod Settings): off = the game's own function, untouched.
    if !FREE_COMBAT_ON.load(Ordering::Relaxed) {
        let o: extern "C" fn(usize, usize) = unsafe { std::mem::transmute(ORIG_GUN_FSM_BLOCKED_ENTER.load(Ordering::Acquire)) };
        return o(task, ped);
    }
    let orig: extern "C" fn(usize, usize) =
        unsafe { std::mem::transmute(ORIG_GUN_FSM_BLOCKED_ENTER.load(Ordering::Acquire)) };
    if ped != 0 {
        let base = BASE.load(Ordering::Acquire);
        let ped_id: u32 = unsafe { rd(ped + ENTITY_ID_OFF) };
        if unsafe { is_local_player_id(base, ped_id) } {
            let get_comp: extern "C" fn(u32) -> usize =
                unsafe { std::mem::transmute(base + GET_WEAPON_USE_COMP_RVA) };
            let comp = get_comp(ped_id);
            let (hold, flags) = if comp != 0 {
                unsafe { (rd::<u32>(comp + 0x1c8), rd::<u32>(comp + 0x10)) }
            } else {
                (0xffff_ffff, 0)
            };
            log_once(
                63,
                hold ^ flags.rotate_left(7),
                format_args!(
                    "gun FSM entered blocked state 6 for player (hold={hold}, comp43_flags={flags:#x})"
                ),
            );
        }
    }
    orig(task, ped);
}

extern "C" fn hook_should_ignore_bullet_hit(
    target: usize,
    attacker: usize,
    hit_type: u32,
    out_skip: *mut u8,
) -> u8 {
    // Live switch (Mod Settings): off = the game's own function, untouched.
    if !FREE_COMBAT_ON.load(Ordering::Relaxed) {
        let o: extern "C" fn(usize, usize, u32, *mut u8) -> u8 = unsafe { std::mem::transmute(ORIG_SHOULD_IGNORE_BULLET_HIT.load(Ordering::Acquire)) };
        return o(target, attacker, hit_type, out_skip);
    }
    let orig: extern "C" fn(usize, usize, u32, *mut u8) -> u8 =
        unsafe { std::mem::transmute(ORIG_SHOULD_IGNORE_BULLET_HIT.load(Ordering::Acquire)) };
    let res = orig(target, attacker, hit_type, out_skip);
    if target == 0 || attacker == 0 {
        return res;
    }
    let base = BASE.load(Ordering::Acquire);
    let attacker_id: u32 = unsafe { rd(attacker + ENTITY_ID_OFF) };
    if !unsafe { is_local_player_id(base, attacker_id) } {
        return res;
    }
    if unsafe { rd::<u8>(target + ENTITY_TYPE_OFF) } != ENTITY_TYPE_PED {
        return res;
    }
    let target_id: u32 = unsafe { rd(target + ENTITY_ID_OFF) };
    let out_val = if out_skip.is_null() {
        0
    } else {
        unsafe { *out_skip }
    };
    let essential = unsafe { is_essential_ped(base, attacker, target) };
    let protag = unsafe { is_protagonist_ped(base, target) };
    let in_grp = unsafe { is_in_player_group(base, attacker, target) };
    let key = (target_id & 0x1ffff) | ((res as u32) << 20) | ((out_val as u32) << 22);
    if (res != 0 || out_val != 0) && !essential {
        if !out_skip.is_null() {
            unsafe { *out_skip = 0 };
        }
        log_once(
            64,
            key,
            format_args!(
                "unignored bullet hit 0x141f86400 for player (entity_id={target_id:#x}, orig_res={res}, orig_out={out_val}, hit_type={hit_type:#x}, protag={protag}, in_grp={in_grp})"
            ),
        );
        return 0;
    }
    log_once(
        64,
        key,
        format_args!(
            "bullet hit 0x141f86400 reached ped (entity_id={target_id:#x}, res={res}, out={out_val}, hit_type={hit_type:#x}, protag={protag}, in_grp={in_grp}, essential={essential})"
        ),
    );
    res
}

extern "C" fn hook_health_data_set_invincible(hdata: usize, invincible: u8) {
    // Live switch (Mod Settings): off = the game's own function, untouched.
    if !FREE_COMBAT_ON.load(Ordering::Relaxed) {
        let o: extern "C" fn(usize, u8) = unsafe { std::mem::transmute(ORIG_HEALTH_DATA_SET_INVINCIBLE.load(Ordering::Acquire)) };
        return o(hdata, invincible);
    }
    let orig: extern "C" fn(usize, u8) =
        unsafe { std::mem::transmute(ORIG_HEALTH_DATA_SET_INVINCIBLE.load(Ordering::Acquire)) };
    if invincible != 0 && hdata != 0 {
        let base = BASE.load(Ordering::Acquire);
        let owner: usize = unsafe { rd(hdata + 0xd20) };
        if owner != 0
            && unsafe { rd::<u8>(owner + ENTITY_TYPE_OFF) } == ENTITY_TYPE_PED
            && !unsafe { is_essential_ped(base, 0, owner) }
        {
            let entity_id: u32 = unsafe { rd(owner + ENTITY_ID_OFF) };
            log_once(
                67,
                entity_id & 0x1ffff,
                format_args!(
                    "blocked CHealthData::SetInvincible(true) on NPC (entity_id={entity_id:#x})"
                ),
            );
            orig(hdata, 0);
            if unsafe { rd::<u8>(hdata + 0x88) } != 0 {
                let unlock_reserves: extern "C" fn(usize) =
                    unsafe { std::mem::transmute(base + HEALTH_DATA_UNLOCK_RESERVES_RVA) };
                unlock_reserves(hdata);
            }
            return;
        }
    }
    orig(hdata, invincible);
}

extern "C" fn hook_health_set_companion_invincible(hdata: usize, hc: usize, invincible: u8) {
    // Live switch (Mod Settings): off = the game's own function, untouched.
    if !FREE_COMBAT_ON.load(Ordering::Relaxed) {
        let o: extern "C" fn(usize, usize, u8) = unsafe { std::mem::transmute(ORIG_HEALTH_SET_COMPANION_INVINCIBLE.load(Ordering::Acquire)) };
        return o(hdata, hc, invincible);
    }
    let orig: extern "C" fn(usize, usize, u8) = unsafe {
        std::mem::transmute(ORIG_HEALTH_SET_COMPANION_INVINCIBLE.load(Ordering::Acquire))
    };
    if invincible != 0 && hdata != 0 && hc != 0 {
        let base = BASE.load(Ordering::Acquire);
        let owner: usize = unsafe { rd(hdata + 0xd20) };
        if owner != 0
            && unsafe { rd::<u8>(owner + ENTITY_TYPE_OFF) } == ENTITY_TYPE_PED
            && !unsafe { is_essential_ped(base, 0, owner) }
        {
            let entity_id: u32 = unsafe { rd(owner + ENTITY_ID_OFF) };
            log_once(
                69,
                entity_id & 0x1ffff,
                format_args!(
                    "redirected companion anti-death lock 0x144bbc750(true -> false) on NPC (entity_id={entity_id:#x})"
                ),
            );
            orig(hdata, hc, 0);
            if unsafe { rd::<u8>(hdata + 0x124) } == 0
                && !unsafe { is_local_player_id(base, entity_id) }
            {
                unsafe { wr::<u8>(hdata + 0x124, 1) };
            }
            return;
        }
    }
    orig(hdata, hc, invincible);
}

extern "C" fn hook_set_companion_invincible(slot: u32, vulnerable: u8) {
    let orig: extern "C" fn(u32, u8) =
        unsafe { std::mem::transmute(ORIG_SET_COMPANION_INVINCIBLE.load(Ordering::Acquire)) };
    // Live switch (Mod Settings): off = the game's own function, untouched.
    if !FREE_COMBAT_ON.load(Ordering::Relaxed) {
        return orig(slot, vulnerable);
    }
    if (vulnerable & 1) == 0 {
        let base = BASE.load(Ordering::Acquire);
        let state_lookup: extern "C" fn(u32) -> usize =
            unsafe { std::mem::transmute(base + COMPANION_STATE_LOOKUP_RVA) };
        let state = state_lookup(slot);
        if state != 0 && unsafe { rd::<u8>(state + 0xcb) } == 1 {
            let slot_lookup: extern "C" fn(u32) -> usize =
                unsafe { std::mem::transmute(base + COMPANION_SLOT_LOOKUP_RVA) };
            let entry = slot_lookup(slot);
            if entry != 0 {
                let ped_ref: usize = unsafe { rd(entry + 0x38) };
                let to_ped: extern "C" fn(usize) -> usize =
                    unsafe { std::mem::transmute(base + COMPANION_ENTRY_TO_PED_RVA) };
                let ped = to_ped(ped_ref);
                if ped != 0
                    && unsafe { rd::<u8>(ped + ENTITY_TYPE_OFF) } == ENTITY_TYPE_PED
                    && !unsafe { is_essential_ped(base, 0, ped) }
                {
                    let entity_id: u32 = unsafe { rd(ped + ENTITY_ID_OFF) };
                    log_once(
                        73,
                        entity_id & 0x1ffff,
                        format_args!(
                            "redirected SetCompanionInvincible 0x144bdfc80(slot={slot}, 0 -> 1) on NPC (entity_id={entity_id:#x})"
                        ),
                    );
                    return orig(slot, 1);
                }
            }
        }
    }
    orig(slot, vulnerable);
}

/// Shared body for all three `LockOnScore` copies (`0x1427fe580`, `0x142802490`, `0x1428016a0`).
/// Clears `CPedFlags` flag `0x34c` (`+0x79` / `+0x105` bit 4) on live non-essential peds in both
/// `KILL_ESSENTIAL=0` and `=1` modes whenever `FREE_COMBAT_ON` is enabled. Reads the two flag
/// bytes first before calling `is_essential_ped`, because copy #2 runs for every nearby ped per
/// frame. `rec` is a pool record in copies #2/#3 and is NEVER dereferenced.
fn lock_on_score_impl(
    orig_slot: &AtomicUsize,
    copy_idx: u8,
    targeting: usize,
    target: usize,
    rec: usize,
) -> f32 {
    let orig: extern "C" fn(usize, usize, usize) -> f32 =
        unsafe { std::mem::transmute(orig_slot.load(Ordering::Acquire)) };
    // Live switch (Mod Settings): off = the game's own function, untouched.
    if !FREE_COMBAT_ON.load(Ordering::Relaxed) {
        return orig(targeting, target, rec);
    }
    if target != 0 && unsafe { rd::<u8>(target + ENTITY_TYPE_OFF) } == ENTITY_TYPE_PED {
        let base = BASE.load(Ordering::Acquire);
        let target_id: u32 = unsafe { rd(target + ENTITY_ID_OFF) };
        let get_pf: extern "C" fn(u32) -> usize =
            unsafe { std::mem::transmute(base + GET_PED_FLAGS_COMP_RVA) };
        let pf = get_pf(target_id);
        if pf != 0 {
            let b79: u8 = unsafe { rd(pf + 0x79) };
            let b105: u8 = unsafe { rd(pf + 0x105) };
            if ((b79 | b105) & 0x10) != 0 {
                let is_dead: extern "C" fn(u32) -> u8 =
                    unsafe { std::mem::transmute(base + IS_DEAD_OR_DYING_RVA) };
                let player = if targeting != 0 {
                    unsafe { rd::<usize>(targeting + 0x108) }
                } else {
                    0
                };
                if is_dead(target_id) == 0 && !unsafe { is_essential_ped(base, player, target) } {
                    unsafe {
                        wr::<u8>(pf + 0x79, b79 & !0x10);
                        wr::<u8>(pf + 0x105, b105 & !0x10);
                    }
                    log_once(
                        68,
                        target_id & 0x1ffff,
                        format_args!(
                            "cleared untargetable CPedFlags bit 0x34c on NPC (copy={copy_idx}, entity_id={target_id:#x})"
                        ),
                    );
                }
            }
        }
    }
    orig(targeting, target, rec)
}

extern "C" fn hook_lock_on_score(targeting: usize, target: usize, rec: usize) -> f32 {
    lock_on_score_impl(&ORIG_LOCK_ON_SCORE, 1, targeting, target, rec)
}

extern "C" fn hook_lock_on_score_pool(targeting: usize, target: usize, rec: usize) -> f32 {
    lock_on_score_impl(&ORIG_LOCK_ON_SCORE_POOL, 2, targeting, target, rec)
}

extern "C" fn hook_lock_on_score_sec(targeting: usize, target: usize, rec: usize) -> f32 {
    lock_on_score_impl(&ORIG_LOCK_ON_SCORE_SEC, 3, targeting, target, rec)
}

/// Marks the current thread as inside lock-on threat grading (`0x1427fea40`) so the call-site
/// redirect at `0x1416b23b3` affects only lock-on targeting and never AI threat grading.
extern "C" fn hook_lock_on_is_threat(consider: u8, target: usize, player: usize) -> u8 {
    let orig: extern "C" fn(u8, usize, usize) -> u8 =
        unsafe { std::mem::transmute(ORIG_LOCK_ON_IS_THREAT.load(Ordering::Acquire)) };
    if !FREE_COMBAT_ON.load(Ordering::Relaxed) {
        return orig(consider, target, player);
    }
    let _guard = LockGradeGuard::enter();
    orig(consider, target, player)
}

/// Call-site redirect at `0x1416b23b3` (inside threat grader `0x1416b2240` -> `0x144fe0120`).
/// Returns `0` (not friendly) for live non-essential peds ONLY while `FREE_COMBAT_ON` and
/// `IN_LOCK_GRADE` are active and the viewer is the local player, leaving all 258 other call
/// sites of `0x144fe0120` untouched.
extern "C" fn hook_grader_is_friendly_site(
    target: usize,
    viewer: usize,
    a3: u8,
    a4: u8,
    a5: u8,
    a6: u8,
) -> u8 {
    let base = BASE.load(Ordering::Acquire);
    let real_fn: extern "C" fn(usize, usize, u8, u8, u8, u8) -> u8 =
        unsafe { std::mem::transmute(base + IS_FRIENDLY_REL_RVA) };
    let res = real_fn(target, viewer, a3, a4, a5, a6);
    if !FREE_COMBAT_ON.load(Ordering::Relaxed) {
        return res;
    }
    if res != 0
        && IN_LOCK_GRADE.with(Cell::get)
        && viewer != 0
        && target != 0
        && unsafe { rd::<u8>(target + ENTITY_TYPE_OFF) } == ENTITY_TYPE_PED
    {
        let viewer_id: u32 = unsafe { rd(viewer + ENTITY_ID_OFF) };
        let target_id: u32 = unsafe { rd(target + ENTITY_ID_OFF) };
        let is_dead: extern "C" fn(u32) -> u8 =
            unsafe { std::mem::transmute(base + IS_DEAD_OR_DYING_RVA) };
        if unsafe { is_local_player_id(base, viewer_id) }
            && is_dead(target_id) == 0
            && !unsafe { is_essential_ped(base, viewer, target) }
        {
            let same_grp_fn: extern "C" fn(u32, u32) -> u8 =
                unsafe { std::mem::transmute(base + GRADER_SAME_GROUP_RVA) };
            let same_grp = same_grp_fn(viewer_id, target_id);
            log_once(
                74,
                target_id & 0x1ffff,
                format_args!(
                    "overrode threat-grader IsFriendly(1 -> 0) during lock-on (entity_id={target_id:#x}, same_group_0c60f00={same_grp})"
                ),
            );
            return 0;
        }
    }
    res
}

/// `0x14103b570`: `FindWeaponSafetyBlockedTarget(targeting) -> CPed*`.
/// Returning `0` for unlocked non-essential peds lets `CPlayerTargeting::UpdateWeaponSafetyLock`
/// (`0x14103b2f0`) cleanly clear `[targeting+0x15f3]`, `[weapon+0x11cc]`, and `[weapon+0x11cd]`
/// via the game's own locked weapon path, and unblocks `0x1440f7920` (crosshair & auto-aim).
extern "C" fn hook_find_weapon_safety_blocked_target(targeting: usize) -> usize {
    let orig: extern "C" fn(usize) -> usize = unsafe {
        std::mem::transmute(ORIG_FIND_WEAPON_SAFETY_BLOCKED_TARGET.load(Ordering::Acquire))
    };
    if !FREE_COMBAT_ON.load(Ordering::Relaxed) {
        return orig(targeting);
    }
    let target = orig(targeting);
    if target == 0 || targeting == 0 {
        return target;
    }
    let base = BASE.load(Ordering::Acquire);
    let player: usize = unsafe { rd(targeting + 8) };
    if player == 0 || !unsafe { is_local_player_id(base, rd::<u32>(player + ENTITY_ID_OFF)) } {
        return target;
    }
    let target_type = unsafe { rd::<u8>(target + ENTITY_TYPE_OFF) };
    let target_id: u32 = unsafe { rd(target + ENTITY_ID_OFF) };
    if target_type != ENTITY_TYPE_PED {
        if KILL_ESSENTIAL.load(Ordering::Relaxed) || target_type != ENTITY_TYPE_VEHICLE {
            log_once(
                75,
                (target_type as u32) << 24 | (target_id & 0x1ffff),
                format_args!(
                    "bypassed weapon safety lock 0x14103b570 on non-ped entity (type={target_type}, entity_id={target_id:#x})"
                ),
            );
            return 0;
        }
        return target;
    }
    if !unsafe { is_essential_ped(base, player, target) } {
        let protag = unsafe { is_protagonist_ped(base, target) };
        let in_grp = unsafe { is_in_player_group(base, player, target) };
        log_once(
            75,
            target_id & 0x1ffff,
            format_args!(
                "bypassed weapon safety lock 0x14103b570 on NPC (entity_id={target_id:#x}, protag={protag}, in_grp={in_grp})"
            ),
        );
        return 0;
    }
    target
}

/// `0x142813110`: `LockOnFriendlyFilter(target) -> u8` (called by `0x142812990`, vtable `+0x180`
/// on `CPlayerPedTargeting`). Allows live non-essential friendly/in-group peds to pass lock-on.
extern "C" fn hook_lock_on_friendly_filter(target: usize) -> u8 {
    let orig: extern "C" fn(usize) -> u8 =
        unsafe { std::mem::transmute(ORIG_LOCK_ON_FRIENDLY_FILTER.load(Ordering::Acquire)) };
    let res = orig(target);
    if !FREE_COMBAT_ON.load(Ordering::Relaxed) || res != 0 || target == 0 {
        return res;
    }
    let base = BASE.load(Ordering::Acquire);
    if unsafe { rd::<u8>(target + ENTITY_TYPE_OFF) } != ENTITY_TYPE_PED {
        return res;
    }
    let player = unsafe { local_player_ped(base) };
    let target_id: u32 = unsafe { rd(target + ENTITY_ID_OFF) };
    let is_dead: extern "C" fn(u32) -> u8 =
        unsafe { std::mem::transmute(base + IS_DEAD_OR_DYING_RVA) };
    if target != player
        && is_dead(target_id) == 0
        && !unsafe { is_essential_ped(base, player, target) }
    {
        let protag = unsafe { is_protagonist_ped(base, target) };
        let in_grp = unsafe { is_in_player_group(base, player, target) };
        log_once(
            76,
            target_id & 0x1ffff,
            format_args!(
                "unblocked lock-on friendly/group filter 0x142813110 for NPC (entity_id={target_id:#x}, protag={protag}, in_grp={in_grp})"
            ),
        );
        return 1;
    }
    res
}

/// `0x1436f9a80`: `GunTaskFriendlyGate(task, ped) -> u8` (called by `0x1436f8300` & `0x1436f8800`
/// for gun action `0xd8f68cc`). Bypasses the direct `IsFriendly` block (`0x139`) for live
/// non-essential peds when `[targeting+0x15f0]` is clear.
extern "C" fn hook_gun_task_friendly_gate(task: usize, ped: usize) -> u8 {
    let orig: extern "C" fn(usize, usize) -> u8 =
        unsafe { std::mem::transmute(ORIG_GUN_TASK_FRIENDLY_GATE.load(Ordering::Acquire)) };
    let res = orig(task, ped);
    if !FREE_COMBAT_ON.load(Ordering::Relaxed) || res == 0 || ped == 0 {
        return res;
    }
    let base = BASE.load(Ordering::Acquire);
    if !unsafe { is_local_player_id(base, rd::<u32>(ped + ENTITY_ID_OFF)) } {
        return res;
    }
    let (_, targeting) = unsafe { local_player_targeting_10b0(base) };
    if targeting == 0 || unsafe { rd::<u8>(targeting + 0x15f0) } != 0 {
        return res;
    }
    let t_f80: usize = unsafe { rd(targeting + 0xf80) };
    let target = if t_f80 != 0 {
        t_f80
    } else {
        unsafe { rd(targeting + 0x4e0) }
    };
    if target != 0 && unsafe { rd::<u8>(target + ENTITY_TYPE_OFF) } == ENTITY_TYPE_PED {
        let target_id: u32 = unsafe { rd(target + ENTITY_ID_OFF) };
        let is_dead: extern "C" fn(u32) -> u8 =
            unsafe { std::mem::transmute(base + IS_DEAD_OR_DYING_RVA) };
        if is_dead(target_id) == 0 && !unsafe { is_essential_ped(base, ped, target) } {
            let protag = unsafe { is_protagonist_ped(base, target) };
            let in_grp = unsafe { is_in_player_group(base, ped, target) };
            log_once(
                77,
                target_id & 0x1ffff,
                format_args!(
                    "bypassed gun-task IsFriendly gate 0x1436f9a80 for NPC (entity_id={target_id:#x}, protag={protag}, in_grp={in_grp})"
                ),
            );
            return 0;
        }
    }
    res
}

/// `0x140d1b470`: `CanFireFriendlyGate(ped) -> u8` (called at `0x140d1af63`).
/// Bypasses only the direct `IsFriendly(ped, [targeting+0x4e0])` reject for live non-essential
/// peds while still honoring VolumeLock bit 5 (`0x144f68bd0`) and `IsTargetingBlocked` (`0x140d1b500`).
extern "C" fn hook_can_fire_friendly_gate(ped: usize) -> u8 {
    let orig: extern "C" fn(usize) -> u8 =
        unsafe { std::mem::transmute(ORIG_CAN_FIRE_FRIENDLY_GATE.load(Ordering::Acquire)) };
    let res = orig(ped);
    if !FREE_COMBAT_ON.load(Ordering::Relaxed) || res != 0 || ped == 0 {
        return res;
    }
    let base = BASE.load(Ordering::Acquire);
    let ped_id: u32 = unsafe { rd(ped + ENTITY_ID_OFF) };
    if !unsafe { is_local_player_id(base, ped_id) } {
        return res;
    }
    let (_, targeting) = unsafe { local_player_targeting_10b0(base) };
    if targeting == 0 {
        return res;
    }
    let target: usize = unsafe { rd(targeting + 0x4e0) };
    if target != 0 && unsafe { rd::<u8>(target + ENTITY_TYPE_OFF) } == ENTITY_TYPE_PED {
        let target_id: u32 = unsafe { rd(target + ENTITY_ID_OFF) };
        let is_dead: extern "C" fn(u32) -> u8 =
            unsafe { std::mem::transmute(base + IS_DEAD_OR_DYING_RVA) };
        if is_dead(target_id) == 0 && !unsafe { is_essential_ped(base, ped, target) } {
            let pos = Aligned16(unsafe { rd::<[u8; 16]>(ped + 0x70) });
            let check_vl: extern "C" fn(*const [u8; 16], u32, u32) -> u8 =
                unsafe { std::mem::transmute(base + VOLUMELOCK_CHECK_BIT_RVA) };
            let is_tgt_blocked: extern "C" fn(usize) -> u8 =
                unsafe { std::mem::transmute(base + IS_TARGETING_BLOCKED_WRAPPER_RVA) };
            if check_vl(&pos.0, ped_id, 5) == 0 && is_tgt_blocked(ped) == 0 {
                let protag = unsafe { is_protagonist_ped(base, target) };
                let in_grp = unsafe { is_in_player_group(base, ped, target) };
                log_once(
                    78,
                    target_id & 0x1ffff,
                    format_args!(
                        "bypassed CanFireFriendlyGate 0x140d1b470 for NPC (entity_id={target_id:#x}, protag={protag}, in_grp={in_grp})"
                    ),
                );
                return 1;
            }
        }
    }
    res
}

/// Call-site redirect at `0x142528432` (inside `FireBullet` auto-aim helper `0x1425281c0` ->
/// `0x144fe0120`, args `rcx=player`, `rdx=target`). Returns `0` (not friendly) for live
/// non-essential peds when `FREE_COMBAT_ON` is active and the shooter is the local player.
extern "C" fn hook_fire_aim_assist_is_friendly_site(
    player: usize,
    target: usize,
    a3: u8,
    a4: u8,
    a5: u8,
    a6: u8,
) -> u8 {
    let base = BASE.load(Ordering::Acquire);
    let real_fn: extern "C" fn(usize, usize, u8, u8, u8, u8) -> u8 =
        unsafe { std::mem::transmute(base + IS_FRIENDLY_REL_RVA) };
    let res = real_fn(player, target, a3, a4, a5, a6);
    if !FREE_COMBAT_ON.load(Ordering::Relaxed) || res == 0 || player == 0 || target == 0 {
        return res;
    }
    if unsafe { rd::<u8>(target + ENTITY_TYPE_OFF) } == ENTITY_TYPE_PED {
        let player_id: u32 = unsafe { rd(player + ENTITY_ID_OFF) };
        let target_id: u32 = unsafe { rd(target + ENTITY_ID_OFF) };
        let is_dead: extern "C" fn(u32) -> u8 =
            unsafe { std::mem::transmute(base + IS_DEAD_OR_DYING_RVA) };
        if unsafe { is_local_player_id(base, player_id) }
            && is_dead(target_id) == 0
            && !unsafe { is_essential_ped(base, player, target) }
        {
            let protag = unsafe { is_protagonist_ped(base, target) };
            let in_grp = unsafe { is_in_player_group(base, player, target) };
            log_once(
                79,
                target_id & 0x1ffff,
                format_args!(
                    "overrode FireBullet aim-assist IsFriendly(1 -> 0) for NPC (entity_id={target_id:#x}, protag={protag}, in_grp={in_grp})"
                ),
            );
            return 0;
        }
    }
    res
}

/// `0x1457638a0`: `SetCompanionProofs(dmg_comp, u8 enable)` — also tail-called directly by
/// `DamageProofsComp::Attach` (`0x141490900`). Redirects `enable: 1 -> 0` for unlocked
/// non-essential peds so companion damage proofs (`0x702`) are never applied on attach.
extern "C" fn hook_set_companion_proofs(dmg_comp: usize, enable: u8) {
    let orig: extern "C" fn(usize, u8) =
        unsafe { std::mem::transmute(ORIG_SET_COMPANION_PROOFS.load(Ordering::Acquire)) };
    if !FREE_COMBAT_ON.load(Ordering::Relaxed) {
        return orig(dmg_comp, enable);
    }
    if enable != 0 && dmg_comp != 0 {
        let base = BASE.load(Ordering::Acquire);
        let owner: usize = unsafe { rd::<usize>(dmg_comp + 0x8) & !0xf };
        if owner != 0
            && unsafe { rd::<u8>(owner + ENTITY_TYPE_OFF) } == ENTITY_TYPE_PED
            && !unsafe { is_essential_ped(base, 0, owner) }
        {
            let entity_id: u32 = unsafe { rd(owner + ENTITY_ID_OFF) };
            log_once(
                80,
                entity_id & 0x1ffff,
                format_args!(
                    "redirected SetCompanionProofs 0x1457638a0(1 -> 0) on NPC (entity_id={entity_id:#x})"
                ),
            );
            return orig(dmg_comp, 0);
        }
    }
    orig(dmg_comp, enable);
}

/// `0x141ba2310`: `CanBulletCollideWithEntity(entity) -> u8`. Only 3 callers in the entire exe,
/// all 3 are the gun-bullet hit gates (`0x1425668c0`, `0x142566100`, `0x145893c80`). Overrides
/// `comp_0x4f` bit 11 (`0x800` bullet pass-through) for live non-essential peds.
extern "C" fn hook_can_bullet_collide(entity: usize) -> u8 {
    let orig: extern "C" fn(usize) -> u8 =
        unsafe { std::mem::transmute(ORIG_CAN_BULLET_COLLIDE.load(Ordering::Acquire)) };
    let res = orig(entity);
    if !FREE_COMBAT_ON.load(Ordering::Relaxed) || res != 0 || entity == 0 {
        return res;
    }
    let base = BASE.load(Ordering::Acquire);
    if unsafe { rd::<u8>(entity + ENTITY_TYPE_OFF) } == ENTITY_TYPE_PED {
        let entity_id: u32 = unsafe { rd(entity + ENTITY_ID_OFF) };
        let is_dead: extern "C" fn(u32) -> u8 =
            unsafe { std::mem::transmute(base + IS_DEAD_OR_DYING_RVA) };
        if is_dead(entity_id) == 0 && !unsafe { is_essential_ped(base, 0, entity) } {
            let (f10, f14, f18) = unsafe { clear_ped_proofs_and_bullet_flags(base, entity_id) };
            log_once(
                83,
                entity_id & 0x1ffff,
                format_args!(
                    "overrode CanBulletCollideWithEntity 0x141ba2310(0 -> 1) on NPC (entity_id={entity_id:#x}, f10={f10:#x}, f14={f14:#x}, f18={f18})"
                ),
            );
            return 1;
        }
    }
    res
}

/// `0x1425668c0`: `BulletHitPredicate1(target, shooter, bullet_info, radius, pos, bound, mat, ammo) -> u8`
/// inside `BulletRaycast` (`0x141d5f0d0`). Strips `comp_0x4f` proofs and `CPedFlags` `0x1d1` before
/// calling `orig` for live non-essential peds shot by the local player, and logs hit outcomes.
extern "C" fn hook_bullet_hit_predicate1(
    target: usize,
    shooter: usize,
    bullet_info: usize,
    radius: f32,
    pos_ptr: usize,
    bound_handle: usize,
    material: usize,
    ammo_info: usize,
) -> u8 {
    let orig: extern "C" fn(usize, usize, usize, f32, usize, usize, usize, usize) -> u8 =
        unsafe { std::mem::transmute(ORIG_BULLET_HIT_PREDICATE1.load(Ordering::Acquire)) };
    if !FREE_COMBAT_ON.load(Ordering::Relaxed) || target == 0 || shooter == 0 {
        return orig(target, shooter, bullet_info, radius, pos_ptr, bound_handle, material, ammo_info);
    }
    let base = BASE.load(Ordering::Acquire);
    let shooter_id: u32 = unsafe { rd(shooter + ENTITY_ID_OFF) };
    if unsafe { rd::<u8>(target + ENTITY_TYPE_OFF) } == ENTITY_TYPE_PED
        && unsafe { is_local_player_id(base, shooter_id) }
    {
        let target_id: u32 = unsafe { rd(target + ENTITY_ID_OFF) };
        let is_dead: extern "C" fn(u32) -> u8 =
            unsafe { std::mem::transmute(base + IS_DEAD_OR_DYING_RVA) };
        if is_dead(target_id) == 0 && !unsafe { is_essential_ped(base, shooter, target) } {
            let (f10, f14, f18) = unsafe { clear_ped_proofs_and_bullet_flags(base, target_id) };
            let res = orig(target, shooter, bullet_info, radius, pos_ptr, bound_handle, material, ammo_info);
            let has_bit: extern "C" fn(usize, u32) -> u8 =
                unsafe { std::mem::transmute(base + ENTITY_HAS_FLAG_BIT_RVA) };
            let bit28 = has_bit(target, 0x28);
            log_once(
                84,
                (target_id & 0x1ffff) | ((res as u32) << 20) | ((bit28 as u32) << 21),
                format_args!(
                    "BulletHitPredicate1 0x1425668c0 on NPC (entity_id={target_id:#x}, res={res}, bit28={bit28}, f10={f10:#x}, f14={f14:#x}, f18={f18})"
                ),
            );
            return res;
        }
    }
    orig(target, shooter, bullet_info, radius, pos_ptr, bound_handle, material, ammo_info)
}

/// `0x145893c80`: `CanBulletDamageEntity(bullet, hit, check_ignore) -> u8` at the top of
/// `ProcessBulletHit` (`0x143b054bb`). Overrides ignore-list / `comp_0x1e` / `comp_0x4f`
/// rejection for live non-essential peds shot by the local player when `bullet_damage > 0`.
extern "C" fn hook_can_bullet_damage_entity(bullet: usize, hit: usize, check_ignore: u8) -> u8 {
    let orig: extern "C" fn(usize, usize, u8) -> u8 =
        unsafe { std::mem::transmute(ORIG_CAN_BULLET_DAMAGE_ENTITY.load(Ordering::Acquire)) };
    let res = orig(bullet, hit, check_ignore);
    if !FREE_COMBAT_ON.load(Ordering::Relaxed) || bullet == 0 || hit == 0 {
        return res;
    }
    let base = BASE.load(Ordering::Acquire);
    let resolve: extern "C" fn(u32) -> usize =
        unsafe { std::mem::transmute(base + RESOLVE_ENTITY_HANDLE_RVA) };
    let target = resolve(unsafe { rd::<u32>(hit + 0x10) });
    if target == 0 || unsafe { rd::<u8>(target + ENTITY_TYPE_OFF) } != ENTITY_TYPE_PED {
        return res;
    }
    let shooter = resolve(unsafe { rd::<u32>(bullet + 0x2c) });
    if shooter == 0 || !unsafe { is_local_player_id(base, rd::<u32>(shooter + ENTITY_ID_OFF)) } {
        return res;
    }
    let target_id: u32 = unsafe { rd(target + ENTITY_ID_OFF) };
    let is_dead: extern "C" fn(u32) -> u8 =
        unsafe { std::mem::transmute(base + IS_DEAD_OR_DYING_RVA) };
    if is_dead(target_id) != 0 || unsafe { is_essential_ped(base, shooter, target) } {
        return res;
    }
    let dmg: f32 = unsafe { rd(bullet + 0x210) };
    let flags20: u32 = unsafe { rd(bullet + 0x20) };
    let (f10, f14, f18) = unsafe { clear_ped_proofs_and_bullet_flags(base, target_id) };
    if res == 0 && dmg > 0.0 {
        let mut in_ignore: u8 = 0;
        let mut comp1e_280: u8 = 0xff;
        let owner: usize = unsafe { rd::<usize>(bullet + 0x8) & !0xf };
        if owner != 0 {
            let get_c1e: extern "C" fn(u32) -> usize =
                unsafe { std::mem::transmute(base + GET_SHOOTER_BALLISTICS_COMP_RVA) };
            let c1e = get_c1e(unsafe { rd(owner + ENTITY_ID_OFF) });
            if c1e != 0 {
                comp1e_280 = unsafe { rd(c1e + 0x280) };
                let arr: usize = unsafe { rd(c1e + 0xb8) };
                let cnt: u16 = unsafe { rd(c1e + 0xc0) };
                if arr != 0 && cnt != 0 {
                    let in_arr: extern "C" fn(usize, u16, usize) -> u8 =
                        unsafe { std::mem::transmute(base + IN_ENTITY_PTR_ARRAY_RVA) };
                    in_ignore = in_arr(arr, cnt, target);
                }
            }
        }
        log_once(
            85,
            (target_id & 0x1ffff) | (1 << 20),
            format_args!(
                "overrode CanBulletDamageEntity 0x145893c80(0 -> 1) on NPC (entity_id={target_id:#x}, dmg={dmg:.1}, flags20={flags20:#x}, in_ignore={in_ignore}, c1e_280={comp1e_280:#x}, f10={f10:#x}, f14={f14:#x}, f18={f18})"
            ),
        );
        return 1;
    }
    log_once(
        85,
        target_id & 0x1ffff,
        format_args!(
            "CanBulletDamageEntity 0x145893c80 on NPC (entity_id={target_id:#x}, res={res}, dmg={dmg:.1}, flags20={flags20:#x}, f10={f10:#x}, f14={f14:#x}, f18={f18})"
        ),
    );
    res
}

/// `0x140540b00`: `CanEntityTakeDamage(entity, attacker, dmg_id, a4, a5, a6) -> u8` (calls
/// `0x1405419a0` `CanEntityTakeDamageFromWeapon`). Overrides `comp_0x4f` bullet/invincible/source
/// proofs for live non-essential peds (including `attacker == 0` from `ProcessBulletImpact`).
extern "C" fn hook_can_entity_take_damage(
    entity: usize,
    attacker: usize,
    dmg_id: usize,
    a4: u8,
    a5: u8,
    a6: usize,
) -> u8 {
    let orig: extern "C" fn(usize, usize, usize, u8, u8, usize) -> u8 =
        unsafe { std::mem::transmute(ORIG_CAN_ENTITY_TAKE_DAMAGE.load(Ordering::Acquire)) };
    let res = orig(entity, attacker, dmg_id, a4, a5, a6);
    if !FREE_COMBAT_ON.load(Ordering::Relaxed) || res != 0 || entity == 0 || attacker == entity {
        return res;
    }
    let base = BASE.load(Ordering::Acquire);
    if unsafe { rd::<u8>(entity + ENTITY_TYPE_OFF) } == ENTITY_TYPE_PED {
        let attacker_ok = attacker == 0
            || unsafe { is_local_player_id(base, rd::<u32>(attacker + ENTITY_ID_OFF)) };
        if attacker_ok {
            let entity_id: u32 = unsafe { rd(entity + ENTITY_ID_OFF) };
            let is_dead: extern "C" fn(u32) -> u8 =
                unsafe { std::mem::transmute(base + IS_DEAD_OR_DYING_RVA) };
            if is_dead(entity_id) == 0 && !unsafe { is_essential_ped(base, attacker, entity) } {
                let (f10, f14, f18) = unsafe { clear_npc_invincibility(base, entity) };
                log_once(
                    86,
                    entity_id & 0x1ffff,
                    format_args!(
                        "overrode CanEntityTakeDamage 0x140540b00(0 -> 1) on NPC (entity_id={entity_id:#x}, attacker={attacker:#x}, f10={f10:#x}, f14={f14:#x}, f18={f18})"
                    ),
                );
                return 1;
            }
        }
    }
    res
}

/// `0x1414046b0`: `CWeaponDamageEvent::Apply(dmg_info, a2, a3)`. Clears `comp_0x4f` proofs,
/// `CPedFlags` `[+0x6a/+0xf6] & 4`, and health locks before damage delivery on live non-essential
/// peds shot by the local player, and verifies post-`orig` that lazy init did not re-arm proofs.
extern "C" fn hook_weapon_damage_event_apply(dmg_info: usize, a2: usize, a3: usize) {
    let orig: extern "C" fn(usize, usize, usize) =
        unsafe { std::mem::transmute(ORIG_WEAPON_DAMAGE_EVENT_APPLY.load(Ordering::Acquire)) };
    let mut tracked: Option<(usize, usize, u32)> = None;
    if FREE_COMBAT_ON.load(Ordering::Relaxed) && dmg_info != 0 {
        let target: usize = unsafe { rd(dmg_info + 0x228) };
        let att_48: usize = unsafe { rd(dmg_info + 0x48) };
        let attacker: usize = if att_48 != 0 {
            att_48
        } else {
            unsafe { rd(dmg_info + 0x40) }
        };
        if target != 0
            && attacker != 0
            && unsafe { rd::<u8>(target + ENTITY_TYPE_OFF) } == ENTITY_TYPE_PED
        {
            let base = BASE.load(Ordering::Acquire);
            let attacker_id: u32 = unsafe { rd(attacker + ENTITY_ID_OFF) };
            let target_id: u32 = unsafe { rd(target + ENTITY_ID_OFF) };
            let is_dead: extern "C" fn(u32) -> u8 =
                unsafe { std::mem::transmute(base + IS_DEAD_OR_DYING_RVA) };
            if unsafe { is_local_player_id(base, attacker_id) }
                && is_dead(target_id) == 0
                && !unsafe { is_essential_ped(base, attacker, target) }
            {
                let (f10, f14, f18) = unsafe { clear_npc_invincibility(base, target) };
                log_once(
                    87,
                    target_id & 0x1ffff,
                    format_args!(
                        "CWeaponDamageEvent::Apply 0x1414046b0 reached NPC (entity_id={target_id:#x}, f10={f10:#x}, f14={f14:#x}, f18={f18})"
                    ),
                );
                tracked = Some((base, target, target_id));
            }
        }
    }
    orig(dmg_info, a2, a3);
    if let Some((base, target, target_id)) = tracked {
        let get_health: extern "C" fn(u32) -> usize =
            unsafe { std::mem::transmute(base + GET_HEALTH_COMP_RVA) };
        let hc = get_health(target_id);
        let (hc14, invinc89, invinc88, can_die) = if hc != 0 {
            let hc14: u32 = unsafe { rd(hc + 0x14) };
            let hdata: usize = unsafe { rd(hc + 0x20) };
            if hdata != 0 {
                unsafe {
                    (
                        hc14,
                        rd::<u8>(hdata + 0x89),
                        rd::<u8>(hdata + 0x88),
                        rd::<u8>(hdata + 0x124),
                    )
                }
            } else {
                (hc14, 0xff, 0xff, 0xff)
            }
        } else {
            (0, 0xff, 0xff, 0xff)
        };
        let get_dmg: extern "C" fn(u32) -> usize =
            unsafe { std::mem::transmute(base + GET_DAMAGE_PROOFS_COMP_RVA) };
        let dmg_comp = get_dmg(target_id);
        let post_f10: u32 = if dmg_comp != 0 {
            unsafe { rd(dmg_comp + 0x10) }
        } else {
            0
        };
        if (post_f10 & CLEARABLE_PROOF_BITS) != 0
            || invinc89 == 1
            || invinc88 == 1
            || can_die == 0
        {
            unsafe { clear_npc_invincibility(base, target) };
            log_once(
                92,
                target_id & 0x1ffff,
                format_args!(
                    "post-CWeaponDamageEvent::Apply re-cleared NPC locks (entity_id={target_id:#x}, post_f10={post_f10:#x}, hc14={hc14:#x}, inv89={invinc89}, inv88={invinc88}, can_die={can_die})"
                ),
            );
        }
    }
}

/// `0x140d1bb00`: `IsTargetingBlocked(ped, weapon_slot) -> u8` (`1` = blocked, `0` = allowed).
/// Directly unblocks `[targeting + 0x15f0/+0x15f2/+0x15f3]` and `CanFireAtEntity` rejections for
/// the local player unless the current aim target is a protected essential ped.
extern "C" fn hook_is_targeting_blocked(ped: usize, weapon_slot: u32) -> u8 {
    let orig: extern "C" fn(usize, u32) -> u8 =
        unsafe { std::mem::transmute(ORIG_IS_TARGETING_BLOCKED.load(Ordering::Acquire)) };
    let res = orig(ped, weapon_slot);
    if !FREE_COMBAT_ON.load(Ordering::Relaxed) || res == 0 || ped == 0 {
        return res;
    }
    let base = BASE.load(Ordering::Acquire);
    let ped_id: u32 = unsafe { rd(ped + ENTITY_ID_OFF) };
    if !unsafe { is_local_player_id(base, ped_id) } {
        return res;
    }
    let (_, targeting) = unsafe { local_player_targeting_10b0(base) };
    if unsafe { targeting_aims_at_essential_ped(base, ped, targeting) } {
        return res;
    }
    let (f0, f2, f3) = if targeting != 0 {
        unsafe {
            let f0: u8 = rd(targeting + 0x15f0);
            let f2: u8 = rd(targeting + 0x15f2);
            let f3: u8 = rd(targeting + 0x15f3);
            if f0 != 0 {
                wr::<u8>(targeting + 0x15f0, 0);
            }
            if f2 != 0 {
                wr::<u8>(targeting + 0x15f2, 0);
            }
            if f3 != 0 {
                wr::<u8>(targeting + 0x15f3, 0);
            }
            (f0, f2, f3)
        }
    } else {
        (0, 0, 0)
    };
    let key = (weapon_slot & 0xff)
        | ((f0 as u32) << 8)
        | ((f2 as u32) << 16)
        | ((f3 as u32) << 24);
    log_once(
        88,
        key,
        format_args!(
            "bypassed IsTargetingBlocked 0x140d1bb00 (slot={weapon_slot}, locks=[{f0}, {f2}, {f3}])"
        ),
    );
    0
}

/// `0x1403497a0`: `CanFireWeapon(ctx, case_id) -> u8` (`1` = blocked, `0` = allowed).
/// Bypasses friendly/protected target-ped checks (`0x04..=0x07`) and `IsTargetingBlocked` (`0x0d`)
/// for the local player when not aiming at a protected essential ped, and logs any other case
/// returning `1` while aiming at an entity.
extern "C" fn hook_can_fire_weapon(ctx: usize, case_id: u32) -> u8 {
    let orig: extern "C" fn(usize, u32) -> u8 =
        unsafe { std::mem::transmute(ORIG_CAN_FIRE_WEAPON.load(Ordering::Acquire)) };
    let res = orig(ctx, case_id);
    if !FREE_COMBAT_ON.load(Ordering::Relaxed) || res == 0 || ctx == 0 {
        return res;
    }
    let base = BASE.load(Ordering::Acquire);
    let shooter: usize = unsafe { rd(ctx) };
    if shooter == 0 || !unsafe { is_local_player_id(base, rd::<u32>(shooter + ENTITY_ID_OFF)) } {
        return res;
    }
    let target: usize = unsafe { rd(ctx + 0x68) };
    let target_is_essential = if target != 0
        && unsafe { rd::<u8>(target + ENTITY_TYPE_OFF) } == ENTITY_TYPE_PED
    {
        unsafe { is_essential_ped(base, shooter, target) }
    } else {
        let (_, targeting) = unsafe { local_player_targeting_10b0(base) };
        unsafe { targeting_aims_at_essential_ped(base, shooter, targeting) }
    };
    if target_is_essential {
        return res;
    }
    match case_id {
        0x04 | 0x05 | 0x06 | 0x07 | 0x0d => {
            let tid = if target != 0 {
                unsafe { rd::<u32>(target + ENTITY_ID_OFF) }
            } else {
                0
            };
            log_once(
                89,
                (case_id << 20) | (tid & 0x1ffff),
                format_args!(
                    "bypassed CanFireWeapon 0x1403497a0 case {case_id:#x} for player (target_id={tid:#x})"
                ),
            );
            0
        }
        _ => {
            if target != 0 {
                let ttype = unsafe { rd::<u8>(target + ENTITY_TYPE_OFF) };
                log_once(
                    89,
                    0x8000_0000 | (case_id << 8) | (ttype as u32),
                    format_args!(
                        "CanFireWeapon 0x1403497a0 preserved block case {case_id:#x} while aiming at entity (type={ttype})"
                    ),
                );
            }
            res
        }
    }
}

/// `0x140d1cc80`: `CanFireAtVehicle(attacker, vehicle, weapon_info) -> u8` (`1` = allowed).
/// Allows the local player to fire at vehicles (including neighborhood/ally vehicles) under
/// `FREE_COMBAT_ON` when `KILL_ESSENTIAL` or `KILL_ALLIES` is enabled.
extern "C" fn hook_can_fire_at_vehicle(attacker: usize, vehicle: usize, weapon_info: usize) -> u8 {
    let orig: extern "C" fn(usize, usize, usize) -> u8 =
        unsafe { std::mem::transmute(ORIG_CAN_FIRE_AT_VEHICLE.load(Ordering::Acquire)) };
    let res = orig(attacker, vehicle, weapon_info);
    if !FREE_COMBAT_ON.load(Ordering::Relaxed) || res != 0 || attacker == 0 || vehicle == 0 {
        return res;
    }
    let base = BASE.load(Ordering::Acquire);
    if !unsafe { is_local_player_id(base, rd::<u32>(attacker + ENTITY_ID_OFF)) } {
        return res;
    }
    let veh_id: u32 = unsafe { rd(vehicle + ENTITY_ID_OFF) };
    if KILL_ESSENTIAL.load(Ordering::Relaxed) || KILL_ALLIES.load(Ordering::Relaxed) {
        log_once(
            90,
            veh_id & 0x1ffff,
            format_args!(
                "allowed CanFireAtVehicle 0x140d1cc80 for player (veh_id={veh_id:#x})"
            ),
        );
        return 1;
    }
    res
}

/// `0x14151a630`: `ApplyHealthConfig(entity, health_cfg, reset)`.
/// Immediately strips re-applied invincibility, `comp_0x4f` proofs, and encrypted reserve locks
/// whenever lazy `CHealthData::Init` configures an unlocked non-essential NPC (including mid-fight).
extern "C" fn hook_apply_health_config(entity: usize, health_cfg: usize, reset: u8) {
    let orig: extern "C" fn(usize, usize, u8) =
        unsafe { std::mem::transmute(ORIG_APPLY_HEALTH_CONFIG.load(Ordering::Acquire)) };
    orig(entity, health_cfg, reset);
    if !FREE_COMBAT_ON.load(Ordering::Relaxed) || entity == 0 {
        return;
    }
    if unsafe { rd::<u8>(entity + ENTITY_TYPE_OFF) } != ENTITY_TYPE_PED {
        return;
    }
    let base = BASE.load(Ordering::Acquire);
    let entity_id: u32 = unsafe { rd(entity + ENTITY_ID_OFF) };
    if unsafe { is_local_player_id(base, entity_id) }
        || unsafe { is_essential_ped(base, 0, entity) }
    {
        return;
    }
    let (f10, f14, f18) = unsafe { clear_npc_invincibility(base, entity) };
    if ((f10 | f14) & CLEARABLE_PROOF_BITS) != 0 || f18 == 1 || f18 == 2 {
        log_once(
            91,
            entity_id & 0x1ffff,
            format_args!(
                "stripped proofs after ApplyHealthConfig 0x14151a630 on NPC (entity_id={entity_id:#x}, f10={f10:#x}, f14={f14:#x}, f18={f18})"
            ),
        );
    }
}

/// `0x1403dd960`: `SetEntityProofBit(dmg_comp, bit_index, enable)`.
/// Prevents scripts and `ApplyHealthConfig` from setting `CLEARABLE_PROOF_BITS` (`0x0f3f`,
/// notably bit 0 bullet-proof, bit 4 `0x10` invincible, bit 11 `0x800` bullet pass-through)
/// on unlocked non-essential NPCs.
extern "C" fn hook_set_entity_proof_bit(dmg_comp: usize, bit_index: u32, enable: u8) {
    let orig: extern "C" fn(usize, u32, u8) =
        unsafe { std::mem::transmute(ORIG_SET_ENTITY_PROOF_BIT.load(Ordering::Acquire)) };
    if !FREE_COMBAT_ON.load(Ordering::Relaxed)
        || enable == 0
        || dmg_comp == 0
        || bit_index >= 32
        || ((1u32 << bit_index) & CLEARABLE_PROOF_BITS) == 0
    {
        return orig(dmg_comp, bit_index, enable);
    }
    let owner: usize = unsafe { rd::<usize>(dmg_comp + 0x8) & !0xf };
    if owner != 0 && unsafe { rd::<u8>(owner + ENTITY_TYPE_OFF) } == ENTITY_TYPE_PED {
        let base = BASE.load(Ordering::Acquire);
        let entity_id: u32 = unsafe { rd(owner + ENTITY_ID_OFF) };
        if !unsafe { is_local_player_id(base, entity_id) }
            && !unsafe { is_essential_ped(base, 0, owner) }
        {
            log_once(
                93,
                (bit_index << 20) | (entity_id & 0x1ffff),
                format_args!(
                    "blocked SetEntityProofBit 0x1403dd960(bit={bit_index}, 1 -> 0) on NPC (entity_id={entity_id:#x})"
                ),
            );
            return orig(dmg_comp, bit_index, 0);
        }
    }
    orig(dmg_comp, bit_index, enable);
}

/// Shared implementation for the 9 player-aiming `IsFriendly(player, target, a3..a6)` call-site
/// redirects (`AIM_FRIENDLY_CALLSITES`). Returns `0` (not friendly) only when `FREE_COMBAT_ON`
/// is active, `rcx` is the local player, and `rdx` is a non-essential NPC — leaving all other
/// ~250 AI/social/dialogue callers of `0x144fe0120` untouched.
fn player_aim_is_friendly_impl(
    site_idx: usize,
    player: usize,
    target: usize,
    a3: u8,
    a4: u8,
    a5: u8,
    a6: u8,
) -> u8 {
    let base = BASE.load(Ordering::Acquire);
    let real_fn: extern "C" fn(usize, usize, u8, u8, u8, u8) -> u8 =
        unsafe { std::mem::transmute(base + IS_FRIENDLY_REL_RVA) };
    let res = real_fn(player, target, a3, a4, a5, a6);
    if !FREE_COMBAT_ON.load(Ordering::Relaxed)
        || res == 0
        || player == 0
        || target == 0
        || target == player
    {
        return res;
    }
    if unsafe { rd::<u8>(target + ENTITY_TYPE_OFF) } == ENTITY_TYPE_PED {
        let player_id: u32 = unsafe { rd(player + ENTITY_ID_OFF) };
        if unsafe { is_local_player_id(base, player_id) }
            && !unsafe { is_essential_ped(base, player, target) }
        {
            let target_id: u32 = unsafe { rd(target + ENTITY_ID_OFF) };
            let name = AIM_FRIENDLY_CALLSITES[site_idx].2;
            let protag = unsafe { is_protagonist_ped(base, target) };
            let in_grp = unsafe { is_in_player_group(base, player, target) };
            log_once(
                94,
                ((site_idx as u32) << 20) | (target_id & 0x1ffff),
                format_args!(
                    "overrode {name} IsFriendly(1 -> 0) for NPC (entity_id={target_id:#x}, protag={protag}, in_grp={in_grp})"
                ),
            );
            return 0;
        }
    }
    res
}

extern "C" fn hook_aim_friendly_site_0(p: usize, t: usize, a3: u8, a4: u8, a5: u8, a6: u8) -> u8 {
    player_aim_is_friendly_impl(0, p, t, a3, a4, a5, a6)
}
extern "C" fn hook_aim_friendly_site_1(p: usize, t: usize, a3: u8, a4: u8, a5: u8, a6: u8) -> u8 {
    player_aim_is_friendly_impl(1, p, t, a3, a4, a5, a6)
}
extern "C" fn hook_aim_friendly_site_2(p: usize, t: usize, a3: u8, a4: u8, a5: u8, a6: u8) -> u8 {
    player_aim_is_friendly_impl(2, p, t, a3, a4, a5, a6)
}
extern "C" fn hook_aim_friendly_site_3(p: usize, t: usize, a3: u8, a4: u8, a5: u8, a6: u8) -> u8 {
    player_aim_is_friendly_impl(3, p, t, a3, a4, a5, a6)
}
extern "C" fn hook_aim_friendly_site_4(p: usize, t: usize, a3: u8, a4: u8, a5: u8, a6: u8) -> u8 {
    player_aim_is_friendly_impl(4, p, t, a3, a4, a5, a6)
}
extern "C" fn hook_aim_friendly_site_5(p: usize, t: usize, a3: u8, a4: u8, a5: u8, a6: u8) -> u8 {
    player_aim_is_friendly_impl(5, p, t, a3, a4, a5, a6)
}
extern "C" fn hook_aim_friendly_site_6(p: usize, t: usize, a3: u8, a4: u8, a5: u8, a6: u8) -> u8 {
    player_aim_is_friendly_impl(6, p, t, a3, a4, a5, a6)
}
extern "C" fn hook_aim_friendly_site_7(p: usize, t: usize, a3: u8, a4: u8, a5: u8, a6: u8) -> u8 {
    player_aim_is_friendly_impl(7, p, t, a3, a4, a5, a6)
}
extern "C" fn hook_aim_friendly_site_8(p: usize, t: usize, a3: u8, a4: u8, a5: u8, a6: u8) -> u8 {
    player_aim_is_friendly_impl(8, p, t, a3, a4, a5, a6)
}

/// The Classic Mode switches & actions in Pause Menu > Mod Settings (choices kept in mods.ini).
fn register_switches() {
    use bbc_mods::switches::{Switch, register};
    let group = "Classic Mode";
    register(Switch {
        group,
        key: "classic_mode.free_combat",
        label: "Free combat",
        help: "Guns work everywhere: no-weapon areas, calm zones and protected targets no longer stop you.",
        get: || FREE_COMBAT_ON.load(Ordering::Acquire),
        set: |on| {
            FREE_COMBAT_ON.store(on, Ordering::Release);
            apply_patches();
        },
    });
    register(Switch {
        group,
        key: "classic_mode.steal_any_car",
        label: "Steal any car",
        help: "Break into and start any vehicle using vanilla break-in mechanics, including locked and neighborhood cars without needing a Key Cloner (also active with Free combat).",
        get: || STEAL_ANY_CAR_ON.load(Ordering::Acquire),
        set: |on| STEAL_ANY_CAR_ON.store(on, Ordering::Release),
    });
    register(Switch {
        group,
        key: "classic_mode.kill_essential",
        label: "Kill essential characters",
        help: "With Free combat: the other protagonist, companions and story characters can be hurt and killed.",
        get: || KILL_ESSENTIAL.load(Ordering::Acquire),
        set: |on| KILL_ESSENTIAL.store(on, Ordering::Release),
    });
    register(Switch {
        group,
        key: "classic_mode.kill_allies",
        label: "Kill mission allies",
        help: "With Free combat: allies on your side in a mission can be targeted too.",
        get: || KILL_ALLIES.load(Ordering::Acquire),
        set: |on| KILL_ALLIES.store(on, Ordering::Release),
    });
    register(Switch {
        group,
        key: "classic_mode.free_karma",
        label: "Free karma",
        help: "No negative reputation or relationship changes from what you do.",
        get: || FREE_KARMA_ON.load(Ordering::Acquire),
        set: |on| FREE_KARMA_ON.store(on, Ordering::Release),
    });
    register(Switch {
        group,
        key: "classic_mode.reset_karma_positive",
        label: "Reset karma & relationship to positive max",
        help: "Maxes Jason & Lucia's relationship (100/100) and resets all reputation/temperament stats to positive max immediately and on save load.",
        get: || RESET_KARMA_POSITIVE_ON.load(Ordering::Acquire),
        set: |on| {
            RESET_KARMA_POSITIVE_ON.store(on, Ordering::Release);
            if on {
                let _ = reset_relationship_and_reputation_to_max();
            } else {
                KARMA_RESET_APPLIED.store(false, Ordering::Release);
            }
        },
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn immobilizer_lock_states_match_engine_check() {
        // Matches 0x140fc5072: (lock_state & 0x1d) == 5 || lock_state == 20.
        let armed: Vec<u32> = (0..=21).filter(|&s| lock_state_arms_immobilizer(s)).collect();
        assert_eq!(armed, vec![5, 7, 20]);
    }

    #[test]
    fn hard_locked_states_exclude_vanilla_break_in_states() {
        let hard: Vec<u32> = (0..=21).filter(|&s| is_hard_locked_state(s)).collect();
        assert_eq!(hard, vec![2, 3, 10]);
        for s in hard {
            assert!(!lock_state_arms_immobilizer(s));
        }
    }
}
