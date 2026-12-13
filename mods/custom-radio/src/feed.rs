//! Native on-screen messages: the game's help text feed (`FeedsRoot.HelpFeed`, the small text box top left).
//!
//! The feed posts of 1.0.2.1 each fill one channel (`0x141CA1CD0(feed, channel, item)`): 1 is the big mission
//! name banner (VISF's "Type 1" toast, far too large for this), 4 the help text
//! (`hud/feeds/help/help_template`: `TXT_HelpText`). Built as the game's own posts build it (`0x14225CC20`,
//! `0x14225CAA0`): `HelpItemCtor` (`0x14237EA50`), `+0x34` = `0xEDE11BCF`, `+0x4C` duration in ms (float),
//! `+0x58` `BodyHash` (0: the raw text), `+0x60` `BodyRaw` (copied by the post).
//!
//! Posting must run with the natives lock held: requests are queued from any thread and posted from
//! `radio::tick` (the natives-lock hook, script thread).
//!
//! The game's own help texts go through the same post (`0x14225CB60`), and a new post replaces the one shown:
//! the post and the dismiss (`0x14225D290`) are hooked to know when one of the game's shows, and ours waits for
//! it to go (its time is up or the game dismissed it; at most [`GAME_WAIT_MAX_MS`]).

use std::ffi::CString;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, AtomicU64, AtomicUsize, Ordering};

use crate::sdk::read;

/// `FeedPostHelp(feed, item)` (`0x14225CB60`).
const RVA_FEED_POST_HELP: usize = 0x0225_CB60;
const ENTRY_FEED_POST_HELP: &[u8] =
    &[0x56, 0x57, 0x53, 0x48, 0x83, 0xEC, 0x20, 0x48, 0x89, 0xCE, 0x48, 0x89, 0xD7, 0x44, 0x8B, 0x42, 0x58];
/// MSVC thread-safe static guard of the feed object (0 = not built, -1 = being built).
/// `HelpItemCtor(item)` (`0x14237EA50`): header defaults, body hash and text cleared.
const RVA_HELP_ITEM_CTOR: usize = 0x0237_EA50;
const ENTRY_HELP_ITEM_CTOR: &[u8] = &[0x56, 0x48, 0x83, 0xEC, 0x20, 0xBA, 0x04, 0x00, 0x00, 0x00, 0x48, 0x89, 0xCE];
const HELP_ITEM_KIND: u32 = 0xEDE1_1BCF;
/// `DismissFeedItem(feed, channel, handle)` (`0x14225D290`): a help text stays until dismissed (the game keeps
/// the handle its post returns and dismisses it itself).
const RVA_FEED_DISMISS: usize = 0x0225_D290;
const ENTRY_FEED_DISMISS: &[u8] =
    &[0x48, 0x83, 0xEC, 0x38, 0x48, 0x8D, 0x44, 0x24, 0x20, 0x48, 0x81, 0xC1, 0x18, 0x14, 0x00, 0x00];
const CHANNEL_HELP: u32 = 4;
const RVA_FEED_GUARD: usize = 0x074F_6B00;
const RVA_FEED_OBJ_PTR: usize = 0x078A_EF28;

/// The longest one of ours waits for one of the game's (help texts the game dismisses itself can stay long).
const GAME_WAIT_MAX_MS: u64 = 15_000;

static BASE: AtomicUsize = AtomicUsize::new(0);
static ORIG_POST: AtomicUsize = AtomicUsize::new(0);
static ORIG_DISMISS: AtomicUsize = AtomicUsize::new(0);
/// Set while the mod posts its own (the hook then leaves it out).
static OUR_POST: AtomicBool = AtomicBool::new(false);
/// The game's help text shown: its handle (0 = none) and when it goes (ms).
static GAME_HANDLE: AtomicU32 = AtomicU32::new(0);
static GAME_UNTIL_MS: AtomicU64 = AtomicU64::new(0);
/// 0 = not checked yet, 1 = the title's code, 2 = something else (no messages).
static ENTRY_OK: AtomicU8 = AtomicU8::new(0);
/// What a message says, made into text when it is posted (in the game's language then).
pub enum Msg {
    /// One of the mod's texts (`lang.rs`).
    Text(crate::lang::Text),
    /// "Volume: 70%".
    Volume(u8),
    /// Text as is (a track's title and artist).
    Raw(String),
}

