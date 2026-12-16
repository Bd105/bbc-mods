//! native in-game Radio Wheel (`SUB_Audio` inside `WeaponWheelRoot` / `WeaponWheelController`) integration
//! plus standalone minimal `ui_event` / `ui_reply` / `natives_lock` hooks for `custom_radio.dll`.

use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU32, AtomicU64, AtomicUsize, Ordering};

use crate::audio::NowPlaying;
use crate::sdk::{self, ms, read};

pub const WHEEL_ROOT_HASH: u32 = 0xAAE9_639C;
pub const WHEEL_CTRL_HASH: u32 = 0xD00D_4C5F;

const RVA_UI_REFRESH_FIELD: usize = 0x044D_1200;
const ENTRY_UI_REFRESH_FIELD: &[u8] = &[0x56, 0x57, 0x48, 0x83, 0xEC, 0x28, 0x48, 0x89];

// Standalone minimal hooks (verified in `game_scarlett_master.exe` 1.0.2.1):
const RVA_UI_EVENT: usize = 0x056B_6B10;
const ENTRY_UI_EVENT: &[u8] = &[0x41, 0x56, 0x56, 0x57, 0x53];
const RVA_UI_REPLY: usize = 0x0230_C540;
const ENTRY_UI_REPLY: &[u8] = &[0x56, 0x57, 0x53, 0x48, 0x83, 0xEC, 0x40];
const RVA_NATIVES_LOCK_FN: usize = 0x0000_4B40;
const ENTRY_NATIVES_LOCK_FN: &[u8] = &[0x41, 0x57, 0x41, 0x56, 0x56];
const RVA_NATIVES_LOCK_OBJ: usize = 0x0AAD_44E0;

// WeaponWheelRoot offsets (verified in rootmap.txt & qs_strings.txt).
const R_SONG_TITLE: usize = 0x0B8;
const R_ARTIST_NAME: usize = 0x0BC;
const R_AUDIO_ENABLED: usize = 0x0C0;
/// Keeps the station name row while the playback bar is shown (1 on the game's on-demand stations).
const R_NAME_WITH_BAR: usize = 0x0E1;
const R_PLAYBACK_BAR_VIS: usize = 0x0E2;
const R_SKIP_AVAIL: usize = 0x0E3;
const R_TIME_PLAYED: usize = 0x0E4; // u32 FullMilliseconds (rage::fwuiTimeStringValueConversion)
const R_TIME_REMAINING: usize = 0x0E8; // u32 FullMilliseconds (rage::fwuiTimeStringValueConversion)
const R_PLAYBACK_NORM: usize = 0x0EC; // f32 0.0..=1.0
const R_FOCUSED_TRAY: usize = 0x100;
/// World radio set menu (house / gym radios, on foot): u32 index of the focused station in the set's carousel
/// (stock stations first, custom ones after), and `+0x114` the station count. `R_FOCUSED_TRAY` stays 0 there.
const R_SET_FOCUSED: usize = 0x110;
const R_SET_COUNT: usize = 0x114;
const R_ITEM_COUNTER: usize = 0x118;
const R_QUICK_LEFT: usize = 0x190;
const R_QUICK_RIGHT: usize = 0x1A0;
const ROOT_SIZE: usize = 0x1B0;

pub const TXT_RADIO_SONG_A: u32 = 0xBEBE_2001;
pub const TXT_RADIO_SONG_B: u32 = 0xBEBE_2011;
pub const TXT_RADIO_ARTIST_A: u32 = 0xBEBE_2002;
pub const TXT_RADIO_ARTIST_B: u32 = 0xBEBE_2012;

static BASE: AtomicUsize = AtomicUsize::new(0);
static HAVE_REFRESH_FIELD: AtomicBool = AtomicBool::new(false);

#[unsafe(no_mangle)]
static CR_ORIG_UI_EVENT: AtomicUsize = AtomicUsize::new(0);
#[unsafe(no_mangle)]
static CR_ORIG_UI_REPLY: AtomicUsize = AtomicUsize::new(0);
#[unsafe(no_mangle)]
static CR_ORIG_LOCK: AtomicUsize = AtomicUsize::new(0);
#[unsafe(no_mangle)]
static CR_NATIVES_LOCK_OBJ: AtomicUsize = AtomicUsize::new(usize::MAX);

