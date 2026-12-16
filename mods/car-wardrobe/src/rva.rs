//! Verified `game_scarlett_master.exe` (1.0.2.1) RVAs, prologues, safe memory readers,
//! exact RAGE 9 packed world coordinate math, joaat hashes, and bounded file logger.

#![allow(dead_code)]

use std::fs::{OpenOptions, create_dir_all};
use std::io::Write;
use std::sync::{Mutex, OnceLock};
use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};
use std::time::Instant;

use windows_sys::Win32::System::Diagnostics::Debug::ReadProcessMemory;
use windows_sys::Win32::System::Threading::GetCurrentProcess;

// =================================================================================================
// Global Base & Logger
// =================================================================================================

pub static BASE: AtomicUsize = AtomicUsize::new(0);
static START_TIME: OnceLock<Instant> = OnceLock::new();
static LOG_FILE: Mutex<Option<std::fs::File>> = Mutex::new(None);
static LOG_LINES: AtomicU32 = AtomicU32::new(0);
const MAX_LOG_LINES: u32 = 4000;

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
        .open("logs\\car-wardrobe.log")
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

// =================================================================================================
// Safe Title Memory Helpers
// =================================================================================================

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
            addr as *const core::ffi::c_void,
            val.as_mut_ptr() as *mut core::ffi::c_void,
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

pub fn check_bytes(addr: usize, expected: &[u8]) -> bool {
    if !is_valid_ptr(addr) || expected.is_empty() || expected.len() > 64 {
        return false;
    }
    let mut buf = [0u8; 64];
    let mut read_bytes = 0usize;
    let ok = unsafe {
        ReadProcessMemory(
            GetCurrentProcess(),
            addr as *const core::ffi::c_void,
            buf.as_mut_ptr() as *mut core::ffi::c_void,
            expected.len(),
            &mut read_bytes,
        )
    };
    ok != 0 && read_bytes == expected.len() && &buf[..expected.len()] == expected
}

// =================================================================================================
// Vector & RAGE 9 Packed World Position Math
// =================================================================================================

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Vec3 {
    pub x: f32,
    pub y: f32,
    pub z: f32,
}

impl Vec3 {
    pub const ZERO: Self = Self { x: 0.0, y: 0.0, z: 0.0 };

    #[inline]
    pub const fn new(x: f32, y: f32, z: f32) -> Self {
        Self { x, y, z }
    }

    #[inline]
    pub fn add(self, o: Self) -> Self {
        Self::new(self.x + o.x, self.y + o.y, self.z + o.z)
    }

    #[inline]
    pub fn sub(self, o: Self) -> Self {
        Self::new(self.x - o.x, self.y - o.y, self.z - o.z)
    }

    #[inline]
    pub fn scale(self, s: f32) -> Self {
        Self::new(self.x * s, self.y * s, self.z * s)
    }

    #[inline]
    pub fn dot(self, o: Self) -> f32 {
        self.x * o.x + self.y * o.y + self.z * o.z
    }

    #[inline]
    pub fn len_sq(self) -> f32 {
        self.dot(self)
    }

    #[inline]
    pub fn dist(self, o: Self) -> f32 {
        self.sub(o).len_sq().sqrt()
    }

    #[inline]
    pub fn dist_2d(self, o: Self) -> f32 {
        let dx = self.x - o.x;
        let dy = self.y - o.y;
        (dx * dx + dy * dy).sqrt()
    }

    #[inline]
    pub fn normalize(self) -> Self {
        let l = self.len_sq().sqrt();
        if l > 1e-6 && l.is_finite() {
            self.scale(1.0 / l)
        } else {
            Self::new(0.0, 1.0, 0.0)
        }
    }

    #[inline]
    pub fn is_finite(self) -> bool {
        self.x.is_finite() && self.y.is_finite() && self.z.is_finite()
    }
}

const SECTOR: f32 = 32.0;

