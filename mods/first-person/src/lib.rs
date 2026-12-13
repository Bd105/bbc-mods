//! First Person: a first-person camera, on foot and in vehicles, as the 4th view of the game's own
//! camera selector (executable base `0x140000000`).
//!
//! Live switch: pause menu > Mod Settings > "First Person" tab, key `first_person.enabled` in
//! mods.ini. Start value: `BBC_MOD_FIRST_PERSON=1`, then mods.ini. While it is off every hook runs
//! the game's own code untouched; switching it off in first person goes back to view 1.
//! `BBC_MOD_FIRST_PERSON=0` leaves the mod out entirely (no hooks, no tab). Hooks (entry bytes
//! checked first, placed before the executable runs):
//! * call site `0x140c6cb20` (camManager::Update -> PropagateFrame 0x140f51cb0): while the gameplay
//!   director's camera is on screen and first person is on, the frame goes to the player's head
//!   (`skel_head` via the game's GetEntityBoneWorldPos 0x140aaa700) unless the game's own
//!   first-person camera is already there; the same position goes to the frames the aim code reads
//!   (gameplay director +0x180, active camera +0x20).
//! * detour `0x140c6c630` (camManager::Update entry): puts those two frames back first.
//! * detour `0x140ae2840` ("is the 4th view slot offered"): yes, so the selector cycles
//!   near -> medium -> far -> FIRST PERSON.
//! * detour `0x140ae2580` (the selector list): the first-person entry goes last, so it shows as view 4.
//!
//! Buttons: hold D-pad DOWN + X (keyboard: hold Z or Down arrow + Space) = the game's camera change;
//! F4 = first person on/off directly.
//!
//! Tuning (optional): BBC_FP_START=1, BBC_FP_KEY=F4, BBC_FP_FORWARD/UP=0.11/0.06,
//! BBC_FP_CAR_FORWARD/UP, BBC_FP_NEAR=0.06, BBC_FP_FOV / BBC_FP_CAR_FOV (0 = the game's),
//! BBC_FP_GAME_MODE=1 (also the game's own unfinished first-person mode; off by default),
//! BBC_FP_SLOT=0 (first person after far by the wrap).

use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering};
use std::sync::{Mutex, OnceLock};

use windows_sys::Win32::System::Threading::GetCurrentProcessId;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState;
use windows_sys::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};

fn log(msg: &str) {
    tracing::info!("first-person: {msg}");
}

// ---------------------------------------------------------------------------------------------
// The executable (preferred base 0x140000000). RVAs, all checked offline by disassembly.
// ---------------------------------------------------------------------------------------------

/// camManager::Update(bool pre_pass) entry; both passes (0x140c6c5dd jmp, 0x142009780 call).
const UPDATE_RVA: usize = 0xc6c630;
/// push r15; push r14; push r13; push r12; push rsi; push rdi; push rbp; push rbx; sub rsp,0x2c8
const UPDATE_BYTES: [u8; 16] = [
    0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53, 0x48, 0x81, 0xec, 0xc8,
];
/// The first whole instructions displaced by the detour (three pushes).
const UPDATE_MOVED: usize = 6;

/// `call PropagateFrame` (0x140f51cb0) in camManager::Update, rcx = &running_frame (rsp+0x1d0).
const CALL_RVA: usize = 0xc6cb20;
/// `lea rcx,[rsp+0x1d0]` immediately before the `call rel32` at `CALL_RVA`.
/// The `call`'s 4-byte displacement is decoded dynamically so an existing call-site redirect
/// (such as VODKA v0.7.0+'s first-person FOV `callhook`) is chained cleanly instead of rejected.
const CALL_LEA_BYTES: [u8; 8] = [0x48, 0x8d, 0x8c, 0x24, 0xd0, 0x01, 0x00, 0x00];
/// PropagateFrame(camFrame*) entry (checked so the exe build really matches).
const PROPAGATE_RVA: usize = 0xf51cb0;
const PROPAGATE_BYTES: [u8; 9] = [0x56, 0x57, 0x48, 0x81, 0xec, 0xf8, 0x00, 0x00, 0x00];

/// GetEntityBoneWorldPos(entity*, u32 bone_hash, float4* out) -> u8 (1 = bone found).
const BONE_POS_RVA: usize = 0xaaa700;
const BONE_POS_BYTES: [u8; 14] = [0x41, 0x56, 0x56, 0x57, 0x53, 0x48, 0x83, 0xec, 0x58, 0x4c, 0x89, 0xc6, 0x89, 0xd3];
/// GetVehiclePedIsIn(u32 ped_id) -> vehicle* or 0.
const PED_VEHICLE_RVA: usize = 0x4dd7510;
const PED_VEHICLE_BYTES: [u8; 9] = [0x48, 0x83, 0xec, 0x28, 0xe8, 0x27, 0x00, 0x00, 0x00];
/// GetPlayerPed(idx): `test cl,cl; jne; mov rax,[rip+0xa6a6afd]` -> the global below.
const PLAYER_PED_FN_RVA: usize = 0x4b0330;
const PLAYER_PED_FN_BYTES: [u8; 11] = [0x84, 0xc9, 0x75, 0x08, 0x48, 0x8b, 0x05, 0xfd, 0x6a, 0x6a, 0x0a];
/// Local player ped pointer (0 = no player now).
const PLAYER_PED_RVA: usize = 0xab56e38;
/// camGameplayDirector* (set by camManager::Init 0x145715680; getter 0x145073c10).
const GAMEPLAY_DIRECTOR_RVA: usize = 0x99fece8;
const GAMEPLAY_DIRECTOR_GETTER_RVA: usize = 0x5073c10;
const GAMEPLAY_DIRECTOR_GETTER_BYTES: [u8; 8] = [0x48, 0x8b, 0x05, 0xd1, 0xb0, 0x98, 0x04, 0xc3];

/// TryGetViewModeController() -> ctl or 0: the registry lookup with an "is it there" check first
/// (0x145073cd0), so it never spins like the unchecked getter 0x14510c780 does on a missing key.
const TRY_CTL_RVA: usize = 0x5073c20;
const TRY_CTL_BYTES: [u8; 29] = [
    0x48, 0x83, 0xec, 0x28, 0xe8, 0xa7, 0x00, 0x00, 0x00, 0x84, 0xc0, 0x74, 0x09, 0x48, 0x83, 0xc4, 0x28, 0xe9,
    0x0a, 0x00, 0x00, 0x00, 0x31, 0xc0, 0x48, 0x83, 0xc4, 0x28, 0xc3,
];
/// SetCamMode(ctl, mode): `if [ctl+0x98] != mode { [ctl+0x9c] = [ctl+0x98]; [ctl+0x98] = mode }`.
/// Mode 0 = third person, 1 = cinematic, 2 = FIRST PERSON (the game's analytics name the values
/// near/medium/far, cinematic, "firstperson"; script native 0xf800dcff50a3ec2b sets 2 or 0 through
/// 0x1441f8d20).
const SET_MODE_RVA: usize = 0x5711080;
const SET_MODE_BYTES: [u8; 23] = [
    0x8b, 0x81, 0x98, 0x00, 0x00, 0x00, 0x39, 0xd0, 0x75, 0x01, 0xc3, 0x89, 0x81, 0x9c, 0x00, 0x00, 0x00, 0x89,
    0x91, 0x98, 0x00, 0x00, 0x00,
];
const CTL_MODE: usize = 0x98;
/// View index: 0 near, 1 medium, 2 far, 3 an extra (vehicle) view; the cycle 0x1442245c0 wraps
/// it back to 0.
const CTL_VIEW: usize = 0xac;
/// Time stamp of the last camera-button press (0x144224343: written on every press of the
/// "change camera" actions 0xbd4a4d8d / 0xb36375c2 or the game's own first-person action
/// 0x5596a781, in any mode, from the clock 0x144ed0ab0(0)). A change = the button was pressed.
const CTL_PRESS_TIME: usize = 0xf4;
const MODE_THIRD: u32 = 0;
const MODE_FIRST: u32 = 2;

