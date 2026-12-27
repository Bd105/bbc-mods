//! Standalone universal BBC Mods DLL (`bbc_mods.dll`) containing the released public mods:
//! Mod Settings (`bbc-mods`), Classic Mode (`classic-mode`), and First Person (`first-person`).
//!
//! Loaded automatically by `xinput1_4.dll` right before the title's entry point executes — works
//! unmodified across LARP v1.2.2, v1.2.3, v1.2.4, v1.2.5+, NVIDIA and AMD, without ever
//! recompiling or replacing `larp.exe`.

pub(crate) mod larp_loader;
mod self_bootstrap;

// A switch change during gameplay only affects the next launch.
static HOOK_NEXT: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);
static HOOK_START: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
#[unsafe(no_mangle)]
pub extern "C" fn bbc_sdk_hook_enabled_v1() -> bool {
    HOOK_START.get().copied().unwrap_or(false)
}
#[unsafe(no_mangle)]
pub extern "C" fn bbc_sdk_renderer_v1(cb:Option<intimacy::bbc_video::Frame>)->i32{
    intimacy::bbc_video::connect(cb) as i32
}
#[unsafe(no_mangle)]
pub extern "C" fn bbc_sdk_map_events_v1(f:Option<extern "C" fn(u32,u32)->i32>)->i32 {
    intimacy::map_events(f) as i32
}
#[unsafe(no_mangle)]
pub extern "C" fn bbc_sdk_stream_v1(callback:Option<intimacy::texture_stream::Lookup>)->i32 {
    intimacy::connect_textures(callback) as i32
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bbc_sdk_pose_v1(op:u32, ped:usize, owner:u64, channel:u32,
        rows:*const intimacy::bbc_pose::Row, count:u32)->i32 {
    unsafe { intimacy::bbc_pose::update(op,ped,owner,channel,rows,count) }
}
#[unsafe(no_mangle)]
pub extern "C" fn bbc_sdk_pose_pass_v1(listener:Option<intimacy::pose_event::Listener>)->Option<intimacy::pose_event::Evaluate> {
    intimacy::pose_event::register(listener)
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bbc_sdk_notice_v1(op:u32,token:u32,data:*const u8)->i32 {
    unsafe { intimacy::sdk_notice(op,token,data) }
}
#[unsafe(no_mangle)]
pub extern "C" fn bbc_sdk_pause_v1(op:u32,slot:u32,generation:u32)->i32 {
    bbc_mods::pause_entries::pause_request(op,slot,generation)
}
#[unsafe(no_mangle)]
pub extern "C" fn bbc_sdk_tile_v1(op:u32,id:u32,icon:u64)->i32 {intimacy::client_tile(op,id,icon)}
#[unsafe(no_mangle)]
pub extern "C" fn bbc_sdk_phone_v1(op:u32,arg:u32)->i32 { intimacy::phone_request(op,arg) }
#[unsafe(no_mangle)]
pub extern "C" fn bbc_sdk_frame_release_v1(f:Option<bbc_mods::frame::ReleaseFn>)->bool {
    bbc_mods::frame::ready() && f.is_some_and(bbc_mods::frame::register_release)
}
#[cfg(test)]
mod wardrobe_test;

/// ABI extension for resident add-ons. Calls are serialized on the active script frame.
#[unsafe(no_mangle)]
pub extern "C" fn bbc_sdk_script_frame_v1(f: Option<bbc_mods::frame::Callback>) -> i32 {
    if !bbc_mods::frame::ready() { return -2; }
    if f.is_some_and(bbc_mods::frame::subscribe) { 0 } else { -1 }
}

use std::ffi::{CStr, c_char};
use std::fs::OpenOptions;
use std::path::PathBuf;
use std::sync::Once;
use std::sync::atomic::{AtomicUsize, Ordering};

static INIT_ONCE: Once = Once::new();

fn detour_bridge(
    target: usize,
    entry: &[u8],
    rip_rel: &[usize],
    hook: usize,
    original: &AtomicUsize,
) -> Result<(), String> {
    // SAFETY: called before the title starts executing.
    unsafe { larp_loader::detour(target, entry, rip_rel, hook, original) }
}

fn call_site_bridge(target: usize, old: &[u8; 5], hook: usize) -> Result<(), String> {
    // SAFETY: called before the title starts executing.
    unsafe { larp_loader::call_site(target, old, hook) }
}

// ---------------------------------------------------------------------------------------------
// Stable C-ABI Plugin SDK exported by `bbc_mods.dll` for drop-in `mods/*.dll` plugins

fn leak_cstr(p: *const c_char) -> Option<&'static str> {
    if p.is_null() {
        return None;
    }
    let s = unsafe { CStr::from_ptr(p) }.to_str().ok()?;
    Some(Box::leak(s.to_owned().into_boxed_str()))
}

/// Returns the BBC Mods C-ABI SDK version (`1`).
#[unsafe(no_mangle)]
pub extern "C" fn bbc_sdk_version() -> u32 {
    1
}

/// Places a 5-byte trampoline detour via `bbc_mods.dll`'s shared executable trampoline pool.
/// Returns `0` on success, non-zero on error.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bbc_sdk_detour(
    target: usize,
    entry_ptr: *const u8,
    entry_len: usize,
    rip_rel_ptr: *const usize,
    rip_rel_len: usize,
    hook: usize,
    original_out: *mut usize,
) -> i32 {
    if target == 0 || entry_ptr.is_null() || entry_len < 5 || hook == 0 || original_out.is_null() {
        return -1;
    }
    let entry = unsafe { std::slice::from_raw_parts(entry_ptr, entry_len) };
    let rip_rel = if rip_rel_ptr.is_null() || rip_rel_len == 0 {
        &[][..]
    } else {
        unsafe { std::slice::from_raw_parts(rip_rel_ptr, rip_rel_len) }
    };
    let tmp = AtomicUsize::new(0);
    match unsafe { larp_loader::detour(target, entry, rip_rel, hook, &tmp) } {
        Ok(()) => {
            unsafe { original_out.write(tmp.load(Ordering::Acquire)) };
            0
        }
        Err(e) => {
            tracing::warn!("bbc_sdk_detour({target:#x}) failed: {e}");
            -2
        }
    }
}

