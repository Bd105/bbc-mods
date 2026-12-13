//! C-ABI bridge to `bbc_mods.dll` plus safe title-memory and clock helpers for `chainsaw.dll`.

#![allow(dead_code)]

use std::ffi::{CString, c_char, c_void};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};
use std::time::Instant;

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
    fn GetModuleHandleA(name: *const c_char) -> usize;
    fn GetProcAddress(module: usize, name: *const c_char) -> usize;
}

pub type CValuesPush = extern "C" fn(ctx: *mut c_void, ptr: *const u8, len: usize);
pub type CValuesFn = extern "C" fn(ctx: *mut c_void, push: CValuesPush);

type SdkDetour = unsafe extern "C" fn(
    target: usize,
    entry_ptr: *const u8,
    entry_len: usize,
    rip_rel_ptr: *const usize,
    rip_rel_len: usize,
    hook: usize,
    original_out: *mut usize,
) -> i32;
type SdkSetDynamicLabel = unsafe extern "C" fn(hash: u32, utf8_ptr: *const u8, utf8_len: usize);
type SdkRegisterSwitch = unsafe extern "C" fn(
    group: *const c_char,
    key: *const c_char,
    label: *const c_char,
    help: *const c_char,
    get: extern "C" fn() -> bool,
    set: extern "C" fn(bool),
);
type SdkRegisterChoice = unsafe extern "C" fn(
    group: *const c_char,
    key: *const c_char,
    label: *const c_char,
    help: *const c_char,
    values: CValuesFn,
    get: extern "C" fn() -> usize,
    set: extern "C" fn(usize),
);
type SdkLog = unsafe extern "C" fn(utf8_ptr: *const u8, utf8_len: usize);

struct SdkTable {
    detour: SdkDetour,
    set_dynamic_label: SdkSetDynamicLabel,
    register_switch: SdkRegisterSwitch,
    register_choice: SdkRegisterChoice,
    log: Option<SdkLog>,
}

static SDK: OnceLock<SdkTable> = OnceLock::new();
static TITLE_TLS_INDEX: AtomicU32 = AtomicU32::new(u32::MAX);
static START_TIME: OnceLock<Instant> = OnceLock::new();

pub fn init(tls_index: u32) -> bool {
    TITLE_TLS_INDEX.store(tls_index, Ordering::Release);
    let _ = START_TIME.get_or_init(Instant::now);

    let mod_name = c"bbc_mods.dll";
    let hmod = unsafe { GetModuleHandleA(mod_name.as_ptr()) };
    if hmod == 0 {
        return false;
    }

    unsafe fn sym<T>(hmod: usize, name: &std::ffi::CStr) -> Option<T> {
        let p = unsafe { GetProcAddress(hmod, name.as_ptr()) };
        if p == 0 {
            None
        } else {
            Some(unsafe { std::mem::transmute_copy(&p) })
        }
    }

    let (Some(detour), Some(set_dynamic_label), Some(register_switch), Some(register_choice)) = (unsafe {
        (
            sym::<SdkDetour>(hmod, c"bbc_sdk_detour"),
            sym::<SdkSetDynamicLabel>(hmod, c"bbc_sdk_set_dynamic_label"),
            sym::<SdkRegisterSwitch>(hmod, c"bbc_sdk_register_switch"),
            sym::<SdkRegisterChoice>(hmod, c"bbc_sdk_register_choice"),
        )
    }) else {
        return false;
    };
    let log = unsafe { sym::<SdkLog>(hmod, c"bbc_sdk_log") };

    let _ = SDK.set(SdkTable {
        detour,
        set_dynamic_label,
        register_switch,
        register_choice,
        log,
    });
    true
}

pub fn now_ms() -> u64 {
    START_TIME.get_or_init(Instant::now).elapsed().as_millis() as u64
}

pub fn title_tls_index() -> u32 {
    TITLE_TLS_INDEX.load(Ordering::Acquire)
}

