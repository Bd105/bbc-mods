//! 100% Native GTA VI 4th Radial Wheel Tab (`WEAPONS | ITEMS | EMOTES | CLOTHES`).
//!
//! Works directly inside `SCRN_HudQuickSelect` (`WeaponWheelRoot` `0xAAE9_639C`) alongside
//! `bbc_mods.dll`'s `undress.rs` and `custom_radio.dll`:
//! - `tab_pill.rs` clones `PRE_Tab_Vehicle` into `SP_Tabs` at index `2` (between `ITEMS` and
//!   `CLOTHES`) so all 4 native tabs are visibly present in the top bar:
//!     **`WEAPONS` | `ITEMS` | `EMOTES` | `CLOTHES`**
//!   (Lucia & female character swaps only — `EMOTES` hides automatically on Jason!).
//! - Pressing `Q` / `RB` walks cleanly left-to-right:
//!     `WEAPONS (0)` -> `ITEMS (1)` -> `EMOTES (2)` -> `CLOTHES (3)` -> `WEAPONS (0)`.
//! - Our cloned 4th pill's visibility, fade alpha (`+0x157`), shard highlight, and ON/OFF text
//!   styles are driven directly on the UI thread by `tab_pill.rs` without touching unrelated
//!   `WeaponWheelRoot` fields.
//! - All 8 radial slots render custom 128x128 4x4 MSAA Scaleform `RawImage` icons with `LT` / `RT`
//!   (or `Left` / `Right` / mouse scroll) cycling sub-variants (`1 / N`), and releasing `Tab` / `LB`
//!   (or pressing `D-Pad Down` / `Down Arrow`) immediately performs the emote!

use std::ffi::c_char;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, AtomicU64, AtomicUsize, Ordering};

use windows_sys::Win32::System::Threading::GetCurrentProcessId;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_LEFT, VK_RIGHT};
use windows_sys::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};

use crate::catalog::{self, SlotKind, WHEEL_SLOTS};
use crate::config;
use crate::detour;
use crate::icons;
use crate::math::{cs_joaat32, joaat32};
use crate::rva::{
    ENTRY_PAD_SET_BUTTON, ENTRY_TEXT_LOOKUP, ENTRY_UI_EVENT, ENTRY_UI_PUSH_EVENT,
    ENTRY_UI_REPLY, ENTRY_UITEXT_REFRESH, RVA_PAD_SET_BUTTON, RVA_TEXT_LOOKUP, RVA_UI_EVENT,
    RVA_UI_PUSH_EVENT, RVA_UI_REFRESH_FIELD, RVA_UI_REFRESH_OBJECT, RVA_UI_REPLY,
    RVA_UITEXT_REFRESH, VT_TEXT, base, holds_natives_lock, is_valid_ptr, read_safe, script_ctx,
};
use crate::sdk;
use crate::tab_pill;

// ============================================================================
// Verified `WeaponWheelRoot` & `HUD_QUICK_SELECT` Constants
// ============================================================================

const WHEEL_ROOT: u32 = 0xAAE9_639C;
const TILE_TYPE_DEFAULT: u64 = 0x1D_1AA6_6940;

const R_ITEMSLOTS: usize = 0x18;
const R_WEAPONSLOTS: usize = 0x20;
const R_CATEGORY: usize = 0x6C;
const R_ITEM_NAME: usize = 0x70;
const R_CENTRAL_NAME: usize = 0x78;
const R_FOCUS: usize = 0xFC;
const R_TAB_INDEX: usize = 0x104;
const R_TAB_WEAPONS: usize = 0x108;
const R_TAB_VEH_VIS: usize = 0x109;
const R_TAB_VEHICLE: usize = 0x10A;
const R_TAB_ITEMS: usize = 0x10B;
const R_ITEM_N: usize = 0x110;
const R_ITEM_OF: usize = 0x114;
const R_ITEM_COUNTER: usize = 0x118;
const R_DROP_VIS: usize = 0x128;
const R_DROP_EN: usize = 0x129;
const R_DROP_LOOT_VIS: usize = 0x12A;
const R_DROP_LOOT_EN: usize = 0x12B;
const R_USE_VISIBLE: usize = 0x13E;
const R_USE_ENABLED: usize = 0x13F;
const R_USE_LABEL: usize = 0x148;
const R_WEAR_VISIBLE: usize = 0x150;
const R_WEAR_ENABLED: usize = 0x151;
const R_STOW_VIS: usize = 0x186;
const R_STOW_EN: usize = 0x187;
const R_QUICK_LEFT: usize = 0x190;
const R_QUICK_RIGHT: usize = 0x1A0;
const ROOT_SIZE: usize = 0x1B0;
const FOCUS_NONE: u32 = 0xA;

const OUR_ROOT_FIELDS: &[usize] = &[
    R_CATEGORY,
    R_ITEM_NAME,
    R_ITEM_N,
    R_ITEM_OF,
    R_ITEM_COUNTER,
    R_USE_VISIBLE,
    R_USE_ENABLED,
    R_WEAR_VISIBLE,
    R_WEAR_ENABLED,
];

/// Prompt-only fields hidden while on `EMOTES` (never touch `_trayVisibility`,
/// `_areTrayOptionsAvailable`, `_isNavigationTrayVisible`, or `_quickUseSlot*` which are
/// read by the wheel script and `RPAN_WeaponOval` focus/navigation logic).
const HIDE_ON_EMOTES_FIELDS: &[usize] = &[
    R_DROP_VIS,
    R_DROP_EN,
    R_DROP_LOOT_VIS,
    R_DROP_LOOT_EN,
    R_STOW_VIS,
    R_STOW_EN,
];

// Observed to locate `PRE_Tab_Items` (final child 2 of `SP_Tabs`, verified in `undress.rs:117-118`)
// so `InsertChild(SP_Tabs, cloned, 2)` runs after `0x140669c74` has already loaded the last child!
const WW_TAB_ITEMS_LO: u32 = 0xBDC3_1176;
const WW_TAB_ITEMS_UP: u32 = 0xF522_DF79;
const TXT_PROMPT_FALLBACK: u32 = 0xDD55_35F5;

// Event channel & hashes (`HUD_QUICK_SELECT`)
const CHAN_HUD_QUICK_SELECT: u32 = 0x2C79_0E9C;
const EV_ITEM_FOCUSED: u32 = 0x9847_50E7;
const EV_ITEM_UNFOCUSED: u32 = 0xDA4D_50F6;
const HASH_ONE_LEFT_CI: u32 = joaat32("oneleft");
const HASH_ONE_LEFT_CS: u32 = cs_joaat32("oneLeft");
const HASH_ONE_RIGHT_CI: u32 = joaat32("oneright");
const HASH_ONE_RIGHT_CS: u32 = cs_joaat32("oneRight");

// Verified `ioPad::SetButton` indices (`0x007A4339..0x007A444E`)
const PAD_BTN_LT: u32 = 0;
const PAD_BTN_RT: u32 = 1;
const PAD_BTN_LB: u32 = 2;
const PAD_BTN_RB: u32 = 3;
const PAD_BTN_DPAD_DOWN: u32 = 14;

// 4-tab wheel state machine: WEAPONS (0) -> ITEMS (1) -> EMOTES (2) -> CLOTHES (3) -> WEAPONS (0).
const TAB_WEAPONS: u8 = 0;
const TAB_ITEMS: u8 = 1;
const TAB_EMOTES: u8 = 2;
const TAB_CLOTHES: u8 = 3;

