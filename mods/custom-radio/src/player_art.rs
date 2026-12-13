//! The phone Radio player drawn as one image (`phone_app.rs` shows it as the player page's picture):
//! dark background tinted by the cover, the cover, title, artist, a progress bar with times, and the
//! previous / play-pause / next buttons. Text is drawn by GDI (anti-aliased mask), shapes by 4x4 supersampling.

use std::sync::Mutex;

/// Player image size (portrait 1:2, the shape of its tile record's descriptor, `tile_store.rs`; opaque RGBA8).
pub const SIDE: u32 = 512;
pub const HEIGHT: u32 = 1024;
/// Side of the cover inside it; the Spotify cover is decoded at this size.
pub const COVER: u32 = 448;
const COVER_X: i32 = ((SIDE - COVER) / 2) as i32;
const COVER_Y: i32 = 150;

/// What the player shows.
pub struct PlayerView<'a> {
    pub title: &'a str,
    pub artist: &'a str,
    pub playing: bool,
    pub pos_ms: u64,
    pub dur_ms: u64,
    /// `cover_side` x `cover_side` straight RGBA.
    pub cover: &'a [u8],
    pub cover_side: u32,
}

/// Last image drawn, keyed by what it shows (the UI may load the same id more than once).
static CACHE: Mutex<Option<(u64, Vec<u8>)>> = Mutex::new(None);

pub fn render_cached(key: u64, view: &PlayerView) -> Vec<u8> {
    let mut c = CACHE.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((k, px)) = c.as_ref()
        && *k == key
    {
        return px.clone();
    }
    let px = render(view);
    *c = Some((key, px.clone()));
    px
}

pub fn render(v: &PlayerView) -> Vec<u8> {
    let n = SIDE as usize;
    let hgt = HEIGHT as usize;
    let mut img = vec![0u8; n * hgt * 4];

    // Background: the cover's average colour, darkened, fading to near black at the bottom.
    let avg = average_rgb(v.cover);
    for y in 0..hgt {
        let t = y as f32 / hgt as f32;
        let k = 0.42 * (1.0 - t) + 0.10 * t;
        let px = [
            (avg[0] * k + 10.0 * (1.0 - k)) as u8,
            (avg[1] * k + 10.0 * (1.0 - k)) as u8,
            (avg[2] * k + 12.0 * (1.0 - k)) as u8,
        ];
        for x in 0..n {
            let i = (y * n + x) * 4;
            img[i..i + 3].copy_from_slice(&px);
            img[i + 3] = 255;
        }
    }

    // Cover with rounded corners.
    blit_cover(&mut img, v.cover, v.cover_side);

    // Title, artist.
    let w = SIDE as i32;
    let ty = COVER_Y + COVER as i32 + 34;
    draw_text(&mut img, v.title, 34, 700, [255, 255, 255], (32, ty, w - 32, ty + 46), 0);
    draw_text(&mut img, v.artist, 24, 400, [190, 190, 196], (32, ty + 46, w - 32, ty + 80), 0);

    // Progress bar.
    let by = ty + 116;
    let (x0, x1) = (32.0f32, (SIDE - 32) as f32);
    let frac = if v.dur_ms > 0 { (v.pos_ms as f32 / v.dur_ms as f32).clamp(0.0, 1.0) } else { 0.0 };
    let xk = x0 + (x1 - x0) * frac;
    fill_shape(&mut img, [110, 110, 116], (x0, by as f32 - 3.0, x1, by as f32 + 3.0), |x, y| x >= x0 && x <= x1 && (y - by as f32).abs() <= 2.0);
    fill_shape(&mut img, [255, 255, 255], (x0, by as f32 - 3.0, xk, by as f32 + 3.0), |x, y| x >= x0 && x <= xk && (y - by as f32).abs() <= 2.0);
    if v.dur_ms > 0 {
        fill_shape(&mut img, [255, 255, 255], (xk - 8.0, by as f32 - 8.0, xk + 8.0, by as f32 + 8.0), |x, y| (x - xk).hypot(y - by as f32) <= 7.0);
    }
    let t_l = fmt_ms(v.pos_ms);
    let t_r = if v.dur_ms > 0 { fmt_ms(v.dur_ms) } else { "--:--".to_string() };
    draw_text(&mut img, &t_l, 16, 400, [170, 170, 176], (30, by + 10, 200, by + 30), 0);
    draw_text(&mut img, &t_r, 16, 400, [170, 170, 176], (w - 200, by + 10, w - 30, by + 30), 2);

    // Buttons: previous, play/pause, next.
    let cy = (by + 86) as f32;
    let white = [255, 255, 255];
    let cx = SIDE as f32 / 2.0;
    let side = 120.0;
    // Previous: two triangles pointing left.
    for dx in [0.0, 18.0] {
        let ax = cx - side + 2.0 - dx;
        fill_shape(&mut img, white, (ax - 19.0, cy - 15.0, ax + 1.0, cy + 15.0), |x, y| in_tri(x, y, (ax - 18.0, cy), (ax, cy - 14.0), (ax, cy + 14.0)));
    }
    // Next: two triangles pointing right.
    for dx in [0.0, 18.0] {
        let ax = cx + side - 2.0 + dx;
        fill_shape(&mut img, white, (ax - 1.0, cy - 15.0, ax + 19.0, cy + 15.0), |x, y| in_tri(x, y, (ax + 18.0, cy), (ax, cy - 14.0), (ax, cy + 14.0)));
    }
    if v.playing {
        // Pause: two bars.
        fill_shape(&mut img, white, (cx - 18.0, cy - 23.0, cx + 18.0, cy + 23.0), |x, y| (y - cy).abs() <= 22.0 && ((x - (cx - 11.0)).abs() <= 6.0 || (x - (cx + 11.0)).abs() <= 6.0));
    } else {
        fill_shape(&mut img, white, (cx - 16.0, cy - 25.0, cx + 23.0, cy + 25.0), |x, y| in_tri(x, y, (cx + 22.0, cy), (cx - 15.0, cy - 24.0), (cx - 15.0, cy + 24.0)));
    }
    img
}

