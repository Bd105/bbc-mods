//! the Xbox title Paired Animation Framework & Mandy Sink Mission (`COM_KBOS_NEIGHB`) Scene Mod.
//!
//! Opt-in via Mod Settings -> "Intimacy" tab (`intimacy.enabled` in `mods.ini`) or `BBC_MOD_INTIMACY=1`.
//! Zero edits to `apps/larp`; every target RVA prologue is verified offline and checked at startup
//! before placing any detour (`3/3 hooks placed`).
//!
//! Controls while active (foreground game window only):
//! - `F7`: Accept Mandy during the `COM_KBOS_NEIGHB` post-sink bedroom window (replaces vanilla rejection)
//! - `F8`: Replay / dev trigger with nearby Mandy (or nearest live ped) without replaying the sink minigame
//! - `]` / `[` (or `PageUp` / `PageDown`): Next / Previous animation stage (0.35 s smooth cross-fade)
//! - `+` / `-`: Playback speed up / down (`0.4x`..`2.5x`)
//! - `F6`: Cycle scene camera (`Game` -> `Free Orbit` -> `Jason POV` -> `Mandy POV` -> `Cinematic Close-Up`)
//! - `I/J/K/L` + `O/P`: Orbit camera pitch/yaw/zoom
//! - `F9`: Cycle actor undress level (`Clothed` / `Top Off` / `Full Strip`)
//! - `Numpad 4/6/8/2/7/9`: Nudge active actor X/Y/Z alignment; `Numpad 0`: toggle actor 0/1; `Numpad 5`: reset offset
//! - `Numpad 1` / `Numpad 3`: Adjust Jason's erection angle down / up (`-35..+45 deg`)
//! - `F10` or `Backspace`: End scene cleanly, restore outfits & camera, hand mission back cleanly

mod ambient;
mod audio;
mod bootycall;
mod camera;
mod dualsense;
mod encore;
mod climax;
mod mesh_contact;
mod live_mesh;
pub use live_mesh::receive_drawable;
mod escort;
mod face;
mod fappages;
mod female_skin_table;
mod flirt;
mod focus;
mod furniture;
mod furniture_catalog;
mod gamepad;
mod haptics;
mod keybinds;
mod choice;

// Only a tracked companion, a live partner protagonist or the actual Mandy model
// may supply a dialog. A bystander must never become a substitute on acceptance.
fn dialog_partner(player: usize, pos: Vec3, mission: bool) -> Option<(usize,choice::Target)> {
    if !mission {
        if let Some(ped) = bootycall::active_scene_partner_ped() {
            let identity = bootycall::choice_identity(ped)?;
            return Some((ped,identity));
        }
    }
    let (ped,_) = find_mandy_near(player,pos,16.0)?;
    if !is_mandy_ped(ped) || rva::is_ped_dead_or_dying(ped) { return None; }
    Some((ped,choice::Target::identify(rva::entity_handle(ped)?,true,None)?))
}
mod mandy_sink;
mod math;
mod mouse;
mod native_ui;
mod ocum_d3d12;
mod outfit;
mod feed;
mod notice;
pub unsafe fn sdk_notice(op:u32,token:u32,data:*const u8)->i32 {
    unsafe { notice::process(op,token,data.cast()) }
}
mod pack;
mod pester;
mod phone_state;
mod contacts;
pub fn client_tile(op:u32,id:u32,icon:u64)->i32 {
    if phone::ORIG_UI_SCRIPT_EVENT_PUSH.load(std::sync::atomic::Ordering::Acquire)==0 {return -1;}
    let Ok(mut routes)=phone_state::ROUTES.lock() else {return -1;};
    routes.custom(op,id,icon)
}
pub fn phone_request(op:u32,arg:u32)->i32 {
    if phone::ORIG_UI_SCRIPT_EVENT_PUSH.load(std::sync::atomic::Ordering::Acquire)==0 {return -1;}
    if (10..=12).contains(&op) {
        return contacts::LIST.lock().map_or(-1,|mut s|s.request(op,arg));
    }
    phone_state::ROUTES.lock().map_or(-1,|mut s|s.request(op,arg))
}
mod phone;
mod prompt;
mod rva;
mod script_update;
mod skeleton;
pub mod bbc_pose;
pub mod pose_event;
mod strangers;
mod strangers_frame;
mod strangers_photo;
mod strangers_textures;
pub mod bbc_video {
    pub type Frame = extern "C" fn(*mut core::ffi::c_void, *mut core::ffi::c_void);
    pub fn connect(cb: Option<Frame>) -> bool { super::ocum_d3d12::subscribe(cb) }
}
type MapKey = extern "C" fn(u32,u32)->i32;
static MAP_KEY:std::sync::OnceLock<MapKey>=std::sync::OnceLock::new();
pub fn map_events(f:Option<MapKey>)->bool{
    f.is_some_and(|func| MAP_KEY.set(func).is_ok() ||
        MAP_KEY.get().is_some_and(|prev|std::ptr::fn_addr_eq(*prev,func)))
}
pub mod texture_stream;
pub fn connect_textures(cb:Option<texture_stream::Lookup>)->bool{
    strangers_textures::ready() && texture_stream::register(cb)
}
mod strip_club;
mod undress;
mod vip_cash;
mod vip_hud;

use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use windows_sys::Win32::System::Threading::GetCurrentProcessId;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, VK_BACK, VK_E, VK_F, VK_RETURN, VK_SHIFT, VK_SPACE,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};

use crate::math::Vec3;
use crate::pack::{AnimPack, StripLevel};
use crate::rva::{
    BASE, ENTRY_AI_TASK_UPDATE, ENTRY_ANIM_DIR_UPDATE_MOTION, ENTRY_ANIM_SCENE_ENTITY_STAGE,
    ENTRY_ANIM_SCENE_EVENTS_STAGE, ENTRY_ANIM_SCENE_MGR_UPDATE, ENTRY_ANIM_SCENE_UPDATE_STAGE, ENTRY_AUD_SPEECH_PLAY,
    ENTRY_AUDIO_UNPAUSE, ENTRY_CAN_PED_BE_DELETED, ENTRY_COMPUTE_SPEECH_TIMER_ID, ENTRY_CONV_DIR_UPDATE,
    ENTRY_CR_EXPR_PROCESS_ALL,
    ENTRY_CR_SKELETON_POSE_UPDATE, ENTRY_CR_SKELETON_UPDATE, ENTRY_DESTROY_PED, ENTRY_DESTROY_VEHICLE,
    ENTRY_ENTITY_SET_POSITION, ENTRY_EVERY_FRAME_STREAM,
    ENTRY_NATIVE_GET_GAME_TIMER_SECS, ENTRY_NATIVE_SIMPLE_TIMER, ENTRY_PED_SET_MATRIX, ENTRY_PROPAGATE_FRAME,
    ENTRY_QUEUE_DESTROY_ENTITY,
    ENTRY_SCR_FIBER_DRAIN, ENTRY_SCR_UPDATE_ALL, ENTRY_SECMO_INIT_NODE_FLAGS, ENTRY_SECMO_SYNC_NODE_FLAGS,
    ENTRY_SMH_BUILD_SIM_DISPATCH, ENTRY_SMH_UPDATE_BBOX, ENTRY_STOP_LIVE_SPEECH,
    ENTRY_UI_DATAMODEL_PATH_CANONICALIZE, ENTRY_UI_DATAMODEL_PUSH_PROP, ENTRY_UI_EVENT_BUS_DISPATCH,
    ENTRY_UI_ITEM_CREATOR_COLL_CHANGED, ENTRY_UI_ITEM_CREATOR_FULL_REFRESH, ENTRY_UI_OBJ_TEMPLATE_FULL_REFRESH,
    ENTRY_UI_SCRIPT_EVENT_PUSH, ENTRY_IS_JUMP_OR_CLIMB_BLOCKED,
    ENTRY_IS_POS_IN_RESTRICTED_CLIMB_ZONE, ENTRY_PROCESS_PED_BLOCKING_PUSH_OUT,
    RIP_REL_EVERY_FRAME_STREAM, RVA_AI_TASK_UPDATE, RVA_ANIM_DIR_UPDATE_MOTION, RVA_ANIM_SCENE_ENTITY_STAGE,
    RVA_ANIM_SCENE_EVENTS_STAGE, RVA_ANIM_SCENE_MGR_UPDATE, RVA_ANIM_SCENE_UPDATE_STAGE, RVA_AUD_SPEECH_PLAY,
    RVA_AUDIO_UNPAUSE, RVA_CAN_PED_BE_DELETED, RVA_COMPUTE_SPEECH_TIMER_ID, RVA_CONV_DIR_UPDATE,
    RVA_CR_EXPR_PROCESS_ALL,
    RVA_CR_SKELETON_POSE_UPDATE, RVA_CR_SKELETON_UPDATE, RVA_DESTROY_PED, RVA_DESTROY_VEHICLE,
    RVA_ENTITY_SET_POSITION, RVA_EVERY_FRAME_STREAM,
    RVA_NATIVE_GET_FRAME_COUNT, RVA_NATIVE_GET_GAME_TIMER, RVA_NATIVE_GET_GAME_TIMER_SECS,
    RVA_NATIVE_GET_UNSCALED_TIMER, RVA_PED_SET_MATRIX, RVA_PROPAGATE_FRAME, RVA_QUEUE_DESTROY_ENTITY,
    RVA_SCR_FIBER_DRAIN, RVA_SCR_UPDATE_ALL,
    RVA_SECMO_INIT_NODE_FLAGS, RVA_SECMO_SYNC_NODE_FLAGS, RVA_SMH_BUILD_SIM_DISPATCH, RVA_SMH_UPDATE_BBOX,
    RVA_STOP_LIVE_SPEECH, RVA_UI_DATAMODEL_PATH_CANONICALIZE, RVA_UI_DATAMODEL_PUSH_PROP, RVA_UI_EVENT_BUS_DISPATCH,
    RVA_UI_ITEM_CREATOR_COLL_CHANGED, RVA_UI_ITEM_CREATOR_FULL_REFRESH, RVA_UI_OBJ_TEMPLATE_FULL_REFRESH,
    RVA_UI_SCRIPT_EVENT_PUSH, RVA_IS_JUMP_OR_CLIMB_BLOCKED,
    RVA_IS_POS_IN_RESTRICTED_CLIMB_ZONE, RVA_PROCESS_PED_BLOCKING_PUSH_OUT,
    entity_world_pos, entity_yaw, find_mandy_near, find_nearest_ped, is_mandy_ped, is_ped_live, local_player_ped,
    verify_all_entries,
};

static START_INSTANT: OnceLock<Instant> = OnceLock::new();
static ENABLED: AtomicBool = AtomicBool::new(false);
static AUTO_UNDRESS: AtomicBool = AtomicBool::new(true);
static SCENE_TOASTS: AtomicBool = AtomicBool::new(true);
const HAPTICS_NAMES: &[&str] = &["Off", "Subtle", "Medium", "Strong"];
const HAPTICS_GAINS: &[f32] = &[0.0, 0.55, 0.90, 1.30];
const RUMBLE_NAMES: &[&str] = &["Off", "Low", "Medium", "High"];
const RUMBLE_SCALES: &[f32] = &[0.0, 0.32, 0.62, 1.00];
static DS_HAPTICS_CHOICE: AtomicUsize = AtomicUsize::new(2);
static PELVIS_IMPACT: Mutex<haptics::PelvisImpactTracker> =
    Mutex::new(haptics::PelvisImpactTracker::new());
static LAST_THRUST_RUMBLE_MS: AtomicU64 = AtomicU64::new(0);
static LOGGED_FIRST_THRUST_RUMBLE: AtomicBool = AtomicBool::new(false);
static RUMBLE_CHOICE: AtomicUsize = AtomicUsize::new(1); // 0=Off, 1=Low (default), 2=Medium, 3=High
static DS_TRIGGERS_ON: AtomicBool = AtomicBool::new(true);

fn apply_haptics_setting() {
    let idx = DS_HAPTICS_CHOICE
        .load(Ordering::Acquire)
        .min(HAPTICS_GAINS.len() - 1);
    haptics::set_gain(HAPTICS_GAINS[idx]);
}

/// Computes standard controller rumble intensity (`0..=255`) for all controllers (wired DualSense,
/// Bluetooth DualSense, Xbox, DualShock 4) scaled by `RUMBLE_SCALES` (`Off / Low / Medium / High`).
#[inline]
fn compute_rumble_intensity(rumble_choice: usize, base_intensity: f32) -> i32 {
    if rumble_choice == 0 || !base_intensity.is_finite() {
        return 0;
    }
    let scale = RUMBLE_SCALES[rumble_choice.min(RUMBLE_SCALES.len() - 1)];
    if scale <= 0.001 {
        return 0;
    }
    (base_intensity * scale).round().clamp(0.0, 255.0) as i32
}

/// Fires native `PAD::SET_CONTROL_SHAKE` rumble on wired DualSense, Bluetooth DualSense, Xbox, and
/// other controllers scaled by the `intimacy.rumble_level` (`Off / Low / Medium / High`) setting.
pub(crate) fn trigger_pad_rumble_fallback(duration_ms: i32, base_intensity: f32) -> i32 {
    let intensity = compute_rumble_intensity(
        RUMBLE_CHOICE.load(Ordering::Acquire),
        base_intensity,
    );
    if intensity > 0 {
        rva::set_pad_shake(0, duration_ms, intensity);
    }
    intensity
}

fn mute_dualsense_outputs() {
    haptics::set_state(false, true, 1.0, 0.0, false);
    dualsense::update_triggers(rva::base(), dualsense::IntimacyTriggerState::Off);
}
static PACKS: OnceLock<Mutex<Vec<AnimPack>>> = OnceLock::new();
static CLIMAX_PACK: OnceLock<Option<AnimPack>> = OnceLock::new();
static SELECTED_PACK: AtomicUsize = AtomicUsize::new(0);
static SELECTED_STAGE: AtomicUsize = AtomicUsize::new(0);
/// Which keybind block the Intimacy pause menu is showing.
/// `0` = Keyboard & Mouse, `1` = Controller. Session-only: not written to mods.ini or intimacy-keys.ini.
static DEVICE_VIEW: AtomicUsize = AtomicUsize::new(0);

fn device_view_get() -> usize {
    DEVICE_VIEW.load(Ordering::Relaxed).min(1)
}

fn device_view_set(index: usize) {
    DEVICE_VIEW.store(index.min(1), Ordering::Relaxed);
}
static LAST_TICK_MS: AtomicU64 = AtomicU64::new(0);
static LAST_REFRESH_MS: AtomicU64 = AtomicU64::new(0);
static DIAG_FOLLOWUP_AT_MS: AtomicU64 = AtomicU64::new(0);
static POST_EXIT_DIAG_AT_MS: AtomicU64 = AtomicU64::new(0);
static POST_EXIT_PEDS: [AtomicUsize; 2] = [AtomicUsize::new(0), AtomicUsize::new(0)];
/// Post-exit weapon-draw guard: keeps `L1 / LB` (Weapon Wheel / Quick-Equip) suppressed until
/// the player releases `L1 / R1 / Circle` after exiting a scene plus a 450 ms tail, so exiting
/// via `L1 + Circle` (or climax exit) never draws a gun.
static POST_EXIT_LB_WAIT_RELEASE: AtomicBool = AtomicBool::new(false);
static POST_EXIT_WEAPON_GUARD_UNTIL_MS: AtomicU64 = AtomicU64::new(0);
/// Script-thread holster shot counter: fires `rva::holster_ped_weapon(ped)` on the script
/// thread (under `RVA_NATIVES_LOCK`) once on enter (1 shot) and twice on exit (immediate + 180 ms),
/// keeping scene drop-out snappy while preventing weapon pop-out.
static HOLSTER_PED_PTR: AtomicUsize = AtomicUsize::new(0);
static HOLSTER_CALLS_LEFT: AtomicU8 = AtomicU8::new(0);
static HOLSTER_NEXT_AT_MS: AtomicU64 = AtomicU64::new(0);
static LAST_PAD_BTN_MS: AtomicU64 = AtomicU64::new(0);
static LAST_KB_KEY_MS: AtomicU64 = AtomicU64::new(0);
/// Live last-used input device (`true` = Keyboard & Mouse, `false` = Controller) so the game's native
/// `CUiPrompt::m_controls` switches seamlessly between KB+M keycap icons and controller button icons.
static ACTIVE_INPUT_KBM: AtomicBool = AtomicBool::new(true);
/// Keyboard Numpad nudge target: `0` = Actor 0 (Jason), `1` = Actor 1 (Mandy), `2` = Whole Scene (Both).
static NUDGE_MODE: AtomicU8 = AtomicU8::new(2);

fn scene_toast(title: &str, body: &str, duration_secs: f32) {
    if SCENE_TOASTS.load(Ordering::Relaxed) {
        undress::request_toast(title, body, duration_secs);
    }
}

/// Manual whole-scene positioning only. Camera and gameplay collision stay enabled.
static FREE_SCENE_MOVEMENT: AtomicBool = AtomicBool::new(false);
static RESET_FREE_MOVE: AtomicBool = AtomicBool::new(false);

/// Speed picked by hand during this scene (`f32` bits, `0` = none): kept across positions and packs.
static USER_SPEED: core::sync::atomic::AtomicU32 = core::sync::atomic::AtomicU32::new(0);

fn chosen_speed(stage_default: f32) -> f32 {
    match USER_SPEED.load(Ordering::Relaxed) {
        0 => stage_default,
        bits => f32::from_bits(bits),
    }
}

