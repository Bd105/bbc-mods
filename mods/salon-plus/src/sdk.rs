//! Dynamic C-ABI bridge to `bbc_mods.dll` (Pause Menu > Mod Settings + host log).

#![allow(dead_code)]

use std::ffi::{CString, c_char};
use std::sync::OnceLock;

use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleA, GetProcAddress};

type FnRegisterSwitch = unsafe extern "C" fn(
    *const c_char,
    *const c_char,
    *const c_char,
    *const c_char,
    extern "C" fn() -> bool,
    extern "C" fn(bool),
);
type FnLog = unsafe extern "C" fn(*const u8, usize);

struct SdkFns {
    register_switch: Option<FnRegisterSwitch>,
    log: Option<FnLog>,
}

static SDK: OnceLock<SdkFns> = OnceLock::new();

pub fn init() -> bool {
    let fns = SDK.get_or_init(|| unsafe {
        let h = GetModuleHandleA(b"bbc_mods.dll\0".as_ptr());
        if h.is_null() {
            return SdkFns {
                register_switch: None,
                log: None,
            };
        }
        let get = |name: &[u8]| GetProcAddress(h, name.as_ptr());
        SdkFns {
            register_switch: get(b"bbc_sdk_register_switch\0").map(|f| std::mem::transmute(f)),
            log: get(b"bbc_sdk_log\0").map(|f| std::mem::transmute(f)),
        }
    });
    fns.register_switch.is_some()
}

pub fn register_switch(
    group: &str,
    key: &str,
    label: &str,
    help: &str,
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

pub fn bbc_log(msg: &str) {
    if let Some(f) = SDK.get().and_then(|s| s.log) {
        unsafe { f(msg.as_ptr(), msg.len()) };
    }
}