static AUDIO_MENU_OPEN: AtomicBool = AtomicBool::new(false);
static AUDIO_MENU_SEEN_MS: AtomicU64 = AtomicU64::new(0);
static LAST_ROOT: AtomicUsize = AtomicUsize::new(0);
static LAST_ROOT_MS: AtomicU64 = AtomicU64::new(0);
static WHEEL_CTX: AtomicUsize = AtomicUsize::new(0);
static WHEEL_TID: AtomicU32 = AtomicU32::new(0);
static NEED_REDRAW: AtomicBool = AtomicBool::new(false);
static LAST_TRAY_IDX: AtomicI32 = AtomicI32::new(-1);
static SEEN_STOCK_COUNT: AtomicI32 = AtomicI32::new(0);
/// Our now-playing fields are in the wheel root (to hide again when focus leaves our tile).
static OVERRIDDEN: AtomicBool = AtomicBool::new(false);
static SONG_HASH: AtomicU32 = AtomicU32::new(TXT_RADIO_SONG_A);
/// Title / artist text ids the wheel was last given (`apply_field`): a new text always goes to the other id, so
/// the wheel never keeps an old text cached under the id it shows (two changes while it was closed flipped
/// back to that id: "R3 Vol 70%" stayed after two volume steps).
static SHOWN_SONG_HASH: AtomicU32 = AtomicU32::new(0);
/// The game's language our title / artist lines were last checked against.
static LINES_LANG: AtomicU32 = AtomicU32::new(0);
static SHOWN_ARTIST_HASH: AtomicU32 = AtomicU32::new(0);
static ARTIST_HASH: AtomicU32 = AtomicU32::new(TXT_RADIO_ARTIST_A);
static LOGGED_ROOT: AtomicBool = AtomicBool::new(false);
static LOGGED_APPLIED: AtomicBool = AtomicBool::new(false);
static LAST_LABELS: std::sync::Mutex<(String, String)> = std::sync::Mutex::new((String::new(), String::new()));

thread_local! {
    static IN_OUR_REFRESH: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static PREV_ROOT_FIELDS: std::cell::Cell<[usize; 2]> = const { std::cell::Cell::new([0; 2]) };
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetCurrentThreadId() -> u32;
}

unsafe extern "C" {
    fn cr_ui_event_stub();
    fn cr_ui_reply_stub();
    fn cr_lock_stub();
}

std::arch::global_asm!(
    ".p2align 4",
    ".globl cr_ui_event_stub",
    "cr_ui_event_stub:",
    "push rcx", "push rdx", "push r8", "push r9", "push rax", "push r10", "push r11",
    "sub rsp, 0x60",
    "movups [rsp + 0x20], xmm0", "movups [rsp + 0x30], xmm1",
    "movups [rsp + 0x40], xmm2", "movups [rsp + 0x50], xmm3",
    "xor ecx, ecx",
    // rdx = original rdx, r8 = original r8 (still intact!)
    "call {ui_cb}",
    "movups xmm0, [rsp + 0x20]", "movups xmm1, [rsp + 0x30]",
    "movups xmm2, [rsp + 0x40]", "movups xmm3, [rsp + 0x50]",
    "add rsp, 0x60",
    "pop r11", "pop r10", "pop rax", "pop r9", "pop r8", "pop rdx", "pop rcx",
    "jmp qword ptr [rip + CR_ORIG_UI_EVENT]",

    ".p2align 4",
    ".globl cr_ui_reply_stub",
    "cr_ui_reply_stub:",
    "push rcx", "push rdx", "push r8", "push r9", "push rax", "push r10", "push r11",
    "sub rsp, 0x60",
    "movups [rsp + 0x20], xmm0", "movups [rsp + 0x30], xmm1",
    "movups [rsp + 0x40], xmm2", "movups [rsp + 0x50], xmm3",
    "mov ecx, 1",
    "call {ui_cb}",
    "movups xmm0, [rsp + 0x20]", "movups xmm1, [rsp + 0x30]",
    "movups xmm2, [rsp + 0x40]", "movups xmm3, [rsp + 0x50]",
    "add rsp, 0x60",
    "pop r11", "pop r10", "pop rax", "pop r9", "pop r8", "pop rdx", "pop rcx",
    "jmp qword ptr [rip + CR_ORIG_UI_REPLY]",

    ".p2align 4",
    ".globl cr_lock_stub",
    "cr_lock_stub:",
    "cmp rcx, qword ptr [rip + CR_NATIVES_LOCK_OBJ]",
    "jne 2f",
    "push rcx", "push rdx", "push r8", "push r9", "push rax", "push r10", "push r11",
    "sub rsp, 0x60",
    "movups [rsp + 0x20], xmm0", "movups [rsp + 0x30], xmm1",
    "movups [rsp + 0x40], xmm2", "movups [rsp + 0x50], xmm3",
    "call {tick_cb}",
    "movups xmm0, [rsp + 0x20]", "movups xmm1, [rsp + 0x30]",
    "movups xmm2, [rsp + 0x40]", "movups xmm3, [rsp + 0x50]",
    "add rsp, 0x60",
    "pop r11", "pop r10", "pop rax", "pop r9", "pop r8", "pop rdx", "pop rcx",
    "2:",
    "jmp qword ptr [rip + CR_ORIG_LOCK]",

    ui_cb = sym cr_ui_callback,
    tick_cb = sym cr_tick_callback,
);