/// Registers or updates a dynamic UTF-8 UI text label served by the game's text lookup hook.
/// Pass `utf8_ptr = NULL` to clear the label.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bbc_sdk_set_dynamic_label(hash: u32, utf8_ptr: *const u8, utf8_len: usize) {
    if utf8_ptr.is_null() {
        bbc_mods::pause_entries::set_dynamic_label(hash, None);
        return;
    }
    let bytes = unsafe { std::slice::from_raw_parts(utf8_ptr, utf8_len) };
    if let Ok(s) = std::str::from_utf8(bytes) {
        bbc_mods::pause_entries::set_dynamic_label(hash, Some(s));
    }
}

/// Registers a boolean on/off switch in Pause Menu > Mod Settings (persisted in `mods.ini`).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bbc_sdk_register_switch(
    group: *const c_char,
    key: *const c_char,
    label: *const c_char,
    help: *const c_char,
    get: extern "C" fn() -> bool,
    set: extern "C" fn(bool),
) {
    let (Some(group), Some(key), Some(label), Some(help)) =
        (leak_cstr(group), leak_cstr(key), leak_cstr(label), leak_cstr(help))
    else {
        return;
    };
    bbc_mods::switches::register_c_switch(group, key, label, help, get, set);
}

/// Registers a multi-value selector row in Pause Menu > Mod Settings.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bbc_sdk_register_choice(
    group: *const c_char,
    key: *const c_char,
    label: *const c_char,
    help: *const c_char,
    values: bbc_mods::switches::CValuesFn,
    get: extern "C" fn() -> usize,
    set: extern "C" fn(usize),
) {
    let (Some(group), Some(key), Some(label), Some(help)) =
        (leak_cstr(group), leak_cstr(key), leak_cstr(label), leak_cstr(help))
    else {
        return;
    };
    bbc_mods::switches::register_c_choice(group, key, label, help, values, get, set);
}

/// 0 = default (use game language for radio), 1 = Simplified Chinese, 2 = English.
#[unsafe(no_mangle)]
pub extern "C" fn bbc_sdk_ui_language() -> u8 {
    bbc_mods::lang::mode()
}