/// The two stores the button logic relies on, checked so another build cannot silently differ:
/// `mov byte [rsi+0xdf],1; mov [rsi+0xf4],edi` at 0x14422433c, and the cycle's
/// `mov edx,[rcx+0xac]; mov rsi,rcx; call next; mov [rsi+0xac],eax` at 0x1442245c6.
const PRESS_STORE_RVA: usize = 0x422433c;
const PRESS_STORE_BYTES: [u8; 13] = [0xc6, 0x86, 0xdf, 0x00, 0x00, 0x00, 0x01, 0x89, 0xbe, 0xf4, 0x00, 0x00, 0x00];
const CYCLE_RVA: usize = 0x42245c6;
const CYCLE_BYTES: [u8; 20] = [
    0x8b, 0x91, 0xac, 0x00, 0x00, 0x00, 0x48, 0x89, 0xce, 0xe8, 0x9c, 0x02, 0x00, 0x00, 0x89, 0x86, 0xac, 0x00,
    0x00, 0x00,
];

/// "Is the 4th camera view slot offered?" `fn(ctl) -> u8` (0x140ae2840). The game's selector has four
/// view slots: 0 near, 1 medium, 2 far, 3 an extra slot ([ctl+0xd9] = 1 when chosen) that this
/// check keeps switched off on foot and in most vehicles. Its four callers: the cycle 0x1442245c0
/// (index 3 kept only if allowed), the next-view step 0x144224870, the update's validity check
/// 0x144224410 and the selector list builder 0x140ae2580 (which puts the slot's entry 0x869da2d7 in
/// the list shown on screen). The mod answers yes (unless the game's camera lock is on, the same
/// lock the function itself honours) and makes that 4th slot FIRST PERSON.
const SLOT_GATE_RVA: usize = 0xae2840;
const SLOT_GATE_BYTES: [u8; 8] = [0x56, 0x48, 0x83, 0xec, 0x20, 0x48, 0x89, 0xce];
/// The first whole instructions moved into its trampoline: push rsi; sub rsp,0x20.
const SLOT_GATE_MOVED: usize = 5;
/// The game's own lock tests the gate uses (0x140ae2861 / 0x140ae286d): locked = !a && b.
const CAM_LOCK_A_RVA: usize = 0x6de550;
const CAM_LOCK_B_RVA: usize = 0x6de570;
const CAM_LOCK_BYTES: [u8; 7] = [0x80, 0xb9, 0xdc, 0x00, 0x00, 0x00, 0x01];
/// The selector list the game shows (0x140ae2580, once per frame from the update 0x14422446f):
/// [ctl+0x84] = number of entries, [ctl+0x88 + 4*i] = entry codes, [ctl+0xf0] = the highlighted
/// entry. The display (0x1436ca450) shows "highlighted + 1" and picks its labels by that position.
/// The game puts the 4th slot's entry (0x869da2d7) FIRST, so first person showed as "1" and
/// near/medium/far as 2/3/4 (seen in play: first person was
/// view 1). The mod moves it to the end: views 1/2/3 as the cycle order, first person = 4.
const LIST_RVA: usize = 0xae2580;
const LIST_BYTES: [u8; 12] = [0x41, 0x57, 0x41, 0x56, 0x56, 0x57, 0x55, 0x53, 0x48, 0x83, 0xec, 0x28];
/// push r15; push r14; push rsi.
const LIST_MOVED: usize = 5;
const CTL_LIST_COUNT: usize = 0x84;
const CTL_LIST: usize = 0x88;
const CTL_LIST_SELECTED: usize = 0xf0;
const SLOT4_ENTRY: u32 = 0x869d_a2d7;
/// [ctl+0xd9]: the 4th slot is the chosen view.
const CTL_SLOT4: usize = 0xd9;

/// Ped: entity id (u32).
const PED_ID: usize = 0x9c;
/// Director: output frame, active camera pointer. Camera: its frame.
const DIRECTOR_FRAME: usize = 0x180;
const DIRECTOR_CAMERA: usize = 0x238;
const CAMERA_FRAME: usize = 0x20;
/// camFrame: rows right +0x00, forward +0x10, up +0x20, position +0x30 (w = two i16 sectors of
/// 32 m for x and y); fov degrees +0x50, near clip +0x54.
const F_FORWARD: usize = 0x10;
const F_UP: usize = 0x20;
const F_POS: usize = 0x30;
const F_FOV: usize = 0x50;
const F_NEAR: usize = 0x54;
const SECTOR: f32 = 32.0;
/// joaat("skel_head")
const SKEL_HEAD: u32 = 0x34c5_3e77;

// ---------------------------------------------------------------------------------------------

#[derive(Clone, Copy)]
struct Config {
    start_on: bool,
    key: i32,
    forward: f32,
    up: f32,
    car_forward: f32,
    car_up: f32,
    near: f32,
    fov: f32,
    car_fov: f32,
    /// Also switch the game's own first-person mode (mode 2) on and off.
    game_mode: bool,
    /// First person as the 4th view of the game's camera selector (default on).
    slot: bool,
}

static BASE: AtomicUsize = AtomicUsize::new(0);
static UPDATE_ORIGINAL: AtomicUsize = AtomicUsize::new(0);
static CONFIG: OnceLock<Config> = OnceLock::new();
/// The Mod Settings switch: the mod acts only while it is on.
static ENABLED: AtomicBool = AtomicBool::new(false);
static ON: AtomicBool = AtomicBool::new(false);
static KEY_WAS_DOWN: AtomicBool = AtomicBool::new(false);
static FRAMES_MOVED: AtomicU32 = AtomicU32::new(0);
/// A toggle the camera thread still has to pass to the game's mode: 0 none, 1 on, 2 off.
static PENDING: AtomicU32 = AtomicU32::new(0);
/// We put the game in mode 2 (so turning off puts it back, and only then).
static WE_SET_MODE: AtomicBool = AtomicBool::new(false);
static LAST_ASSERT: AtomicU32 = AtomicU32::new(0);
/// 0 not known yet, 1 the game's own first-person camera is drawing, 2 our head view is.
static WHO_DRAWS: AtomicU32 = AtomicU32::new(0);
static FRAME_NO: AtomicU32 = AtomicU32::new(0);
/// Last frame's (press time, view index, mode), +1 in the top bit of `SEEN` once filled.
static PREV_PRESS: AtomicU32 = AtomicU32::new(0);
static PREV_VIEW: AtomicU32 = AtomicU32::new(0);
static PREV_MODE: AtomicU32 = AtomicU32::new(0);
static SEEN: AtomicBool = AtomicBool::new(false);
/// Frames in a row that first person was on but the gameplay camera was not what is on screen.
static NOT_SHOWN: AtomicU32 = AtomicU32::new(0);
/// View 4's own camera was not a gameplay camera: the selector was put on view 1's camera underneath.
static FALLBACK: AtomicBool = AtomicBool::new(false);
static LAST_RESELECT: AtomicU32 = AtomicU32::new(0);
static ENTERED: Mutex<Option<std::time::Instant>> = Mutex::new(None);
static IGNORED_LOGS: AtomicU32 = AtomicU32::new(0);
static KEPT_LOGS: AtomicU32 = AtomicU32::new(0);
static SLOT_GATE_ORIGINAL: AtomicUsize = AtomicUsize::new(0);
static LIST_ORIGINAL: AtomicUsize = AtomicUsize::new(0);
/// Who-draws changes logged so far (capped, so a camera hovering at the threshold cannot fill the log).
static WHO_LOGS: AtomicU32 = AtomicU32::new(0);

/// The two game frames we moved for the aim readers, and what they held, to put back at the
/// next camManager update. Only the camera thread touches it; the Mutex is never contended.
struct Saved {
    director: usize,
    director_pos: [f32; 4],
    camera: usize,
    camera_pos: [f32; 4],
}
static SAVED: Mutex<Option<Saved>> = Mutex::new(None);

fn env_f32(name: &str, default: f32) -> f32 {
    std::env::var(name).ok().and_then(|v| v.trim().parse::<f32>().ok()).filter(|v| v.is_finite()).unwrap_or(default)
}

fn parse_key(v: &str) -> Option<i32> {
    let v = v.trim().to_ascii_uppercase();
    if let Some(n) = v.strip_prefix('F').and_then(|n| n.parse::<i32>().ok()).filter(|n| (1..=12).contains(n)) {
        return Some(0x6f + n);
    }
    if let Some(h) = v.strip_prefix("0X") {
        return i32::from_str_radix(h, 16).ok().filter(|k| (1..=0xfe).contains(k));
    }
    let b = v.as_bytes();
    if b.len() == 1 && b[0].is_ascii_alphanumeric() {
        return Some(b[0] as i32);
    }
    None
}