extern "C" fn cr_ui_callback(is_object: u32, rdx: usize, r8: usize) {
    let Some(root_hash) = read::<u32>(rdx) else {
        return;
    };
    let is_obj = is_object != 0;
    if root_hash == WHEEL_ROOT_HASH {
        on_wheel_refresh(is_obj, r8);
    } else if root_hash == WHEEL_CTRL_HASH {
        on_controller_refresh(is_obj, r8);
    }
}

extern "C" fn cr_tick_callback() {
    crate::radio::tick();
}

pub fn install(base: usize) {
    BASE.store(base, Ordering::Release);
    CR_NATIVES_LOCK_OBJ.store(base + RVA_NATIVES_LOCK_OBJ, Ordering::Release);

    let check = |rva: usize, expected: &[u8]| -> bool {
        unsafe { std::slice::from_raw_parts((base + rva) as *const u8, expected.len()) == expected }
    };
    HAVE_REFRESH_FIELD.store(check(RVA_UI_REFRESH_FIELD, ENTRY_UI_REFRESH_FIELD), Ordering::Release);

    // Let `sdk::detour` verify original entry bytes (supports chaining when another mod like
    // Undress/Wardrobe in `bbc_mods.dll` already detoured these same UI/lock functions).
    let ok_ev = unsafe {
        sdk::detour(base + RVA_UI_EVENT, ENTRY_UI_EVENT, &[], cr_ui_event_stub as *const () as usize, &CR_ORIG_UI_EVENT)
    }
    .is_ok();
    let ok_rp = unsafe {
        sdk::detour(base + RVA_UI_REPLY, ENTRY_UI_REPLY, &[], cr_ui_reply_stub as *const () as usize, &CR_ORIG_UI_REPLY)
    }
    .is_ok();
    let ok_lk = unsafe {
        sdk::detour(base + RVA_NATIVES_LOCK_FN, ENTRY_NATIVES_LOCK_FN, &[], cr_lock_stub as *const () as usize, &CR_ORIG_LOCK)
    }
    .is_ok();

    tracing::info!(
        "custom-radio wheel: hooks placed (ui_event={ok_ev}, ui_reply={ok_rp}, natives_lock={ok_lk}, refresh={})",
        HAVE_REFRESH_FIELD.load(Ordering::Relaxed)
    );
}

pub fn is_audio_menu_open() -> bool {
    if !AUDIO_MENU_OPEN.load(Ordering::Acquire) {
        return false;
    }
    let age = (ms() as u64).saturating_sub(AUDIO_MENU_SEEN_MS.load(Ordering::Relaxed));
    age < 15_000
}

pub fn request_redraw() {
    NEED_REDRAW.store(true, Ordering::Release);
}