fn fmt_ms(ms: u64) -> String {
    let s = ms / 1000;
    format!("{}:{:02}", s / 60, s % 60)
}

fn average_rgb(px: &[u8]) -> [f32; 3] {
    let mut sum = [0f64; 3];
    let mut n = 0f64;
    for p in px.as_chunks::<4>().0.iter().step_by(7) {
        sum[0] += p[0] as f64;
        sum[1] += p[1] as f64;
        sum[2] += p[2] as f64;
        n += 1.0;
    }
    if n == 0.0 {
        return [40.0, 40.0, 48.0];
    }
    [(sum[0] / n) as f32, (sum[1] / n) as f32, (sum[2] / n) as f32]
}

/// Cover scaled (bilinear) into the cover box, corners rounded (radius 14).
fn blit_cover(img: &mut [u8], src: &[u8], side: u32) {
    let n = SIDE as usize;
    let s = side as usize;
    if s == 0 || src.len() != s * s * 4 {
        return;
    }
    let c = COVER as f32;
    let r = 14.0f32;
    for oy in 0..COVER as usize {
        for ox in 0..COVER as usize {
            // Rounded corner coverage.
            let fx = ox as f32 + 0.5;
            let fy = oy as f32 + 0.5;
            let qx = (fx - c / 2.0).abs() - (c / 2.0 - r);
            let qy = (fy - c / 2.0).abs() - (c / 2.0 - r);
            let d = qx.max(0.0).hypot(qy.max(0.0)) - r;
            let cov = (0.5 - d).clamp(0.0, 1.0);
            if cov <= 0.0 {
                continue;
            }
            let sx = (fx / c * s as f32 - 0.5).clamp(0.0, (s - 1) as f32);
            let sy = (fy / c * s as f32 - 0.5).clamp(0.0, (s - 1) as f32);
            let (x0, y0) = (sx as usize, sy as usize);
            let (x1, y1) = ((x0 + 1).min(s - 1), (y0 + 1).min(s - 1));
            let (tx, ty) = (sx - x0 as f32, sy - y0 as f32);
            let at = |x: usize, y: usize, k: usize| src[(y * s + x) * 4 + k] as f32;
            let di = ((COVER_Y as usize + oy) * n + COVER_X as usize + ox) * 4;
            let a = (at(x0, y0, 3) * (1.0 - tx) * (1.0 - ty)
                + at(x1, y0, 3) * tx * (1.0 - ty)
                + at(x0, y1, 3) * (1.0 - tx) * ty
                + at(x1, y1, 3) * tx * ty)
                / 255.0
                * cov;
            for k in 0..3 {
                let v = at(x0, y0, k) * (1.0 - tx) * (1.0 - ty)
                    + at(x1, y0, k) * tx * (1.0 - ty)
                    + at(x0, y1, k) * (1.0 - tx) * ty
                    + at(x1, y1, k) * tx * ty;
                img[di + k] = (img[di + k] as f32 * (1.0 - a) + v * a) as u8;
            }
        }
    }
}

