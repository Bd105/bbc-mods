//! native in-game Radio Wheel Station Icons (YouTube, Spotify, and Custom Radio) via Scaleform `RawImage`.
//!
//! Verified offline against `game_scarlett_master.exe` (build 1.0.2.1, preferred base `0x140000000`):
//! - `RadioStationUiData + 0x08` holds a `u64 TiledTextureId` (`icon_hash`).
//! - The UI engine calls `FindTiledTexture` (`0x144F66960`) to validate streaming/residency & tile metadata.
//!   For our 3 sentinel icon IDs (`YOUTUBE_ICON_ID`, `SPOTIFY_ICON_ID`, `CUSTOM_ICON_ID`), we redirect
//!   `FindTiledTexture` to a real visible stock radio station's `TiledTextureId` (`TEMPLATE_ICON_ID`), so
//!   every streaming, refcount, and sizing check succeeds cleanly with zero synthetic table entries.
//! - When Scaleform builds the visual bitmap for a tile, it calls `LoadTiledTextureImage` (`0x144037A10`):
//!     `fn(image_creator: usize, info: usize, tiled_tex_id: u64, rect: *const [f32; 4]) -> usize`
//!   which returns a refcounted `Scaleform::Render::Image*`.
//! - For our 3 sentinel IDs, we call Scaleform's own `RawImage::Create` (`0x1445594F0`) with
//!   `ImageFormat_R8G8B8A8` (`1`), `mip_levels = 1`, `size = [128, 128]`, `use = 0`, `heap = 0` (GlobalHeap),
//!   and `update_sync = *(usize*)(image_creator + 0x18)` (`TextureManager*`), then copy our 4×4 supersampled
//!   (16× MSAA) anti-aliased RGBA8 icon pixels directly into `pPlanes[0].pData` (`raw_img + 0x38 -> +0x18`).
//!   Scaleform uploads the texture natively through the game's D3D12 renderer and handles its full lifecycle.

use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};

use crate::config::StationKind;
use crate::native_stations::MAX_NATIVE_STATIONS;
use crate::sdk;

pub const ICON_SIZE: u32 = 128;

// Sentinel `u64` TiledTextureIds assigned to custom stations in `native_stations.rs`.
pub const YOUTUBE_ICON_ID: u64 = 0xBEBE_0001_0000_0001;
pub const SPOTIFY_ICON_ID: u64 = 0xBEBE_0001_0000_0002;
pub const CUSTOM_ICON_ID: u64 = 0xBEBE_0001_0000_0003;
/// The phone player's big cover (`phone_app.rs`): a new id per track/station (cycled), so the UI, which keeps
/// the image it loaded for an id, loads the new cover instead of showing the old one.
pub const PLAYER_ART_IDS: [u64; 16] = [
    0xBEBE_0001_0000_0010,
    0xBEBE_0001_0000_0011,
    0xBEBE_0001_0000_0012,
    0xBEBE_0001_0000_0013,
    0xBEBE_0001_0000_0014,
    0xBEBE_0001_0000_0015,
    0xBEBE_0001_0000_0016,
    0xBEBE_0001_0000_0017,
    0xBEBE_0001_0000_0018,
    0xBEBE_0001_0000_0019,
    0xBEBE_0001_0000_001A,
    0xBEBE_0001_0000_001B,
    0xBEBE_0001_0000_001C,
    0xBEBE_0001_0000_001D,
    0xBEBE_0001_0000_001E,
    0xBEBE_0001_0000_001F,
];

/// Per-station ids for stations with their own `icon = ...` (`station_icons.rs`): two banks of one id per
/// native station slot (bank `b`, station `i` -> `STATION_ICON_IDS[b * MAX_NATIVE_STATIONS + i]`).
pub const STATION_ICON_IDS: [u64; 2 * MAX_NATIVE_STATIONS] = {
    let mut out = [0u64; 2 * MAX_NATIVE_STATIONS];
    let mut i = 0;
    while i < out.len() {
        out[i] = 0xBEBE_0001_0001_0000 + i as u64;
        i += 1;
    }
    out
};

// Verified RVAs (build 1.0.2.1).
const RVA_FIND_TILED_TEX: usize = 0x04F6_6960;
/// 5 bytes, 0 RIP-rel: `push rsi; sub rsp, 0x20` (stops strictly BEFORE `+0x05: mov rax, gs:[0x58]`,
/// which LARP rewrites during TLS patching before plugins initialize!).
const ENTRY_FIND_TILED_TEX: &[u8] = &[0x56, 0x48, 0x83, 0xEC, 0x20];

const RVA_LOAD_TILED_IMAGE: usize = 0x0403_7A10;
/// 15 bytes, 0 RIP-rel: `push r14; push rsi; push rdi; push rbx; sub rsp, 0x58; mov rdi, rcx; mov rcx, r8`
const ENTRY_LOAD_TILED_IMAGE: &[u8] = &[
    0x41, 0x56, 0x56, 0x57, 0x53, 0x48, 0x83, 0xEC, 0x58, 0x48, 0x89, 0xCF, 0x4C, 0x89, 0xC1,
];

