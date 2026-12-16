//! Ported from the Protagonist Swap mod alpha 1.4 (github.com/Sweet-Victory/protagonist-swap-mod, commit 7340045,
//! GPL-3.0-or-later; its hooks from Darner's callhook by TrustNo1 and contributors, GPL-3.0-or-later) for ELEVEN's
//! own character-swap menu (12-07). Reviewed line by line before the port: no network, no processes, no registry.
//! "A lead wears": a lead (Lucia or Jason) stays who they are (model, animations, phone, story
//! state) and is dressed in another character's look. Ported from the Vicky mod's
//! `playermodel.rs` (alpha 3.2), the part the released mod uses, and widened from "Lucia wears
//! cs_vicki" to either lead and any character of `settings::roster`. Game build 1.0.2.1;
//! addresses are offsets from the image's base (RVAs from the preferred base 0x140000000).
//!
//! Wherever a ped of a lead's model is dressed (`+0x2778520` dresses one that exists,
//! `+0xdc3fb0` builds one dressed), the appearance handed over is replaced by the other
//! character's look. The look's files are asked for with `+0x5bafa20`, again in every session.
//! A change of the character, of the look, or of the mod on/off asks the game to dress the
//! player at once through `+0x19e4e60`; that happens on the game's own thread, in the
//! every-frame hook.
//!
//! The wardrobe switch of each lead lets the game's own composed outfits through, but never
//! one with no body in it (the guard in `worn`). Lucia's only, as in the Vicky mod: AUTO (an
//! outfit with her own body is replaced), and the way back when the mod is off (a composed
//! outfit that holds none of her own body is replaced by her own default look). For Jason
//! nothing is done when he wears no character.

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering::Relaxed};

use super::hook::{self, Patch, Regs};
use super::mem;
use super::settings::{self, Wardrobe};

fn say(text: std::fmt::Arguments) {
    super::log(&text.to_string());
}

/// Where the game keeps its models: a key-to-number map and the models' records.
const MAP_COUNT: usize = 0x076d_5cd4;
const MAP_BUCKETS: usize = 0x076d_5cd8;
const IN_USE: usize = 0x076d_5cc0;
const RECORDS: usize = 0x076d_5c98;
const STRIDE: usize = 0x076d_5ca0;
const BUCKET: usize = 0x58;
const NO_MODEL: u32 = 0x3f_ffff;

const LOCAL_PLAYER: usize = 0x0ab5_6e38;
/// The make-the-player routine: `push rsi; push rdi; push rbx; sub rsp, 0x1c0`.
const CREATE_PLAYER: usize = 0x0267_38d0;
const CREATE_PLAYER_PROLOGUE: [u8; 10] = [0x56, 0x57, 0x53, 0x48, 0x81, 0xEC, 0xC0, 0x01, 0x00, 0x00];
const APPLY_OUTFIT: usize = 0x0277_8520;
const APPLY_OUTFIT_PROLOGUE: [u8; 19] = [0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53, 0x48, 0x81, 0xEC, 0x08, 0x01, 0x00, 0x00];
const BUILD_PED: usize = 0x00dc_3fb0;
const BUILD_PED_PROLOGUE: [u8; 14] = [0x41, 0x57, 0x41, 0x56, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53, 0x48, 0x83, 0xEC, 0x60];
/// The call of the dress routine in the game's wrapper `+0x19e4e60`.
const WRAPPER_DRESS_SITE: usize = 0x019e_4ec8;
/// The game's every-frame removal of peds: `call +0xc4ce10` at `+0x21f1fe4`.
const EVERY_FRAME_SITE: usize = 0x021f_1fe4;
const EVERY_FRAME_TARGET: usize = 0x00c4_ce10;
const DEFAULT_LOOK: usize = 0x05b5_6080;
const LOAD_LOOK: usize = 0x05ba_fa20;
/// Non-blocking look/model streaming request (`strModelRequest::Request`, 15 normal gameplay
/// callers plus `+0x5bafabe` inside `LOAD_LOOK`). Queues assets without stalling in
/// `LoadAllRequestedObjects` (`+0x59634c0`) or forcing `+0x1db7ca0` -> `+0x279f920(1, 1)`.
const REQUEST_LOOK_ASYNC: usize = 0x007a_0f90;
const REQUEST_LOOK_ASYNC_PROLOGUE: [u8; 16] =
    [0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53, 0x48, 0x83, 0xEC, 0x38];
/// Dynamic outfit dependency streaming module (`0x148fe3da0`, vtable `0x1461ce720`):
/// - `OUTFIT_DEP_REMOVE` (`vtable[+0xe8]`) removes a local slot and returns it to the pool free list
///   (`0x144ea5b80`), which writes the 64-bit `free_head` pointer over `[slot+0x00..0x08]` while
///   leaving `[slot+0x08] == NULL`. Calling it twice on an already-freed slot reads the upper 32
///   bits of `free_head` as `count` and crashes dereferencing `[slot+0x08]` at `+0x23cce3d`.
/// - `OUTFIT_DEP_HAS_SLOT` (`vtable[+0xf0]`) acquires the module's own read lock (`[this+0x38]`)
///   and checks whether `local_slot` is currently allocated in `[this+0xa0]`.
const OUTFIT_DEP_REMOVE: usize = 0x023c_ccf0;
const OUTFIT_DEP_REMOVE_PROLOGUE: [u8; 16] =
    [0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53, 0x48, 0x83, 0xEC, 0x58];
const OUTFIT_DEP_HAS_SLOT: usize = 0x023c_d160;
const OUTFIT_DEP_HAS_SLOT_PROLOGUE: [u8; 16] =
    [0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53, 0x48, 0x83, 0xEC, 0x28];
const OUTFIT_RECORD_OF: usize = 0x0277_8940;
const DRESS: usize = 0x019e_4e60;
/// Where a model record keeps the hash its outfits are filed under.
const RECORD_WARDROBE: usize = 0x21c;
/// A character has at most this many looks, as far as is looked.
const MOST_LOOKS: usize = 128;

const LUCIA_KEY: u64 = 0x6b13_b6b4_3f95_9856;
const JASON_KEY: u64 = 0xfbf1_dae4_1545_b75d;

/// Lucia's own body parts (bodypart components of her wardrobe that cs_vicki's has not).
#[rustfmt::skip]
const LUCIA_BODY: [u32; 28] = [
    0x0156_dbab, 0x06be_d6f8, 0x07d2_7af3, 0x144e_6ee3, 0x1c2a_333b, 0x1da9_07af, 0x202c_c73f, 0x343c_3d48,
    0x4086_335a, 0x492e_ee75, 0x4940_0ca6, 0x5ba5_864b, 0x5ca5_6403, 0x5f68_91a8, 0x6675_a3a8, 0x998d_7603,
    0x9b09_8d4e, 0xa4ee_28a8, 0xabc6_37da, 0xb669_3d58, 0xc4a5_0ff5, 0xc692_bc3f, 0xcd0b_9b15, 0xdc18_0dce,
    0xdd50_0b66, 0xdde9_3772, 0xf058_5a87, 0xf4bb_0664,
];

static BASE: AtomicUsize = AtomicUsize::new(0);
static WEARS_SAID: AtomicU64 = AtomicU64::new(0);
static WEARS_LAST: Mutex<Option<((u64, [u8; 12], u8, u32), std::time::Instant)>> = Mutex::new(None);
static WEARS_SKIPPED: AtomicU64 = AtomicU64::new(0);
const WEARS_RUN: std::time::Duration = std::time::Duration::from_millis(1000);
/// A look's pieces: {component, wardrobe} pairs.
type Pieces = Vec<(u32, u32)>;
/// The pieces of the looks read this session, by look id and filed hash. Emptied when a
/// session starts.
static PIECES_SEEN: Mutex<Vec<((u32, u32), Option<Pieces>)>> = Mutex::new(Vec::new());
/// The game's outfits the guard has replaced this session (id, filed), each said once.
static GUARDED: Mutex<Vec<(u32, u32)>> = Mutex::new(Vec::new());
/// Set while our own code runs on the game's thread in the every-frame hook.
static IN_TICK: AtomicBool = AtomicBool::new(false);
static TICKS: AtomicU64 = AtomicU64::new(0);

/// How it stands with the character a lead is to wear, for the menu.
pub const NOT_YET: usize = 0;
pub const READY: usize = 1;
pub const NO_LOOKS: usize = 2;
pub const NOT_FOUND: usize = 3;