fn config() -> Config {
    Config {
        start_on: std::env::var("BBC_FP_START").is_ok_and(|v| v.trim() == "1"),
        key: std::env::var("BBC_FP_KEY").ok().and_then(|v| parse_key(&v)).unwrap_or(0x73), // F4
        forward: env_f32("BBC_FP_FORWARD", 0.11).clamp(-0.5, 1.0),
        up: env_f32("BBC_FP_UP", 0.06).clamp(-0.5, 1.0),
        car_forward: env_f32("BBC_FP_CAR_FORWARD", 0.11).clamp(-0.5, 1.0),
        car_up: env_f32("BBC_FP_CAR_UP", 0.06).clamp(-0.5, 1.0),
        near: env_f32("BBC_FP_NEAR", 0.06).clamp(0.01, 0.5),
        fov: env_f32("BBC_FP_FOV", 0.0).clamp(0.0, 120.0),
        car_fov: env_f32("BBC_FP_CAR_FOV", 0.0).clamp(0.0, 120.0),
        // Off by default: in the game's own first-person mode (2) the game runs no camera cycle, so
        // D-pad down + X could not leave it, and the mode itself looked unfinished.
        game_mode: std::env::var("BBC_FP_GAME_MODE").is_ok_and(|v| v.trim() == "1"),
        slot: std::env::var("BBC_FP_SLOT").map(|v| v.trim() != "0").unwrap_or(true),
    }
}

// --- small vector helpers on the executable's float4s -----------------------------------------------

#[repr(C, align(16))]
#[derive(Clone, Copy, Default)]
struct F4([f32; 4]);

unsafe fn rd4(at: usize) -> [f32; 4] {
    unsafe { (at as *const [f32; 4]).read_volatile() }
}

/// A frame/entity position as the executable stores it -> world metres (0x144dc3790: x += 32 * i16 lo
/// of w's bits, y += 32 * i16 hi).
fn decode(p: [f32; 4]) -> [f32; 3] {
    let w = p[3].to_bits();
    let sx = (w & 0xffff) as u16 as i16 as f32;
    let sy = (w >> 16) as u16 as i16 as f32;
    [p[0] + SECTOR * sx, p[1] + SECTOR * sy, p[2]]
}

/// Moves the stored position at `at` to world point `to`, keeping its sector word (w) as it is.
unsafe fn move_pos(at: usize, to: [f32; 3]) {
    unsafe {
        let p = rd4(at);
        let now = decode(p);
        let moved = [p[0] + (to[0] - now[0]), p[1] + (to[1] - now[1]), p[2] + (to[2] - now[2]), p[3]];
        (at as *mut [f32; 4]).write_volatile(moved);
    }
}

fn dist2(a: [f32; 3], b: [f32; 3]) -> f32 {
    (a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)
}

fn finite3(a: [f32; 3]) -> bool {
    a.iter().all(|v| v.is_finite())
}

// --- the hooks ---------------------------------------------------------------------------------