fn apply_scene_nudge(dxyz_world: Vec3, dyaw: f32, reset: bool, immediate_move: bool) -> bool {
    let Some((new_anchor, new_yaw, off, yaw_off)) = skeleton::nudge_scene(dxyz_world, dyaw, reset) else {
        return false;
    };
    camera::update_anchor(new_anchor, new_yaw);
    if let Ok(mut s) = SESSION.lock() {
        if s.active {
            s.anchor = new_anchor;
            s.anchor_yaw = new_yaw;
        }
    }
    for i in 0..3 {
        if let Some((ped, pos, wyaw)) = skeleton::actor_world_transform(i) {
            if immediate_move {
                undress::request_move_actor(ped, pos, wyaw);
            } else {
                undress::update_locked_target(ped, pos, wyaw);
            }
        }
    }
    if reset {
        tracing::info!("intimacy: scene position reset to ({:.2}, {:.2}, {:.2}), yaw={:.2}", new_anchor.x, new_anchor.y, new_anchor.z, new_yaw);
    } else if immediate_move {
        tracing::info!(
            "intimacy: scene offset = ({:+.2}, {:+.2}, {:+.2}), yaw={:+.1}deg",
            off.x,
            off.y,
            off.z,
            yaw_off.to_degrees()
        );
    }
    true
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum OutfitChoice {
    Auto,
    /// Mandy wears her exact bikini (`0x662d_9bf7` + `0x191c_995c`); Jason strips completely (shirt + pants off).
    MandyBikini,
    /// Both actors strip completely nude.
    FullNude,
}

static SCENE_ACTIVE: AtomicBool = AtomicBool::new(false);
/// Post-press delay after tapping the End Scene combination before stopping the animation.
const USER_EXIT_DELAY_MS: u64 = 500;
static PENDING_USER_EXIT_AT_MS: AtomicU64 = AtomicU64::new(0);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PendingExitStep {
    Idle,
    Armed { exit_at_ms: u64 },
    Waiting,
    Fire,
}

/// Advances the post-press delayed scene exit countdown:
/// - When idle (`pending_exit_at_ms == 0`) and `exit_pressed` is true, arms a `USER_EXIT_DELAY_MS`
///   countdown (`500 ms`).
/// - While armed, ignores duplicate exit presses and returns `Fire` once `now_ms >= pending_exit_at_ms`.
#[inline]
fn step_pending_user_exit(now_ms: u64, pending_exit_at_ms: u64, exit_pressed: bool) -> PendingExitStep {
    if pending_exit_at_ms != 0 {
        if now_ms >= pending_exit_at_ms {
            PendingExitStep::Fire
        } else {
            PendingExitStep::Waiting
        }
    } else if exit_pressed {
        PendingExitStep::Armed {
            exit_at_ms: now_ms.saturating_add(USER_EXIT_DELAY_MS).max(1),
        }
    } else {
        PendingExitStep::Idle
    }
}

pub(crate) fn is_enabled() -> bool {
    ENABLED.load(Ordering::Relaxed)
}

pub(crate) fn is_scene_active() -> bool {
    SCENE_ACTIVE.load(Ordering::Acquire)
}

pub(crate) fn is_post_exit_weapon_guard_active() -> bool {
    POST_EXIT_LB_WAIT_RELEASE.load(Ordering::Acquire)
        || now_ms() < POST_EXIT_WEAPON_GUARD_UNTIL_MS.load(Ordering::Acquire)
}

/// Runs on the script thread (under `RVA_NATIVES_LOCK`) from `undress::script_frame()`.
pub(crate) fn tick_script_holster(now: u64) {
    let left = HOLSTER_CALLS_LEFT.load(Ordering::Acquire);
    if left == 0 {
        return;
    }
    let next_at = HOLSTER_NEXT_AT_MS.load(Ordering::Acquire);
    if now < next_at {
        return;
    }
    let ped = HOLSTER_PED_PTR.load(Ordering::Acquire);
    if ped != 0 && is_ped_live(ped) {
        rva::holster_ped_weapon(ped);
    }
    let rem = left.saturating_sub(1);
    HOLSTER_CALLS_LEFT.store(rem, Ordering::Release);
    if rem > 0 {
        HOLSTER_NEXT_AT_MS.store(now.saturating_add(180), Ordering::Release);
    } else {
        HOLSTER_PED_PTR.store(0, Ordering::Release);
    }
}

pub(crate) fn is_kbm_input_active() -> bool {
    ACTIVE_INPUT_KBM.load(Ordering::Relaxed)
}

struct SceneSession {
    outfits: outfit::Controls,
    guests: Option<bootycall::SceneGuests>,
    active: bool,
    from_mandy_sink: bool,
    bikini_mode: bool,
    player_is_actor1: bool,
    anchor_filter: Option<&'static str>,
    car_exit: Option<((Vec3, f32), (Vec3, f32))>,
    locked_vehicle: Option<usize>,
    car_constraint: Option<furniture::CarSceneConstraint>,
    actor0: usize,
    actor1: usize,
    anchor: Vec3,
    anchor_yaw: f32,
    pack_idx: usize,
    stage_idx: usize,
    climax_clip_active: bool,
    speed: f32,
    strip_level: StripLevel,
}

static SESSION: Mutex<SceneSession> = Mutex::new(SceneSession {
    outfits: outfit::Controls::new(),
    guests: None,
    active: false,
    from_mandy_sink: false,
    bikini_mode: false,
    player_is_actor1: false,
    anchor_filter: None,
    car_exit: None,
    locked_vehicle: None,
    car_constraint: None,
    actor0: 0,
    actor1: 0,
    anchor: Vec3::ZERO,
    anchor_yaw: 0.0,
    pack_idx: 0,
    stage_idx: 0,
    climax_clip_active: false,
    speed: 1.0,
    strip_level: StripLevel::None,
});

/// Role-decoupled pairing for VISF scenes:
/// - **Jason + Female Partner:** `actor0 = Jason (mr1)`, `actor1 = Partner (fr1)`, `player_is_actor1 = false`.
/// - **Lucia + Male Partner:** `actor0 = Partner (mr1)`, `actor1 = Lucia (fr1)`, `player_is_actor1 = true`.
/// Keeping `actor0 = mr1` and `actor1 = fr1` preserves all 89 existing `.panim` clips, furniture/car/wall
/// anchors, Lucia's breast/butt physics + VICBBE body morphs + `lucia_01`/`lucia_02` VOFX moans, and
/// male erection posing on the male partner!
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct SceneRoles {
    actor0: usize,
    actor1: usize,
    player_is_actor1: bool,
}

#[inline]
fn resolve_scene_roles_for(player: usize, partner: usize, player_is_lucia: bool) -> SceneRoles {
    if player_is_lucia {
        SceneRoles { actor0: partner, actor1: player, player_is_actor1: true }
    } else {
        SceneRoles { actor0: player, actor1: partner, player_is_actor1: false }
    }
}

#[inline]
fn resolve_scene_roles(player: usize, partner: usize) -> SceneRoles {
    resolve_scene_roles_for(player, partner, rva::is_lucia_ped(player))
}

struct KeyLatch {
    prev: [bool; 256],
    cur: [bool; 256],
    stuck: [bool; 256],
    seeded: bool,
    wheel: i32,
}

impl KeyLatch {
    const fn new() -> Self {
        Self {
            prev: [false; 256],
            cur: [false; 256],
            stuck: [false; 256],
            seeded: false,
            wheel: 0,
        }
    }

    fn clear(&mut self) {
        self.prev = [false; 256];
        self.cur = [false; 256];
        self.wheel = 0;
    }

    /// Snapshots Win32 keyboard + mouse button state once per frame (mirroring `PadState::poll`),
    /// so multiple actions sharing a modifier or key read consistent, idempotent edges.
    /// Any VK already held on the very first foreground poll (e.g. a stuck overlay/PTT hotkey
    /// like `0x7B`/F12) is masked until physically released so it never suppresses DualSense
    /// `ioPad` polling or forces `ACTIVE_INPUT_KBM = true`.
    fn poll_frame(&mut self, wheel_delta: i32) {
        self.prev = self.cur;
        self.wheel = wheel_delta;
        self.cur[0] = false;
        let first_seed = !self.seeded;
        let mut newly_stuck: Vec<String> = Vec::new();
        for vk in 1..=254usize {
            let down = unsafe { (GetAsyncKeyState(vk as i32) as u16 & 0x8000) != 0 };
            if first_seed {
                if down {
                    self.stuck[vk] = true;
                    newly_stuck.push(format!("{vk:#04x}"));
                }
                self.cur[vk] = false;
            } else if self.stuck[vk] {
                if !down {
                    self.stuck[vk] = false;
                }
                self.cur[vk] = false;
            } else {
                self.cur[vk] = down;
            }
        }
        if first_seed {
            self.seeded = true;
            if !newly_stuck.is_empty() {
                tracing::info!(
                    "intimacy: masking stuck startup VK(s) [{}] until released so DualSense ioPad is not suppressed",
                    newly_stuck.join(", ")
                );
            }
        }
        self.cur[255] = false;
    }

    #[inline]
    fn held(&self, vk: i32) -> bool {
        if vk <= 0 || vk > 254 {
            return false;
        }
        self.cur[vk as usize]
    }

    #[inline]
    fn prev_held(&self, vk: i32) -> bool {
        if vk <= 0 || vk > 254 {
            return false;
        }
        self.prev[vk as usize]
    }

    #[inline]
    fn pressed(&self, vk: i32) -> bool {
        if vk == keybinds::VK_WHEEL_UP {
            return self.wheel > 0;
        }
        if vk == keybinds::VK_WHEEL_DOWN {
            return self.wheel < 0;
        }
        self.held(vk) && !self.prev_held(vk)
    }

    /// Modifier-aware KB+M chord rising-edge check (exact mirror of `PadState::bind_pressed_ex`):
    /// - 2-input combo (`modifier != 0`): fires on rising edge when BOTH are held (or on wheel tick while modifier is held).
    /// - Singular key/mouse/wheel (`modifier == 0`): fires ONLY when no colliding modifier in `exclude_mods` is held.
    #[inline]
    fn chord_pressed_ex(&self, chord: keybinds::KeyChord, exclude_mods: &[i32]) -> bool {
        if chord.is_none() {
            return false;
        }
        if chord.is_wheel() {
            let fired = (chord.key == keybinds::VK_WHEEL_UP && self.wheel > 0)
                || (chord.key == keybinds::VK_WHEEL_DOWN && self.wheel < 0);
            if !fired {
                return false;
            }
            if chord.modifier != 0 {
                return self.held(chord.modifier);
            }
            return !exclude_mods.iter().any(|&m| m != 0 && self.held(m));
        }
        if chord.modifier != 0 {
            let now_both = self.held(chord.modifier) && self.held(chord.key);
            let prev_both = self.prev_held(chord.modifier) && self.prev_held(chord.key);
            now_both && !prev_both
        } else {
            let excluded = exclude_mods.iter().any(|&m| m != 0 && m != chord.key && self.held(m));
            !excluded && self.held(chord.key) && !self.prev_held(chord.key)
        }
    }

    #[inline]
    fn chord_held(&self, chord: keybinds::KeyChord) -> bool {
        if chord.is_none() || chord.is_wheel() {
            return false;
        }
        if chord.modifier != 0 {
            self.held(chord.modifier) && self.held(chord.key)
        } else {
            self.held(chord.key)
        }
    }

    #[inline]
    fn action_pressed_ex(&self, b: &keybinds::Bindings, a: keybinds::Action, exclude_mods: &[i32]) -> bool {
        let kp = b.get(a);
        self.chord_pressed_ex(kp.0, exclude_mods) || self.chord_pressed_ex(kp.1, exclude_mods)
    }

    #[inline]
    fn any_vk_held(&self, vks: &[i32]) -> bool {
        vks.iter().any(|&vk| vk != 0 && self.held(vk))
    }

    #[inline]
    fn prev_any_vk_held(&self, vks: &[i32]) -> bool {
        vks.iter().any(|&vk| vk != 0 && self.prev_held(vk))
    }

    #[inline]
    fn action_held(&self, b: &keybinds::Bindings, a: keybinds::Action) -> bool {
        let kp = b.get(a);
        self.chord_held(kp.0) || self.chord_held(kp.1)
    }

    /// True if any physical keyboard key, mouse button (`LMB..Mouse5`), or scroll wheel is active.
    /// Excludes `F12..F24` (`0x7B..=0x87`) because those are commonly bound to system/overlay/PTT
    /// tools and are never Vodka gameplay inputs.
    fn any_keyboard_key_held(&self) -> bool {
        if self.wheel != 0 {
            return true;
        }
        const RANGES: &[(i32, i32)] = &[
            (0x01, 0x02), // LMB, RMB
            (0x04, 0x06), // MMB, Mouse4, Mouse5
            (0x08, 0x09), // Backspace, Tab
            (0x0D, 0x0D), // Enter
            (0x10, 0x12), // Shift, Ctrl, Alt
            (0x1B, 0x1B), // Esc
            (0x20, 0x2E), // Space, PageUp/Down, End, Home, Arrows, Ins, Del
            (0x30, 0x39), // 0..9
            (0x41, 0x5A), // A..Z
            (0x60, 0x6F), // Numpad
            (0x70, 0x7A), // F1..F11 (F12..F24 excluded: overlay/screenshot/PTT keys)
            (0xBA, 0xC0), // OEM ; = , - . / `
            (0xDB, 0xDF), // OEM [ \ ] '
        ];
        for &(lo, hi) in RANGES {
            for vk in lo..=hi {
                if self.held(vk) {
                    return true;
                }
            }
        }
        false
    }

    /// True if any physical keyboard key, mouse button (`LMB..Mouse5`), or scroll wheel had a
    /// rising edge on this frame. Used to flip `ACTIVE_INPUT_KBM` without letting a continuously
    /// held key permanently lock out controller mode.
    fn any_keyboard_key_pressed(&self) -> bool {
        if self.wheel != 0 {
            return true;
        }
        const RANGES: &[(i32, i32)] = &[
            (0x01, 0x02),
            (0x04, 0x06),
            (0x08, 0x09),
            (0x0D, 0x0D),
            (0x10, 0x12),
            (0x1B, 0x1B),
            (0x20, 0x2E),
            (0x30, 0x39),
            (0x41, 0x5A),
            (0x60, 0x6F),
            (0x70, 0x7A),
            (0xBA, 0xC0),
            (0xDB, 0xDF),
        ];
        for &(lo, hi) in RANGES {
            for vk in lo..=hi {
                if self.held(vk) && !self.prev_held(vk) {
                    return true;
                }
            }
        }
        false
    }

    #[cfg(test)]
    fn from_test_state(prev_vks: &[i32], cur_vks: &[i32], wheel: i32) -> Self {
        let mut s = Self::new();
        for &vk in prev_vks {
            if (1..=254).contains(&vk) {
                s.prev[vk as usize] = true;
            }
        }
        for &vk in cur_vks {
            if (1..=254).contains(&vk) {
                s.cur[vk as usize] = true;
            }
        }
        s.wheel = wheel;
        s
    }
}

/// True ONLY when a physical keyboard key is actively driving the native `CUiPrompt` (and NOT during
/// or right after a controller button press/release, preventing bare `Y`/`X` release-frame lag from
/// ever taking the keyboard prompt fallback).
#[inline]
fn is_kb_prompt_active(
    now_ms: u64,
    pad_now: bool,
    pad_prev: bool,
    last_pad_ms: u64,
    kb_now: bool,
    last_kb_ms: u64,
) -> bool {
    if pad_now || pad_prev {
        return false;
    }
    if last_pad_ms != 0 && now_ms.saturating_sub(last_pad_ms) < 200 {
        return false;
    }
    kb_now || (last_kb_ms != 0 && now_ms.saturating_sub(last_kb_ms) <= 150)
}

/// Suppresses `ioPad` polling while foreground keyboard/mouse keys are held (plus an 80 ms
/// release tail) so Vodka's `bindings.ini` KB+M -> GameInput synthesis never double-fires
/// controller binds or flips `ACTIVE_INPUT_KBM` while using KB+M.
#[inline]
fn should_suppress_iopad(foreground: bool, kb_any: bool, now_ms: u64, last_kb_ms: u64) -> bool {
    foreground && (kb_any || (last_kb_ms != 0 && now_ms.saturating_sub(last_kb_ms) < 80))
}

/// Decides whether the game's native `CUiPrompt` trigger for a crib slot (`0` = Spend Time, `1` = Send Home)
/// should be accepted on this frame:
/// - On keyboard (`kb_active`), allow native default `[F]`/`[Space]` only when that slot has no custom KB key.
/// - On controller with a 2-button combo (`pad_bind.modifier != 0`), allow native `CUiPrompt` ONLY when
///   `slot_pad_matched` is true (so `CUiPrompt::m_controls` holds BOTH controls and `eval_slot_down` requires
///   both simultaneously). When the modifier was stripped to keep both prompts in disjoint `CPromptSystem`
///   buckets (`slot_pad_matched == false`), return `false` so bare `Y`/`X` NEVER fires and XInput handles the combo.
/// - On controller with a singular bind (`PadBind::NONE` default or custom singular button like `Y`/`X`),
///   keep it 100% enabled unless a colliding combo modifier from the other crib prompt is currently held
///   (or was held on the previous frame), preventing any double-trigger or 1-frame release-lag leak.
#[inline]
fn should_allow_native_crib_slot(
    kb_active: bool,
    kb_custom: bool,
    pad_bind: keybinds::PadBind,
    default_pad_btn: u32,
    slot_pad_matched: bool,
    crib_mods: u32,
    pad: &gamepad::PadState,
    crib_kb_mods: &[i32],
    keys: &KeyLatch,
) -> bool {
    if kb_active {
        if kb_custom {
            return false;
        }
        return !(keys.any_vk_held(crib_kb_mods) || keys.prev_any_vk_held(crib_kb_mods));
    }
    if pad_bind.modifier != 0 {
        return slot_pad_matched;
    }
    let matched = pad_bind == keybinds::PadBind::NONE || slot_pad_matched;
    if !matched {
        return false;
    }
    let eff_btn = if pad_bind == keybinds::PadBind::NONE { default_pad_btn } else { pad_bind.button };
    let colliding_mods = crib_mods & !eff_btn;
    !(pad.any_held(colliding_mods) || pad.prev_any_held(colliding_mods))
}

/// Continuous hold duration (ms) required on `Triangle / Y` while `L2 / LT` is held to trigger
/// on-foot Spend Time (`slot[0]`) and Bed/Couch/Chair/Table/Counter/Wall (`slot[3]`) prompts.
const INTERACT_HOLD_MS: u64 = 450;

/// Live controller `L2 / LT` hold flag used by `bootycall.rs` to keep on-foot intimacy prompts
/// completely hidden until the player holds Left Trigger (`L2 / LT`), matching native ped talk prompts.
static LT_INTERACT_HELD: AtomicBool = AtomicBool::new(false);

#[inline]
pub(crate) fn lt_interact_held() -> bool {
    LT_INTERACT_HELD.load(Ordering::Acquire)
}

/// Requires releasing the combo once after appearing, then holding both buttons continuously for
/// `hold_ms`, firing exactly once per hold.
struct HoldGate {
    started_ms: u64,
    armed_release: bool,
}

impl HoldGate {
    const fn new() -> Self {
        Self { started_ms: 0, armed_release: false }
    }

    fn reset(&mut self) {
        self.started_ms = 0;
        self.armed_release = false;
    }

    fn step(&mut self, now_ms: u64, both_held: bool, hold_ms: u64) -> bool {
        if !self.armed_release {
            if !both_held {
                self.armed_release = true;
            }
            self.started_ms = 0;
            return false;
        }
        if !both_held {
            self.started_ms = 0;
            return false;
        }
        if self.started_ms == 0 {
            self.started_ms = now_ms.max(1);
            return false;
        }
        if now_ms.saturating_sub(self.started_ms) >= hold_ms {
            self.started_ms = 0;
            self.armed_release = false;
            return true;
        }
        false
    }
}

static KEYS: Mutex<KeyLatch> = Mutex::new(KeyLatch::new());
static PAD: Mutex<gamepad::PadState> = Mutex::new(gamepad::PadState::new());
static CRIB_HOLD_GATE: Mutex<HoldGate> = Mutex::new(HoldGate::new());
static FURN_HOLD_GATE: Mutex<HoldGate> = Mutex::new(HoldGate::new());

pub(crate) fn now_ms() -> u64 {
    START_INSTANT.get_or_init(Instant::now).elapsed().as_millis() as u64
}

fn game_is_foreground() -> bool {
    unsafe {
        let hwnd = GetForegroundWindow();
        if hwnd.is_null() {
            return false;
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, &mut pid);
        pid == GetCurrentProcessId()
    }
}

fn packs() -> &'static Mutex<Vec<AnimPack>> {
    PACKS.get_or_init(|| Mutex::new(pack::load_all_packs()))
}

fn climax_pack() -> Option<&'static AnimPack> {
    CLIMAX_PACK.get_or_init(pack::load_climax_pack).as_ref()
}

/// Returns true if `pack` belongs to the active anchor filter.
/// - `Some("bed" | "couch" | "chair" | "table")`: strictly matches `pack.anchor_type`.
/// - `None` (free-standing `Spend Time With <Name>` / `F7` / `F8`): matches general/bed packs (`"bed"` or empty)
///   so furniture-specific couch/chair/table poses never play on an empty floor.
#[inline]
fn pack_matches_anchor(pack: &AnimPack, anchor_filter: Option<&str>) -> bool {
    let location_matches = match anchor_filter {
        Some(want) => pack.anchor_type.eq_ignore_ascii_case(want),
        None => pack.anchor_type.is_empty() || pack.anchor_type.eq_ignore_ascii_case("bed"),
    };
    location_matches && !pack.stages.is_empty() && pack.stages.iter().all(|stage| {
        pack::check_cast(anchor_filter.unwrap_or("bed"), &stage.clip.actors)
    })
}

// Derive the playlist from the confirmed roster, including on stage and pack
// changes. A missing/stale anchor must never turn a trio into a normal scene.
fn roster_matches(trio: Option<&str>, requested: Option<&str>) -> bool {
    match trio {
        Some(required @ ("trio_mff" | "trio_mmf" | "trio_fff")) => requested == Some(required),
        Some(_) => false,
        None => !requested.is_some_and(|a| a.starts_with("trio_")),
    }
}

static PACK_MANUALLY_SELECTED: AtomicBool = AtomicBool::new(false);

fn select_matching_pack_index(
    packs: &[AnimPack],
    preferred: usize,
    anchor_filter: Option<&str>,
    prefer_lucia: bool,
    manual_pack: bool,
) -> Option<usize> {
    if manual_pack
        && packs
            .get(preferred)
            .is_some_and(|p| pack_matches_anchor(p, anchor_filter))
    {
        return Some(preferred);
    }
    if prefer_lucia {
        if let Some(idx) = packs
            .iter()
            .position(|p| pack_matches_anchor(p, anchor_filter) && p.id.starts_with("lucia_"))
        {
            return Some(idx);
        }
    }
    if packs
        .get(preferred)
        .is_some_and(|p| pack_matches_anchor(p, anchor_filter))
    {
        return Some(preferred);
    }
    packs.iter().position(|p| pack_matches_anchor(p, anchor_filter))
}

/// Pure helper advancing `delta` (`+1` or `-1`) across ALL packs matching `anchor_filter`,
/// seamlessly stepping into the next/previous matching pack when crossing stage boundaries.
/// Returns `(new_pack_idx, new_stage_idx, pack_pos_1based, matching_pack_total)`.
fn step_stage_across_packs(
    packs: &[AnimPack],
    cur_pack: usize,
    cur_stage: usize,
    anchor_filter: Option<&str>,
    delta: isize,
) -> Option<(usize, usize, usize, usize)> {
    let matching: Vec<usize> = packs
        .iter()
        .enumerate()
        .filter_map(|(i, p)| pack_matches_anchor(p, anchor_filter).then_some(i))
        .collect();
    if matching.is_empty() {
        return None;
    }
    let mpos = matching.iter().position(|&i| i == cur_pack)?;
    let actual_pack = matching[mpos];
    let n = packs[actual_pack].stages.len();
    let raw = cur_stage as isize + delta;
    if raw >= 0 && (raw as usize) < n {
        return Some((actual_pack, raw as usize, mpos + 1, matching.len()));
    }
    if matching.len() == 1 {
        let wrapped = raw.rem_euclid(n as isize) as usize;
        return Some((actual_pack, wrapped, 1, 1));
    }
    if raw >= n as isize {
        let next_mpos = (mpos + 1) % matching.len();
        let next_pack = matching[next_mpos];
        Some((next_pack, 0, next_mpos + 1, matching.len()))
    } else {
        let prev_mpos = (mpos + matching.len() - 1) % matching.len();
        let prev_pack = matching[prev_mpos];
        let last_stage = packs[prev_pack].stages.len().saturating_sub(1);
        Some((prev_pack, last_stage, prev_mpos + 1, matching.len()))
    }
}

#[allow(clippy::too_many_arguments)]
fn start_scene(
    guests: Option<bootycall::SceneGuests>,
    actor0: usize,
    actor1: usize,
    player_is_actor1: bool,
    anchor: Vec3,
    anchor_yaw: f32,
    from_mandy_sink: bool,
    outfit_choice: OutfitChoice,
    anchor_filter: Option<&'static str>,
    car_exit: Option<((Vec3, f32), (Vec3, f32))>,
    lock_veh: Option<usize>,
    car_constraint: Option<furniture::CarSceneConstraint>,
) -> bool {
    let anchor_filter = if guests.is_none() && player_is_actor1 && bootycall::is_female_guest(actor0) {
        if !matches!(anchor_filter, None | Some("bed")) || lock_veh.is_some() { return false; }
        Some("pair_ff")
    } else {
        anchor_filter
    };
    if (anchor_filter == Some("pair_ff") && !live_female_pair(actor0, actor1))
        || !roster_matches(guests.map(|g| g.anchor), anchor_filter) {
        tracing::warn!("intimacy: rejected mismatched starting roster {anchor_filter:?}");
        return false;
    };
    let preferred_pack = SELECTED_PACK.load(Ordering::Relaxed);
    let manual_pack = PACK_MANUALLY_SELECTED.load(Ordering::Relaxed);
    let (
        pack_idx,
        pack_name,
        first_person_pack,
        stage_id,
        stage_label,
        stage_total,
        fps,
        fc,
        looping,
        speed,
        strip,
        penis_bend_deg,
        oral_mouth_open,
        oral_role,
        contact_mode,
        depth_limit_m,
        baked_alignment,
        clips,
    ) = {
        let Ok(guard) = packs().lock() else { return false };
        let Some(resolved_idx) =
            select_matching_pack_index(&guard, preferred_pack, anchor_filter, player_is_actor1, manual_pack)
        else {
            let hint = pack::expected_packs_dir_hint();
            if let Some(want) = anchor_filter {
                tracing::error!(
                    "intimacy: cannot start '{want}' furniture scene — 0 matching .panim packs loaded! Expected packs in '{}'",
                    hint.display()
                );
                native_ui::dismiss_kitchen_choice_modal();
                undress::request_toast(
                    "VISF - MISSING PACK",
                    &format!("No '{want}' furniture animation pack found in mods\\intimacy\\packs\\!"),
                    6.0,
                );
            } else {
                tracing::error!(
                    "intimacy: cannot start scene — 0 .panim animation packs loaded! Expected packs in '{}'",
                    hint.display()
                );
                native_ui::dismiss_kitchen_choice_modal();
                mandy_sink::release_modal_pause_token();
                undress::request_toast(
                    "VISF - MISSING PACKS",
                    "Animation packs not found! Extract mods\\intimacy\\packs\\ into your LARP folder or reinstall via BBC Mod Manager.",
                    8.0,
                );
            }
            return false;
        };
        let p = &guard[resolved_idx];
        let stage = &p.stages[0];
        (
            resolved_idx,
            p.name.clone(),
            p.first_person_pack,
            stage.id.clone(),
            stage.label.clone(),
            p.stages.len(),
            stage.clip.fps,
            stage.clip.frame_count,
            stage.clip.looping,
            stage.default_speed,
            stage.strip,
            stage.penis_bend_deg,
            stage.oral_mouth_open,
            stage.oral_role,
            stage.contact_mode,
            stage.depth_limit_m,
            stage.baked_alignment,
            stage.clip.actors.clone(),
        )
    };
    SELECTED_PACK.store(pack_idx, Ordering::Relaxed);

    // Capture pre-teleport positions & headings BEFORE binding the skeleton so Pipework returns
    // Mandy to her counter mark and free-standing scenes restore mutually separated exit positions.
    let jason_pre_pos = entity_world_pos(actor0).unwrap_or(anchor);
    let jason_pre_yaw = entity_yaw(actor0);
    let mandy_pre_pos = entity_world_pos(actor1).unwrap_or(anchor);
    let mandy_pre_yaw = entity_yaw(actor1);

    // Capture all three exit transforms before any pose or lock can move a guest.
    let third_exit = if let Some(g) = guests {
        if !g.live() || anchor_filter != Some(g.anchor) || clips.len() != 3
            || (actor0, actor1) != if player_is_actor1 { (g.first.ped, g.player) } else { (g.player, g.first.ped) } {
            return false;
        }
        let Some(pos) = entity_world_pos(g.second.ped) else { return false };
        Some((pos, entity_yaw(g.second.ped)))
    } else {
        if clips.len() != 2 { return false; }
        None
    };
    let peds = [actor0, actor1, guests.map_or(0, |g| g.second.ped)];
    if !skeleton::set_stage(
        &stage_id,
        anchor,
        anchor_yaw,
        &peds[..clips.len()],
        fps,
        fc,
        looping,
        &clips,
        penis_bend_deg,
        oral_mouth_open,
        oral_role,
        contact_mode,
        depth_limit_m,
        baked_alignment,
        car_constraint,
        false,
    ) {
        tracing::warn!("intimacy: failed to bind skeletons for actor0={actor0:#x}, actor1={actor1:#x}");
        return false;
    }

    // Only hide nearby handheld mission props (Mandy's cigar box) during the Pipework sink scene —
    // NEVER hide crib furniture props (beds, couches, chairs, tables, counters) during free-roam scenes!
    if from_mandy_sink {
        undress::request_hide_nearby_props(mandy_pre_pos, anchor);
    }

    // Lock both actors cleanly on the script thread: clear stale AI tasks (on free-roam scenes),
    // disable capsule collision, teleport both peds to their exact shared anchor transform, and freeze solid.
    // Record grounded, mutually separated exit spots (`car_exit`) so `stop_scene` steps both peds cleanly
    // clear of walls, furniture, and vehicles BEFORE re-enabling collision.
    let (_, pos0, yaw0) = skeleton::actor_world_transform(0).unwrap_or((actor0, anchor, anchor_yaw));
    let (_, pos1, yaw1) = skeleton::actor_world_transform(1).unwrap_or((actor1, anchor, anchor_yaw));
    let (restore_a0, restore_a1) = if guests.is_some() {
        // All guests already have individual standing locations before a trio.
        (Some((jason_pre_pos, jason_pre_yaw)), Some((mandy_pre_pos, mandy_pre_yaw)))
    } else if let Some((e0, e1)) = car_exit {
        // `car_exit` is ordered `(player_exit, companion_exit)`; keep each actor paired with its own exit spot!
        if player_is_actor1 { (Some(e1), Some(e0)) } else { (Some(e0), Some(e1)) }
    } else if from_mandy_sink {
        (None, Some((mandy_pre_pos, mandy_pre_yaw)))
    } else {
        // Free-standing scene: step actors at least 0.90 m apart on exit so ped capsules never overlap.
        let sep_a1 = if jason_pre_pos.dist_2d(mandy_pre_pos) >= 0.85 {
            (mandy_pre_pos, mandy_pre_yaw)
        } else {
            let (sy, cy) = jason_pre_yaw.sin_cos();
            let right = Vec3::new(cy, sy, 0.0);
            (jason_pre_pos.add(right.scale(0.95)), jason_pre_yaw)
        };
        (Some((jason_pre_pos, jason_pre_yaw)), Some(sep_a1))
    };
    let third_lock = if let Some(pre) = third_exit {
        let Some((ped, pos, yaw)) = skeleton::actor_world_transform(2) else {
            skeleton::clear();
            return false;
        };
        Some((ped, pos, yaw, pre))
    } else { None };
    undress::request_lock_actors(
        actor0,
        pos0,
        yaw0,
        actor1,
        pos1,
        yaw1,
        restore_a0,
        restore_a1,
        third_lock,
        !from_mandy_sink,
    );
    if let Some(veh) = lock_veh {
        undress::request_lock_vehicle(veh);
    }

    let companion_name = bootycall::active_companion_name();
    if player_is_actor1 {
        let male_pov = format!("{companion_name} POV");
        camera::set_pov_labels(&male_pov, "Lucia POV");
    } else {
        let fem_pov = if is_mandy_ped(actor1) {
            "Mandy POV".to_string()
        } else {
            format!("{companion_name} POV")
        };
        camera::set_pov_labels("Jason POV", &fem_pov);
    }
    camera::set_scene(true, anchor, anchor_yaw, actor0, actor1);
    camera::on_pack_stage_changed(first_person_pack, contact_mode, oral_role);
    native_ui::dismiss_kitchen_choice_modal();
    if from_mandy_sink {
        mandy_sink::set_mission_paused(true);
        mandy_sink::set_suppress_reject(true);
    } else if bootycall::active_companion_ped().is_some_and(|p| p == actor0 || p == actor1) {
        bootycall::on_scene_started(guests);
    }

    let first_female = matches!(anchor_filter, Some("trio_fff" | "pair_ff"));
    let (bikini_mode, applied_strip) = match outfit_choice {
        OutfitChoice::MandyBikini => {
            if player_is_actor1 {
                // Lucia + Male Partner ("Have Sex (Keep Outfits)"): keep Lucia's outfit intact and strip
                // male partner's bottoms/underwear only so his shirt/jacket stays on while exposing genitals.
                undress::request_strip(actor0, if first_female { StripLevel::Bikini } else { StripLevel::BottomsOnly }, first_female);
                undress::request_strip(actor1, StripLevel::Bikini, true);
            } else {
                undress::request_strip(actor0, StripLevel::Full, first_female);
                undress::request_strip(actor1, StripLevel::Bikini, true);
            }
            (true, StripLevel::Bikini)
        }
        OutfitChoice::FullNude => {
            undress::request_strip(actor0, StripLevel::Full, first_female);
            undress::request_strip(actor1, StripLevel::Full, true);
            (false, StripLevel::Full)
        }
        OutfitChoice::Auto => {
            let lvl = if AUTO_UNDRESS.load(Ordering::Relaxed) { strip } else { StripLevel::None };
            if lvl != StripLevel::None {
                undress::request_strip(actor0, lvl, first_female);
                undress::request_strip(actor1, lvl, true);
            }
            (false, lvl)
        }
    };
    if let Some(g) = guests {
        if applied_strip != StripLevel::None {
            let level = if bikini_mode && g.second.male { StripLevel::BottomsOnly } else { applied_strip };
            undress::request_strip(g.second.ped, level, !g.second.male);
        }
    }
    undress::sync_pov_hide_upper(actor0, camera::should_hide_actor0_upper_for_pov());

    let speed = chosen_speed(speed);
    SELECTED_STAGE.store(0, Ordering::Relaxed);
    NUDGE_MODE.store(2, Ordering::Relaxed);
    PENDING_USER_EXIT_AT_MS.store(0, Ordering::Release);
    if let Ok(mut imp) = PELVIS_IMPACT.lock() {
        imp.reset();
    }
    LAST_THRUST_RUMBLE_MS.store(0, Ordering::Release);
    // Single script-thread weapon holster on scene entry (under RVA_NATIVES_LOCK).
    HOLSTER_PED_PTR.store(actor0, Ordering::Release);
    HOLSTER_NEXT_AT_MS.store(0, Ordering::Release);
    HOLSTER_CALLS_LEFT.store(1, Ordering::Release);
    SCENE_ACTIVE.store(true, Ordering::Release);
    if let Ok(mut s) = SESSION.lock() {
        *s = SceneSession {
            outfits: outfit::Controls::new(),
            active: true,
            guests,
            from_mandy_sink,
            bikini_mode,
            player_is_actor1,
            anchor_filter,
            car_exit,
            locked_vehicle: lock_veh,
            car_constraint,
            actor0,
            actor1,
            anchor,
            anchor_yaw,
            pack_idx,
            stage_idx: 0,
            climax_clip_active: false,
            speed,
            strip_level: applied_strip,
        };
    }

    let now = now_ms();
    haptics::ensure_started();
    haptics::trigger_scene_start();
    trigger_pad_rumble_fallback(130, 110.0);
    // The first voice bank is male-only. A zero handle disables that bank.
    audio::start_scene_audio(if first_female { 0 } else { actor0 }, actor1, &stage_id, &stage_label, oral_mouth_open, oral_role, speed, now);
    face::start_scene(&stage_id, &stage_label, oral_mouth_open, oral_role, speed, now);
    climax::on_scene_start(contact_mode, oral_role, &stage_id, &stage_label, now);
    DIAG_FOLLOWUP_AT_MS.store(now + 4500, Ordering::Relaxed);
    let outfit_tag = if bikini_mode {
        " [Bikini]"
    } else if applied_strip == StripLevel::Full {
        " [Nude]"
    } else {
        ""
    };
    let anchor_tag = match anchor_filter {
        Some("bed") => "[Bed] ",
        Some("couch") => "[Couch] ",
        Some("chair") => "[Chair] ",
        Some("table") => "[Table] ",
        Some("wall") => "[Wall] ",
        Some("car_front") => "[Front Seat] ",
        Some("car_rear") => "[Backseat] ",
        _ => "",
    };
    let (pack_pos, pack_total) = packs()
        .lock()
        .ok()
        .map(|guard| {
            let matching: Vec<usize> = guard
                .iter()
                .enumerate()
                .filter_map(|(i, p)| pack_matches_anchor(p, anchor_filter).then_some(i))
                .collect();
            let pos = matching.iter().position(|&i| i == pack_idx).map_or(1, |idx| idx + 1);
            (pos, matching.len().max(1))
        })
        .unwrap_or((1, 1));
    let pack_tag = if pack_total > 1 {
        format!("Pack {pack_pos}/{pack_total}: {pack_name} | ")
    } else {
        String::new()
    };
    if guests.is_some() {
        scene_toast("TRIO", &format!("{pack_name} | {stage_label} [1/{stage_total}]"), 4.5);
    } else {
        scene_toast(
            "INTIMACY",
            &format!("{anchor_tag}{pack_tag}{stage_label}{outfit_tag} [1/{stage_total}] | C: climax | [/]: stage | \\/Ins (L1/LB+X/A): pack | L1/LB+Circle/B: exit"),
            6.0,
        );
    }
    tracing::info!(
        "intimacy: scene STARTED — pack='{pack_name}', stage='{stage_label}', outfit={outfit_choice:?}, anchor=({:.2}, {:.2}, {:.2}), yaw={:.2}, is_mandy={}, from_mandy_sink={from_mandy_sink}",
        anchor.x,
        anchor.y,
        anchor.z,
        anchor_yaw,
        is_mandy_ped(actor1),
    );
    skeleton::log_diagnostics("start");
    undress::log_worn_summary("start actor0", actor0);
    undress::log_worn_summary("start actor1", actor1);
    if let Some(g) = guests {
        tracing::info!("intimacy[trio]: started {} with {} and {}, actors={peds:x?}, outfit={applied_strip:?}",
            g.anchor, g.first.name, g.second.name);
        undress::log_worn_summary("start actor2", g.second.ped);
    }
    true
}