/// One of the two leads, and what is known of the character they wear.
pub struct Lead {
    index: usize,
    name: &'static str,
    key: u64,
    /// The lead's own model: its record and number, and its own default look (16 bytes of
    /// ours); 0 until the game's model map has it.
    record: AtomicUsize,
    number: AtomicUsize,
    own_look: AtomicUsize,
    /// The 16 bytes of ours that hold the other character's look, handed to the game.
    look: AtomicUsize,
    /// The character those bytes are of (its model key; 0: none taken yet), the hash its looks
    /// are filed under, how many looks it has, and how it stands ([`READY`], ...).
    other: AtomicU64,
    /// That character's own model (number and record), for "swap places": peds of it are
    /// dressed as the lead. `NO_MODEL` and 0 while no character is taken.
    other_number: AtomicUsize,
    other_record: AtomicUsize,
    /// Cleared when a session starts: the lead's own look's files are then asked for again
    /// for the character's model.
    stand_in_asked: AtomicBool,
    filed: AtomicUsize,
    looks: AtomicUsize,
    status: AtomicUsize,
    busy: AtomicBool,
    /// Cleared when a session starts: the look's files are then asked for again.
    loaded: AtomicBool,
    /// The pieces of the look the lead wears now (the other character's body and clothes), for
    /// the guard against outfits with no body. Empty: not known.
    wearing_pieces: Mutex<Pieces>,
    /// What the every-frame hook last acted on: the character's key, the look, whether off.
    seen: Mutex<Option<(u64, usize, bool)>>,
}

impl Lead {
    const fn new(index: usize, name: &'static str, key: u64) -> Lead {
        Lead {
            index,
            name,
            key,
            record: AtomicUsize::new(0),
            number: AtomicUsize::new(NO_MODEL as usize),
            own_look: AtomicUsize::new(0),
            look: AtomicUsize::new(0),
            other: AtomicU64::new(0),
            other_number: AtomicUsize::new(NO_MODEL as usize),
            other_record: AtomicUsize::new(0),
            stand_in_asked: AtomicBool::new(false),
            filed: AtomicUsize::new(0),
            looks: AtomicUsize::new(0),
            status: AtomicUsize::new(NOT_YET),
            busy: AtomicBool::new(false),
            loaded: AtomicBool::new(true),
            wearing_pieces: Mutex::new(Vec::new()),
            seen: Mutex::new(None),
        }
    }
}

static LEADS: [Lead; settings::LEADS] = [Lead::new(0, "Lucia", LUCIA_KEY), Lead::new(1, "Jason", JASON_KEY)];

/// For the menu: how many looks the character a lead wears has (0: not known yet).
#[allow(dead_code)]
pub fn looks(lead: usize) -> usize {
    let l = &LEADS[lead];
    if l.other.load(Relaxed) == settings::character(lead).key { l.looks.load(Relaxed) } else { 0 }
}

/// For the menu: how it stands with the character a lead is to wear.
#[allow(dead_code)]
pub fn status(lead: usize) -> usize {
    let l = &LEADS[lead];
    if l.other.load(Relaxed) == settings::character(lead).key { l.status.load(Relaxed) } else { NOT_YET }
}

fn at(rva: usize) -> usize {
    BASE.load(Relaxed) + rva
}

#[derive(Clone, Copy)]
struct Model {
    number: u32,
    record: usize,
}

fn record_of(number: u32) -> Option<usize> {
    if number == NO_MODEL {
        return None;
    }
    let in_use = mem::u64(at(IN_USE))? as usize;
    if mem::u8(in_use + (number >> 3) as usize)? >> (number & 7) & 1 == 0 {
        return None;
    }
    let records = mem::u64(at(RECORDS))? as usize;
    let stride = mem::u32(at(STRIDE))? as usize;
    if records == 0 {
        return None;
    }
    let record = mem::u64(records + number as usize * stride)? as usize;
    (record != 0).then_some(record)
}

/// The model of `key`, the way the game's own lookup goes through its map.
fn lookup(key: u64) -> Option<Model> {
    let buckets = u64::from(mem::u32(at(MAP_COUNT))?);
    if key == 0 || buckets == 0 {
        return None;
    }
    let bucket = at(MAP_BUCKETS) + (key % buckets) as usize * BUCKET;
    let entries = (mem::u32(bucket + 4)? as usize).min(1 << 20);
    let (keys, numbers) = (mem::u64(bucket + 8)? as usize, mem::u64(bucket + 0x18)? as usize);
    let i = (0..entries).find(|&i| mem::u64(keys + i * 8) == Some(key))?;
    let number = mem::u32(numbers + i * 4)? & NO_MODEL;
    Some(Model { number, record: record_of(number)? })
}

fn local_player() -> u64 {
    mem::u64(at(LOCAL_PLAYER)).unwrap_or(0)
}

type DefaultLook = unsafe extern "C" fn(*mut u8, u32, u32);
type LoadLook = unsafe extern "C" fn(*mut u8, u32, *const u8, u8);
type RequestLookAsync =
    unsafe extern "win64" fn(*mut u8, *const u32, *const u8, *const u32, u8, u8, u8, *const [u8; 16]);
type OutfitDepHasSlot = unsafe extern "win64" fn(usize, u32) -> u8;
type OutfitRecordOf = unsafe extern "C" fn(*const u8) -> u64;
type Dress = unsafe extern "C" fn(u64, *const u8, u8, u64, *const u8, *const u8) -> u8;

#[repr(C, align(16))]
struct AlignedZero16([u8; 16]);

/// The game's routines this calls, on its own threads, with the arguments its own code gives them.
fn default_look() -> DefaultLook {
    unsafe { std::mem::transmute(at(DEFAULT_LOOK)) }
}
fn load_look() -> LoadLook {
    unsafe { std::mem::transmute(at(LOAD_LOOK)) }
}
fn request_look_async() -> RequestLookAsync {
    unsafe { std::mem::transmute(at(REQUEST_LOOK_ASYNC)) }
}
fn outfit_dep_has_slot() -> OutfitDepHasSlot {
    unsafe { std::mem::transmute(at(OUTFIT_DEP_HAS_SLOT)) }
}

/// A model's look of that number, as the game's routine fills it (12 bytes of the 16), and the
/// hash it is filed under.
fn look_of(number: u32, index: usize) -> ([u8; 16], u32) {
    let mut look = [0u8; 16];
    // SAFETY: the game's routine that fills a model's default appearance, 16 bytes of ours.
    unsafe { default_look()(look.as_mut_ptr(), number, index as u32) };
    (look, u32::from_le_bytes([look[4], look[5], look[6], look[7]]))
}

/// Has the game load a look's files for a model, as its make-the-player routine does.
fn ask_files(number: u32, look: usize) {
    let out: &'static mut [u8; 0x40] = Box::leak(Box::new([0u8; 0x40]));
    // SAFETY: the game's loader with the arguments its make-the-player routine gives it.
    unsafe { load_look()(out.as_mut_ptr(), number, look as *const u8, 1) };
}

/// Requests a look's streaming files asynchronously via `strModelRequest::Request` (`+0x7a0f90`)
/// without stalling the main thread or invoking `LOAD_LOOK`'s synchronous outfit-store flush
/// (`+0x1db7ca0` -> `+0x279f920(1, 1)`). Safe during live mid-gameplay ticks and ped switches.
fn ask_files_async(number: u32, look: usize) {
    if number == NO_MODEL || look < 0x1_0000 {
        return;
    }
    let mut look12 = [0u8; 12];
    if !mem::bytes(look, &mut look12) || u32::from_le_bytes([look12[0], look12[1], look12[2], look12[3]]) == 0 {
        return;
    }
    let out: &'static mut [u8; 0x40] = Box::leak(Box::new([0u8; 0x40]));
    out[4..8].copy_from_slice(&number.to_le_bytes());
    out[8..20].copy_from_slice(&look12);
    out[0x12] = 1;
    out[0x15] = 1;
    let zero: u32 = 0;
    let zeros16 = AlignedZero16([0u8; 16]);
    // SAFETY: `strModelRequest::Request` (`+0x7a0f90`) on the game's main thread; `out` is pinned
    // for the session and `zeros16` is 16-byte aligned on the stack (matching `+0x5bafa86`).
    unsafe {
        request_look_async()(
            out.as_mut_ptr(),
            &number,
            out.as_ptr().add(8),
            &zero,
            1,
            1,
            1,
            &zeros16.0,
        );
    }
}

impl Lead {
    /// The lead's own model, once the game's model map has it: its record, its number, and
    /// its own default look.
    fn known(&self) -> bool {
        if self.record.load(Relaxed) != 0 {
            return true;
        }
        let Some(own) = lookup(self.key) else {
            return false;
        };
        if self.busy.swap(true, Relaxed) {
            return false;
        }
        if self.record.load(Relaxed) == 0 {
            let look: &'static mut [u8; 16] = Box::leak(Box::new(look_of(own.number, 0).0));
            self.own_look.store(look.as_ptr() as usize, Relaxed);
            self.number.store(own.number as usize, Relaxed);
            self.record.store(own.record, Relaxed);
        }
        self.busy.store(false, Relaxed);
        true
    }

    /// Whether the lead is to wear another character now, and that character's look is taken.
    fn wearing(&self) -> bool {
        let key = settings::character(self.index).key;
        if key == 0 || settings::restore() || !self.known() {
            return false;
        }
        if self.other.load(Relaxed) == key {
            return self.status.load(Relaxed) == READY;
        }
        if self.busy.swap(true, Relaxed) {
            return false;
        }
        let taken = self.take(key);
        self.busy.store(false, Relaxed);
        taken
    }

