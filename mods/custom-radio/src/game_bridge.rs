//! Verified the Xbox title engine hooks & live audio/ducking state readers (build 1.0.2.1):
//!
//! 1. **Built-in Radio Submix Mute (`0x144EEDE30`, `audMixerSubmix::SetOutputVolumes`)**:
//!    - Mutes ONLY the game's 32 radio submixes (`RadioDjSc_*`, `RadioDSP_*`, `Radio_M_*`, `Radio_S_*`)
//!      while a custom or Spotify station is playing — engine, sirens, voices, phone calls, and SFX stay
//!      100% untouched.
//!
//! 2. **Live the Xbox title Radio Volume Slider + Dynamic Mixer Ducking (Lucia phone calls, dialogue, cutscenes)**:
//!    - **In-Game Audio Settings Sliders (`0x1453a58c0`)**:
//!        - `base + 0x09F1_5E94 + 1 * 4`: `u32` Music / Radio Volume slider (`0..10`)
//!        - `base + 0x09F1_5EAC`: `u32` Master Volume slider (`0..10`)
//!        - Linear scale: `(slider[1] * master) * 0.01` -> `[0.0, 1.0]`.
//!    - **Live Resolved `audCategory` Tree (`g_ResolvedCategories`, `base + 0x09F1_48E8`, stride `0x70`)**:
//!        - Updated every audio frame (~187 Hz) by `audCategoryManager::Update` (`0x14043c060`), summing
//!          `BASE` -> `MUSIC` -> `RADIO` + all active **Dynamic Mixer** ducking scenes (phone calls like
//!          Lucia calling, NPC speech/dialogue, cutscenes, pause menu, weapon wheel, underwater, etc.)!
//!        - `g_RadioMusicCat = *(usize*)(base + 0x0759_4928)` (hash `0x3c496eed`, read directly by
//!          the Xbox title at `0x1405dc0b8..0x1405dc0df`).
//!        - `g_RadioCat`: looked up by `JOAAT("radio") = 0x6e24e5b7` in `g_CategoryTable` (`base + 0x0AA2_82F8`,
//!          count `base + 0x0AA2_82EC`, stride `16` bytes `{ audCategory* ptr, u32 hash }`).
//!        - `g_RadioExtraCat = *(usize*)(base + 0x0759_4930)` (hash `0xa6a84701`).
//!        - Each category's index is `*(i16*)(cat + 0x10A)`; its live resolved attenuation in dB is
//!          `*(f32*)(g_ResolvedCategories + idx * 0x70)` -> linear `10^(db / 20)`.
//!
//! 3. **Game State Readers**:
//!    - Pause flags (`0x0984_8C01`, `0x0ABB_E2E0`, `0x0ABB_E2E1`, `0x0744_6278`),
//!    - Cutscene detector (`0x098C_14E8 != 0x099F_ECE8`),
//!    - In-Vehicle detector (`PLAYER_PED` `0x0AB5_6E38` + `GetVehiclePedIsIn` `0x04DD_7510`),
//!    - Active game radio station (`g_RadioStationManager` `0x0AB5_CDF8` + `0x0012_7200`).

use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU8, AtomicU32, AtomicUsize, Ordering};

use crate::sdk::{self, read};

// Verified RVAs (from preferred base 0x140000000).
const RVA_SET_OUTPUT_VOLUMES: usize = 0x04EE_DE30;
const ENTRY_SET_OUTPUT_VOLUMES: &[u8] = &[
    0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54,
    0x56, 0x57, 0x55, 0x53, 0x48, 0x83, 0xEC, 0x38,
];

const RVA_AUDIO_MIXER: usize = 0x0A92_4088;
const RVA_RADIO_AUDIO_ENTITY: usize = 0x0AA2_82E0;
const RADIO_SUBMIX_START_OFF: usize = 0xBEC8;
const RADIO_SUBMIX_COUNT: usize = 32;
const SUBMIX_STRIDE: usize = 0x820;

// Audio Settings Sliders (verified at `0x1453a58c0`, called with `ecx=1` inside `audRadioStation::Update` `0x1450e59c9`).
const RVA_AUDIO_SLIDER_RADIO: usize = 0x09F1_5E98; // index 1 = Music / Radio slider (0..10)
const RVA_AUDIO_SLIDER_MASTER: usize = 0x09F1_5EAC; // Master volume slider (0..10)