// Switching packs in an active scene must preserve the original reset and exit
// locations. Re-running start_scene here would record the moved poses as home.
fn jump_to_pack(
    packs: &[AnimPack], current: usize, anchor: Option<&str>, delta: isize,
) -> Option<(usize, usize, usize, usize)> {
    let edge = if delta > 0 { packs.get(current)?.stages.len().checked_sub(1)? } else { 0 };
    let (next, _, position, total) = step_stage_across_packs(packs, current, edge, anchor, delta)?;
    (next != current).then_some((next, 0, position, total))
}

fn live_female_pair(guest: usize, player: usize) -> bool {
    rva::local_player_ped() == Some(player) && rva::is_ped_live(player)
        && rva::is_lucia_ped(player) && !rva::is_on_mission()
        && bootycall::is_female_guest(guest)
}

fn switch_stage(delta: isize, whole_pack: bool) {
    let (
        guests,
        actor0,
        actor1,
        anchor,
        anchor_yaw,
        pack_idx,
        cur_stage,
        cur_strip,
        bikini_mode,
        anchor_filter,
        car_constraint,
    ) = {
        let Ok(s) = SESSION.lock() else { return };
        if !s.active {
            return;
        }
        (
            s.guests,
            s.actor0,
            s.actor1,
            s.anchor,
            s.anchor_yaw,
            s.pack_idx,
            s.stage_idx,
            s.strip_level,
            s.bikini_mode,
            s.anchor_filter,
            s.car_constraint,
        )
    };

    let (
        new_pack_idx,
        pack_pos,
        pack_total,
        pack_name,
        first_person_pack,
        new_idx,
        stage_total,
        stage_id,
        label,
        fps,
        fc,
        looping,
        speed,
        strip,
        penis_bend_deg,
        oral_mouth_open,
        oral_role,
        contact_mode,
        depth_limit_m,
        baked_alignment,
        clips,
    ) = {
        if (anchor_filter == Some("pair_ff") && !live_female_pair(actor0, actor1))
            || !roster_matches(guests.map(|g| g.anchor), anchor_filter)
        {
            tracing::warn!("intimacy: rejecting stage change for mismatched cast {anchor_filter:?}");
            return;
        };
        let Ok(guard) = packs().lock() else { return };
        let selection = if whole_pack {
            jump_to_pack(&guard, pack_idx, anchor_filter, delta)
        } else {
            step_stage_across_packs(&guard, pack_idx, cur_stage, anchor_filter, delta)
        };
        let Some((next_pack, next_stage, p_pos, p_total)) = selection else {
            return;
        };
        let p = &guard[next_pack];
        let st = &p.stages[next_stage];
        (
            next_pack,
            p_pos,
            p_total,
            p.name.clone(),
            p.first_person_pack,
            next_stage,
            p.stages.len(),
            st.id.clone(),
            st.label.clone(),
            st.clip.fps,
            st.clip.frame_count,
            st.clip.looping,
            st.default_speed,
            st.strip,
            st.penis_bend_deg,
            st.oral_mouth_open,
            st.oral_role,
            st.contact_mode,
            st.depth_limit_m,
            st.baked_alignment,
            st.clip.actors.clone(),
        )
    };

    if clips.len() != 2 + usize::from(guests.is_some()) { return; }
    let peds = [actor0, actor1, guests.map_or(0, |g| g.second.ped)];
    let first_female = matches!(anchor_filter, Some("trio_fff" | "pair_ff"));
    if skeleton::set_stage(
        &stage_id,
        anchor,
        anchor_yaw,
        &peds[..clips.len()],
        fps,
        fc,
        looping,
        &clips,
        penis_bend_deg,
        oral_mouth_open,
        oral_role,
        contact_mode,
        depth_limit_m,
        baked_alignment,
        car_constraint,
        true,
    ) {
        camera::recenter_pov();
        let speed = chosen_speed(speed);
        let crossed_pack = new_pack_idx != pack_idx;
        if whole_pack {
            PACK_MANUALLY_SELECTED.store(true, Ordering::Relaxed);
        }
        if crossed_pack {
            SELECTED_PACK.store(new_pack_idx, Ordering::Relaxed);
        }
        SELECTED_STAGE.store(new_idx, Ordering::Relaxed);
        for i in 0..3 {
            if let Some((ped, pos, yaw)) = skeleton::actor_world_transform(i) {
                undress::update_locked_target(ped, pos, yaw);
            }
        }
        // Never downgrade from Full Nude to Top when seamlessly flowing into another pack's Stage 0.
        let effective_strip = if cur_strip == StripLevel::Full { StripLevel::Full } else { strip };
        let auto_strip = !bikini_mode && !undress::scene::customized()
            && AUTO_UNDRESS.load(Ordering::Relaxed) && effective_strip != StripLevel::None;
        if auto_strip && effective_strip != cur_strip {
            undress::request_strip(actor0, effective_strip, first_female);
            undress::request_strip(actor1, effective_strip, true);
            if let Some(g) = guests {
                undress::request_strip(g.second.ped, effective_strip, !g.second.male);
            }
        }
        camera::on_pack_stage_changed(first_person_pack, contact_mode, oral_role);
        undress::sync_pov_hide_upper(actor0, camera::should_hide_actor0_upper_for_pov());
        if let Ok(mut s) = SESSION.lock() {
            s.pack_idx = new_pack_idx;
            s.stage_idx = new_idx;
            s.climax_clip_active = false;
            s.speed = speed;
            if auto_strip {
                s.strip_level = effective_strip;
            }
        }
        let toast_body = if guests.is_some() {
            format!("{pack_name} | {label} [{}/{stage_total}]", new_idx + 1)
        } else if crossed_pack && pack_total > 1 {
            format!("{pack_name} (Pack {pack_pos}/{pack_total}) — {label} [{}/{stage_total}]", new_idx + 1)
        } else if pack_total > 1 {
            format!("{label} [{}/{stage_total}] (Pack {pack_pos}/{pack_total})", new_idx + 1)
        } else {
            format!("{label} [{}/{stage_total}]", new_idx + 1)
        };
        scene_toast("INTIMACY", &toast_body, if crossed_pack { 4.5 } else { 3.5 });
        let now = now_ms();
        haptics::trigger_stage_pulse();
        trigger_pad_rumble_fallback(75, 95.0);
        audio::update_stage(&stage_id, &label, oral_mouth_open, oral_role, speed, now);
        face::update_stage(&stage_id, &label, oral_mouth_open, oral_role, speed, now);
        climax::on_stage_change(contact_mode, oral_role, &stage_id, &label, now);
        if crossed_pack {
            tracing::info!(
                "intimacy: seamlessly advanced to pack #{new_pack_idx} '{pack_name}' ({pack_pos}/{pack_total}) stage #{new_idx} '{label}' (speed={speed:.2}x, mouth_open={oral_mouth_open:.2}, oral_role={oral_role:?})"
            );
        } else {
            tracing::info!(
                "intimacy: switched to stage #{new_idx} '{label}' (speed={speed:.2}x, mouth_open={oral_mouth_open:.2}, oral_role={oral_role:?})"
            );
        }
    }
}

/// Smoothly blends the active couple into the best position-matched authored Skyrim OStim
/// climax `.panim` animation from `mods/intimacy/climax/` (skipping constrained car cabins).
fn activate_climax_body_clip(now: u64) {
    let Some(cpack) = climax_pack() else { return };
    let (actor0, actor1, anchor, anchor_yaw, pack_idx, stage_idx, speed, anchor_filter, car_constraint) = {
        let Ok(s) = SESSION.lock() else { return };
        if !s.active || s.guests.is_some() || s.anchor_filter == Some("pair_ff") {
            return;
        }
        (
            s.actor0,
            s.actor1,
            s.anchor,
            s.anchor_yaw,
            s.pack_idx,
            s.stage_idx,
            s.speed,
            s.anchor_filter,
            s.car_constraint,
        )
    };
    let (key, stage_id, stage_label, contact_mode, oral_role, open, bend, depth) = {
        let Ok(guard) = packs().lock() else { return };
        let Some(pack) = guard.get(pack_idx) else { return };
        let Some(st) = pack.stages.get(stage_idx) else { return };
        // No matching authored finale exists for the expansion. Retain its cast and loop.
        if !st.uses_paired_finish() { return; }
        (
            format!("{}__{}", pack.id, st.id), st.id.clone(), st.label.clone(),
            st.contact_mode, st.oral_role, st.oral_mouth_open, st.penis_bend_deg, st.depth_limit_m,
        )
    };
    let Some(default_id) = climax::select_climax_clip_id(
        anchor_filter, contact_mode, oral_role, &stage_id, &stage_label,
    ) else { return };
    let cst = if let Some(exact) = cpack.stages.iter().find(|st| st.id == key) {
        exact
    } else {
        tracing::warn!("intimacy[climax]: no matched clip for {key}, using legacy {default_id}");
        let Some(legacy) = cpack.stages.iter().find(|st| st.id == default_id) else { return };
        legacy
    };
    if cst.clip.actors.len() != 2 || cst.clip.frame_count < 2 || cst.clip.fps <= 0.0 {
        tracing::warn!("intimacy[climax]: rejected invalid clip {}", cst.id);
        return;
    }
    let (live_anchor, live_yaw) = skeleton::current_scene_anchor().unwrap_or((anchor, anchor_yaw));
    if skeleton::set_stage(
        &stage_id,
        live_anchor,
        live_yaw,
        &[actor0, actor1],
        cst.clip.fps,
        cst.clip.frame_count,
        false,
        &cst.clip.actors,
        bend,
        open,
        oral_role,
        contact_mode,
        depth,
        cst.baked_alignment,
        car_constraint,
        true,
    ) {
        if let Ok(mut s) = SESSION.lock() {
            if s.active {
                s.climax_clip_active = true;
            }
        }
        if let Some((ped0, pos0, yaw0)) = skeleton::actor_world_transform(0) {
            undress::update_locked_target(ped0, pos0, yaw0);
        }
        if let Some((ped1, pos1, yaw1)) = skeleton::actor_world_transform(1) {
            undress::update_locked_target(ped1, pos1, yaw1);
        }
        face::update_stage(&cst.id, &cst.label, open, oral_role, speed, now);
        tracing::info!(
            "intimacy[climax]: started one-shot clip '{}' ({:.1}s, contact={:?}, oral={:?})",
            cst.id,
            cst.clip.duration,
            contact_mode,
            oral_role
        );
    }
}

/// Smoothly blends the couple back into their previous looping stage once the authored climax clip finishes.
fn restore_stage_after_climax(now: u64) {
    let (actor0, actor1, anchor, anchor_yaw, pack_idx, stage_idx, speed, car_constraint) = {
        let Ok(mut s) = SESSION.lock() else { return };
        if !s.active || !s.climax_clip_active {
            return;
        }
        s.climax_clip_active = false;
        (
            s.actor0,
            s.actor1,
            s.anchor,
            s.anchor_yaw,
            s.pack_idx,
            s.stage_idx,
            s.speed,
            s.car_constraint,
        )
    };
    let (
        stage_id,
        label,
        fps,
        fc,
        looping,
        penis_bend_deg,
        oral_mouth_open,
        oral_role,
        contact_mode,
        depth_limit_m,
        baked_alignment,
        clips,
    ) = {
        let Ok(guard) = packs().lock() else { return };
        let Some(st) = guard.get(pack_idx).and_then(|p| p.stages.get(stage_idx)) else { return };
        (
            st.id.clone(),
            st.label.clone(),
            st.clip.fps,
            st.clip.frame_count,
            st.clip.looping,
            st.penis_bend_deg,
            st.oral_mouth_open,
            st.oral_role,
            st.contact_mode,
            st.depth_limit_m,
            st.baked_alignment,
            st.clip.actors.clone(),
        )
    };
    let (live_anchor, live_yaw) = skeleton::current_scene_anchor().unwrap_or((anchor, anchor_yaw));
    if skeleton::set_stage(
        &stage_id,
        live_anchor,
        live_yaw,
        &[actor0, actor1],
        fps,
        fc,
        looping,
        &clips,
        penis_bend_deg,
        oral_mouth_open,
        oral_role,
        contact_mode,
        depth_limit_m,
        baked_alignment,
        car_constraint,
        true,
    ) {
        if let Some((ped0, pos0, yaw0)) = skeleton::actor_world_transform(0) {
            undress::update_locked_target(ped0, pos0, yaw0);
        }
        if let Some((ped1, pos1, yaw1)) = skeleton::actor_world_transform(1) {
            undress::update_locked_target(ped1, pos1, yaw1);
        }
        audio::update_stage(&stage_id, &label, oral_mouth_open, oral_role, speed, now);
        face::update_stage(&stage_id, &label, oral_mouth_open, oral_role, speed, now);
        tracing::info!("intimacy[climax]: smoothly returned to stage '{label}' after climax");
    }
}

fn stop_scene(reason: &str) {
    SCENE_ACTIVE.store(false, Ordering::Release);
    PENDING_USER_EXIT_AT_MS.store(0, Ordering::Release);
    if let Ok(mut imp) = PELVIS_IMPACT.lock() {
        imp.reset();
    }
    mute_dualsense_outputs();
    let (was_active, was_from_mandy_sink, a0, a1) = {
        let Ok(mut s) = SESSION.lock() else { return };
        let a = s.active;
        let ms = s.from_mandy_sink;
        let p0 = s.actor0;
        let p1 = s.actor1;
        s.active = false;
        s.climax_clip_active = false;
        s.guests = None;
        s.from_mandy_sink = false;
        s.bikini_mode = false;
        s.anchor_filter = None;
        s.car_exit = None;
        s.locked_vehicle = None;
        s.car_constraint = None;
        (a, ms, p0, p1)
    };
    if !was_active {
        return;
    }
    RESET_FREE_MOVE.store(false, Ordering::Release);
    USER_SPEED.store(0, Ordering::Relaxed);
    skeleton::clear();
    face::clear();
    climax::on_scene_stop();
    audio::request_stop_scene_audio();
    camera::set_scene(false, Vec3::ZERO, 0.0, 0, 0);
    // Queue clothing restoration BEFORE unlocking so `request_unlock_all` sees pending restore
    // batches and holds `EntityCmd::Unlock` until clothes re-apply (~220 ms), preventing
    // `CEventShockingSeenNaked` flee triggers on companion peds right after scene exit.
    undress::request_restore_all();
    undress::request_unlock_all();
    undress::request_restore_hidden_props();
    let now = now_ms();
    // Holster immediately on exit + one 180 ms follow-up on the script thread, and suppress
    // L1/R1 until released + 150 ms so exit stays instant without drawing a weapon.
    if a0 != 0 && is_ped_live(a0) {
        HOLSTER_PED_PTR.store(a0, Ordering::Release);
        HOLSTER_NEXT_AT_MS.store(0, Ordering::Release);
        HOLSTER_CALLS_LEFT.store(2, Ordering::Release);
    }
    POST_EXIT_LB_WAIT_RELEASE.store(true, Ordering::Release);
    POST_EXIT_WEAPON_GUARD_UNTIL_MS.store(now.saturating_add(150), Ordering::Release);
    POST_EXIT_PEDS[0].store(a0, Ordering::Release);
    POST_EXIT_PEDS[1].store(a1, Ordering::Release);
    POST_EXIT_DIAG_AT_MS.store(now.saturating_add(1500), Ordering::Release);
    if was_from_mandy_sink {
        undress::arm_post_resume_warp_watch(a1, 3500);
        mandy_sink::mark_completed_mission_scene(now);
    }
    mandy_sink::release_modal_pause_token();
    mandy_sink::set_suppress_reject(false);
    mandy_sink::set_mission_paused(false);
    bootycall::on_scene_stopped(reason == "user exit");
    escort::on_scene_stopped(reason == "user exit");
    strip_club::on_scene_stopped(reason == "user exit");
    scene_toast("INTIMACY", "Scene ended - outfits & controls restored", 3.0);
    tracing::info!("intimacy: scene STOPPED ({reason}); outfits & camera restored");
}

/// Launches VISF's native scene for Lucia's Street Escort loop once the male client has parked at a
/// secluded spot — supports inside-car (`CarFront`, `CarRear`), pickup `TruckBed`, exterior parked
/// car (`CarHood`, `CarTrunk`, `CarSide`), alley/building `Wall`, indoor furniture, OR open public
/// street (`target == None`, `WorldProbe`-adjusted at Lucia's standing position).
pub(crate) fn start_escort_scene(
    client_ped: usize,
    client_veh: usize,
    naked: bool,
    target: Option<furniture::FurnitureTarget>,
) -> bool {
    let Some(player) = local_player_ped() else {
        return false;
    };
    if !is_ped_live(client_ped) {
        return false;
    }
    let Some(ppos) = entity_world_pos(player) else {
        return false;
    };
    let outfit = if naked {
        OutfitChoice::FullNude
    } else {
        OutfitChoice::MandyBikini
    };
    let roles = resolve_scene_roles(player, client_ped);
    let (anchor, yaw, anchor_filter, exit_spots, lock_veh, car_constraint, kind_label) = if let Some(ft) = target {
        let veh = if ft.kind.is_car() && ft.entity != 0 && rva::is_vehicle_live(ft.entity) {
            Some(ft.entity)
        } else if ft.kind.is_car() && client_veh != 0 && rva::is_vehicle_live(client_veh) {
            Some(client_veh)
        } else {
            None
        };
        tracing::info!(
            "intimacy[escort]: launching {:?} scene (client={client_ped:#x}, veh={:?}, anchor=({:.2},{:.2},{:.2}), yaw={:.2}, floor_z={:.2}, surf_z={:.2}, naked={naked})",
            ft.kind,
            veh,
            ft.anchor_pos.x,
            ft.anchor_pos.y,
            ft.anchor_pos.z,
            ft.anchor_yaw,
            ft.floor_z,
            ft.surface_z,
        );
        (
            ft.anchor_pos,
            ft.anchor_yaw,
            Some(ft.kind.anchor_type()),
            ft.exit_spots,
            veh,
            ft.car_constraint,
            ft.kind.prompt_noun(),
        )
    } else {
        let y = entity_yaw(player);
        let adj = rva::adjust_anchor_for_boundaries(ppos, y);
        tracing::info!(
            "intimacy[escort]: launching public/street scene (client={client_ped:#x}, anchor=({:.2},{:.2},{:.2}), yaw={:.2}, naked={naked})",
            adj.x,
            adj.y,
            adj.z,
            y,
        );
        (adj, y, None, None, None, None, "Public")
    };
    let ok = start_scene(
        None,
        roles.actor0,
        roles.actor1,
        roles.player_is_actor1,
        anchor,
        yaw,
        false,
        outfit,
        anchor_filter,
        exit_spots,
        lock_veh,
        car_constraint,
    );
    if !ok {
        tracing::warn!("intimacy[escort]: start_scene returned false for kind={kind_label}");
    }
    ok
}

fn cancel_outfit_input() {
    if SESSION.lock().is_ok_and(|mut s| s.outfits.cancel()) {
        undress::scene::select(None, false);
    }
}