    /// Takes the character of `key`: counts its looks, takes the one asked for into our 16
    /// bytes, and has the game load that look's files for the lead's model.
    fn take(&self, key: u64) -> bool {
        let who = settings::character(self.index).name;
        self.other_number.store(NO_MODEL as usize, Relaxed);
        self.other_record.store(0, Relaxed);
        let Some(other) = lookup(key) else {
            self.looks.store(0, Relaxed);
            self.status.store(NOT_FOUND, Relaxed);
            self.other.store(key, Relaxed);
            say(format_args!("{} wears: {who} (key {key:#018x}) is not among the game's models: left as the game has them", self.name));
            return false;
        };
        let filed = mem::u32(other.record + RECORD_WARDROBE).unwrap_or(0);
        // The character's looks: numbers from 0 for as long as the look is filed under the
        // character's own hash and is not the first one again.
        let mut count = 0;
        let mut first = 0u32;
        while filed != 0 && count < MOST_LOOKS {
            let (look, under) = look_of(other.number, count);
            let id = u32::from_le_bytes([look[0], look[1], look[2], look[3]]);
            if under != filed || (count > 0 && id == first) {
                break;
            }
            if count == 0 {
                first = id;
            }
            count += 1;
        }
        if count == 0 {
            self.looks.store(0, Relaxed);
            self.status.store(NO_LOOKS, Relaxed);
            self.other.store(key, Relaxed);
            say(format_args!(
                "{} wears: {who} (model {}) has no looks of its own (filed under {filed:#010x}): cannot be worn, left as the game has them",
                self.name, other.number
            ));
            return false;
        }
        // larp-mods: the character's bikini (Mandy's: brabikini_fr1_011 0x662d9bf7 + undiesgstring_fr1_005 0x191c995c,
        // council/undress/helper-B.md) is the default outfit while none was picked in the menu.
        let bikini = (0..count).find(|&i| {
            let (l, _) = look_of(other.number, i);
            look_pieces(l.as_ptr() as u64).is_some_and(|p| p.iter().any(|(c, _)| BIKINI_PIECES.contains(c)))
        });
        BIKINI[self.index].store(bikini.unwrap_or(usize::MAX), Relaxed);
        if let Some(b) = bikini {
            say(format_args!("{} wears: {who}'s bikini is look {b}", self.name));
        }
        let index = settings::look(self.index).min(count - 1);
        let (new, _) = look_of(other.number, index);
        let look = match self.look.load(Relaxed) {
            0 => {
                let fresh: &'static mut [u8; 16] = Box::leak(Box::new([0u8; 16]));
                self.look.store(fresh.as_ptr() as usize, Relaxed);
                fresh.as_ptr() as usize
            }
            there => there,
        };
        // SAFETY: the 16 bytes of ours for this lead's look, written on the game's own thread.
        unsafe { std::ptr::copy_nonoverlapping(new.as_ptr(), look as *mut u8, 12) };
        ask_files(self.number.load(Relaxed) as u32, look);
        self.note_pieces(look, who);
        self.filed.store(filed as usize, Relaxed);
        self.looks.store(count, Relaxed);
        // `loaded` is left as it is: the files are asked for again when the lead's ped is
        // built this session, as the built-in mod and alpha 4.0 did.
        self.other_number.store(other.number as usize, Relaxed);
        self.other_record.store(other.record, Relaxed);
        self.stand_in_asked.store(false, Relaxed);
        self.status.store(READY, Relaxed);
        self.other.store(key, Relaxed);
        say(format_args!(
            "{} wears: peds of {}'s model {} (record {:#x}) are dressed as {who} in {:02x?} (model {}, look {index} of {count}); its files were asked for",
            self.name,
            self.name,
            self.number.load(Relaxed),
            self.record.load(Relaxed),
            &new[..12],
            other.number
        ));
        true
    }

    /// Asks the game to dress the player (if a ped of this lead's model) in `look` at once.
    fn dress_player(&self, look: usize, what: &str) {
        let player = local_player();
        if player == 0 || mem::u64(player as usize + 0x20) != Some(self.record.load(Relaxed) as u64) {
            say(format_args!("  the player is not {} now: it shows when the game next dresses them", self.name));
            return;
        }
        // SAFETY: two of the game's routines with the arguments its own code gives them.
        let (record_of, dress): (OutfitRecordOf, Dress) = unsafe { (std::mem::transmute(at(OUTFIT_RECORD_OF)), std::mem::transmute(at(DRESS))) };
        // SAFETY: as above, on the game's own thread.
        let record = unsafe { record_of(look as *const u8) } as usize;
        let Some(token) = mem::u64(record + 0x3d8).filter(|_| record >= 0x1_0000) else {
            say(format_args!("  the outfit record of {what} was not found: it shows when the game next dresses them"));
            return;
        };
        let blocks = [[0u8; 32]; 2];
        // SAFETY: as above; the blocks are ours and empty.
        let done = unsafe { dress(player, look as *const u8, 2, token, blocks[0].as_ptr(), blocks[1].as_ptr()) };
        say(format_args!("  the game was asked to dress the player's ped at {player:#x} in {what}: {}", if done != 0 { "taken" } else { "refused" }));
    }

    /// After a change of the character or of the look, or the mod turned on: the look asked
    /// for is taken into the same 16 bytes, its files asked for, and the player dressed in it.
    fn put_on(&self) {
        if !self.wearing() {
            return;
        }
        let Some(other) = lookup(self.other.load(Relaxed)) else {
            return;
        };
        let count = self.looks.load(Relaxed).max(1);
        let index = settings::look(self.index).min(count - 1);
        let (new, under) = look_of(other.number, index);
        if under as usize != self.filed.load(Relaxed) {
            say(format_args!("{} wears: {} has no look {index}: the look stays as it is", self.name, settings::character(self.index).name));
            return;
        }
        let look = self.look.load(Relaxed);
        // SAFETY: the 16 bytes of ours for this lead's look, written on the game's own thread.
        unsafe { std::ptr::copy_nonoverlapping(new.as_ptr(), look as *mut u8, 12) };
        ask_files(self.number.load(Relaxed) as u32, look);
        self.note_pieces(look, settings::character(self.index).name);
        say(format_args!("{} wears: the look is now {:02x?} ({}, look {index})", self.name, &new[..12], settings::character(self.index).name));
        self.dress_player(look, "the other look");
    }

    /// The lead as the game has them again, at once: dressed in their own default look.
    fn take_off(&self) {
        let own = self.own_look.load(Relaxed);
        if !self.known() || own == 0 {
            return;
        }
        ask_files(self.number.load(Relaxed) as u32, own);
        self.dress_player(own, "their own default look");
    }

    /// Has the game load the look's files for the lead's model if this session has not yet.
    fn files_this_session(&self, look: u64) {
        if self.loaded.swap(true, Relaxed) || look == 0 {
            return;
        }
        ask_files(self.number.load(Relaxed) as u32, look as usize);
        say(format_args!("{} wears: a new session: the look's files were asked for again", self.name));
    }