pub fn update_dynamic_labels(np: &NowPlaying) {
    let song_line = if np.title.is_empty() {
        np.station.clone()
    } else if !np.playing {
        format!("{} [{}]", np.title, crate::lang::t(crate::lang::Text::Paused))
    } else {
        np.title.clone()
    };
    let raw_artist = if np.artist.is_empty() {
        np.station.as_str()
    } else {
        np.artist.as_str()
    };
    // Keep artist concise so the native inline Radio Wheel controls fit cleanly on one line.
    let short_artist: String = if raw_artist.chars().count() > 24 {
        let cut: String = raw_artist.chars().take(23).collect();
        format!("{cut}...")
    } else {
        raw_artist.to_string()
    };

    let vol = crate::radio::current_volume_pct();
    let using_kb = crate::radio::last_input_was_keyboard();
    use crate::lang::{Text, t};
    let play_lbl = if np.playing { t(Text::Pause) } else { t(Text::Play) };
    // On a world radio set (without Headphones mode) the volume is the set's own Y button: no mod volume hint there.
    let show_mod_vol = crate::game_bridge::snapshot().in_vehicle || crate::radio::play_on_foot_enabled();
    let mut hints: Vec<String> = Vec::with_capacity(3);
    if np.skippable {
        hints.push(if using_kb { t(Text::SkipKeyboard) } else { t(Text::SkipPad) }.to_string());
    }
    if show_mod_vol {
        hints.push(if using_kb { format!("Home/End Vol {vol}%") } else { format!("R3 Vol {vol}%") });
    }
    hints.push(if using_kb { format!("F6 {play_lbl}") } else { format!("X {play_lbl}") });
    let controls_hint = hints.join("  •  ");
    let artist_line = format!("{short_artist}  •  {controls_hint}");

    // Flip generation hashes whenever the displayed song or artist text changes so Scaleform
    // always sees a distinct `u32` hash and re-fetches the updated string via `hook_text_lookup`.
    let mut changed = false;
    {
        let mut last = LAST_LABELS.lock().unwrap_or_else(|e| e.into_inner());
        if last.0 != song_line {
            let shown = SHOWN_SONG_HASH.load(Ordering::Acquire);
            let base_h = if shown != 0 { shown } else { SONG_HASH.load(Ordering::Relaxed) };
            let next_h = if base_h == TXT_RADIO_SONG_A {
                TXT_RADIO_SONG_B
            } else {
                TXT_RADIO_SONG_A
            };
            sdk::set_dynamic_label(next_h, Some(&song_line));
            SONG_HASH.store(next_h, Ordering::Release);
            last.0 = song_line;
            changed = true;
        }
        if last.1 != artist_line {
            let shown = SHOWN_ARTIST_HASH.load(Ordering::Acquire);
            let base_h = if shown != 0 { shown } else { ARTIST_HASH.load(Ordering::Relaxed) };
            let next_h = if base_h == TXT_RADIO_ARTIST_A {
                TXT_RADIO_ARTIST_B
            } else {
                TXT_RADIO_ARTIST_A
            };
            sdk::set_dynamic_label(next_h, Some(&artist_line));
            ARTIST_HASH.store(next_h, Ordering::Release);
            last.1 = artist_line;
            changed = true;
        }
    }
    if changed || AUDIO_MENU_OPEN.load(Ordering::Relaxed) {
        NEED_REDRAW.store(true, Ordering::Release);
    }
}

pub fn clear_dynamic_labels() {
    sdk::set_dynamic_label(TXT_RADIO_SONG_A, None);
    sdk::set_dynamic_label(TXT_RADIO_SONG_B, None);
    sdk::set_dynamic_label(TXT_RADIO_ARTIST_A, None);
    sdk::set_dynamic_label(TXT_RADIO_ARTIST_B, None);
    let mut last = LAST_LABELS.lock().unwrap_or_else(|e| e.into_inner());
    last.0.clear();
    last.1.clear();
}

fn script_ctx() -> usize {
    let Some(idx) = sdk::title_tls_index() else {
        return 0;
    };
    let tls_val: usize;
    unsafe {
        let arr: usize;
        std::arch::asm!("mov {}, gs:[0x58]", out(reg) arr, options(nostack, readonly));
        tls_val = read::<usize>(arr + (idx as usize) * 8).unwrap_or(0);
    }
    if tls_val == 0 { 0 } else { read::<usize>(tls_val + 0x1470).unwrap_or(0) }
}

#[inline]
fn looks_like_ptr64(v: u64) -> bool {
    (0x0000_0001_0000_0000..=0x0000_7FFF_FFFF_FFFF).contains(&v)
}

fn is_valid_root(r: usize) -> bool {
    // Real `WeaponWheelRoot` is always 16-byte aligned in the title's 64-bit UI heap (`0x2_xxxx_xxx0`).
    if (r & 0xF) != 0 || r < 0x1_0000_0000 || r > 0x7FFF_FFFF_F000 {
        return false;
    }
    let Some(ql) = read::<usize>(r + R_QUICK_LEFT) else { return false };
    let Some(qr) = read::<usize>(r + R_QUICK_RIGHT) else { return false };
    if ql < 0x1_0000_0000 || qr < 0x1_0000_0000 || ql == qr || (ql & 7) != 0 || (qr & 7) != 0 {
        return false;
    }
    let Some(tl) = read::<u64>(ql) else { return false };
    let Some(tr) = read::<u64>(qr) else { return false };
    if tl == 0 || tl != tr {
        return false;
    }
    // Critical safety invariant: NONE of the header fields we write (`0x0B8..0x0C8`) may hold
    // a 64-bit heap/code pointer! Note: DO NOT run `looks_like_ptr64` on `0x0E0..0x0F0`, because
    // `R_TIME_PLAYED` (u32 ms at +0x0E4) shifted into the high dword of +0x0E0 naturally produces
    // values like `0x0000_2710_0101_0000` which look like 48-bit addresses when playback > 0ms!
    // Instead we strictly validate the exact bool/u32/f32 fields at +0x0C0 and +0x0E2..+0x0EC.
    if read::<u64>(r + R_SONG_TITLE).is_none_or(looks_like_ptr64)
        || read::<u64>(r + R_AUDIO_ENABLED).is_none_or(looks_like_ptr64)
    {
        return false;
    }
    // Sanity-check known boolean, millisecond timer, and normalized progress fields at their exact offsets.
    let b_en = read::<u8>(r + R_AUDIO_ENABLED).unwrap_or(2);
    let b_bar = read::<u8>(r + R_PLAYBACK_BAR_VIS).unwrap_or(2);
    let b_skip = read::<u8>(r + R_SKIP_AVAIL).unwrap_or(2);
    let t_play = read::<u32>(r + R_TIME_PLAYED).unwrap_or(u32::MAX);
    let t_rem = read::<u32>(r + R_TIME_REMAINING).unwrap_or(u32::MAX);
    let norm = read::<f32>(r + R_PLAYBACK_NORM).unwrap_or(-1.0);
    // Reject absurd values (> 24h in ms = 86_400_000) so misaligned pointer halves can never pass.
    const MAX_MS_24H: u32 = 86_400_000;
    b_en <= 1
        && b_bar <= 1
        && b_skip <= 1
        && t_play <= MAX_MS_24H
        && t_rem <= MAX_MS_24H
        && norm.is_finite()
        && (-0.01..=1.01).contains(&norm)
}