fn in_tri(x: f32, y: f32, a: (f32, f32), b: (f32, f32), c: (f32, f32)) -> bool {
    let s = |p: (f32, f32), q: (f32, f32)| (q.0 - p.0) * (y - p.1) - (q.1 - p.1) * (x - p.0);
    let (d1, d2, d3) = (s(a, b), s(b, c), s(c, a));
    let neg = d1 < 0.0 || d2 < 0.0 || d3 < 0.0;
    let pos = d1 > 0.0 || d2 > 0.0 || d3 > 0.0;
    !(neg && pos)
}

/// Fills where `inside(x, y)` holds, 4x4 supersampled.
fn fill_shape(img: &mut [u8], rgb: [u8; 3], bbox: (f32, f32, f32, f32), inside: impl Fn(f32, f32) -> bool) {
    let n = SIDE as usize;
    let (bx0, by0, bx1, by1) = bbox;
    let cx = |v: f32| (v.max(0.0) as usize).min(n);
    let cy = |v: f32| (v.max(0.0) as usize).min(HEIGHT as usize);
    for y in cy(by0.floor())..cy(by1.ceil() + 1.0) {
        for x in cx(bx0.floor())..cx(bx1.ceil() + 1.0) {
            let mut hits = 0u32;
            for sy in 0..4 {
                for sx in 0..4 {
                    if inside(x as f32 + (sx as f32 + 0.5) / 4.0, y as f32 + (sy as f32 + 0.5) / 4.0) {
                        hits += 1;
                    }
                }
            }
            if hits == 0 {
                continue;
            }
            let a = hits as f32 / 16.0;
            let i = (y * n + x) * 4;
            for k in 0..3 {
                img[i + k] = (img[i + k] as f32 * (1.0 - a) + rgb[k] as f32 * a) as u8;
            }
        }
    }
}

// --- GDI text ---

#[repr(C)]
struct BitmapInfoHeader {
    size: u32,
    width: i32,
    height: i32,
    planes: u16,
    bit_count: u16,
    compression: u32,
    size_image: u32,
    x_ppm: i32,
    y_ppm: i32,
    clr_used: u32,
    clr_important: u32,
}

#[repr(C)]
struct BitmapInfo {
    header: BitmapInfoHeader,
    colors: [u32; 1],
}

#[repr(C)]
struct Rect {
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
}

#[link(name = "gdi32")]
unsafe extern "system" {
    fn CreateCompatibleDC(hdc: isize) -> isize;
    fn CreateDIBSection(hdc: isize, bmi: *const BitmapInfo, usage: u32, bits: *mut *mut u8, section: isize, offset: u32) -> isize;
    fn SelectObject(hdc: isize, obj: isize) -> isize;
    fn DeleteObject(obj: isize) -> i32;
    fn DeleteDC(hdc: isize) -> i32;
    fn CreateFontW(
        h: i32, w: i32, esc: i32, orient: i32, weight: i32, italic: u32, underline: u32, strike: u32,
        charset: u32, out_prec: u32, clip_prec: u32, quality: u32, pitch: u32, face: *const u16,
    ) -> isize;
    fn SetTextColor(hdc: isize, color: u32) -> u32;
    fn SetBkMode(hdc: isize, mode: i32) -> i32;
    fn GdiFlush() -> i32;
}

#[link(name = "user32")]
unsafe extern "system" {
    fn DrawTextW(hdc: isize, text: *const u16, len: i32, rect: *mut Rect, format: u32) -> i32;
}