    /// The look to put on in place of `appearance`, if any.
    fn worn(&self, appearance: u64) -> Option<u64> {
        if appearance < 0x1_0000 {
            return None;
        }
        let filed = mem::u32(appearance as usize + 4)?;
        let composed = mem::u8(appearance as usize + 8).is_some_and(|k| k & 0xf == 3);
        if !self.wearing() {
            // The way back. Lucia's: a composed outfit that holds none of her own body (made
            // while she wore another character) is replaced by her own default look.
            //
            // Only once the lead has played as someone else (`settings::swapped`). Until then
            // nothing is read and nothing replaced: the game also makes outfits of Lucia's own
            // with only her head in them (20 of the 39 pieces of the whole one in the report of
            // 2026-12-06), and those hold none of the body parts either. And never one whose
            // pieces are all part of an outfit of hers seen this session with her body in it.
            //
            // Jason's (since alpha 1.4): he had none, and a save made while he played as Raul,
            // loaded with Jason as himself, showed him invisible (2026-12-06: the outfit on
            // record no longer fits him). There is no list of his body parts, so the outfit is
            // weighed against his own default look.
            let own = self.own_look.load(Relaxed) as u64;
            if !composed || own == 0 || !settings::swapped(self.index) {
                return None;
            }
            let pieces = look_pieces(appearance)?;
            if self.index == 0 {
                if lucias_body(&pieces) || part_of_hers(&pieces) || !has_other_character_body(&pieces) {
                    return None;
                }
                return Some(own);
            }
            // Seen 2026-12-06 on the save itself: the outfit the game puts together for Jason
            // as himself after he played as Raul holds 13 pieces, 7 of the 37 of his own default
            // look: his hair and clothes with no body under them. The same guard as for a worn
            // look: under two thirds of his own look's pieces, and his own default look is put
            // on in its place.
            let whole = look_pieces(own)?;
            let held = whole.iter().filter(|p| pieces.contains(p)).count();
            let bodiless = !whole.is_empty() && held * 3 < whole.len() * 2;
            let id = mem::u32(appearance as usize).unwrap_or(0);
            if let Ok(mut said) = GUARDED.lock() {
                if !said.contains(&(id, filed)) && said.len() < 4096 {
                    said.push((id, filed));
                    say(format_args!(
                        "{} wears: the game's outfit id {id:#010x} filed {filed:#010x} ({} pieces) holds {held} of his own default look's {}: {}",
                        self.name,
                        pieces.len(),
                        whole.len(),
                        if bodiless { "no body in it, his own default look is put on in its place" } else { "left as it is" }
                    ));
                }
            }
            return bodiless.then_some(own);
        }
        if composed {
            let mode = settings::wardrobe(self.index);
            // larp-mods (Undress): with the wardrobe off the worn look is put back over every outfit of the game's, and
            // Undress's take-offs are such outfits. One that only holds pieces of the worn look and Lucia's nude pieces
            // (the worn look with pieces taken off, or with the nude pieces added) is let through.
            if mode == Wardrobe::Off && self.undress_only(appearance) {
                if UNDRESS_SAID.fetch_add(1, Relaxed) < 50 {
                    say(format_args!("{} wears: an outfit of the worn look's own pieces only (Undress): let through", self.name));
                }
                return None;
            }
            if mode != Wardrobe::Off {
                let pieces = look_pieces(appearance);
                // Lucia's own body in it: put together from nothing for Lucia herself. (larp-mods: the nude pieces
                // Undress adds onto a character whose look has none do not count; they would make every undressed
                // outfit "hers" and put the character's look back over it.)
                let hers = self.index == 0 && pieces.as_ref().is_some_and(|p| lucias_body_besides_added_nude(p));
                // The guard: an outfit of the game's that holds neither Lucia's own body nor
                // the swapped character's own body nor at least two thirds of the worn look's
                // pieces has no body to show (drawn as floating clothes). It is not let through;
                // the worn look is put on in its place.
                // larp-mods (Wardrobe): checking the swapped character's actual body+head pieces
                // ensures cross-character outfits (Lucia/Mandy/Vicki clothes + hair/accessories)
                // never trip the 2/3 look-0 count guard while keeping the bodiless guard intact.
                let (held, of) = pieces.as_ref().map_or((0, 0), |p| self.of_worn(p));
                let has_body = pieces.as_ref().is_some_and(|p| has_swapped_body(self.other.load(Relaxed), p));
                let bodiless = pieces.is_some() && of > 0 && !hers && !has_body && held * 3 < of * 2;
                let through = match mode {
                    Wardrobe::On => !bodiless,
                    _ => !hers && !bodiless,
                };
                if through {
                    return None;
                }
                if bodiless {
                    let id = mem::u32(appearance as usize).unwrap_or(0);
                    if let Ok(mut said) = GUARDED.lock() {
                        if !said.contains(&(id, filed)) && said.len() < 4096 {
                            said.push((id, filed));
                            say(format_args!(
                                "{} wears: the game's outfit id {id:#010x} filed {filed:#010x} holds no body ({held} of the worn look's {of} pieces): the worn look is put on in its place",
                                self.name
                            ));
                        }
                    }
                }
            }
        }
        // A look of kind 1 is one piece the game adds on top of what the ped wears, not an
        // outfit: its id and filed hash are the piece's component and variant (read on
        // 2026-12-06: c23382aa:79928467 and ee2e4ae4:79928467 while a stash bag was carried,
        // asked for some ten times a second; b991af9e:44e21c90 after a grenade, 2026-12-02).
        // It is left to the game. Every version up to alpha 1.1 put the whole worn look in its
        // place: the bag's straps did not show, and a lead in an outfit of the game's wardrobe
        // was back in the character's plain look and hair ("picking up a bag or using
        // parachute/body armour causes the clothes to change back", reported 2026-12-06).
        if mem::u8(appearance as usize + 8).is_some_and(|k| k & 0xf == 1) {
            let id = mem::u32(appearance as usize).unwrap_or(0);
            if let Ok(mut said) = GUARDED.lock() {
                if !said.contains(&(id, filed)) && said.len() < 4096 {
                    said.push((id, filed));
                    say(format_args!("{} wears: a piece the game adds by itself ({id:08x}:{filed:08x}, a look of kind 1) is left to the game", self.name));
                }
            }
            return None;
        }
        (filed as usize != self.filed.load(Relaxed)).then(|| self.look.load(Relaxed) as u64)
    }

    /// "Swap places" (alpha 1.3): whether peds of the character this lead plays as are to be
    /// shown as the lead. No side effects: the character is taken elsewhere. Seen working on
    /// 2026-12-06 for Vicki (chapter 2) and Mandy (chapter 1), also while Jason was played:
    /// the game built and dressed the character's ped in one of its ordinary looks, and with
    /// the lead's own default look in its place the ped showed as Lucia.
    fn played(&self) -> bool {
        let key = settings::character(self.index).key;
        settings::swap_places() && key != 0 && !settings::restore() && self.other.load(Relaxed) == key && self.status.load(Relaxed) == READY
    }

    /// "Swap places": the look to put on a ped of the character this lead plays as, in place of
    /// `appearance`: the lead's own default look. Only one of a model's ordinary looks (kind 4)
    /// is replaced, and never the lead's own look again; an outfit the game composed (kind 3)
    /// and a single piece it adds (kind 1) are left as they are.
    fn stand_in(&self, appearance: u64) -> Option<u64> {
        let own = self.own_look.load(Relaxed) as u64;
        if own == 0 || appearance < 0x1_0000 {
            return None;
        }
        if mem::u8(appearance as usize + 8)? & 0xf != 4 || mem::u32(appearance as usize + 4)? == mem::u32(own as usize + 4)? {
            return None;
        }
        Some(own)
    }

    /// "Swap places": has the game load the lead's own look's files for the character's model,
    /// once a session.
    fn stand_in_files(&self) {
        let (number, own) = (self.other_number.load(Relaxed), self.own_look.load(Relaxed));
        if number == NO_MODEL as usize || own == 0 || self.stand_in_asked.swap(true, Relaxed) {
            return;
        }
        ask_files(number as u32, own);
        say(format_args!(
            "swap places: {}'s own look's files were asked for, for {}'s model {number}",
            self.name,
            settings::character(self.index).name
        ));
    }

    /// larp-mods: whether `appearance` holds only pieces of the look the lead wears and the nude pieces Undress adds.
    fn undress_only(&self, appearance: u64) -> bool {
        let Some(pieces) = look_pieces(appearance) else { return false };
        let Ok(worn) = self.wearing_pieces.lock() else { return false };
        !pieces.is_empty()
            && !worn.is_empty()
            && pieces.iter().all(|p| worn.contains(p) || ADDED_NUDE.contains(&p.0))
    }

    /// How many pieces of the look the lead wears `pieces` holds, and how many that look has.
    fn of_worn(&self, pieces: &[(u32, u32)]) -> (usize, usize) {
        match self.wearing_pieces.lock() {
            Ok(worn) => (worn.iter().filter(|p| pieces.contains(p)).count(), worn.len()),
            Err(_) => (0, 0),
        }
    }

    /// Reads the pieces of the look the lead now wears, for the guard, and writes them down.
    fn note_pieces(&self, look: usize, _who: &str) {
        let pieces = look_pieces(look as u64).unwrap_or_default();
        if let Ok(mut held) = self.wearing_pieces.lock() {
            *held = pieces;
        }
    }
}
/// The lead whose model record is `record`, if the game's map has that lead yet.
fn lead_of_record(record: u64) -> Option<&'static Lead> {
    LEADS.iter().find(|l| l.known() && l.record.load(Relaxed) as u64 == record)
}

static PLACES_SAID: AtomicU64 = AtomicU64::new(0);

/// "Swap places": a ped of the character a lead plays as is dressed (`ped` its address) or built
/// (`ped` 0): the appearance in `rdx` is replaced by the lead's own default look where
/// [`Lead::stand_in`] says so. Every request is written down, the first 3000 of a run.
fn swap_in(lead: &Lead, regs: &mut Regs, what: &str, ped: u64) {
    let appearance = regs.rdx;
    let stand_in = lead.stand_in(appearance);
    if stand_in.is_some() {
        lead.stand_in_files();
    }
    if PLACES_SAID.fetch_add(1, Relaxed) < 3000 {
        let who = settings::character(lead.index).name;
        if appearance < 0x1_0000 {
            say(format_args!("swap places: a ped of {who}'s model is {what} with no look given: left as it is (ped {ped:#x})"));
        } else {
            say(format_args!(
                "swap places: a ped of {who}'s model is {what} {} (look id {:#010x} filed {:#010x} kind {:#010x}; ped {ped:#x}; asked from game+{:#x})",
                if stand_in.is_some() { format!("as {}, in {}'s own default look", lead.name, lead.name) } else { "in a look left as it is".to_string() },
                mem::u32(appearance as usize).unwrap_or(0),
                mem::u32(appearance as usize + 4).unwrap_or(0),
                mem::u32(appearance as usize + 8).unwrap_or(0),
                regs.ret.wrapping_sub(BASE.load(Relaxed) as u64)
            ));
        }
    }
    if let Some(own) = stand_in {
        regs.rdx = own;
    }
}