fn record_root(cand: usize, via: &str) {
    LAST_ROOT.store(cand, Ordering::Release);
    LAST_ROOT_MS.store(ms() as u64, Ordering::Relaxed);
    WHEEL_CTX.store(script_ctx(), Ordering::Release);
    WHEEL_TID.store(unsafe { GetCurrentThreadId() }, Ordering::Release);
    if !LOGGED_ROOT.swap(true, Ordering::AcqRel) {
        tracing::info!("custom-radio wheel: discovered WeaponWheelRoot at {cand:#x} (via {via})");
    }
}

fn write<T: Copy>(at: usize, v: T) {
    unsafe { (at as *mut T).write_unaligned(v) }
}

fn refresh_field(addr: usize) {
    if !HAVE_REFRESH_FIELD.load(Ordering::Relaxed) {
        return;
    }
    let b = BASE.load(Ordering::Relaxed);
    if b == 0 {
        return;
    }
    unsafe {
        let f: extern "win64" fn(u32, usize) = std::mem::transmute(b + RVA_UI_REFRESH_FIELD);
        f(WHEEL_ROOT_HASH, addr);
    }
}

pub fn on_controller_refresh(is_object: bool, addr: usize) {
    if is_object || !crate::radio::is_enabled() {
        return;
    }
    if let Some(screen_id) = read::<i32>(addr) {
        if screen_id == 2 {
            if read::<u8>(addr.wrapping_sub(4)).is_some_and(|b| b <= 1)
                && read::<u8>(addr.wrapping_sub(3)).is_some_and(|b| b <= 1)
            {
                AUDIO_MENU_OPEN.store(true, Ordering::Release);
                AUDIO_MENU_SEEN_MS.store(ms() as u64, Ordering::Relaxed);
                NEED_REDRAW.store(true, Ordering::Release);
            }
        } else if (screen_id == 0 || screen_id == 1)
            && read::<u8>(addr.wrapping_sub(4)).is_some_and(|b| b <= 1)
            && read::<u8>(addr.wrapping_sub(3)).is_some_and(|b| b <= 1)
        {
            AUDIO_MENU_OPEN.store(false, Ordering::Release);
        }
    }
    if read::<u8>(addr) == Some(1)
        && read::<i32>(addr + 3) == Some(2)
        && read::<u8>(addr.wrapping_sub(1)).is_some_and(|b| b <= 1)
    {
        AUDIO_MENU_OPEN.store(false, Ordering::Release);
    }
}