const RVA_RAW_IMAGE_CREATE: usize = 0x0455_94F0;
/// 16 bytes: `push r15; push r14; push r13; push r12; push rsi; push rdi; push rbp; push rbx; sub rsp, 0x48`
const ENTRY_RAW_IMAGE_CREATE: &[u8] = &[
    0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53, 0x48, 0x83, 0xEC, 0x48,
];

/// Scaleform 4.x `Image_R8G8B8A8` format enum (`0x141555c21`: 4 bytes/pixel RGBA8).
const SF_IMAGE_R8G8B8A8: u32 = 1;

static BASE: AtomicUsize = AtomicUsize::new(0);
static ORIG_FIND_TILED_TEX: AtomicUsize = AtomicUsize::new(0);
static ORIG_LOAD_TILED_IMAGE: AtomicUsize = AtomicUsize::new(0);
static HAVE_RAW_IMAGE_CREATE: AtomicBool = AtomicBool::new(false);
static TEMPLATE_ICON_ID: AtomicU64 = AtomicU64::new(0);
static LOGGED_ICONS: AtomicUsize = AtomicUsize::new(0);

struct IconAtlas {
    youtube: Vec<u8>,
    spotify: Vec<u8>,
    custom: Vec<u8>,
}

static ATLAS: OnceLock<IconAtlas> = OnceLock::new();

fn atlas() -> &'static IconAtlas {
    ATLAS.get_or_init(|| IconAtlas {
        youtube: render_youtube_icon(ICON_SIZE),
        spotify: render_spotify_icon(ICON_SIZE),
        custom: render_custom_icon(ICON_SIZE),
    })
}

pub fn icon_id_for_kind(kind: &StationKind) -> u64 {
    match kind {
        StationKind::YouTube { .. } => YOUTUBE_ICON_ID,
        StationKind::SpotifyLocal | StationKind::SpotifyPlaylist { .. } => SPOTIFY_ICON_ID,
        StationKind::Folder { .. } | StationKind::Stream { .. } => CUSTOM_ICON_ID,
    }
}

/// Icon id of station `idx` (0-based): its own id when it has an `icon = ...`, else the shared per-kind icon.
pub fn icon_id_for_station(idx: usize, kind: &StationKind) -> u64 {
    if idx < MAX_NATIVE_STATIONS && crate::station_icons::has_icon(idx) {
        STATION_ICON_IDS[crate::station_icons::bank() * MAX_NATIVE_STATIONS + idx]
    } else {
        icon_id_for_kind(kind)
    }
}

fn station_index_of_icon_id(id: u64) -> Option<usize> {
    STATION_ICON_IDS.iter().position(|&s| s == id).map(|k| k % MAX_NATIVE_STATIONS)
}

pub fn is_custom_icon_id(id: u64) -> bool {
    matches!(id, YOUTUBE_ICON_ID | SPOTIFY_ICON_ID | CUSTOM_ICON_ID)
        || PLAYER_ART_IDS.contains(&id)
        || STATION_ICON_IDS.contains(&id)
}

/// Records a real visible stock station's `TiledTextureId` so `FindTiledTexture` streaming/sizing
/// checks succeed cleanly for our custom icon IDs.
pub fn set_template_icon_id(stock_icon_id: u64) {
    if stock_icon_id != 0 {
        TEMPLATE_ICON_ID.store(stock_icon_id, Ordering::Release);
    }
}

pub fn icons_ready() -> bool {
    HAVE_RAW_IMAGE_CREATE.load(Ordering::Acquire) && TEMPLATE_ICON_ID.load(Ordering::Acquire) != 0
}

const CUSTOM_ICON_IDS: [u64; 3 + PLAYER_ART_IDS.len() + STATION_ICON_IDS.len()] = {
    let mut out = [0u64; 3 + PLAYER_ART_IDS.len() + STATION_ICON_IDS.len()];
    out[0] = YOUTUBE_ICON_ID;
    out[1] = SPOTIFY_ICON_ID;
    out[2] = CUSTOM_ICON_ID;
    let mut i = 0;
    while i < PLAYER_ART_IDS.len() {
        out[3 + i] = PLAYER_ART_IDS[i];
        i += 1;
    }
    let mut j = 0;
    while j < STATION_ICON_IDS.len() {
        out[3 + PLAYER_ART_IDS.len() + j] = STATION_ICON_IDS[j];
        j += 1;
    }
    out
};

unsafe extern "win64" fn hook_find_tiled_tex(tiled_id: u64) -> usize {
    type Orig = unsafe extern "win64" fn(u64) -> usize;
    let orig: Orig = unsafe { std::mem::transmute(ORIG_FIND_TILED_TEX.load(Ordering::Acquire)) };
    let Some(k) = CUSTOM_ICON_IDS.iter().position(|&id| id == tiled_id) else {
        return unsafe { orig(tiled_id) };
    };
    // Our ids have records of their own in our own store (`tile_store.rs`); the template only gives the
    // record layout (format, page). Never hand out the template's record itself.
    let tpl = TEMPLATE_ICON_ID.load(Ordering::Acquire);
    if tpl == 0 {
        return 0;
    }
    let template = unsafe { orig(tpl) };
    let portrait = portrait_template(|id| unsafe { orig(id) });
    crate::tile_store::record_for(&CUSTOM_ICON_IDS, k, template, portrait)
}

