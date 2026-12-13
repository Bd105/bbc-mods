//! User-provided Radio Wheel station icons (`icon = <URL or path>` in `stations.ini`).
//!
//! Images are fetched (WinHTTP, cached under `custom-radios\cache\icons\` for offline use) or read from disk and
//! decoded with the pure-Rust `image` crate (PNG / JPEG / WebP / GIF / BMP / ICO) — no WIC codecs, so it behaves the
//! same on Windows and under Wine / Proton. Unix paths (`/home/...`, `~/...`) are mapped onto Wine's `Z:` drive.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

use image::imageops::FilterType;

use crate::config::Station;
use crate::native_stations::MAX_NATIVE_STATIONS;

const MAX_ICON_BYTES: usize = 16 * 1024 * 1024;

#[derive(Clone)]
enum Slot {
    None,
    Pending,
    Ready(Arc<Vec<u8>>),
    Failed,
}

static SLOTS: Mutex<Vec<Slot>> = Mutex::new(Vec::new());
static GENERATION: AtomicU32 = AtomicU32::new(0);

/// Records which stations have a custom icon and loads them in the background. Call on (re)load, before the
/// native stations are registered / refreshed so they get their per-station icon ids.
pub fn configure(stations: &[Station], root_dir: &Path) {
    let generation = GENERATION.fetch_add(1, Ordering::AcqRel) + 1;
    let specs: Vec<Option<String>> =
        stations.iter().take(MAX_NATIVE_STATIONS).map(|s| s.icon.clone().filter(|i| !i.trim().is_empty())).collect();
    *SLOTS.lock().unwrap_or_else(|e| e.into_inner()) =
        specs.iter().map(|s| if s.is_some() { Slot::Pending } else { Slot::None }).collect();

    let root = root_dir.to_path_buf();
    let names: Vec<String> = stations.iter().map(|s| s.name.clone()).collect();
    let _ = std::thread::Builder::new().name("custom-radio-icons".into()).spawn(move || {
        for (i, spec) in specs.into_iter().enumerate() {
            let Some(spec) = spec else { continue };
            let result = load_icon(&spec, &root, crate::icons::ICON_SIZE);
            if GENERATION.load(Ordering::Acquire) != generation {
                return;
            }
            let slot = match result {
                Ok(px) => {
                    tracing::info!("custom-radio icons: loaded icon for [{}] from {spec}", names[i]);
                    Slot::Ready(Arc::new(px))
                }
                Err(e) => {
                    tracing::warn!("custom-radio icons: icon for [{}] ({spec}) failed: {e}", names[i]);
                    Slot::Failed
                }
            };
            if let Some(s) = SLOTS.lock().unwrap_or_else(|e| e.into_inner()).get_mut(i) {
                *s = slot;
            }
        }
    });
}

/// Whether station `idx` (0-based) has an `icon = ...` configured (it then gets its own icon id).
pub fn has_icon(idx: usize) -> bool {
    SLOTS.lock().unwrap_or_else(|e| e.into_inner()).get(idx).is_some_and(|s| !matches!(s, Slot::None))
}

/// Premultiplied `ICON_SIZE`² RGBA8 pixels of station `idx`, once loaded.
pub fn pixels(idx: usize) -> Option<Arc<Vec<u8>>> {
    match SLOTS.lock().unwrap_or_else(|e| e.into_inner()).get(idx) {
        Some(Slot::Ready(px)) => Some(Arc::clone(px)),
        _ => None,
    }
}

/// Which of the two per-station icon id banks is current. Flips on every (re)load so the wheel, which keeps
/// the image it loaded for an id, shows changed icons after "Reload Stations".
pub fn bank() -> usize {
    (GENERATION.load(Ordering::Acquire) & 1) as usize
}

fn load_icon(spec: &str, root: &Path, size: u32) -> Result<Vec<u8>, String> {
    let spec = spec.trim().trim_matches('"');
    let bytes = if is_url(spec) { fetch_cached(spec, root)? } else { read_file(&resolve_path(spec, root))? };
    decode_icon(&bytes, size)
}

fn is_url(spec: &str) -> bool {
    let l = spec.to_ascii_lowercase();
    l.starts_with("http://") || l.starts_with("https://")
}

/// Resolves `file://` URIs, `~/` and absolute Unix paths (Wine `Z:` drive), and paths relative to `root`.
pub fn resolve_path(spec: &str, root: &Path) -> PathBuf {
    let mut s = spec.to_string();
    if let Some(rest) = s.strip_prefix("file://") {
        s = percent_decode(rest);
        // `file:///C:/x` -> `C:/x`
        if s.len() > 3 && s.starts_with('/') && s.as_bytes()[2] == b':' {
            s.remove(0);
        }
    }
    if let Some(rest) = s.strip_prefix("~/")
        && let Some(home) = unix_home()
    {
        s = format!("{home}/{rest}");
    }
    let p = PathBuf::from(&s);
    if s.starts_with('/') && !s.starts_with("//") && !p.is_file() {
        // Under Wine / Proton the Linux root file system is the `Z:` drive.
        return PathBuf::from(format!("Z:{}", s.replace('/', "\\")));
    }
    if p.is_relative() { root.join(p) } else { p }
}

