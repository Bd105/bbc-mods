//! Native in-game bottom-right `CUiPrompt` in-emote HUD (`CPromptSystem` `0x09E2_5800`).
//!
//! Uses disjoint unique IDs (`0xBEBE_8201..=0xBEBE_8203`) so it coexists cleanly with VISF
//! (`0xBEBE_5201..0xBEBE_520A`) and all vanilla GTA 6 prompts, displaying native Keyboard, Xbox,
//! and PlayStation DualSense glyphs automatically!

use std::ffi::CString;
use std::sync::Mutex;

use crate::rva::{base, check_bytes_or_hooked, is_valid_ptr, rd};
use crate::sdk;

const RVA_PROMPT_SYSTEM_PTR: usize = 0x09E2_5800;
const RVA_CONTROL_HASH_MAP: usize = 0x0AB7_7B90;
const RVA_RAGE_ALLOC: usize = 0x04F9_7130;
const ENTRY_RAGE_ALLOC: &[u8] = &[0xBA, 0x10, 0x00, 0x00, 0x00, 0xE9, 0x36, 0x50, 0xE0, 0xFF];
const RVA_UIPROMPT_PARAMS_CTOR: usize = 0x05A7_4910;
const ENTRY_UIPROMPT_PARAMS_CTOR: &[u8] = &[0x56, 0x57, 0x48, 0x83, 0xEC, 0x28, 0x31, 0xFF, 0x48, 0xC7];
const RVA_UIPROMPT_CTOR: usize = 0x0050_ADA0;
const ENTRY_UIPROMPT_CTOR: &[u8] = &[0x41, 0x56, 0x56, 0x57, 0x53, 0x48, 0x83, 0xEC, 0x28, 0x48];
const RVA_UIPROMPT_SET_FLAG: usize = 0x0050_8870;
const ENTRY_UIPROMPT_SET_FLAG: &[u8] = &[0x41, 0x89, 0xD1, 0x41, 0xC1, 0xE9, 0x06, 0x4A, 0x8B, 0x84];
const RVA_UIPROMPT_SET_ENABLED: usize = 0x0050_88F0;
const ENTRY_UIPROMPT_SET_ENABLED: &[u8] = &[0xF6, 0x81, 0xC2, 0x00, 0x00, 0x00, 0x20, 0x75, 0x09, 0x48];
const RVA_UIPROMPT_SET_ID: usize = 0x0050_8DB0;
const ENTRY_UIPROMPT_SET_ID: &[u8] = &[0x48, 0x39, 0x91, 0xD0, 0x0B, 0x00, 0x00, 0x75, 0x01, 0xC3];
const RVA_UIPROMPT_ADD_CONTROL: usize = 0x0050_8D50;
const ENTRY_UIPROMPT_ADD_CONTROL: &[u8] = &[0xF6, 0x81, 0x7C, 0x0C, 0x00, 0x00, 0x08, 0x75, 0x09, 0x48];
const RVA_UIPROMPT_SET_STD_MODE: usize = 0x056C_6780;
const ENTRY_UIPROMPT_SET_STD_MODE: &[u8] = &[0x56, 0x57, 0x48, 0x83, 0xEC, 0x28, 0x48, 0x89, 0xCE, 0xB9];
const RVA_UIPROMPT_SET_TEXT_CSTR: usize = 0x056C_6710;
const ENTRY_UIPROMPT_SET_TEXT_CSTR: &[u8] = &[0x41, 0x56, 0x56, 0x57, 0x53, 0x48, 0x83, 0xEC, 0x28, 0x48];
const RVA_UIPROMPT_AFTER_SET_TEXT: usize = 0x0050_AC40;
const ENTRY_UIPROMPT_AFTER_SET_TEXT: &[u8] = &[0x56, 0x57, 0x53, 0x48, 0x83, 0xEC, 0x20, 0x48, 0x8D, 0x99];
const RVA_UIPROMPT_REGISTER: usize = 0x0050_A080;
const ENTRY_UIPROMPT_REGISTER: &[u8] = &[0x41, 0x57, 0x41, 0x56, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53];
const RVA_CONTROL_HASH_TO_INPUT: usize = 0x00B1_B050;
const ENTRY_CONTROL_HASH_TO_INPUT: &[u8] = &[0x41, 0x56, 0x56, 0x57, 0x53, 0x48, 0x83, 0xEC, 0x28, 0x48];