// ============================================================================
// Disjoint Zero-UAF Static Local Text Lookup Table (`0xBEBE_8000..=0xBEBE_802F`)
// ============================================================================
// Slot `s` (0..8) owns 4 dedicated hashes:
//   cat(parity 0/1)  = TXT_SLOT_BASE + s * 4 + parity * 2
//   item(parity 0/1) = TXT_SLOT_BASE + s * 4 + parity * 2 + 1
// Swiping between ANY two slots ALWAYS produces a brand-new hash (instant Scaleform update),
// stepping a variant flips only that slot's parity bit, and staying on the same (slot, variant)
// returns the identical hash (zero flashing!).

const TXT_BASE: u32 = 0xBEBE_8000;
const TXT_PROMPT_ACTION: u32 = TXT_BASE + 7;
// `TXT_TAB_EMOTES` is `0xBEBE_800A` (served directly in `hook_text_lookup`).
const TXT_SLOT_BASE: u32 = TXT_BASE + 16; // 0xBEBE_8010..=0xBEBE_802F (8 slots * 4 hashes)
const TXT_SLOT_COUNT: usize = 48;
const TXT_BUF_LEN: usize = 160;

struct StaticTextTable {
    used: [bool; TXT_SLOT_COUNT],
    bufs: [[u8; TXT_BUF_LEN]; TXT_SLOT_COUNT],
}

static TEXT_TABLE: Mutex<StaticTextTable> = Mutex::new(StaticTextTable {
    used: [false; TXT_SLOT_COUNT],
    bufs: [[0u8; TXT_BUF_LEN]; TXT_SLOT_COUNT],
});

fn set_local_text(hash: u32, text: &str) {
    if hash < TXT_BASE || (hash - TXT_BASE) as usize >= TXT_SLOT_COUNT {
        return;
    }
    let idx = (hash - TXT_BASE) as usize;
    if let Ok(mut tbl) = TEXT_TABLE.lock() {
        let mut n = 0usize;
        for &b in text.as_bytes().iter().take(TXT_BUF_LEN - 1) {
            if b != 0 {
                tbl.bufs[idx][n] = b;
                n += 1;
            }
        }
        tbl.bufs[idx][n] = 0;
        tbl.used[idx] = true;
    }
}

fn ptr_local_text(hash: u32) -> Option<*const c_char> {
    if hash < TXT_BASE || (hash - TXT_BASE) as usize >= TXT_SLOT_COUNT {
        return None;
    }
    let idx = (hash - TXT_BASE) as usize;
    let tbl = TEXT_TABLE.lock().ok()?;
    if !tbl.used[idx] {
        return None;
    }
    Some(tbl.bufs[idx].as_ptr() as *const c_char)
}

// ============================================================================
// Trampolines & Wheel State
// ============================================================================

#[unsafe(no_mangle)]
static LE_ORIG_UI_EVENT: AtomicUsize = AtomicUsize::new(0);
#[unsafe(no_mangle)]
static LE_ORIG_UI_REPLY: AtomicUsize = AtomicUsize::new(0);
/// Underlying game `RVA_UI_EVENT` / `RVA_UI_REPLY` trampoline (behind `undress_stubs` when present),
/// used strictly while `TAB_STATE == TAB_EMOTES` on `WHEEL_ROOT` so `undress.rs` does not
/// re-highlight `ITEMS` (`R+0x10A = 1`) or snapshot our Emote tiles into its `ITEMS` cache.
#[unsafe(no_mangle)]
static LE_RAW_UI_EVENT: AtomicUsize = AtomicUsize::new(0);
#[unsafe(no_mangle)]
static LE_RAW_UI_REPLY: AtomicUsize = AtomicUsize::new(0);

static ORIG_TEXT_LOOKUP: AtomicUsize = AtomicUsize::new(0);
static ORIG_UI_PUSH_EVENT: AtomicUsize = AtomicUsize::new(0);
static ORIG_PAD_SET_BUTTON: AtomicUsize = AtomicUsize::new(0);
static ORIG_UITEXT_REFRESH: AtomicUsize = AtomicUsize::new(0);

static ROOT: AtomicUsize = AtomicUsize::new(0);
static SLOT_TILE: [AtomicUsize; 8] = [const { AtomicUsize::new(0) }; 8];
static PENDING_TILE: [AtomicUsize; 8] = [const { AtomicUsize::new(0) }; 8];
static PENDING_TILE_AT: AtomicU64 = AtomicU64::new(0);
static WHEEL_CTX: AtomicUsize = AtomicUsize::new(0);
static TILE_TYPE_LIVE: AtomicU64 = AtomicU64::new(TILE_TYPE_DEFAULT);
static STOCK_FALLBACK_ICON: AtomicU64 = AtomicU64::new(0);

static CAN_OPEN_CACHED: AtomicBool = AtomicBool::new(false);
static TAB_STATE: AtomicU8 = AtomicU8::new(TAB_WEAPONS);
static ENTERED_ITEMS_AT_MS: AtomicU64 = AtomicU64::new(0);
static RB_SEEN_UP_ON_ITEMS: AtomicBool = AtomicBool::new(false);
static SWALLOW_UNTIL_MS: AtomicU64 = AtomicU64::new(0);
static WHEEL_RELEASED_AT_MS: AtomicU64 = AtomicU64::new(0);

static FOCUSED_SLOT: AtomicU8 = AtomicU8::new(255);
static NEED_FULL_REDRAW: AtomicBool = AtomicBool::new(false);
static NEED_PARTIAL_REDRAW: AtomicBool = AtomicBool::new(false);
static NEED_TAB_FLAG_SYNC: AtomicBool = AtomicBool::new(false);
static LABEL_PING_PONG: AtomicBool = AtomicBool::new(false);
/// Cached `(slot, variant_idx)` and active text hashes so `on_field` never flips `LABEL_PING_PONG`
/// on every frame refresh (which caused 60Hz flashing of the center text!).
static LAST_LABEL_KEY: AtomicU32 = AtomicU32::new(u32::MAX);
static LAST_CAT_HASH: AtomicU32 = AtomicU32::new(TXT_SLOT_BASE);
static LAST_ITEM_HASH: AtomicU32 = AtomicU32::new(TXT_SLOT_BASE + 1);
static TEXT_LOOKUP_LOG_COUNT: AtomicU32 = AtomicU32::new(0);
static RAW_NUM_LOG_COUNT: AtomicU32 = AtomicU32::new(0);
static LAST_RAW_NUM_KEY: AtomicU64 = AtomicU64::new(0);
static PUSH_EV_LOG_COUNT: AtomicU32 = AtomicU32::new(0);

static WHEEL_PAD: AtomicUsize = AtomicUsize::new(0);
static WHEEL_HELD: AtomicBool = AtomicBool::new(false);
static SWALLOW_RB: AtomicBool = AtomicBool::new(false);
static WAS_RB: AtomicBool = AtomicBool::new(false);
static WAS_DPAD_DOWN: AtomicBool = AtomicBool::new(false);
static WAS_LT: AtomicBool = AtomicBool::new(false);
static WAS_RT: AtomicBool = AtomicBool::new(false);
static WAS_KB_LEFT: AtomicBool = AtomicBool::new(false);
static WAS_KB_RIGHT: AtomicBool = AtomicBool::new(false);
static LAST_CYCLE_MS: AtomicU64 = AtomicU64::new(0);

/// Remembered sub-variant index per radial slot (`0..8`).
static SLOT_VARIANTS: Mutex<[usize; 8]> = Mutex::new([0; 8]);

/// Queued pick `(slot, variant_idx)` consumed by the main script-thread tick.
static PENDING_PICK: Mutex<Option<(usize, usize)>> = Mutex::new(None);

thread_local! {
    static IN_OURS: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static IN_PILL_INJECT: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static PREV_FIELDS: std::cell::Cell<[usize; 2]> = const { std::cell::Cell::new([0; 2]) };
}