fn game_window_focused() -> bool {
    // SAFETY: plain Win32 queries.
    unsafe {
        let w = GetForegroundWindow();
        if w.is_null() {
            return false;
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(w, &mut pid);
        pid == GetCurrentProcessId()
    }
}

fn poll_toggle(cfg: &Config) {
    // SAFETY: plain Win32 query.
    let down = unsafe { GetAsyncKeyState(cfg.key) } as u16 & 0x8000 != 0;
    let was = KEY_WAS_DOWN.swap(down, Ordering::Relaxed);
    if down && !was && game_window_focused() {
        let now = !ON.load(Ordering::Relaxed);
        ON.store(now, Ordering::Relaxed);
        PENDING.store(if now { 1 } else { 2 }, Ordering::Relaxed);
        log(if now { "toggle: first person ON" } else { "toggle: first person OFF" });
    }
}

/// Runs before `PropagateFrame(frame)` (and any host call-site hook such as VODKA's first-person
/// FOV) at `CALL_RVA` in `camManager::Update`. Invoked from `before_call_thunk`, which preserves
/// all registers/flags and tail-jumps to the previous call target with the original return address
/// and stack frame intact.
unsafe extern "system" fn on_before_propagate(frame: *mut u8) {
    let base = BASE.load(Ordering::Relaxed);
    let cfg = CONFIG.get().copied();
    if let Some(cfg) = cfg {
        let enabled = ENABLED.load(Ordering::Relaxed);
        let was_on = ON.load(Ordering::Relaxed);
        if enabled {
            poll_toggle(&cfg);
        } else if was_on {
            // Switched off in Mod Settings while in first person: leave it (view 1, as F4 does).
            ON.store(false, Ordering::Relaxed);
            PENDING.store(2, Ordering::Relaxed);
            log("switched off in Mod Settings: first person OFF");
        }
        let now_on = ON.load(Ordering::Relaxed);
        if cfg.slot && was_on != now_on {
            // SAFETY: the controller object, as camera_button reads it.
            unsafe { selector_follows_toggle(base, now_on) };
        }
        FRAME_NO.fetch_add(1, Ordering::Relaxed);
        if enabled {
            // SAFETY: on the camera thread, as the game's own callers of these functions.
            unsafe { camera_button(base) };
        } else {
            // Re-read the controller fresh when switched back on (no stale press stamp).
            SEEN.store(false, Ordering::Relaxed);
        }
        if cfg.game_mode {
            // SAFETY: as above.
            unsafe { game_mode(base, frame as usize) };
        } else {
            PENDING.store(0, Ordering::Relaxed);
        }
        if ON.load(Ordering::Relaxed) {
            // SAFETY: the frame is the executable's running camFrame (rsp+0x1d0 of the caller), and
            // every other address is a global or object of the executable checked non-null first.
            unsafe { first_person(base, frame as usize, &cfg) };
        }
    }
}

/// The game's own "change camera" button  gets first
/// person as one more step of its cycle: near -> medium -> far (-> the extra car view) -> FIRST
/// PERSON -> near. Seen from the controller's state: a new press time with the view index
/// wrapped back to 0 while in third person = the press that would have gone round to near: go
/// to first person instead (the index is already at near for the way out). A press while in
/// first person = leave it. A mode change the game made itself (its own first-person action) is
/// followed, never fought.
unsafe fn camera_button(base: usize) {
    unsafe {
        let try_ctl: unsafe extern "system" fn() -> usize = std::mem::transmute(base + TRY_CTL_RVA);
        let ctl = try_ctl();
        if ctl == 0 {
            SEEN.store(false, Ordering::Relaxed);
            return;
        }
        let slot_mode = CONFIG.get().is_some_and(|c| c.slot);
        let press = ((ctl + CTL_PRESS_TIME) as *const u32).read_volatile();
        let view = ((ctl + CTL_VIEW) as *const u32).read_volatile();
        let mode = ((ctl + CTL_MODE) as *const u32).read_volatile();
        let slot4 = ((ctl + CTL_SLOT4) as *const u8).read_volatile() == 1;
        let had = SEEN.swap(true, Ordering::Relaxed);
        let prev_press = PREV_PRESS.swap(press, Ordering::Relaxed);
        let prev_view = PREV_VIEW.swap(view, Ordering::Relaxed);
        let prev_mode = PREV_MODE.swap(mode, Ordering::Relaxed);
        if !had {
            return;
        }
        let on = ON.load(Ordering::Relaxed);
        let pressed = press != prev_press;

        let game_mode = CONFIG.get().is_some_and(|c| c.game_mode);
        if slot_mode && !game_mode {
            // First person = the selector's 4th view, on the game's normal camera (mode 0), so the
            // game's own cycle keeps running: view 3 -> view 4 (FIRST PERSON) -> view 1.
            if !on && slot4 && mode == MODE_THIRD {
                ON.store(true, Ordering::Relaxed);
                *ENTERED.lock().unwrap_or_else(|e| e.into_inner()) = Some(std::time::Instant::now());
                NOT_SHOWN.store(0, Ordering::Relaxed);
                log(&format!("camera selector: view 4 = FIRST PERSON (from view {})", prev_view + 1));
                return;
            }
            // A press only leaves first person when the game's own selector really moved off view 4
            // (a camera change cycles it 4 -> 1) and not in the first half second: one press was
            // seen stamping twice (in and out within 0.33 s).
            let settled = ENTERED
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .is_none_or(|t| t.elapsed() >= std::time::Duration::from_millis(500));
            if on && pressed && (slot4 || !settled) {
                if IGNORED_LOGS.fetch_add(1, Ordering::Relaxed) < 20 {
                    log(&format!(
                        "camera signal ignored (selector still on view 4: {slot4}, within 0.5 s of entering: {})",
                        !settled
                    ));
                }
                if !slot4 {
                    ((ctl + CTL_VIEW) as *mut u32).write_volatile(3);
                    ((ctl + CTL_SLOT4) as *mut u8).write_volatile(1);
                }
                return;
            }
            if on && pressed {
                // The press that leaves view 4: the game has cycled 4 -> 1 itself; if it did not
                // (a lock, or the fallback below put the selector on view 1), go to view 1 here.
                ON.store(false, Ordering::Relaxed);
                ((ctl + CTL_SLOT4) as *mut u8).write_volatile(0);
                ((ctl + CTL_VIEW) as *mut u32).write_volatile(0);
                log("camera selector: FIRST PERSON -> view 1");
                return;
            }
            if on && !slot4 && !FALLBACK.load(Ordering::Relaxed) {
                // The game left view 4 without a camera press: aiming, getting in a car, its saved
                // per-situation camera (0x140d47a50 -> SetViewMode 0x145710fc0) or a scene. First
                // person STAYS on (the head view works on any gameplay camera, the aim camera too,
                // so guns aim and shoot from the eyes); view 4 is put back in the selector at most
                // twice a second, and not while the game's camera lock is on.
                let now = FRAME_NO.load(Ordering::Relaxed);
                if now.wrapping_sub(LAST_RESELECT.load(Ordering::Relaxed)) >= 30 {
                    LAST_RESELECT.store(now, Ordering::Relaxed);
                    ((ctl + CTL_VIEW) as *mut u32).write_volatile(3);
                    ((ctl + CTL_SLOT4) as *mut u8).write_volatile(1);
                    if KEPT_LOGS.fetch_add(1, Ordering::Relaxed) < 20 {
                        log(&format!("game left view 4 without a press (now view {}): first person kept, view 4 put back", view + 1));
                    }
                }
            }
            if !on {
                FALLBACK.store(false, Ordering::Relaxed);
            }
            return;
        }
        if slot_mode {
            // First person = the selector's 4th slot. The game's own cycle (hold D-pad down + X)
            // puts it there: near -> medium -> far -> FIRST PERSON.
            if slot4 && !on && mode != 1 {
                ON.store(true, Ordering::Relaxed);
                PENDING.store(1, Ordering::Relaxed);
                log(&format!("camera selector: view 4 = FIRST PERSON (from view {prev_view})"));
                return;
            }
            // In first person the game runs no cycle step of its own (it only cycles in mode 0),
            // so the next camera press is the step on: back to view 1 (near), as the cycle wraps.
            if on && pressed && mode == MODE_FIRST && prev_mode == MODE_FIRST {
                ON.store(false, Ordering::Relaxed);
                PENDING.store(2, Ordering::Relaxed);
                ((ctl + CTL_SLOT4) as *mut u8).write_volatile(0);
                ((ctl + CTL_VIEW) as *mut u32).write_volatile(0);
                log("camera selector: FIRST PERSON -> view 1 (near)");
                return;
            }
            // Left the 4th slot some other way (the game's own reset, a script): follow it.
            if on && !slot4 && mode == MODE_THIRD && prev_mode == MODE_THIRD && !WE_SET_MODE.load(Ordering::Relaxed) {
                ON.store(false, Ordering::Relaxed);
                log("camera selector left view 4: first person OFF");
            }
            return;
        }

        // Without the 4th slot (BBC_FP_SLOT=0): first person after far, by watching the wrap.
        if mode != prev_mode {
            if mode == MODE_FIRST && !on {
                ON.store(true, Ordering::Relaxed);
                log("game switched to its own first person: mod follows (ON)");
            } else if prev_mode == MODE_FIRST && mode == MODE_THIRD && on && pressed {
                ON.store(false, Ordering::Relaxed);
                WE_SET_MODE.store(false, Ordering::Relaxed);
                log("game left first person on a camera press: mod follows (OFF)");
            }
            return;
        }
        if !pressed {
            return;
        }
        if on {
            ON.store(false, Ordering::Relaxed);
            PENDING.store(2, Ordering::Relaxed);
            log("camera button: first person OFF");
        } else if mode == MODE_THIRD && view == 0 && prev_view != 0 {
            ON.store(true, Ordering::Relaxed);
            PENDING.store(1, Ordering::Relaxed);
            log(&format!("camera button: first person ON (cycle went round from view {prev_view})"));
        }
    }
}

/// In place of the game's "is the 4th view slot offered" check: the game's own answer, or yes
/// when the mod's 4th-slot first person is on and the game's camera lock is not.
unsafe extern "system" fn on_slot_gate(ctl: usize, a2: usize, a3: usize, a4: usize) -> u8 {
    let tramp = SLOT_GATE_ORIGINAL.load(Ordering::Relaxed);
    // SAFETY: the trampoline runs the moved instructions and jumps back into the function.
    let gate: unsafe extern "system" fn(usize, usize, usize, usize) -> u8 = unsafe { std::mem::transmute(tramp) };
    let own = unsafe { gate(ctl, a2, a3, a4) };
    if own != 0 || ctl == 0 || !ENABLED.load(Ordering::Relaxed) || !CONFIG.get().is_some_and(|c| c.slot) {
        return own;
    }
    // Yes everywhere, cars too. The pair the game's check also tests (0x1406de550 / 0x1406de570:
    // [ctl+0xe6] / [ctl+0xe7], picked by 0x144fc2390) is its on-foot / in-vehicle flag pair, not a
    // camera lock: honouring it took view 4 away in cars (only 3 views there).
    1
}

/// In place of the selector list builder: the game's list, then its 4th-slot entry moved from the
/// front to the end (and the highlight moved with it), so first person shows as view 4.
unsafe extern "system" fn on_list(ctl: usize, a2: usize, a3: usize, a4: usize) -> usize {
    let original = LIST_ORIGINAL.load(Ordering::Relaxed);
    // SAFETY: the function as it was, same arguments.
    let build: unsafe extern "system" fn(usize, usize, usize, usize) -> usize = unsafe { std::mem::transmute(original) };
    let r = unsafe { build(ctl, a2, a3, a4) };
    if ctl == 0 || !ENABLED.load(Ordering::Relaxed) || !CONFIG.get().is_some_and(|c| c.slot) {
        return r;
    }
    // SAFETY: the controller object the builder just wrote: at most 4 entries at +0x88..+0x98.
    unsafe {
        let count = ((ctl + CTL_LIST_COUNT) as *const u32).read_volatile() as usize;
        if !(1..=4).contains(&count) {
            return r;
        }
        let list = (ctl + CTL_LIST) as *mut u32;
        let mut entries: Vec<u32> = (0..count).map(|i| list.add(i).read_volatile()).collect();
        let sel = (ctl + CTL_LIST_SELECTED) as *mut u32;
        let at = sel.read_volatile() as usize;
        let selected_entry = entries.get(at).copied();
        // The game puts the 4th-view entry first (on foot) or leaves it out (cars): last, always.
        entries.retain(|&e| e != SLOT4_ENTRY);
        if entries.len() >= 4 {
            return r;
        }
        entries.push(SLOT4_ENTRY);
        for (i, &e) in entries.iter().enumerate() {
            list.add(i).write_volatile(e);
        }
        ((ctl + CTL_LIST_COUNT) as *mut u32).write_volatile(entries.len() as u32);
        let slot4 = ((ctl + CTL_SLOT4) as *const u8).read_volatile() == 1;
        let new_at = if slot4 || ON.load(Ordering::Relaxed) {
            entries.len() - 1
        } else {
            selected_entry.and_then(|e| entries.iter().position(|&x| x == e)).unwrap_or(0)
        };
        sel.write_volatile(new_at as u32);
    }
    r
}

/// F4: keep the selector in step (4th slot chosen while in first person, view 1 after).
unsafe fn selector_follows_toggle(base: usize, now_on: bool) {
    unsafe {
        let try_ctl: unsafe extern "system" fn() -> usize = std::mem::transmute(base + TRY_CTL_RVA);
        let ctl = try_ctl();
        if ctl == 0 {
            return;
        }
        if now_on {
            ((ctl + CTL_VIEW) as *mut u32).write_volatile(3);
            ((ctl + CTL_SLOT4) as *mut u8).write_volatile(1);
        } else {
            ((ctl + CTL_SLOT4) as *mut u8).write_volatile(0);
            ((ctl + CTL_VIEW) as *mut u32).write_volatile(0);
            FALLBACK.store(false, Ordering::Relaxed);
        }
    }
}

/// Passes the toggle to the game's own first-person mode, and keeps it there while the player
/// plays in the normal third-person mode (a cutscene or a respawn may put it back to 0; the
/// player's own cinematic mode 1 is left alone).
unsafe fn game_mode(base: usize, frame: usize) {
    unsafe {
        let try_ctl: unsafe extern "system" fn() -> usize = std::mem::transmute(base + TRY_CTL_RVA);
        let ctl = try_ctl();
        if ctl == 0 {
            return;
        }
        let set_mode: unsafe extern "system" fn(usize, u32) = std::mem::transmute(base + SET_MODE_RVA);
        let mode = ((ctl + CTL_MODE) as *const u32).read_volatile();
        match PENDING.swap(0, Ordering::Relaxed) {
            1 => {
                set_mode(ctl, MODE_FIRST);
                WE_SET_MODE.store(true, Ordering::Relaxed);
                WHO_DRAWS.store(0, Ordering::Relaxed);
                log(&format!("game camera mode {mode} -> 2 (first person)"));
                return;
            }
            2 => {
                if mode == MODE_FIRST && WE_SET_MODE.swap(false, Ordering::Relaxed) {
                    set_mode(ctl, MODE_THIRD);
                    log("game camera mode 2 -> 0 (third person)");
                }
                return;
            }
            _ => {}
        }
        if ON.load(Ordering::Relaxed) && mode == MODE_THIRD && gameplay_view_shown(base, frame) {
            // At most once a second, so a context that refuses first person is not fought.
            let now = FRAME_NO.load(Ordering::Relaxed);
            let last = LAST_ASSERT.load(Ordering::Relaxed);
            if now.wrapping_sub(last) >= 60 || last == 0 {
                LAST_ASSERT.store(now.max(1), Ordering::Relaxed);
                set_mode(ctl, MODE_FIRST);
                WE_SET_MODE.store(true, Ordering::Relaxed);
            }
        }
    }
}

/// True while what is on screen is the gameplay director's view (not a cutscene, scripted,
/// cinematic or switch camera): the running frame is then a clone of its output (0x1453af717).
unsafe fn gameplay_view_shown(base: usize, frame: usize) -> bool {
    unsafe {
        let director = ((base + GAMEPLAY_DIRECTOR_RVA) as *const usize).read_volatile();
        if director == 0 {
            return false;
        }
        let shown = decode(rd4(frame + F_POS));
        let gameplay = decode(rd4(director + DIRECTOR_FRAME + F_POS));
        finite3(shown) && dist2(shown, gameplay) <= 0.01 * 0.01
    }
}

unsafe fn first_person(base: usize, frame: usize, cfg: &Config) {
    unsafe {
        let ped = ((base + PLAYER_PED_RVA) as *const usize).read_volatile();
        let director = ((base + GAMEPLAY_DIRECTOR_RVA) as *const usize).read_volatile();
        if ped == 0 || director == 0 {
            return;
        }
        // Only when what is on screen is the gameplay director's view (not a cutscene, scripted,
        // cinematic or switch camera): the running frame is then a clone of its output.
        let shown = decode(rd4(frame + F_POS));
        let gameplay = decode(rd4(director + DIRECTOR_FRAME + F_POS));
        if !finite3(shown) || dist2(shown, gameplay) > 0.01 * 0.01 {
            // View 4's own camera may not be a gameplay camera at all: after a quarter second of
            // that in normal play, put the selector's camera on view 1 underneath (first person
            // stays on; the next camera press still leaves it).
            if cfg.slot && !cfg.game_mode && !FALLBACK.load(Ordering::Relaxed) {
                let n = NOT_SHOWN.fetch_add(1, Ordering::Relaxed) + 1;
                if n == 8 {
                    let try_ctl: unsafe extern "system" fn() -> usize = std::mem::transmute(base + TRY_CTL_RVA);
                    let ctl = try_ctl();
                    if ctl != 0 && ((ctl + CTL_SLOT4) as *const u8).read_volatile() == 1 {
                        FALLBACK.store(true, Ordering::Relaxed);
                        ((ctl + CTL_SLOT4) as *mut u8).write_volatile(0);
                        ((ctl + CTL_VIEW) as *mut u32).write_volatile(0);
                        log("view 4's own camera is not a gameplay camera: first person now on view 1's camera underneath");
                    }
                }
            }
            return;
        }
        NOT_SHOWN.store(0, Ordering::Relaxed);
        let bone_pos: unsafe extern "system" fn(usize, u32, *mut F4) -> u8 =
            std::mem::transmute(base + BONE_POS_RVA);
        let mut head = F4::default();
        if bone_pos(ped, SKEL_HEAD, &mut head) != 1 {
            return;
        }
        let head = [head.0[0], head.0[1], head.0[2]];
        // A head more than 30 m from the camera is not this camera's player (a switch in
        // progress, a teleport): leave the frame alone.
        if !finite3(head) || dist2(head, shown) > 30.0 * 30.0 {
            return;
        }
        // The game's own first-person camera already at the eyes: leave it exactly as it is.
        if cfg.game_mode && dist2(head, shown) < 0.35 * 0.35 {
            if WHO_DRAWS.swap(1, Ordering::Relaxed) != 1 && WHO_LOGS.fetch_add(1, Ordering::Relaxed) < 20 {
                log("the game's own first-person camera is drawing (camera at the head): no change made");
            }
            return;
        }
        if WHO_DRAWS.swap(2, Ordering::Relaxed) != 2 && WHO_LOGS.fetch_add(1, Ordering::Relaxed) < 20 {
            log("camera is away from the head: our head view is drawing");
        }
        let ped_id = ((ped + PED_ID) as *const u32).read_volatile();
        let vehicle_of: unsafe extern "system" fn(u32) -> usize = std::mem::transmute(base + PED_VEHICLE_RVA);
        let in_vehicle = vehicle_of(ped_id) != 0;
        let (fwd_m, up_m, fov) =
            if in_vehicle { (cfg.car_forward, cfg.car_up, cfg.car_fov) } else { (cfg.forward, cfg.up, cfg.fov) };
        let f = rd4(frame + F_FORWARD);
        let u = rd4(frame + F_UP);
        let eye = [
            head[0] + f[0] * fwd_m + u[0] * up_m,
            head[1] + f[1] * fwd_m + u[1] * up_m,
            head[2] + f[2] * fwd_m + u[2] * up_m,
        ];
        if !finite3(eye) {
            return;
        }

        // What is drawn and culled.
        move_pos(frame + F_POS, eye);
        ((frame + F_NEAR) as *mut f32).write_volatile(cfg.near);
        if fov > 0.0 {
            ((frame + F_FOV) as *mut f32).write_volatile(fov);
        }

        // What the game's "current camera frame" readers (aim among them) see until the next
        // camera update, which puts both back first (on_update).
        let camera = ((director + DIRECTOR_CAMERA) as *const usize).read_volatile();
        let mut saved = SAVED.lock().unwrap_or_else(|e| e.into_inner());
        let director_pos = rd4(director + DIRECTOR_FRAME + F_POS);
        let camera_pos = if camera != 0 { rd4(camera + CAMERA_FRAME + F_POS) } else { [0.0; 4] };
        *saved = Some(Saved { director, director_pos, camera, camera_pos });
        move_pos(director + DIRECTOR_FRAME + F_POS, eye);
        if camera != 0 {
            move_pos(camera + CAMERA_FRAME + F_POS, eye);
        }
        drop(saved);

        let n = FRAMES_MOVED.fetch_add(1, Ordering::Relaxed);
        if n == 0 {
            log(&format!(
                "first frame moved to the head: head {head:?} eye {eye:?} (camera was at {shown:?}), in vehicle {in_vehicle}"
            ));
        }
    }
}

/// Entry of camManager::Update (both passes): put back the two frames we moved for the aim
/// readers, then run the update as it was.
unsafe extern "system" fn on_update(pre_pass: usize, a2: usize, a3: usize, a4: usize) {
    restore();
    let tramp = UPDATE_ORIGINAL.load(Ordering::Relaxed);
    // SAFETY: the trampoline runs the moved instructions and jumps back into the function.
    // The register arguments are passed on untouched (Update reads only cl, but be exact).
    let update: unsafe extern "system" fn(usize, usize, usize, usize) = unsafe { std::mem::transmute(tramp) };
    unsafe { update(pre_pass, a2, a3, a4) }
}

fn restore() {
    let Some(s) = SAVED.lock().unwrap_or_else(|e| e.into_inner()).take() else {
        return;
    };
    let base = BASE.load(Ordering::Relaxed);
    // SAFETY: the director object lives as long as the camera manager (created at init, never
    // replaced while playing); the camera is only written if the director still holds it.
    unsafe {
        let director = ((base + GAMEPLAY_DIRECTOR_RVA) as *const usize).read_volatile();
        if director != s.director {
            return;
        }
        ((director + DIRECTOR_FRAME + F_POS) as *mut [f32; 4]).write_volatile(s.director_pos);
        let camera = ((director + DIRECTOR_CAMERA) as *const usize).read_volatile();
        if camera != 0 && camera == s.camera {
            ((camera + CAMERA_FRAME + F_POS) as *mut [f32; 4]).write_volatile(s.camera_pos);
        }
    }
}

// --- installing --------------------------------------------------------------------------------

unsafe fn bytes_at(addr: usize, n: usize) -> &'static [u8] {
    unsafe { std::slice::from_raw_parts(addr as *const u8, n) }
}