// Verified `audCategory::Update` (`0x14043C040`) layout:
//   `cat + 0x00`: f32 static XML base volume (e.g. -9.0 dB for radio, -10.0 dB for music -> -19.0 dB always!)
//   `cat + 0x70`: f32 LIVE Dynamic Mixer patch delta (0.0 dB normal driving; dips ONLY on Lucia phone calls,
//                 NPC dialogue, cutscenes, weapon wheel, etc.!)
//   `cat + 0x108`: i16 parent category index (`-1` if root)
//   `cat + 0x10A`: i16 own category index
//   `cat + 0x13C`: u8 flags (bit 0 = ignore parent volume)
const RVA_CAT_TABLE_COUNT: usize = 0x0AA2_82EC;
const RVA_CAT_TABLE_PTR: usize = 0x0AA2_82F8;
const RVA_RADIO_MUSIC_CAT_PTR: usize = 0x0759_4928; // audCategory* (0x3c496eed)
const RVA_RADIO_EXTRA_CAT_PTR: usize = 0x0759_4930; // audCategory* (0xa6a84701)
const HASH_CAT_RADIO: u32 = 0x6E24_E5B7; // JOAAT("radio")
const HASH_CAT_MUSIC: u32 = 0xC946_49CC; // JOAAT("music")
const CAT_STATIC_VOL_OFF: usize = 0x00;
const CAT_DYNAMIC_DELTA_OFF: usize = 0x70;
const CAT_PARENT_IDX_OFF: usize = 0x108;
const CAT_INDEX_OFF: usize = 0x10A;
const CAT_FLAGS_OFF: usize = 0x13C;

const RVA_RADIO_STATION_MGR: usize = 0x0AB5_CDF8;
const RVA_GET_PLAYER_RADIO_STATION: usize = 0x0012_7200;
const ENTRY_GET_PLAYER_RADIO_STATION: &[u8] = &[0x48, 0x83, 0xEC, 0x28, 0xE8];

const RVA_PLAYER_PED: usize = 0x0AB5_6E38;
const RVA_PED_VEHICLE: usize = 0x04DD_7510;
const ENTRY_PED_VEHICLE: &[u8] = &[0x48, 0x83, 0xEC, 0x28, 0xE8, 0x27, 0x00, 0x00, 0x00];

// Native `AUDIO::_IS_ANY_CONVERSATION_PLAYING(bool)` (`0x0FE6A1905D353621` -> `0x144BF5520` -> `0x1421467E0`):
// checks `g_ScriptedConversationMgr` (`0x14AB739C0`) for active phone calls / scripted conversations.
const RVA_SCRIPTED_CONV_MGR: usize = 0x0AB7_39C0;
const RVA_IS_ANY_CONVERSATION_PLAYING: usize = 0x0214_67E0;
const ENTRY_IS_ANY_CONVERSATION_PLAYING: &[u8] = &[
    0x56, 0x57, 0x48, 0x83, 0xEC, 0x28, 0x89, 0xC8, 0x48, 0x8B, 0x0D, 0xD1, 0xD1, 0xA2, 0x08,
];

const RVA_UI_FRONTEND_ACTIVE: usize = 0x0984_8C01;
const RVA_USER_PAUSE: usize = 0x0ABB_E2E0;
const RVA_MENU_PAUSE: usize = 0x0ABB_E2E1;

// Verified 1.0.2.1 `ioPad` array for DualSense / PlayStation HID input (matches intimacy & essentials).
const RVA_IOPAD0: usize = 0x09AB_1CE0;
const IOPAD_STRIDE: usize = 0x4B0;
const PAD_CONNECTED_OFF: usize = 0x045C;
const PAD_CUR_BUTTONS_OFF: usize = 0x30;
const PAD_LEFT_TRIGGER_OFF: usize = 0x48;
const PAD_RIGHT_TRIGGER_OFF: usize = 0x4C;
const PAD_BUTTONS_OFF: usize = 0x4A8;

/// Translates the title's `ioPad` button bitmask (`[pad + 0x4A8] | [pad + 0x30]`) into XInput `wButtons`.
#[inline]
pub fn translate_iopad_buttons(bits: u32) -> u16 {
    let mut out = 0u16;
    if bits & (1 << 2) != 0 { out |= 0x0100; } // LB / L1
    if bits & (1 << 3) != 0 { out |= 0x0200; } // RB / R1
    if bits & (1 << 4) != 0 { out |= 0x8000; } // Y / Triangle
    if bits & (1 << 5) != 0 { out |= 0x2000; } // B / Circle
    if bits & (1 << 6) != 0 { out |= 0x1000; } // A / Cross
    if bits & (1 << 7) != 0 { out |= 0x4000; } // X / Square
    if bits & (1 << 8) != 0 { out |= 0x0020; } // Back
    if bits & (1 << 9) != 0 { out |= 0x0040; } // L3
    if bits & (1 << 10) != 0 { out |= 0x0080; } // R3
    if bits & (1 << 11) != 0 { out |= 0x0010; } // Start
    if bits & (1 << 12) != 0 { out |= 0x0001; } // D-Pad Up
    if bits & (1 << 13) != 0 { out |= 0x0008; } // D-Pad Right
    if bits & (1 << 14) != 0 { out |= 0x0002; } // D-Pad Down
    if bits & (1 << 15) != 0 { out |= 0x0004; } // D-Pad Left
    out
}