// ============================================================================
// Inline Assembly Wrappers for `RVA_UI_EVENT` & `RVA_UI_REPLY`
// ============================================================================

unsafe extern "C" {
    fn le_ui_event_stub();
    fn le_ui_reply_stub();
}

std::arch::global_asm!(
    ".p2align 4",
    ".globl le_ui_event_stub",
    "le_ui_event_stub:",
    "push rcx", "push rdx", "push r8", "push r9", "push rax", "push r10", "push r11",
    "sub rsp, 0x60",
    "movups [rsp + 0x20], xmm0", "movups [rsp + 0x30], xmm1",
    "movups [rsp + 0x40], xmm2", "movups [rsp + 0x50], xmm3",
    "xor ecx, ecx",
    "call {ui_cb}",
    "test eax, eax",
    "jnz 1f",
    "movups xmm0, [rsp + 0x20]", "movups xmm1, [rsp + 0x30]",
    "movups xmm2, [rsp + 0x40]", "movups xmm3, [rsp + 0x50]",
    "add rsp, 0x60",
    "pop r11", "pop r10", "pop rax", "pop r9", "pop r8", "pop rdx", "pop rcx",
    "jmp qword ptr [rip + LE_ORIG_UI_EVENT]",
    "1:",
    "movups xmm0, [rsp + 0x20]", "movups xmm1, [rsp + 0x30]",
    "movups xmm2, [rsp + 0x40]", "movups xmm3, [rsp + 0x50]",
    "add rsp, 0x60",
    "pop r11", "pop r10", "pop rax", "pop r9", "pop r8", "pop rdx", "pop rcx",
    "jmp qword ptr [rip + LE_RAW_UI_EVENT]",

    ".p2align 4",
    ".globl le_ui_reply_stub",
    "le_ui_reply_stub:",
    "push rcx", "push rdx", "push r8", "push r9", "push rax", "push r10", "push r11",
    "sub rsp, 0x60",
    "movups [rsp + 0x20], xmm0", "movups [rsp + 0x30], xmm1",
    "movups [rsp + 0x40], xmm2", "movups [rsp + 0x50], xmm3",
    "mov ecx, 1",
    "call {ui_cb}",
    "test eax, eax",
    "jnz 2f",
    "movups xmm0, [rsp + 0x20]", "movups xmm1, [rsp + 0x30]",
    "movups xmm2, [rsp + 0x40]", "movups xmm3, [rsp + 0x50]",
    "add rsp, 0x60",
    "pop r11", "pop r10", "pop rax", "pop r9", "pop r8", "pop rdx", "pop rcx",
    "jmp qword ptr [rip + LE_ORIG_UI_REPLY]",
    "2:",
    "movups xmm0, [rsp + 0x20]", "movups xmm1, [rsp + 0x30]",
    "movups xmm2, [rsp + 0x40]", "movups xmm3, [rsp + 0x50]",
    "add rsp, 0x60",
    "pop r11", "pop r10", "pop rax", "pop r9", "pop r8", "pop rdx", "pop rcx",
    "jmp qword ptr [rip + LE_RAW_UI_REPLY]",

    ui_cb = sym le_ui_callback,
);

/// Returns `1` to dispatch directly to `LE_RAW_UI_*` (strictly while on `EMOTES` for `WHEEL_ROOT`,
/// so `undress.rs` does not fight our 4-tab bar or snapshot our Emote tiles), or `0` for normal chain.
extern "C" fn le_ui_callback(is_object: u32, rdx: usize, r8: usize) -> u32 {
    let Some(root_hash) = read_safe::<u32>(rdx) else {
        return 0;
    };
    if root_hash != WHEEL_ROOT {
        return 0;
    }
    on_wheel_refresh(is_object != 0, r8);
    u32::from(is_emote_wheel_active())
}

// ============================================================================
// Public Queries & Script-Thread Tick Interface
// ============================================================================

#[inline]
pub fn is_emote_wheel_active() -> bool {
    TAB_STATE.load(Ordering::Acquire) == TAB_EMOTES
}

#[inline]
pub fn is_clothes_tab_active() -> bool {
    TAB_STATE.load(Ordering::Acquire) == TAB_CLOTHES
}

#[inline]
pub fn can_open_emotes() -> bool {
    CAN_OPEN_CACHED.load(Ordering::Acquire)
}

pub fn set_can_open(can_open: bool) {
    let prev = CAN_OPEN_CACHED.swap(can_open, Ordering::AcqRel);
    if prev != can_open {
        NEED_TAB_FLAG_SYNC.store(true, Ordering::Release);
        tab_pill::request_visual_sync();
    }
    if !can_open && is_emote_wheel_active() {
        leave_emotes_tab(TAB_ITEMS, false);
    }
}

pub fn take_pending_pick() -> Option<(usize, usize)> {
    PENDING_PICK.lock().ok()?.take()
}

pub fn get_variant(slot: usize) -> usize {
    let n = catalog::variant_count(slot);
    let idx = SLOT_VARIANTS.lock().map(|v| v[slot % 8]).unwrap_or(0);
    idx % n.max(1)
}

pub fn step_variant(slot: usize, delta: isize) -> usize {
    let n = catalog::variant_count(slot).max(1);
    let mut g = SLOT_VARIANTS.lock().unwrap_or_else(|e| e.into_inner());
    let cur = g[slot % 8] % n;
    let next = (cur as isize + delta).rem_euclid(n as isize) as usize;
    g[slot % 8] = next;
    next
}

// ============================================================================
// Memory / Validation Helpers
// ============================================================================

#[inline]
fn write<T: Copy>(at: usize, v: T) {
    if is_valid_ptr(at) {
        unsafe { (at as *mut T).write_unaligned(v) };
    }
}

fn script_type(t: u64) -> bool {
    (0x1..0x80).contains(&(t >> 32)) && (t & 0x7) == 0
}

fn type_of(obj_ref_addr: usize) -> Option<u64> {
    read_safe::<usize>(obj_ref_addr)
        .filter(|&p| is_valid_ptr(p))
        .and_then(read_safe::<u64>)
}

fn is_root(r: usize) -> bool {
    is_valid_ptr(r)
        && type_of(r + R_QUICK_LEFT).is_some_and(|t| {
            script_type(t)
                && t != TILE_TYPE_LIVE.load(Ordering::Relaxed)
                && type_of(r + R_QUICK_RIGHT) == Some(t)
        })
        && read_safe::<usize>(r + R_ITEMSLOTS).is_some_and(is_valid_ptr)
        && read_safe::<usize>(r + R_WEAPONSLOTS).is_some_and(is_valid_ptr)
}

fn tile_slot(t: usize) -> Option<u32> {
    let ty = read_safe::<u64>(t)?;
    let (slot, item) = (read_safe::<u32>(t + 8)?, read_safe::<u32>(t + 0x0C)?);
    if slot != item || slot >= 8 {
        return None;
    }
    if ty != TILE_TYPE_LIVE.load(Ordering::Relaxed) {
        if !script_type(ty) || slot == 0 {
            return None;
        }
        TILE_TYPE_LIVE.store(ty, Ordering::Relaxed);
    }
    Some(slot)
}

fn refresh_field(addr: usize) {
    let b = base();
    if b == 0 {
        return;
    }
    unsafe {
        let f: extern "win64" fn(u32, usize) = std::mem::transmute(b + RVA_UI_REFRESH_FIELD);
        f(WHEEL_ROOT, addr);
    }
}

fn refresh_object(addr: usize) {
    let b = base();
    if b == 0 {
        return;
    }
    unsafe {
        let f: extern "win64" fn(u32, usize) = std::mem::transmute(b + RVA_UI_REFRESH_OBJECT);
        f(WHEEL_ROOT, addr);
    }
}

