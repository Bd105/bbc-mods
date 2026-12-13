//! Dynamic C-ABI bridge to `bbc_mods.dll` (Pause Menu > Mod Settings, dynamic `CTheText` labels,
//! and shared host logging).

use std::ffi::{CString, c_char, c_void};
use std::sync::OnceLock;

use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleA, GetProcAddress};

pub type CValuesPush = extern "C" fn(ctx: *mut c_void, ptr: *const u8, len: usize);
pub type CValuesFn = extern "C" fn(ctx: *mut c_void, push: CValuesPush);

type FnSetDynamicLabel = unsafe extern "C" fn(u32, *const u8, usize);
type FnRegisterSwitch = unsafe extern "C" fn(
    *const c_char,
    *const c_char,
    *const c_char,
    *const c_char,
    extern "C" fn() -> bool,
    extern "C" fn(bool),
);
type FnRegisterChoice = unsafe extern "C" fn(
    *const c_char,
    *const c_char,
    *const c_char,
    *const c_char,
    CValuesFn,
    extern "C" fn() -> usize,
    extern "C" fn(usize),
);
type FnLog = unsafe extern "C" fn(*const u8, usize);

struct SdkFns {
    set_label: Option<FnSetDynamicLabel>,
    register_switch: Option<FnRegisterSwitch>,
    register_choice: Option<FnRegisterChoice>,
    log: Option<FnLog>,
}

static SDK: OnceLock<SdkFns> = OnceLock::new();

pub fn init() -> bool {
    let fns = SDK.get_or_init(|| unsafe {
        let h = GetModuleHandleA(b"bbc_mods.dll\0".as_ptr());
        if h.is_null() {
            return SdkFns {
                set_label: None,
                register_switch: None,
                register_choice: None,
                log: None,
            };
        }
        let get = |name: &[u8]| GetProcAddress(h, name.as_ptr());
        SdkFns {
            set_label: get(b"bbc_sdk_set_dynamic_label\0").map(|f| std::mem::transmute(f)),
            register_switch: get(b"bbc_sdk_register_switch\0").map(|f| std::mem::transmute(f)),
            register_choice: get(b"bbc_sdk_register_choice\0").map(|f| std::mem::transmute(f)),
            log: get(b"bbc_sdk_log\0").map(|f| std::mem::transmute(f)),
        }
    });

    fns.register_switch.is_some() && fns.register_choice.is_some()
}

pub fn has_mod_settings_sdk() -> bool {
    SDK.get()
        .is_some_and(|s| s.register_switch.is_some() && s.register_choice.is_some())
}

#[allow(dead_code)]
pub fn set_dynamic_label(hash: u32, text: &str) {
    if let Some(f) = SDK.get().and_then(|s| s.set_label) {
        unsafe { f(hash, text.as_ptr(), text.len()) };
    }
}

pub fn register_switch(
    group: &'static str,
    key: &'static str,
    label: &'static str,
    help: &'static str,
    get: extern "C" fn() -> bool,
    set: extern "C" fn(bool),
) {
    let Some(f) = SDK.get().and_then(|s| s.register_switch) else {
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
    unsafe { f(g.as_ptr(), k.as_ptr(), l.as_ptr(), h.as_ptr(), get, set) };
}

pub fn register_choice(
    group: &'static str,
    key: &'static str,
    label: &'static str,
    help: &'static str,
    values: CValuesFn,
    get: extern "C" fn() -> usize,
    set: extern "C" fn(usize),
) {
    let Some(f) = SDK.get().and_then(|s| s.register_choice) else {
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
    unsafe { f(g.as_ptr(), k.as_ptr(), l.as_ptr(), h.as_ptr(), values, get, set) };
}

pub fn host_log(msg: &str) {
    tracing::info!("{msg}");
    if let Some(f) = SDK.get().and_then(|s| s.log) {
        unsafe { f(msg.as_ptr(), msg.len()) };
    }
}
