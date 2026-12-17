//! Custom 128x128 4x4 MSAA RGBA8 Scaleform `RawImage` icons for the Native Emote Wheel.
//!
//! Safely chains onto `FindTiledTexture` (`0x04F6_6960`) and `LoadTiledTextureImage` (`0x0403_7A10`)
//! using disjoint sentinel IDs (`0xBEBE_0002_0000_0001..=0xBEBE_0002_0000_0009`) so `custom_radio.dll`
//! (`0xBEBE_0001_...`) and all stock GTA 6 icons remain 100% untouched.

use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};

use crate::detour;
use crate::rva::{
    self, ENTRY_FIND_TILED_TEX, ENTRY_LOAD_TILED_IMAGE, ENTRY_RAW_IMAGE_CREATE,
    ENTRY_TILED_TEX_STREAM_REQ, RVA_FIND_TILED_TEX, RVA_LOAD_TILED_IMAGE, RVA_RAW_IMAGE_CREATE,
    RVA_TILED_TEX_STREAM_REQ, base, check_bytes_or_hooked, read_safe,
};
use crate::sdk;

pub const ICON_SIZE: u32 = 128;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(usize)]
pub enum IconKind {
    Twerk = 0,
    Dance = 1,
    Pose = 2,
    Floor = 3,
    Tease = 4,
    Flirt = 5,
    Custom = 6,
    Mood = 7,
    Stop = 8,
}

const ICON_COUNT: usize = 9;
const ICON_ID_BASE: u64 = 0xBEBE_0002_0000_0001;

#[inline]
pub const fn icon_id(kind: IconKind) -> u64 {
    ICON_ID_BASE + (kind as u64)
}

#[inline]
fn icon_index_from_id(id: u64) -> Option<usize> {
    if id >= ICON_ID_BASE && id < ICON_ID_BASE + (ICON_COUNT as u64) {
        Some((id - ICON_ID_BASE) as usize)
    } else {
        None
    }
}

const SF_IMAGE_R8G8B8A8: u32 = 1;

static ORIG_STREAM_REQ: AtomicUsize = AtomicUsize::new(0);
static ORIG_FIND_TILED_TEX: AtomicUsize = AtomicUsize::new(0);
static ORIG_LOAD_TILED_IMAGE: AtomicUsize = AtomicUsize::new(0);
static HAVE_RAW_IMAGE_CREATE: AtomicBool = AtomicBool::new(false);
/// Pool of up to 8 distinct real stock wheel icon `TiledTextureId`s so our 8 radial custom icons
/// never funnel all `0x000E_9BE0(..., 0x400)` pins onto a single tiled-texture entry.
const TEMPLATE_POOL_CAP: usize = 8;
static TEMPLATE_POOL: [AtomicU64; TEMPLATE_POOL_CAP] = [const { AtomicU64::new(0) }; TEMPLATE_POOL_CAP];
static TEMPLATE_POOL_LEN: AtomicUsize = AtomicUsize::new(0);
/// Immutable per-custom-icon template assignment so every acquire/release for a given custom icon
/// ALWAYS resolves to the exact same stock `TiledTextureId` even if `TEMPLATE_POOL_LEN` grows later.
static CUSTOM_ASSIGNED: [AtomicU64; ICON_COUNT] = [const { AtomicU64::new(0) }; ICON_COUNT];
static HOOKS_OK: AtomicBool = AtomicBool::new(false);
static LOGGED_SERVED: AtomicUsize = AtomicUsize::new(0);

static ATLAS: OnceLock<[Vec<u8>; ICON_COUNT]> = OnceLock::new();

fn atlas() -> &'static [Vec<u8>; ICON_COUNT] {
    ATLAS.get_or_init(|| {
        [
            render_icon(IconKind::Twerk),
            render_icon(IconKind::Dance),
            render_icon(IconKind::Pose),
            render_icon(IconKind::Floor),
            render_icon(IconKind::Tease),
            render_icon(IconKind::Flirt),
            render_icon(IconKind::Custom),
            render_icon(IconKind::Mood),
            render_icon(IconKind::Stop),
        ]
    })
}