/// When on `EMOTES`, keep `R_TAB_ITEMS (0x10B) == 1` (identical to `undress.rs`'s `CLOTHES` tab!)
/// so the wheel script's radial stick/mouse focus loop keeps running across all 8 slots, while
/// `tab_pill.rs` forces `PRE_Tab_Items` ("CLOTHES") OFF and `PRE_Tab_Emotes` ("EMOTES") ON on the UI thread.
fn sync_4tab_bar(r: usize) {
    if !is_emote_wheel_active() {
        return;
    }
    IN_OURS.with(|fl| fl.set(true));
    for &(off, want) in &[
        (R_TAB_WEAPONS, 0u8),
        (R_TAB_VEH_VIS, 1u8),
        (R_TAB_VEHICLE, 0u8),
        (R_TAB_ITEMS, 1u8),
    ] {
        if read_safe::<u8>(r + off) != Some(want) {
            write(r + off, want);
            refresh_field(r + off);
        }
    }
    IN_OURS.with(|fl| fl.set(false));
}

fn leave_emotes_tab(new_tab: u8, grace_swallow: bool) {
    let was = TAB_STATE.swap(new_tab, Ordering::AcqRel);
    NEED_FULL_REDRAW.store(false, Ordering::Release);
    NEED_PARTIAL_REDRAW.store(false, Ordering::Release);
    NEED_TAB_FLAG_SYNC.store(true, Ordering::Release);
    tab_pill::request_visual_sync();
    if grace_swallow {
        SWALLOW_UNTIL_MS.store(crate::now_ms().saturating_add(400), Ordering::Release);
    }
    if was == TAB_EMOTES {
        FOCUSED_SLOT.store(255, Ordering::Release);
        LAST_LABEL_KEY.store(u32::MAX, Ordering::Release);
        sdk::log(&format!(
            "lucia_emotes[wheel]: left EMOTES tab -> {new_tab} (grace={grace_swallow})"
        ));
    }
}

fn write_emote_tile(tile: usize, slot: usize) {
    let def = WHEEL_SLOTS[slot % 8];
    let n = catalog::variant_count(slot);
    let cur = get_variant(slot);
    let fallback = STOCK_FALLBACK_ICON.load(Ordering::Relaxed);
    let icon = icons::icon_for_tile(def.icon, fallback);
    let is_active_emote = crate::is_slot_currently_playing(slot);

    write(tile + 0x10, icon);
    write(tile + 0x18, 1u8); // _isVisible
    write(tile + 0x19, 1u8); // _isEnabled
    write(tile + 0x1A, 1u8); // _isActive
    write(tile + 0x1C, u8::from(n > 1)); // _isMultiple
    write(tile + 0x1D, u8::from(is_active_emote)); // _isEquipped
    write(tile + 0x1F, 0u8); // _isSlotEmpty = false
    write(tile + 0x20, 0u32);
    write(tile + 0x70, (cur + 1) as u32); // _currentItemIndex (1-based)
    write(tile + 0x74, n as u32); // _totalItemIndex
    write(tile + 0x78, u8::from(n > 1)); // _itemCounterVisibility
    write(tile + 0x88, u8::from(is_active_emote)); // checkmark
}

fn ensure_center_labels(slot: usize) -> (u32, u32) {
    let s = slot % 8;
    let v_idx = get_variant(s);
    let key = ((s as u32) << 16) | (v_idx as u32 & 0xFFFF);
    if LAST_LABEL_KEY.load(Ordering::Acquire) == key {
        return (
            LAST_CAT_HASH.load(Ordering::Acquire),
            LAST_ITEM_HASH.load(Ordering::Acquire),
        );
    }
    let def = WHEEL_SLOTS[s];
    let v_lbl = catalog::variant_label(s, v_idx);
    let n = catalog::variant_count(s);
    let cat_line = if n > 1 {
        format!("EMOTES - {}  (LT/RT Variant)", def.category)
    } else {
        format!("EMOTES - {}", def.category)
    };
    let action_txt = match def.kind {
        SlotKind::StopEmote => "Stop Emote",
        SlotKind::CycleMood => "Set Mood",
        _ => "Perform Emote",
    };
    let flip = u32::from(LABEL_PING_PONG.fetch_xor(true, Ordering::AcqRel));
    let cat_h = TXT_SLOT_BASE + (s as u32) * 4 + flip * 2;
    let item_h = cat_h + 1;
    set_local_text(cat_h, &cat_line);
    set_local_text(item_h, &v_lbl);
    set_local_text(TXT_PROMPT_ACTION, action_txt);
    LAST_CAT_HASH.store(cat_h, Ordering::Release);
    LAST_ITEM_HASH.store(item_h, Ordering::Release);
    LAST_LABEL_KEY.store(key, Ordering::Release);
    (cat_h, item_h)
}

fn hide_items_overlays(r: usize) {
    for &o in HIDE_ON_EMOTES_FIELDS {
        if read_safe::<u8>(r + o) != Some(0) {
            write(r + o, 0u8);
            refresh_field(r + o);
        }
    }
}

fn paint_emote_focus(r: usize, f: usize) {
    if f >= 8 {
        return;
    }
    let prev_key = LAST_LABEL_KEY.load(Ordering::Acquire);
    FOCUSED_SLOT.store(f as u8, Ordering::Release);
    let (cat_h, item_h) = ensure_center_labels(f);
    let new_key = LAST_LABEL_KEY.load(Ordering::Acquire);
    let n = catalog::variant_count(f);
    let cur = get_variant(f);

    IN_OURS.with(|fl| fl.set(true));
    write(r + R_CENTRAL_NAME, 0u64);
    refresh_field(r + R_CENTRAL_NAME);
    write(r + R_USE_LABEL, 0u64);
    refresh_field(r + R_USE_LABEL);
    hide_items_overlays(r);

    let tile = SLOT_TILE[f].load(Ordering::Relaxed);
    let tile_ok = tile_slot(tile) == Some(f as u32);
    if tile_ok {
        // Binary-verified (`0x000E_9BE0` / `0x04F9_A440`): DO NOT call `refresh_object(tile)` on
        // slot focus / `LT`/`RT` variant cycling! Doing so repeatedly re-pins the tiled texture
        // (`lock add word [id+8], 0x400`) and triggers the 30s tiled-texture streamer hang.
        // Only update & refresh the counter fields (`+0x70/+0x74/+0x78`).
        let is_active_emote = crate::is_slot_currently_playing(f);
        write(tile + 0x1C, u8::from(n > 1));
        write(tile + 0x1D, u8::from(is_active_emote));
        write(tile + 0x70, (cur + 1) as u32);
        write(tile + 0x74, n as u32);
        write(tile + 0x78, u8::from(n > 1));
        write(tile + 0x88, u8::from(is_active_emote));
        refresh_field(tile + 0x1C);
        refresh_field(tile + 0x70);
        refresh_field(tile + 0x74);
        refresh_field(tile + 0x78);
    }

    if prev_key != new_key {
        sdk::log(&format!(
            "lucia_emotes[wheel]: paint slot={f} var={}/{n} ('{}' / '{}') tile={tile:#x} ok={tile_ok}",
            cur + 1,
            WHEEL_SLOTS[f].category,
            catalog::variant_label(f, cur)
        ));
    }

    write(r + R_CATEGORY, cat_h);
    write(r + R_ITEM_NAME, item_h);
    write(r + R_ITEM_N, (cur + 1) as u32);
    write(r + R_ITEM_OF, n as u32);
    write(r + R_ITEM_COUNTER, u8::from(n > 1));
    write(r + R_USE_VISIBLE, 1u8);
    write(r + R_USE_ENABLED, 1u8);
    write(r + R_WEAR_VISIBLE, 0u8);
    write(r + R_WEAR_ENABLED, 0u8);
    for &o in OUR_ROOT_FIELDS {
        refresh_field(r + o);
    }
    IN_OURS.with(|fl| fl.set(false));
}