impl Msg {
    fn text(&self) -> String {
        use crate::lang::{Text, t};
        match self {
            Msg::Text(k) => t(*k).to_string(),
            Msg::Volume(v) => format!("{}{v}%", t(Text::VolumePrefix)),
            Msg::Raw(s) => s.clone(),
        }
    }
}

/// `(message, seconds, minor)`: a minor message (track info) never cuts a major one (headphones, volume) short.
static PENDING: Mutex<Option<(Msg, f32, bool)>> = Mutex::new(None);
/// The message shown: `(handle, dismiss time in ms, minor, text)` (the feed may read the text while it shows).
static SHOWN: Mutex<Option<(u32, u128, bool, CString)>> = Mutex::new(None);

pub fn install(base: usize) {
    BASE.store(base, Ordering::Release);
    // Checked before the hooks below change the entries.
    let same = |rva: usize, entry: &[u8]| entry.iter().enumerate().all(|(i, &b)| read::<u8>(base + rva + i) == Some(b));
    let ok = same(RVA_FEED_POST_HELP, ENTRY_FEED_POST_HELP)
        && same(RVA_HELP_ITEM_CTOR, ENTRY_HELP_ITEM_CTOR)
        && same(RVA_FEED_DISMISS, ENTRY_FEED_DISMISS);
    ENTRY_OK.store(if ok { 1 } else { 2 }, Ordering::Release);
    if !ok {
        tracing::warn!("custom-radio feed: the help text post is not the expected 1.0.2.1 code; no messages");
        return;
    }
    let hooked = unsafe {
        crate::sdk::detour(base + RVA_FEED_POST_HELP, ENTRY_FEED_POST_HELP, &[], hook_post as *const () as usize, &ORIG_POST)
            .and_then(|_| {
                crate::sdk::detour(
                    base + RVA_FEED_DISMISS,
                    ENTRY_FEED_DISMISS,
                    &[],
                    hook_dismiss as *const () as usize,
                    &ORIG_DISMISS,
                )
            })
    };
    match hooked {
        Ok(()) => tracing::info!("custom-radio feed: the game's help texts are followed (ours wait for them)"),
        Err(e) => tracing::warn!("custom-radio feed: the game's help texts are not followed ({e}); ours may replace them"),
    }
}

/// The game posts a help text: ours wait until it goes.
unsafe extern "system" fn hook_post(feed: usize, item: *const u8) -> u32 {
    let orig: unsafe extern "system" fn(usize, *const u8) -> u32 =
        unsafe { std::mem::transmute(ORIG_POST.load(Ordering::Acquire)) };
    let handle = unsafe { orig(feed, item) };
    if !OUR_POST.load(Ordering::Acquire) && handle != 0 {
        let ms = unsafe { std::ptr::read_unaligned(item.add(0x4C) as *const f32) };
        let ms = if ms.is_finite() && ms > 0.0 { (ms as u64).min(GAME_WAIT_MAX_MS) } else { GAME_WAIT_MAX_MS };
        GAME_UNTIL_MS.store(crate::sdk::ms() as u64 + ms, Ordering::Release);
        GAME_HANDLE.store(handle, Ordering::Release);
        // Ours shown was replaced by it: nothing left to dismiss (its text is kept until the next one).
        if let Some(s) = SHOWN.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
            s.0 = 0;
            s.1 = 0;
        }
    }
    handle
}

unsafe extern "system" fn hook_dismiss(feed: usize, channel: u32, handle: u32) {
    let orig: unsafe extern "system" fn(usize, u32, u32) = unsafe { std::mem::transmute(ORIG_DISMISS.load(Ordering::Acquire)) };
    unsafe { orig(feed, channel, handle) };
    if channel == CHANNEL_HELP && handle != 0 {
        let _ = GAME_HANDLE.compare_exchange(handle, 0, Ordering::AcqRel, Ordering::Relaxed);
    }
}

/// One of the game's help texts shows.
fn game_text_showing(now: u128) -> bool {
    GAME_HANDLE.load(Ordering::Acquire) != 0 && now < GAME_UNTIL_MS.load(Ordering::Acquire) as u128
}

/// Queues a help text message (the newest replaces one not shown yet).
pub fn request(msg: Msg, duration_secs: f32) {
    queue(msg, duration_secs, false);
}