/// Unpacks a 16-byte RAGE 9 entity packed world position (`x + sx*32, y + sy*32, z`).
#[inline]
pub fn unpack_world_pos(raw: [u32; 4]) -> Vec3 {
    let lx = f32::from_bits(raw[0]);
    let ly = f32::from_bits(raw[1]);
    let z = f32::from_bits(raw[2]);
    let sx = (raw[3] & 0xFFFF) as i16 as f32;
    let sy = (raw[3] >> 16) as i16 as f32;
    Vec3::new(lx + sx * SECTOR, ly + sy * SECTOR, z)
}

/// Lowercase (case-insensitive) Jenkins one-at-a-time 32-bit hash.
pub const fn joaat32(s: &str) -> u32 {
    let bytes = s.as_bytes();
    let mut h: u32 = 0;
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        let lo = if b >= b'A' && b <= b'Z' { b + 32 } else { b };
        h = h.wrapping_add(lo as u32);
        h = h.wrapping_add(h << 10);
        h ^= h >> 6;
        i += 1;
    }
    h = h.wrapping_add(h << 3);
    h ^= h >> 11;
    h.wrapping_add(h << 15)
}

// =================================================================================================
// Verified 1.0.2.1 Engine RVAs & Prologues
// =================================================================================================

// --- Script thread & natives lock ---
pub const RVA_UNLOCK: usize = 0x04D9_DAB0;
pub const ENTRY_UNLOCK: &[u8] = &[0x48, 0x8B, 0x01, 0xFF, 0x49, 0x10];
pub const RVA_NATIVES_LOCK: usize = 0x0AAD_44E0;

// --- RAGE 9 Script VM reentrant function invoker, GC allocator, & Anchor48 helpers ---
pub const RVA_VM_INVOKE_FN: usize = 0x03DE_1F10;
pub const ENTRY_VM_INVOKE_FN: &[u8] = &[0x41, 0x57, 0x41, 0x56, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53, 0x48, 0x83];
/// `AllocScriptObject(out_slot: *mut usize, scr_class: usize)` (`0x1407CD470`):
/// allocates a GC-managed script object, writes it to `*out_slot`, and updates the generational GC card table.
pub const RVA_ALLOC_SCRIPT_OBJECT: usize = 0x007C_D470;
pub const ENTRY_ALLOC_SCRIPT_OBJECT: &[u8] = &[0x56, 0x57, 0x53, 0x48, 0x83, 0xEC, 0x30, 0x48, 0x8D, 0x5C, 0x24, 0x28];
/// `IsPedJason(ped: usize) -> u8` (`0x142144BF0`, called by script native `0x4bd10a0`): returns `1` for Jason, `0` for Lucia.
pub const RVA_IS_PED_JASON: usize = 0x0214_4BF0;
pub const ENTRY_IS_PED_JASON: &[u8] = &[0x48, 0x83, 0xEC, 0x28, 0x48, 0x85, 0xC9, 0x74, 0x18, 0x8B, 0x89, 0x9C];
pub const RVA_GET_ROOM_OR_CHAR_HASH: usize = 0x020F_4D80;
pub const ENTRY_GET_ROOM_OR_CHAR_HASH: &[u8] = &[0x56, 0x48, 0x83, 0xEC, 0x20, 0xE8, 0xA6, 0xB5, 0x3B, 0xFE, 0x31, 0xF6];
pub const RVA_GET_ENTITY_HEADING: usize = 0x0208_4FA0;
pub const ENTRY_GET_ENTITY_HEADING: &[u8] = &[0x48, 0x83, 0xEC, 0x28, 0x48, 0x85, 0xC9, 0x74, 0x3D, 0x31, 0xD2, 0xE8];
pub const RVA_GET_PED_CAPSULE_H: usize = 0x05E8_F3A0;
pub const ENTRY_GET_PED_CAPSULE_H: &[u8] = &[0x48, 0x85, 0xC9, 0x0F, 0x85, 0x27, 0x05, 0x95, 0xFA, 0xC5, 0xF8, 0x57];