fn commit_slot(slot: usize) {
    if slot >= 8 {
        return;
    }
    let var_idx = get_variant(slot);
    if let Ok(mut p) = PENDING_PICK.lock() {
        *p = Some((slot, var_idx));
    }
}

/// Sync our `TAB_STATE` from the game script's unmodified `_tabIndex` (`R+0x104`: 0 = WEAPONS, != 0 = ITEMS).
fn update_game_tab(r: usize) -> bool {
    let game_items = read_safe::<u32>(r + R_TAB_INDEX).unwrap_or(0) != 0;
    if !game_items {
        if TAB_STATE.load(Ordering::Acquire) != TAB_WEAPONS {
            leave_emotes_tab(TAB_WEAPONS, false);
        }
        RB_SEEN_UP_ON_ITEMS.store(false, Ordering::Release);
    } else if TAB_STATE.load(Ordering::Acquire) == TAB_WEAPONS {
        TAB_STATE.store(TAB_ITEMS, Ordering::Release);
        ENTERED_ITEMS_AT_MS.store(crate::now_ms(), Ordering::Release);
        RB_SEEN_UP_ON_ITEMS.store(false, Ordering::Release);
    }
    game_items
}

// ============================================================================
// Wheel Script Refresh Probes (`RVA_UI_EVENT` & `RVA_UI_REPLY`)
// ============================================================================

fn on_wheel_refresh(is_object: bool, addr: usize) {
    if !config::enabled() || IN_OURS.with(|f| f.get()) || !holds_natives_lock() {
        return;
    }
    let ctx = script_ctx();
    if ctx != 0 {
        WHEEL_CTX.store(ctx, Ordering::Relaxed);
    }

    if is_object {
        if let Some(slot) = tile_slot(addr) {
            on_tile(addr, slot as usize);
        }
    } else {
        on_field(addr);
    }
}

fn on_tile(tile: usize, slot: usize) {
    let r = ROOT.load(Ordering::Relaxed);
    if r == 0 || !is_root(r) {
        PENDING_TILE[slot].store(tile, Ordering::Relaxed);
        PENDING_TILE_AT.store(crate::now_ms(), Ordering::Relaxed);
        return;
    }
    PENDING_TILE[slot].store(0, Ordering::Relaxed);
    // Harvest distinct real stock icon IDs from BOTH `WEAPONS` and `ITEMS` tabs into our 8-entry
    // template pool before entering `EMOTES`, so custom icons never share a single tiled-texture entry.
    if !is_emote_wheel_active()
        && read_safe::<u8>(tile + 0x1F) == Some(0)
        && let Some(icon) = read_safe::<u64>(tile + 0x10).filter(|&i| i != 0)
    {
        icons::set_template_icon_id(icon);
        if STOCK_FALLBACK_ICON.load(Ordering::Relaxed) == 0 {
            STOCK_FALLBACK_ICON.store(icon, Ordering::Relaxed);
        }
    }
    let game_items = update_game_tab(r);
    if !game_items {
        return;
    }
    SLOT_TILE[slot].store(tile, Ordering::Relaxed);

    if !is_emote_wheel_active() {
        return;
    }

    write_emote_tile(tile, slot);
}

fn fill_pending_tiles() {
    if PENDING_TILE.iter().all(|p| p.load(Ordering::Relaxed) == 0) {
        return;
    }
    let fresh = crate::now_ms().saturating_sub(PENDING_TILE_AT.load(Ordering::Relaxed)) <= 250;
    let tiles: Vec<(usize, usize)> = (0..8)
        .map(|k| (k, PENDING_TILE[k].swap(0, Ordering::Relaxed)))
        .filter(|&(_, t)| t != 0)
        .collect();
    if !fresh {
        return;
    }
    for (k, t) in tiles {
        if tile_slot(t) != Some(k as u32) {
            continue;
        }
        on_tile(t, k);
        if is_emote_wheel_active() {
            IN_OURS.with(|f| f.set(true));
            refresh_object(t);
            IN_OURS.with(|f| f.set(false));
        }
    }
}

fn on_field(addr: usize) {
    let [p1, p2] = PREV_FIELDS.with(|p| {
        let v = p.get();
        p.set([addr, v[0]]);
        v
    });
    if addr.wrapping_sub(p1) == 4 && p1.wrapping_sub(p2) == 4 {
        let r = addr.wrapping_sub(R_ITEM_COUNTER);
        if r != ROOT.load(Ordering::Relaxed) && is_root(r) {
            ROOT.store(r, Ordering::Relaxed);
        }
    }

    // Intercept game-script refreshes on tile `SP_ItemCounter` fields (`tile + 0x70/0x74/0x78`),
    // which `ev.txt:8035-8605` proves the script refreshes directly via `0x044D_1200` (`refresh_field`).
    if is_emote_wheel_active() {
        for slot in 0..8 {
            let tile = SLOT_TILE[slot].load(Ordering::Relaxed);
            if is_valid_ptr(tile)
                && (addr == tile + 0x70 || addr == tile + 0x74 || addr == tile + 0x78)
                && tile_slot(tile) == Some(slot as u32)
            {
                let n = catalog::variant_count(slot);
                let cur = get_variant(slot);
                match addr - tile {
                    0x70 => write(addr, (cur + 1) as u32),
                    0x74 => write(addr, n as u32),
                    0x78 => write(addr, u8::from(n > 1)),
                    _ => {}
                }
                return;
            }
        }
    }

    let r = ROOT.load(Ordering::Relaxed);
    if r == 0 || addr < r || addr >= r + ROOT_SIZE || !is_root(r) {
        return;
    }
    let off = addr - r;

    // Intercept the game script's tab-bar writes IN PLACE *before* the UI sees them (zero `tabbingAnim` flash!),
    // keeping `R_TAB_ITEMS == 1` so radial rotation stays active (identical to `undress.rs`).
    if is_emote_wheel_active()
        && matches!(off, R_TAB_WEAPONS | R_TAB_VEH_VIS | R_TAB_VEHICLE | R_TAB_ITEMS)
    {
        let want = if matches!(off, R_TAB_VEH_VIS | R_TAB_ITEMS) { 1u8 } else { 0u8 };
        write(addr, want);
        return;
    }

    let game_items = update_game_tab(r);
    fill_pending_tiles();

    if !game_items {
        return;
    }
    if !is_emote_wheel_active() {
        // Mirror `undress.rs` leaving CLOTHES back to ITEMS on wheel close so next open stays in sync.
        if off == R_FOCUS
            && read_safe::<u32>(addr) == Some(FOCUS_NONE)
            && TAB_STATE.load(Ordering::Acquire) == TAB_CLOTHES
        {
            TAB_STATE.store(TAB_ITEMS, Ordering::Release);
        }
        return;
    }

    if off == R_FOCUS {
        let f = read_safe::<u32>(addr).unwrap_or(u32::MAX);
        if f == FOCUS_NONE {
            let was = FOCUSED_SLOT.load(Ordering::Acquire) as usize;
            if was < 8 {
                sdk::log(&format!(
                    "lucia_emotes[wheel]: picked slot {was} ('{}') on wheel close",
                    WHEEL_SLOTS[was].category
                ));
                commit_slot(was);
            }
            leave_emotes_tab(TAB_ITEMS, true);
            sync_4tab_bar(r);
            return;
        }
        if (f as usize) < 8 && FOCUSED_SLOT.load(Ordering::Acquire) != f as u8 {
            paint_emote_focus(r, f as usize);
        }
        return;
    }

    let f = read_safe::<u32>(r + R_FOCUS).unwrap_or(FOCUS_NONE) as usize;
    if f == FOCUS_NONE as usize {
        return;
    }
    // Catch silent `R_FOCUS` updates even if the script refreshed another root field before `R_FOCUS`.
    if f < 8 && FOCUSED_SLOT.load(Ordering::Acquire) != f as u8 {
        paint_emote_focus(r, f);
    }
    if off == R_CENTRAL_NAME || off == R_USE_LABEL {
        write(r + off, 0u64);
        return;
    }
    if HIDE_ON_EMOTES_FIELDS.contains(&off) {
        write(r + off, 0u8);
        return;
    }

    if f < 8 && OUR_ROOT_FIELDS.contains(&off) {
        let n = catalog::variant_count(f);
        let cur = get_variant(f);
        match off {
            R_CATEGORY => {
                let (cat_h, _) = ensure_center_labels(f);
                write(r + off, cat_h);
            }
            R_ITEM_NAME => {
                let (_, item_h) = ensure_center_labels(f);
                write(r + off, item_h);
            }
            R_ITEM_N => write(r + off, (cur + 1) as u32),
            R_ITEM_OF => write(r + off, n as u32),
            R_ITEM_COUNTER => write(r + off, u8::from(n > 1)),
            R_USE_VISIBLE | R_USE_ENABLED => write(r + off, 1u8),
            R_WEAR_VISIBLE | R_WEAR_ENABLED => write(r + off, 0u8),
            _ => {}
        }
    }
}