fn enabled_get() -> bool {
    ENABLED.load(Ordering::Acquire)
}

fn enabled_set(on: bool) {
    if ENABLED.swap(on, Ordering::AcqRel) != on {
        log(if on { "Mod Settings: mod ON (view 4 / F4 available)" } else { "Mod Settings: mod OFF (the game's own camera)" });
    }
}

/// Places the mod's hooks on the executable at `base` (unless `BBC_MOD_FIRST_PERSON=0`) and registers
/// its Mod Settings switch. Call before the executable runs.
pub fn install(base: usize) {
    let env = std::env::var("BBC_MOD_FIRST_PERSON").ok();
    if env.as_deref().is_some_and(|v| v.trim() == "0") {
        return;
    }
    let cfg = config();
    let _ = CONFIG.set(cfg);
    BASE.store(base, Ordering::Release);
    // SAFETY: base is the mapped executable; none of its code has run yet.
    match unsafe { place(base) } {
        Ok(n) => {
            // Start value: the launcher's switch, then the choice saved from Mod Settings (mods.ini).
            ENABLED.store(env.as_deref().is_some_and(|v| v.trim() == "1"), Ordering::Release);
            bbc_mods::switches::register(bbc_mods::switches::Switch {
                group: "First Person",
                key: "first_person.enabled",
                label: "First person view",
                help: "Adds first person as camera view 4, on foot and in vehicles: hold D-pad down + X to change camera, or F4.",
                get: enabled_get,
                set: enabled_set,
            });
            let enabled = ENABLED.load(Ordering::Acquire);
            let start_on = cfg.start_on && enabled;
            ON.store(start_on, Ordering::Relaxed);
            if start_on {
                PENDING.store(1, Ordering::Relaxed);
            }
            log(&format!(
                "{n}/4 hooks placed; mod {} (Mod Settings > First Person); first person {} (F4 / hold D-pad down + X), \
                 game's own mode 2 {}, 4th selector view {}; foot fwd {} up {}, car fwd {} up {}, near {}",
                if enabled { "ON" } else { "OFF" },
                if start_on { "on" } else { "off until chosen" },
                if cfg.game_mode { "used" } else { "not used" },
                if cfg.slot { "on" } else { "off" },
                cfg.forward,
                cfg.up,
                cfg.car_forward,
                cfg.car_up,
                cfg.near
            ));
        }
        Err(e) => tracing::warn!("first-person: NOT installed: {e}; the game runs unchanged"),
    }
}

