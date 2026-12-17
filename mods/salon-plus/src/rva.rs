//! Verified `game_scarlett_master.exe` (1.0.2.1) RVAs, prologues, safe memory readers,
//! protagonist identification, and bounded file logger for `salon_plus.dll`.

#![allow(dead_code)]

use std::ffi::{CStr, c_char, c_void};
use std::fs::{OpenOptions, create_dir_all};
use std::io::Write;
use std::sync::{Mutex, OnceLock};
use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};
use std::time::Instant;

use windows_sys::Win32::System::Diagnostics::Debug::ReadProcessMemory;
use windows_sys::Win32::System::Threading::GetCurrentProcess;

pub static BASE: AtomicUsize = AtomicUsize::new(0);
pub static TLS_INDEX: AtomicU32 = AtomicU32::new(u32::MAX);

static START_TIME: OnceLock<Instant> = OnceLock::new();
static LOG_FILE: Mutex<Option<std::fs::File>> = Mutex::new(None);
static LOG_LINES: AtomicU32 = AtomicU32::new(0);
const MAX_LOG_LINES: u32 = 8000;

#[inline]
pub fn base() -> usize {
    BASE.load(Ordering::Acquire)
}

#[inline]
pub fn now_ms() -> u64 {
    START_TIME.get_or_init(Instant::now).elapsed().as_millis() as u64
}

pub fn init_log() {
    let _ = START_TIME.get_or_init(Instant::now);
    let _ = create_dir_all("logs");
    if let Ok(f) = OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(true)
        .open("logs\\salon-plus.log")
    {
        if let Ok(mut guard) = LOG_FILE.lock() {
            *guard = Some(f);
        }
    }
}

pub fn log(msg: &str) {
    if LOG_LINES.fetch_add(1, Ordering::Relaxed) >= MAX_LOG_LINES {
        return;
    }
    let line = format!("[{:>8} ms] {msg}\n", now_ms());
    if let Ok(mut guard) = LOG_FILE.lock() {
        if let Some(ref mut f) = *guard {
            let _ = f.write_all(line.as_bytes());
            let _ = f.flush();
        }
    }
}

#[inline]
pub fn is_valid_ptr(p: usize) -> bool {
    (0x1_0000..=0x7FFF_FFFF_FFFF).contains(&p)
}

#[inline]
pub fn rd<T: Copy>(addr: usize) -> Option<T> {
    if !is_valid_ptr(addr) {
        return None;
    }
    let mut val = std::mem::MaybeUninit::<T>::uninit();
    let mut read_bytes = 0usize;
    let ok = unsafe {
        ReadProcessMemory(
            GetCurrentProcess(),
            addr as *const c_void,
            val.as_mut_ptr() as *mut c_void,
            std::mem::size_of::<T>(),
            &mut read_bytes,
        )
    };
    if ok != 0 && read_bytes == std::mem::size_of::<T>() {
        Some(unsafe { val.assume_init() })
    } else {
        None
    }
}

pub const fn joaat_lower(s: &[u8]) -> u32 {
    let mut h = 0u32;
    let mut i = 0;
    while i < s.len() {
        let mut b = s[i];
        if b >= b'A' && b <= b'Z' {
            b += 32;
        }
        h = h.wrapping_add(b as u32);
        h = h.wrapping_add(h << 10);
        h ^= h >> 6;
        i += 1;
    }
    h = h.wrapping_add(h << 3);
    h ^= h >> 11;
    h.wrapping_add(h << 15)
}

// =================================================================================================
// Verified 1.0.2.1 RVAs & Prologues
// =================================================================================================

pub const RVA_CATALOG_TREE: usize = 0x0ABB_8E50;
pub const RVA_CAT_FIND_ROOT: usize = 0x05EB_BD30;
pub const RVA_CAT_SUBCATS: usize = 0x03E9_B500;
pub const ENTRY_CAT_SUBCATS: &[u8] = &[0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54];