/// Runs on the wheel script thread under `RVA_NATIVES_LOCK` (invoked from `lib.rs` `hook_unlock`).
pub fn redraw_if_needed_locked() {
    let full = NEED_FULL_REDRAW.load(Ordering::Acquire);
    let partial = NEED_PARTIAL_REDRAW.load(Ordering::Acquire);
    let tab_sync = NEED_TAB_FLAG_SYNC.load(Ordering::Acquire);
    if !full && !partial && !tab_sync {
        return;
    }
    let ctx = WHEEL_CTX.load(Ordering::Relaxed);
    if ctx == 0 || script_ctx() != ctx || !holds_natives_lock() {
        return;
    }
    NEED_FULL_REDRAW.store(false, Ordering::Release);
    NEED_PARTIAL_REDRAW.store(false, Ordering::Release);
    NEED_TAB_FLAG_SYNC.store(false, Ordering::Release);

    let r = ROOT.load(Ordering::Relaxed);
    if !is_root(r) {
        return;
    }
    sync_4tab_bar(r);

    if !is_emote_wheel_active() || read_safe::<u32>(r + R_TAB_INDEX).unwrap_or(0) == 0 {
        return;
    }
    if full {
        IN_OURS.with(|fl| fl.set(true));
        for slot in 0..8 {
            let tile = SLOT_TILE[slot].load(Ordering::Relaxed);
            if tile_slot(tile) == Some(slot as u32) {
                write_emote_tile(tile, slot);
                refresh_object(tile);
                refresh_field(tile + 0x70);
                refresh_field(tile + 0x74);
                refresh_field(tile + 0x78);
            }
        }
        IN_OURS.with(|fl| fl.set(false));
    }
    let f = read_safe::<u32>(r + R_FOCUS).unwrap_or(FOCUS_NONE) as usize;
    let focus_slot = if f < 8 {
        f
    } else {
        let cached = FOCUSED_SLOT.load(Ordering::Acquire) as usize;
        if cached < 8 { cached } else { 0 }
    };
    paint_emote_focus(r, focus_slot);
}

pub fn tick_safety_locked(now: u64) {
    // Poll keyboard Left/Right arrows for sub-variant cycling while on the EMOTES tab.
    if is_emote_wheel_active() && WHEEL_HELD.load(Ordering::Acquire) && is_game_foreground() {
        let left_down = unsafe { (GetAsyncKeyState(VK_LEFT as i32) as u16 & 0x8000) != 0 };
        let right_down = unsafe { (GetAsyncKeyState(VK_RIGHT as i32) as u16 & 0x8000) != 0 };
        let was_l = WAS_KB_LEFT.swap(left_down, Ordering::Relaxed);
        let was_r = WAS_KB_RIGHT.swap(right_down, Ordering::Relaxed);
        if left_down && !was_l {
            cycle_focused_variant(-1, now);
        } else if right_down && !was_r {
            cycle_focused_variant(1, now);
        }
    } else {
        WAS_KB_LEFT.store(false, Ordering::Relaxed);
        WAS_KB_RIGHT.store(false, Ordering::Relaxed);
    }

    // Safety fallback: if LB/Tab was released >380ms ago and `R_FOCUS = FOCUS_NONE` was missed, exit EMOTES tab.
    if is_emote_wheel_active() && !WHEEL_HELD.load(Ordering::Acquire) {
        let rel = WHEEL_RELEASED_AT_MS.load(Ordering::Acquire);
        if rel != 0 && now.saturating_sub(rel) > 380 {
            let was = FOCUSED_SLOT.load(Ordering::Acquire) as usize;
            if was < 8 {
                commit_slot(was);
            }
            leave_emotes_tab(TAB_ITEMS, true);
        }
    }
}

fn cycle_focused_variant(delta: isize, now: u64) {
    let last = LAST_CYCLE_MS.load(Ordering::Relaxed);
    if now.saturating_sub(last) < 90 {
        return;
    }
    LAST_CYCLE_MS.store(now, Ordering::Relaxed);
    let slot = FOCUSED_SLOT.load(Ordering::Acquire) as usize;
    if slot < 8 && catalog::variant_count(slot) > 1 {
        step_variant(slot, delta);
        NEED_PARTIAL_REDRAW.store(true, Ordering::Release);
    }
}

// ============================================================================
// Chained Hooks: `RVA_TEXT_LOOKUP`, `RVA_UITEXT_REFRESH`, `RVA_UI_PUSH_EVENT`, `RVA_PAD_SET_BUTTON`
// ============================================================================

pub unsafe fn call_orig_uitext_refresh(widget: usize) -> u8 {
    let orig_addr = ORIG_UITEXT_REFRESH.load(Ordering::Acquire);
    if orig_addr == 0 || !is_valid_ptr(widget) {
        return 0;
    }
    let orig: unsafe extern "win64" fn(usize) -> u8 = unsafe { std::mem::transmute(orig_addr) };
    unsafe { orig(widget) }
}

unsafe extern "win64" fn hook_text_lookup(mgr: usize, hash: u32, flag: u32) -> *const c_char {
    if hash == tab_pill::TXT_TAB_EMOTES {
        if TEXT_LOOKUP_LOG_COUNT.fetch_add(1, Ordering::Relaxed) < 12 {
            sdk::log("lucia_emotes[wheel]: TextLookup served TXT_TAB_EMOTES -> 'EMOTES'");
        }
        return c"EMOTES".as_ptr();
    }
    if hash >= TXT_BASE && hash < TXT_BASE + TXT_SLOT_COUNT as u32 {
        if let Some(p) = ptr_local_text(hash) {
            if TEXT_LOOKUP_LOG_COUNT.fetch_add(1, Ordering::Relaxed) < 12 {
                let s = unsafe { std::ffi::CStr::from_ptr(p).to_string_lossy() };
                sdk::log(&format!("lucia_emotes[wheel]: TextLookup served {hash:#010x} -> '{s}'"));
            }
            return p;
        }
    }
    if is_emote_wheel_active() && hash == TXT_PROMPT_FALLBACK {
        if let Some(p) = ptr_local_text(TXT_PROMPT_ACTION) {
            return p;
        }
    }
    let orig: unsafe extern "win64" fn(usize, u32, u32) -> *const c_char =
        unsafe { std::mem::transmute(ORIG_TEXT_LOOKUP.load(Ordering::Acquire)) };
    unsafe { orig(mgr, hash, flag) }
}