/// Runs once per frame from the `PropagateFrame` camera tick.
fn tick_frame() {
    let now = now_ms();
    let prev = LAST_TICK_MS.swap(now, Ordering::Relaxed);
    let dt = if prev == 0 { 0.016 } else { ((now.saturating_sub(prev)) as f32 / 1000.0).clamp(0.001, 0.1) };

    climax::tick_adrenaline_rush(now);
    climax::step_standalone_adrenaline(local_player_ped(), now);

    if !ENABLED.load(Ordering::Relaxed) {
        focus::clear();
        phone::reset_siren();
        stop_scene("mod disabled");
        bootycall::request_abort();
        escort::request_abort("mod disabled");
        flirt::request_abort("mod disabled");
        strip_club::request_abort("mod disabled");
        return;
    }

    phone::tick();
    fappages::tick();
    pester::tick();

    // Validate live actors while scene is running.
    let (active, speed, actor0, actor1, clip_active, guests, first_female) = {
        let Ok(s) = SESSION.lock() else { return };
        (s.active, s.speed, s.actor0, s.actor1, s.climax_clip_active, s.guests,
            matches!(s.anchor_filter, Some("trio_fff" | "pair_ff")))
    };
    if active {
        if first_female && guests.is_none()
            && (rva::local_player_ped() != Some(actor1) || !is_ped_live(actor1)
                || !rva::is_lucia_ped(actor1) || rva::is_on_mission())
        {
            stop_scene("Lucia pair lost its player");
            return;
        }
        if !is_ped_live(actor0) || !is_ped_live(actor1) || guests.is_some_and(|g| !g.live())
            || (bootycall::in_companion_scene() && bootycall::is_dismiss_all_pending()) {
            stop_scene("actor despawned");
            return;
        }
        if RESET_FREE_MOVE.swap(false, Ordering::AcqRel) {
            apply_scene_nudge(Vec3::ZERO, 0.0, true, true);
        }
        let paused = rva::is_game_paused();
        let clip_finished = clip_active.then(skeleton::reached_last_frame);
        match climax::tick_main(now, paused, clip_finished) {
            climax::ClimaxTickEvent::AutoTriggered(lbl) => {
                activate_climax_body_clip(now);
                scene_toast("CLIMAX", lbl, 2.5);
            }
            climax::ClimaxTickEvent::BodyClipFinished { end_scene } => {
                if end_scene {
                    stop_scene("climax complete");
                    return;
                }
                restore_stage_after_climax(now);
            }
            climax::ClimaxTickEvent::None => {}
        }
        let eff_speed = (speed * climax::speed_multiplier()).clamp(0.35, 3.0);
        if !paused {
            skeleton::advance_clock(dt, eff_speed);
        }
        camera::update_collision_probe();
        undress::sync_pov_hide_upper(actor0, camera::should_hide_actor0_upper_for_pov());
        if skeleton::take_cabin_auto_dirty() {
            for i in 0..3 {
                if let Some((ped, pos, yaw)) = skeleton::actor_world_transform(i) {
                    undress::update_locked_target(ped, pos, yaw);
                }
            }
        }
        if now.saturating_sub(LAST_REFRESH_MS.load(Ordering::Relaxed)) >= 1000 {
            LAST_REFRESH_MS.store(now, Ordering::Relaxed);
            skeleton::refresh_attached_bones();
        }
        let diag_at = DIAG_FOLLOWUP_AT_MS.load(Ordering::Relaxed);
        if diag_at != 0 && now >= diag_at && DIAG_FOLLOWUP_AT_MS.swap(0, Ordering::Relaxed) != 0 {
            skeleton::refresh_attached_bones();
            skeleton::log_diagnostics("t+4.5s");
            undress::log_worn_summary("t+4.5s actor0", actor0);
            undress::log_worn_summary("t+4.5s actor1", actor1);
            if let Some(g) = guests {
                undress::log_worn_summary("t+4.5s actor2", g.second.ped);
            }
            let (ev_skips, ent_skips, task_skips, anim_skips) = mandy_sink::pause_skip_counts();
            let pos_blocks = undress::pos_block_count();
            let (del_blocks, qd_blocks, dp_blocks, dv_blocks) = undress::despawn_block_counts();
            tracing::info!(
                "intimacy[diag] t+4.5s mission_lock: events_stage_skips={ev_skips} entity_stage_skips={ent_skips} ai_task_skips={task_skips} anim_dir_skips={anim_skips} pos_blocks={pos_blocks} despawn_blocks=(can_del={del_blocks}, queue_destroy={qd_blocks}, destroy_ped={dp_blocks}, destroy_veh={dv_blocks})"
            );
        }
    }

    let foreground = game_is_foreground();
    let game_paused = rva::is_game_paused();
    let binds = keybinds::current();
    let (wheel_delta, mouse_active) = if foreground {
        (mouse::take_bind_wheel(), mouse::take_mouse_activity())
    } else {
        mouse::set_capture(false);
        let _ = mouse::take_bind_wheel();
        let _ = mouse::take_mouse_activity();
        (0, false)
    };

    let Ok(mut keys) = KEYS.lock() else { return };
    let Ok(mut pad) = PAD.lock() else { return };
    if foreground {
        keys.poll_frame(wheel_delta);
    } else {
        keys.clear();
    }

    let kb_any = foreground && keys.any_keyboard_key_held();
    let stamp = now.max(1);
    if kb_any {
        LAST_KB_KEY_MS.store(stamp, Ordering::Relaxed);
    }
    let suppress_iopad = should_suppress_iopad(
        foreground,
        kb_any,
        stamp,
        LAST_KB_KEY_MS.load(Ordering::Relaxed),
    );
    pad.poll(suppress_iopad, foreground);
    if !active && POST_EXIT_LB_WAIT_RELEASE.load(Ordering::Acquire) {
        if pad.any_held(gamepad::BTN_LB | gamepad::BTN_RB | gamepad::BTN_B) {
            POST_EXIT_WEAPON_GUARD_UNTIL_MS.store(now.saturating_add(150), Ordering::Release);
        } else {
            POST_EXIT_LB_WAIT_RELEASE.store(false, Ordering::Release);
        }
    } else if !active
        && now >= POST_EXIT_WEAPON_GUARD_UNTIL_MS.load(Ordering::Acquire)
        && pad.pressed(gamepad::BTN_LB)
    {
        HOLSTER_CALLS_LEFT.store(0, Ordering::Release);
    }
    LT_INTERACT_HELD.store(!active && !game_paused && pad.held(gamepad::BTN_LT), Ordering::Release);
    focus::poll(foreground && !game_paused && !active, &pad, &keys);

    let kb_pressed_any = foreground && keys.any_keyboard_key_pressed();
    let pad_any = pad.any_input_active();
    if kb_pressed_any || mouse_active {
        ACTIVE_INPUT_KBM.store(true, Ordering::Relaxed);
    } else if pad_any {
        ACTIVE_INPUT_KBM.store(false, Ordering::Relaxed);
    }

    let kb_move_held = foreground && active && !game_paused && keys.action_held(&binds, keybinds::Action::MoveMod);
    let pole_cam_orbit = foreground
        && !active
        && !game_paused
        && !native_ui::is_modal_open()
        && escort::is_pole_cam_active();
    let want_mouse = (foreground
        && active
        && !game_paused
        && ((camera::enabled() && camera::mode() != camera::CamMode::Game) || kb_move_held))
        || pole_cam_orbit;
    mouse::set_capture(want_mouse);

    if foreground && !active && !game_paused && pester::is_strangers_deck_open()
        && (pad.pressed(gamepad::BTN_Y) || keys.pressed(0x2E)) {
        pester::on_remove_pressed(now);
    }

    let fappages_book_visible = !active && !game_paused && fappages::wants_book_prompt();
    let pester_match_visible = !active && !game_paused && pester::wants_match_message_prompt();
    let phone_held = pad.held(gamepad::BTN_A) || pad.held(gamepad::BTN_Y) || pad.held(gamepad::BTN_X)
        || keys.held(VK_RETURN as i32) || keys.held(VK_SPACE as i32)
        || keys.held(VK_E as i32) || keys.held(VK_F as i32);
    if foreground && !game_paused {
        phone::arm_siren_send(phone_held || keys.held(0x01));
    }
    if fappages_book_visible || pester_match_visible {
        let prompt_fired = prompt::poll_phone_book_triggered();
        let any_held = phone_held || (fappages::siren::open() && keys.held(0x01));
        let any_pressed = pad.pressed(gamepad::BTN_A)
            || pad.pressed(gamepad::BTN_Y)
            || pad.pressed(gamepad::BTN_X)
            || keys.pressed(VK_RETURN as i32)
            || keys.pressed(VK_SPACE as i32)
            || keys.pressed(VK_E as i32)
            || keys.pressed(VK_F as i32);
        if fappages_book_visible && fappages::step_book_input(now, any_held, any_pressed, prompt_fired) {
            fappages::on_book_prompt_triggered();
        } else if pester_match_visible && pester::step_match_message_input(now, any_held, any_pressed, prompt_fired) {
            pester::on_match_message_triggered();
        }
    } else {
        prompt::reset_phone_book_latch();
    }

    let crib_mods = binds.crib_used_pad_modifiers();
    let freeroam_mods = binds.freeroam_used_pad_modifiers();
    let scene_mods = binds.scene_used_pad_modifiers();
    let crib_kb_mods = binds.crib_used_kb_modifiers();
    let freeroam_kb_mods = binds.freeroam_used_kb_modifiers();
    let scene_kb_mods = binds.scene_used_kb_modifiers();
    let pad_act_ex = |a: keybinds::PadAction, exclude_mods: u32| {
        let pb = binds.get_pad(a);
        pad.bind_pressed_ex(pb.modifier, pb.button, exclude_mods)
    };
    let kb_act_ex = |a: keybinds::Action, exclude_mods: &keybinds::KbModSet| {
        keys.action_pressed_ex(&binds, a, exclude_mods.as_slice())
    };
    let crib_vis = !active && !game_paused && bootycall::crib_prompts_visible();
    let spend_k = binds.get(keybinds::Action::SpendTime);
    let spend_kb_custom = !spend_k.is_none();
    let spend_p = prompt::INTERACT_PAD_BIND;
    let dismiss_k = binds.get(keybinds::Action::SendHome);
    let dismiss_kb_custom = !dismiss_k.is_none();
    let dismiss_kb_is_combo = dismiss_k.0.modifier != 0 || dismiss_k.1.modifier != 0;
    let dismiss_p = binds.get_pad(keybinds::PadAction::SendHome);

    let interact_tap_pressed = pad.held(gamepad::BTN_LT) && pad.pressed(gamepad::BTN_Y);
    let dismiss_kb_pressed = !active && !game_paused && kb_act_ex(keybinds::Action::SendHome, &crib_kb_mods);
    let dismiss_pad_pressed =
        !active && !game_paused && pad_act_ex(keybinds::PadAction::SendHome, crib_mods);
    // Singular binds (e.g. `R`/`V`/`C` on KB or `Y`/`X` on pad) only dismiss at the crib while the
    // prompt is shown so reloading, entering cars, or jumping outside the crib never accidentally
    // dismisses Mandy/escorts; 2-input combos (e.g. `Ctrl+R`, `LB+X`, `LT+X`) dismiss anytime.
    let dismiss_crib = crib_vis && (dismiss_kb_pressed || dismiss_pad_pressed);
    let dismiss_anytime = !active
        && !game_paused
        && bootycall::active_companion_ped().is_some()
        && ((dismiss_kb_is_combo && dismiss_kb_pressed) || (dismiss_p.modifier != 0 && dismiss_pad_pressed));
    let pad_now = pad.any_button_held();
    let pad_prev = pad.prev_any_button_held();
    if pad_now || pad_prev {
        LAST_PAD_BTN_MS.store(stamp, Ordering::Relaxed);
    }
    let kb_active = is_kb_prompt_active(
        stamp,
        pad_now,
        pad_prev,
        LAST_PAD_BTN_MS.load(Ordering::Relaxed),
        kb_any,
        LAST_KB_KEY_MS.load(Ordering::Relaxed),
    );
    let spend_tap_fired = crib_vis && !kb_active && interact_tap_pressed;
    if spend_tap_fired {
        let _ = trigger_pad_rumble_fallback(55, 80.0);
    }
    let spend_custom = crib_vis && kb_active && kb_act_ex(keybinds::Action::SpendTime, &crib_kb_mods);
    let (prompt_primary, prompt_secondary) = if crib_vis {
        prompt::poll_triggered(kb_active)
    } else {
        prompt::reset_trigger_latches();
        (false, false)
    };
    let furn_vis = !active && !game_paused && bootycall::furniture_prompt_visible() && furniture::has_active_target();
    let (mut furn_primary, furn_secondary) = if furn_vis {
        prompt::poll_furniture_triggered(kb_active)
    } else {
        prompt::reset_furniture_latch();
        (false, false)
    };
    if furn_vis && !kb_active && !furniture::active_target_is_car() && interact_tap_pressed {
        let _ = trigger_pad_rumble_fallback(55, 80.0);
        furn_primary = true;
    }
    let allow_native_primary = should_allow_native_crib_slot(
        kb_active,
        spend_kb_custom,
        spend_p,
        gamepad::BTN_Y,
        prompt::slot_pad_matched(0),
        crib_mods,
        &pad,
        crib_kb_mods.as_slice(),
        &keys,
    );
    let allow_native_secondary = should_allow_native_crib_slot(
        kb_active,
        dismiss_kb_custom,
        dismiss_p,
        gamepad::BTN_X,
        prompt::slot_pad_matched(1),
        crib_mods,
        &pad,
        crib_kb_mods.as_slice(),
        &keys,
    );
    bootycall::tick_frame(
        (kb_active && prompt_primary && allow_native_primary) || spend_custom || spend_tap_fired,
        (prompt_secondary && allow_native_secondary) || dismiss_crib,
        furn_primary,
        furn_secondary,
        dismiss_anytime,
    );

    let kb_twerk_toggle = !active
        && !game_paused
        && !keys.held(keybinds::VK_CONTROL)
        && !keys.held(keybinds::VK_MENU)
        && !keys.held(VK_SHIFT as i32)
        && keys.pressed(b'T' as i32);
    let pad_twerk_toggle =
        !active && !game_paused && pad.bind_pressed_ex(gamepad::BTN_LB, gamepad::BTN_DPAD_DOWN, 0);
    const VIP_KEYS: [i32; 2] = [b'B' as i32, b'G' as i32];
    let vip_input = strip_club::PatronInput {
        native_choice: pad.any_held(gamepad::BTN_A | gamepad::BTN_B)
            || keys.held(keybinds::VK_CONTROL) || keys.held(VK_SPACE as i32)
            || keys.held(VK_RETURN as i32) || keys.held(VK_BACK as i32),
        accept_pressed: pad.pressed(gamepad::BTN_X) || VIP_KEYS.iter().any(|&key| keys.pressed(key)),
        accept_held: (pad.held(gamepad::BTN_X) || VIP_KEYS.iter().any(|&key| keys.held(key)))
            && !pad.any_held(gamepad::BTN_LB | gamepad::BTN_RB | gamepad::BTN_B),
    };
    strip_club::tick_frame(foreground, game_paused, active, vip_input);
    escort::tick_frame(true, game_paused, active, kb_twerk_toggle || pad_twerk_toggle);
    flirt::tick_frame(foreground, game_paused, active);

    if !active {
        let post_diag = POST_EXIT_DIAG_AT_MS.load(Ordering::Acquire);
        if post_diag != 0 && now >= post_diag && POST_EXIT_DIAG_AT_MS.swap(0, Ordering::AcqRel) != 0 {
            let removed_dancer = undress::check_encore_exit();
            let p0 = POST_EXIT_PEDS[0].swap(0, Ordering::AcqRel);
            let p1 = POST_EXIT_PEDS[1].swap(0, Ordering::AcqRel);
            if p0 != 0 && removed_dancer != Some(p0) && is_ped_live(p0) {
                undress::log_worn_summary("post-exit actor0", p0);
            }
            if p1 != 0 && removed_dancer != Some(p1) && is_ped_live(p1) {
                undress::log_worn_summary("post-exit actor1", p1);
                if let Some(pos) = entity_world_pos(p1) {
                    tracing::info!(
                        "intimacy[diag] post-exit actor1 pos=({:.2}, {:.2}, {:.2})",
                        pos.x,
                        pos.y,
                        pos.z
                    );
                }
            }
        }

        // 0) Fire any scheduled post-sink cigar-box modal (`ig7_crash1_10 + 6.0 s`).
        mandy_sink::poll_pending_modal();

        // 1) Process any selection made on the game's native Modal Choice Dialog (works on KB+M & Controller).
        if let Some(choice) = native_ui::take_guest_choice() {
            use bootycall::{GuestAction, GuestStart};
            let selection = bootycall::take_guest_selection();
            let target = furniture::take_pending_scene();
            let Some(selected) = selection else {
                if choice != native_ui::KitchenChoice::Decline {
                    undress::request_toast("INTIMACY", "Bring both guests closer and try again.", 3.0);
                }
                return;
            };
            let g = selected.guests;
            let bed = match selected.start {
                GuestStart::Bed => {
                    let Some(bed) = target.filter(|t| t.kind == furniture_catalog::FurnitureKind::Bed)
                        else { return };
                    Some(bed)
                }
                GuestStart::SpendTime | GuestStart::Quick { .. } => None,
            };
            let action = selected.start.action(choice);
            tracing::info!("intimacy[guests]: {:?} -> {action:?}, pair={}, additional={}, set={}",
                selected.start, g.first.name, g.second.name, g.anchor);
            let (trio, keep_outfit) = match action {
                GuestAction::Cancel => return,
                GuestAction::PairMenu => {
                    let Some(identity) = bootycall::choice_identity(g.first.ped)
                        .filter(|&id| g.first.matches_dialog(g.first.ped, id)) else { return };
                    if let Some(bed) = bed {
                        furniture::arm_pending_scene(bed);
                    } else if let Some((_, name, rate, _, paid)) = bootycall::active_paying_client() {
                        native_ui::open_incall_standing_modal(name, rate, paid, 250);
                        return;
                    }
                    native_ui::open_companion_choice(identity, Some(selected));
                    return;
                }
                GuestAction::Start { trio, keep_outfit } => (trio, keep_outfit),
            };
            let (anchor, yaw) = if let Some(bed) = bed {
                (bed.anchor_pos, bed.anchor_yaw)
            } else {
                let Some(pos) = entity_world_pos(g.player) else { return };
                let yaw = entity_yaw(g.player);
                if trio {
                    match furniture::trio_ground_anchor(pos, yaw) {
                        Ok(placement) => placement,
                        Err(reason) => {
                            undress::request_toast("TRIO", reason.message(), 3.5);
                            return;
                        }
                    }
                } else {
                    (rva::adjust_anchor_for_boundaries(pos, yaw), yaw)
                }
            };
            let roles = resolve_scene_roles(g.player, g.first.ped);
            let outfit = if keep_outfit { OutfitChoice::MandyBikini } else { OutfitChoice::Auto };
            if !start_scene(
                trio.then_some(g), roles.actor0, roles.actor1, roles.player_is_actor1,
                anchor, yaw, false, outfit, trio.then_some(g.anchor), None, None, None,
            ) {
                undress::request_toast("INTIMACY", "Could not start with the selected guests.", 3.0);
                tracing::warn!("intimacy: could not bind the selected guests at {:?}", selected.start);
            }
            return;
        }

        if let Some((choice, from_mission, expected, selected_pair)) = native_ui::take_choice() {
            match choice {
                native_ui::KitchenChoice::Decline => {
                    furniture::clear_pending_scene();
                    if from_mission {
                        mandy_sink::mark_declined(now);
                    }
                    tracing::info!("intimacy: player declined native choice modal (from_mission={from_mission})");
                }
                native_ui::KitchenChoice::Bikini | native_ui::KitchenChoice::Nude => {
                    let pending_furniture = if !from_mission {
                        furniture::take_pending_scene()
                    } else {
                        furniture::clear_pending_scene();
                        None
                    };
                    if let Some(player) = local_player_ped() {
                        if let Some(ppos) = entity_world_pos(player) {
                            let partner = dialog_partner(player, ppos, from_mission)
                                .filter(|(_, identity)| identity.matches(expected, from_mission))
                                .filter(|&(ped, identity)| selected_pair.is_none_or(|selected| {
                                    let needs_bed = selected.start == bootycall::GuestStart::Bed;
                                    needs_bed == pending_furniture.is_some()
                                        && selected.guests.first.matches_dialog(ped, identity)
                                        && selected.guests.pair_ready()
                                }));
                            if let Some((ped, _)) = partner {
                                let (anchor, yaw, anchor_filter, exit_spots, lock_veh, car_constraint) = if let Some(ft) = pending_furniture {
                                    let veh = (ft.kind.is_car() && ft.entity != 0).then_some(ft.entity);
                                    tracing::info!(
                                        "intimacy: launching {:?} context scene (anchor_type='{}', key={:#018x}, anchor=({:.2},{:.2},{:.2}), yaw={:.2}, exit_spots={}, lock_veh={:?})",
                                        ft.kind,
                                        ft.kind.anchor_type(),
                                        ft.key64,
                                        ft.anchor_pos.x,
                                        ft.anchor_pos.y,
                                        ft.anchor_pos.z,
                                        ft.anchor_yaw,
                                        ft.exit_spots.is_some(),
                                        veh,
                                    );
                                    (ft.anchor_pos, ft.anchor_yaw, Some(ft.kind.anchor_type()), ft.exit_spots, veh, ft.car_constraint)
                                } else {
                                    let y = entity_yaw(player);
                                    (rva::adjust_anchor_for_boundaries(ppos, y), y, None, None, None, None)
                                };
                                let outfit = if choice == native_ui::KitchenChoice::Bikini {
                                    OutfitChoice::MandyBikini
                                } else {
                                    OutfitChoice::FullNude
                                };
                                let roles = resolve_scene_roles(player, ped);
                                if !start_scene(
                                    None,
                                    roles.actor0,
                                    roles.actor1,
                                    roles.player_is_actor1,
                                    anchor,
                                    yaw,
                                    from_mission,
                                    outfit,
                                    anchor_filter,
                                    exit_spots,
                                    lock_veh,
                                    car_constraint,
                                ) && from_mission
                                {
                                    undress::request_unlock_all();
                                    mandy_sink::set_mission_paused(false);
                                }
                            } else if from_mission {
                                undress::request_unlock_all();
                                mandy_sink::set_mission_paused(false);
                            }
                        } else if from_mission {
                            undress::request_unlock_all();
                            mandy_sink::set_mission_paused(false);
                        }
                    } else if from_mission {
                        undress::request_unlock_all();
                        mandy_sink::set_mission_paused(false);
                    }
                }
            }
            return;
        }

        // While the native in-game choice dialog is open, let the game's native modal UI own all input.
        if native_ui::is_modal_open() {
            return;
        }

        if game_paused {
            return;
        }
        // Gamepad moving / repositioning controls during solo Pole Dancing and Private VIP Lap Dancing:
        // Hold pad_move_mod (RB by default) + Left Stick (XY), Right Stick / D-Pad (Z + Yaw),
        // or ResetPos (RB + L3) to snap back to default alignment.
        if escort::is_pole_dancing().is_some() || strip_club::is_lap_dancing() {
            let mv_mod = binds.move_mod_mask();
            if pad_act_ex(keybinds::PadAction::ResetPos, freeroam_mods) {
                if escort::nudge_active_pole_dance(Vec3::ZERO, 0.0, true) {
                    undress::request_toast("POSITION", "Pole dance position reset", 2.0);
                } else if strip_club::nudge_active_lap_dance(Vec3::ZERO, 0.0, true) {
                    undress::request_toast("POSITION", "Lap dance position reset", 2.0);
                }
            } else if pad.connected() && mv_mod != 0 && pad.held(mv_mod) {
                let (lx, ly) = pad.left_stick();
                let (rx, ry) = pad.right_stick();
                let dpad_z = (if pad.held(gamepad::BTN_DPAD_UP) { 1.0f32 } else { 0.0 })
                    - (if pad.held(gamepad::BTN_DPAD_DOWN) { 1.0f32 } else { 0.0 });
                let dpad_yaw = (if pad.held(gamepad::BTN_DPAD_LEFT) { 1.0f32 } else { 0.0 })
                    - (if pad.held(gamepad::BTN_DPAD_RIGHT) { 1.0f32 } else { 0.0 });
                let dz_in = if ry.abs() > 0.0 { ry } else { dpad_z };
                let yaw_in = if rx.abs() > 0.0 { -rx } else { dpad_yaw };
                if lx != 0.0 || ly != 0.0 || dz_in != 0.0 || yaw_in != 0.0 {
                    let (cam_right, cam_fwd) = camera::horizontal_basis();
                    let move_speed = 0.85 * dt;
                    let z_speed = 0.65 * dt;
                    let yaw_speed = 1.50 * dt;
                    let dxyz = cam_right
                        .scale(lx * move_speed)
                        .add(cam_fwd.scale(ly * move_speed))
                        .add(Vec3::new(0.0, 0.0, dz_in * z_speed));
                    let dyaw = yaw_in * yaw_speed;
                    if !escort::nudge_active_pole_dance(dxyz, dyaw, false) {
                        let _ = strip_club::nudge_active_lap_dance(dxyz, dyaw, false);
                    }
                }
            } else if pole_cam_orbit {
                // Native `camScriptDirector` third-person pole camera orbit (Mouse + Wheel, Right Stick + LT/RT)
                let (mdx, mdy, mwheel) = mouse::take_deltas();
                let mut dyaw = 0.0f32;
                let mut dpitch = 0.0f32;
                let mut ddist = 0.0f32;
                if mdx != 0 {
                    dyaw += (mdx as f32) * 0.0042;
                }
                if mdy != 0 {
                    dpitch += (mdy as f32) * 0.0034;
                }
                if mwheel != 0 {
                    ddist -= (mwheel as f32 / 120.0) * 0.14;
                }
                if pad.connected() && !binds.any_action_mod_held(&pad) {
                    let (rx, ry) = pad.right_stick();
                    let (lt, rt) = pad.triggers();
                    dyaw += rx * 2.1 * dt;
                    dpitch += ry * 1.45 * dt;
                    ddist += (lt - rt) * 1.2 * dt;
                }
                if dyaw != 0.0 || dpitch != 0.0 || ddist != 0.0 {
                    escort::adjust_pole_cam_orbit(dyaw, dpitch, ddist);
                }
            }
        }
        // Open Choice Dialog (KB default F7 / VODKA-Safe F5, optional custom KB+M or controller bind)
        let quick_uses_shift = binds.get(keybinds::Action::QuickStart).0.modifier == keybinds::VK_SHIFT
            || binds.get(keybinds::Action::QuickStart).1.modifier == keybinds::VK_SHIFT;
        let shift_held = !quick_uses_shift && keys.held(VK_SHIFT as i32);
        if kb_act_ex(keybinds::Action::OpenModal, &freeroam_kb_mods)
            || pad_act_ex(keybinds::PadAction::OpenModal, freeroam_mods)
        {
            if let Some(player) = local_player_ped() {
                if let Some(ppos) = entity_world_pos(player) {
                    if let Some((ped,identity)) = dialog_partner(player,ppos,false) {
                        furniture::clear_pending_scene();
                        if identity.kitchen(mandy_sink::is_in_mandy_house(ppos),rva::is_lucia_ped(player)) {
                            undress::request_freeze_for_modal(player, ped);
                            mandy_sink::set_mission_paused(true);
                            native_ui::open_kitchen_choice_modal(identity.handle);
                        } else {
                            native_ui::open_companion_crib_choice_modal(identity);
                        }
                    } else {
                        undress::request_toast("INTIMACY", "No partner NPC nearby", 3.0);
                    }
                }
            }
        }
        // Quick Start (KB default F8, Controller default LB+DpadUp): Instant start / replay near Mandy or partner
        let quick_start = kb_act_ex(keybinds::Action::QuickStart, &freeroam_kb_mods)
            || pad_act_ex(keybinds::PadAction::QuickStart, freeroam_mods);
        if quick_start {
            if bootycall::open_guest_selection(bootycall::GuestStart::Quick { keep_outfit: shift_held }) {
                mute_dualsense_outputs();
                return;
            }
            if let Some(player) = local_player_ped() {
                if let Some(ppos) = entity_world_pos(player) {
                    let partner = bootycall::active_scene_partner_ped()
                        .and_then(|ped| entity_world_pos(ped).map(|pos| (ped, pos)))
                        .or_else(|| find_mandy_near(player, ppos, 14.0))
                        .or_else(|| find_nearest_ped(player, ppos, 8.0));
                    if let Some((ped, _pos)) = partner {
                        // Anchor directly where player is standing, refined via native WorldProbe against
                        // floor surface height and nearby walls/furniture.
                        let yaw = entity_yaw(player);
                        let anchor = rva::adjust_anchor_for_boundaries(ppos, yaw);
                        let roles = resolve_scene_roles(player, ped);
                        let in_house = !roles.player_is_actor1 && mandy_sink::is_in_mandy_house(ppos);
                        let choice = if shift_held { OutfitChoice::MandyBikini } else { OutfitChoice::Auto };
                        start_scene(
                            None,
                            roles.actor0,
                            roles.actor1,
                            roles.player_is_actor1,
                            anchor,
                            yaw,
                            in_house,
                            choice,
                            None,
                            None,
                            None,
                            None,
                        );
                    } else {
                        undress::request_toast("INTIMACY", "No partner NPC nearby (within 8m)", 3.0);
                        tracing::info!("intimacy: quick-start pressed but no nearby partner ped found within 8 m");
                    }
                }
            }
        }
        mute_dualsense_outputs();
        return;
    }

    // Active scene controls (Keyboard + Mouse + XInput / DualSense Controller — all customizable via intimacy-keys.ini).
    // Yield completely while the game's Pause Menu / Mod Settings is open so menu navigation never triggers scene binds.
    if game_paused || !foreground {
        cancel_outfit_input();
    }
    if game_paused {
        mute_dualsense_outputs();
        return;
    }
    let outfit_event = if foreground {
        let Ok(mut s) = SESSION.lock() else { return };
        let player_is_actor1 = s.player_is_actor1;
        s.outfits.poll(now, &keys, &pad, &binds, [actor0, actor1], player_is_actor1)
    } else {
        outfit::Event::Idle
    };
    match outfit_event {
        outfit::Event::Menu(mut focus, toggle) => {
            if first_female { focus.female = true; }
            undress::scene::select(Some(focus), toggle);
            let _ = mouse::take_deltas();
            return;
        }
        outfit::Event::Close => {
            undress::scene::select(None, false);
            let _ = mouse::take_deltas();
            return;
        }
        _ => {}
    }
    let mut wheel_consumed = outfit_event == outfit::Event::Cycle && binds.get(keybinds::Action::CycleOutfit).uses_wheel();
    let check_kb_scene = |a: keybinds::Action, wc: &mut bool| -> bool {
        let hit = kb_act_ex(a, &scene_kb_mods);
        if hit && binds.get(a).uses_wheel() {
            *wc = true;
        }
        hit
    };
    let exit_pressed = check_kb_scene(keybinds::Action::EndScene, &mut wheel_consumed)
        || pad_act_ex(keybinds::PadAction::EndScene, scene_mods);
    match step_pending_user_exit(
        now,
        PENDING_USER_EXIT_AT_MS.load(Ordering::Acquire),
        exit_pressed,
    ) {
        PendingExitStep::Fire => {
            PENDING_USER_EXIT_AT_MS.store(0, Ordering::Release);
            stop_scene("user exit");
            return;
        }
        PendingExitStep::Armed { exit_at_ms } => {
            PENDING_USER_EXIT_AT_MS.store(exit_at_ms, Ordering::Release);
            scene_toast("INTIMACY", "Ending scene...", 0.6);
            tracing::info!(
                "intimacy: user exit requested -> ending scene in {USER_EXIT_DELAY_MS}ms"
            );
        }
        PendingExitStep::Waiting | PendingExitStep::Idle => {}
    }
    if check_kb_scene(keybinds::Action::NextStage, &mut wheel_consumed)
        || pad_act_ex(keybinds::PadAction::NextStage, scene_mods)
    {
        switch_stage(1, false);
    } else if check_kb_scene(keybinds::Action::PrevStage, &mut wheel_consumed)
        || pad_act_ex(keybinds::PadAction::PrevStage, scene_mods)
    {
        switch_stage(-1, false);
    }
    if check_kb_scene(keybinds::Action::NextPack, &mut wheel_consumed)
        || pad_act_ex(keybinds::PadAction::NextPack, scene_mods)
    {
        switch_stage(1, true);
    } else if check_kb_scene(keybinds::Action::PrevPack, &mut wheel_consumed)
        || pad_act_ex(keybinds::PadAction::PrevPack, scene_mods)
    {
        switch_stage(-1, true);
    }
    if check_kb_scene(keybinds::Action::SpeedUp, &mut wheel_consumed)
        || pad_act_ex(keybinds::PadAction::SpeedUp, scene_mods)
    {
        if let Ok(mut s) = SESSION.lock() {
            s.speed = (s.speed + 0.2).clamp(0.4, 2.5);
            USER_SPEED.store(s.speed.to_bits(), Ordering::Relaxed);
            audio::update_speed(s.speed);
            face::update_speed(s.speed);
            scene_toast("INTIMACY", &format!("Speed: {:.1}x", s.speed), 2.0);
            tracing::info!("intimacy: speed -> {:.2}x", s.speed);
        }
    } else if check_kb_scene(keybinds::Action::SpeedDown, &mut wheel_consumed)
        || pad_act_ex(keybinds::PadAction::SpeedDown, scene_mods)
    {
        if let Ok(mut s) = SESSION.lock() {
            s.speed = (s.speed - 0.2).clamp(0.4, 2.5);
            USER_SPEED.store(s.speed.to_bits(), Ordering::Relaxed);
            audio::update_speed(s.speed);
            face::update_speed(s.speed);
            scene_toast("INTIMACY", &format!("Speed: {:.1}x", s.speed), 2.0);
            tracing::info!("intimacy: speed -> {:.2}x", s.speed);
        }
    }
    if check_kb_scene(keybinds::Action::CycleCamera, &mut wheel_consumed)
        || pad_act_ex(keybinds::PadAction::CycleCamera, scene_mods)
    {
        let m = camera::cycle_mode();
        let lbl = m.label();
        scene_toast("CAMERA", &lbl, 2.5);
        tracing::info!("intimacy: camera -> {lbl}");
    }
    if outfit_event == outfit::Event::Cycle {
        let custom = undress::scene::customized();
        let (next, bikini_mode, player_is_actor1) = {
            let Ok(mut s) = SESSION.lock() else { return };
            let (nl, bm) = match s.strip_level {
                _ if custom => (StripLevel::None, false),
                StripLevel::None => (StripLevel::Bikini, true),
                StripLevel::Bikini => (StripLevel::Top, false),
                StripLevel::Top => (StripLevel::Full, false),
                _ => (StripLevel::None, false),
            };
            s.strip_level = nl;
            s.bikini_mode = bm;
            (nl, bm, s.player_is_actor1)
        };
        let toast_label = if bikini_mode {
            if player_is_actor1 {
                undress::request_strip(actor0, if first_female { StripLevel::Bikini } else { StripLevel::BottomsOnly }, first_female);
                undress::request_strip(actor1, StripLevel::Bikini, true);
                "Keep Outfits"
            } else {
                undress::request_strip(actor0, StripLevel::Full, first_female);
                undress::request_strip(actor1, StripLevel::Bikini, true);
                if is_mandy_ped(actor1) { "Mandy's Bikini" } else { "Partner's Outfit" }
            }
        } else if next == StripLevel::None {
            undress::request_restore_all();
            "Original Outfits"
        } else if next == StripLevel::Top {
            undress::request_strip(actor0, StripLevel::Top, first_female);
            undress::request_strip(actor1, StripLevel::Top, true);
            "Top Off"
        } else {
            undress::request_strip(actor0, StripLevel::Full, first_female);
            undress::request_strip(actor1, StripLevel::Full, true);
            "Completely Nude"
        };
        if let Some(g) = guests {
            if next != StripLevel::None {
                let level = if bikini_mode && g.second.male { StripLevel::BottomsOnly } else { next };
                undress::request_strip(g.second.ped, level, !g.second.male);
            }
        }
        scene_toast("OUTFIT", toast_label, 2.5);
        tracing::info!("intimacy: outfit mode -> {toast_label} (level={next:?}, bikini_mode={bikini_mode})");
    }
    let climax_kb = !kb_move_held && check_kb_scene(keybinds::Action::Climax, &mut wheel_consumed);
    let climax_pad = pad_act_ex(keybinds::PadAction::Climax, scene_mods);
    if climax_kb || climax_pad {
        if !climax::enabled() {
            scene_toast("CLIMAX", "Climax effects are OFF (enable in Mod Settings > Intimacy)", 2.5);
        } else if SESSION.lock().is_ok_and(|s| s.climax_clip_active) {
            // Let the current paired clip finish. Manual stage switches still cancel it.
        } else if let Some(lbl) = climax::trigger_climax(now, if climax_pad { "gamepad" } else { "keyboard" }) {
            activate_climax_body_clip(now);
            scene_toast("CLIMAX", lbl, 2.5);
        }
    }

    // Drain raw mouse deltas once so orbit camera & optional `kb_move_mod` never fight over them.
    let (mdx, mdy, mwheel) = if want_mouse { mouse::take_deltas() } else { (0, 0, 0) };

    // Scene cameras (orbit, both POVs, close-up): Mouse move + Mouse Wheel zoom, I/J/K/L + O/P keys, and Controller Right Stick + LT/RT
    let mut dyaw = 0.0f32;
    let mut dpitch = 0.0f32;
    let mut ddist = 0.0f32;
    let mut mouse_yaw = 0.0f32;
    let mut mouse_pitch = 0.0f32;
    let cam_mode = camera::mode();
    if want_mouse && !kb_move_held && camera::enabled() && cam_mode != camera::CamMode::Game {
        if mdx != 0 {
            mouse_yaw = (mdx as f32) * 0.0045;
        }
        if mdy != 0 {
            mouse_pitch = (mdy as f32) * 0.0038;
        }
        if mwheel != 0 && !wheel_consumed {
            // Scroll up (+120) zooms in (-dist), scroll down (-120) zooms out (+dist).
            ddist -= (mwheel as f32 / 120.0) * 0.18;
        }
    }
    if !kb_move_held {
        if keys.action_held(&binds, keybinds::Action::CamYawLeft) { dyaw -= 1.6 * dt; }
        if keys.action_held(&binds, keybinds::Action::CamYawRight) { dyaw += 1.6 * dt; }
        if keys.action_held(&binds, keybinds::Action::CamPitchUp) { dpitch += 1.2 * dt; }
        if keys.action_held(&binds, keybinds::Action::CamPitchDown) { dpitch -= 1.2 * dt; }
        if keys.action_held(&binds, keybinds::Action::CamZoomIn) { ddist -= 1.5 * dt; }
        if keys.action_held(&binds, keybinds::Action::CamZoomOut) { ddist += 1.5 * dt; }
    }
    if pad.connected()
        && !binds.any_action_mod_held(&pad)
        && cam_mode != camera::CamMode::Game
    {
        let (rx, ry) = pad.right_stick();
        let (lt, rt) = pad.triggers();
        dyaw += rx * 2.0 * dt;
        dpitch += ry * 1.4 * dt;
        ddist += (lt - rt) * 1.6 * dt;
    }
    if camera::enabled() {
        camera::adjust_view(cam_mode, dyaw, dpitch, ddist, mouse_yaw, mouse_pitch);
    }

    // Whole-scene positioning on KB+M: Hold `kb_move_mod` + WASD (move), E/Space (up), Q/C (down), Mouse X (rotate).
    if kb_move_held {
        let kx = (if keys.held(b'D' as i32) { 1.0f32 } else { 0.0 })
            - (if keys.held(b'A' as i32) { 1.0f32 } else { 0.0 });
        let ky = (if keys.held(b'W' as i32) { 1.0f32 } else { 0.0 })
            - (if keys.held(b'S' as i32) { 1.0f32 } else { 0.0 });
        let kz = (if keys.held(b'E' as i32) || keys.held(VK_SPACE as i32) { 1.0f32 } else { 0.0 })
            - (if keys.held(b'Q' as i32) || keys.held(b'C' as i32) { 1.0f32 } else { 0.0 });
        let kyaw = -(mdx as f32) * 0.0055;
        if kx != 0.0 || ky != 0.0 || kz != 0.0 || kyaw != 0.0 {
            let (cam_right, cam_fwd) = camera::horizontal_basis();
            let move_speed = 1.10 * dt;
            let z_speed = 0.85 * dt;
            let dxyz = cam_right
                .scale(kx * move_speed)
                .add(cam_fwd.scale(ky * move_speed))
                .add(Vec3::new(0.0, 0.0, kz * z_speed));
            apply_scene_nudge(dxyz, kyaw, false, false);
        }
    }

    // Whole-scene & individual-actor positioning on Controller:
    // - `RB + R3`: cycle nudge target (Whole Scene -> Actor 1 -> Actor 0 -> Whole Scene)
    // - `RB + L3` (`ResetPos`): reset active target (whole scene or selected actor)
    // - Hold `pad_move_mod` (`RB` by default) + Left Stick (XY), Right Stick / D-Pad (Z + Yaw)
    let mv_mod = binds.move_mod_mask();
    let cycle_nudge_target = || {
        let prev = NUDGE_MODE.load(Ordering::Relaxed);
        let next = match prev {
            2 => 1,
            1 => 0,
            _ => 2,
        };
        NUDGE_MODE.store(next, Ordering::Relaxed);
        let p_is_a1 = SESSION.lock().map(|s| s.player_is_actor1).unwrap_or(false);
        let lbl = match (next, p_is_a1) {
            (2, _) => "Whole Scene (Both)",
            (1, true) => "Player (Lucia)",
            (0, true) => "Partner",
            (1, false) => "Partner",
            _ => "Player (Jason)",
        };
        scene_toast("POSITION", &format!("Nudge target: {lbl}"), 2.0);
        tracing::info!("intimacy: alignment nudge target -> {lbl} ({next})");
    };
    if pad.connected()
        && mv_mod != 0
        && pad.bind_pressed_ex(mv_mod, gamepad::BTN_RTHUMB, scene_mods & !mv_mod)
    {
        cycle_nudge_target();
    }
    if pad_act_ex(keybinds::PadAction::ResetPos, scene_mods) {
        let cur_mode = NUDGE_MODE.load(Ordering::Relaxed);
        if cur_mode == 2 {
            if apply_scene_nudge(Vec3::ZERO, 0.0, true, true) {
                scene_toast("POSITION", "Scene position reset", 2.0);
            }
        } else {
            let target = cur_mode as usize;
            let _ = skeleton::nudge_actor(target, Vec3::ZERO, 0.0, true);
            if let Some((ped, pos, wyaw)) = skeleton::actor_world_transform(target) {
                undress::request_move_actor(ped, pos, wyaw);
            }
            scene_toast("POSITION", "Actor position reset", 2.0);
        }
    } else if pad.connected() && mv_mod != 0 && pad.held(mv_mod) {
        let (lx, ly) = pad.left_stick();
        let (rx, ry) = pad.right_stick();
        let dpad_z = (if pad.held(gamepad::BTN_DPAD_UP) { 1.0f32 } else { 0.0 })
            - (if pad.held(gamepad::BTN_DPAD_DOWN) { 1.0f32 } else { 0.0 });
        let dpad_yaw = (if pad.held(gamepad::BTN_DPAD_LEFT) { 1.0f32 } else { 0.0 })
            - (if pad.held(gamepad::BTN_DPAD_RIGHT) { 1.0f32 } else { 0.0 });
        let dz_in = if ry.abs() > 0.0 { ry } else { dpad_z };
        let yaw_in = if rx.abs() > 0.0 { -rx } else { dpad_yaw };
        if lx != 0.0 || ly != 0.0 || dz_in != 0.0 || yaw_in != 0.0 {
            let (cam_right, cam_fwd) = camera::horizontal_basis();
            let cur_mode = NUDGE_MODE.load(Ordering::Relaxed);
            if cur_mode == 2 {
                let move_speed = 1.10 * dt;
                let z_speed = 0.85 * dt;
                let yaw_speed = 1.65 * dt;
                let dxyz = cam_right
                    .scale(lx * move_speed)
                    .add(cam_fwd.scale(ly * move_speed))
                    .add(Vec3::new(0.0, 0.0, dz_in * z_speed));
                let dyaw = yaw_in * yaw_speed;
                apply_scene_nudge(dxyz, dyaw, false, false);
            } else {
                let target = cur_mode as usize;
                let move_speed = 0.38 * dt;
                let z_speed = 0.30 * dt;
                let yaw_speed = 1.20 * dt;
                let dxyz_w = cam_right
                    .scale(lx * move_speed)
                    .add(cam_fwd.scale(ly * move_speed))
                    .add(Vec3::new(0.0, 0.0, dz_in * z_speed));
                let (_, anchor_yaw) = skeleton::current_scene_anchor().unwrap_or((Vec3::ZERO, 0.0));
                let local_dxyz = dxyz_w.rotate_z(-anchor_yaw);
                let dyaw = yaw_in * yaw_speed;
                let _ = skeleton::nudge_actor(target, local_dxyz, dyaw, false);
                if let Some((ped, pos, wyaw)) = skeleton::actor_world_transform(target) {
                    undress::request_move_actor(ped, pos, wyaw);
                }
            }
        }
    }

    // Live erection angle adjustment (KB default Numpad 1/3 + optional KB+M combo or controller binds)
    if check_kb_scene(keybinds::Action::ErectDown, &mut wheel_consumed)
        || pad_act_ex(keybinds::PadAction::ErectDown, scene_mods)
    {
        let deg = skeleton::adjust_penis_bend(-5.0);
        tracing::info!("intimacy: penis bend -> {deg:+.0} deg");
    } else if check_kb_scene(keybinds::Action::ErectUp, &mut wheel_consumed)
        || pad_act_ex(keybinds::PadAction::ErectUp, scene_mods)
    {
        let deg = skeleton::adjust_penis_bend(5.0);
        tracing::info!("intimacy: penis bend -> {deg:+.0} deg");
    }

    // Live scene & actor alignment nudge (default Numpad, or Arrow/TKL preset, or custom intimacy-keys.ini)
    if check_kb_scene(keybinds::Action::NudgeTarget, &mut wheel_consumed) {
        cycle_nudge_target();
    }
    let shift_scene = keys.held(VK_SHIFT as i32)
        && !scene_kb_mods.as_slice().contains(&keybinds::VK_SHIFT);
    let mode = if shift_scene { 2 } else { NUDGE_MODE.load(Ordering::Relaxed) };
    let step = if mode == 2 { 0.05f32 } else { 0.02f32 };
    let mut n = Vec3::ZERO;
    if check_kb_scene(keybinds::Action::NudgeLeft, &mut wheel_consumed) { n.x -= step; }
    if check_kb_scene(keybinds::Action::NudgeRight, &mut wheel_consumed) { n.x += step; }
    if check_kb_scene(keybinds::Action::NudgeForward, &mut wheel_consumed) { n.y += step; }
    if check_kb_scene(keybinds::Action::NudgeBack, &mut wheel_consumed) { n.y -= step; }
    if check_kb_scene(keybinds::Action::NudgeDown, &mut wheel_consumed) { n.z -= step; }
    if check_kb_scene(keybinds::Action::NudgeUp, &mut wheel_consumed) { n.z += step; }
    let mut rot_step = 0.0f32;
    if check_kb_scene(keybinds::Action::NudgeRotLeft, &mut wheel_consumed) { rot_step += 15.0f32.to_radians(); }
    if check_kb_scene(keybinds::Action::NudgeRotRight, &mut wheel_consumed) { rot_step -= 15.0f32.to_radians(); }
    let reset = check_kb_scene(keybinds::Action::NudgeReset, &mut wheel_consumed);
    if reset || n != Vec3::ZERO || rot_step != 0.0 {
        if mode == 2 {
            let (cam_right, cam_fwd) = camera::horizontal_basis();
            let dxyz = cam_right
                .scale(n.x)
                .add(cam_fwd.scale(n.y))
                .add(Vec3::new(0.0, 0.0, n.z));
            if apply_scene_nudge(dxyz, rot_step, reset, true) && reset {
                scene_toast("POSITION", "Scene position reset", 2.0);
            }
        } else {
            let target = mode as usize;
            let (off, yaw) = skeleton::nudge_actor(target, n, rot_step, reset);
            if let Some((ped, pos, wyaw)) = skeleton::actor_world_transform(target) {
                undress::request_move_actor(ped, pos, wyaw);
            }
            tracing::info!(
                "intimacy: actor {target} alignment offset = ({:.3}, {:.3}, {:.3}), yaw={:.2}",
                off.x,
                off.y,
                off.z,
                yaw
            );
        }
    }

    // Drive DualSense USB HD Haptics & Adaptive Triggers synced to live scene state.
    let (cur_speed, cur_pack_idx, cur_stage_idx) = SESSION
        .lock()
        .map(|s| (s.speed, s.pack_idx, s.stage_idx))
        .unwrap_or((1.0, 0, 0));
    let stage_total = packs()
        .lock()
        .ok()
        .and_then(|g| g.get(cur_pack_idx).map(|p| p.stages.len().max(1)))
        .unwrap_or(1);
    let intensity = ((cur_stage_idx + 1) as f32 / stage_total as f32).clamp(0.25, 1.0);
    let blending = skeleton::is_blending();
    let orbit_zoom_active = camera::enabled()
        && camera::mode() == camera::CamMode::Orbit
        && pad.connected()
        && !binds.any_action_mod_held(&pad)
        && {
            let (lt, rt) = pad.triggers();
            lt > 0.05 || rt > 0.05
        };
    if !blending {
        let pelvis_dist = skeleton::actor_pelvis_distance();
        let mut fired_impact = false;
        if let Some(dist) = pelvis_dist {
            if let Ok(mut imp) = PELVIS_IMPACT.lock() {
                if let Some(strength) = imp.step(dist, dt, now) {
                    fired_impact = true;
                    LAST_THRUST_RUMBLE_MS.store(now, Ordering::Release);
                    haptics::trigger_impact_pulse(strength);
                    let rumble = trigger_pad_rumble_fallback(125, 110.0 + 135.0 * strength);
                    if !LOGGED_FIRST_THRUST_RUMBLE.swap(true, Ordering::AcqRel) {
                        tracing::info!(
                            "intimacy[rumble]: first thrust rumble fired (source=pelvis, dist={dist:.3}m, strength={strength:.2}, rumble={rumble})"
                        );
                    }
                }
            }
        }
        // Rhythmic fallback for poses where pelvises move together or stay close (e.g. oral/grinding):
        // ensures a steady speed-synced beat pulse if no discrete pelvis bottom-out fired recently.
        if !fired_impact {
            let cadence_ms = ((820.0 / cur_speed.clamp(0.4, 2.5)) as u64).clamp(280, 1400);
            let last_ms = LAST_THRUST_RUMBLE_MS.load(Ordering::Acquire);
            if last_ms == 0 || now.saturating_sub(last_ms) >= cadence_ms {
                LAST_THRUST_RUMBLE_MS.store(now, Ordering::Release);
                let beat_strength = (0.45 + 0.40 * intensity).clamp(0.45, 0.90);
                haptics::trigger_impact_pulse(beat_strength);
                let rumble = trigger_pad_rumble_fallback(105, 95.0 + 115.0 * intensity);
                if !LOGGED_FIRST_THRUST_RUMBLE.swap(true, Ordering::AcqRel) {
                    tracing::info!(
                        "intimacy[rumble]: first thrust rumble fired (source=rhythm, dist={pelvis_dist:?}, intensity={intensity:.2}, rumble={rumble})"
                    );
                }
            }
        }
    }
    haptics::set_state(true, false, cur_speed, intensity, blending);
    let trig_state = dualsense::classify_trigger_state(
        true,
        false,
        DS_TRIGGERS_ON.load(Ordering::Acquire),
        orbit_zoom_active,
        blending,
        cur_speed,
        intensity,
    );
    dualsense::update_triggers(rva::base(), trig_state);
}