pub fn set_template_icon_id(stock_id: u64) {
    if stock_id == 0 || (stock_id >> 48) == 0xBEBE || icon_index_from_id(stock_id).is_some() {
        return;
    }
    let cur_len = TEMPLATE_POOL_LEN.load(Ordering::Acquire).min(TEMPLATE_POOL_CAP);
    for slot in &TEMPLATE_POOL[..cur_len] {
        if slot.load(Ordering::Relaxed) == stock_id {
            return;
        }
    }
    for (i, slot) in TEMPLATE_POOL.iter().enumerate() {
        if slot.load(Ordering::Relaxed) == 0
            && slot
                .compare_exchange(0, stock_id, Ordering::AcqRel, Ordering::Relaxed)
                .is_ok()
        {
            let _ = TEMPLATE_POOL_LEN.fetch_max(i + 1, Ordering::AcqRel);
            return;
        }
    }
}

#[inline]
fn template_for_custom_index(idx: usize) -> u64 {
    let cur = CUSTOM_ASSIGNED[idx].load(Ordering::Acquire);
    if cur != 0 {
        return cur;
    }
    let n = TEMPLATE_POOL_LEN.load(Ordering::Acquire).min(TEMPLATE_POOL_CAP);
    if n == 0 {
        return 0;
    }
    let mut picked = TEMPLATE_POOL[idx % n].load(Ordering::Acquire);
    if picked == 0 {
        picked = TEMPLATE_POOL[0].load(Ordering::Acquire);
    }
    if picked == 0 {
        return 0;
    }
    match CUSTOM_ASSIGNED[idx].compare_exchange(0, picked, Ordering::AcqRel, Ordering::Acquire) {
        Ok(_) => picked,
        Err(existing) => existing,
    }
}

pub fn icons_ready() -> bool {
    HOOKS_OK.load(Ordering::Acquire)
        && HAVE_RAW_IMAGE_CREATE.load(Ordering::Acquire)
        && TEMPLATE_POOL_LEN.load(Ordering::Acquire) != 0
}

pub fn icon_for_tile(kind: IconKind, fallback_stock: u64) -> u64 {
    if icons_ready() {
        icon_id(kind)
    } else {
        fallback_stock
    }
}

/// Binary-verified (`0x03E4_2300` `GetOrCreateTiledTextureStreamNode(u64 tiled_id, u32 prio) -> *mut Node`):
/// Redirect custom icon IDs BEFORE the `0x98D26C8` hash-map lookup so we reuse the existing
/// streaming node for the stock template icon instead of creating duplicate nodes pointing at the
/// same already-streamed `TiledTextureEntry*` (which crashed at `0x000F_D193` / hung `0x04F9_A440`).
unsafe extern "win64" fn hook_tiled_tex_stream_req(tiled_id: u64, prio: u32) -> usize {
    let query = if let Some(idx) = icon_index_from_id(tiled_id) {
        let tpl = template_for_custom_index(idx);
        if tpl != 0 { tpl } else { tiled_id }
    } else {
        tiled_id
    };
    let orig: unsafe extern "win64" fn(u64, u32) -> usize =
        unsafe { std::mem::transmute(ORIG_STREAM_REQ.load(Ordering::Acquire)) };
    unsafe { orig(query, prio) }
}

unsafe extern "win64" fn hook_find_tiled_tex(tiled_id: u64) -> usize {
    let query = if let Some(idx) = icon_index_from_id(tiled_id) {
        let tpl = template_for_custom_index(idx);
        if tpl != 0 { tpl } else { tiled_id }
    } else {
        tiled_id
    };
    let orig: unsafe extern "win64" fn(u64) -> usize =
        unsafe { std::mem::transmute(ORIG_FIND_TILED_TEX.load(Ordering::Acquire)) };
    unsafe { orig(query) }
}