/// Reads live DualSense / PlayStation `ioPad[0..4]` buttons + L2/R2 triggers via RPM-safe reads.
/// Returns `Some((xinput_buttons, lt_u8, rt_u8))` when at least one `ioPad` reports connected.
pub fn read_iopad_buttons_and_triggers() -> Option<(u16, u8, u8)> {
    let base = BASE.load(Ordering::Acquire);
    if base == 0 {
        return None;
    }
    let mut any_connected = false;
    let mut btns = 0u16;
    let mut lt_max = 0u8;
    let mut rt_max = 0u8;
    for idx in 0..4usize {
        let pad = base + RVA_IOPAD0 + idx * IOPAD_STRIDE;
        if read::<u8>(pad + PAD_CONNECTED_OFF).unwrap_or(0) == 0 {
            continue;
        }
        any_connected = true;
        let raw_4a8 = read::<u32>(pad + PAD_BUTTONS_OFF).unwrap_or(0);
        let raw_30 = read::<u32>(pad + PAD_CUR_BUTTONS_OFF).unwrap_or(0);
        btns |= translate_iopad_buttons(raw_4a8 | raw_30);
        let lt_f = read::<f32>(pad + PAD_LEFT_TRIGGER_OFF).unwrap_or(0.0);
        let rt_f = read::<f32>(pad + PAD_RIGHT_TRIGGER_OFF).unwrap_or(0.0);
        if lt_f.is_finite() {
            let c = lt_f.clamp(0.0, 1.0);
            let v = if c < 0.02 { 0 } else { (c * 255.0).round() as u8 };
            lt_max = lt_max.max(v);
        }
        if rt_f.is_finite() {
            let c = rt_f.clamp(0.0, 1.0);
            let v = if c < 0.02 { 0 } else { (c * 255.0).round() as u8 };
            rt_max = rt_max.max(v);
        }
    }
    any_connected.then_some((btns, lt_max, rt_max))
}
const RVA_SYS_PAUSE: usize = 0x0744_6278;
const RVA_CAM_GAMEPLAY_DIRECTOR: usize = 0x099F_ECE8;
const RVA_CAM_DOMINANT_DIRECTOR: usize = 0x098C_14E8;

static BASE: AtomicUsize = AtomicUsize::new(0);
static ORIG_SET_OUTPUT_VOLUMES: AtomicUsize = AtomicUsize::new(0);
static HAVE_PED_VEHICLE: AtomicBool = AtomicBool::new(false);
static HAVE_GET_RADIO_STATION: AtomicBool = AtomicBool::new(false);
static HAVE_IS_ANY_CONVERSATION_PLAYING: AtomicBool = AtomicBool::new(false);
static LAST_LOGGED_CONVERSATION: AtomicBool = AtomicBool::new(false);

static MUTE_GAME_RADIO: AtomicBool = AtomicBool::new(false);

static GAME_STATE_BITS: AtomicU8 = AtomicU8::new(0);
static LIVE_PAUSED: AtomicBool = AtomicBool::new(false);
static LIVE_PAUSED_READY: AtomicBool = AtomicBool::new(false);
static LAST_LOGGED_PAUSED: AtomicBool = AtomicBool::new(false);
static LAST_GAME_STATION_PTR: AtomicUsize = AtomicUsize::new(0);
static GAME_RADIO_SLIDER_BITS: AtomicU32 = AtomicU32::new(1.0_f32.to_bits());
static GAME_DYNAMIC_DUCK_BITS: AtomicU32 = AtomicU32::new(1.0_f32.to_bits());

/// Cached ancestor chain of `audCategory*` pointers starting at `JOAAT("radio")` up to root (`BASE`).
static RADIO_CAT_CHAIN: OnceLock<Vec<usize>> = OnceLock::new();
static LAST_LOGGED_DUCK_TENTHS: AtomicI32 = AtomicI32::new(-9999);

const BIT_IN_VEHICLE: u8 = 1 << 0;
const BIT_PAUSED: u8 = 1 << 1;
const BIT_CUTSCENE: u8 = 1 << 2;
const BIT_PLAYER_READY: u8 = 1 << 3;
const BIT_CONVERSATION: u8 = 1 << 4;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GameSnapshot {
    pub player_ready: bool,
    pub in_vehicle: bool,
    pub paused: bool,
    pub in_cutscene: bool,
    /// Active phone call or scripted conversation (`AUDIO::_IS_ANY_CONVERSATION_PLAYING(false)`).
    pub in_conversation: bool,
    pub game_station_ptr: usize,
    /// User's live Pause Menu > Settings > Audio (Music/Radio × Master) linear gain `[0.0..1.0]`.
    pub game_radio_slider: f32,
    /// Live the Xbox title Dynamic Mixer ducking gain `[0.0..1.0]` (Lucia phone calls, NPC dialogue, cutscenes, etc.).
    pub game_dynamic_duck: f32,
}