/// larp-mods: the pieces that mark a character's bikini look (Mandy's, helper-B), and where it is per lead.
const BIKINI_PIECES: [u32; 2] = [0x662d_9bf7, 0x191c_995c];
static BIKINI: [AtomicUsize; settings::LEADS] = [AtomicUsize::new(usize::MAX), AtomicUsize::new(usize::MAX)];
static UNDRESS_SAID: AtomicU64 = AtomicU64::new(0);

/// larp-mods: a wearable outfit asked for from the menu (ELEVEN 12-07: "wearable outfit"): Vicki's stage outfit (her
/// look id 0x738ab724, his word; the 15th of her 15 looks in run 14's log) or Mandy's bikini (the look holding
/// BIKINI_PIECES, found once the looks' files are in). Done on the game's thread in `tick`.
static WEAR_REQ: [AtomicBool; settings::LEADS] = [AtomicBool::new(false), AtomicBool::new(false)];
static WEAR_ASKED: AtomicBool = AtomicBool::new(false);
static WEAR_TRIES: AtomicUsize = AtomicUsize::new(0);
const VICKI_KEY: u64 = 0x6307_3d1e_e4a0_783a;
const MANDY_KEY: u64 = 0x9546_0bfd_b390_7738;
const VICKI_STAGE_LOOK: u32 = 0x738a_b724;
/// Ped model (`packs.rpf@3a60010`, `cs_pricilla`) that defines both Mandy-tone-group nipples `0x768f_20fb`
/// (diffuse `27d85c83d55837f1`, matching Mandy's `bodyuppers 0x806b_7d17`) and Mandy-tone-group genitals
/// `0x1ee1_efb2` (diffuse `0x02c1b0930d8c1f3f`, exact match to Mandy's `bodylowers 0x2d33_8191`).
const MANDY_NIPPLE_KEY: u64 = 0x60c2_ed33_168c_a0ab;
/// Ped model (`packs.rpf@42a1010`, verified present in runtime ped table) that defines Vicki's exact
/// bespoke-diffuse genitals `0x0d0f_4c0d` (diffuse `0x58bbf89c48a2b1f6`, byte-for-byte match to Vicki's
/// `bodylowers 0x322b_75c7`).
const VICKI_GENITAL_KEY: u64 = 0x701b_45ec_e9ee_f895;

static MANDY_NIPPLE_FILES: [AtomicBool; settings::LEADS] = [AtomicBool::new(false), AtomicBool::new(false)];
static MANDY_NIPPLE_LOADED: [AtomicBool; settings::LEADS] = [AtomicBool::new(false), AtomicBool::new(false)];
static VICKI_GENITAL_FILES: [AtomicBool; settings::LEADS] = [AtomicBool::new(false), AtomicBool::new(false)];
static VICKI_GENITAL_LOADED: [AtomicBool; settings::LEADS] = [AtomicBool::new(false), AtomicBool::new(false)];

pub fn load_mandy_nipple_files(lead: usize) {
    if MANDY_NIPPLE_LOADED.get(lead).is_some_and(|l| l.load(Relaxed)) {
        return;
    }
    if let Some(f) = MANDY_NIPPLE_FILES.get(lead) {
        f.store(true, Relaxed);
    }
}

pub fn load_vicki_genital_files(lead: usize) {
    if VICKI_GENITAL_LOADED.get(lead).is_some_and(|l| l.load(Relaxed)) {
        return;
    }
    if let Some(f) = VICKI_GENITAL_FILES.get(lead) {
        f.store(true, Relaxed);
    }
}

/// Requests every look of `key` asynchronously onto both `lead` and the source model itself so
/// every piece and drawable/texture in that pack streams cleanly without blocking or forcing
/// synchronous outfit-store destruction mid-frame. Returns `true` once queued (or if the model has
/// no looks), and `false` while the model is not yet in the game's ped table.
fn ask_all_looks_of(lead: &Lead, key: u64, label: &str) -> bool {
    let Some(src) = lookup(key) else {
        return false;
    };
    let lead_num = lead.number.load(Relaxed) as u32;
    let filed = mem::u32(src.record + RECORD_WARDROBE).unwrap_or(0);
    let mut count = 0usize;
    let mut first = 0u32;
    while count < 64 {
        let (l, under) = look_of(src.number, count);
        let id = u32::from_le_bytes([l[0], l[1], l[2], l[3]]);
        if (filed != 0 && under != filed) || (count > 0 && id == first) {
            break;
        }
        if count == 0 {
            first = id;
        }
        ask_files_async(lead_num, l.as_ptr() as usize);
        if src.number != lead_num {
            ask_files_async(src.number, l.as_ptr() as usize);
        }
        count += 1;
    }
    say(format_args!(
        "{}: {label} pack ({key:016x}, model {}, filed 0x{filed:08x}, {count} look(s)) files asked for (async)",
        lead.name, src.number
    ));
    true
}

pub fn wear_outfit(lead: usize) {
    WEAR_ASKED.store(false, Relaxed);
    WEAR_TRIES.store(0, Relaxed);
    if let Some(r) = WEAR_REQ.get(lead) {
        r.store(true, Relaxed);
    }
}

/// The outfit's look index for the character `key` wears, if it can be told now (Mandy's: after its files are in).
fn wanted_look(lead: &Lead, key: u64) -> Option<usize> {
    let other = lookup(key)?;
    let count = lead.looks.load(Relaxed);
    if key == VICKI_KEY {
        return (0..count).find(|&i| {
            let (l, _) = look_of(other.number, i);
            u32::from_le_bytes([l[0], l[1], l[2], l[3]]) == VICKI_STAGE_LOOK
        });
    }
    if key == MANDY_KEY {
        if let Some(b) = bikini(lead.index) {
            return Some(b);
        }
        // Ask for every look's files once, then read their pieces until the bikini shows up.
        if !WEAR_ASKED.swap(true, Relaxed) {
            for i in 0..count {
                let (l, _) = look_of(other.number, i);
                ask_files_async(lead.number.load(Relaxed) as u32, l.as_ptr() as usize);
            }
            say(format_args!("{} wears: Mandy's {count} looks' files asked for (finding the bikini)", lead.name));
            return None;
        }
        let found = (0..count).find(|&i| {
            let (l, _) = look_of(other.number, i);
            look_pieces(l.as_ptr() as u64).is_some_and(|p| p.iter().any(|(c, _)| BIKINI_PIECES.contains(c)))
        });
        if let Some(b) = found {
            BIKINI[lead.index].store(b, Relaxed);
        }
        return found;
    }
    None
}

/// For the menu: the character's bikini look of `lead` (None: none, or not counted yet).
#[allow(dead_code)]
pub fn bikini(lead: usize) -> Option<usize> {
    let b = BIKINI[lead].load(Relaxed);
    (b != usize::MAX && looks(lead) > 0).then_some(b)
}

/// Nude pieces Undress/Wardrobe may add (crates/larp-mods undress.rs NUDE_TOP / NUDE_BOTTOM / VICKI_TOP / MANDY_TOP).
const ADDED_NUDE: [u32; 7] = [0xc4a5_0ff5, 0x5ba5_864b, 0x1058_a252, 0xc4f3_abea, 0xb6eb_5ca8, 0xce4d_ee0e, 0x768f_20fb];

/// Whether `pieces` hold another swapped character's own head/body/hair/skin/morph pieces (Mandy or Vicki),
/// so "the way back" restores Lucia from a swapped save without overwriting her cutscene,
/// flashback (e.g. prison jumpsuit), or mission outfits.
/// Includes non-dropped Mandy/Vicki skin/hair/brow/morph hashes too, because when loading a swapped save
/// with `lucia = lucia`, the game strips unstreamed Heads/bodyuppers/bodylowers first — leaving floating
/// teeth and clothes if only the 6 mesh hashes were checked.
fn has_other_character_body(pieces: &[(u32, u32)]) -> bool {
    const OTHER_BODY: [u32; 24] = [
        // Mandy: bodyuppers, bodylowers, Heads, EYES, Hair, SKINTONE, brows/lashes/morphs
        0x806b_7d17, 0x2d33_8191, 0xda41_b1ae, 0x9342_c964,
        0xe709_7c92, 0x14e0_819e, 0xbdee_046e, 0xa28d_f068,
        0xe50b_1137, 0xe2cf_81e3, 0x78db_dd55, 0x1959_e557,
        // Vicki: bodyuppers, bodylowers, Heads, EYES, Hair, skin/brows/lashes/morphs
        0x0e90_6361, 0x322b_75c7, 0xe76e_e9cc, 0xd8e9_5667,
        0x614a_8cef, 0x4d15_6356, 0x49ac_91c5, 0xb233_fc57,
        0x85de_0416, 0x9349_b1d7, 0x56c8_472f, 0x1036_32d5,
    ];
    pieces.iter().any(|(c, _)| OTHER_BODY.contains(c))
}