unsafe fn place(base: usize) -> Result<u32, String> {
    unsafe {
        let checks: [(&str, usize, &[u8]); 14] = [
            ("4th view slot check", SLOT_GATE_RVA, &SLOT_GATE_BYTES),
            ("selector list builder", LIST_RVA, &LIST_BYTES),
            ("camera lock test a", CAM_LOCK_A_RVA, &CAM_LOCK_BYTES),
            ("camera lock test b", CAM_LOCK_B_RVA, &CAM_LOCK_BYTES),
            ("TryGetViewModeController", TRY_CTL_RVA, &TRY_CTL_BYTES),
            ("SetCamMode", SET_MODE_RVA, &SET_MODE_BYTES),
            ("camera press stamp", PRESS_STORE_RVA, &PRESS_STORE_BYTES),
            ("view cycle", CYCLE_RVA, &CYCLE_BYTES),
            ("camManager::Update", UPDATE_RVA, &UPDATE_BYTES),
            ("lea PropagateFrame", CALL_RVA - 8, &CALL_LEA_BYTES),
            ("PropagateFrame", PROPAGATE_RVA, &PROPAGATE_BYTES),
            ("GetEntityBoneWorldPos", BONE_POS_RVA, &BONE_POS_BYTES),
            ("GetVehiclePedIsIn", PED_VEHICLE_RVA, &PED_VEHICLE_BYTES),
            ("GetPlayerPed", PLAYER_PED_FN_RVA, &PLAYER_PED_FN_BYTES),
        ];
        for (name, rva, want) in checks {
            if bytes_at(base + rva, want.len()) != want {
                return Err(format!("{name} at {:#x} is not the code this mod knows (another exe build?)", 0x1_4000_0000 + rva));
            }
        }
        if bytes_at(base + GAMEPLAY_DIRECTOR_GETTER_RVA, 8) != GAMEPLAY_DIRECTOR_GETTER_BYTES {
            return Err("gameplay director getter differs".into());
        }
        let player_global = base + PLAYER_PED_FN_RVA + 11 + 0x0a6a_6afd;
        let director_global = base + GAMEPLAY_DIRECTOR_GETTER_RVA + 7 + 0x0498_b0d1;
        if player_global != base + PLAYER_PED_RVA || director_global != base + GAMEPLAY_DIRECTOR_RVA {
            return Err("global addresses do not match".into());
        }
        let call_bytes = bytes_at(base + CALL_RVA, 5);
        if call_bytes[0] != 0xE8 {
            return Err(format!(
                "call PropagateFrame at {:#x} is not a rel32 call (got {:02x?})",
                0x1_4000_0000 + CALL_RVA,
                call_bytes
            ));
        }
        let disp = i32::from_le_bytes(call_bytes[1..5].try_into().expect("four bytes"));
        let prev_target = (base + CALL_RVA + 5).wrapping_add_signed(disp as isize);
        let expected_target = base + PROPAGATE_RVA;
        if prev_target != expected_target {
            if !is_executable_addr(prev_target) {
                return Err(format!(
                    "call PropagateFrame at {:#x} targets non-executable {prev_target:#x}",
                    0x1_4000_0000 + CALL_RVA
                ));
            }
            log(&format!(
                "call PropagateFrame at {:#x} already redirected to {prev_target:#x} (e.g. VODKA first-person FOV): chaining cleanly",
                base + CALL_RVA
            ));
        }
        // The restore detour first: the call-site hook moves frames that only it puts back.
        bbc_mods::host::detour(
            base + UPDATE_RVA,
            &UPDATE_BYTES[..UPDATE_MOVED],
            on_update as *const () as usize,
            &UPDATE_ORIGINAL,
        )
        .map_err(|e| format!("camManager::Update detour: {e}"))?;
        call_site(base + CALL_RVA, prev_target, on_before_propagate as *const () as usize)
            .map_err(|e| format!("PropagateFrame call site: {e}"))?;
        let mut placed = 2;
        match bbc_mods::host::detour(
            base + SLOT_GATE_RVA,
            &SLOT_GATE_BYTES[..SLOT_GATE_MOVED],
            on_slot_gate as *const () as usize,
            &SLOT_GATE_ORIGINAL,
        ) {
            Ok(()) => placed += 1,
            Err(e) => tracing::warn!("first-person: 4th view slot check not hooked ({e}): first person stays on F4 / the cycle wrap"),
        }
        match bbc_mods::host::detour(
            base + LIST_RVA,
            &LIST_BYTES[..LIST_MOVED],
            on_list as *const () as usize,
            &LIST_ORIGINAL,
        ) {
            Ok(()) => placed += 1,
            Err(e) => tracing::warn!("first-person: selector list not hooked ({e}): first person shows as view 1"),
        }
        Ok(placed)
    }
}