pub fn on_wheel_refresh(is_object: bool, addr: usize) {
    if !crate::radio::is_enabled() || IN_OUR_REFRESH.with(|f| f.get()) {
        return;
    }

    // `UI_REPLY` passes the `WeaponWheelRoot` object pointer directly!
    if is_object {
        if is_valid_root(addr) {
            record_root(addr, "ui_reply");
            AUDIO_MENU_OPEN.store(true, Ordering::Release);
            AUDIO_MENU_SEEN_MS.store(ms() as u64, Ordering::Relaxed);
            NEED_REDRAW.store(true, Ordering::Release);
        }
        return;
    }

    let prev = PREV_ROOT_FIELDS.with(|p| {
        let old = p.get();
        p.set([old[1], addr]);
        old
    });

    let mut r = LAST_ROOT.load(Ordering::Acquire);
    if r == 0 || addr < r || addr >= r + ROOT_SIZE {
        // Only discover `WeaponWheelRoot` via exact multi-field structural signatures (NEVER blind
        // single-offset probing, which can match a ±16-byte shifted address in a pointer array!).
        // 1) Consecutive 4-byte triple at `R_ITEM_COUNTER` (0x110, 0x114, 0x118) or `R_AUDIO_ENABLED` (0x0B8, 0x0BC, 0x0C0).
        if prev[0].wrapping_add(4) == prev[1] && prev[1].wrapping_add(4) == addr {
            for &(off, tag) in &[(R_ITEM_COUNTER, "item_counter"), (R_AUDIO_ENABLED, "audio_triple")] {
                if addr >= off {
                    let cand = addr - off;
                    if is_valid_root(cand) {
                        record_root(cand, tag);
                        r = cand;
                        break;
                    }
                }
            }
        }
        // 2) Exact 1-byte adjacent pair (`R_PLAYBACK_BAR_VIS` 0x0E2 -> `R_SKIP_AVAIL` 0x0E3).
        if (r == 0 || addr < r || addr >= r + ROOT_SIZE) && prev[1].wrapping_add(1) == addr && addr >= R_SKIP_AVAIL {
            let cand = addr - R_SKIP_AVAIL;
            if is_valid_root(cand) {
                record_root(cand, "bar_skip_pair");
                r = cand;
            }
        }
        // 3) Exact 4-byte adjacent pair (`R_SONG_TITLE` 0x0B8 -> `R_ARTIST_NAME` 0x0BC).
        if (r == 0 || addr < r || addr >= r + ROOT_SIZE) && prev[1].wrapping_add(4) == addr && addr >= R_ARTIST_NAME {
            let cand = addr - R_ARTIST_NAME;
            if is_valid_root(cand) {
                record_root(cand, "song_artist_pair");
                r = cand;
            }
        }
    }

    if r == 0 || addr < r || addr >= r + ROOT_SIZE {
        return;
    }
    let off = addr - r;

    if matches!(
        off,
        R_SONG_TITLE
            | R_ARTIST_NAME
            | R_AUDIO_ENABLED
            | R_PLAYBACK_BAR_VIS
            | R_SKIP_AVAIL
            | R_TIME_PLAYED
            | R_TIME_REMAINING
            | R_PLAYBACK_NORM
            | R_FOCUSED_TRAY
    ) {
        AUDIO_MENU_OPEN.store(true, Ordering::Release);
        AUDIO_MENU_SEEN_MS.store(ms() as u64, Ordering::Relaxed);
        WHEEL_CTX.store(script_ctx(), Ordering::Release);
        WHEEL_TID.store(unsafe { GetCurrentThreadId() }, Ordering::Release);
    }

    if off == R_FOCUSED_TRAY
        && let Some(idx) = read::<i32>(addr)
    {
        LAST_TRAY_IDX.store(idx, Ordering::Relaxed);
        NEED_REDRAW.store(true, Ordering::Release);
    }
    if off == R_SET_FOCUSED {
        NEED_REDRAW.store(true, Ordering::Release);
    }

    if !should_override_wheel() {
        // Our fields may have just been written over a stock tile: have the redraw hide them.
        if OVERRIDDEN.load(Ordering::Acquire) {
            NEED_REDRAW.store(true, Ordering::Release);
        }
        return;
    }
    let Some(np) = crate::radio::active_now_playing() else {
        return;
    };
    begin_override(r);
    apply_field(r, off, &np);
    // When focusing our station on the wheel, ensure Song Title / Artist / Skip / Progress bar are all pushed!
    if matches!(off, R_FOCUSED_TRAY | R_AUDIO_ENABLED) {
        NEED_REDRAW.store(true, Ordering::Release);
    }
}

/// Stock stations on the carousel now: more than at start once secret stations are unlocked (The Vault is
/// inserted among them, ours stay last). Learnt from the carousel's station count (`+0x114`).
fn live_stock_count(r: usize) -> i32 {
    let stock_n = crate::native_stations::stock_wheel_count() as i32;
    let ours = crate::native_stations::registered_count() as i32;
    if r != 0
        && let Some(n) = read::<i32>(r + R_SET_COUNT)
        && n - ours > stock_n
        && n - ours <= stock_n + 16
    {
        SEEN_STOCK_COUNT.fetch_max(n - ours, Ordering::Relaxed);
    }
    stock_n.max(SEEN_STOCK_COUNT.load(Ordering::Relaxed))
}

/// The game's title / artist text ids, saved when our now-playing first replaces them.
static SAVED_TEXT: AtomicU64 = AtomicU64::new(0);
static SAVED_NAME_WITH_BAR: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);