/// Draws one line of `text` (ellipsis when too long) in `rect`, as an anti-aliased mask blended in `rgb`.
fn draw_text(img: &mut [u8], text: &str, px: i32, weight: i32, rgb: [u8; 3], rect: (i32, i32, i32, i32), align: u32) {
    let (l, t, r, b) = rect;
    let (w, h) = (r - l, b - t);
    if w <= 0 || h <= 0 || text.is_empty() {
        return;
    }
    unsafe {
        let dc = CreateCompatibleDC(0);
        if dc == 0 {
            return;
        }
        let bmi = BitmapInfo {
            header: BitmapInfoHeader {
                size: std::mem::size_of::<BitmapInfoHeader>() as u32,
                width: w,
                height: -h,
                planes: 1,
                bit_count: 32,
                compression: 0,
                size_image: 0,
                x_ppm: 0,
                y_ppm: 0,
                clr_used: 0,
                clr_important: 0,
            },
            colors: [0],
        };
        let mut bits: *mut u8 = std::ptr::null_mut();
        let bmp = CreateDIBSection(dc, &bmi, 0, &mut bits, 0, 0);
        if bmp == 0 || bits.is_null() {
            DeleteDC(dc);
            return;
        }
        let old_bmp = SelectObject(dc, bmp);
        let face: Vec<u16> = "Segoe UI".encode_utf16().chain(std::iter::once(0)).collect();
        // ANTIALIASED_QUALITY (grey mask, no ClearType colour fringes).
        let font = CreateFontW(-px, 0, 0, 0, weight, 0, 0, 0, 1, 0, 0, 4, 0, face.as_ptr());
        let old_font = SelectObject(dc, font);
        SetTextColor(dc, 0x00FF_FFFF);
        SetBkMode(dc, 1); // TRANSPARENT over the zeroed DIB
        let wide: Vec<u16> = text.encode_utf16().collect();
        let mut rc = Rect { left: 0, top: 0, right: w, bottom: h };
        // DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS | DT_NOPREFIX | (DT_RIGHT)
        let fmt = 0x20 | 0x04 | 0x8000 | 0x800 | align;
        DrawTextW(dc, wide.as_ptr(), wide.len() as i32, &mut rc, fmt);
        GdiFlush();
        let n = SIDE as usize;
        for y in 0..h as usize {
            let dy = t as usize + y;
            if dy >= HEIGHT as usize {
                break;
            }
            for x in 0..w as usize {
                let dx = l as usize + x;
                if dx >= n {
                    break;
                }
                let m = *bits.add((y * w as usize + x) * 4 + 1) as f32 / 255.0;
                if m <= 0.0 {
                    continue;
                }
                let i = (dy * n + dx) * 4;
                for k in 0..3 {
                    img[i + k] = (img[i + k] as f32 * (1.0 - m) + rgb[k] as f32 * m) as u8;
                }
            }
        }
        SelectObject(dc, old_font);
        DeleteObject(font);
        SelectObject(dc, old_bmp);
        DeleteObject(bmp);
        DeleteDC(dc);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renders_an_opaque_player_with_text_and_buttons() {
        let cover = vec![200u8; 128 * 128 * 4];
        let v = PlayerView {
            title: "Sera's Confession",
            artist: "Hazbin Hotel",
            playing: true,
            pos_ms: 66_000,
            dur_ms: 120_000,
            cover: &cover,
            cover_side: 128,
        };
        let px = render(&v);
        assert_eq!(px.len(), (SIDE * HEIGHT * 4) as usize);
        assert!(px.chunks_exact(4).all(|p| p[3] == 255));
        // Some white pixels below the cover (text / bar / buttons).
        let below = &px[((COVER_Y as usize + COVER as usize + 20) * SIDE as usize * 4)..];
        assert!(below.chunks_exact(4).any(|p| p[0] > 240 && p[1] > 240 && p[2] > 240));
        // Preview for review: CR_PLAYER_PREVIEW=<file.ppm>.
        if let Ok(path) = std::env::var("CR_PLAYER_PREVIEW") {
            let mut out = format!("P6 {SIDE} {HEIGHT} 255\n").into_bytes();
            for p in px.chunks_exact(4) {
                out.extend_from_slice(&p[..3]);
            }
            let _ = std::fs::write(path, out);
        }
    }
}