/// Whether `pieces` hold the swapped character's own bodyuppers + bodylowers + head pieces
/// (so cross-character clothing or hair swaps are never mistaken for a bodiless outfit).
fn has_swapped_body(key: u64, pieces: &[(u32, u32)]) -> bool {
    let has = |id: u32| pieces.iter().any(|(c, _)| *c == id);
    match key {
        MANDY_KEY => has(0x806b_7d17) && has(0x2d33_8191) && has(0xda41_b1ae),
        VICKI_KEY => has(0x0e90_6361) && has(0x322b_75c7) && has(0xe76e_e9cc),
        _ => false,
    }
}

/// Whether `pieces` hold one of Lucia's own body parts other than the nude pieces Undress adds.
fn lucias_body_besides_added_nude(pieces: &[(u32, u32)]) -> bool {
    pieces.iter().any(|(component, _)| LUCIA_BODY.contains(component) && !ADDED_NUDE.contains(component))
}

/// Whether `pieces` hold one of Lucia's own body parts.
fn lucias_body(pieces: &[(u32, u32)]) -> bool {
    pieces.iter().any(|(component, _)| LUCIA_BODY.contains(component))
}

/// Whether every one of `pieces` is in an outfit read this session that holds Lucia's own body:
/// a part of her own outfit (her head alone, for one), not an outfit made as someone else.
fn part_of_hers(pieces: &[(u32, u32)]) -> bool {
    let Ok(seen) = PIECES_SEEN.lock() else {
        return false;
    };
    seen.iter().any(|(_, whole)| whole.as_ref().is_some_and(|w| lucias_body(w) && pieces.iter().all(|p| w.contains(p))))
}

/// A look's pieces as text for the log: `component:wardrobe` in hex.
fn shown(pieces: &[(u32, u32)]) -> String {
    pieces.iter().map(|(c, w)| format!("{c:08x}:{w:08x}")).collect::<Vec<_>>().join(" ")
}

/// The pieces of the look at `asked` ({component, wardrobe} pairs), opened with the game's own
/// composer under its lock: a state of our own, emptied, the look added, its entry read (the
/// count at `+0x4c`, the pairs behind `+0x50`), the state emptied and given back. Kept for the
/// session by look id and filed hash, and written to the log the first time. `None`: the look
/// could not be read.
fn look_pieces(asked: u64) -> Option<Pieces> {
    let (Some(id), Some(filed)) = (mem::u32(asked as usize), mem::u32(asked as usize + 4)) else {
        return None;
    };
    if let Ok(seen) = PIECES_SEEN.lock() {
        if let Some((_, pieces)) = seen.iter().find(|s| s.0 == (id, filed)) {
            return pieces.clone();
        }
    }
    type Alloc = unsafe extern "C" fn(*mut u32, *mut u8, u8);
    type OnState = unsafe extern "C" fn(u32);
    type AddLook = unsafe extern "C" fn(u32, *const u8, u8, u32) -> u8;
    type Get = unsafe extern "C" fn(u32) -> u64;
    type Lock = unsafe extern "C" fn(usize);
    // SAFETY: the game's routines (see playermodel.rs), with the arguments read for them.
    let (alloc, release, clear, add_look, get, lock, unlock): (Alloc, OnState, OnState, AddLook, Get, Lock, Lock) = unsafe {
        (
            std::mem::transmute(at(0x01ad_8d40)),
            std::mem::transmute(at(0x01ad_8a70)),
            std::mem::transmute(at(0x0277_50b0)),
            std::mem::transmute(at(0x0277_5560)),
            std::mem::transmute(at(0x0277_2490)),
            std::mem::transmute(at(0x0000_4b40)),
            std::mem::transmute(at(0x04d9_dab0)),
        )
    };
    let the_lock = at(0x0789_5ab8);
    let (mut state, mut reused) = (0u32, 0u8);
    let mut pieces: Option<Pieces> = None;
    // SAFETY: on the game's own thread, at a request to dress a lead; the lock is taken and
    // left as the game's composing routine does, and the state is ours until given back.
    unsafe {
        lock(the_lock);
        alloc(&mut state, &mut reused, 1);
        if state != 0 && state != u32::MAX {
            clear(state);
            add_look(state, asked as *const u8, 0, 0);
            let entry = get(state) as usize;
            if entry >= 0x1_0000 {
                if let (Some(count), Some(pairs)) = (mem::u32(entry + 0x4c).filter(|n| *n <= 128), mem::u64(entry + 0x50)) {
                    pieces = (0..count as usize)
                        .map(|i| Some((mem::u32(pairs as usize + i * 8)?, mem::u32(pairs as usize + i * 8 + 4)?)))
                        .collect();
                }
            }
            clear(state);
            release(state);
        }
        unlock(the_lock);
    }
    say(format_args!(
        "pieces of look id {id:#010x} filed {filed:#010x} kind {:#010x}: {}",
        mem::u32(asked as usize + 8).unwrap_or(0),
        match &pieces {
            Some(p) => format!("{} (Lucia's own body among them: {}): {}", p.len(), lucias_body(p), shown(p)),
            None => "could not be read".to_string(),
        }
    ));
    // larp-mods: only a list with pieces in it is kept. Read before the look's files are loaded it comes back empty
    // (12-07: all 9 of Mandy's looks read 0 at the take); kept, that empty list was used for the whole session.
    if let Ok(mut seen) = PIECES_SEEN.lock() {
        if seen.len() < 4096 && pieces.as_ref().is_some_and(|p| !p.is_empty()) {
            seen.push(((id, filed), pieces.clone()));
        }
    }
    pieces
}
fn wears_said(lead: &Lead, what: &str, appearance: u64, ped: u64, asker: u64) {
    let n = WEARS_SAID.fetch_add(1, Relaxed);
    if n >= 20_000 {
        return;
    }
    say(format_args!(
        "{} wears: {what} (look id {:#010x} filed {:#010x} kind {:#010x}; ped {ped:#x}; asked from game+{:#x}; time {})",
        lead.name,
        mem::u32(appearance as usize).unwrap_or(0),
        mem::u32(appearance as usize + 4).unwrap_or(0),
        mem::u32(appearance as usize + 8).unwrap_or(0),
        asker.wrapping_sub(BASE.load(Relaxed) as u64),
        n + 1
    ));
}

/// The characters the leads wear are taken, and their looks' files asked for, at the first
/// request to dress or build ANY ped, not only one of a lead's own model. The built-in mod and
/// alpha 4.0 did so (their `wears_ready` ran before the ped was looked at); 0.5.0 to alpha 1.0
/// took a character when the lead's own ped was first built, and the game then put the save's
/// outfit together half a second later from a look not loaded yet: 13, then 20 of Vicki's 35
/// pieces, no body, the wardrobe's things lost (own tests of 2026-12-05: the same save gave 37
/// pieces under the built-in mod and alpha 4.0, 22 under alpha 1.0).
fn ready_early() {
    if settings::restore() {
        return;
    }
    for lead in &LEADS {
        let key = settings::character(lead.index).key;
        // Only once both models are in the game's map: `take` gives a character up for good
        // when it is not found.
        if key != 0 && lead.other.load(Relaxed) != key && lead.known() && lookup(key).is_some() {
            let _ = lead.wearing();
        }
    }
}

/// Entry of the routine that dresses a ped that exists: `rcx` the ped, `rdx` the appearance.
unsafe extern "C" fn outfit_entered(regs: *mut Regs) {
    let regs = unsafe { &mut *regs };
    if regs.rcx < 0x1_0000 {
        return;
    }
    ready_early();
    let record = mem::u64(regs.rcx as usize + 0x20);
    let Some(lead) = record.and_then(lead_of_record) else {
        // "Swap places": a ped of the character a lead plays as.
        if let Some(lead) = record.and_then(|r| LEADS.iter().find(|l| l.played() && r != 0 && l.other_record.load(Relaxed) as u64 == r)) {
            let ped = regs.rcx;
            swap_in(lead, regs, "dressed", ped);
        }
        return;
    };
    if lead.index == 0 {
        crate::wardrobe::note_lucia_ped(regs.rcx as usize, regs.ret.wrapping_sub(BASE.load(Relaxed) as u64));
    }
    let wearing = lead.wearing();
    match lead.worn(regs.rdx) {
        Some(look) => {
            if lead.index == 0 && wearing && mem::u8(regs.rdx as usize + 8).is_some_and(|k| k & 0xf == 3) {
                if let Some(rejected) = look_pieces(regs.rdx) {
                    crate::wardrobe::on_wrong_body_outfit_replaced(regs.rcx as usize, &rejected);
                }
            }
            lead.files_this_session(look);
            wears_said(lead, if wearing { "dressed in the other look" } else { "dressed in their own default look" }, regs.rdx, regs.rcx, regs.ret);
            regs.rdx = look;
        }
        None if wearing => wears_said(lead, "dressed in a look left as it is", regs.rdx, regs.rcx, regs.ret),
        None => {}
    }
}