/// Stock 512x1024 collectible card tiles (`ttdb_ui.ttpf`, MurmurHash3_x64_128 low half of the lower-case
/// name, seed 0), none used by VISF (Fappages' dancers and Pester's `*_BACK` slots are left alone): the
/// player image's records copy one of them, so the phone's image frame is 1:2 and the streamer reads a real
/// 512x1024 tile into our slot.
const PORTRAIT_TEMPLATE_IDS: [u64; 8] = [
    0x8FBE_EDB2_5A26_278B, // grid_sml_p_card_dance_j_c01_v01
    0xFBDB_CCF8_7130_0DC8, // grid_sml_p_card_dance_j_c02_v01
    0xAB88_0885_7B06_7B55, // grid_sml_p_card_dance_j_c03_v01
    0xE3D0_842C_5423_BB97, // grid_sml_p_card_dance_j_c04_v01
    0xFBA3_D6B5_CF36_B0E1, // grid_sml_p_card_dance_j_c06_v01
    0xD286_F676_8557_4CDD, // grid_sml_p_card_dance_d_c03_v01
    0xC4C0_BEF0_7679_8118, // grid_sml_p_card_dance_n_c01_v01
    0x0BF2_EC03_2165_D38B, // grid_sml_p_card_dance_n_c02_v01
];
static PORTRAIT_ID: AtomicU64 = AtomicU64::new(0);
static PORTRAIT_LOGGED: AtomicBool = AtomicBool::new(false);

/// Record of the first stock card found that is 512x1024 (0 = none: the player stays square).
fn portrait_template(find: impl Fn(u64) -> usize) -> usize {
    let known = PORTRAIT_ID.load(Ordering::Acquire);
    if known != 0 {
        return find(known);
    }
    for &id in &PORTRAIT_TEMPLATE_IDS {
        let rec = find(id);
        if rec > 0x10000 && crate::tile_store::record_size(rec) == Some((512, 1024)) {
            PORTRAIT_ID.store(id, Ordering::Release);
            tracing::info!("custom-radio icons: player image template = stock card {id:#018x} (512x1024)");
            return rec;
        }
    }
    if !PORTRAIT_LOGGED.swap(true, Ordering::Relaxed) {
        tracing::warn!("custom-radio icons: no stock 512x1024 card found, player stays square");
    }
    0
}



unsafe fn create_scaleform_raw_image(tex_mgr: usize, rgba: &[u8]) -> usize {
    unsafe { create_scaleform_raw_image_sized(tex_mgr, rgba, ICON_SIZE, ICON_SIZE) }
}

unsafe fn create_scaleform_raw_image_sized(tex_mgr: usize, rgba: &[u8], side: u32, height: u32) -> usize {
    if rgba.len() != (side * height * 4) as usize {
        return 0;
    }
    let base = BASE.load(Ordering::Acquire);
    if base == 0 || !HAVE_RAW_IMAGE_CREATE.load(Ordering::Acquire) {
        return 0;
    }
    type RawImageCreate = unsafe extern "win64" fn(
        format: u32,
        mip_levels: u32,
        size: *const [u32; 2],
        use_flags: u32,
        pheap: usize,
        pupdate_sync: usize,
    ) -> usize;

    let create: RawImageCreate = unsafe { std::mem::transmute(base + RVA_RAW_IMAGE_CREATE) };
    let size = [side, height];
    // `use_flags = 0` (standard static UI bitmap), `pheap = 0` (Scaleform GlobalHeap).
    let raw_img = unsafe { create(SF_IMAGE_R8G8B8A8, 1, &size, 0, 0, tex_mgr) };
    if raw_img < 0x10000 {
        return 0;
    }

    // Verified layout from `0x144559669..0x144559684`:
    //   `pPlanes = *(usize*)(raw_img + 0x38)`
    //   `pPlanes[0]`: +0x00 u32 width, +0x04 u32 height, +0x08 usize pitch, +0x10 usize data_size, +0x18 *mut u8 pData
    let Some(planes) = sdk::read::<usize>(raw_img + 0x38).filter(|&p| p > 0x10000) else {
        return 0;
    };
    let w = sdk::read::<u32>(planes).unwrap_or(0);
    let h = sdk::read::<u32>(planes + 4).unwrap_or(0);
    let pitch = sdk::read::<usize>(planes + 8).unwrap_or(0);
    let data_size = sdk::read::<usize>(planes + 0x10).unwrap_or(0);
    let dst_ptr = sdk::read::<usize>(planes + 0x18).unwrap_or(0);

    let row_bytes = (side as usize) * 4;
    if w != side || h != height || pitch < row_bytes || data_size < pitch * (height as usize) || dst_ptr < 0x10000 {
        tracing::warn!(
            "custom-radio icons: unexpected RawImage plane (w={w}, h={h}, pitch={pitch}, sz={data_size}, ptr={dst_ptr:#x})"
        );
        return 0;
    }

    // Copy RGBA8 scanlines into Scaleform's allocated pixel buffer.
    for y in 0..(height as usize) {
        let src = unsafe { rgba.as_ptr().add(y * row_bytes) };
        let dst = (dst_ptr + y * pitch) as *mut u8;
        unsafe { std::ptr::copy_nonoverlapping(src, dst, row_bytes) };
    }
    raw_img
}