fn begin_override(r: usize) {
    if !OVERRIDDEN.swap(true, Ordering::AcqRel) {
        let song = read::<u32>(r + R_SONG_TITLE).unwrap_or(0) as u64;
        let artist = read::<u32>(r + R_ARTIST_NAME).unwrap_or(0) as u64;
        SAVED_TEXT.store(song | (artist << 32), Ordering::Release);
        SAVED_NAME_WITH_BAR.store(read::<u8>(r + R_NAME_WITH_BAR).unwrap_or(0), Ordering::Release);
    }
}

/// The open radio menu shows our station's now-playing (its controls act on it).
pub fn shows_ours() -> bool {
    should_override_wheel()
}

/// The game's "off" text (title row, artist row empty), as read from its own menu on a switched-off radio.
const TXT_OFF: u32 = 0x2BA4_28DE;

fn radio_off_now() -> bool {
    if crate::game_bridge::snapshot().in_vehicle {
        crate::radio::car_radio_off()
    } else if crate::radio::play_on_foot_enabled() {
        false
    } else {
        !crate::radio::world_set_plays_ours()
    }
}

fn should_override_wheel() -> bool {
    if crate::native_stations::registered_count() > 0 {
        let snap = crate::game_bridge::snapshot();
        let r = LAST_ROOT.load(Ordering::Acquire);
        let stock_n = live_stock_count(r);
        if !snap.in_vehicle {
            // On foot the menu is a world radio set's: only override while the focused tile is the custom
            // station playing, never on the stock stations around it (nor another custom tile, which shows its
            // own name only), Headphones mode or not. A switched-off set shows the game's own text ("off").
            let focused = if r != 0 && stock_n > 0 { read::<i32>(r + R_SET_FOCUSED) } else { None };
            let ours_focused = |i: i32| i >= stock_n && (i - stock_n + 1) as usize == crate::radio::active_station();
            if crate::radio::play_on_foot_enabled() && !crate::radio::world_set_plays_ours() {
                // Headphones: our station plays from the player, not from the set.
                return focused.is_none_or(ours_focused);
            }
            return crate::radio::world_set_plays_ours() && focused.is_some_and(ours_focused);
        }
        // Vehicle radio off: the game's own text (station name, then "off"), as for its stations.
        if crate::radio::car_radio_off() {
            return false;
        }
        // In a vehicle, follow the focused tile: browsing the stock stations while ours plays shows theirs.
        // A stale write over a stock tile on a focus change is hidden again by the next redraw (`OVERRIDDEN`).
        let tray = LAST_TRAY_IDX.load(Ordering::Relaxed);
        if tray < 0 || stock_n <= 0 {
            return crate::native_stations::lookup_by_ptr(snap.game_station_ptr).is_some();
        }
        return tray >= stock_n;
    }
    true
}

fn apply_field(r: usize, off: usize, np: &NowPlaying) {
    match off {
        R_SONG_TITLE => {
            let h = SONG_HASH.load(Ordering::Acquire);
            write(r + R_SONG_TITLE, h);
            SHOWN_SONG_HASH.store(h, Ordering::Release);
            if !LOGGED_APPLIED.swap(true, Ordering::AcqRel) {
                tracing::info!("custom-radio wheel: applied song/artist override ({} - {})", np.artist, np.title);
            }
        }
        R_ARTIST_NAME => {
            let h = ARTIST_HASH.load(Ordering::Acquire);
            write(r + R_ARTIST_NAME, h);
            SHOWN_ARTIST_HASH.store(h, Ordering::Release);
        }
        R_AUDIO_ENABLED => write(r + R_AUDIO_ENABLED, 1u8),
        R_PLAYBACK_BAR_VIS => {
            let bar = u8::from(np.skippable || np.dur_ms > 0);
            write(r + R_PLAYBACK_BAR_VIS, bar);
            // Without it the bar takes the station name's row ("SPOTIFY" shows, then vanishes).
            if read::<u8>(r + R_NAME_WITH_BAR) != Some(bar) {
                write(r + R_NAME_WITH_BAR, bar);
                refresh_field(r + R_NAME_WITH_BAR);
            }
        }
        R_SKIP_AVAIL => write(r + R_SKIP_AVAIL, u8::from(np.skippable)),
        R_TIME_PLAYED => {
            let played_ms = if np.dur_ms > 0 { np.pos_ms.min(np.dur_ms) } else { np.pos_ms };
            write(r + R_TIME_PLAYED, played_ms.min(86_399_000) as u32);
        }
        R_TIME_REMAINING => {
            let rem_ms = if np.dur_ms > 0 { np.dur_ms.saturating_sub(np.pos_ms) } else { 0 };
            write(r + R_TIME_REMAINING, rem_ms.min(86_399_000) as u32);
        }
        R_PLAYBACK_NORM => {
            let norm = if np.dur_ms > 0 {
                (np.pos_ms as f32 / np.dur_ms as f32).clamp(0.0, 1.0)
            } else {
                0.0
            };
            write(r + R_PLAYBACK_NORM, norm);
        }
        _ => {}
    }
}