#[repr(align(32))]
struct ZeroVol([f32; 16]);
static ZERO_VOL_MATRIX: ZeroVol = ZeroVol([0.0f32; 16]);

pub fn set_mute_game_radio(mute: bool) {
    MUTE_GAME_RADIO.store(mute, Ordering::Release);
}

#[inline]
fn resolve_paused(state_bits: u8, live_ready: bool, live_paused: bool) -> bool {
    if live_ready {
        live_paused
    } else {
        (state_bits & BIT_PAUSED) != 0
    }
}

/// Reads the title's live pause/frontend flags via `ReadProcessMemory`.
/// Safe from background threads so pause detection keeps working even while
/// `bbc_sdk_script_frame_v1` stops dispatching during the Pause Menu
/// (`RVA_GAME_CLOCK_MAIN + 4` freezes when paused).
fn read_live_paused(base: usize) -> bool {
    if base == 0 {
        return false;
    }
    read::<u8>(base + RVA_UI_FRONTEND_ACTIVE).unwrap_or(0) != 0
        || read::<u8>(base + RVA_USER_PAUSE).unwrap_or(0) != 0
        || read::<u8>(base + RVA_MENU_PAUSE).unwrap_or(0) != 0
        || read::<u8>(base + RVA_SYS_PAUSE).unwrap_or(0) != 0
}

/// Polls pause/frontend flags directly from the coordinator thread (~25 Hz, safe via RPM)
/// so Pause Menu entry/exit is observed immediately even when script frames stop advancing.
pub fn poll_pause_state() {
    let base = BASE.load(Ordering::Relaxed);
    if base == 0 {
        return;
    }
    let paused = read_live_paused(base);
    LIVE_PAUSED.store(paused, Ordering::Release);
    LIVE_PAUSED_READY.store(true, Ordering::Release);
    if LAST_LOGGED_PAUSED.swap(paused, Ordering::Relaxed) != paused {
        tracing::info!("custom-radio: menu/game pause -> {paused}");
    }
}

pub fn snapshot() -> GameSnapshot {
    let b = GAME_STATE_BITS.load(Ordering::Acquire);
    GameSnapshot {
        player_ready: (b & BIT_PLAYER_READY) != 0,
        in_vehicle: (b & BIT_IN_VEHICLE) != 0,
        paused: resolve_paused(
            b,
            LIVE_PAUSED_READY.load(Ordering::Acquire),
            LIVE_PAUSED.load(Ordering::Acquire),
        ),
        in_cutscene: (b & BIT_CUTSCENE) != 0,
        in_conversation: (b & BIT_CONVERSATION) != 0,
        game_station_ptr: LAST_GAME_STATION_PTR.load(Ordering::Acquire),
        game_radio_slider: f32::from_bits(GAME_RADIO_SLIDER_BITS.load(Ordering::Relaxed)),
        game_dynamic_duck: f32::from_bits(GAME_DYNAMIC_DUCK_BITS.load(Ordering::Relaxed)),
    }
}

/// Binary-searches `g_CategoryTable` (`0x14520aef0` logic) for an `audCategory*` pointer by JOAAT hash.
fn find_category_ptr(base: usize, target_hash: u32) -> Option<usize> {
    let count = read::<i32>(base + RVA_CAT_TABLE_COUNT).unwrap_or(0);
    if count <= 0 || count > 8192 {
        return None;
    }
    let table = read::<usize>(base + RVA_CAT_TABLE_PTR).filter(|&p| p > 0x10000)?;
    let mut lo: i32 = 0;
    let mut hi: i32 = count - 1;
    while lo <= hi {
        let mid = ((lo as u32 + hi as u32) >> 1) as i32;
        let entry = table + (mid as usize) * 16;
        let h = read::<u32>(entry + 8)?;
        if h < target_hash {
            lo = mid + 1;
        } else if h > target_hash {
            hi = mid - 1;
        } else {
            return read::<usize>(entry).filter(|&p| p > 0x10000);
        }
    }
    None
}

/// Finds an `audCategory*` in `g_CategoryTable` whose `+0x10A` own index equals `target_idx`.
fn find_category_by_index(base: usize, target_idx: i16) -> Option<usize> {
    if target_idx < 0 {
        return None;
    }
    let count = read::<i32>(base + RVA_CAT_TABLE_COUNT).unwrap_or(0);
    if count <= 0 || count > 8192 {
        return None;
    }
    let table = read::<usize>(base + RVA_CAT_TABLE_PTR).filter(|&p| p > 0x10000)?;
    for i in 0..(count as usize) {
        let entry = table + i * 16;
        let Some(cat_ptr) = read::<usize>(entry).filter(|&p| p > 0x10000) else {
            continue;
        };
        if read::<i16>(cat_ptr + CAT_INDEX_OFF) == Some(target_idx) {
            return Some(cat_ptr);
        }
    }
    None
}