unsafe extern "win64" fn hook_load_tiled_image(
    image_creator: usize,
    info: usize,
    tiled_id: u64,
    rect: *const [f32; 4],
) -> usize {
    if PLAYER_ART_IDS.contains(&tiled_id) && image_creator > 0x10000 {
        let tex_mgr = sdk::read::<usize>(image_creator + 0x18).unwrap_or(0);
        if tex_mgr > 0x10000 {
            let img = unsafe { serve_player_art(tex_mgr) };
            if img != 0 {
                return img;
            }
        }
    }
    if is_custom_icon_id(tiled_id) && image_creator > 0x10000 {
        let tex_mgr = sdk::read::<usize>(image_creator + 0x18).unwrap_or(0);
        if tex_mgr > 0x10000 {
            let a = atlas();
            // While the Spotify station is tuned, show the playing track's album cover (with a
            // small green Spotify corner badge so the slot stays recognizable). When any other
            // station is tuned—or before art arrives—show the drawn green Spotify logo.
            let art = if tiled_id == SPOTIFY_ICON_ID && crate::radio::is_spotify_selected() {
                crate::spotify_smtc::album_art_128()
            } else {
                None
            };
            let station_idx = station_index_of_icon_id(tiled_id);
            let own = station_idx.and_then(crate::station_icons::pixels);
            // A station icon that isn't loaded (yet / failed) shows its kind's built-in icon.
            let tiled_id = match (station_idx, &own) {
                (Some(i), None) => crate::radio::configured_stations_summary()
                    .get(i)
                    .map_or(CUSTOM_ICON_ID, |(_, k)| icon_id_for_kind(k)),
                _ => tiled_id,
            };
            let (pixels, tag): (&[u8], &str) = match (own.as_deref(), tiled_id) {
                (Some(px), _) => (&px[..], "station"),
                (None, tiled_id) => match tiled_id {
                YOUTUBE_ICON_ID => (&a.youtube[..], "YouTube"),
                SPOTIFY_ICON_ID => match art.as_deref() {
                    Some(pixels) if pixels.len() == (ICON_SIZE * ICON_SIZE * 4) as usize => {
                        (pixels, "Spotify album art")
                    }
                    _ => (&a.spotify[..], "Spotify"),
                },
                _ => (&a.custom[..], "CustomRadio"),
                },
            };
            let img = unsafe { create_scaleform_raw_image(tex_mgr, pixels) };
            if img != 0 {
                if LOGGED_ICONS.fetch_add(1, Ordering::Relaxed) < 3 {
                    tracing::info!("custom-radio icons: served native 128x128 {tag} Scaleform RawImage ({img:#x})");
                }
                return img;
            }
        }
        // RawImage creation failed: fall through to the game's own lookup (no icon), never a stock tile.
    }

    type Orig = unsafe extern "win64" fn(usize, usize, u64, *const [f32; 4]) -> usize;
    let orig: Orig = unsafe { std::mem::transmute(ORIG_LOAD_TILED_IMAGE.load(Ordering::Acquire)) };
    unsafe { orig(image_creator, info, tiled_id, rect) }
}

/// The phone player's image: the Spotify track's album art while Spotify plays (else the playing station's
/// icon) with the track, progress and buttons (`player_art.rs`).
unsafe fn serve_player_art(tex_mgr: usize) -> usize {
    let a = atlas();
    let active = crate::radio::active_station().wrapping_sub(1);
    let own = crate::station_icons::pixels(active);
    let kind = crate::radio::configured_stations_summary()
        .get(active)
        .map(|(_, k)| icon_id_for_kind(k))
        .unwrap_or(CUSTOM_ICON_ID);
    let icon: &[u8] = match (own.as_deref(), kind) {
        (Some(px), _) => px,
        (None, YOUTUBE_ICON_ID) => &a.youtube,
        (None, SPOTIFY_ICON_ID) => &a.spotify,
        _ => &a.custom,
    };
    let big = if crate::radio::is_spotify_selected() { crate::spotify_smtc::album_art_cover() } else { None };
    let (cover, cover_side): (&[u8], u32) = match big.as_deref() {
        Some(px) if px.len() == (crate::player_art::COVER * crate::player_art::COVER * 4) as usize => {
            (px, crate::player_art::COVER)
        }
        _ => (icon, ICON_SIZE),
    };
    let np = crate::radio::active_now_playing();
    let (_, pos_ms, dur_ms) = crate::radio::active_timing_ms();
    let (title, artist, playing) = match &np {
        Some(np) => (
            if np.title.is_empty() { np.station.clone() } else { np.title.clone() },
            if np.artist.is_empty() { np.station.clone() } else { format!("{}  ·  {}", np.artist, np.station) },
            np.playing,
        ),
        None => (
            crate::lang::t(crate::lang::Text::NoStation).to_string(),
            crate::lang::t(crate::lang::Text::AppName).to_string(),
            false,
        ),
    };
    let key = crate::phone_app::shown_key();
    let view = crate::player_art::PlayerView {
        title: &title,
        artist: &artist,
        playing,
        pos_ms,
        dur_ms,
        cover,
        cover_side,
    };
    let px = crate::player_art::render_cached(key, &view);
    unsafe { create_scaleform_raw_image_sized(tex_mgr, &px, crate::player_art::SIDE, crate::player_art::HEIGHT) }
}