extern "C" fn hook_propagate_frame_with_tick(frame: usize) {
    tick_frame();
    camera::hook_propagate_frame(frame);
}

fn env_on(name: &str) -> Option<bool> {
    std::env::var(name).ok().map(|v| {
        let s = v.trim();
        s == "1" || s.eq_ignore_ascii_case("true") || s.eq_ignore_ascii_case("yes")
    })
}

fn register_switches() {
    const JIGGLE_STRENGTH_STEP: i32 = 5;
    use bbc_mods::switches::{Choice, Slider, Switch, register, register_choice, register_slider};

    register(Switch {
        group: "Intimacy",
        key: "intimacy.enabled",
        label: "Intimacy Framework",
        help: "Enable paired animation framework (F7 after Mandy's sink, F8 replay near Mandy/NPC, [ ] stages, F6 camera, F10 exit).",
        get: || ENABLED.load(Ordering::Relaxed),
        set: |on| {
            ENABLED.store(on, Ordering::Relaxed);
            if !on {
                focus::clear();
                stop_scene("switch off");
                bootycall::request_abort();
                escort::request_abort("switch off");
                strip_club::request_abort("switch off");
            }
        },
    });
    register(Switch {
        group: "Intimacy",
        key: "intimacy.climax_adrenaline",
        label: "Post-Climax Adrenaline Rush",
        help: "After a climax event, fire the warm Adrenaline syringe screen tint at climax hit and apply the Overpowered boosts (health, stamina, and Focus fill and drain slower) on scene exit for about 30 seconds. Does not activate Focus slow-motion. Falls back to a full stamina restore if the syringe boost natives are unavailable. Off by default.",
        get: climax::adrenaline_enabled,
        set: climax::set_adrenaline_enabled,
    });
    register(Switch {
        group: "Intimacy",
        key: "intimacy.adrenaline_rush",
        label: "Adrenaline Rush",
        help: "Trigger a 30-second adrenaline syringe rush on demand (warm tint plus Overpowered health, stamina, and Focus boosts, or full stamina restore fallback). Automatically resets Off when it finishes or clears immediately when toggled Off. Off by default.",
        get: climax::standalone_adrenaline_enabled,
        set: climax::set_standalone_adrenaline_enabled,
    });
    register(Switch {
        group: "Intimacy",
        key: "intimacy.escort_dance",
        label: "Pole Dance & Street Twerk (Lucia)",
        help: "Let Lucia/Mandy/Vicki dance on real stripper poles ([Y/E]) and twerk anywhere on foot (T / LB+D-Pad Down).",
        get: escort::enabled,
        set: escort::set_enabled,
    });
    register(Switch {
        group: "Intimacy",
        key: "intimacy.escort_solicit",
        label: "Street Escort Solicitation",
        help: "When Lucia twerks outdoors by a road, a passing male NPC driver can pull up, negotiate a rate, drive to a secluded spot, engage in car sex, and pay real Wallet cash.",
        get: escort::solicit_enabled,
        set: escort::set_solicit_enabled,
    });
    register(Switch {
        group: "Intimacy",
        key: "intimacy.ambient_propositions",
        label: "Ambient NPC Propositions",
        help: "Off by default. In free roam, men can approach Lucia in clubs or on the street. Women can approach Jason in clubs.",
        get: ambient::enabled,
        set: ambient::set_enabled,
    });
    register(Switch {
        group: "Intimacy",
        key: "intimacy.strip_club_job",
        label: "Strip Club Job (Lucia)",
        help: "Clock in at Jack of Hearts, Delights Cabaret or NINE1NINE. Return to Floor keeps your shift active. Clock Out ends it.",
        get: strip_club::enabled,
        set: strip_club::set_enabled,
    });
    register(Switch {
        group: "Intimacy",
        key: "intimacy.club_happy_ending",
        label: "Strip Club VIP Happy Ending (Jason)",
        help: "Hold X on Xbox or B on the keyboard to accept a private dance offer. At Jack of Hearts, spend down to $250. At Delights and NINE1NINE, four tips make the offer free. Reads small areas of the game HUD locally.",
        get: strip_club::patron_enabled,
        set: strip_club::set_patron_enabled,
    });
    register_choice(Choice {
        group: "Intimacy",
        key: "intimacy.lucia_fappages_mode",
        label: "Lucia Fappages Mode",
        help: "Choose whether Lucia's Fappages app lists her as an escort/dancer taking paying apartment incall clients (earn cash + 3D tips) or hires male escorts (pay cash).",
        values: || vec![
            "Take Paying Clients (Earn Cash)".to_owned(),
            "Hire Male Escorts (Pay Cash)".to_owned(),
        ],
        get: fappages::lucia_fappages_mode_choice,
        set: fappages::set_lucia_fappages_mode_choice,
    });
    register(Switch {
        group: "Intimacy",
        key: "intimacy.mandy_sink",
        label: "Mandy Sink Mission Hook",
        help: "Offer to stay with Mandy after fixing her sink (COM_KBOS_NEIGHB) instead of Jason rejecting her.",
        get: mandy_sink::trigger_enabled,
        set: mandy_sink::set_trigger_enabled,
    });
    register(Switch {
        group: "Intimacy",
        key: "intimacy.mandy_bootycall",
        label: "Mandy Phone Contact (Bootycall)",
        help: "Add Mandy to Jason's native Contacts & WhatUp! apps after Pipework (COM_KBOS_NEIGHB) so you can text her anytime in free-roam.",
        get: phone::enabled,
        set: phone::set_enabled,
    });
    register(Switch {
        group: "Intimacy",
        key: "intimacy.free_scene_movement",
        label: "Free Scene Movement",
        help: "Allow whole-scene movement through walls, furniture and floors. Use Reset Position to return. Off by default.",
        get: || FREE_SCENE_MOVEMENT.load(Ordering::Relaxed),
        set: |on| {
            if FREE_SCENE_MOVEMENT.swap(on, Ordering::AcqRel) && !on && SCENE_ACTIVE.load(Ordering::Acquire) {
                RESET_FREE_MOVE.store(true, Ordering::Release);
            }
        },
    });
    register(Switch {
        group: "Intimacy",
        key: "intimacy.partner_prompts",
        label: "Jason & Lucia Prompts",
        help: "Show Spend Time, furniture, wall and car prompts between Jason and Lucia. Turning this off keeps Send Home, manual shortcuts and other contacts available.",
        get: bootycall::partner_prompts_enabled,
        set: bootycall::set_partner_prompts_enabled,
    });
    register(Switch {
        group: "Intimacy",
        key: "intimacy.safehouse_interactions",
        label: "Apartment Furniture Prompts",
        help: "Show contextual intimacy prompts on apartment & safehouse beds, couches, chairs, tables, counters, and walls (turn OFF to keep only Spend Time, cars/outdoors, and native bed/couch/TV prompts).",
        get: bootycall::safehouse_interactions_enabled,
        set: bootycall::set_safehouse_interactions_enabled,
    });
    register(Switch {
        group: "Intimacy",
        key: "intimacy.auto_undress",
        label: "Auto Undress Actors",
        help: "Automatically strip clothing layers defined by each stage, add Mandy's nude body pieces, and restore original outfits on exit.",
        get: || AUTO_UNDRESS.load(Ordering::Relaxed),
        set: |on| AUTO_UNDRESS.store(on, Ordering::Relaxed),
    });
    register(Switch {
        group: "Intimacy",
        key: "intimacy.erect_pose",
        label: "Male Genital Rig Posing",
        help: "Pose Jason's embedded MH_C_PenisBase..Tip bones upright during active scenes (Numpad 1/3 adjusts angle live).",
        get: skeleton::erect_enabled,
        set: skeleton::set_erect_enabled,
    });
    register(Switch {
        group: "Intimacy",
        key: "intimacy.climax_effects",
        label: "Ejaculate & Climax Effects",
        help: "Enable native ejaculation spurts, facial/pelvic aftermath drips, rhythmic shaft pulses, climax expressions, and peak moans (trigger mid-scene with C / LB+RS).",
        get: climax::enabled,
        set: climax::set_enabled,
    });
    register_choice(Choice {
        group: "Intimacy",
        key: "intimacy.climax_intensity",
        label: "Ejaculate Intensity",
        help: "Control climax burst volume & contraction pulse count (Subtle = 4 pulses, Standard = 5 pulses, Heavy = 6 pulses).",
        values: || climax::ClimaxIntensity::labels().iter().map(|&s| s.to_owned()).collect(),
        get: || climax::intensity() as usize,
        set: climax::set_intensity,
    });
    register_choice(Choice {
        group: "Intimacy",
        key: "intimacy.climax_auto",
        label: "Auto-Climax Timer",
        help: "Trigger climax manually anytime (C / LB+RS) or also fire automatically every 30s / 60s during active scenes.",
        values: || climax::AutoClimaxMode::labels().iter().map(|&s| s.to_owned()).collect(),
        get: || climax::auto_mode() as usize,
        set: climax::set_auto_mode,
    });
    register(Switch {
        group: "Intimacy",
        key: "intimacy.climax_end_scene",
        label: "End Scene After Climax",
        help: "When OFF (default), returns smoothly to the animation loop after cumming so you can keep going or switch stages. Turn ON to end the scene automatically after climax.",
        get: climax::end_scene_after,
        set: climax::set_end_scene_after,
    });
    register_slider(Slider {
        group: "Intimacy",
        key: "intimacy.breast_physics",
        label: "Breast Jiggle Strength",
        help: "Real-time 3D spring-damper physics strength on female breast bones (0% = off, 100% = default, 200% = max).",
        min: skeleton::JIGGLE_STRENGTH_MIN,
        max: skeleton::JIGGLE_STRENGTH_MAX,
        step: JIGGLE_STRENGTH_STEP,
        suffix: "%",
        legacy_on: Some(skeleton::JIGGLE_STRENGTH_DEFAULT),
        get: skeleton::breast_jiggle_strength,
        set: skeleton::set_breast_jiggle_strength,
    });
    register_slider(Slider {
        group: "Intimacy",
        key: "intimacy.butt_physics",
        label: "Booty Jiggle Strength",
        help: "Real-time 3D spring-damper physics strength on female butt and pelvis bones (0% = off, 100% = default, 200% = max).",
        min: skeleton::JIGGLE_STRENGTH_MIN,
        max: skeleton::JIGGLE_STRENGTH_MAX,
        step: JIGGLE_STRENGTH_STEP,
        suffix: "%",
        legacy_on: Some(skeleton::JIGGLE_STRENGTH_DEFAULT),
        get: skeleton::butt_jiggle_strength,
        set: skeleton::set_butt_jiggle_strength,
    });
    register(Switch {
        group: "Intimacy",
        key: "intimacy.auto_size_align",
        label: "Auto Size & Clip Alignment",
        help: "Live VICBBE/OBody-aware torso/limb clearance, vaginal/oral shaft aiming, and anti-protrusion depth guard.",
        get: skeleton::auto_size_align_enabled,
        set: skeleton::set_auto_size_align_enabled,
    });
    register(Switch {
        group: "Intimacy",
        key: "intimacy.scene_camera",
        label: "Scene Orbit & POV Camera",
        help: "Allow F6 / L1+R1 / LB+RB to cycle Free Orbit, Jason POV, Mandy POV, and Close-Up camera angles during scenes.",
        get: camera::enabled,
        set: camera::set_enabled,
    });
    register(Switch {
        group: "Intimacy",
        key: "intimacy.scene_toasts",
        label: "Scene Status Notifications",
        help: "Show on-screen popups when starting a scene or switching stage, camera/POV, speed, or outfit (turn OFF for a clean HUD).",
        get: || SCENE_TOASTS.load(Ordering::Relaxed),
        set: |on| SCENE_TOASTS.store(on, Ordering::Relaxed),
    });
    register_choice(Choice {
        group: "Intimacy",
        key: "intimacy.vocal_intensity",
        label: "Vocal Intensity",
        help: "Soft keeps the original voices. Normal adds occasional screams and grunts as scenes heat up. Wild adds them early and more often.",
        values: || audio::VocalIntensity::labels().iter().map(|&s| s.to_owned()).collect(),
        get: audio::vocal_intensity_idx,
        set: audio::set_vocal_intensity_idx,
    });
    register(Switch {
        group: "Intimacy",
        key: "intimacy.flirt",
        label: "Club & Street Flirting (Jason & Lucia)",
        help: "Show native Flirt prompts in Vice City clubs & on the streets — Jason flirts with women, Lucia with men. Smooth or bold lines with real rejection odds; take them home if they're into you!",
        get: || flirt::is_enabled(),
        set: |on| flirt::set_enabled(on),
    });
    register(Switch {
        group: "Intimacy",
        key: "intimacy.strangers",
        label: "Strangers (Jason's Phone)",
        help: "Save contacts after Jason flirts. Takes one portrait from the game window only. Stored on this PC. Turn off to hide the app and stop saving.",
        get: strangers::enabled,
        set: strangers::set_enabled,
    });
    register_choice(Choice {
        group: "Intimacy",
        key: "intimacy.flirt_difficulty",
        label: "Flirt Rejection Chance",
        help: "Adjust how often club & street women reject Jason's flirting (Pester dating app matches NEVER reject).",
        values: || flirt::FlirtDifficulty::labels().iter().map(|&s| s.to_owned()).collect(),
        get: || flirt::difficulty_idx(),
        set: |i| flirt::set_difficulty_idx(i),
    });
    register_choice(Choice {
        group: "Intimacy",
        key: "intimacy.flirt_difficulty_lucia",
        label: "Flirt Rejection Chance (Lucia)",
        help: "Adjust how often club & street men reject Lucia's flirting.",
        values: || flirt::FlirtDifficulty::labels().iter().map(|&s| s.to_owned()).collect(),
        get: || flirt::lucia_difficulty_idx(),
        set: |i| flirt::set_lucia_difficulty_idx(i),
    });
    register_choice(Choice {
        group: "Intimacy",
        key: "intimacy.rumble_level",
        label: "Controller Rumble",
        help: "Vibration strength (Off / Low / Medium / High) for thrust impacts, scene start, stage switches, and Flirt accepts across DualSense, Xbox, and Bluetooth controllers.",
        values: || RUMBLE_NAMES.iter().map(|&s| s.to_owned()).collect(),
        get: || RUMBLE_CHOICE.load(Ordering::Acquire),
        set: |i| RUMBLE_CHOICE.store(i.min(RUMBLE_NAMES.len() - 1), Ordering::Release),
    });
    register_choice(Choice {
        group: "Intimacy",
        key: "intimacy.dismiss_all_followers",
        label: "Dismiss All Followers",
        help: "Immediately dismiss your active companion and remove ALL NPC followers from the player's group.",
        values: || vec![
            "Ready (Step Right to Dismiss)".to_owned(),
            "Dismissing All Followers...".to_owned(),
        ],
        get: || usize::from(bootycall::is_dismiss_all_pending()),
        set: |i| {
            if i == 1 {
                if is_scene_active() {
                    stop_scene("dismiss all followers");
                }
                bootycall::request_dismiss_all_followers();
            }
        },
    });
    register_choice(Choice {
        group: "Intimacy",
        key: "intimacy.ds_haptics",
        label: "DualSense HD Haptics",
        help: "Strength of 48 kHz DualSense USB voice-coil haptic feedback synced to scene rhythm and stage transitions.",
        values: || HAPTICS_NAMES.iter().map(|&s| s.to_owned()).collect(),
        get: || DS_HAPTICS_CHOICE.load(Ordering::Acquire),
        set: |i| {
            DS_HAPTICS_CHOICE.store(i.min(HAPTICS_NAMES.len() - 1), Ordering::Release);
            apply_haptics_setting();
        },
    });
    register(Switch {
        group: "Intimacy",
        key: "intimacy.ds_triggers",
        label: "DualSense Adaptive Triggers",
        help: "Drives L2/R2 adaptive trigger feedback during active Intimacy scenes on PlayStation DualSense controllers.",
        get: || DS_TRIGGERS_ON.load(Ordering::Acquire),
        set: |on| {
            DS_TRIGGERS_ON.store(on, Ordering::Release);
            if !on {
                dualsense::update_triggers(rva::base(), dualsense::IntimacyTriggerState::Off);
            }
        },
    });
    register_choice(Choice {
        group: "Intimacy",
        key: "intimacy.pack",
        label: "Animation Pack",
        help: "Choose which drop-in animation pack from mods/intimacy/packs/ plays when a scene starts.",
        values: || {
            let Ok(g) = packs().lock() else { return vec!["default".into()] };
            if g.is_empty() {
                return vec!["MISSING! Extract mods/intimacy/packs/".into()];
            }
            g.iter().map(|p| format!("{} ({} stages)", p.name, p.stages.len())).collect()
        },
        get: || SELECTED_PACK.load(Ordering::Relaxed),
        set: |i| {
            SELECTED_PACK.store(i, Ordering::Relaxed);
            SELECTED_STAGE.store(0, Ordering::Relaxed);
        },
    });
    register_choice(Choice {
        group: "Intimacy",
        key: "intimacy.device_view",
        label: "Show Keybinds",
        help: "Shows only keyboard & mouse binds or only controller binds. Does not change presets or intimacy-keys.ini.",
        values: || vec!["Keyboard & Mouse".to_owned(), "Controller".to_owned()],
        get: device_view_get,
        set: device_view_set,
    });
    register_choice(Choice {
        group: "Intimacy",
        key: "intimacy.key_preset",
        label: "KB+M Preset",
        help: "Switch all VISF keyboard & mouse binds at once (Default Full KB, TKL/60% without Numpad, VODKA-Safe without F7/F10, or Custom in intimacy-keys.ini / BBC Mod Manager).",
        values: || vec![
            keybinds::Preset::Default.label().to_owned(),
            keybinds::Preset::Tkl.label().to_owned(),
            keybinds::Preset::VodkaSafe.label().to_owned(),
            keybinds::Preset::VodkaTkl.label().to_owned(),
            keybinds::Preset::Custom.label().to_owned(),
        ],
        get: || keybinds::current().preset as usize,
        set: |i| keybinds::apply_preset(keybinds::Preset::from_choice_idx(i)),
    });
    register_choice(Choice {
        group: "Intimacy",
        key: "intimacy.controller_swap",
        label: "Controller Preset",
        help: "Switch all VISF controller binds at once (Standard L1/LB Actions & R1/RB Move, Swapped R1/RB Actions & L1/LB Move, or Custom in BBC Mod Manager). Supports Xbox and PlayStation DualSense.",
        values: || vec![
            "Standard (L1/LB Actions / R1/RB Move)".to_owned(),
            "Swapped (R1/RB Actions / L1/LB Move)".to_owned(),
            "Custom (intimacy-keys.ini)".to_owned(),
        ],
        get: || match keybinds::current().detect_pad_preset() {
            "standard" => 0,
            "swapped" => 1,
            _ => 2,
        },
        set: |i| match i {
            0 => keybinds::set_controller_swap(false),
            1 => keybinds::set_controller_swap(true),
            _ => {}
        },
    });
    register_choice(Choice {
        group: "Intimacy",
        key: "intimacy.pad_spend_time",
        label: "Pad: Spend Time (Partner)",
        help: "Hardcoded to Hold L2 + Hold Triangle (LT+Y) for on-foot Spend Time and Bed/Couch/Chair/Table/Counter/Wall prompts.",
        values: || keybinds::pad_choice_values(keybinds::PadAction::SpendTime),
        get: || keybinds::pad_choice_get(keybinds::PadAction::SpendTime),
        set: |i| keybinds::pad_choice_set(keybinds::PadAction::SpendTime, i),
    });
    register_choice(Choice {
        group: "Intimacy",
        key: "intimacy.pad_send_home",
        label: "Pad: Dismiss Partner",
        help: "Optional custom controller combo to Send Mandy / Escort Home anytime during a hangout.",
        values: || keybinds::pad_choice_values(keybinds::PadAction::SendHome),
        get: || keybinds::pad_choice_get(keybinds::PadAction::SendHome),
        set: |i| keybinds::pad_choice_set(keybinds::PadAction::SendHome, i),
    });
    register_choice(Choice {
        group: "Intimacy",
        key: "intimacy.pad_quick_start",
        label: "Pad: Quick Start",
        help: "Controller combo to quick-start or replay a scene near Mandy or an escort (saved in intimacy-keys.ini).",
        values: || keybinds::pad_choice_values(keybinds::PadAction::QuickStart),
        get: || keybinds::pad_choice_get(keybinds::PadAction::QuickStart),
        set: |i| keybinds::pad_choice_set(keybinds::PadAction::QuickStart, i),
    });
    register_choice(Choice {
        group: "Intimacy",
        key: "intimacy.pad_end_scene",
        label: "Pad: End Scene",
        help: "Controller combo to end an active scene and restore outfits & camera.",
        values: || keybinds::pad_choice_values(keybinds::PadAction::EndScene),
        get: || keybinds::pad_choice_get(keybinds::PadAction::EndScene),
        set: |i| keybinds::pad_choice_set(keybinds::PadAction::EndScene, i),
    });
    register_choice(Choice {
        group: "Intimacy",
        key: "intimacy.pad_open_modal",
        label: "Pad: Choice Dialog",
        help: "Optional controller combo to open the native Choice Dialog.",
        values: || keybinds::pad_choice_values(keybinds::PadAction::OpenModal),
        get: || keybinds::pad_choice_get(keybinds::PadAction::OpenModal),
        set: |i| keybinds::pad_choice_set(keybinds::PadAction::OpenModal, i),
    });
    register_choice(Choice {
        group: "Intimacy",
        key: "intimacy.pad_next_stage",
        label: "Pad: Next Stage",
        help: "Controller combo to advance to the next animation stage.",
        values: || keybinds::pad_choice_values(keybinds::PadAction::NextStage),
        get: || keybinds::pad_choice_get(keybinds::PadAction::NextStage),
        set: |i| keybinds::pad_choice_set(keybinds::PadAction::NextStage, i),
    });
    register_choice(Choice {
        group: "Intimacy",
        key: "intimacy.pad_prev_stage",
        label: "Pad: Previous Stage",
        help: "Controller combo to go back to the previous animation stage.",
        values: || keybinds::pad_choice_values(keybinds::PadAction::PrevStage),
        get: || keybinds::pad_choice_get(keybinds::PadAction::PrevStage),
        set: |i| keybinds::pad_choice_set(keybinds::PadAction::PrevStage, i),
    });
    register_choice(Choice {
        group: "Intimacy",
        key: "intimacy.pad_speed_up",
        label: "Pad: Speed Up",
        help: "Controller combo to increase scene playback speed.",
        values: || keybinds::pad_choice_values(keybinds::PadAction::SpeedUp),
        get: || keybinds::pad_choice_get(keybinds::PadAction::SpeedUp),
        set: |i| keybinds::pad_choice_set(keybinds::PadAction::SpeedUp, i),
    });
    register_choice(Choice {
        group: "Intimacy",
        key: "intimacy.pad_speed_down",
        label: "Pad: Speed Down",
        help: "Controller combo to decrease scene playback speed.",
        values: || keybinds::pad_choice_values(keybinds::PadAction::SpeedDown),
        get: || keybinds::pad_choice_get(keybinds::PadAction::SpeedDown),
        set: |i| keybinds::pad_choice_set(keybinds::PadAction::SpeedDown, i),
    });
    register_choice(Choice {
        group: "Intimacy",
        key: "intimacy.pad_cycle_camera",
        label: "Pad: Cycle Camera",
        help: "Controller combo to cycle Orbit / POV / Close-Up camera angles.",
        values: || keybinds::pad_choice_values(keybinds::PadAction::CycleCamera),
        get: || keybinds::pad_choice_get(keybinds::PadAction::CycleCamera),
        set: |i| keybinds::pad_choice_set(keybinds::PadAction::CycleCamera, i),
    });
    register_choice(Choice {
        group: "Intimacy",
        key: "intimacy.pad_cycle_outfit",
        label: "Pad: Cycle Outfit",
        help: "Tap to cycle presets or reset custom clothes. Hold for individual clothing controls for each actor.",
        values: || keybinds::pad_choice_values(keybinds::PadAction::CycleOutfit),
        get: || keybinds::pad_choice_get(keybinds::PadAction::CycleOutfit),
        set: |i| keybinds::pad_choice_set(keybinds::PadAction::CycleOutfit, i),
    });
    register_choice(Choice {
        group: "Intimacy",
        key: "intimacy.pad_climax",
        label: "Pad: Climax / Ejaculate",
        help: "Controller combo to trigger ejaculation & climax effects mid-scene (default LB+RS, or RB+RS when swapped).",
        values: || keybinds::pad_choice_values(keybinds::PadAction::Climax),
        get: || keybinds::pad_choice_get(keybinds::PadAction::Climax),
        set: |i| keybinds::pad_choice_set(keybinds::PadAction::Climax, i),
    });
    register_choice(Choice {
        group: "Intimacy",
        key: "intimacy.pad_next_pack",
        label: "Pad: Next Pack",
        help: "Controller combo to jump to the next animation pack mid-scene.",
        values: || keybinds::pad_choice_values(keybinds::PadAction::NextPack),
        get: || keybinds::pad_choice_get(keybinds::PadAction::NextPack),
        set: |i| keybinds::pad_choice_set(keybinds::PadAction::NextPack, i),
    });
    register_choice(Choice {
        group: "Intimacy",
        key: "intimacy.pad_prev_pack",
        label: "Pad: Previous Pack",
        help: "Controller combo to jump to the previous animation pack mid-scene.",
        values: || keybinds::pad_choice_values(keybinds::PadAction::PrevPack),
        get: || keybinds::pad_choice_get(keybinds::PadAction::PrevPack),
        set: |i| keybinds::pad_choice_set(keybinds::PadAction::PrevPack, i),
    });
    register_choice(Choice {
        group: "Intimacy",
        key: "intimacy.pad_move_mod",
        label: "Pad: Move Scene (Hold)",
        help: "Controller button held with sticks/D-pad to move, lift, and rotate the whole scene.",
        values: || keybinds::pad_choice_values(keybinds::PadAction::MoveMod),
        get: || keybinds::pad_choice_get(keybinds::PadAction::MoveMod),
        set: |i| keybinds::pad_choice_set(keybinds::PadAction::MoveMod, i),
    });
    register_choice(Choice {
        group: "Intimacy",
        key: "intimacy.key_spend_time",
        label: "KB+M: Spend Time (Partner)",
        help: "Native keycap KB+M bind (e.g. Game Prompt F, E, Ctrl+E, Q+E) for 'Spend Time With Mandy / Escort' at a safehouse.",
        values: || keybinds::choice_values(keybinds::Action::SpendTime),
        get: || keybinds::choice_get(keybinds::Action::SpendTime),
        set: |i| keybinds::choice_set(keybinds::Action::SpendTime, i),
    });
    register_choice(Choice {
        group: "Intimacy",
        key: "intimacy.key_send_home",
        label: "KB+M: Dismiss Partner",
        help: "Native keycap KB+M bind (e.g. Game Prompt Space, Ctrl+R, Shift+R, Q+R) to Send Mandy / Escort Home.",
        values: || keybinds::choice_values(keybinds::Action::SendHome),
        get: || keybinds::choice_get(keybinds::Action::SendHome),
        set: |i| keybinds::choice_set(keybinds::Action::SendHome, i),
    });
    register_choice(Choice {
        group: "Intimacy",
        key: "intimacy.key_quick_start",
        label: "KB+M: Quick Start",
        help: "KB+M key, combo, or mouse button to quick-start or replay a scene near Mandy or an escort (saved in intimacy-keys.ini).",
        values: || keybinds::choice_values(keybinds::Action::QuickStart),
        get: || keybinds::choice_get(keybinds::Action::QuickStart),
        set: |i| keybinds::choice_set(keybinds::Action::QuickStart, i),
    });
    register_choice(Choice {
        group: "Intimacy",
        key: "intimacy.key_end_scene",
        label: "KB+M: End Scene",
        help: "KB+M key, combo, or mouse button to end an active scene and restore outfits & camera.",
        values: || keybinds::choice_values(keybinds::Action::EndScene),
        get: || keybinds::choice_get(keybinds::Action::EndScene),
        set: |i| keybinds::choice_set(keybinds::Action::EndScene, i),
    });
    register_choice(Choice {
        group: "Intimacy",
        key: "intimacy.key_open_modal",
        label: "KB+M: Choice Dialog",
        help: "KB+M key or combo to open the native Choice Dialog (saved in intimacy-keys.ini).",
        values: || keybinds::choice_values(keybinds::Action::OpenModal),
        get: || keybinds::choice_get(keybinds::Action::OpenModal),
        set: |i| keybinds::choice_set(keybinds::Action::OpenModal, i),
    });
    register_choice(Choice {
        group: "Intimacy",
        key: "intimacy.key_next_stage",
        label: "KB+M: Next Stage",
        help: "KB+M key, combo, mouse button, or scroll wheel to advance to the next animation stage.",
        values: || keybinds::choice_values(keybinds::Action::NextStage),
        get: || keybinds::choice_get(keybinds::Action::NextStage),
        set: |i| keybinds::choice_set(keybinds::Action::NextStage, i),
    });
    register_choice(Choice {
        group: "Intimacy",
        key: "intimacy.key_prev_stage",
        label: "KB+M: Previous Stage",
        help: "KB+M key, combo, mouse button, or scroll wheel to go back to the previous animation stage.",
        values: || keybinds::choice_values(keybinds::Action::PrevStage),
        get: || keybinds::choice_get(keybinds::Action::PrevStage),
        set: |i| keybinds::choice_set(keybinds::Action::PrevStage, i),
    });
    register_choice(Choice {
        group: "Intimacy",
        key: "intimacy.key_speed_up",
        label: "KB+M: Speed Up",
        help: "KB+M key, combo, or scroll wheel to increase scene playback speed.",
        values: || keybinds::choice_values(keybinds::Action::SpeedUp),
        get: || keybinds::choice_get(keybinds::Action::SpeedUp),
        set: |i| keybinds::choice_set(keybinds::Action::SpeedUp, i),
    });
    register_choice(Choice {
        group: "Intimacy",
        key: "intimacy.key_speed_down",
        label: "KB+M: Speed Down",
        help: "KB+M key, combo, or scroll wheel to decrease scene playback speed.",
        values: || keybinds::choice_values(keybinds::Action::SpeedDown),
        get: || keybinds::choice_get(keybinds::Action::SpeedDown),
        set: |i| keybinds::choice_set(keybinds::Action::SpeedDown, i),
    });
    register_choice(Choice {
        group: "Intimacy",
        key: "intimacy.key_cycle_camera",
        label: "KB+M: Cycle Camera",
        help: "KB+M key, combo, or mouse button to cycle Orbit / POV / Close-Up camera angles.",
        values: || keybinds::choice_values(keybinds::Action::CycleCamera),
        get: || keybinds::choice_get(keybinds::Action::CycleCamera),
        set: |i| keybinds::choice_set(keybinds::Action::CycleCamera, i),
    });
    register_choice(Choice {
        group: "Intimacy",
        key: "intimacy.key_cycle_outfit",
        label: "KB+M: Cycle Outfit",
        help: "Tap to cycle presets or reset custom clothes. Hold for individual clothing controls for each actor.",
        values: || keybinds::choice_values(keybinds::Action::CycleOutfit),
        get: || keybinds::choice_get(keybinds::Action::CycleOutfit),
        set: |i| keybinds::choice_set(keybinds::Action::CycleOutfit, i),
    });
    register_choice(Choice {
        group: "Intimacy",
        key: "intimacy.key_climax",
        label: "KB+M: Climax / Ejaculate",
        help: "KB+M key, combo, or mouse button to trigger ejaculation & climax effects mid-scene (default C).",
        values: || keybinds::choice_values(keybinds::Action::Climax),
        get: || keybinds::choice_get(keybinds::Action::Climax),
        set: |i| keybinds::choice_set(keybinds::Action::Climax, i),
    });
    register_choice(Choice {
        group: "Intimacy",
        key: "intimacy.key_next_pack",
        label: "KB+M: Next Pack",
        help: "KB+M key, combo, or mouse button to jump to the next animation pack mid-scene.",
        values: || keybinds::choice_values(keybinds::Action::NextPack),
        get: || keybinds::choice_get(keybinds::Action::NextPack),
        set: |i| keybinds::choice_set(keybinds::Action::NextPack, i),
    });
    register_choice(Choice {
        group: "Intimacy",
        key: "intimacy.key_prev_pack",
        label: "KB+M: Previous Pack",
        help: "KB+M key, combo, or mouse button to jump to the previous animation pack mid-scene.",
        values: || keybinds::choice_values(keybinds::Action::PrevPack),
        get: || keybinds::choice_get(keybinds::Action::PrevPack),
        set: |i| keybinds::choice_set(keybinds::Action::PrevPack, i),
    });
    register_choice(Choice {
        group: "Intimacy",
        key: "intimacy.key_move_mod",
        label: "KB+M: Move Scene (Hold)",
        help: "Optional KB+M modifier (Alt, Ctrl, Shift, RMB, Mouse4/5) held with WASD / E / Q + mouse drag to move, lift, and rotate the whole scene.",
        values: || keybinds::choice_values(keybinds::Action::MoveMod),
        get: || keybinds::choice_get(keybinds::Action::MoveMod),
        set: |i| keybinds::choice_set(keybinds::Action::MoveMod, i),
    });
    register_choice(Choice {
        group: "Intimacy",
        key: "intimacy.key_nudge_reset",
        label: "KB+M: Reset Position",
        help: "KB+M key, combo, or mouse button to reset scene & actor alignment offsets.",
        values: || keybinds::choice_values(keybinds::Action::NudgeReset),
        get: || keybinds::choice_get(keybinds::Action::NudgeReset),
        set: |i| keybinds::choice_set(keybinds::Action::NudgeReset, i),
    });
    register_choice(Choice {
        group: "Intimacy",
        key: "intimacy.key_erect_up",
        label: "KB+M: Erection Up",
        help: "KB+M key or combo to angle male genital pose upward during active scenes.",
        values: || keybinds::choice_values(keybinds::Action::ErectUp),
        get: || keybinds::choice_get(keybinds::Action::ErectUp),
        set: |i| keybinds::choice_set(keybinds::Action::ErectUp, i),
    });
    register_choice(Choice {
        group: "Intimacy",
        key: "intimacy.key_erect_down",
        label: "KB+M: Erection Down",
        help: "KB+M key or combo to angle male genital pose downward during active scenes.",
        values: || keybinds::choice_values(keybinds::Action::ErectDown),
        get: || keybinds::choice_get(keybinds::Action::ErectDown),
        set: |i| keybinds::choice_set(keybinds::Action::ErectDown, i),
    });
}