/// Builds the ancestor chain `[radio, parent, ..., root]` following `+0x108` (`parent_idx`) and
/// respecting `+0x13C & 1` (ignore parent volume), identical to `audCategory::Update` (`0x14043C040`).
fn build_radio_category_chain(base: usize) -> Option<Vec<usize>> {
    let start = find_category_ptr(base, HASH_CAT_RADIO).or_else(|| find_category_ptr(base, HASH_CAT_MUSIC))?;
    let mut chain = Vec::with_capacity(8);
    let mut cur = start;
    for _ in 0..16 {
        if chain.contains(&cur) {
            break;
        }
        chain.push(cur);
        let flags = read::<u8>(cur + CAT_FLAGS_OFF).unwrap_or(0);
        if flags & 1 != 0 {
            break;
        }
        let parent_idx = read::<i16>(cur + CAT_PARENT_IDX_OFF).unwrap_or(-1);
        if parent_idx < 0 {
            break;
        }
        let Some(parent_ptr) = find_category_by_index(base, parent_idx) else {
            break;
        };
        cur = parent_ptr;
    }
    if chain.is_empty() { None } else { Some(chain) }
}

/// Reads the live Dynamic Mixer patch delta in dB (`*(f32*)(cat + 0x70)`) for a single `audCategory*`.
#[inline]
fn read_cat_dynamic_delta_db(cat_ptr: usize) -> f32 {
    read::<f32>(cat_ptr + CAT_DYNAMIC_DELTA_OFF)
        .filter(|db| db.is_finite() && (-120.0..=12.0).contains(db))
        .unwrap_or(0.0)
}

/// Polls the game's live Audio Settings slider (`0..1`) and Dynamic Mixer radio ducking envelope (`0..1`).
/// Uses ONLY the live Dynamic Mixer deltas (`+0x70`) — never the static `-19 dB` XML base volume (`+0x00`)!
/// Safe to call from any thread (uses `ReadProcessMemory`).
pub fn poll_audio_ducking() {
    let base = BASE.load(Ordering::Relaxed);
    if base == 0 {
        return;
    }

    // 1) Pause Menu > Settings > Audio: Music/Radio slider (0..10) * Master slider (0..10) * 0.01.
    if let (Some(radio_s), Some(master_s)) = (
        read::<u32>(base + RVA_AUDIO_SLIDER_RADIO),
        read::<u32>(base + RVA_AUDIO_SLIDER_MASTER),
    ) && radio_s <= 10
        && master_s <= 10
    {
        if radio_s > 0 || master_s > 0 {
            let lin = ((radio_s as f32) * (master_s as f32) * 0.01).clamp(0.0, 1.0);
            GAME_RADIO_SLIDER_BITS.store(lin.to_bits(), Ordering::Relaxed);
        }
    }

    // 2) Live `audCategory + 0x70` Dynamic Mixer ducking deltas summed along `radio -> music -> ... -> base`.
    let chain = match RADIO_CAT_CHAIN.get() {
        Some(c) => c,
        None => {
            let Some(built) = build_radio_category_chain(base) else {
                return;
            };
            let static_sum: f32 = built
                .iter()
                .map(|&p| read::<f32>(p + CAT_STATIC_VOL_OFF).filter(|v| v.is_finite()).unwrap_or(0.0))
                .sum();
            let dyn_sum: f32 = built.iter().map(|&p| read_cat_dynamic_delta_db(p)).sum();
            tracing::info!(
                "custom-radio audio: resolved radio category chain (depth={}, static_base={static_sum:.1}dB, live_dyn={dyn_sum:.1}dB)",
                built.len()
            );
            let _ = RADIO_CAT_CHAIN.set(built);
            RADIO_CAT_CHAIN.get().unwrap()
        }
    };

    let mut dyn_db: f32 = chain.iter().map(|&p| read_cat_dynamic_delta_db(p)).sum();

    // Also inspect `g_RadioMusicCat` and `g_RadioExtraCat` live dynamic deltas if initialized and not already in chain.
    for ptr_rva in [RVA_RADIO_MUSIC_CAT_PTR, RVA_RADIO_EXTRA_CAT_PTR] {
        if let Some(cat_ptr) = read::<usize>(base + ptr_rva).filter(|&p| p > 0x10000)
            && !chain.contains(&cat_ptr)
        {
            let extra_dyn = read_cat_dynamic_delta_db(cat_ptr);
            if extra_dyn < dyn_db {
                dyn_db = extra_dyn;
            }
        }
    }

    // Clamp to attenuation-only `[..=0.0]` so dynamic boosts never clip our audio.
    let duck_db = dyn_db.min(0.0);
    let lin = if duck_db <= -90.0 {
        0.0
    } else {
        10.0_f32.powf(duck_db / 20.0).clamp(0.0, 1.0)
    };
    GAME_DYNAMIC_DUCK_BITS.store(lin.to_bits(), Ordering::Relaxed);

    // Log notable live ducking transitions (>= 2.0 dB change) for transparent verification.
    let tenths = (duck_db * 10.0).round() as i32;
    let prev = LAST_LOGGED_DUCK_TENTHS.load(Ordering::Relaxed);
    if (tenths - prev).abs() >= 20 {
        LAST_LOGGED_DUCK_TENTHS.store(tenths, Ordering::Relaxed);
        tracing::info!("custom-radio dynamic ducking: {duck_db:.1}dB -> gain={lin:.3}");
    }
}