/// Copy a translated UTF-8 label into caller-owned storage. A zero result means
/// use the original input. A result over capacity is a size query, with no write.
///
/// # Safety
/// Input must be readable for len bytes. A non-null output must be writable
/// for capacity bytes. Input and output must not overlap.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bbc_sdk_translate_utf8(
    input: *const u8, len: usize, output: *mut u8, capacity: usize,
) -> usize {
    if input.is_null() || len == 0 || len > isize::MAX as usize || !bbc_mods::lang::is_zh() {
        return 0;
    }
    let Ok(original) = std::str::from_utf8(unsafe { std::slice::from_raw_parts(input, len) }) else {
        return 0;
    };
    let text = bbc_mods::lang::tr(original);
    unsafe { copy_translation(original, &text, output, capacity) }
}

// Same output buffer requirements as bbc_sdk_translate_utf8.
unsafe fn copy_translation(original: &str, text: &str, output: *mut u8, capacity: usize) -> usize {
    if text == original {
        return 0;
    }
    if !output.is_null() && text.len() <= capacity {
        unsafe { std::ptr::copy_nonoverlapping(text.as_ptr(), output, text.len()) };
    }
    text.len()
}

#[test]
fn translation_buffer_does_not_write_partial_utf8_or_overrun() {
    let label = "模组设置";
    let n = label.len();
    let mut buf = vec![0xffu8; n + 1];
    unsafe {
        assert_eq!(copy_translation("Mods", "Mods", buf.as_mut_ptr(), n), 0);
        assert_eq!(copy_translation("Mods", label, std::ptr::null_mut(), 0), n);
        assert_eq!(copy_translation("Mods", label, buf.as_mut_ptr(), n - 1), n);
        assert!(buf.iter().all(|&b| b == 0xff));
        assert_eq!(copy_translation("Mods", label, buf.as_mut_ptr(), n), n);
    }
    assert_eq!(&buf[..n], label.as_bytes());
    assert_eq!(buf[n], 0xff);
}

/// Registers a numeric slider in Pause Menu > Mod Settings (persisted in `mods.ini`).
#[allow(clippy::too_many_arguments)]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bbc_sdk_register_slider(
    group: *const c_char,
    key: *const c_char,
    label: *const c_char,
    help: *const c_char,
    min: i32,
    max: i32,
    step: i32,
    suffix: *const c_char,
    has_legacy_on: bool,
    legacy_on: i32,
    get: extern "C" fn() -> i32,
    set: extern "C" fn(i32),
) {
    let (Some(group), Some(key), Some(label), Some(help), Some(suffix)) = (
        leak_cstr(group),
        leak_cstr(key),
        leak_cstr(label),
        leak_cstr(help),
        leak_cstr(suffix),
    ) else {
        return;
    };
    let legacy_on = has_legacy_on.then_some(legacy_on);
    bbc_mods::switches::register_c_slider(
        group, key, label, help, min, max, step, suffix, legacy_on, get, set,
    );
}

/// Registers a keyboard-typed text field in Pause Menu > Mod Settings / Essential Settings.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bbc_sdk_register_text(
    group: *const c_char,
    key: *const c_char,
    label: *const c_char,
    help: *const c_char,
    max_len: usize,
    get: extern "C" fn(*mut u8, usize) -> usize,
    set: extern "C" fn(*const u8, usize),
) {
    let (Some(group), Some(key), Some(label), Some(help)) =
        (leak_cstr(group), leak_cstr(key), leak_cstr(label), leak_cstr(help))
    else {
        return;
    };
    bbc_mods::switches::register_c_text(group, key, label, help, max_len, get, set);
}

/// Marks a tab group as belonging on Pause Menu > Essential Settings instead of Mod Settings.
/// Groups containing any `essentials.*` key are already routed there automatically.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bbc_sdk_register_essential_group(group: *const c_char) {
    let Some(group) = leak_cstr(group) else {
        return;
    };
    bbc_mods::switches::register_essential_group(group);
}

/// Sets a tab group's sort priority (lower numbers appear earlier; default `0`).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bbc_sdk_set_group_order(group: *const c_char, priority: i32) {
    let Some(group) = leak_cstr(group) else {
        return;
    };
    bbc_mods::switches::set_group_order(group, priority);
}