/// Installs the Intimacy Framework hooks before the title starts.
pub fn install(base: usize) {
    let _ = START_INSTANT.set(Instant::now());
    keybinds::init();
    if env_on("BBC_MOD_INTIMACY") == Some(false) {
        tracing::info!("intimacy: disabled by BBC_MOD_INTIMACY=0 (no hooks placed)");
        return;
    }
    if env_on("BBC_MOD_INTIMACY") == Some(true) {
        ENABLED.store(true, Ordering::Relaxed);
    }

    let hooks: &[(&str, usize, &[u8], usize, &AtomicUsize)] = &[
        (
            "crSkeleton::Update",
            RVA_CR_SKELETON_UPDATE,
            ENTRY_CR_SKELETON_UPDATE,
            skeleton::hook_skel_update as *const () as usize,
            &skeleton::ORIG_SKEL_UPDATE,
        ),
        (
            "crSkeleton::PoseAndUpdateFused",
            RVA_CR_SKELETON_POSE_UPDATE,
            ENTRY_CR_SKELETON_POSE_UPDATE,
            skeleton::hook_pose_update as *const () as usize,
            &skeleton::ORIG_POSE_UPDATE,
        ),
        (
            "crExpressions::ProcessAll (FaceEngine)",
            RVA_CR_EXPR_PROCESS_ALL,
            ENTRY_CR_EXPR_PROCESS_ALL,
            skeleton::hook_expr_process_all as *const () as usize,
            &skeleton::ORIG_EXPR_PROCESS_ALL,
        ),
        (
            "smhGroomInstance::UpdateBBox",
            RVA_SMH_UPDATE_BBOX,
            ENTRY_SMH_UPDATE_BBOX,
            skeleton::hook_update_groom_bbox as *const () as usize,
            &skeleton::ORIG_SMH_UPDATE_BBOX,
        ),
        (
            "smhGroomInstance::BuildSimDispatch (scene strand-hair sim suppression)",
            RVA_SMH_BUILD_SIM_DISPATCH,
            ENTRY_SMH_BUILD_SIM_DISPATCH,
            skeleton::hook_smh_build_sim_dispatch as *const () as usize,
            &skeleton::ORIG_SMH_BUILD_SIM_DISPATCH,
        ),
        (
            "CAnimDirectorComponentSecMo::SyncNodeFlags (scene cloth/secmo suppression)",
            RVA_SECMO_SYNC_NODE_FLAGS,
            ENTRY_SECMO_SYNC_NODE_FLAGS,
            skeleton::hook_secmo_sync_node_flags as *const () as usize,
            &skeleton::ORIG_SECMO_SYNC_NODE_FLAGS,
        ),
        (
            "CAnimDirectorComponentSecMo::InitNodeFlags (scene cloth/secmo init suppression)",
            RVA_SECMO_INIT_NODE_FLAGS,
            ENTRY_SECMO_INIT_NODE_FLAGS,
            skeleton::hook_secmo_init_node_flags as *const () as usize,
            &skeleton::ORIG_SECMO_INIT_NODE_FLAGS,
        ),
        (
            "camManager::PropagateFrame",
            RVA_PROPAGATE_FRAME,
            ENTRY_PROPAGATE_FRAME,
            hook_propagate_frame_with_tick as *const () as usize,
            &camera::ORIG_PROPAGATE,
        ),
        (
            "aud_speech_line_play_q",
            RVA_AUD_SPEECH_PLAY,
            ENTRY_AUD_SPEECH_PLAY,
            mandy_sink::hook_speech_line_play as *const () as usize,
            &mandy_sink::ORIG_SPEECH_PLAY,
        ),
        (
            "scrThread::UpdateAll (Pipework mission pause)",
            RVA_SCR_UPDATE_ALL,
            ENTRY_SCR_UPDATE_ALL,
            mandy_sink::hook_scr_update_all as *const () as usize,
            &mandy_sink::ORIG_SCR_UPDATE_ALL,
        ),
        (
            "CControl::Update (scene gameplay control lock)",
            rva::RVA_CONTROL_UPDATE,
            rva::ENTRY_CONTROL_UPDATE,
            mandy_sink::hook_control_update as *const () as usize,
            &mandy_sink::ORIG_CONTROL_UPDATE,
        ),
        (
            "scrFiberScheduler::DrainPending (Pipework async fibers)",
            RVA_SCR_FIBER_DRAIN,
            ENTRY_SCR_FIBER_DRAIN,
            mandy_sink::hook_scr_fiber_drain as *const () as usize,
            &mandy_sink::ORIG_SCR_FIBER_DRAIN,
        ),
        (
            "CConversationDirector::Update (Pipework dialogue pause)",
            RVA_CONV_DIR_UPDATE,
            ENTRY_CONV_DIR_UPDATE,
            mandy_sink::hook_conv_dir_update as *const () as usize,
            &mandy_sink::ORIG_CONV_DIR_UPDATE,
        ),
        (
            "audNorthAudioEngine::UnPause (Phase B speech-only audio pause)",
            RVA_AUDIO_UNPAUSE,
            ENTRY_AUDIO_UNPAUSE,
            mandy_sink::hook_audio_unpause as *const () as usize,
            &mandy_sink::ORIG_AUDIO_UNPAUSE,
        ),
        (
            "ComputeSpeechTimerId (isolate gameplay speech onto Timer[6])",
            RVA_COMPUTE_SPEECH_TIMER_ID,
            ENTRY_COMPUTE_SPEECH_TIMER_ID,
            mandy_sink::hook_compute_speech_timer_id as *const () as usize,
            &mandy_sink::ORIG_COMPUTE_SPEECH_TIMER_ID,
        ),
        (
            "StopLiveSpeech (intimacy vocalization stop-reason observer)",
            RVA_STOP_LIVE_SPEECH,
            ENTRY_STOP_LIVE_SPEECH,
            audio::hook_stop_live_speech as *const () as usize,
            &audio::ORIG_STOP_LIVE_SPEECH,
        ),
        (
            "CAnimSceneManager::Update (Pipework AnimScene pause)",
            RVA_ANIM_SCENE_MGR_UPDATE,
            ENTRY_ANIM_SCENE_MGR_UPDATE,
            mandy_sink::hook_anim_scene_mgr_update as *const () as usize,
            &mandy_sink::ORIG_ANIM_SCENE_MGR_UPDATE,
        ),
        (
            "CAnimSceneManager::UpdateStage (Pipework AnimScene transform pause)",
            RVA_ANIM_SCENE_UPDATE_STAGE,
            ENTRY_ANIM_SCENE_UPDATE_STAGE,
            mandy_sink::hook_anim_scene_update_stage as *const () as usize,
            &mandy_sink::ORIG_ANIM_SCENE_UPDATE_STAGE,
        ),
        (
            "CAnimSceneManager::UpdateEventsStage (Pipework AnimScene events 0..8)",
            RVA_ANIM_SCENE_EVENTS_STAGE,
            ENTRY_ANIM_SCENE_EVENTS_STAGE,
            mandy_sink::hook_anim_scene_events_stage as *const () as usize,
            &mandy_sink::ORIG_ANIM_SCENE_EVENTS_STAGE,
        ),
        (
            "CAnimSceneEntity::UpdateAllStages (Pipework AnimSceneEntity list)",
            RVA_ANIM_SCENE_ENTITY_STAGE,
            ENTRY_ANIM_SCENE_ENTITY_STAGE,
            mandy_sink::hook_anim_scene_entity_stage as *const () as usize,
            &mandy_sink::ORIG_ANIM_SCENE_ENTITY_STAGE,
        ),
        (
            "aiTaskTree::UpdateTask (per-actor CTask freeze)",
            RVA_AI_TASK_UPDATE,
            ENTRY_AI_TASK_UPDATE,
            mandy_sink::hook_ai_task_update as *const () as usize,
            &mandy_sink::ORIG_AI_TASK_UPDATE,
        ),
        (
            "fwAnimDirector::UpdateMotionTree (per-actor clip freeze)",
            RVA_ANIM_DIR_UPDATE_MOTION,
            ENTRY_ANIM_DIR_UPDATE_MOTION,
            mandy_sink::hook_anim_dir_update_motion as *const () as usize,
            &mandy_sink::ORIG_ANIM_DIR_UPDATE_MOTION,
        ),
        (
            "Native::GET_GAME_TIMER (script pause-delta compensation)",
            RVA_NATIVE_GET_GAME_TIMER,
            ENTRY_NATIVE_SIMPLE_TIMER,
            mandy_sink::hook_native_get_game_timer as *const () as usize,
            &mandy_sink::ORIG_NATIVE_GET_GAME_TIMER,
        ),
        (
            "Native::GET_UNSCALED_TIMER (script pause-delta compensation)",
            RVA_NATIVE_GET_UNSCALED_TIMER,
            ENTRY_NATIVE_SIMPLE_TIMER,
            mandy_sink::hook_native_get_unscaled_timer as *const () as usize,
            &mandy_sink::ORIG_NATIVE_GET_UNSCALED_TIMER,
        ),
        (
            "Native::GET_FRAME_COUNT (script pause-delta compensation)",
            RVA_NATIVE_GET_FRAME_COUNT,
            ENTRY_NATIVE_SIMPLE_TIMER,
            mandy_sink::hook_native_get_frame_count as *const () as usize,
            &mandy_sink::ORIG_NATIVE_GET_FRAME_COUNT,
        ),
        (
            "Native::GET_GAME_TIMER_SECS (script pause-delta compensation)",
            RVA_NATIVE_GET_GAME_TIMER_SECS,
            ENTRY_NATIVE_GET_GAME_TIMER_SECS,
            mandy_sink::hook_native_get_game_timer_secs as *const () as usize,
            &mandy_sink::ORIG_NATIVE_GET_GAME_TIMER_SECS,
        ),
        (
            "CPed::SetMatrix (locked actor snap-back guard)",
            RVA_PED_SET_MATRIX,
            ENTRY_PED_SET_MATRIX,
            undress::hook_ped_set_matrix as *const () as usize,
            &undress::ORIG_PED_SET_MATRIX,
        ),
        (
            "CEntity::SetPosition (locked actor snap-back guard)",
            RVA_ENTITY_SET_POSITION,
            ENTRY_ENTITY_SET_POSITION,
            undress::hook_entity_set_position as *const () as usize,
            &undress::ORIG_ENTITY_SET_POSITION,
        ),
        (
            "CanPedBeDeleted (active scene partner despawn guard)",
            RVA_CAN_PED_BE_DELETED,
            ENTRY_CAN_PED_BE_DELETED,
            undress::hook_can_ped_be_deleted as *const () as usize,
            &undress::ORIG_CAN_PED_BE_DELETED,
        ),
        (
            "CEntity::QueueDestroy (active scene partner destroy guard)",
            RVA_QUEUE_DESTROY_ENTITY,
            ENTRY_QUEUE_DESTROY_ENTITY,
            undress::hook_queue_destroy_entity as *const () as usize,
            &undress::ORIG_QUEUE_DESTROY_ENTITY,
        ),
        (
            "CPed::Destroy (direct ped destroy guard)",
            RVA_DESTROY_PED,
            ENTRY_DESTROY_PED,
            undress::hook_destroy_ped as *const () as usize,
            &undress::ORIG_DESTROY_PED,
        ),
        (
            "CVehicle::Destroy (direct vehicle destroy guard)",
            RVA_DESTROY_VEHICLE,
            ENTRY_DESTROY_VEHICLE,
            undress::hook_destroy_vehicle as *const () as usize,
            &undress::ORIG_DESTROY_VEHICLE,
        ),
        (
            "ReqApply (own atomic outfit allow-list)",
            rva::RVA_REQ_APPLY,
            rva::ENTRY_REQ_APPLY,
            undress::hook_req_apply as *const () as usize,
            &undress::ORIG_REQ_APPLY,
        ),
        (
            "APPLY_OUTFIT (stripped scene actor anti-redress guard)",
            rva::RVA_APPLY_OUTFIT,
            rva::ENTRY_APPLY_OUTFIT,
            undress::hook_apply_outfit as *const () as usize,
            &undress::ORIG_APPLY_OUTFIT,
        ),
        (
            "UIEventBus::Dispatch (native modal choice)",
            RVA_UI_EVENT_BUS_DISPATCH,
            ENTRY_UI_EVENT_BUS_DISPATCH,
            native_ui::hook_ui_event_dispatch as *const () as usize,
            &native_ui::ORIG_UI_EVENT_DISPATCH,
        ),
        (
            "UIItemCreator::OnFullRefresh (native Contacts & WhatUp! Mandy injection)",
            RVA_UI_ITEM_CREATOR_FULL_REFRESH,
            ENTRY_UI_ITEM_CREATOR_FULL_REFRESH,
            phone::hook_ui_item_creator_full_refresh as *const () as usize,
            &phone::ORIG_UI_ITEM_CREATOR_FULL_REFRESH,
        ),
        (
            "UIItemCreator::OnCollectionChanged (Mandy chatroom protection)",
            RVA_UI_ITEM_CREATOR_COLL_CHANGED,
            ENTRY_UI_ITEM_CREATOR_COLL_CHANGED,
            phone::hook_ui_item_creator_coll_changed as *const () as usize,
            &phone::ORIG_UI_ITEM_CREATOR_COLL_CHANGED,
        ),
        (
            "UIObjTemplate::OnFullRefresh (Mandy phone binding probe)",
            RVA_UI_OBJ_TEMPLATE_FULL_REFRESH,
            ENTRY_UI_OBJ_TEMPLATE_FULL_REFRESH,
            phone::hook_ui_obj_template_full_refresh as *const () as usize,
            &phone::ORIG_UI_OBJ_TEMPLATE_FULL_REFRESH,
        ),
        (
            "UIDataModelPath::Canonicalize (Mandy chatroom native binding router)",
            RVA_UI_DATAMODEL_PATH_CANONICALIZE,
            ENTRY_UI_DATAMODEL_PATH_CANONICALIZE,
            phone::hook_ui_datamodel_path_canonicalize as *const () as usize,
            &phone::ORIG_UI_DATAMODEL_PATH_CANONICALIZE,
        ),
        (
            "UIDataModel::PushPropertyToTarget (Fappages home screen app banner)",
            RVA_UI_DATAMODEL_PUSH_PROP,
            ENTRY_UI_DATAMODEL_PUSH_PROP,
            fappages::hook_ui_datamodel_push_prop as *const () as usize,
            &fappages::ORIG_UI_DATAMODEL_PUSH_PROP,
        ),
        (
            "IsJumpOrClimbBlocked (club shift stage climb unlock)",
            RVA_IS_JUMP_OR_CLIMB_BLOCKED,
            ENTRY_IS_JUMP_OR_CLIMB_BLOCKED,
            strip_club::hook_is_jump_or_climb_blocked as *const () as usize,
            &strip_club::ORIG_IS_JUMP_OR_CLIMB_BLOCKED,
        ),
        (
            "IsPosInRestrictedClimbZone (club shift stage ledge unlock)",
            RVA_IS_POS_IN_RESTRICTED_CLIMB_ZONE,
            ENTRY_IS_POS_IN_RESTRICTED_CLIMB_ZONE,
            strip_club::hook_is_pos_in_restricted_climb_zone as *const () as usize,
            &strip_club::ORIG_IS_POS_IN_RESTRICTED_CLIMB_ZONE,
        ),
        (
            "ProcessPedBlockingVolumePushOut (club shift stage surface unlock)",
            RVA_PROCESS_PED_BLOCKING_PUSH_OUT,
            ENTRY_PROCESS_PED_BLOCKING_PUSH_OUT,
            strip_club::hook_process_ped_blocking_push_out as *const () as usize,
            &strip_club::ORIG_PROCESS_PED_BLOCKING_PUSH_OUT,
        ),
    ];

    let total_hooks = hooks.len() + 2;
    BASE.store(base, Ordering::Release);
    if let Err(e) = verify_all_entries(base) {
        tracing::warn!(
            "intimacy: entry-byte check failed ({e}) — 0/{total_hooks} hooks placed (different game build?)"
        );
        return;
    }

    let mut placed = 0usize;
    for &(name, rva, entry, hook_fn, orig) in hooks {
        match bbc_mods::host::detour(base + rva, entry, hook_fn, orig) {
            Ok(()) => placed += 1,
            Err(e) => tracing::warn!("intimacy: failed to hook {name} (+{rva:#x}): {e}"),
        }
    }
    if [ &mandy_sink::ORIG_NATIVE_GET_GAME_TIMER, &mandy_sink::ORIG_NATIVE_GET_FRAME_COUNT,
         &mandy_sink::ORIG_NATIVE_GET_UNSCALED_TIMER, &mandy_sink::ORIG_NATIVE_GET_GAME_TIMER_SECS ]
        .iter().any(|slot|slot.load(Ordering::Acquire)!=0) && bbc_mods::frame::subscribe(undress::script_frame) {
        bbc_mods::frame::enable();
        tracing::info!("BBC script frame service ready on existing clock callbacks");
    }
    let push_was_hooked = !rva::check_bytes(base + RVA_UI_SCRIPT_EVENT_PUSH, ENTRY_UI_SCRIPT_EVENT_PUSH);
    match bbc_mods::host::detour(
        base + RVA_UI_SCRIPT_EVENT_PUSH,
        ENTRY_UI_SCRIPT_EVENT_PUSH,
        phone::hook_ui_script_event_push as *const () as usize,
        &phone::ORIG_UI_SCRIPT_EVENT_PUSH,
    ) {
        Ok(()) => {
            placed += 1;
            if push_was_hooked {
                tracing::info!("intimacy: chained UIScriptEventMgr::PushEvent (+{RVA_UI_SCRIPT_EVENT_PUSH:#x}) cleanly ahead of existing detour");
            }
        }
        Err(e) => tracing::warn!("intimacy: failed to hook UIScriptEventMgr::PushEvent (+{RVA_UI_SCRIPT_EVENT_PUSH:#x}): {e}"),
    }
    match bbc_mods::host::detour_rip(
        base + RVA_EVERY_FRAME_STREAM,
        ENTRY_EVERY_FRAME_STREAM,
        RIP_REL_EVERY_FRAME_STREAM,
        undress::hook_every_frame_stream as *const () as usize,
        &undress::ORIG_EVERY_FRAME_STREAM,
    ) {
        Ok(()) => placed += 1,
        Err(e) => tracing::warn!(
            "intimacy: failed to hook EveryFrameStreamTick (+{RVA_EVERY_FRAME_STREAM:#x}): {e}"
        ),
    }

    encore::install(base);
    focus::init(base);
    native_ui::register_labels();
    phone::register_labels();
    fappages::register_labels();
    pester::register_labels();
    let pack_count = packs().lock().map(|g| g.len()).unwrap_or(0);
    let _ = climax_pack();
    ocum_d3d12::install();
    mouse::start();
    let (pad_ok, ds_trig_ok) = dualsense::install_pad_hooks(base);
    strangers_textures::install(base);
    register_switches();
    apply_haptics_setting();
    let _ = Duration::from_millis(0);
    let ini_display = bbc_mods::switches::resolved_ini_path()
        .map(|p| p.display().to_string())
        .unwrap_or_else(|| "<none>".into());
    tracing::info!(
        "intimacy: {placed}/{total_hooks} hooks placed + pad={pad_ok} ds_trig={ds_trig_ok} ({pack_count} animation pack(s) ready, enabled={}, phone={}, fappages={}, pester={}, ds_haptics={}, ds_triggers={}, ini={ini_display})",
        is_enabled(),
        phone::enabled(),
        fappages::is_enabled(),
        pester::is_enabled(),
        HAPTICS_NAMES[DS_HAPTICS_CHOICE.load(Ordering::Acquire)],
        DS_TRIGGERS_ON.load(Ordering::Acquire),
    );
}