unsafe extern "win64" fn hook_uitext_refresh(widget: usize) -> u8 {
    // Protect our cloned `EMOTES` tab label so nothing can ever overwrite `+0x190`/`+0x198`.
    if tab_pill::is_cloned_label(widget) {
        unsafe {
            *((widget + 0x190) as *mut usize) = 0;
            *((widget + 0x198) as *mut u32) = tab_pill::TXT_TAB_EMOTES;
        }
    }
    let orig: unsafe extern "win64" fn(usize) -> u8 =
        unsafe { std::mem::transmute(ORIG_UITEXT_REFRESH.load(Ordering::Acquire)) };
    let ret = unsafe { orig(widget) };

    let b = base();
    if b == 0 || !is_valid_ptr(widget) || IN_PILL_INJECT.with(|c| c.get()) {
        return ret;
    }

    // Binary-verified (`0x00B8_4D20` `UIText::SetRawText` + `0x0076_C100` `Widget::Invalidate`):
    // 1. When `UIText::Refresh` returns `1` (uppercase style), `SetRawText` skips `Invalidate(0x600)`.
    // 2. When `[widget + 0x14C]` is `0xFFFFFF5E` (hidden initial mask), `andn ecx, 0xFFFFFF5E, 0x600 == 0`
    //    skips marking `UIView + 0x12F8[idx] |= 2` unless `0x600` is cleared before `Invalidate`.
    // `tab_pill::invalidate_widget` handles both so numeric `1 / N` counters always repaint!
    if is_emote_wheel_active()
        && !tab_pill::is_cloned_label(widget)
        && read_safe::<usize>(widget) == Some(b + VT_TEXT)
    {
        if let Some(raw_ptr) = read_safe::<usize>(widget + 0x190).filter(|&p| is_valid_ptr(p)) {
            if let Some(bytes) = read_safe::<[u8; 4]>(raw_ptr) {
                let len = bytes.iter().position(|&c| c == 0).unwrap_or(4);
                if (1..=3).contains(&len) && bytes[..len].iter().all(|c| c.is_ascii_digit()) {
                    let cur_14c = read_safe::<u32>(widget + 0x14C).unwrap_or(0);
                    if ret != 0 || (cur_14c & 0x600) == 0x600 {
                        unsafe { tab_pill::invalidate_widget(b, widget, 0x600) };
                    }
                    let s = std::str::from_utf8(&bytes[..len]).unwrap_or("?");
                    let mut val_packed = len as u64;
                    for &b_ch in &bytes[..len] {
                        val_packed = (val_packed << 8) | (b_ch as u64);
                    }
                    let key = ((widget as u64) << 24) ^ val_packed;
                    if s != "72"
                        && s != "20"
                        && LAST_RAW_NUM_KEY.swap(key, Ordering::Relaxed) != key
                        && RAW_NUM_LOG_COUNT.fetch_add(1, Ordering::Relaxed) < 24
                    {
                        sdk::log(&format!(
                            "lucia_emotes[wheel]: RawText counter @ {widget:#x} = '{s}' (ret={ret}, ev={}, d0={:#x}, 14c={:#x}->{:#x})",
                            read_safe::<u8>(widget + 0x155).unwrap_or(0),
                            read_safe::<usize>(widget + 0xD0).unwrap_or(0),
                            cur_14c,
                            read_safe::<u32>(widget + 0x14C).unwrap_or(0),
                        ));
                    }
                }
            }
        }
    }

    // When `PRE_Tab_Vehicle`'s `TXT_Label` refreshes on the UI thread, inject our real 4th tab pill
    // (`EMOTES`) into `SP_Tabs` right between `ITEMS` and `CLOTHES` (once per `SP_Tabs` instance)!
    if read_safe::<usize>(widget) == Some(b + VT_TEXT) {
        if let Some(h) = read_safe::<u32>(widget + 0x198) {
            if matches!(h, WW_TAB_ITEMS_LO | WW_TAB_ITEMS_UP) {
                IN_PILL_INJECT.with(|c| c.set(true));
                unsafe { tab_pill::try_inject_from_items_text(b, widget) };
                IN_PILL_INJECT.with(|c| c.set(false));
            }
        }
    }
    unsafe { tab_pill::flush_visual_sync_on_ui_thread() };

    ret
}

unsafe extern "win64" fn hook_ui_push_event(mgr: usize, channel: u32, ev_ptr: *const [u32; 6]) {
    let now = crate::now_ms();
    let on_emotes = is_emote_wheel_active();
    if channel == CHAN_HUD_QUICK_SELECT
        && (on_emotes || now < SWALLOW_UNTIL_MS.load(Ordering::Acquire))
    {
        if let Some(ev) = read_safe::<[u32; 6]>(ev_ptr as usize) {
            if on_emotes && PUSH_EV_LOG_COUNT.fetch_add(1, Ordering::Relaxed) < 16 {
                sdk::log(&format!(
                    "lucia_emotes[wheel]: PushEvent HUD_QUICK_SELECT ev=[{:#x}, {:#x}, {:#x}, {:#x}, {:#x}, {:#x}]",
                    ev[0], ev[1], ev[2], ev[3], ev[4], ev[5]
                ));
            }
            if matches!(ev[0], EV_ITEM_FOCUSED | EV_ITEM_UNFOCUSED) {
                let orig: unsafe extern "win64" fn(usize, u32, *const [u32; 6]) =
                    unsafe { std::mem::transmute(ORIG_UI_PUSH_EVENT.load(Ordering::Acquire)) };
                unsafe { orig(mgr, channel, ev_ptr) };
                return;
            }
            if on_emotes {
                let is_left = ev[1..6].iter().any(|&h| h == HASH_ONE_LEFT_CI || h == HASH_ONE_LEFT_CS);
                let is_right = ev[1..6].iter().any(|&h| h == HASH_ONE_RIGHT_CI || h == HASH_ONE_RIGHT_CS);
                if is_left {
                    cycle_focused_variant(-1, now);
                } else if is_right {
                    cycle_focused_variant(1, now);
                }
            }
        }
        return;
    }

    let orig: unsafe extern "win64" fn(usize, u32, *const [u32; 6]) =
        unsafe { std::mem::transmute(ORIG_UI_PUSH_EVENT.load(Ordering::Acquire)) };
    unsafe { orig(mgr, channel, ev_ptr) };
}

fn is_game_foreground() -> bool {
    let hwnd = unsafe { GetForegroundWindow() };
    if hwnd.is_null() {
        return false;
    }
    let mut pid = 0u32;
    unsafe { GetWindowThreadProcessId(hwnd, &mut pid) };
    pid == unsafe { GetCurrentProcessId() }
}