// --- Player, Ped, Vehicle, Blip pools ---
pub const RVA_PLAYER_PED: usize = 0x0AB5_6E38;
pub const RVA_VEHICLE_POOL: usize = 0x0ABB_E8C8;
pub const RVA_BLIP_POOL: usize = 0x07BC_6828;
pub const BLIP_STYLE_PERSONAL_VEHICLE: u32 = 0xD528_7ECC;
/// `GetPedVehicle(ped_handle: u32) -> CVehicle*` (`0x144DD7510`). Takes `ped_handle` (`[ped + 0x9C]`), NOT `ped*`!
pub const RVA_GET_PED_VEHICLE: usize = 0x04DD_7510;
pub const ENTRY_GET_PED_VEHICLE: &[u8] = &[0x48, 0x83, 0xEC, 0x28, 0xE8, 0x27, 0x00, 0x00, 0x00, 0x48, 0x85, 0xC0];

// --- Native 3D World-Space CUiPrompt (`CWorldPromptManager` / `CPromptSystem`) ---
pub const RVA_PROMPT_SYSTEM_PTR: usize = 0x09E2_5800;
pub const RVA_CONTROL_HASH_MAP: usize = 0x0AB7_7B90;
pub const RVA_RAGE_ALLOC: usize = 0x04F9_7130;
pub const ENTRY_RAGE_ALLOC: &[u8] = &[0xBA, 0x10, 0x00, 0x00, 0x00, 0xE9, 0x36, 0x50, 0xE0, 0xFF];
pub const RVA_UIPROMPT_PARAMS_CTOR: usize = 0x05A7_4910;
pub const ENTRY_UIPROMPT_PARAMS_CTOR: &[u8] = &[0x56, 0x57, 0x48, 0x83, 0xEC, 0x28, 0x31, 0xFF, 0x48, 0xC7];
pub const RVA_UIPROMPT_CTOR: usize = 0x0050_ADA0;
pub const ENTRY_UIPROMPT_CTOR: &[u8] = &[0x41, 0x56, 0x56, 0x57, 0x53, 0x48, 0x83, 0xEC, 0x28, 0x48];
pub const RVA_UIPROMPT_SET_FLAG: usize = 0x0050_8870;
pub const ENTRY_UIPROMPT_SET_FLAG: &[u8] = &[0x41, 0x89, 0xD1, 0x41, 0xC1, 0xE9, 0x06, 0x4A, 0x8B, 0x84];
pub const RVA_UIPROMPT_SET_ENABLED: usize = 0x0050_88F0;
pub const ENTRY_UIPROMPT_SET_ENABLED: &[u8] = &[0xF6, 0x81, 0xC2, 0x00, 0x00, 0x00, 0x20, 0x75, 0x09, 0x48];
pub const RVA_UIPROMPT_SET_ID: usize = 0x0050_8DB0;
pub const ENTRY_UIPROMPT_SET_ID: &[u8] = &[0x48, 0x39, 0x91, 0xD0, 0x0B, 0x00, 0x00, 0x75, 0x01, 0xC3];
pub const RVA_UIPROMPT_ADD_CONTROL: usize = 0x0050_8D50;
pub const ENTRY_UIPROMPT_ADD_CONTROL: &[u8] = &[0xF6, 0x81, 0x7C, 0x0C, 0x00, 0x00, 0x08, 0x75, 0x09, 0x48];
pub const RVA_UIPROMPT_SET_STD_MODE: usize = 0x056C_6780;
pub const ENTRY_UIPROMPT_SET_STD_MODE: &[u8] = &[0x56, 0x57, 0x48, 0x83, 0xEC, 0x28, 0x48, 0x89, 0xCE, 0xB9];
pub const RVA_UIPROMPT_SET_TEXT_CSTR: usize = 0x056C_6710;
pub const ENTRY_UIPROMPT_SET_TEXT_CSTR: &[u8] = &[0x41, 0x56, 0x56, 0x57, 0x53, 0x48, 0x83, 0xEC, 0x28, 0x48];
pub const RVA_UIPROMPT_AFTER_SET_TEXT: usize = 0x0050_AC40;
pub const ENTRY_UIPROMPT_AFTER_SET_TEXT: &[u8] = &[0x56, 0x57, 0x53, 0x48, 0x83, 0xEC, 0x20, 0x48, 0x8D, 0x99];
pub const RVA_UIPROMPT_REGISTER: usize = 0x0050_A080;
pub const ENTRY_UIPROMPT_REGISTER: &[u8] = &[0x41, 0x57, 0x41, 0x56, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53];
pub const RVA_GET_WORLD_PROMPT_MGR: usize = 0x0050_8C80;
pub const ENTRY_GET_WORLD_PROMPT_MGR: &[u8] = &[0x48, 0x8B, 0x05, 0x89, 0xFE, 0xFE, 0x06, 0xC3];
pub const RVA_WORLD_PROMPT_REGISTER: usize = 0x0050_A010;
pub const ENTRY_WORLD_PROMPT_REGISTER: &[u8] = &[0x41, 0x57, 0x41, 0x56, 0x56, 0x57, 0x53, 0x48, 0x83, 0xEC, 0x20];
pub const RVA_WORLD_PROMPT_UPDATE_POS: usize = 0x0050_B590;
pub const ENTRY_WORLD_PROMPT_UPDATE_POS: &[u8] = &[0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53];
pub const RVA_WORLD_PROMPT_ON_CHANGE: usize = 0x027F_5E40;
pub const ENTRY_WORLD_PROMPT_ON_CHANGE: &[u8] = &[0x41, 0x56, 0x56, 0x57, 0x53, 0x48, 0x83, 0xEC];
pub const RVA_UIPROMPT_SET_WORLD_POINT: usize = 0x0050_ACD0;
pub const ENTRY_UIPROMPT_SET_WORLD_POINT: &[u8] = &[0x41, 0x80, 0xC9, 0x02, 0x44, 0x88, 0x49, 0x20, 0x89, 0x51, 0x24];
pub const RVA_CONTROL_HASH_TO_INPUT: usize = 0x00B1_B050;
pub const ENTRY_CONTROL_HASH_TO_INPUT: &[u8] = &[0x41, 0x56, 0x56, 0x57, 0x53, 0x48, 0x83, 0xEC, 0x28, 0x48];

