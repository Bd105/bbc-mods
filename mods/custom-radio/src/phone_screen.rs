//! Our own phone screen for the Radio player.
//!
//! UI scenes are RBF0 files read by `parRbfReader` (ctor `0x1416B3200(reader, fiStream*, settings*)`). The
//! stream it gets is a buffered stream whose 0x1000 byte buffer already holds the file's start:
//! `+0x10` buffer, `+0x20` u32 read position (4: the magic was checked), `+0x24` u32 bytes in the buffer,
//! `+0x28` buffer size (logged live on 1.0.2.1). While the Radio app opens, the stock Weather app's scene is
//! swapped in that buffer, once, for ours (`assets/phone_player_screen.xml`, built to RBF0 with vicerpf's
//! `mod pack`): a black page, one image stretched over the whole phone (`Stretch = FILL`) bound to
//! `UiCustomRadio._player*` (routed to our root by `phone_app.rs`), and our own native prompts (A, D-Pad, R3,
//! B) sending `CELLPHONE` events. Nothing on disk changes; the Weather app opened on its own is untouched.

use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};

use crate::sdk::{self, read};

const RVA_RBF_READER_CTOR: usize = 0x016B_3200;
/// `mov rax, rcx` / `lea r9, [rip + disp32]` (disp32 at offset 6).
const ENTRY_RBF_READER_CTOR: &[u8] = &[0x48, 0x89, 0xC8, 0x4C, 0x8D, 0x0D, 0xB6, 0xE9, 0xEE, 0x04];

const OUR_SCREEN: &[u8] = include_bytes!("../assets/phone_player_screen.rbf");
/// Stock scenes our screen may stand in for: `(length, name)`. The Weather app (`to_app_weather`) has one
/// state, `app_weather_main` (47056 bytes, its first 0x1000 in the buffer), whose `exit_app` the phone
/// launcher links back to its home screen (as for Pester's Dating app), so B leaves to the home screen.
const STOCK_SCENES: [(u32, &[u8]); 1] = [(47056, b"SCRN_App_Weather")];
#[cfg(test)]
const OUR_NAME: &[u8] = b"SCRN_CustomRadio_Player";

static ORIG_CTOR: AtomicUsize = AtomicUsize::new(0);
static SWAPS: AtomicU32 = AtomicU32::new(0);
/// Swap window end (ms), set when the Radio app opens.
static ARMED_UNTIL: AtomicUsize = AtomicUsize::new(0);

pub fn install(base: usize) {
    let at = base + RVA_RBF_READER_CTOR;
    let ok = (0..ENTRY_RBF_READER_CTOR.len()).all(|i| read::<u8>(at + i) == Some(ENTRY_RBF_READER_CTOR[i]))
        && unsafe { sdk::detour(at, ENTRY_RBF_READER_CTOR, &[6], hook_ctor as *const () as usize, &ORIG_CTOR) }.is_ok();
    tracing::info!("custom-radio screen: parRbfReader ctor hook placed = {ok} (our screen {} bytes)", OUR_SCREEN.len());
}

/// The Radio app is opening: the next hosting scene read is ours (once, within 1 s: the scene is read about
/// 0.15 s after the transition; each retry arms again).
pub fn arm() {
    ARMED_UNTIL.store(sdk::ms() as usize + 1000, Ordering::Release);
}

/// The Radio app closed: the stock app's own scene again from now on.
pub fn disarm() {
    ARMED_UNTIL.store(0, Ordering::Release);
}

fn contains(hay_ptr: usize, len: usize, needle: &[u8]) -> bool {
    let Some(hay) = (0..len).map(|i| read::<u8>(hay_ptr + i)).collect::<Option<Vec<u8>>>() else { return false };
    hay.windows(needle.len()).any(|w| w == needle)
}

unsafe fn try_swap(stream: usize) {
    let buf = read::<usize>(stream + 0x10).unwrap_or(0);
    let pos = read::<u32>(stream + 0x20).unwrap_or(u32::MAX);
    let filled = read::<u32>(stream + 0x24).unwrap_or(0);
    let cap = read::<u32>(stream + 0x28).unwrap_or(0) as usize;
    if buf < 0x10000 || pos != 4 || cap < OUR_SCREEN.len() || OUR_SCREEN.len() > 0x1000 {
        return;
    }
    // A scene bigger than the buffer fills it whole (its name is in its first bytes).
    let Some(&(_, name)) = STOCK_SCENES.iter().find(|(len, _)| (*len as usize).min(cap) == filled as usize) else { return };
    if read::<u32>(buf) != Some(u32::from_le_bytes(*b"RBF0")) || !contains(buf, filled as usize, name) {
        return;
    }
    unsafe {
        std::ptr::copy_nonoverlapping(OUR_SCREEN.as_ptr(), buf as *mut u8, OUR_SCREEN.len());
        ((stream + 0x24) as *mut u32).write(OUR_SCREEN.len() as u32);
    }
    // One swap per opening: the stock Weather app opened right after must get its own scene.
    ARMED_UNTIL.store(0, Ordering::Release);
    let n = SWAPS.fetch_add(1, Ordering::Relaxed) + 1;
    tracing::info!("custom-radio screen: Radio player screen swapped in ({} bytes, #{n})", OUR_SCREEN.len());
}

unsafe extern "win64" fn hook_ctor(reader: usize, stream: usize, settings: usize) -> usize {
    let orig: unsafe extern "win64" fn(usize, usize, usize) -> usize =
        unsafe { std::mem::transmute(ORIG_CTOR.load(Ordering::Acquire)) };
    if stream > 0x10000 && (sdk::ms() as usize) < ARMED_UNTIL.load(Ordering::Acquire) {
        unsafe { try_swap(stream) };
    }
    unsafe { orig(reader, stream, settings) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn our_screen_fits_the_stream_buffer() {
        assert_eq!(&OUR_SCREEN[..4], b"RBF0");
        assert!(OUR_SCREEN.len() <= 0x1000);
        assert!(OUR_SCREEN.windows(OUR_NAME.len()).any(|w| w == OUR_NAME));
        assert!(OUR_SCREEN.windows(4).any(|w| w == b"FILL"));
        assert!(OUR_SCREEN.windows(7).any(|w| w == b"CR_PLAY"));
    }
}