// --- the one call-site hook (the host hands mods only its inline detour) -----------------------

unsafe fn is_executable_addr(addr: usize) -> bool {
    use windows_sys::Win32::System::Memory::{
        MEM_COMMIT, MEMORY_BASIC_INFORMATION, PAGE_EXECUTE, PAGE_EXECUTE_READ, PAGE_EXECUTE_READWRITE,
        PAGE_EXECUTE_WRITECOPY, VirtualQuery,
    };
    let mut mbi = std::mem::MaybeUninit::<MEMORY_BASIC_INFORMATION>::zeroed();
    let got = unsafe { VirtualQuery(addr as *const _, mbi.as_mut_ptr(), std::mem::size_of::<MEMORY_BASIC_INFORMATION>()) };
    if got == 0 {
        return false;
    }
    let mbi = unsafe { mbi.assume_init() };
    const EXEC_MASK: u32 = PAGE_EXECUTE | PAGE_EXECUTE_READ | PAGE_EXECUTE_READWRITE | PAGE_EXECUTE_WRITECOPY;
    mbi.State == MEM_COMMIT && (mbi.Protect & EXEC_MASK) != 0
}

/// Position-independent x86-64 pre-call thunk:
/// saves flags, all Win64 volatile GPRs (`rax, rcx, rdx, r8..r11`), and `xmm0..xmm5`,
/// calls `before(rcx)` on a 16-byte-aligned stack with 32-byte shadow space, restores every
/// register and flag, and tail-jumps to `next_target`. Because it tail-jumps without pushing an
/// extra return address, `[rsp]` remains the caller's exact return address (`target + 5`) and
/// `rsp + 8` remains the caller's stack frame — keeping host hooks like VODKA v0.7.0's
/// `first_person_fov::before_publish` completely intact.
fn build_before_call_thunk(before: usize, next_target: usize) -> Vec<u8> {
    let mut c = Vec::with_capacity(144);
    // pushfq; push rax; push rcx; push rdx; push r8; push r9; push r10; push r11 (8 * 8 = 0x40)
    c.extend_from_slice(&[0x9C, 0x50, 0x51, 0x52, 0x41, 0x50, 0x41, 0x51, 0x41, 0x52, 0x41, 0x53]);
    // sub rsp, 0x88 (0x20 shadow + 6*0x10 xmm0..xmm5 + 0x08 align -> rsp is 16-byte aligned)
    c.extend_from_slice(&[0x48, 0x81, 0xEC, 0x88, 0x00, 0x00, 0x00]);
    for x in 0..6u8 {
        // movdqu [rsp + 0x20 + 0x10*x], xmm{x}
        c.extend_from_slice(&[0xF3, 0x0F, 0x7F, 0x44 | (x << 3), 0x24, 0x20 + 0x10 * x]);
    }
    // rcx still holds the first argument (`frame: *mut u8`).
    // mov rax, before; call rax
    c.extend_from_slice(&[0x48, 0xB8]);
    c.extend_from_slice(&(before as u64).to_le_bytes());
    c.extend_from_slice(&[0xFF, 0xD0]);
    for x in 0..6u8 {
        // movdqu xmm{x}, [rsp + 0x20 + 0x10*x]
        c.extend_from_slice(&[0xF3, 0x0F, 0x6F, 0x44 | (x << 3), 0x24, 0x20 + 0x10 * x]);
    }
    // add rsp, 0x88
    c.extend_from_slice(&[0x48, 0x81, 0xC4, 0x88, 0x00, 0x00, 0x00]);
    // pop r11; pop r10; pop r9; pop r8; pop rdx; pop rcx; pop rax; popfq
    c.extend_from_slice(&[0x41, 0x5B, 0x41, 0x5A, 0x41, 0x59, 0x41, 0x58, 0x5A, 0x59, 0x58, 0x9D]);
    // jmp qword ptr [rip + 0]; dq next_target
    c.extend_from_slice(&[0xFF, 0x25, 0x00, 0x00, 0x00, 0x00]);
    c.extend_from_slice(&(next_target as u64).to_le_bytes());
    c
}