// =================================================================================================
// Entity Helpers
// =================================================================================================

#[inline]
pub fn player_ped() -> Option<usize> {
    let b = base();
    if b == 0 {
        return None;
    }
    rd::<usize>(b + RVA_PLAYER_PED).filter(|&p| is_valid_ptr(p))
}

#[inline]
pub fn entity_world_pos(ent: usize) -> Option<Vec3> {
    if !is_valid_ptr(ent) {
        return None;
    }
    let raw = rd::<[u32; 4]>(ent + 0x70)?;
    let p = unpack_world_pos(raw);
    p.is_finite().then_some(p)
}

#[inline]
pub fn entity_axes(ent: usize) -> Option<(Vec3, Vec3, Vec3)> {
    if !is_valid_ptr(ent) {
        return None;
    }
    let r = rd::<[f32; 3]>(ent + 0x40)?;
    let f = rd::<[f32; 3]>(ent + 0x50)?;
    let u = rd::<[f32; 3]>(ent + 0x60)?;
    let right = Vec3::new(r[0], r[1], r[2]);
    let fwd = Vec3::new(f[0], f[1], f[2]);
    let up = Vec3::new(u[0], u[1], u[2]);
    if right.is_finite() && fwd.is_finite() && up.is_finite() && fwd.len_sq() > 0.25 {
        Some((right.normalize(), fwd.normalize(), up.normalize()))
    } else {
        None
    }
}

/// Calls the game's `GetPedVehicle(ped_handle: u32) -> CVehicle*` (`0x144DD7510`).
pub fn ped_current_vehicle(ped: usize) -> usize {
    let b = base();
    if b == 0 || !is_valid_ptr(ped) {
        return 0;
    }
    let Some(handle) = rd::<u32>(ped + 0x9C) else {
        return 0;
    };
    if (handle & 0x3E_0000) != 0x6_0000 {
        return 0;
    }
    let f: unsafe extern "win64" fn(u32) -> usize = unsafe { core::mem::transmute(b + RVA_GET_PED_VEHICLE) };
    let veh = unsafe { f(handle) };
    if is_valid_ptr(veh) { veh } else { 0 }
}