const UIPROMPT_SIZE: usize = 0xD00;
const UIPROMPT_TEXT_OFF: usize = 0xB50;
const UIPROMPT_DIRTY_OFF: usize = 0x124;
const UIPROMPT_SORT_ORDER_CACHE_OFF: usize = 0xBF8;
const UIPROMPT_EXPLICIT_ORDER_OFF: usize = 0xC00;
const UIPROMPT_USE_EXPLICIT_ORDER_OFF: usize = 0xC04;
const UIPROMPT_MODE_OFF: usize = 0xC40;
const SORT_ORDER_UNSET: i32 = 0x7FFF_FFFF;
const STD_MODE_PRESSED_BITS_OFF: usize = 0x10;
const STD_MODE_PROGRESS_OFF: usize = 0x14;
const FLAG_VISIBLE: u32 = 0;
const FLAG_SCRIPT: u32 = 1;
const FLAG_IGNORE_DISABLED_CONTROL: u32 = 61;

const PROMPT_ID_NEXT: u64 = 0x0000_0000_BEBE_8201;
const PROMPT_ID_MOOD: u64 = 0x0000_0000_BEBE_8202;
const PROMPT_ID_STOP: u64 = 0x0000_0000_BEBE_8203;

const Y_HASHES: &[(&str, u32)] = &[
    ("INPUT_CONTEXT_Y", 0xD51B_784F),
    ("INPUT_PICKUP", 0xE636_0A8E),
    ("INPUT_FRONTEND_Y", 0x7C01_62C0),
];
const X_HASHES: &[(&str, u32)] = &[
    ("INPUT_CONTEXT_X", 0xE3BF_959B),
    ("INPUT_RELOAD", 0xE30C_D707),
    ("INPUT_FRONTEND_X", 0x6DB8_C62F),
];
const B_HASHES: &[(&str, u32)] = &[
    ("INPUT_CONTEXT_B", 0x3B24_C470),
    ("INPUT_FRONTEND_B", 0xECE6_C475),
    ("INPUT_VEH_CIN_CAM", 0xD3D7_6761),
];

#[repr(C, align(16))]
struct AlignedPromptParams {
    bytes: [u8; 0xC0],
}

#[derive(Default)]
struct Slot {
    ptr: usize,
    visible: bool,
    prev_pressed: bool,
    armed_release: bool,
    last_text: String,
}

struct Mgr {
    init_attempted: bool,
    prologues_ok: bool,
    slots: [Slot; 3],
}

impl Mgr {
    const fn new() -> Self {
        Self {
            init_attempted: false,
            prologues_ok: false,
            slots: [
                Slot { ptr: 0, visible: false, prev_pressed: false, armed_release: false, last_text: String::new() },
                Slot { ptr: 0, visible: false, prev_pressed: false, armed_release: false, last_text: String::new() },
                Slot { ptr: 0, visible: false, prev_pressed: false, armed_release: false, last_text: String::new() },
            ],
        }
    }
}

static MGR: Mutex<Mgr> = Mutex::new(Mgr::new());

fn verify_prologues(b: usize) -> bool {
    let checks: &[(&str, usize, &[u8])] = &[
        ("RAGE_ALLOC", RVA_RAGE_ALLOC, ENTRY_RAGE_ALLOC),
        ("UIPROMPT_PARAMS_CTOR", RVA_UIPROMPT_PARAMS_CTOR, ENTRY_UIPROMPT_PARAMS_CTOR),
        ("UIPROMPT_CTOR", RVA_UIPROMPT_CTOR, ENTRY_UIPROMPT_CTOR),
        ("UIPROMPT_SET_FLAG", RVA_UIPROMPT_SET_FLAG, ENTRY_UIPROMPT_SET_FLAG),
        ("UIPROMPT_SET_ENABLED", RVA_UIPROMPT_SET_ENABLED, ENTRY_UIPROMPT_SET_ENABLED),
        ("UIPROMPT_SET_ID", RVA_UIPROMPT_SET_ID, ENTRY_UIPROMPT_SET_ID),
        ("UIPROMPT_ADD_CONTROL", RVA_UIPROMPT_ADD_CONTROL, ENTRY_UIPROMPT_ADD_CONTROL),
        ("UIPROMPT_SET_STD_MODE", RVA_UIPROMPT_SET_STD_MODE, ENTRY_UIPROMPT_SET_STD_MODE),
        ("UIPROMPT_SET_TEXT_CSTR", RVA_UIPROMPT_SET_TEXT_CSTR, ENTRY_UIPROMPT_SET_TEXT_CSTR),
        ("UIPROMPT_AFTER_SET_TEXT", RVA_UIPROMPT_AFTER_SET_TEXT, ENTRY_UIPROMPT_AFTER_SET_TEXT),
        ("UIPROMPT_REGISTER", RVA_UIPROMPT_REGISTER, ENTRY_UIPROMPT_REGISTER),
        ("CONTROL_HASH_TO_INPUT", RVA_CONTROL_HASH_TO_INPUT, ENTRY_CONTROL_HASH_TO_INPUT),
    ];
    for &(name, rva, expected) in checks {
        if !check_bytes_or_hooked(b + rva, expected) {
            sdk::log(&format!("lucia_emotes[prompt]: prologue mismatch at {name}"));
            return false;
        }
    }
    true
}