pub fn detour(
    target: usize,
    entry: &[u8],
    rip_rel: &[usize],
    hook: usize,
    original: &AtomicUsize,
) -> Result<(), String> {
    let Some(sdk) = SDK.get() else {
        return Err("bbc_mods SDK not initialized".into());
    };
    let mut orig = 0usize;
    let rc = unsafe {
        (sdk.detour)(
            target,
            entry.as_ptr(),
            entry.len(),
            rip_rel.as_ptr(),
            rip_rel.len(),
            hook,
            &mut orig,
        )
    };
    if rc == 0 && orig != 0 {
        original.store(orig, Ordering::Release);
        Ok(())
    } else {
        Err(format!("bbc_sdk_detour({target:#x}) returned {rc}"))
    }
}

pub fn set_dynamic_label(hash: u32, text: Option<&str>) {
    let Some(sdk) = SDK.get() else {
        return;
    };
    match text {
        Some(s) => unsafe { (sdk.set_dynamic_label)(hash, s.as_ptr(), s.len()) },
        None => unsafe { (sdk.set_dynamic_label)(hash, std::ptr::null(), 0) },
    }
}

pub fn register_switch(
    group: &str,
    key: &str,
    label: &str,
    help: &str,
    get: extern "C" fn() -> bool,
    set: extern "C" fn(bool),
) {
    let Some(sdk) = SDK.get() else {
        return;
    };
    let (Ok(g), Ok(k), Ok(l), Ok(h)) = (
        CString::new(group),
        CString::new(key),
        CString::new(label),
        CString::new(help),
    ) else {
        return;
    };
    unsafe { (sdk.register_switch)(g.as_ptr(), k.as_ptr(), l.as_ptr(), h.as_ptr(), get, set) };
}

pub fn register_choice(
    group: &str,
    key: &str,
    label: &str,
    help: &str,
    values: CValuesFn,
    get: extern "C" fn() -> usize,
    set: extern "C" fn(usize),
) {
    let Some(sdk) = SDK.get() else {
        return;
    };
    let (Ok(g), Ok(k), Ok(l), Ok(h)) = (
        CString::new(group),
        CString::new(key),
        CString::new(label),
        CString::new(help),
    ) else {
        return;
    };
    unsafe {
        (sdk.register_choice)(g.as_ptr(), k.as_ptr(), l.as_ptr(), h.as_ptr(), values, get, set)
    };
}

pub fn log_host(msg: &str) {
    if let Some(sdk) = SDK.get()
        && let Some(f) = sdk.log
    {
        unsafe { f(msg.as_ptr(), msg.len()) };
    }
}

#[inline]
pub fn is_valid_ptr(p: usize) -> bool {
    p >= 0x0001_0000 && p < 0x0000_7FFF_FFFF_0000
}

#[inline]
pub fn safe_read_bytes(addr: usize, buf: &mut [u8]) -> bool {
    if !is_valid_ptr(addr) || buf.is_empty() {
        return false;
    }
    let mut read = 0usize;
    let ok = unsafe {
        ReadProcessMemory(
            GetCurrentProcess(),
            addr as *const u8,
            buf.as_mut_ptr(),
            buf.len(),
            &mut read,
        )
    };
    ok != 0 && read == buf.len()
}

#[inline]
pub fn safe_read<T: Copy>(addr: usize) -> Option<T> {
    if !is_valid_ptr(addr) {
        return None;
    }
    let mut val = std::mem::MaybeUninit::<T>::uninit();
    let mut read = 0usize;
    let ok = unsafe {
        ReadProcessMemory(
            GetCurrentProcess(),
            addr as *const u8,
            val.as_mut_ptr() as *mut u8,
            std::mem::size_of::<T>(),
            &mut read,
        )
    };
    if ok != 0 && read == std::mem::size_of::<T>() {
        Some(unsafe { val.assume_init() })
    } else {
        None
    }
}