/// Redirects the `call rel32` at `target` (currently targeting `prev_target`) to a register-
/// preserving pre-call thunk that runs `before(rcx)` and tail-jumps to `prev_target`. On an error
/// the code is left unchanged.
///
/// # Safety
/// `target` is a direct `E8 rel32` call in mapped code currently targeting `prev_target`; `before`
/// has `extern "system" fn(*mut u8)` ABI and lives as long as the process; no thread runs those
/// bytes yet.
unsafe fn call_site(target: usize, prev_target: usize, before: usize) -> Result<(), String> {
    use windows_sys::Win32::System::Diagnostics::Debug::FlushInstructionCache;
    use windows_sys::Win32::System::Memory::{
        MEM_COMMIT, MEM_RELEASE, MEM_RESERVE, PAGE_EXECUTE_READ, PAGE_EXECUTE_READWRITE, PAGE_PROTECTION_FLAGS,
        VirtualAlloc, VirtualFree, VirtualProtect,
    };
    use windows_sys::Win32::System::Threading::GetCurrentProcess;
    unsafe {
        let cur = bytes_at(target, 5);
        if cur[0] != 0xE8 {
            return Err(format!("call site at {target:#x} is not a rel32 call"));
        }
        let cur_disp = i32::from_le_bytes(cur[1..5].try_into().expect("four bytes"));
        let cur_target = (target + 5).wrapping_add_signed(cur_disp as isize);
        if cur_target != prev_target {
            return Err(format!(
                "call site at {target:#x} changed unexpectedly ({cur_target:#x} != {prev_target:#x})"
            ));
        }
        // A block of ours within +-2 GB of the call: try 64 KB steps below, then above.
        const STEP: usize = 0x1_0000;
        const SPAN: usize = 0x7000_0000;
        let mut block = 0usize;
        let start = target & !(STEP - 1);
        for i in 1..(SPAN / STEP) {
            for at in [start.wrapping_sub(i * STEP), start + i * STEP] {
                if at == 0 || at.abs_diff(target) > SPAN {
                    continue;
                }
                let p = VirtualAlloc(at as *const _, 0x1000, MEM_COMMIT | MEM_RESERVE, PAGE_EXECUTE_READWRITE);
                if !p.is_null() {
                    block = p as usize;
                    break;
                }
            }
            if block != 0 {
                break;
            }
        }
        if block == 0 {
            return Err(format!("no free memory within reach of {target:#x}"));
        }
        let Ok(rel) = i32::try_from(block as i64 - (target as i64 + 5)) else {
            VirtualFree(block as *mut _, 0, MEM_RELEASE);
            return Err(format!("call thunk at {block:#x} out of rel32 reach from {target:#x}"));
        };
        let thunk = build_before_call_thunk(before, prev_target);
        std::ptr::copy_nonoverlapping(thunk.as_ptr(), block as *mut u8, thunk.len());
        let mut was: PAGE_PROTECTION_FLAGS = 0;
        if VirtualProtect(block as *const _, 0x1000, PAGE_EXECUTE_READ, &mut was) == 0 {
            VirtualFree(block as *mut _, 0, MEM_RELEASE);
            return Err(format!("VirtualProtect(thunk {block:#x}) failed"));
        }
        FlushInstructionCache(GetCurrentProcess(), block as *const _, thunk.len());

        let mut new = [0xE8u8; 5];
        new[1..].copy_from_slice(&rel.to_le_bytes());
        if VirtualProtect(target as *const _, 5, PAGE_EXECUTE_READWRITE, &mut was) == 0 {
            VirtualFree(block as *mut _, 0, MEM_RELEASE);
            return Err(format!("VirtualProtect failed at {target:#x}"));
        }
        std::ptr::copy_nonoverlapping(new.as_ptr(), target as *mut u8, 5);
        let mut ignored: PAGE_PROTECTION_FLAGS = 0;
        VirtualProtect(target as *const _, 5, was, &mut ignored);
        FlushInstructionCache(GetCurrentProcess(), target as *const _, 5);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicU64;

    static ORDER: AtomicU32 = AtomicU32::new(0);
    static SEEN_OUR_FRAME: AtomicUsize = AtomicUsize::new(0);
    static SEEN_HOST_RET: AtomicUsize = AtomicUsize::new(0);
    static SEEN_HOST_RCX: AtomicUsize = AtomicUsize::new(0);
    static SEEN_CALLEE_ARGS: [AtomicU64; 4] = [
        AtomicU64::new(0),
        AtomicU64::new(0),
        AtomicU64::new(0),
        AtomicU64::new(0),
    ];

    unsafe extern "system" fn mock_our_before(frame: *mut u8) {
        assert_eq!(ORDER.fetch_add(1, Ordering::SeqCst), 0);
        SEEN_OUR_FRAME.store(frame as usize, Ordering::SeqCst);
        unsafe { (frame as *mut u64).write(0x1111_2222_3333_4444) };
    }

    /// Mimics VODKA v0.7.0 `first_person_fov::before_publish(regs: *mut Regs)` checking
    /// `regs.ret == call_site + 5` and `regs.rcx == frame`.
    #[repr(C)]
    struct MockHostRegs {
        r11: u64,
        r10: u64,
        r9: u64,
        r8: u64,
        rdx: u64,
        rcx: u64,
        rax: u64,
        flags: u64,
        ret: u64,
    }

    unsafe extern "C" fn mock_host_before(regs: *mut MockHostRegs) {
        assert_eq!(ORDER.fetch_add(1, Ordering::SeqCst), 1);
        let r = unsafe { &*regs };
        SEEN_HOST_RET.store(r.ret as usize, Ordering::SeqCst);
        SEEN_HOST_RCX.store(r.rcx as usize, Ordering::SeqCst);
        // Verify our hook already wrote to `frame` before the host hook ran.
        assert_eq!(unsafe { (r.rcx as *const u64).read() }, 0x1111_2222_3333_4444);
    }

    unsafe extern "system" fn mock_callee(a1: u64, a2: u64, a3: u64, a4: u64) -> u64 {
        SEEN_CALLEE_ARGS[0].store(a1, Ordering::SeqCst);
        SEEN_CALLEE_ARGS[1].store(a2, Ordering::SeqCst);
        SEEN_CALLEE_ARGS[2].store(a3, Ordering::SeqCst);
        SEEN_CALLEE_ARGS[3].store(a4, Ordering::SeqCst);
        a2.wrapping_add(a3).wrapping_add(a4)
    }

    /// Builds a mock VODKA `callhook::before_thunk` (passes `&MockHostRegs` in `rcx`).
    fn build_mock_vodka_thunk(before: usize, resume: usize) -> Vec<u8> {
        let mut c = vec![0x9C, 0x50, 0x51, 0x52, 0x41, 0x50, 0x41, 0x51, 0x41, 0x52, 0x41, 0x53];
        c.extend_from_slice(&[0x48, 0x81, 0xEC, 0x88, 0x00, 0x00, 0x00]);
        for x in 0..6u8 {
            c.extend_from_slice(&[0xF3, 0x0F, 0x7F, 0x44 | (x << 3), 0x24, 0x20 + 0x10 * x]);
        }
        // lea rcx, [rsp+0x88]
        c.extend_from_slice(&[0x48, 0x8D, 0x8C, 0x24, 0x88, 0x00, 0x00, 0x00]);
        c.extend_from_slice(&[0x48, 0xB8]);
        c.extend_from_slice(&(before as u64).to_le_bytes());
        c.extend_from_slice(&[0xFF, 0xD0]);
        for x in 0..6u8 {
            c.extend_from_slice(&[0xF3, 0x0F, 0x6F, 0x44 | (x << 3), 0x24, 0x20 + 0x10 * x]);
        }
        c.extend_from_slice(&[0x48, 0x81, 0xC4, 0x88, 0x00, 0x00, 0x00]);
        c.extend_from_slice(&[0x41, 0x5B, 0x41, 0x5A, 0x41, 0x59, 0x41, 0x58, 0x5A, 0x59, 0x58, 0x9D]);
        c.extend_from_slice(&[0xFF, 0x25, 0x00, 0x00, 0x00, 0x00]);
        c.extend_from_slice(&(resume as u64).to_le_bytes());
        c
    }

    #[test]
    fn call_site_chains_existing_host_redirect_and_preserves_return_address_and_args() {
        use windows_sys::Win32::System::Diagnostics::Debug::FlushInstructionCache;
        use windows_sys::Win32::System::Memory::{
            MEM_COMMIT, MEM_RESERVE, PAGE_EXECUTE_READWRITE, VirtualAlloc,
        };
        use windows_sys::Win32::System::Threading::GetCurrentProcess;

        ORDER.store(0, Ordering::SeqCst);
        SEEN_OUR_FRAME.store(0, Ordering::SeqCst);
        SEEN_HOST_RET.store(0, Ordering::SeqCst);
        SEEN_HOST_RCX.store(0, Ordering::SeqCst);

        unsafe {
            let page = VirtualAlloc(std::ptr::null(), 0x1000, MEM_COMMIT | MEM_RESERVE, PAGE_EXECUTE_READWRITE) as usize;
            assert_ne!(page, 0);

            // Layout on `page`:
            // +0x000: caller(rcx, rdx, r8, r9): sub rsp, 0x28; call rel32 (+0x100); add rsp, 0x28; ret
            // +0x100: mock VODKA thunk -> calls mock_host_before(&regs), then jumps to mock_callee
            let caller_addr = page;
            let call_addr = page + 4;
            let vodka_thunk_addr = page + 0x100;

            let vodka_thunk = build_mock_vodka_thunk(mock_host_before as *const () as usize, mock_callee as *const () as usize);
            std::ptr::copy_nonoverlapping(vodka_thunk.as_ptr(), vodka_thunk_addr as *mut u8, vodka_thunk.len());

            let disp_to_vodka = i32::try_from(vodka_thunk_addr as i64 - (call_addr as i64 + 5)).unwrap();
            let mut caller_code = Vec::new();
            caller_code.extend_from_slice(&[0x48, 0x83, 0xEC, 0x28]); // sub rsp, 0x28
            caller_code.push(0xE8);
            caller_code.extend_from_slice(&disp_to_vodka.to_le_bytes()); // call vodka_thunk
            caller_code.extend_from_slice(&[0x48, 0x83, 0xC4, 0x28, 0xC3]); // add rsp, 0x28; ret
            std::ptr::copy_nonoverlapping(caller_code.as_ptr(), caller_addr as *mut u8, caller_code.len());
            FlushInstructionCache(GetCurrentProcess(), page as *const _, 0x200);

            // Now install our chained call_site hook on top of VODKA's already-redirected call!
            assert!(is_executable_addr(vodka_thunk_addr));
            call_site(call_addr, vodka_thunk_addr, mock_our_before as *const () as usize).unwrap();

            let mut frame: u64 = 0;
            let frame_ptr = std::ptr::addr_of_mut!(frame) as u64;
            let caller: unsafe extern "system" fn(u64, u64, u64, u64) -> u64 = std::mem::transmute(caller_addr);
            let ret_val = caller(frame_ptr, 0x100, 0x20, 0x03);

            assert_eq!(ret_val, 0x123);
            assert_eq!(ORDER.load(Ordering::SeqCst), 2);
            assert_eq!(SEEN_OUR_FRAME.load(Ordering::SeqCst), frame_ptr as usize);
            // Critical VODKA v0.7.0 invariant: regs.ret MUST equal call_addr + 5!
            assert_eq!(SEEN_HOST_RET.load(Ordering::SeqCst), call_addr + 5);
            assert_eq!(SEEN_HOST_RCX.load(Ordering::SeqCst), frame_ptr as usize);
            assert_eq!(SEEN_CALLEE_ARGS[0].load(Ordering::SeqCst), frame_ptr);
            assert_eq!(SEEN_CALLEE_ARGS[1].load(Ordering::SeqCst), 0x100);
            assert_eq!(SEEN_CALLEE_ARGS[2].load(Ordering::SeqCst), 0x20);
            assert_eq!(SEEN_CALLEE_ARGS[3].load(Ordering::SeqCst), 0x03);
        }
    }
}