pub const RVA_UI_PUSH_EVENT: usize = 0x01B9_6760;
pub const ENTRY_UI_PUSH_EVENT: &[u8] = &[0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54];

pub const RVA_UNLOCK: usize = 0x04D9_DAB0;
pub const ENTRY_UNLOCK: &[u8] = &[0x48, 0x8B, 0x01, 0xFF, 0x49, 0x10];
pub const RVA_NATIVES_LOCK: usize = 0x0AAD_44E0;

pub const RVA_REGISTER_PROMPT: usize = 0x0375_8B00;
pub const ENTRY_REGISTER_PROMPT: &[u8] = &[
    0x56, 0x57, 0x55, 0x53, 0x48, 0x81, 0xEC, 0xD8, 0x00, 0x00, 0x00,
];

pub const RVA_TEXT_LOOKUP: usize = 0x0375_D280;
pub const RVA_TEXT_DEFAULT_HANDLE: usize = 0x0AB4_44D8;

pub const RVA_UIAPP_MGR_PTR: usize = 0x0999_ABD8;
pub const RVA_UIAPP_IS_ACTIVE: usize = 0x0006_E5D0;
pub const SHOP_MENU_APP_HASH: u32 = 0x4CE0_2008;

pub const RVA_PLAYER_PED: usize = 0x0AB5_6E38;
pub const RVA_PED_POOL: usize = 0x0ABB_6918;
pub const RVA_COMP_MUL: usize = 0x0ABB_EECC;
pub const RVA_COMP_TABLE: usize = 0x0ABB_EED8;
pub const RVA_COMP_POOL: usize = 0x0ABB_EEE8;

pub const RVA_ITEM_DEF: usize = 0x0006_5FB0;
pub const RVA_GET_PED_COMP: usize = 0x00FE_83B0;
pub const RVA_GET_PED_FLAGS: usize = 0x04EF_6280;
pub const RVA_GET_REQ_INFO: usize = 0x04E5_9150;
pub const RVA_REQ_ALLOC: usize = 0x01AD_8D40;
pub const RVA_REQ_INIT: usize = 0x01AA_B2B0;
pub const RVA_REQ_ATTACH: usize = 0x01AD_8A60;
pub const RVA_REQ_REMOVE: usize = 0x0277_7040;
pub const RVA_REQ_ADD: usize = 0x01D8_E120;
pub const RVA_REQ_SUBMIT: usize = 0x0279_93D0;
pub const RVA_CB1_INVOKE: usize = 0x0279_9230;
pub const RVA_CB1_COPY: usize = 0x0236_C450;
pub const RVA_CB2_INVOKE: usize = 0x0279_9220;
pub const RVA_CB2_COPY: usize = 0x013B_41F0;
pub const RVA_CB_NOOP: usize = 0x0000_4380;

pub const ENT_MODEL_INFO_OFF: usize = 0x20;
pub const ENT_KIND_OFF: usize = 0x30;
pub const ENT_POS_OFF: usize = 0x70;
pub const ENT_HANDLE_OFF: usize = 0x9C;
pub const MI_KEY64_OFF: usize = 0x60;

pub const LUCIA_MODEL_KEY: u64 = 0x6B13_B6B4_3F95_9856;
pub const MANDY_MODEL_KEY: u64 = 0x9546_0BFD_B390_7738;
pub const VICKI_MODEL_KEY: u64 = 0x6307_3D1E_E4A0_783A;
pub const JASON_MODEL_KEY: u64 = 0xFBF1_DAE4_1545_B75D;

pub const MANDY_BODYUPPERS: u32 = 0x806B_7D17;
pub const MANDY_BODYLOWERS: u32 = 0x2D33_8191;
pub const VICKI_BODYUPPERS: u32 = 0x0E90_6361;
pub const VICKI_BODYLOWERS: u32 = 0x322B_75C7;

pub const CAT_WARDROBE_LUCIA: u32 = 0xD1F7_F979;
pub const CAT_WARDROBE_JASON: u32 = 0x5843_69CB;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ProtagSlot {
    Lucia = 0,
    Mandy = 1,
    Vicky = 2,
    Jason = 3,
}