fn get_prompt_system(b: usize) -> Option<usize> {
    let sys = unsafe { rd::<usize>(b + RVA_PROMPT_SYSTEM_PTR)? };
    if !is_valid_ptr(sys) {
        return None;
    }
    let active = unsafe { rd::<u8>(sys + 0xE8)? };
    (active == 1).then_some(sys)
}

unsafe fn resolve_control_input(b: usize, candidates: &[(&'static str, u32)]) -> Option<(u16, u8)> {
    let lookup: unsafe extern "win64" fn(usize, *mut [u8; 4], u32) =
        unsafe { std::mem::transmute(b + RVA_CONTROL_HASH_TO_INPUT) };
    let map_ptr = b + RVA_CONTROL_HASH_MAP;
    for &(_name, hash) in candidates {
        let mut out = [0u8; 4];
        unsafe { lookup(map_ptr, &mut out, hash) };
        let input_id = u16::from_le_bytes([out[0], out[1]]);
        let input_flag = out[2];
        if input_id != 0 && input_flag != 0 {
            return Some((input_id, input_flag));
        }
    }
    None
}

unsafe fn set_flag(b: usize, prompt: usize, flag_idx: u32, val: bool) {
    let f: unsafe extern "win64" fn(usize, u32, u8) = unsafe { std::mem::transmute(b + RVA_UIPROMPT_SET_FLAG) };
    unsafe { f(prompt, flag_idx, u8::from(val)) };
}

unsafe fn set_enabled(b: usize, prompt: usize, enabled: bool) {
    let f: unsafe extern "win64" fn(usize, u8) = unsafe { std::mem::transmute(b + RVA_UIPROMPT_SET_ENABLED) };
    unsafe { f(prompt, u8::from(enabled)) };
}

unsafe fn set_text(b: usize, prompt: usize, text: &str) {
    let Ok(cs) = CString::new(text.replace('\0', "")) else { return };
    let set_cstr: unsafe extern "win64" fn(usize, *const i8) -> u8 =
        unsafe { std::mem::transmute(b + RVA_UIPROMPT_SET_TEXT_CSTR) };
    let after: unsafe extern "win64" fn(usize, usize) =
        unsafe { std::mem::transmute(b + RVA_UIPROMPT_AFTER_SET_TEXT) };
    let changed = unsafe { set_cstr(prompt + UIPROMPT_TEXT_OFF, cs.as_ptr()) };
    if changed != 0 {
        unsafe {
            let dirty = (prompt + UIPROMPT_DIRTY_OFF) as *mut u8;
            *dirty |= 2;
        }
    }
    unsafe { after(prompt, 0) };
}

unsafe fn create_slot(b: usize, sys: usize, id: u64, cands: &[(&'static str, u32)], label: &str, order: i32) -> usize {
    let Some((input_id, input_flag)) = (unsafe { resolve_control_input(b, cands) }) else {
        return 0;
    };
    let alloc: unsafe extern "win64" fn(usize) -> usize = unsafe { std::mem::transmute(b + RVA_RAGE_ALLOC) };
    let prompt = unsafe { alloc(UIPROMPT_SIZE) };
    if !is_valid_ptr(prompt) {
        return 0;
    }
    let mut params = AlignedPromptParams { bytes: [0u8; 0xC0] };
    let params_ctor: unsafe extern "win64" fn(*mut AlignedPromptParams) -> *mut AlignedPromptParams =
        unsafe { std::mem::transmute(b + RVA_UIPROMPT_PARAMS_CTOR) };
    let prompt_ctor: unsafe extern "win64" fn(usize, *const AlignedPromptParams) -> usize =
        unsafe { std::mem::transmute(b + RVA_UIPROMPT_CTOR) };
    let set_id: unsafe extern "win64" fn(usize, u64) = unsafe { std::mem::transmute(b + RVA_UIPROMPT_SET_ID) };
    let set_std: unsafe extern "win64" fn(usize) = unsafe { std::mem::transmute(b + RVA_UIPROMPT_SET_STD_MODE) };
    let add_ctrl: unsafe extern "win64" fn(usize, u16, u8) -> u32 =
        unsafe { std::mem::transmute(b + RVA_UIPROMPT_ADD_CONTROL) };
    let register: unsafe extern "win64" fn(usize, usize) = unsafe { std::mem::transmute(b + RVA_UIPROMPT_REGISTER) };
    unsafe {
        params_ctor(&mut params);
        prompt_ctor(prompt, &params);
        set_flag(b, prompt, FLAG_VISIBLE, false);
        set_flag(b, prompt, FLAG_SCRIPT, true);
        set_flag(b, prompt, FLAG_IGNORE_DISABLED_CONTROL, true);
        set_id(prompt, id);
        set_std(prompt);
        let _ = add_ctrl(prompt, input_id, input_flag);
        std::ptr::write_volatile((prompt + UIPROMPT_EXPLICIT_ORDER_OFF) as *mut i32, order);
        std::ptr::write_volatile((prompt + UIPROMPT_USE_EXPLICIT_ORDER_OFF) as *mut u8, 1);
        std::ptr::write_volatile((prompt + UIPROMPT_SORT_ORDER_CACHE_OFF) as *mut i32, SORT_ORDER_UNSET);
        set_text(b, prompt, label);
        set_enabled(b, prompt, false);
        register(sys, prompt);
    }
    prompt
}

fn is_pressed_now(prompt: usize) -> bool {
    if !is_valid_ptr(prompt) {
        return false;
    }
    let Some(mode) = (unsafe { rd::<usize>(prompt + UIPROMPT_MODE_OFF) }).filter(|&p| is_valid_ptr(p)) else {
        return false;
    };
    let bits = unsafe { rd::<u8>(mode + STD_MODE_PRESSED_BITS_OFF) }.unwrap_or(0);
    let prog = unsafe { rd::<f32>(mode + STD_MODE_PROGRESS_OFF) }.unwrap_or(0.0);
    (bits & 1) != 0 || prog >= 0.99
}

#[derive(Clone, Copy, Default)]
pub struct PromptEvents {
    pub next_variant: bool,
    pub cycle_mood: bool,
    pub stop_emote: bool,
}

/// Updates visibility/labels of the 3 in-emote prompts and returns rising-edge presses.
/// Caller MUST run on script thread under `RVA_NATIVES_LOCK`.
pub unsafe fn update_locked(
    show_next: bool,
    next_label: &str,
    show_mood: bool,
    mood_label: &str,
    show_stop: bool,
) -> PromptEvents {
    let b = base();
    if b == 0 {
        return PromptEvents::default();
    }
    let Ok(mut mgr) = MGR.lock() else {
        return PromptEvents::default();
    };
    if !mgr.init_attempted {
        let Some(sys) = get_prompt_system(b) else {
            return PromptEvents::default();
        };
        mgr.init_attempted = true;
        mgr.prologues_ok = verify_prologues(b);
        if !mgr.prologues_ok {
            return PromptEvents::default();
        }
        unsafe {
            mgr.slots[0].ptr = create_slot(b, sys, PROMPT_ID_NEXT, Y_HASHES, "Next Emote Move", 0);
            mgr.slots[1].ptr = create_slot(b, sys, PROMPT_ID_MOOD, X_HASHES, "Mood: Flirty Smile", 1);
            mgr.slots[2].ptr = create_slot(b, sys, PROMPT_ID_STOP, B_HASHES, "Stop Emote", 2);
        }
        sdk::log(&format!(
            "lucia_emotes[prompt]: registered 3 native CUiPrompts ({:#x}, {:#x}, {:#x})",
            mgr.slots[0].ptr, mgr.slots[1].ptr, mgr.slots[2].ptr
        ));
    }
    if !mgr.prologues_ok {
        return PromptEvents::default();
    }

    let specs = [
        (show_next, next_label),
        (show_mood, mood_label),
        (show_stop, "Stop Emote"),
    ];
    let mut fired = [false; 3];

    for i in 0..3 {
        let (want_vis, text) = specs[i];
        let s = &mut mgr.slots[i];
        if s.ptr == 0 {
            continue;
        }
        if want_vis != s.visible {
            s.visible = want_vis;
            s.armed_release = false;
            s.prev_pressed = true;
            unsafe {
                set_flag(b, s.ptr, FLAG_VISIBLE, want_vis);
                set_enabled(b, s.ptr, want_vis);
            }
        }
        if want_vis {
            if s.last_text != text {
                s.last_text.clear();
                s.last_text.push_str(text);
                unsafe { set_text(b, s.ptr, text) };
            }
            let down = is_pressed_now(s.ptr);
            if !down {
                s.armed_release = true;
            }
            if s.armed_release && down && !s.prev_pressed {
                fired[i] = true;
            }
            s.prev_pressed = down;
        }
    }

    PromptEvents {
        next_variant: fired[0],
        cycle_mood: fired[1],
        stop_emote: fired[2],
    }
}