/// Before the dress call in the game's wrapper: a repeat of the last replaced request for the
/// same ped within a second is answered "done" (`rax` = 1) and left out.
unsafe extern "C" fn dress_called(regs: *mut Regs) {
    let regs = unsafe { &mut *regs };
    regs.rax = 0;
    if regs.rcx < 0x1_0000 {
        return;
    }
    let Some(lead) = mem::u64(regs.rcx as usize + 0x20).and_then(lead_of_record) else {
        return;
    };
    if lead.worn(regs.rdx).is_none() {
        return;
    }
    let mut look = [0u8; 12];
    if !mem::bytes(regs.rdx as usize, &mut look) {
        return;
    }
    let asked = (regs.rcx, look, regs.r8 as u8, regs.r9 as u32);
    let now = std::time::Instant::now();
    let Ok(mut last) = WEARS_LAST.lock() else {
        return;
    };
    // Never an outfit the game put together itself (kind 3: the wardrobe's, a shop's, a
    // save's). The filter was made for a look of kind 1 asked for 14 times a second without
    // end (after a grenade, 2026-12-02). Answered "done" without the call, the game waits for
    // an outfit that never comes: on 2026-12-05 one such answer in the wardrobe (as Mandy,
    // 22:36:22) was followed by a load that never finished, and the same answer given on
    // purpose in 0.5.6 left the quick menu dead.
    let composed = look[8] & 0xf == 3;
    if let Some((before, when)) = last.as_ref() {
        if !composed && *before == asked && now.duration_since(*when) < WEARS_RUN {
            regs.rax = 1;
            let n = WEARS_SKIPPED.fetch_add(1, Relaxed) + 1;
            if n == 1 || n % 1000 == 0 {
                say(format_args!("{} wears: a repeat of the last request for the same ped was left out ({n} so far)", lead.name));
            }
        }
    }
    *last = Some((asked, now));
}

/// Entry of the routine that builds a ped dressed: `ecx` the model number, `rdx` the appearance.
unsafe extern "C" fn build_entered(regs: *mut Regs) {
    let regs = unsafe { &mut *regs };
    ready_early();
    let number = (regs.rcx as u32 & NO_MODEL) as usize;
    let Some(lead) = LEADS.iter().find(|l| l.known() && l.number.load(Relaxed) == number) else {
        // "Swap places": a ped of the character a lead plays as.
        if let Some(lead) = LEADS.iter().find(|l| l.played() && number != NO_MODEL as usize && l.other_number.load(Relaxed) == number) {
            swap_in(lead, regs, "built", 0);
        }
        return;
    };
    let wearing = lead.wearing();
    if let Some(look) = lead.worn(regs.rdx) {
        lead.files_this_session(look);
        wears_said(lead, if wearing { "built in the other look" } else { "built in their own default look" }, regs.rdx, 0, regs.ret);
        regs.rdx = look;
    }
}

/// Entry of the make-the-player routine (a session starts): the looks' files are asked for anew.
unsafe extern "C" fn create_entered(_regs: *mut Regs) {
    if IN_TICK.load(Relaxed) {
        return;
    }
    for lead in &LEADS {
        // Asked for at once, and again when the lead's ped is built (`files_this_session`):
        // the game puts the save's outfit together from what is loaded by then.
        if lead.wearing() {
            ask_files(lead.number.load(Relaxed) as u32, lead.look.load(Relaxed));
            say(format_args!("{} wears: a session starts: the look's files are asked for", lead.name));
        } else if settings::swapped(lead.index) && !settings::restore() && lead.known() && lead.own_look.load(Relaxed) != 0 {
            // A lead who is themselves again after playing as someone else: their own look's
            // files, asked for as early as a worn look's are, so that the game has them when it
            // puts the save's outfit together.
            ask_files(lead.number.load(Relaxed) as u32, lead.own_look.load(Relaxed));
            say(format_args!("{} is themselves again: a session starts: their own look's files are asked for", lead.name));
        }
        lead.loaded.store(false, Relaxed);
        // "Swap places": the lead's own look for the character's model, asked for at once too.
        lead.stand_in_asked.store(false, Relaxed);
        if lead.played() {
            lead.stand_in_files();
        }
    }
    if let Ok(mut last) = WEARS_LAST.lock() {
        *last = None;
    }
    if let Ok(mut seen) = PIECES_SEEN.lock() {
        seen.clear();
    }
    if let Ok(mut said) = GUARDED.lock() {
        said.clear();
    }
    // Reset per-session preload flags so cross-character clothing and nude packs are requested
    // once per session on reload, and arm persisted Mandy/Vicki wardrobe pins for the active character.
    for f in &MANDY_NIPPLE_LOADED {
        f.store(false, Relaxed);
    }
    for f in &VICKI_GENITAL_LOADED {
        f.store(false, Relaxed);
    }
    for f in &OWN_FILES_LOADED {
        f.store(false, Relaxed);
    }
    for f in &WARDROBE_PACK_LOADED {
        f.store(false, Relaxed);
    }
    crate::wardrobe::on_session_start();
}

static OUTFIT_DEP_SKIP_SAID: AtomicU64 = AtomicU64::new(0);

/// Entry guard for `COutfitDepModule::Remove` (`+0x23cccf0`): if `local_slot` is invalid or already
/// freed in `[this+0xa0]` (checked via the module's own read-locked `IsSlotAllocated` `+0x23cd160`),
/// skip the call (`regs.rax = 1`) instead of letting `+0x23cce3d` read the freed slot's `free_head`
/// high-32 bits as a count and dereference `NULL` at `[slot+0x08]`.
unsafe extern "C" fn remove_outfit_dep_entered(regs: *mut Regs) {
    let regs = unsafe { &mut *regs };
    regs.rax = 0;
    let module = regs.rcx as usize;
    let slot = regs.rdx as u32;
    let slot_idx = slot & NO_MODEL;
    let valid_bitset = module >= 0x1_0000 && mem::u64(module + 0xa0).is_some_and(|p| p >= 0x1_0000);
    if slot_idx == NO_MODEL || !valid_bitset || unsafe { outfit_dep_has_slot()(module, slot) } == 0 {
        regs.rax = 1;
        let n = OUTFIT_DEP_SKIP_SAID.fetch_add(1, Relaxed);
        if n < 16 {
            say(format_args!(
                "outfit dep store: skipped double-remove of already-freed slot {slot_idx:#x} (module {module:#x}, count {})",
                n + 1
            ));
        }
    }
}

/// larp-mods (Undress): asks for the lead's OWN look's files while they wear another character, so pieces defined
/// only in the lead's own file (Lucia's nude pieces) can be put on. Done on the game's thread in `tick`.
static OWN_FILES: [AtomicBool; settings::LEADS] = [AtomicBool::new(false), AtomicBool::new(false)];
static OWN_FILES_LOADED: [AtomicBool; settings::LEADS] = [AtomicBool::new(false), AtomicBool::new(false)];

/// larp-mods (Wardrobe): cross-character clothing packs (0 Lucia, 1 Mandy, 2 Vicki, 3 Dancer/3a60010) requested for Lucia's model.
static WARDROBE_PACK_REQ: [AtomicBool; 4] = [AtomicBool::new(false), AtomicBool::new(false), AtomicBool::new(false), AtomicBool::new(false)];
static WARDROBE_PACK_LOADED: [AtomicBool; 4] = [AtomicBool::new(false), AtomicBool::new(false), AtomicBool::new(false), AtomicBool::new(false)];

pub fn load_own_look_files(lead: usize) {
    if OWN_FILES_LOADED.get(lead).is_some_and(|l| l.load(Relaxed)) {
        return;
    }
    if let Some(flag) = OWN_FILES.get(lead) {
        flag.store(true, Relaxed);
    }
}

pub fn load_wardrobe_pack(pack: u8) {
    if let Some(flag) = WARDROBE_PACK_REQ.get(pack as usize) {
        flag.store(true, Relaxed);
    }
}