unsafe fn create_scaleform_raw_image(tex_mgr: usize, rgba: &[u8]) -> usize {
    let b = base();
    if b == 0 || !HAVE_RAW_IMAGE_CREATE.load(Ordering::Acquire) {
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

    let create: RawImageCreate = unsafe { std::mem::transmute(b + RVA_RAW_IMAGE_CREATE) };
    let size = [ICON_SIZE, ICON_SIZE];
    let raw_img = unsafe { create(SF_IMAGE_R8G8B8A8, 1, &size, 0, 0, tex_mgr) };
    if !rva::is_valid_ptr(raw_img) {
        return 0;
    }

    let Some(planes) = read_safe::<usize>(raw_img + 0x38).filter(|&p| rva::is_valid_ptr(p)) else {
        return 0;
    };
    let w = read_safe::<u32>(planes).unwrap_or(0);
    let h = read_safe::<u32>(planes + 4).unwrap_or(0);
    let pitch = read_safe::<usize>(planes + 8).unwrap_or(0);
    let data_size = read_safe::<usize>(planes + 0x10).unwrap_or(0);
    let dst_ptr = read_safe::<usize>(planes + 0x18).unwrap_or(0);

    let row_bytes = (ICON_SIZE as usize) * 4;
    if w != ICON_SIZE
        || h != ICON_SIZE
        || pitch < row_bytes
        || data_size < pitch * (ICON_SIZE as usize)
        || !rva::is_valid_ptr(dst_ptr)
    {
        return 0;
    }

    for y in 0..(ICON_SIZE as usize) {
        let src = unsafe { rgba.as_ptr().add(y * row_bytes) };
        let dst = (dst_ptr + y * pitch) as *mut u8;
        unsafe { std::ptr::copy_nonoverlapping(src, dst, row_bytes) };
    }
    raw_img
}

unsafe extern "win64" fn hook_load_tiled_image(
    image_creator: usize,
    info: usize,
    tiled_tex_id: u64,
    rect: *const [f32; 4],
) -> usize {
    if let Some(idx) = icon_index_from_id(tiled_tex_id) {
        let tex_mgr = read_safe::<usize>(image_creator + 0x18).unwrap_or(0);
        if rva::is_valid_ptr(tex_mgr) {
            let rgba = &atlas()[idx];
            let img = unsafe { create_scaleform_raw_image(tex_mgr, rgba) };
            if img != 0 {
                if LOGGED_SERVED.fetch_add(1, Ordering::Relaxed) < 12 {
                    sdk::log(&format!(
                        "lucia_emotes[icons]: served 128x128 custom icon #{idx} ({img:#x})"
                    ));
                }
                return img;
            }
        }
        let tpl = template_for_custom_index(idx);
        if tpl != 0 {
            let orig: unsafe extern "win64" fn(usize, usize, u64, *const [f32; 4]) -> usize =
                unsafe { std::mem::transmute(ORIG_LOAD_TILED_IMAGE.load(Ordering::Acquire)) };
            return unsafe { orig(image_creator, info, tpl, rect) };
        }
    }
    let orig: unsafe extern "win64" fn(usize, usize, u64, *const [f32; 4]) -> usize =
        unsafe { std::mem::transmute(ORIG_LOAD_TILED_IMAGE.load(Ordering::Acquire)) };
    unsafe { orig(image_creator, info, tiled_tex_id, rect) }
}

pub fn install(b: usize) {
    // Pre-rasterize all 9 icons on init so the Scaleform render thread never stalls.
    let _ = atlas();
    let raw_ok = check_bytes_or_hooked(b + RVA_RAW_IMAGE_CREATE, ENTRY_RAW_IMAGE_CREATE);
    HAVE_RAW_IMAGE_CREATE.store(raw_ok, Ordering::Release);
    if !raw_ok {
        sdk::log("lucia_emotes[icons]: RawImage::Create mismatch — falling back to stock wheel icon");
        return;
    }
    let ok0 = unsafe {
        detour::detour_or_chain(
            b + RVA_TILED_TEX_STREAM_REQ,
            ENTRY_TILED_TEX_STREAM_REQ,
            &[],
            hook_tiled_tex_stream_req as *const () as usize,
            &ORIG_STREAM_REQ,
        )
    };
    let ok1 = unsafe {
        detour::detour_or_chain(
            b + RVA_FIND_TILED_TEX,
            ENTRY_FIND_TILED_TEX,
            &[],
            hook_find_tiled_tex as *const () as usize,
            &ORIG_FIND_TILED_TEX,
        )
    };
    let ok2 = unsafe {
        detour::detour_or_chain(
            b + RVA_LOAD_TILED_IMAGE,
            ENTRY_LOAD_TILED_IMAGE,
            &[],
            hook_load_tiled_image as *const () as usize,
            &ORIG_LOAD_TILED_IMAGE,
        )
    };
    let ready = ok0.is_ok() && ok1.is_ok() && ok2.is_ok();
    HOOKS_OK.store(ready, Ordering::Release);
    sdk::log(&format!(
        "lucia_emotes[icons]: hooks placed (stream_req={ok0:?}, find={ok1:?}, load={ok2:?})"
    ));
}

// ============================================================================
// Crisp 4x4 MSAA Procedural Vector Wheel Icons (GTA VI Monochrome + Vice Accent)
// ============================================================================

#[inline]
fn sd_circle(px: f32, py: f32, cx: f32, cy: f32, r: f32) -> f32 {
    ((px - cx).hypot(py - cy)) - r
}

#[inline]
fn sd_seg(px: f32, py: f32, ax: f32, ay: f32, bx: f32, by: f32, r: f32) -> f32 {
    let pax = px - ax;
    let pay = py - ay;
    let bax = bx - ax;
    let bay = by - ay;
    let h = ((pax * bax + pay * bay) / (bax * bax + bay * bay).max(1e-6)).clamp(0.0, 1.0);
    (pax - bax * h).hypot(pay - bay * h) - r
}

#[inline]
fn sd_ring(px: f32, py: f32, cx: f32, cy: f32, r: f32, thick: f32) -> f32 {
    (((px - cx).hypot(py - cy)) - r).abs() - thick
}

#[inline]
fn sd_heart(px: f32, py: f32, cx: f32, cy: f32, s: f32) -> f32 {
    let x = ((px - cx) / s).abs();
    let y = -(py - cy) / s + 0.35;
    if y + x > 1.0 {
        ((x - 0.25).hypot(y - 0.75) - 0.3535) * s
    } else {
        let d1 = (x * x + (y - 1.0).powi(2)).min(
            let_proj(x, y),
        );
        let sign = if x - y > 0.0 { 1.0 } else { -1.0 };
        d1.sqrt() * sign * s
    }
}

#[inline]
fn let_proj(x: f32, y: f32) -> f32 {
    let m = 0.5 * (x + y).max(0.0);
    (x - m).powi(2) + (y - m).powi(2)
}

#[inline]
fn sd_star5(px: f32, py: f32, cx: f32, cy: f32, r_outer: f32, r_inner: f32) -> f32 {
    let dx = px - cx;
    let dy = py - cy;
    let a = dy.atan2(dx) + std::f32::consts::FRAC_PI_2;
    let sector = std::f32::consts::TAU / 5.0;
    let m = ((a % sector) + sector) % sector;
    let half = sector * 0.5;
    let t = (m - half).abs() / half; // 0 = inner valley, 1 = outer tip
    let target_r = r_inner + (r_outer - r_inner) * t * t;
    dx.hypot(dy) - target_r
}

/// Evaluates `(r, g, b, a)` in `0.0..=1.0` at normalized icon coordinates `(-1.0..=1.0)`.
fn sample_icon(kind: IconKind, x: f32, y: f32) -> [f32; 4] {
    // Subtle dark translucent badge behind every glyph so white silhouettes pop cleanly on the wheel.
    let bg_d = sd_circle(x, y, 0.0, 0.0, 0.84);
    let ring_d = sd_ring(x, y, 0.0, 0.0, 0.82, 0.032);

    let (accent, fg_d) = match kind {
        // Stylized peach / twin curves + motion wave arcs (Twerk)
        IconKind::Twerk => {
            let l_cheek = sd_circle(x, y, -0.22, 0.08, 0.34);
            let r_cheek = sd_circle(x, y, 0.22, 0.08, 0.34);
            let top_dip = sd_circle(x, y, 0.0, -0.18, 0.22);
            let body = l_cheek.min(r_cheek).max(-sd_seg(x, y, 0.0, -0.05, 0.0, 0.45, 0.025));
            let base = body.min(top_dip.max(y + 0.10));
            // Motion shake arcs on left and right
            let wave_l = sd_ring(x, y, -0.26, 0.08, 0.47, 0.035).max(x + 0.56);
            let wave_r = sd_ring(x, y, 0.26, 0.08, 0.47, 0.035).max(-x + 0.56);
            ([1.0, 0.42, 0.72], base.min(wave_l).min(wave_r))
        }
        // Stylized dancing silhouette (curved torso, raised arm, arched hip)
        IconKind::Dance => {
            let head = sd_circle(x, y, 0.06, -0.52, 0.13);
            let torso = sd_seg(x, y, 0.04, -0.36, -0.08, 0.05, 0.085);
            let hip = sd_circle(x, y, -0.10, 0.08, 0.13);
            let leg_l = sd_seg(x, y, -0.10, 0.12, -0.24, 0.58, 0.065);
            let leg_r = sd_seg(x, y, -0.04, 0.12, 0.22, 0.56, 0.065);
            let arm_l = sd_seg(x, y, 0.02, -0.30, -0.36, -0.54, 0.055);
            let arm_r = sd_seg(x, y, 0.06, -0.28, 0.38, -0.06, 0.055);
            let d = head.min(torso).min(hip).min(leg_l).min(leg_r).min(arm_l).min(arm_r);
            ([0.98, 0.52, 0.92], d)
        }
        // Confident hand-on-hip model pose silhouette
        IconKind::Pose => {
            let head = sd_circle(x, y, 0.0, -0.54, 0.13);
            let torso = sd_seg(x, y, 0.0, -0.38, 0.06, 0.06, 0.085);
            let hip = sd_circle(x, y, 0.08, 0.08, 0.12);
            let leg_l = sd_seg(x, y, 0.04, 0.12, -0.12, 0.58, 0.065);
            let leg_r = sd_seg(x, y, 0.10, 0.12, 0.16, 0.58, 0.065);
            let arm_l = sd_seg(x, y, -0.04, -0.30, -0.30, -0.06, 0.052)
                .min(sd_seg(x, y, -0.30, -0.06, -0.04, 0.06, 0.052));
            let arm_r = sd_seg(x, y, 0.04, -0.30, 0.32, -0.10, 0.052)
                .min(sd_seg(x, y, 0.32, -0.10, 0.12, 0.08, 0.052));
            let d = head.min(torso).min(hip).min(leg_l).min(leg_r).min(arm_l).min(arm_r);
            ([0.65, 0.85, 1.0], d)
        }
        // Arched floor / kneeling lounge silhouette
        IconKind::Floor => {
            let head = sd_circle(x, y, -0.36, -0.16, 0.12);
            let torso = sd_seg(x, y, -0.24, -0.06, 0.18, -0.08, 0.08);
            let hip = sd_circle(x, y, 0.22, -0.06, 0.13);
            let arm = sd_seg(x, y, -0.20, -0.04, -0.30, 0.36, 0.055);
            let thigh = sd_seg(x, y, 0.22, -0.02, 0.14, 0.36, 0.07);
            let shin = sd_seg(x, y, 0.14, 0.36, 0.48, 0.36, 0.055);
            let floor = sd_seg(x, y, -0.52, 0.44, 0.54, 0.44, 0.032);
            let d = head.min(torso).min(hip).min(arm).min(thigh).min(shin).min(floor);
            ([1.0, 0.58, 0.45], d)
        }
        // High-heel / tease flame diamond
        IconKind::Tease => {
            let h = sd_heart(x, y, 0.0, 0.02, 0.55);
            let spark = sd_star5(x, y, 0.36, -0.34, 0.18, 0.06);
            ([1.0, 0.30, 0.55], h.min(spark))
        }
        // Kiss / Flirt lips + heart accent
        IconKind::Flirt => {
            let upper_l = sd_circle(x, y, -0.18, -0.06, 0.20);
            let upper_r = sd_circle(x, y, 0.18, -0.06, 0.20);
            let lower = sd_circle(x, y, 0.0, 0.06, 0.32).max(-y + 0.02);
            let slit = sd_seg(x, y, -0.34, 0.01, 0.34, 0.01, 0.035);
            let lips = (upper_l.min(upper_r).max(y - 0.02)).min(lower).max(-slit);
            let heart = sd_heart(x, y, 0.36, -0.34, 0.20);
            ([1.0, 0.36, 0.64], lips.min(heart))
        }
        // Custom `.panim` star badge
        IconKind::Custom => {
            let big = sd_star5(x, y, 0.0, 0.0, 0.56, 0.24);
            let mini = sd_star5(x, y, 0.42, -0.40, 0.16, 0.06);
            ([1.0, 0.84, 0.32], big.min(mini))
        }
        // Facial Mood (winking flirty face)
        IconKind::Mood => {
            let face = sd_ring(x, y, 0.0, 0.0, 0.48, 0.048);
            let eye_l = sd_circle(x, y, -0.17, -0.12, 0.065);
            let wink_r = sd_seg(x, y, 0.08, -0.12, 0.26, -0.14, 0.042);
            let smile = sd_ring(x, y, 0.0, 0.04, 0.24, 0.042).max(-y + 0.10);
            ([0.96, 0.68, 1.0], face.min(eye_l).min(wink_r).min(smile))
        }
        // Clean Stop X
        IconKind::Stop => {
            let a = sd_seg(x, y, -0.34, -0.34, 0.34, 0.34, 0.078);
            let b = sd_seg(x, y, -0.34, 0.34, 0.34, -0.34, 0.078);
            ([1.0, 0.34, 0.34], a.min(b))
        }
    };

    let mut col = [0.0f32; 4];
    if bg_d < 0.0 {
        col = [0.07, 0.06, 0.10, 0.62];
    }
    if ring_d < 0.0 {
        col = [accent[0], accent[1], accent[2], 0.92];
    }
    if fg_d < 0.0 {
        col = [1.0, 1.0, 1.0, 1.0];
    }
    col
}

fn render_icon(kind: IconKind) -> Vec<u8> {
    let sz = ICON_SIZE as usize;
    let mut out = vec![0u8; sz * sz * 4];
    for py in 0..sz {
        for px in 0..sz {
            let mut acc = [0.0f32; 4];
            for sy in 0..4 {
                for sx in 0..4 {
                    let fx = ((px as f32 + (sx as f32 + 0.5) * 0.25) / (sz as f32)) * 2.0 - 1.0;
                    let fy = ((py as f32 + (sy as f32 + 0.5) * 0.25) / (sz as f32)) * 2.0 - 1.0;
                    let s = sample_icon(kind, fx, fy);
                    acc[0] += s[0] * s[3];
                    acc[1] += s[1] * s[3];
                    acc[2] += s[2] * s[3];
                    acc[3] += s[3];
                }
            }
            // Premultiplied RGBA8 (matches Scaleform `RawImage` & `custom_radio/icons.rs`)
            let r = (acc[0] / 16.0).clamp(0.0, 1.0);
            let g = (acc[1] / 16.0).clamp(0.0, 1.0);
            let b = (acc[2] / 16.0).clamp(0.0, 1.0);
            let a = (acc[3] / 16.0).clamp(0.0, 1.0);
            let o = (py * sz + px) * 4;
            out[o] = (r * 255.0).round() as u8;
            out[o + 1] = (g * 255.0).round() as u8;
            out[o + 2] = (b * 255.0).round() as u8;
            out[o + 3] = (a * 255.0).round() as u8;
        }
    }
    out
}