impl ProtagSlot {
    pub const ALL: [ProtagSlot; 4] = [
        ProtagSlot::Lucia,
        ProtagSlot::Mandy,
        ProtagSlot::Vicky,
        ProtagSlot::Jason,
    ];

    #[inline]
    pub const fn is_male(self) -> bool {
        matches!(self, ProtagSlot::Jason)
    }

    #[inline]
    pub const fn key_name(self) -> &'static str {
        match self {
            ProtagSlot::Lucia => "lucia",
            ProtagSlot::Mandy => "mandy",
            ProtagSlot::Vicky => "vicky",
            ProtagSlot::Jason => "jason",
        }
    }
}

pub fn player_ped() -> Option<usize> {
    let b = base();
    if b == 0 {
        return None;
    }
    let p = rd::<usize>(b + RVA_PLAYER_PED)?;
    if is_valid_ptr(p) { Some(p) } else { None }
}

pub fn ped_model_key(ped: usize) -> Option<u64> {
    let mi = rd::<usize>(ped + ENT_MODEL_INFO_OFF)?;
    rd::<u64>(mi + MI_KEY64_OFF)
}

pub fn identify_protagonist(ped: usize, worn_items: &[u32]) -> Option<ProtagSlot> {
    let key = ped_model_key(ped)?;
    match key {
        JASON_MODEL_KEY => Some(ProtagSlot::Jason),
        MANDY_MODEL_KEY => Some(ProtagSlot::Mandy),
        VICKI_MODEL_KEY => Some(ProtagSlot::Vicky),
        LUCIA_MODEL_KEY => {
            if worn_items.iter().any(|&it| it == MANDY_BODYUPPERS || it == MANDY_BODYLOWERS) {
                Some(ProtagSlot::Mandy)
            } else if worn_items.iter().any(|&it| it == VICKI_BODYUPPERS || it == VICKI_BODYLOWERS) {
                Some(ProtagSlot::Vicky)
            } else {
                Some(ProtagSlot::Lucia)
            }
        }
        _ => None,
    }
}

pub fn is_shop_menu_active() -> bool {
    let b = base();
    if b == 0 {
        return false;
    }
    let Some(mgr) = rd::<usize>(b + RVA_UIAPP_MGR_PTR) else {
        return false;
    };
    if !is_valid_ptr(mgr) {
        return false;
    }
    let f: unsafe extern "win64" fn(usize, u32) -> u8 =
        unsafe { std::mem::transmute(b + RVA_UIAPP_IS_ACTIVE) };
    unsafe { f(mgr, SHOP_MENU_APP_HASH) != 0 }
}

/// Resolves a localized the Xbox title text hash via `RVA_TEXT_LOOKUP` (`0x14375D280`).
/// Passes a fresh stack-local invalid `TextTableHandle` (`[0, u32::MAX]`) so `0x1437580D0`
/// safely loads the live global default handle from `[base + 0x0AB4_44D8]`.
pub fn lookup_text(hash: u32) -> Option<String> {
    if hash == 0 {
        return None;
    }
    let b = base();
    if b == 0 {
        return None;
    }
    // Wait until the Xbox title's global default CTheText table handle is initialized.
    if rd::<u32>(b + RVA_TEXT_DEFAULT_HANDLE).unwrap_or(0) == 0 {
        return None;
    }
    let mut handle: [u32; 2] = [0, u32::MAX];
    let f: unsafe extern "system" fn(*mut c_void, u32, u32) -> *const c_char =
        unsafe { std::mem::transmute(b + RVA_TEXT_LOOKUP) };
    let ptr = unsafe { f(handle.as_mut_ptr() as *mut c_void, hash, 0) };
    if !is_valid_ptr(ptr as usize) {
        return None;
    }
    let s = unsafe { CStr::from_ptr(ptr) }.to_string_lossy().trim().to_string();
    if s.is_empty() || s == "NULL" { None } else { Some(s) }
}