/// Queues a minor message: shown once a major one has had its time, never over it.
pub fn request_minor(msg: Msg, duration_secs: f32) {
    queue(msg, duration_secs, true);
}

fn queue(msg: Msg, duration_secs: f32, minor: bool) {
    let mut p = PENDING.lock().unwrap_or_else(|e| e.into_inner());
    // A minor one does not replace a major one still waiting.
    if minor && p.as_ref().is_some_and(|q| !q.2) {
        return;
    }
    *p = Some((msg, duration_secs, minor));
}

/// Posts the queued message. Caller holds the natives lock (`radio::tick`).
pub fn post_pending() {
    let base = BASE.load(Ordering::Acquire);
    if base == 0 {
        return;
    }
    let now = crate::sdk::ms();
    let (expired, major_showing) = SHOWN
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .as_ref()
        .map_or((false, false), |s| (s.0 != 0 && now >= s.1, now < s.1 && !s.2));
    let pending = {
        let mut p = PENDING.lock().unwrap_or_else(|e| e.into_inner());
        // Ours wait for the game's to go, and a minor one until the major one shown has had its time.
        if game_text_showing(now) || (p.as_ref().is_some_and(|q| q.2) && major_showing) { None } else { p.take() }
    };
    if !expired && pending.is_none() {
        return;
    }
    if ENTRY_OK.load(Ordering::Acquire) != 1 {
        return;
    }
    let Some(guard) = read::<i32>(base + RVA_FEED_GUARD) else { return };
    let feed = read::<usize>(base + RVA_FEED_OBJ_PTR).unwrap_or(0);
    if (guard.wrapping_add(1) & !1) == 0 || !(0x10000..0x7FFF_FFFF_FFFF).contains(&feed) {
        // The feed is not up yet (loading): keep it for the next tick.
        if let Some(p) = pending {
            *PENDING.lock().unwrap_or_else(|e| e.into_inner()) = Some(p);
        }
        return;
    }
    // The one shown goes when its time is up, or when a new one replaces it.
    let shown = SHOWN.lock().unwrap_or_else(|e| e.into_inner()).take();
    if let Some((handle, ..)) = shown.as_ref().filter(|s| s.0 != 0) {
        let handle = *handle;
        let dismiss: unsafe extern "system" fn(usize, u32, u32) = unsafe { std::mem::transmute(base + RVA_FEED_DISMISS) };
        unsafe { dismiss(feed, CHANNEL_HELP, handle) };
    }
    let Some((msg, secs, minor)) = pending else {
        // Nothing new: the text replaced by the game's stays alive until then.
        if shown.as_ref().is_some_and(|s| s.0 == 0) {
            *SHOWN.lock().unwrap_or_else(|e| e.into_inner()) = shown;
        }
        return;
    };
    let Ok(text) = CString::new(msg.text().replace('\0', "")) else { return };
    #[repr(C, align(16))]
    struct HelpItem {
        raw: [u8; 0x80],
    }
    let mut item = HelpItem { raw: [0u8; 0x80] };
    let handle: u32;
    unsafe {
        let p = item.raw.as_mut_ptr();
        let ctor: unsafe extern "system" fn(*mut u8) -> *mut u8 = std::mem::transmute(base + RVA_HELP_ITEM_CTOR);
        ctor(p);
        std::ptr::write_unaligned(p.add(0x34) as *mut u32, HELP_ITEM_KIND);
        std::ptr::write_unaligned(p.add(0x4C) as *mut f32, secs.clamp(1.5, 15.0) * 1000.0);
        // BodyHash 0 (cleared by the ctor): the raw text is shown.
        std::ptr::write_unaligned(p.add(0x60) as *mut *const i8, text.as_ptr());
        let post: unsafe extern "system" fn(usize, *const HelpItem) -> u32 =
            std::mem::transmute(base + RVA_FEED_POST_HELP);
        OUR_POST.store(true, Ordering::Release);
        handle = post(feed, &item);
        OUR_POST.store(false, Ordering::Release);
    }
    tracing::info!("custom-radio feed: help text #{handle} [{}]", text.to_string_lossy());
    let until = now + (secs.clamp(1.5, 15.0) * 1000.0) as u128;
    *SHOWN.lock().unwrap_or_else(|e| e.into_inner()) = Some((handle, until, minor, text));
}