#[cfg(test)]
mod anchor_filter_tests {
    use super::*;

    fn stub_actor(rig_kind: u16) -> crate::pack::ActorClip {
        crate::pack::ActorClip { root_offset: Vec3::ZERO, root_yaw: 0.0, rig_kind, butt_jiggle_limit_pct: None, tracks: vec![] }
    }

    fn stub_pack(id: &str, anchor_type: &str) -> AnimPack {
        AnimPack {
            id: id.into(),
            name: id.into(),
            anchor_type: anchor_type.into(),
            first_person_pack: false,
            stages: vec![crate::pack::Stage {
                id: "initial".into(),
                label: "Initial".into(),
                strip: crate::pack::StripLevel::Full,
                default_speed: 1.0,
                penis_bend_deg: 0.0,
                oral_mouth_open: 0.0,
                oral_role: crate::pack::OralRole::None,
                contact_mode: crate::pack::ContactMode::Vaginal,
                depth_limit_m: 0.145,
                baked_alignment: false,
                clip: crate::pack::PanimClip { fps: 30.0, frame_count: 1, duration: 0.0, looping: true, actors: vec![stub_actor(0), stub_actor(1)] },
            }],
        }
    }

    #[test]
    fn new_foot_packs_share_navigation_with_existing_packs() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("packs");
        let packs: Vec<_> = [
            "foot_pleasure", "crib_table", "pair_ff", "threesome_mff",
            "foot_balance", "foot_edge", "foot_tandem",
        ].into_iter().map(|id| pack::load_pack_dir(&root.join(id)).unwrap()).collect();
        for (old, new, filter, count, first) in [
            (0, 4, None, 14, "Raised Leg"),
            (0, 4, Some("bed"), 14, "Raised Leg"),
            (1, 5, Some("table"), 1, "Table Edge"),
            (2, 6, Some("pair_ff"), 1, "Kneeling Kiss"),
        ] {
            assert_eq!(jump_to_pack(&packs, old, filter, 1), Some((new, 0, 2, 2)));
            assert_eq!(jump_to_pack(&packs, new, filter, -1), Some((old, 0, 1, 2)));
            assert_eq!(packs[new].stages[0].label, first);
            for stage in 0..count {
                let next = if stage + 1 == count { (old, 0, 1, 2) } else { (new, stage + 1, 2, 2) };
                assert_eq!(step_stage_across_packs(&packs, new, stage, filter, 1), Some(next));
                assert_eq!(step_stage_across_packs(&packs, next.0, next.1, filter, -1),
                    Some((new, stage, 2, 2)));
            }
        }
        assert_eq!(packs[4].stages[13].label, "Shoulder Rest");
        assert_eq!(jump_to_pack(&packs, 3, Some("trio_mff"), 1), None);
    }

    #[test]
    fn actual_guest_packs_stay_with_the_selected_cast() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("packs");
        let mut packs: Vec<_> = ["foot_pleasure", "pair_ff", "threesome_mff",
            "threesome_mmf", "threesome_fff", "foot_worship"].into_iter()
            .map(|id| pack::load_pack_dir(&root.join(id)).unwrap()).collect();
        for (index, anchor, count) in [(2, "trio_mff", 23), (3, "trio_mmf", 3), (4, "trio_fff", 3)] {
            let filter = Some(anchor);
            assert!(roster_matches(Some(anchor), filter));
            assert!(!roster_matches(Some(anchor), None));
            assert!(!roster_matches(Some(anchor), Some("bed")));
            assert!(!roster_matches(None, Some(anchor)));
            for preferred in 0..packs.len() {
                assert_eq!(select_matching_pack_index(&packs, preferred, filter, true, true), Some(index));
            }
            for stage in 0..count {
                for delta in [-1, 1] {
                    let expected = (stage as isize + delta).rem_euclid(count as isize) as usize;
                    assert_eq!(step_stage_across_packs(&packs, index, stage, filter, delta), Some((index, expected, 1, 1)));
                    assert_eq!(jump_to_pack(&packs, index, filter, delta), None);
                }
            }
            assert_eq!(step_stage_across_packs(&packs, 0, 0, filter, 1), None);
        }
        assert!(!roster_matches(Some("trio_mff"), Some("trio_fff")));
        assert_eq!(select_matching_pack_index(&packs, 2, None, false, true), Some(0));
        assert_eq!(jump_to_pack(&packs, 0, None, 1), Some((5, 0, 2, 2)));
        assert_eq!(select_matching_pack_index(&packs, 4, Some("pair_ff"), true, true), Some(1));
        packs[2].stages[1].clip.actors.pop();
        assert_eq!(select_matching_pack_index(&packs, 2, Some("trio_mff"), false, false), None);
    }

    #[test]
    fn anchor_filter_selects_strictly_matching_packs() {
        let list = vec![
            stub_pack("mandy_bedroom_core", "bed"),
            stub_pack("crib_couch", "couch"),
            stub_pack("crib_chair", "chair"),
            stub_pack("crib_table", "table"),
            stub_pack("crib_bed_extra", "bed"),
            stub_pack("public_wall", "wall"),
            stub_pack("car_front", "car_front"),
            stub_pack("car_rear", "car_rear"),
        ];
        // Standing/free-roam (`None`) must return bed/general packs, never couch/chair/table/wall/car.
        assert_eq!(select_matching_pack_index(&list, 1, None, false, false), Some(0));
        assert_eq!(select_matching_pack_index(&list, 4, None, false, false), Some(4));
        // Context-specific furniture, wall & car filters strictly select matching anchor_type.
        assert_eq!(select_matching_pack_index(&list, 0, Some("couch"), false, false), Some(1));
        assert_eq!(select_matching_pack_index(&list, 0, Some("chair"), false, false), Some(2));
        assert_eq!(select_matching_pack_index(&list, 0, Some("table"), false, false), Some(3));
        assert_eq!(select_matching_pack_index(&list, 1, Some("bed"), false, false), Some(0));
        assert_eq!(select_matching_pack_index(&list, 0, Some("wall"), false, false), Some(5));
        assert_eq!(select_matching_pack_index(&list, 0, Some("car_front"), false, false), Some(6));
        assert_eq!(select_matching_pack_index(&list, 0, Some("car_rear"), false, false), Some(7));
        // Unknown anchor_type must return None (zero silent fallback).
        assert_eq!(select_matching_pack_index(&list, 0, Some("hot_tub"), false, false), None);

        // Role-decoupled pairing check: Jason -> (player, partner), Lucia -> (partner, player)
        let j_roles = resolve_scene_roles_for(0x1000, 0x2000, false);
        assert_eq!(j_roles, SceneRoles { actor0: 0x1000, actor1: 0x2000, player_is_actor1: false });
        let l_roles = resolve_scene_roles_for(0x1000, 0x2000, true);
        assert_eq!(l_roles, SceneRoles { actor0: 0x2000, actor1: 0x1000, player_is_actor1: true });

        // Lucia auto-prioritizes `lucia_*` packs unless the player manually switched packs.
        let mut with_lucia = list;
        with_lucia.push(stub_pack("lucia_pleasure_bed", "bed"));
        with_lucia.push(stub_pack("lucia_furniture_pleasure", "couch"));
        assert_eq!(select_matching_pack_index(&with_lucia, 0, None, true, false), Some(8));
        assert_eq!(select_matching_pack_index(&with_lucia, 0, Some("bed"), true, false), Some(8));
        assert_eq!(select_matching_pack_index(&with_lucia, 1, Some("couch"), true, false), Some(9));
        assert_eq!(select_matching_pack_index(&with_lucia, 0, None, true, true), Some(0));
        assert_eq!(select_matching_pack_index(&with_lucia, 0, None, false, false), Some(0));

        // Seamless cross-pack stage cycling across matching bed packs (Lucia -> Jason bedroom packs).
        let stub_with_stages = |id: &str, anchor: &str, count: usize| {
            let mut p = stub_pack(id, anchor);
            p.stages.resize(count, p.stages[0].clone());
            p
        };
        let multi = vec![
            stub_with_stages("mandy_bedroom_core", "bed", 11),
            stub_with_stages("lucia_pleasure_bed", "bed", 14),
            stub_with_stages("crib_couch", "couch", 10),
            stub_with_stages("lucia_femdom_riding", "bed", 12),
        ];
        assert_eq!(jump_to_pack(&multi, 1, None, 1), Some((3, 0, 3, 3)));
        assert_eq!(jump_to_pack(&multi, 0, None, -1), Some((3, 0, 3, 3)));
        assert_eq!(jump_to_pack(&multi, 2, Some("couch"), 1), None);
        // Within `lucia_pleasure_bed` (idx 1, bed pack 2/3)
        assert_eq!(step_stage_across_packs(&multi, 1, 0, None, 1), Some((1, 1, 2, 3)));
        // Past last stage of `lucia_pleasure_bed` -> seamlessly enters `lucia_femdom_riding` (idx 3, stage 0)
        assert_eq!(step_stage_across_packs(&multi, 1, 13, None, 1), Some((3, 0, 3, 3)));
        // Past last stage of `lucia_femdom_riding` -> seamlessly enters `mandy_bedroom_core` (idx 0, stage 0)
        assert_eq!(step_stage_across_packs(&multi, 3, 11, None, 1), Some((0, 0, 1, 3)));
        // Stepping backward from stage 0 of `mandy_bedroom_core` -> wraps to last stage of `lucia_femdom_riding`
        assert_eq!(step_stage_across_packs(&multi, 0, 0, None, -1), Some((3, 11, 3, 3)));
        // Single matching couch pack wraps within itself
        assert_eq!(step_stage_across_packs(&multi, 2, 9, Some("couch"), 1), Some((2, 0, 1, 1)));
    }
}