/// The Linux home directory as a Unix path (Wine exports it as `WINEHOMEDIR=\??\Z:\home\user`).
fn unix_home() -> Option<String> {
    if let Ok(h) = std::env::var("WINEHOMEDIR") {
        let h = h.trim_start_matches(r"\??\");
        let h = h.strip_prefix("Z:").or_else(|| h.strip_prefix("z:")).unwrap_or(h);
        return Some(h.replace('\\', "/"));
    }
    std::env::var("HOME").ok().or_else(|| std::env::var("USERPROFILE").ok())
}

fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%'
            && i + 2 < b.len()
            && let Ok(v) = u8::from_str_radix(&s[i + 1..i + 3], 16)
        {
            out.push(v);
            i += 3;
            continue;
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn read_file(path: &Path) -> Result<Vec<u8>, String> {
    let meta = std::fs::metadata(path).map_err(|e| format!("{}: {e}", path.display()))?;
    if meta.len() as usize > MAX_ICON_BYTES {
        return Err(format!("{}: file too large", path.display()));
    }
    std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))
}

/// Downloads `url`, keeping a copy in `cache\icons\` that is used when the download fails (offline / server down).
fn fetch_cached(url: &str, root: &Path) -> Result<Vec<u8>, String> {
    let cache = root.join("cache").join("icons").join(format!("{:016x}.img", fnv1a(url.as_bytes())));
    match crate::util::http_request("GET", url, &[("Accept", "image/*")], None, 10_000) {
        Ok(r) if (200..300).contains(&r.status) && !r.body.is_empty() && r.body.len() <= MAX_ICON_BYTES => {
            if std::fs::read(&cache).ok().as_deref() != Some(&r.body[..]) {
                if let Some(dir) = cache.parent() {
                    let _ = std::fs::create_dir_all(dir);
                }
                let _ = std::fs::write(&cache, &r.body);
            }
            Ok(r.body)
        }
        other => {
            let why = match other {
                Ok(r) => format!("HTTP {}", r.status),
                Err(e) => e,
            };
            std::fs::read(&cache).map_err(|_| format!("download failed ({why}) and no cached copy"))
        }
    }
}

fn fnv1a(data: &[u8]) -> u64 {
    data.iter().fold(0xcbf2_9ce4_8422_2325, |h, &b| (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3))
}

/// Decodes any supported image, fits it (aspect preserved, transparent letterbox) into `size`² and returns
/// premultiplied RGBA8 (like the built-in icons, so transparent logos have clean edges).
pub fn decode_icon(bytes: &[u8], size: u32) -> Result<Vec<u8>, String> {
    let img = image::load_from_memory(bytes).map_err(|e| format!("decode: {e}"))?.to_rgba8();
    let (w, h) = img.dimensions();
    if w == 0 || h == 0 {
        return Err("empty image".into());
    }
    let scale = size as f32 / w.max(h) as f32;
    let (nw, nh) = (((w as f32 * scale).round() as u32).clamp(1, size), ((h as f32 * scale).round() as u32).clamp(1, size));
    let resized = image::imageops::resize(&img, nw, nh, FilterType::Lanczos3);

    let mut canvas = image::RgbaImage::new(size, size);
    image::imageops::overlay(&mut canvas, &resized, i64::from((size - nw) / 2), i64::from((size - nh) / 2));
    let mut px = canvas.into_raw();
    for p in px.chunks_exact_mut(4) {
        let a = u16::from(p[3]);
        for c in &mut p[..3] {
            *c = ((u16::from(*c) * a + 127) / 255) as u8;
        }
    }
    Ok(px)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_wide_png_letterboxed_and_premultiplied() {
        let mut src = image::RgbaImage::from_pixel(200, 100, image::Rgba([255, 0, 0, 255]));
        src.put_pixel(0, 0, image::Rgba([255, 255, 255, 128]));
        let mut png = Vec::new();
        src.write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png).unwrap();

        let px = decode_icon(&png, 128).unwrap();
        assert_eq!(px.len(), 128 * 128 * 4);
        let at = |x: usize, y: usize| &px[(y * 128 + x) * 4..(y * 128 + x) * 4 + 4];
        assert_eq!(at(64, 5), [0, 0, 0, 0], "letterbox above a 2:1 image must be transparent");
        assert_eq!(at(64, 64), [255, 0, 0, 255]);
        assert!(decode_icon(b"not an image", 128).is_err());
    }

    #[test]
    fn resolves_relative_file_uri_and_unix_paths() {
        let root = Path::new(r"C:\games\custom-radios");
        assert_eq!(resolve_path(r"icons\a.png", root), root.join(r"icons\a.png"));
        assert_eq!(resolve_path(r"D:\pics\a.png", root), PathBuf::from(r"D:\pics\a.png"));
        assert_eq!(resolve_path("file:///D:/my%20pics/a.png", root), PathBuf::from("D:/my pics/a.png"));
        assert_eq!(resolve_path("/home/me/a b.png", root), PathBuf::from(r"Z:\home\me\a b.png"));
        assert_eq!(resolve_path("file:///home/me/a.png", root), PathBuf::from(r"Z:\home\me\a.png"));
    }
}