static LOGGED_REDRAW: AtomicBool = AtomicBool::new(false);

pub fn redraw_if_needed() {
    if !NEED_REDRAW.load(Ordering::Acquire) || !is_audio_menu_open() {
        return;
    }
    // The game's language changed since our lines were made (e.g. in its settings): make them again in it.
    let lang = crate::lang::current();
    if LINES_LANG.swap(lang, Ordering::AcqRel) != lang
        && let Some(np) = crate::radio::active_now_playing()
    {
        update_dynamic_labels(&np);
    }
    let cur_ctx = script_ctx();
    let wheel_ctx = WHEEL_CTX.load(Ordering::Acquire);
    if wheel_ctx != 0 && cur_ctx != wheel_ctx {
        return;
    }
    if wheel_ctx == 0 && WHEEL_TID.load(Ordering::Relaxed) != 0 && WHEEL_TID.load(Ordering::Relaxed) != unsafe { GetCurrentThreadId() } {
        // `UI_REFRESH_FIELD` is cross-thread safe (queues to UI thread at `0x1456b6b3e`), so still allow
        // script-thread redraws when `cur_ctx != 0`; only skip non-script threads.
        if cur_ctx == 0 {
            return;
        }
    }
    let r = LAST_ROOT.load(Ordering::Acquire);
    if !is_valid_root(r) {
        return;
    }
    if !should_override_wheel() {
        NEED_REDRAW.store(false, Ordering::Release);
        // Focus left our tile (or the vehicle radio went off): the game does not rewrite fields it believes
        // unchanged, so our playback bar / skip / times would stay on the stock station. Hide them again.
        if OVERRIDDEN.swap(false, Ordering::AcqRel) {
            IN_OUR_REFRESH.with(|f| f.set(true));
            // Our title / artist lines: give the game's own text back (e.g. "off") if it did not rewrite them.
            let mut saved = SAVED_TEXT.load(Ordering::Acquire);
            // Switched off while ours showed: the game writes its "off" text only on its next focus change.
            if radio_off_now() {
                saved = TXT_OFF as u64;
            }
            for (off, ours, old) in [
                (R_SONG_TITLE, [TXT_RADIO_SONG_A, TXT_RADIO_SONG_B], saved as u32),
                (R_ARTIST_NAME, [TXT_RADIO_ARTIST_A, TXT_RADIO_ARTIST_B], (saved >> 32) as u32),
            ] {
                if read::<u32>(r + off).is_some_and(|v| ours.contains(&v)) && !ours.contains(&old) {
                    write(r + off, old);
                    refresh_field(r + off);
                }
            }
            write(r + R_PLAYBACK_BAR_VIS, 0u8);
            write(r + R_NAME_WITH_BAR, SAVED_NAME_WITH_BAR.load(Ordering::Acquire));
            refresh_field(r + R_NAME_WITH_BAR);
            write(r + R_SKIP_AVAIL, 0u8);
            write(r + R_TIME_PLAYED, 0u32);
            write(r + R_TIME_REMAINING, 0u32);
            write(r + R_PLAYBACK_NORM, 0f32);
            for off in [R_PLAYBACK_BAR_VIS, R_SKIP_AVAIL, R_TIME_PLAYED, R_TIME_REMAINING, R_PLAYBACK_NORM] {
                refresh_field(r + off);
            }
            IN_OUR_REFRESH.with(|f| f.set(false));
        }
        return;
    }
    let Some(np) = crate::radio::active_now_playing() else {
        NEED_REDRAW.store(false, Ordering::Release);
        return;
    };
    NEED_REDRAW.store(false, Ordering::Release);
    begin_override(r);

    IN_OUR_REFRESH.with(|f| f.set(true));
    for &off in &[
        R_SONG_TITLE,
        R_ARTIST_NAME,
        R_AUDIO_ENABLED,
        R_PLAYBACK_BAR_VIS,
        R_SKIP_AVAIL,
        R_TIME_PLAYED,
        R_TIME_REMAINING,
        R_PLAYBACK_NORM,
    ] {
        apply_field(r, off, &np);
        refresh_field(r + off);
    }
    IN_OUR_REFRESH.with(|f| f.set(false));
    if !LOGGED_REDRAW.swap(true, Ordering::AcqRel) {
        tracing::info!("custom-radio wheel: pushed full Radio Wheel redraw ({} - {})", np.artist, np.title);
    }
}