#[inline]
unsafe fn is_radio_submix(base: usize, src: usize, dst_id: u32) -> bool {
    let ids_ptr = (base + RVA_RADIO_AUDIO_ENTITY + RADIO_SUBMIX_START_OFF) as *const i16;
    if dst_id < 4096 {
        let target = dst_id as i16;
        for i in 0..RADIO_SUBMIX_COUNT {
            let id = unsafe { ids_ptr.add(i).read_volatile() };
            if id >= 0 && id == target {
                return true;
            }
        }
    }
    let mixer = unsafe { ((base + RVA_AUDIO_MIXER) as *const usize).read_volatile() };
    if mixer > 0x10000 {
        let submixes = unsafe { ((mixer + 0x18) as *const usize).read_volatile() };
        let count = unsafe { ((mixer + 0x14) as *const u32).read_volatile() } as usize;
        if submixes > 0x10000 && src >= submixes && count > 0 {
            let delta = src - submixes;
            if delta % SUBMIX_STRIDE == 0 {
                let src_id = delta / SUBMIX_STRIDE;
                if src_id < count && src_id < 4096 {
                    let s16 = src_id as i16;
                    for i in 0..RADIO_SUBMIX_COUNT {
                        let id = unsafe { ids_ptr.add(i).read_volatile() };
                        if id >= 0 && id == s16 {
                            return true;
                        }
                    }
                }
            }
        }
    }
    false
}

unsafe extern "win64" fn hook_set_output_volumes(src: usize, dst_id: u32, flags: u32, vol_matrix: *const f32) {
    type Orig = unsafe extern "win64" fn(usize, u32, u32, *const f32);
    let orig: Orig = unsafe { std::mem::transmute(ORIG_SET_OUTPUT_VOLUMES.load(Ordering::Acquire)) };
    if MUTE_GAME_RADIO.load(Ordering::Relaxed) {
        let base = BASE.load(Ordering::Relaxed);
        if base != 0 && unsafe { is_radio_submix(base, src, dst_id) } {
            unsafe { orig(src, dst_id, flags, ZERO_VOL_MATRIX.0.as_ptr()) };
            return;
        }
    }
    unsafe { orig(src, dst_id, flags, vol_matrix) };
}

pub fn install(base: usize) -> bool {
    BASE.store(base, Ordering::Release);
    let check = |rva: usize, expected: &[u8]| -> bool {
        unsafe { std::slice::from_raw_parts((base + rva) as *const u8, expected.len()) == expected }
    };
    HAVE_PED_VEHICLE.store(check(RVA_PED_VEHICLE, ENTRY_PED_VEHICLE), Ordering::Release);
    HAVE_GET_RADIO_STATION.store(check(RVA_GET_PLAYER_RADIO_STATION, ENTRY_GET_PLAYER_RADIO_STATION), Ordering::Release);
    HAVE_IS_ANY_CONVERSATION_PLAYING.store(
        check(RVA_IS_ANY_CONVERSATION_PLAYING, ENTRY_IS_ANY_CONVERSATION_PLAYING),
        Ordering::Release,
    );

    if !check(RVA_SET_OUTPUT_VOLUMES, ENTRY_SET_OUTPUT_VOLUMES) {
        tracing::warn!("custom-radio: SetOutputVolumes bytes differ at {:#x}; radio mute hook skipped", base + RVA_SET_OUTPUT_VOLUMES);
        return false;
    }
    match unsafe {
        sdk::detour(
            base + RVA_SET_OUTPUT_VOLUMES,
            ENTRY_SET_OUTPUT_VOLUMES,
            &[],
            hook_set_output_volumes as *const () as usize,
            &ORIG_SET_OUTPUT_VOLUMES,
        )
    } {
        Ok(()) => {
            tracing::info!(
                "custom-radio: 1/1 audio submix hook placed (ped_veh={}, radio_getter={}, conv_getter={})",
                HAVE_PED_VEHICLE.load(Ordering::Relaxed),
                HAVE_GET_RADIO_STATION.load(Ordering::Relaxed),
                HAVE_IS_ANY_CONVERSATION_PLAYING.load(Ordering::Relaxed)
            );
            true
        }
        Err(e) => {
            tracing::warn!("custom-radio: SetOutputVolumes detour failed: {e}");
            false
        }
    }
}