pub fn install(base: usize) -> bool {
    BASE.store(base, Ordering::Release);
    // Pre-rasterize icons on init (~2 ms) so UI thread never stalls.
    let _ = atlas();

    let check = |rva: usize, expected: &[u8]| -> bool {
        unsafe { std::slice::from_raw_parts((base + rva) as *const u8, expected.len()) == expected }
    };

    let raw_ok = check(RVA_RAW_IMAGE_CREATE, ENTRY_RAW_IMAGE_CREATE);
    HAVE_RAW_IMAGE_CREATE.store(raw_ok, Ordering::Release);
    if !raw_ok {
        tracing::warn!("custom-radio icons: RawImage::Create bytes differ; custom wheel icons disabled");
        return false;
    }

    // Another mod (VISF's Pester / Fappages icons) may have detoured these first: chain onto it.
    let hook = |rva: usize, entry: &[u8], f: usize, orig: &AtomicUsize, what: &str| -> bool {
        match crate::phone_app::install_or_chain(base + rva, entry, f, orig) {
            Ok(chained) => {
                if chained {
                    tracing::info!("custom-radio icons: {what} chained onto the detour already there");
                }
                true
            }
            Err(e) => {
                tracing::warn!("custom-radio icons: {what} hook failed: {e}");
                false
            }
        }
    };
    let ok_find = hook(RVA_FIND_TILED_TEX, ENTRY_FIND_TILED_TEX, hook_find_tiled_tex as *const () as usize, &ORIG_FIND_TILED_TEX, "FindTiledTexture");
    let ok_load = hook(RVA_LOAD_TILED_IMAGE, ENTRY_LOAD_TILED_IMAGE, hook_load_tiled_image as *const () as usize, &ORIG_LOAD_TILED_IMAGE, "LoadTiledImage");

    if !ok_find || !ok_load {
        HAVE_RAW_IMAGE_CREATE.store(false, Ordering::Release);
        tracing::warn!("custom-radio icons: hooks incomplete (find={ok_find}, load={ok_load}); custom icons disabled");
        return false;
    }

    if !crate::tile_store::install(base) {
        HAVE_RAW_IMAGE_CREATE.store(false, Ordering::Release);
        tracing::warn!("custom-radio icons: tile store hook missing; custom icons disabled");
        return false;
    }
    tracing::info!("custom-radio icons: 2/2 native Scaleform icon hooks placed (YouTube + Spotify + Custom)");
    true
}

// ---------------------------------------------------------------------------------------------------------------
// Procedural 4x4 Supersampled (16x MSAA) SDF Vector Icon Rasterizers (128x128 RGBA8 premultiplied)

#[inline]
fn sd_rounded_box(px: f32, py: f32, bx: f32, by: f32, r: f32) -> f32 {
    let qx = px.abs() - bx + r;
    let qy = py.abs() - by + r;
    let out = (qx.max(0.0).hypot(qy.max(0.0))) + qx.max(qy).min(0.0) - r;
    out
}

#[inline]
fn point_in_triangle(px: f32, py: f32, a: (f32, f32), b: (f32, f32), c: (f32, f32)) -> bool {
    let sign = |p1: (f32, f32), p2: (f32, f32), p3: (f32, f32)| -> f32 {
        (p1.0 - p3.0) * (p2.1 - p3.1) - (p2.0 - p3.0) * (p1.1 - p3.1)
    };
    let d1 = sign((px, py), a, b);
    let d2 = sign((px, py), b, c);
    let d3 = sign((px, py), c, a);
    let has_neg = d1 < 0.0 || d2 < 0.0 || d3 < 0.0;
    let has_pos = d1 > 0.0 || d2 > 0.0 || d3 > 0.0;
    !(has_neg && has_pos)
}

/// Signed distance to a circular arc centered at `(cx, cy)` with radius `r`,
/// spanning angles `[a0, a1]` (radians, `a0 < a1`), with stroke half-thickness `half_w` (rounded caps).
#[inline]
fn sd_arc(px: f32, py: f32, cx: f32, cy: f32, r: f32, a0: f32, a1: f32, half_w: f32) -> f32 {
    let dx = px - cx;
    let dy = py - cy;
    let ang = dy.atan2(dx);
    let clamped = ang.clamp(a0, a1);
    let ax = cx + r * clamped.cos();
    let ay = cy + r * clamped.sin();
    (px - ax).hypot(py - ay) - half_w
}

/// Signed distance to a line segment `a..b` with radius `r`.
#[inline]
fn sd_segment(px: f32, py: f32, ax: f32, ay: f32, bx: f32, by: f32, r: f32) -> f32 {
    let pax = px - ax;
    let pay = py - ay;
    let bax = bx - ax;
    let bay = by - ay;
    let h = ((pax * bax + pay * bay) / (bax * bax + bay * bay).max(1e-6)).clamp(0.0, 1.0);
    (pax - bax * h).hypot(pay - bay * h) - r
}