/// Places `group` directly after `anchor` in its screen's tab bar (works even if `anchor` registers later).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bbc_sdk_place_group_after(group: *const c_char, anchor: *const c_char) {
    let (Some(group), Some(anchor)) = (leak_cstr(group), leak_cstr(anchor)) else {
        return;
    };
    bbc_mods::switches::place_group_after(group, anchor);
}

/// Places `group` directly before `anchor` in its screen's tab bar (works even if `anchor` registers later).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bbc_sdk_place_group_before(group: *const c_char, anchor: *const c_char) {
    let (Some(group), Some(anchor)) = (leak_cstr(group), leak_cstr(anchor)) else {
        return;
    };
    bbc_mods::switches::place_group_before(group, anchor);
}

/// Assigns a settings row (switch, choice, slider, or text field) to a named sub-section inside its tab.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bbc_sdk_set_row_section(key: *const c_char, section: *const c_char) {
    let (Some(key), Some(section)) = (leak_cstr(key), leak_cstr(section)) else {
        return;
    };
    bbc_mods::switches::set_row_section(key, section);
}

/// Logs an info line from a plugin DLL into `logs/bbc-mods.log`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bbc_sdk_log(utf8_ptr: *const u8, utf8_len: usize) {
    if utf8_ptr.is_null() || utf8_len == 0 {
        return;
    }
    let bytes = unsafe { std::slice::from_raw_parts(utf8_ptr, utf8_len) };
    if let Ok(s) = std::str::from_utf8(bytes) {
        tracing::info!("{s}");
    }
}

fn init_logging() {
    let log_dir = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(PathBuf::from))
        .map(|d| {
            if d.file_name().is_some_and(|n| n.eq_ignore_ascii_case("bin")) {
                d.parent().map(PathBuf::from).unwrap_or(d)
            } else {
                d
            }
        })
        .unwrap_or_else(|| PathBuf::from("."))
        .join("logs");
    let _ = std::fs::create_dir_all(&log_dir);
    let log_path = log_dir.join("bbc-mods.log");
    if let Ok(file) = OpenOptions::new().create(true).write(true).truncate(true).open(&log_path) {
        let _ = tracing_subscriber::fmt()
            .with_ansi(false)
            .with_target(false)
            .with_writer(std::sync::Mutex::new(file))
            .try_init();
    }
}

/// Entry point called by `xinput1_4.dll` (or a future native LARP plugin loader) on the title
/// main thread right before the title executes its first instruction.
#[unsafe(no_mangle)]
pub extern "C" fn bbc_mod_init(base: usize, tls_index: u32) {
    INIT_ONCE.call_once(|| {
        init_logging();
        tracing::info!(
            "bbc_mods.dll v{} initializing (base={base:#x}, tls_index={tls_index})",
            env!("CARGO_PKG_VERSION")
        );
        bbc_mods::host::set_detour(detour_bridge);
        bbc_mods::host::set_call_site(call_site_bridge);
        bbc_mods::host::set_title_tls_index(tls_index);
        bbc_mods::switches::register(bbc_mods::switches::Switch {
            group: "BBCVIHook",
            key: "bbcvi_hook.enabled",
            label: "Enable BBCVIHook on launch",
            help: "Load third-party scripts on the next game start. Only use trusted mods.",
            get: || HOOK_NEXT.load(std::sync::atomic::Ordering::Acquire),
            set: |on| HOOK_NEXT.store(on, std::sync::atomic::Ordering::Release),
        });
        let _ = HOOK_START.set(HOOK_NEXT.load(std::sync::atomic::Ordering::Acquire));
        undress_wardrobe::install(base);
        classic_mode::install(base);
        first_person::install(base);
        intimacy::install(base);
        bbc_mods::pause_entries::install(base);
        tracing::info!("bbc_mods.dll: all released mods installed cleanly");
    });
}

/// Synchronous component handoff from Body Studio.
#[unsafe(no_mangle)]
pub extern "C" fn visf_contact_drawable_v1(handler:usize,category:u32,item:u32,drawable:usize) {
    intimacy::receive_drawable(handler,category,item,drawable);
}