// World radio sets (house / gym radios) tuned to a station, measured live on build 1.0.2.1:
//   `audRadioStation + 0x350`: u32 capacity, `+0x354`: u32 count, `+0x358`: emitter* array — the emitters
//   currently tuned to that station (vehicle radios and world radio sets alike).
//   emitter `+0x1C0`: audRadioStation* it plays; `+0x228`: f32 volume set with the set's Y button (0.25 low,
//   0.75 medium, 1.0 high; mirrored at `+0x39C`); `+0x3D7`: u8 on (0 = switched off but still listed, the flag
//   `GetPlayerRadioStation` 0x144FD4560 tests too); `+0x418`: pointer to its world position (`f32 x, y, z` at `+0x0`).
//   PLAYER_PED `+0x38` -> transform, world position at `+0x90`.
const STATION_LISTENERS_COUNT: usize = 0x354;
const STATION_LISTENERS_ARRAY: usize = 0x358;
const EMITTER_STATION: usize = 0x1C0;
const EMITTER_VOLUME: usize = 0x228;
const EMITTER_ACTIVE: usize = 0x3D7;
const EMITTER_RADIO_ON: usize = 0x38C;
const EMITTER_POSITION_PTR: usize = 0x418;
const PED_TRANSFORM_PTR: usize = 0x38;
const TRANSFORM_POSITION: usize = 0x90;

fn read_vec3(at: usize) -> Option<[f32; 3]> {
    let v = [read::<f32>(at)?, read::<f32>(at + 4)?, read::<f32>(at + 8)?];
    v.iter().all(|c| c.is_finite() && c.abs() < 100_000.0).then_some(v)
}

/// Player's world position, read from the game's player ped.
pub fn player_position() -> Option<[f32; 3]> {
    let base = BASE.load(Ordering::Relaxed);
    if base == 0 {
        return None;
    }
    let ped = read::<usize>(base + RVA_PLAYER_PED).filter(|&p| p > 0x10000)?;
    let xf = read::<usize>(ped + PED_TRANSFORM_PTR).filter(|&p| p > 0x10000)?;
    read_vec3(xf + TRANSFORM_POSITION)
}

/// Distance in metres from `from` to the nearest world radio set tuned to `station_ptr`, with that set's own
/// volume (its Y button: 0.25 low, 0.75 medium, 1.0 high), or `None` when no set with a world position plays
/// that station (radio switched off or retuned, or only vehicle radios).
pub fn nearest_emitter(station_ptr: usize, from: [f32; 3]) -> Option<(f32, f32)> {
    if station_ptr < 0x10000 {
        return None;
    }
    let count = read::<u32>(station_ptr + STATION_LISTENERS_COUNT)? as usize;
    let arr = read::<usize>(station_ptr + STATION_LISTENERS_ARRAY).filter(|&p| p > 0x10000)?;
    let mut best: Option<(f32, f32)> = None;
    for i in 0..count.min(64) {
        let Some(e) = read::<usize>(arr + i * 8).filter(|&p| p > 0x10000) else { continue };
        if read::<usize>(e + EMITTER_STATION) != Some(station_ptr) || read::<u8>(e + EMITTER_ACTIVE).unwrap_or(0) == 0 {
            continue;
        }
        let Some(pos) = read::<usize>(e + EMITTER_POSITION_PTR).filter(|&p| p > 0x10000).and_then(read_vec3) else {
            continue;
        };
        let vol = read::<f32>(e + EMITTER_VOLUME).filter(|v| v.is_finite()).map_or(1.0, |v| v.clamp(0.0, 1.0));
        let d = ((pos[0] - from[0]).powi(2) + (pos[1] - from[1]).powi(2) + (pos[2] - from[2]).powi(2)).sqrt();
        if best.is_none_or(|(bd, _)| d < bd) {
            best = Some((d, vol));
        }
    }
    best
}

/// Whether a vehicle radio (an emitter tuned to `station_ptr` with no world position of its own) is switched
/// on. Switching the car radio off keeps it tuned and listed, only `+0x3D7` drops to 0; a radio still off since
/// the player got in has no emitter listed at all. `None` = unreadable.
pub fn vehicle_radio_on(station_ptr: usize) -> Option<bool> {
    if station_ptr < 0x10000 {
        return None;
    }
    let count = read::<u32>(station_ptr + STATION_LISTENERS_COUNT)? as usize;
    // No listener at all (the array pointer is then null): nothing plays it, the vehicle radio is off.
    if count == 0 {
        return Some(false);
    }
    let arr = read::<usize>(station_ptr + STATION_LISTENERS_ARRAY).filter(|&p| p > 0x10000)?;
    for i in 0..count.min(64) {
        let Some(e) = read::<usize>(arr + i * 8).filter(|&p| p > 0x10000) else { continue };
        if read::<usize>(e + EMITTER_STATION) != Some(station_ptr)
            || read::<usize>(e + EMITTER_POSITION_PTR).is_some_and(|p| p > 0x10000)
        {
            continue;
        }
        // `+0x3D7` alone is not enough: a vehicle entered with its radio off (the player's own car) keeps it at 1.
        // Measured (3D7, 3D8, 38C): entered off (1, 0, 0); on (1, 1, 1); on with the engine running (1, 0, 1);
        // switched off with A (0, 0, 0). So on = 3D7 and the u32 at `+0x38C`.
        if read::<u8>(e + EMITTER_ACTIVE).unwrap_or(0) != 0 && read::<u32>(e + EMITTER_RADIO_ON).unwrap_or(0) != 0 {
            return Some(true);
        }
    }
    // No vehicle emitter tuned to it: a vehicle whose radio is off and was never switched on since the player got
    // in (a world set playing the station keeps it running; that one has a position and is skipped above).
    Some(false)
}