unsafe extern "win64" fn hook_pad_set_button(pad: usize, btn: u32, mut pressed: u32) {
    let orig: unsafe extern "win64" fn(usize, u32, u32) =
        unsafe { std::mem::transmute(ORIG_PAD_SET_BUTTON.load(Ordering::Acquire)) };

    if config::enabled() {
        let down = pressed != 0;
        if btn == PAD_BTN_LB {
            if down {
                WHEEL_PAD.store(pad, Ordering::Relaxed);
                WHEEL_HELD.store(true, Ordering::Release);
                WHEEL_RELEASED_AT_MS.store(0, Ordering::Release);
            } else if WHEEL_PAD.load(Ordering::Relaxed) == pad {
                if WHEEL_HELD.swap(false, Ordering::AcqRel) {
                    WHEEL_RELEASED_AT_MS.store(crate::now_ms(), Ordering::Release);
                }
            }
        } else if WHEEL_PAD.load(Ordering::Relaxed) == pad {
            if btn == PAD_BTN_RB {
                let was = WAS_RB.swap(down, Ordering::Relaxed);
                let cur = TAB_STATE.load(Ordering::Acquire);
                if cur == TAB_ITEMS && !down {
                    RB_SEEN_UP_ON_ITEMS.store(true, Ordering::Release);
                }
                if WHEEL_HELD.load(Ordering::Acquire) && down && !was {
                    if cur == TAB_ITEMS && CAN_OPEN_CACHED.load(Ordering::Acquire) {
                        let elapsed = crate::now_ms()
                            .saturating_sub(ENTERED_ITEMS_AT_MS.load(Ordering::Acquire));
                        if !RB_SEEN_UP_ON_ITEMS.load(Ordering::Acquire) || elapsed < 90 {
                            SWALLOW_RB.store(true, Ordering::Release);
                        } else {
                            LAST_LABEL_KEY.store(u32::MAX, Ordering::Release);
                            TAB_STATE.store(TAB_EMOTES, Ordering::Release);
                            SWALLOW_RB.store(true, Ordering::Release);
                            NEED_FULL_REDRAW.store(true, Ordering::Release);
                            NEED_TAB_FLAG_SYNC.store(true, Ordering::Release);
                            tab_pill::request_visual_sync();
                            sdk::log("lucia_emotes[wheel]: entered EMOTES tab via RB");
                        }
                    } else if cur == TAB_EMOTES {
                        leave_emotes_tab(TAB_CLOTHES, false);
                        sdk::log("lucia_emotes[wheel]: EMOTES -> CLOTHES via RB");
                    }
                }
                if SWALLOW_RB.load(Ordering::Acquire) {
                    if !down {
                        SWALLOW_RB.store(false, Ordering::Release);
                    }
                    pressed = 0;
                }
            } else if WHEEL_HELD.load(Ordering::Acquire) && is_emote_wheel_active() {
                if btn == PAD_BTN_DPAD_DOWN {
                    let was = WAS_DPAD_DOWN.swap(down, Ordering::Relaxed);
                    if down && !was {
                        let f = FOCUSED_SLOT.load(Ordering::Acquire) as usize;
                        if f < 8 {
                            commit_slot(f);
                            NEED_PARTIAL_REDRAW.store(true, Ordering::Release);
                        }
                    }
                    pressed = 0;
                } else if btn == PAD_BTN_LT {
                    let was = WAS_LT.swap(down, Ordering::Relaxed);
                    if down && !was {
                        cycle_focused_variant(-1, crate::now_ms());
                    }
                    pressed = 0;
                } else if btn == PAD_BTN_RT {
                    let was = WAS_RT.swap(down, Ordering::Relaxed);
                    if down && !was {
                        cycle_focused_variant(1, crate::now_ms());
                    }
                    pressed = 0;
                }
            }
        }
    }

    unsafe { orig(pad, btn, pressed) };
}

// ============================================================================
// Raw Game Trampoline Resolution & Hook Installation
// ============================================================================

/// Follows `undress_stubs`'s trailing `FF 25 <rel32>` indirect jump (if `orig` is an `undress`
/// probe stub) to obtain the underlying game trampoline so `EMOTES` can turn `ITEMS` off cleanly
/// without `undress.rs` fighting `R+0x10A` or snapshotting our Emote tiles.
fn resolve_raw_trampoline(orig: usize, name: &str) -> usize {
    if !is_valid_ptr(orig) {
        return orig;
    }
    // Follow up to 2 jump-pad hops (`E9 rel32` or `FF 25 00 00 00 00 <u64>`) to reach `undress_stubs`.
    let mut cur = orig;
    for _ in 0..2 {
        let Some(b) = read_safe::<[u8; 14]>(cur) else { break };
        if b[0] == 0xE9 {
            let rel = i32::from_le_bytes([b[1], b[2], b[3], b[4]]) as isize;
            let next = (cur + 5).wrapping_add(rel as usize);
            if is_valid_ptr(next) && next != cur {
                cur = next;
                continue;
            }
        } else if b[0..6] == [0xFF, 0x25, 0, 0, 0, 0] {
            let next = usize::from_le_bytes([b[6], b[7], b[8], b[9], b[10], b[11], b[12], b[13]]);
            if is_valid_ptr(next) && next != cur {
                cur = next;
                continue;
            }
        }
        break;
    }
    // `undress_stubs` starts with `51 52 41 50 41 51` (`push rcx; push rdx; push r8; push r9`).
    let head = read_safe::<[u8; 10]>(cur).unwrap_or([0; 10]);
    if head[0..6] == [0x51, 0x52, 0x41, 0x50, 0x41, 0x51] {
        for off in 0x30..0x7A {
            if let Some(b) = read_safe::<[u8; 6]>(cur + off) {
                if b[0] == 0xFF && b[1] == 0x25 {
                    let rel = i32::from_le_bytes([b[2], b[3], b[4], b[5]]) as isize;
                    let slot = (cur + off + 6).wrapping_add(rel as usize);
                    if let Some(raw) = read_safe::<usize>(slot).filter(|&p| is_valid_ptr(p) && p != cur && p != orig) {
                        sdk::log(&format!(
                            "lucia_emotes[wheel]: resolved raw {name} trampoline {raw:#x} (behind undress stub {cur:#x})"
                        ));
                        return raw;
                    }
                }
            }
        }
    }
    orig
}

pub fn install(b: usize) -> usize {
    set_local_text(TXT_PROMPT_ACTION, "Perform Emote");

    let mut placed = 0usize;
    let hooks: &[(&str, usize, &[u8], usize, &AtomicUsize)] = &[
        ("TextLookup", RVA_TEXT_LOOKUP, ENTRY_TEXT_LOOKUP, hook_text_lookup as *const () as usize, &ORIG_TEXT_LOOKUP),
        ("UITextRefresh", RVA_UITEXT_REFRESH, ENTRY_UITEXT_REFRESH, hook_uitext_refresh as *const () as usize, &ORIG_UITEXT_REFRESH),
        ("UiEvent", RVA_UI_EVENT, ENTRY_UI_EVENT, le_ui_event_stub as *const () as usize, &LE_ORIG_UI_EVENT),
        ("UiReply", RVA_UI_REPLY, ENTRY_UI_REPLY, le_ui_reply_stub as *const () as usize, &LE_ORIG_UI_REPLY),
        ("UiPushEvent", RVA_UI_PUSH_EVENT, ENTRY_UI_PUSH_EVENT, hook_ui_push_event as *const () as usize, &ORIG_UI_PUSH_EVENT),
        ("PadSetButton", RVA_PAD_SET_BUTTON, ENTRY_PAD_SET_BUTTON, hook_pad_set_button as *const () as usize, &ORIG_PAD_SET_BUTTON),
    ];
    for &(name, rva, entry, hook, orig) in hooks {
        match unsafe { detour::detour_or_chain(b + rva, entry, &[], hook, orig) } {
            Ok(mode) => {
                placed += 1;
                sdk::log(&format!("lucia_emotes[wheel]: hooked {name} +{rva:#010x} ({mode})"));
            }
            Err(e) => sdk::log(&format!("lucia_emotes[wheel]: FAILED {name}: {e}")),
        }
    }
    placed += tab_pill::install_hooks(b);

    let raw_ev = resolve_raw_trampoline(LE_ORIG_UI_EVENT.load(Ordering::Acquire), "UiEvent");
    let raw_rep = resolve_raw_trampoline(LE_ORIG_UI_REPLY.load(Ordering::Acquire), "UiReply");
    LE_RAW_UI_EVENT.store(raw_ev, Ordering::Release);
    LE_RAW_UI_REPLY.store(raw_rep, Ordering::Release);

    placed
}