#[cfg(test)]
#[test]
fn speed_override_tracks_positions_until_scene_end() {
    assert_eq!(chosen_speed(0.8), 0.8);
    USER_SPEED.store(1.6_f32.to_bits(), Ordering::Relaxed);
    assert_eq!(chosen_speed(0.8), 1.6);
    assert_eq!(chosen_speed(1.1), 1.6);
    USER_SPEED.store(0, Ordering::Relaxed);
    assert_eq!(chosen_speed(1.1), 1.1);
}

#[cfg(test)]
mod device_view_tests {
    use super::{device_view_get, device_view_set, DEVICE_VIEW};
    use std::sync::atomic::Ordering;

    #[test]
    fn device_view_clamps_to_keyboard_or_controller() {
        DEVICE_VIEW.store(0, Ordering::Relaxed);
        assert_eq!(device_view_get(), 0);
        device_view_set(1);
        assert_eq!(device_view_get(), 1);
        device_view_set(4);
        assert_eq!(device_view_get(), 1);
        device_view_set(0);
        assert_eq!(device_view_get(), 0);
    }
}

#[cfg(test)]
mod tests {
    use super::{is_kb_prompt_active, should_allow_native_crib_slot, should_suppress_iopad};
    use crate::gamepad::{BTN_LB, BTN_LT, BTN_X, BTN_Y, PadState};
    use crate::keybinds::PadBind;
    use crate::prompt::slots_share_physical_button;

    #[test]
    fn unfocused_window_keeps_iopad_live_while_foreground_kbm_suppresses_it() {
        assert!(!should_suppress_iopad(false, false, 1000, 995));
        assert!(!should_suppress_iopad(false, true, 1000, 1000));
        assert!(should_suppress_iopad(true, true, 1000, 1000));
        assert!(should_suppress_iopad(true, false, 1050, 1000));
        assert!(!should_suppress_iopad(true, false, 1080, 1000));
    }

    #[test]
    fn kb_prompt_active_never_fires_on_controller_release_frame() {
        // Controller pressed Y at t=1000, released at t=1016 (no KB key held).
        assert!(!is_kb_prompt_active(1000, true, false, 1000, false, 0));
        assert!(!is_kb_prompt_active(1016, false, true, 1016, false, 0));
        assert!(!is_kb_prompt_active(1050, false, false, 1016, false, 0));
        assert!(!is_kb_prompt_active(2000, false, false, 1016, false, 0));
        // Even if a KB key had been pressed earlier, pad release cooldown (<200ms) keeps kb_active=false.
        assert!(!is_kb_prompt_active(1100, false, false, 1016, true, 1100));
        // Pure keyboard player pressing F (with optional 1-frame release lag) activates cleanly.
        assert!(is_kb_prompt_active(5000, false, false, 0, true, 5000));
        assert!(is_kb_prompt_active(5016, false, false, 0, false, 5000));
        assert!(!is_kb_prompt_active(5200, false, false, 0, false, 5000));
        // Switching from controller to keyboard after >=200ms works immediately.
        assert!(is_kb_prompt_active(1300, false, false, 1016, true, 1300));
    }

    #[test]
    fn crib_slot_rules_preserve_singular_binds_and_prevent_combo_double_glitch() {
        use super::KeyLatch;
        use crate::keybinds::VK_CONTROL;
        let idle_keys = KeyLatch::from_test_state(&[], &[], 0);
        let no_kb_mods: &[i32] = &[];

        // Case 1: Spend = Y (singular), Dismiss = LT+X (combo)
        let spend_p = PadBind::single(BTN_Y);
        let dismiss_p = PadBind::combo(BTN_LT, BTN_X);
        assert!(!slots_share_physical_button(spend_p, dismiss_p));
        let mods = spend_p.modifier | dismiss_p.modifier;
        let tap_y = PadState::from_masks(0, BTN_Y);
        let tap_x = PadState::from_masks(0, BTN_X);
        let combo_lt_x = PadState::from_masks(BTN_LT, BTN_LT | BTN_X);
        assert!(should_allow_native_crib_slot(false, false, spend_p, BTN_Y, true, mods, &tap_y, no_kb_mods, &idle_keys));
        assert!(tap_y.bind_pressed_ex(spend_p.modifier, spend_p.button, mods));
        assert!(!tap_x.bind_pressed_ex(dismiss_p.modifier, dismiss_p.button, mods));
        assert!(combo_lt_x.bind_pressed_ex(dismiss_p.modifier, dismiss_p.button, mods));

        // Case 2: Spend = LT+X (combo), Dismiss = Y (singular) -> bare Y dismisses cleanly!
        let spend_p = PadBind::combo(BTN_LT, BTN_X);
        let dismiss_p = PadBind::single(BTN_Y);
        assert!(!slots_share_physical_button(spend_p, dismiss_p));
        let mods = spend_p.modifier | dismiss_p.modifier;
        assert!(should_allow_native_crib_slot(false, false, dismiss_p, BTN_X, true, mods, &tap_y, no_kb_mods, &idle_keys));
        assert!(tap_y.bind_pressed_ex(dismiss_p.modifier, dismiss_p.button, mods));

        // Case 3: Spend = LT+Y (combo), Dismiss = Y (singular) sharing Y!
        // Native FLAG_ALLOW_SHARED_CONTROL keeps BOTH prompts visible with full glyphs;
        // bare Y -> Dismiss ONLY; LT+Y -> Spend ONLY (no double glitch, including 1-frame release lag!).
        let spend_p = PadBind::combo(BTN_LT, BTN_Y);
        let dismiss_p = PadBind::single(BTN_Y);
        assert!(slots_share_physical_button(spend_p, dismiss_p));
        let mods = spend_p.modifier | dismiss_p.modifier;
        let combo_lt_y = PadState::from_masks(BTN_LT, BTN_LT | BTN_Y);
        let release_lt_lag = PadState::from_masks(BTN_LT | BTN_Y, BTN_Y);
        assert!(!tap_y.bind_pressed_ex(spend_p.modifier, spend_p.button, mods));
        assert!(should_allow_native_crib_slot(false, false, dismiss_p, BTN_X, true, mods, &tap_y, no_kb_mods, &idle_keys));
        assert!(tap_y.bind_pressed_ex(dismiss_p.modifier, dismiss_p.button, mods));
        assert!(combo_lt_y.bind_pressed_ex(spend_p.modifier, spend_p.button, mods));
        assert!(!should_allow_native_crib_slot(false, false, dismiss_p, BTN_X, true, mods, &combo_lt_y, no_kb_mods, &idle_keys));
        assert!(!combo_lt_y.bind_pressed_ex(dismiss_p.modifier, dismiss_p.button, mods));
        assert!(!should_allow_native_crib_slot(false, false, dismiss_p, BTN_X, true, mods, &release_lt_lag, no_kb_mods, &idle_keys));
        assert!(!release_lt_lag.bind_pressed_ex(dismiss_p.modifier, dismiss_p.button, mods));

        // Case 4: Shared modifier Spend = LB+Y, Dismiss = LB+X -> BOTH keep full native 2-control
        // glyphs via FLAG_ALLOW_SHARED_CONTROL (flag 13); bare Y/X blocked by eval_slot_down(2,...)
        // and bind_pressed_ex; combos & default KB still fire cleanly!
        let spend_p = PadBind::combo(BTN_LB, BTN_Y);
        let dismiss_p = PadBind::combo(BTN_LB, BTN_X);
        assert!(slots_share_physical_button(spend_p, dismiss_p));
        let mods = spend_p.modifier | dismiss_p.modifier;
        assert!(should_allow_native_crib_slot(false, false, spend_p, BTN_Y, true, mods, &tap_y, no_kb_mods, &idle_keys));
        assert!(should_allow_native_crib_slot(false, false, dismiss_p, BTN_X, true, mods, &tap_x, no_kb_mods, &idle_keys));
        assert!(should_allow_native_crib_slot(true, false, spend_p, BTN_Y, true, mods, &PadState::from_masks(0, 0), no_kb_mods, &idle_keys));
        assert!(should_allow_native_crib_slot(true, false, dismiss_p, BTN_X, true, mods, &PadState::from_masks(0, 0), no_kb_mods, &idle_keys));
        assert!(PadState::from_masks(BTN_LB, BTN_LB | BTN_Y).bind_pressed_ex(spend_p.modifier, spend_p.button, mods));
        assert!(PadState::from_masks(BTN_LB, BTN_LB | BTN_X).bind_pressed_ex(dismiss_p.modifier, dismiss_p.button, mods));

        // Case 5: KB default slot (`F`) must NOT fire when another KB crib combo holds `Ctrl` (e.g. `Ctrl+F`)!
        let ctrl_f = KeyLatch::from_test_state(&[VK_CONTROL], &[VK_CONTROL, b'F' as i32], 0);
        let kb_mods = [VK_CONTROL];
        assert!(!should_allow_native_crib_slot(true, false, spend_p, BTN_Y, true, mods, &PadState::from_masks(0, 0), &kb_mods, &ctrl_f));
        let bare_f = KeyLatch::from_test_state(&[], &[b'F' as i32], 0);
        assert!(should_allow_native_crib_slot(true, false, spend_p, BTN_Y, true, mods, &PadState::from_masks(0, 0), &kb_mods, &bare_f));
    }

    #[test]
    fn kbm_chords_combos_mouse_and_wheel_coexist_without_double_trigger() {
        use super::KeyLatch;
        use crate::keybinds::{KeyChord, VK_CONTROL, VK_MENU, VK_WHEEL_UP, VK_XBUTTON1};

        let alt_e = KeyChord::combo(VK_MENU, b'E' as i32);
        let bare_e = KeyChord::single(b'E' as i32);
        let mouse4 = KeyChord::single(VK_XBUTTON1);
        let ctrl_wheel = KeyChord::combo(VK_CONTROL, VK_WHEEL_UP);
        let bare_wheel = KeyChord::single(VK_WHEEL_UP);
        let mods = [VK_MENU, VK_CONTROL];

        // Bare E fires when no modifier held, does NOT fire Alt+E.
        let k_e = KeyLatch::from_test_state(&[], &[b'E' as i32], 0);
        assert!(k_e.chord_pressed_ex(bare_e, &mods));
        assert!(!k_e.chord_pressed_ex(alt_e, &mods));

        // Alt+E fires Alt+E and suppresses bare E!
        let k_alt_e = KeyLatch::from_test_state(&[VK_MENU], &[VK_MENU, b'E' as i32], 0);
        assert!(k_alt_e.chord_pressed_ex(alt_e, &mods));
        assert!(!k_alt_e.chord_pressed_ex(bare_e, &mods));
        // Holding Alt+E next frame does not re-fire.
        let k_held = KeyLatch::from_test_state(&[VK_MENU, b'E' as i32], &[VK_MENU, b'E' as i32], 0);
        assert!(!k_held.chord_pressed_ex(alt_e, &mods));

        // Mouse4 single click fires cleanly.
        let k_m4 = KeyLatch::from_test_state(&[], &[VK_XBUTTON1], 0);
        assert!(k_m4.chord_pressed_ex(mouse4, &mods));

        // Ctrl+WheelUp fires Ctrl+WheelUp and suppresses bare WheelUp; bare WheelUp fires without Ctrl.
        let k_cw = KeyLatch::from_test_state(&[VK_CONTROL], &[VK_CONTROL], 120);
        assert!(k_cw.chord_pressed_ex(ctrl_wheel, &mods));
        assert!(!k_cw.chord_pressed_ex(bare_wheel, &mods));
        let k_w = KeyLatch::from_test_state(&[], &[], 120);
        assert!(k_w.chord_pressed_ex(bare_wheel, &mods));
        assert!(!k_w.chord_pressed_ex(ctrl_wheel, &mods));
    }

    #[test]
    fn user_exit_waits_for_post_press_delay_before_stopping() {
        use super::{PendingExitStep, USER_EXIT_DELAY_MS, step_pending_user_exit};

        assert_eq!(step_pending_user_exit(1000, 0, false), PendingExitStep::Idle);
        let armed = step_pending_user_exit(1000, 0, true);
        assert_eq!(
            armed,
            PendingExitStep::Armed {
                exit_at_ms: 1000 + USER_EXIT_DELAY_MS,
            }
        );
        let exit_at = 1000 + USER_EXIT_DELAY_MS;
        // Mid-countdown frames wait and ignore duplicate presses without extending the timer.
        assert_eq!(
            step_pending_user_exit(1000 + USER_EXIT_DELAY_MS / 3, exit_at, false),
            PendingExitStep::Waiting
        );
        assert_eq!(
            step_pending_user_exit(1000 + (USER_EXIT_DELAY_MS * 2) / 3, exit_at, true),
            PendingExitStep::Waiting
        );
        assert_eq!(
            step_pending_user_exit(exit_at - 1, exit_at, false),
            PendingExitStep::Waiting
        );
        // Once the delay elapses, exit fires cleanly.
        assert_eq!(step_pending_user_exit(exit_at, exit_at, false), PendingExitStep::Fire);
        assert_eq!(
            step_pending_user_exit(exit_at + 40, exit_at, false),
            PendingExitStep::Fire
        );
    }

    #[test]
    fn standard_rumble_scales_for_all_controllers_and_respects_toggle() {
        use super::compute_rumble_intensity;

        // Off (0) stays silent.
        assert_eq!(compute_rumble_intensity(0, 240.0), 0);
        // Low (1) < Medium (2) < High (3) with clear spacing and safe 0..=255 clamp.
        let low = compute_rumble_intensity(1, 220.0);
        let med = compute_rumble_intensity(2, 220.0);
        let high = compute_rumble_intensity(3, 220.0);
        assert!(low > 0 && low < 90, "expected gentle low rumble, got {low}");
        assert!(med > low + 40 && med < 170, "expected balanced medium rumble, got {med}");
        assert_eq!(high, 220);
        assert_eq!(compute_rumble_intensity(3, 300.0), 255);
    }

    #[test]
    fn hold_gate_requires_release_then_continuous_hold_and_fires_once() {
        use super::{HoldGate, INTERACT_HOLD_MS};

        let mut gate = HoldGate::new();
        // Already held when prompt appears -> must NOT fire until released once.
        assert!(!gate.step(1000, true, INTERACT_HOLD_MS));
        assert!(!gate.step(2000, true, INTERACT_HOLD_MS));
        // Release arms the gate.
        assert!(!gate.step(2050, false, INTERACT_HOLD_MS));
        // Quick tap (< INTERACT_HOLD_MS) cancels and does not fire.
        assert!(!gate.step(2100, true, INTERACT_HOLD_MS));
        assert!(!gate.step(2100 + INTERACT_HOLD_MS - 10, true, INTERACT_HOLD_MS));
        assert!(!gate.step(2100 + INTERACT_HOLD_MS, false, INTERACT_HOLD_MS));
        // Full continuous hold fires exactly once, then waits for release again.
        assert!(!gate.step(3000, true, INTERACT_HOLD_MS));
        assert!(!gate.step(3000 + INTERACT_HOLD_MS - 1, true, INTERACT_HOLD_MS));
        assert!(gate.step(3000 + INTERACT_HOLD_MS, true, INTERACT_HOLD_MS));
        assert!(!gate.step(3000 + INTERACT_HOLD_MS + 100, true, INTERACT_HOLD_MS));
        // Reset requires release again before re-arming.
        gate.reset();
        assert!(!gate.step(4000, true, INTERACT_HOLD_MS));
        assert!(!gate.step(4000 + INTERACT_HOLD_MS + 50, true, INTERACT_HOLD_MS));
    }
}