/// Asks the game to load every look of `target_key` (or Lucia's own look for pack 0) for Lucia's model,
/// so every clothing piece in that character's pack is defined in the C++ item store (0x140065FB0).
fn load_pack_for_lucia(pack: usize) -> bool {
    let lead = &LEADS[0];
    if !lead.known() {
        return false;
    }
    let lucia_num = lead.number.load(Relaxed) as u32;
    if pack == 0 {
        let own = lead.own_look.load(Relaxed);
        if own == 0 {
            return false;
        }
        ask_files_async(lucia_num, own);
        say(format_args!("Wardrobe: Lucia's clothing pack files asked for (async)"));
        return true;
    }
    let (who, key) = match pack {
        1 => ("Mandy", MANDY_KEY),
        2 => ("Vicki", VICKI_KEY),
        3 => ("Dancer", MANDY_NIPPLE_KEY),
        _ => return true,
    };
    let Some(other) = lookup(key) else {
        return false;
    };
    let filed = mem::u32(other.record + RECORD_WARDROBE).unwrap_or(0);
    if filed == 0 {
        return false;
    }
    let mut count = 0usize;
    let mut first = 0u32;
    while count < MOST_LOOKS {
        let (l, under) = look_of(other.number, count);
        let id = u32::from_le_bytes([l[0], l[1], l[2], l[3]]);
        if under != filed || (count > 0 && id == first) {
            break;
        }
        if count == 0 {
            first = id;
        }
        ask_files_async(lucia_num, l.as_ptr() as usize);
        count += 1;
    }
    if count > 0 {
        say(format_args!("Wardrobe: {who}'s {count} looks' files asked for (cross-character clothing, async)"));
        true
    } else {
        false
    }
}

/// Before the game's every-frame removal of peds, on its own thread: acts on a change of a
/// lead's character or look, or of the mod on/off.
unsafe extern "C" fn tick(_regs: *mut Regs) {
    if TICKS.fetch_add(1, Relaxed) == 0 {
        say(format_args!("the every-frame hook runs"));
    }
    if IN_TICK.swap(true, Relaxed) {
        return;
    }
    if TICKS.load(Relaxed) % 120 == 0 {
        for lead in &LEADS {
            let look = lead.look.load(Relaxed);
            if look == 0 || lead.status.load(Relaxed) != READY || settings::character(lead.index).key == 0 {
                continue;
            }
            // The worn look's pieces, once its files are in (the Undress exception and the bikini label need them).
            let empty = lead.wearing_pieces.lock().map(|w| w.is_empty()).unwrap_or(false);
            if empty {
                lead.note_pieces(look, "");
            }
            let bikini = lead
                .wearing_pieces
                .lock()
                .map(|w| w.iter().any(|(c, _)| BIKINI_PIECES.contains(c)))
                .unwrap_or(false);
            let here = settings::look(lead.index);
            if bikini && BIKINI[lead.index].swap(here, Relaxed) != here {
                say(format_args!("{} wears: look {here} is the bikini (menu label)", lead.name));
            }
        }
    }
    for lead in &LEADS {
        let key = settings::character(lead.index).key;
        if WEAR_REQ[lead.index].load(Relaxed) && key != 0 && lead.status.load(Relaxed) == READY && lead.other.load(Relaxed) == key {
            match wanted_look(lead, key) {
                Some(i) => {
                    WEAR_REQ[lead.index].store(false, Relaxed);
                    say(format_args!("{} wears: the asked-for outfit is look {i}: put on", lead.name));
                    settings::set_look_session(lead.index, i);
                }
                None if WEAR_TRIES.fetch_add(1, Relaxed) > 60 * 20 => {
                    WEAR_REQ[lead.index].store(false, Relaxed);
                    say(format_args!("{} wears: the asked-for outfit was not found in 20 s: given up", lead.name));
                }
                None => {}
            }
        }
    }
    for lead in &LEADS {
        if MANDY_NIPPLE_FILES[lead.index].load(Relaxed) && lead.known() {
            if MANDY_NIPPLE_LOADED[lead.index].load(Relaxed)
                || ask_all_looks_of(lead, MANDY_NIPPLE_KEY, "Mandy nude (0x768f20fb + 0x1ee1efb2)")
            {
                MANDY_NIPPLE_LOADED[lead.index].store(true, Relaxed);
                MANDY_NIPPLE_FILES[lead.index].store(false, Relaxed);
            }
        }
        if VICKI_GENITAL_FILES[lead.index].load(Relaxed) && lead.known() {
            if VICKI_GENITAL_LOADED[lead.index].load(Relaxed)
                || ask_all_looks_of(lead, VICKI_GENITAL_KEY, "Vicki genitals (0x0d0f4c0d)")
            {
                VICKI_GENITAL_LOADED[lead.index].store(true, Relaxed);
                VICKI_GENITAL_FILES[lead.index].store(false, Relaxed);
            }
        }
    }
    for lead in &LEADS {
        if OWN_FILES[lead.index].load(Relaxed) && lead.known() && lead.own_look.load(Relaxed) != 0 {
            if !OWN_FILES_LOADED[lead.index].swap(true, Relaxed) {
                ask_files_async(lead.number.load(Relaxed) as u32, lead.own_look.load(Relaxed));
                say(format_args!("{}: their own look's files were asked for (Undress: their own nude pieces, async)", lead.name));
            }
            OWN_FILES[lead.index].store(false, Relaxed);
        }
    }
    for pack in 0..4 {
        if WARDROBE_PACK_REQ[pack].load(Relaxed) {
            if WARDROBE_PACK_LOADED[pack].load(Relaxed) || load_pack_for_lucia(pack) {
                WARDROBE_PACK_LOADED[pack].store(true, Relaxed);
                WARDROBE_PACK_REQ[pack].store(false, Relaxed);
            }
        }
    }
    for lead in &LEADS {
        let key = settings::character(lead.index).key;
        let now = (key, settings::look(lead.index), settings::restore() || key == 0);
        let before = {
            let Ok(mut seen) = lead.seen.lock() else { continue };
            seen.replace(now)
        };
        // What the run started with is no change.
        let Some(before) = before else { continue };
        if before == now {
            continue;
        }
        let who = settings::character(lead.index).name;
        if lead.index == 0 {
            crate::wardrobe::on_character_swapped();
        }
        if now.2 {
            if !before.2 {
                say(format_args!("{} is now as the game has them ({})", lead.name, if settings::restore() { "the mod is OFF" } else { "no character chosen" }));
                lead.take_off();
            }
        } else {
            say(format_args!("{} now plays as {who}, look {}", lead.name, now.1));
            if lead.wearing() {
                lead.put_on();
            } else {
                // The character cannot be worn: not left in the one before.
                lead.take_off();
            }
        }
    }
    IN_TICK.store(false, Relaxed);
}

/// Places the hooks, all at once with the game's other threads held.
pub fn install(base: usize) -> Result<(), String> {
    BASE.store(base, Relaxed);
    let patches: Vec<Patch> = vec![
        hook::hook_entry(base + APPLY_OUTFIT, &APPLY_OUTFIT_PROLOGUE, outfit_entered, "dress hook")?,
        hook::hook_entry(base + BUILD_PED, &BUILD_PED_PROLOGUE, build_entered, "build hook")?,
        // The call site is checked against the routine's address, so it is made before the
        // entry above is written (the call's bytes do not change).
        hook::redirect_call(base + WRAPPER_DRESS_SITE, base + APPLY_OUTFIT, dress_called, true, "repeat filter")?,
        hook::hook_entry(base + CREATE_PLAYER, &CREATE_PLAYER_PROLOGUE, create_entered, "session hook")?,
        hook::redirect_call(base + EVERY_FRAME_SITE, base + EVERY_FRAME_TARGET, tick, false, "every-frame hook")?,
        hook::hook_entry_skippable(
            base + OUTFIT_DEP_REMOVE,
            &OUTFIT_DEP_REMOVE_PROLOGUE,
            remove_outfit_dep_entered,
            "outfit dep double-remove guard",
        )?,
    ];
    hook::write_all(&patches)?;
    say(format_args!("{} hooks placed (dress, build, repeat filter, session, every frame, outfit dep guard)", patches.len()));
    Ok(())
}

/// Whether the bytes at every hook's place are as this game build has them (the runtime may
/// still be setting the code up right after the image appears).
pub fn code_ready(base: usize) -> bool {
    let check = |rva: usize, bytes: &[u8]| {
        let mut b = vec![0u8; bytes.len()];
        mem::bytes(base + rva, &mut b) && b == bytes
    };
    let call = |site: usize, target: usize| {
        let mut b = [0u8; 5];
        mem::bytes(base + site, &mut b) && hook::is_call_to(&b, base + site, base + target)
    };
    check(APPLY_OUTFIT, &APPLY_OUTFIT_PROLOGUE)
        && check(BUILD_PED, &BUILD_PED_PROLOGUE)
        && check(CREATE_PLAYER, &CREATE_PLAYER_PROLOGUE)
        && check(REQUEST_LOOK_ASYNC, &REQUEST_LOOK_ASYNC_PROLOGUE)
        && check(OUTFIT_DEP_REMOVE, &OUTFIT_DEP_REMOVE_PROLOGUE)
        && check(OUTFIT_DEP_HAS_SLOT, &OUTFIT_DEP_HAS_SLOT_PROLOGUE)
        && call(WRAPPER_DRESS_SITE, APPLY_OUTFIT)
        && call(EVERY_FRAME_SITE, EVERY_FRAME_TARGET)
}