/// Polls game state safely from the script thread (throttled every ~100 ms by caller).
pub fn poll_from_script_tick() {
    let base = BASE.load(Ordering::Relaxed);
    if base == 0 {
        return;
    }
    let mut bits: u8 = 0;

    let paused = read_live_paused(base);
    LIVE_PAUSED.store(paused, Ordering::Release);
    LIVE_PAUSED_READY.store(true, Ordering::Release);
    if paused {
        bits |= BIT_PAUSED;
    }

    let dom = read::<usize>(base + RVA_CAM_DOMINANT_DIRECTOR).unwrap_or(0);
    let gp = read::<usize>(base + RVA_CAM_GAMEPLAY_DIRECTOR).unwrap_or(0);
    if dom != 0 && gp != 0 && dom != gp {
        bits |= BIT_CUTSCENE;
    }

    if let Some(ped) = read::<usize>(base + RVA_PLAYER_PED).filter(|&p| p != 0) {
        bits |= BIT_PLAYER_READY;
        if HAVE_PED_VEHICLE.load(Ordering::Relaxed)
            && let Some(ped_id) = read::<u32>(ped + 0x9C)
            && ped_id != 0
        {
            let get_veh: unsafe extern "win64" fn(u32) -> usize =
                unsafe { std::mem::transmute(base + RVA_PED_VEHICLE) };
            if unsafe { get_veh(ped_id) } != 0 {
                bits |= BIT_IN_VEHICLE;
            }
        }
    }

    if HAVE_IS_ANY_CONVERSATION_PLAYING.load(Ordering::Relaxed)
        && read::<usize>(base + RVA_SCRIPTED_CONV_MGR).is_some_and(|m| m > 0x10000)
    {
        let is_conv: unsafe extern "win64" fn(u8) -> u8 =
            unsafe { std::mem::transmute(base + RVA_IS_ANY_CONVERSATION_PLAYING) };
        let playing = unsafe { is_conv(0) } != 0;
        if playing {
            bits |= BIT_CONVERSATION;
        }
        if LAST_LOGGED_CONVERSATION.swap(playing, Ordering::Relaxed) != playing {
            tracing::info!("custom-radio conversation ducking: active={playing}");
        }
    }

    if HAVE_GET_RADIO_STATION.load(Ordering::Relaxed)
        && let Some(mgr) = read::<usize>(base + RVA_RADIO_STATION_MGR).filter(|&m| m > 0x10000)
    {
        let get_st: unsafe extern "win64" fn(usize) -> usize =
            unsafe { std::mem::transmute(base + RVA_GET_PLAYER_RADIO_STATION) };
        let st_ptr = unsafe { get_st(mgr) };
        LAST_GAME_STATION_PTR.store(st_ptr, Ordering::Release);
    }

    GAME_STATE_BITS.store(bits, Ordering::Release);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolve_paused_falls_back_to_script_bit_before_live_poll() {
        assert!(!resolve_paused(0, false, false));
        assert!(resolve_paused(BIT_PAUSED, false, false));
        assert!(!resolve_paused(0, false, true));
    }

    #[test]
    fn resolve_paused_prefers_live_poll_when_script_frames_freeze() {
        assert!(resolve_paused(0, true, true));
        assert!(!resolve_paused(BIT_PAUSED, true, false));
    }

    #[test]
    fn read_live_paused_returns_false_for_null_base() {
        assert!(!read_live_paused(0));
    }

    #[test]
    fn translate_iopad_buttons_maps_dualsense_controls_to_xinput() {
        assert_eq!(translate_iopad_buttons(1 << 3), 0x0200); // R1 -> RB
        assert_eq!(translate_iopad_buttons(1 << 6), 0x1000); // Cross -> A
        assert_eq!(translate_iopad_buttons(1 << 7), 0x4000); // Square -> X
        assert_eq!(translate_iopad_buttons(1 << 10), 0x0080); // R3 -> R3
        assert_eq!(translate_iopad_buttons((1 << 12) | (1 << 13) | (1 << 14) | (1 << 15)), 0x000F); // D-Pad
    }
}