fn rasterize_msaa<F: Fn(f32, f32) -> [f32; 4]>(size: u32, sample: F) -> Vec<u8> {
    let n = size as usize;
    let mut out = vec![0u8; n * n * 4];
    const OFFSETS: [f32; 4] = [0.125, 0.375, 0.625, 0.875];
    let inv = 2.0 / (size as f32);

    for y in 0..n {
        for x in 0..n {
            let mut acc = [0.0f32; 4];
            for &sy in &OFFSETS {
                let ny = ((y as f32) + sy) * inv - 1.0;
                for &sx in &OFFSETS {
                    let nx = ((x as f32) + sx) * inv - 1.0;
                    let c = sample(nx, ny);
                    // Premultiply RGB by alpha per subsample for halo-free edges.
                    let a = c[3].clamp(0.0, 1.0);
                    acc[0] += c[0] * a;
                    acc[1] += c[1] * a;
                    acc[2] += c[2] * a;
                    acc[3] += a;
                }
            }
            let idx = (y * n + x) * 4;
            for k in 0..4 {
                out[idx + k] = ((acc[k] / 16.0).clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
            }
        }
    }
    out
}

/// Renders the iconic YouTube icon: vibrant YouTube red rounded rectangle (`#FF0000`)
/// with a subtle soft top sheen and crisp centered white play triangle (`#FFFFFF`).
pub fn render_youtube_icon(size: u32) -> Vec<u8> {
    rasterize_msaa(size, |x, y| {
        // Outer soft circular halo/backing plate? No — real YouTube icon is the crisp red rounded pill
        // sized generously so it matches the visual weight of the game's circular station logos!
        let d_pill = sd_rounded_box(x, y, 0.86, 0.61, 0.25);
        // Subtle 2% dark outline shadow right behind pill so it pops cleanly on any background.
        let d_shadow = sd_rounded_box(x, y - 0.03, 0.88, 0.63, 0.26);

        if d_pill <= 0.0 {
            // Crisp centered white play triangle (slightly offset +0.03 X for optical balance).
            let in_tri = point_in_triangle(
                x,
                y,
                (-0.19, -0.27),
                (-0.19, 0.27),
                (0.31, 0.0),
            );
            if in_tri {
                [1.0, 1.0, 1.0, 1.0]
            } else {
                // Authentic YouTube crimson-red with subtle vertical depth gradient.
                let t = ((y + 0.61) / 1.22).clamp(0.0, 1.0);
                let r = 1.0 - 0.08 * t;
                let g = 0.02 * (1.0 - t);
                let b = 0.04 * (1.0 - t);
                [r, g, b, 1.0]
            }
        } else if d_shadow <= 0.0 {
            let fade = (-d_shadow / 0.05).clamp(0.0, 1.0);
            [0.0, 0.0, 0.0, 0.35 * fade]
        } else {
            [0.0, 0.0, 0.0, 0.0]
        }
    })
}

/// Renders the iconic Spotify icon: Spotify Green (`#1DB954`) circular badge with the 3 slightly tilted
/// curved concentric sound-wave arcs in deep charcoal `#121212` (rounded endcaps).
pub fn render_spotify_icon(size: u32) -> Vec<u8> {
    // Tilt coordinates slightly counter-clockwise by ~9 degrees so the arcs tilt slightly clockwise visually.
    let angle: f32 = -0.15;
    let cos_a = angle.cos();
    let sin_a = angle.sin();

    rasterize_msaa(size, |x, y| {
        let r_circle = x.hypot(y);
        if r_circle <= 0.84 {
            // Rotate into tilted frame for the 3 iconic Spotify wave arcs.
            let rx = x * cos_a - y * sin_a;
            let ry = x * sin_a + y * cos_a;

            // Arcs centered below the badge at (0.0, 1.28) so they curve gently upward!
            // Note: y increases downward, so angles around -PI/2 (-1.5708) point UP into the circle.
            let cx = 0.0_f32;
            let cy = 1.28_f32;
            let mid = -std::f32::consts::FRAC_PI_2;

            let d_top = sd_arc(rx, ry, cx, cy, 1.56, mid - 0.37, mid + 0.37, 0.076);
            let d_mid = sd_arc(rx, ry, cx, cy, 1.26, mid - 0.34, mid + 0.34, 0.066);
            let d_bot = sd_arc(rx, ry, cx, cy, 0.98, mid - 0.30, mid + 0.30, 0.056);

            if d_top <= 0.0 || d_mid <= 0.0 || d_bot <= 0.0 {
                // Iconic deep Spotify charcoal waves.
                [0.07, 0.08, 0.07, 1.0]
            } else {
                // Iconic Spotify Green (#1DB954) with subtle bright radial pop.
                let t = (r_circle / 0.84).clamp(0.0, 1.0);
                let red = 0.125 - 0.025 * t;
                let grn = 0.76 - 0.06 * t;
                let blu = 0.35 - 0.04 * t;
                [red, grn, blu, 1.0]
            }
        } else if r_circle <= 0.88 {
            let fade = (1.0 - (r_circle - 0.84) / 0.04).clamp(0.0, 1.0);
            [0.0, 0.0, 0.0, 0.32 * fade]
        } else {
            [0.0, 0.0, 0.0, 0.0]
        }
    })
}

/// Renders a Vice-City sunset gradient circular icon with a crisp white beamed eighth-note emblem
/// for Custom Local Folders and Internet Radio streams.
pub fn render_custom_icon(size: u32) -> Vec<u8> {
    rasterize_msaa(size, |x, y| {
        let r_circle = x.hypot(y);
        if r_circle <= 0.84 {
            // Crisp white beamed music note (two note heads + two stems + angled top beam).
            let head1 = ((x + 0.24) / 1.18).hypot(y - 0.28) - 0.145;
            let head2 = ((x - 0.22) / 1.18).hypot(y - 0.19) - 0.145;
            let stem1 = sd_segment(x, y, -0.10, 0.26, -0.10, -0.34, 0.048);
            let stem2 = sd_segment(x, y, 0.36, 0.17, 0.36, -0.43, 0.048);
            let beam = sd_segment(x, y, -0.10, -0.34, 0.36, -0.43, 0.075);

            if head1 <= 0.0 || head2 <= 0.0 || stem1 <= 0.0 || stem2 <= 0.0 || beam <= 0.0 {
                [1.0, 1.0, 1.0, 1.0]
            } else {
                // Vice City neon sunset gradient (hot pink/magenta top -> warm orange/gold bottom).
                let t = ((y + 0.84) / 1.68).clamp(0.0, 1.0);
                let red = 0.98;
                let grn = 0.18 + 0.48 * t;
                let blu = 0.56 - 0.38 * t;
                [red, grn, blu, 1.0]
            }
        } else if r_circle <= 0.88 {
            let fade = (1.0 - (r_circle - 0.84) / 0.04).clamp(0.0, 1.0);
            [0.0, 0.0, 0.0, 0.32 * fade]
        } else {
            [0.0, 0.0, 0.0, 0.0]
        }
    })
}

/// Composites a decoded `size x size` straight-RGBA album cover into a Scaleform-ready wheel icon:
/// - Anti-aliased rounded square with subtle outer drop shadow (matching the Xbox title wheel icon weight)
/// - Crisp miniature green Spotify badge with 3 curved waves in the bottom-right corner so the
///   Spotify station stays immediately recognizable on the wheel.
pub fn compose_spotify_art_icon(src_rgba: &[u8], size: u32) -> Vec<u8> {
    let n = size as usize;
    if src_rgba.len() != n * n * 4 || size == 0 {
        return render_spotify_icon(size);
    }
    let sample_art = |nx: f32, ny: f32| -> [f32; 4] {
        // Map [-0.86, +0.86] cleanly across [0, n-1] with bilinear interpolation.
        let u = ((nx + 0.86) / 1.72).clamp(0.0, 1.0) * ((n - 1) as f32);
        let v = ((ny + 0.86) / 1.72).clamp(0.0, 1.0) * ((n - 1) as f32);
        let x0 = (u.floor() as usize).min(n - 1);
        let y0 = (v.floor() as usize).min(n - 1);
        let x1 = (x0 + 1).min(n - 1);
        let y1 = (y0 + 1).min(n - 1);
        let fx = u - (x0 as f32);
        let fy = v - (y0 as f32);
        let get = |x: usize, y: usize| -> [f32; 4] {
            let i = (y * n + x) * 4;
            [
                src_rgba[i] as f32 / 255.0,
                src_rgba[i + 1] as f32 / 255.0,
                src_rgba[i + 2] as f32 / 255.0,
                src_rgba[i + 3] as f32 / 255.0,
            ]
        };
        let c00 = get(x0, y0);
        let c10 = get(x1, y0);
        let c01 = get(x0, y1);
        let c11 = get(x1, y1);
        let mut out = [0.0f32; 4];
        for k in 0..4 {
            let top = c00[k] * (1.0 - fx) + c10[k] * fx;
            let bot = c01[k] * (1.0 - fx) + c11[k] * fx;
            out[k] = top * (1.0 - fy) + bot * fy;
        }
        out
    };

    let angle: f32 = -0.15;
    let cos_a = angle.cos();
    let sin_a = angle.sin();
    let badge_cx = 0.54_f32;
    let badge_cy = 0.54_f32;
    let badge_r = 0.30_f32;
    let badge_ring = 0.34_f32;

    rasterize_msaa(size, |x, y| {
        // Bottom-right Spotify corner badge takes priority so it stands out cleanly over any cover.
        let bx = x - badge_cx;
        let by = y - badge_cy;
        let br = bx.hypot(by);
        if br <= badge_r {
            let sx = (bx / badge_r) * 0.84;
            let sy = (by / badge_r) * 0.84;
            let rx = sx * cos_a - sy * sin_a;
            let ry = sx * sin_a + sy * cos_a;
            let mid = -std::f32::consts::FRAC_PI_2;
            let d_top = sd_arc(rx, ry, 0.0, 1.28, 1.56, mid - 0.37, mid + 0.37, 0.088);
            let d_mid = sd_arc(rx, ry, 0.0, 1.28, 1.26, mid - 0.34, mid + 0.34, 0.078);
            let d_bot = sd_arc(rx, ry, 0.0, 1.28, 0.98, mid - 0.30, mid + 0.30, 0.068);
            if d_top <= 0.0 || d_mid <= 0.0 || d_bot <= 0.0 {
                return [0.07, 0.08, 0.07, 1.0];
            }
            let t = (br / badge_r).clamp(0.0, 1.0);
            return [0.125 - 0.025 * t, 0.76 - 0.06 * t, 0.35 - 0.04 * t, 1.0];
        }
        if br <= badge_ring {
            return [0.07, 0.08, 0.07, 1.0];
        }

        let d_card = sd_rounded_box(x, y, 0.86, 0.86, 0.16);
        let d_shadow = sd_rounded_box(x, y - 0.03, 0.89, 0.89, 0.18);
        if d_card <= 0.0 {
            let c = sample_art(x, y);
            let a = c[3].clamp(0.0, 1.0);
            let bg = 0.08;
            [
                c[0] * a + bg * (1.0 - a),
                c[1] * a + bg * (1.0 - a),
                c[2] * a + bg * (1.0 - a),
                1.0,
            ]
        } else if d_shadow <= 0.0 {
            let fade = (-d_shadow / 0.05).clamp(0.0, 1.0);
            [0.0, 0.0, 0.0, 0.35 * fade]
        } else {
            [0.0, 0.0, 0.0, 0.0]
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn px(buf: &[u8], size: u32, x: u32, y: u32) -> [u8; 4] {
        let i = ((y * size + x) * 4) as usize;
        [buf[i], buf[i + 1], buf[i + 2], buf[i + 3]]
    }

    #[test]
    fn youtube_icon_has_red_pill_white_center_and_transparent_corners() {
        let buf = render_youtube_icon(ICON_SIZE);
        assert_eq!(buf.len(), (ICON_SIZE * ICON_SIZE * 4) as usize);
        // Corner is transparent.
        assert_eq!(px(&buf, ICON_SIZE, 2, 2)[3], 0);
        // Center is white play triangle.
        let c = px(&buf, ICON_SIZE, 64, 64);
        assert!(c[0] > 245 && c[1] > 245 && c[2] > 245 && c[3] == 255, "center={c:?}");
        // Left of play triangle is vivid YouTube red.
        let red = px(&buf, ICON_SIZE, 30, 64);
        assert!(red[0] > 230 && red[1] < 20 && red[2] < 25 && red[3] == 255, "red={red:?}");
    }

    #[test]
    fn spotify_icon_has_green_circle_dark_waves_and_transparent_corners() {
        let buf = render_spotify_icon(ICON_SIZE);
        assert_eq!(buf.len(), (ICON_SIZE * ICON_SIZE * 4) as usize);
        assert_eq!(px(&buf, ICON_SIZE, 2, 2)[3], 0);
        // Near top of circle is iconic Spotify green.
        let grn = px(&buf, ICON_SIZE, 64, 24);
        assert!(grn[1] > 170 && grn[0] < 50 && grn[3] == 255, "grn={grn:?}");
        // Count dark wave pixels inside the circle to confirm all 3 arcs rendered cleanly.
        let dark_wave_px = buf
            .chunks_exact(4)
            .filter(|p| p[3] == 255 && p[0] < 30 && p[1] < 35 && p[2] < 30)
            .count();
        assert!(dark_wave_px > 1200 && dark_wave_px < 4500, "dark_wave_px={dark_wave_px}");
    }

    #[test]
    fn custom_icon_has_sunset_badge_and_white_note() {
        let buf = render_custom_icon(ICON_SIZE);
        assert_eq!(buf.len(), (ICON_SIZE * ICON_SIZE * 4) as usize);
        assert_eq!(px(&buf, ICON_SIZE, 2, 2)[3], 0);
        let white_px = buf
            .chunks_exact(4)
            .filter(|p| p[3] == 255 && p[0] > 240 && p[1] > 240 && p[2] > 240)
            .count();
        assert!(white_px > 900 && white_px < 4000, "white_px={white_px}");
    }

    #[test]
    fn composed_spotify_art_icon_preserves_cover_and_adds_green_badge() {
        let mut src = vec![0u8; (ICON_SIZE * ICON_SIZE * 4) as usize];
        for p in src.chunks_exact_mut(4) {
            p.copy_from_slice(&[220, 40, 40, 255]);
        }
        let buf = compose_spotify_art_icon(&src, ICON_SIZE);
        assert_eq!(buf.len(), (ICON_SIZE * ICON_SIZE * 4) as usize);
        // Outer corner is transparent (rounded card).
        assert_eq!(px(&buf, ICON_SIZE, 2, 2)[3], 0);
        // Center preserves the red album cover.
        let center = px(&buf, ICON_SIZE, 64, 64);
        assert!(center[0] > 200 && center[1] < 60 && center[3] == 255, "center={center:?}");
        // Bottom-right corner has the green Spotify badge (~px 99, 99).
        let badge_green = (84..114)
            .flat_map(|y| (84..114).map(move |x| (x, y)))
            .map(|(x, y)| px(&buf, ICON_SIZE, x, y))
            .filter(|p| p[3] == 255 && p[1] > 160 && p[0] < 60)
            .count();
        assert!(badge_green > 120, "badge_green={badge_green}");
    }
}
