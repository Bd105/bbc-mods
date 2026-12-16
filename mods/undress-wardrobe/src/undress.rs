//! Undress mod: tiles in the loadout wheel's ITEMS tab, next to Headwear / Eyewear / Masks, one per piece of
//! clothing: Top, Bottoms, Shoes, Bra, Underwear (his word 12-07: a tile per piece, not one Clothing tile). They take
//! the free ITEMS slots (8 fixed slots; 4 were free in run 3); with fewer than 5 free the last tile holds the pieces
//! left over and cycles them with LT / RT like hats. The prompt takes the piece off or puts it back on. It works on whoever the player is (Lucia, Jason, or Vicki / Mandy through a
//! model swap). Live switch: pause menu > Mod Settings > "Undress" (mods.ini `undress.on`).
//!
//! The wheel (council/undress/helper-H.md, helper-J.md, run 3 of 12-07):
//! - WeaponWheelRoot (case-kept joaat 0xaae9639c) is a script object the UI reads; the script tells the UI a field or
//!   object changed through 0x1444D1200 / 0x1444D11D0 (ecx = root hash, rdx = address). The garbage collector moves
//!   the objects, so nothing is kept across refreshes: tiles and the root are found again at every refresh.
//! - ITEMS tiles: 8 slots, 0xA0-byte structs, type qword 0x1D1AA66940; +08 slot id, +0C item index, +10 icon,
//!   +18 visible, +19 enabled, +1A active, +1F slot empty, +70/+74/+78 item n / of m / counter visible. The script
//!   refreshes the two quick-use objects, then slots 0..7, at every rebuild. Empty slots stay visible and focusable.
//! - Root: +6C category label, +70 item name, +FC focused slot (written by the script), +10B items tab current,
//!   +110/+114/+118 item n / of m / counter visible, +13E/+13F use prompt visible / enabled, +150/+151 wear style.
//! - The script owns the focus and rewrites the focused slot's root fields; we write ours after it when our slot is
//!   focused. Presses are read here (the wheel's use prompt = D-pad down / Down arrow; LT / RT or Left / Right
//!   cycle the items), only while the wheel is held open (LB / Tab), the ITEMS tab is current and our slot is focused.
//!
//! Run 4 (12-07 12:22) froze when the tile got focus; the game's hang watchdog then crashed on purpose
//! (`mov [0], 0` at 0x142215C35). v2 wrote the wheel from the tick: on whichever game thread came by, up to 30 ms or a
//! frame after the script had handed the addresses over (the script heap moves its objects), on a root guessed from
//! the last refreshed field, and with refresh calls whose handle lookup uses the CALLING thread's script context
//! (0x141C294F0 / 0x14230C540 read [TLS]+0x1470). So now:
//! - Wheel memory is only written INSIDE the wheel script's own refresh calls (the probes on 0x1456B6B10 /
//!   0x14230C540, at their entry, on the script's thread while it holds the natives lock), and only at the address
//!   the script is handing to the UI at that moment, or at the root found in that same burst. The script's call then
//!   carries our values to the UI: no refresh call of ours.
//! - The root is taken from the script's own loop over _currentItemIndex / _totalItemIndex / _itemCounterVisibility
//!   (three refreshes 4 bytes apart = R+0x110/114/118) and checked strictly (both quick-use slots are objects of one
//!   type, ItemSlots and WeaponSlots are set).
//! - Run 5 (13:03) showed no tile and logged nothing: the "holds the natives lock" check read TLS slot 0, but the
//!   launcher maps the title as a DLL and moves its TLS block to `larp_loader::title_tls_index()`. Fixed.
//! - After a press, the redraw is done from the natives lock only on a thread running the wheel script's context
//!   (the context seen at its refreshes), with the root and our tile re-checked; otherwise it waits for the next burst.
//!
//! How a piece comes off / goes on: the game's single-piece routine 0x143850C10(ped, &item, &variant, add) - the
//! request path the wheel itself uses for the hat (run 2) - on a script thread under the natives lock, one piece per
//! step. Body, head, hair, skin and body-shape pieces are never touched, so each body keeps its own shape. Pieces the
//! game puts back while taken off are taken off again.

use std::collections::VecDeque;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, AtomicU64, AtomicUsize, Ordering};

use crate::undress_log::{log, ms, read};

const RVA_PUT_PIECE: usize = 0x0385_0C10;
const RVA_LOCK: usize = 0x0000_4B40;
const RVA_UNLOCK: usize = 0x04D9_DAB0;
const RVA_NATIVES_LOCK: usize = 0x0AAD_44E0;
const RVA_CLOTH_LOCK: usize = 0x0789_5AB8;
const RVA_PLAYER_PED: usize = 0x0AB5_6E38;
const RVA_ITEM_DEF: usize = 0x0006_5FB0;
const RVA_GET_NUDE_TOKEN: usize = 0x03E4_9960;
const RVA_WHITELIST_ADD: usize = 0x0277_6A40;
const RVA_COMP_MUL: usize = 0x0ABB_EECC;
const RVA_COMP_TABLE: usize = 0x0ABB_EED8;
const RVA_COMP_POOL: usize = 0x0ABB_EEE8;
const RVA_UI_REFRESH_FIELD: usize = 0x044D_1200;
const RVA_UI_REFRESH_OBJECT: usize = 0x044D_11D0;
const RVA_IS_WHEEL_UP: usize = 0x0012_AC20;
const RVA_UI_SCREENS: usize = 0x0999_ABD8;
const RVA_QUICK_SELECT_STATE: usize = 0x09DC_62D0;
const RVA_PAD_SET_BUTTON: usize = 0x0439_EEB0;
const IS_WHEEL_UP_ENTRY: &[u8] = &[0x48, 0x8B, 0x05, 0xB1, 0xFF, 0x86, 0x09, 0x0F, 0xB7, 0x50, 0x28];
const PAD_SET_BUTTON_ENTRY: &[u8] = &[0xB8, 0x01, 0x00, 0x00, 0x00, 0xC4, 0xE2, 0x69, 0xF7, 0xC0];
const GET_NUDE_TOKEN_ENTRY: &[u8] = &[0x56, 0x57, 0x53, 0x48, 0x83, 0xEC, 0x20, 0x89, 0xD6, 0x89, 0xCA, 0x44];
const WHITELIST_ADD_ENTRY: &[u8] = &[0x41, 0x57, 0x41, 0x56, 0x56, 0x57, 0x53, 0x48, 0x83, 0xEC, 0x20, 0x48];

/// Entry bytes checked before anything is called (another game build leaves the mod off).
const ENTRIES: &[(usize, &[u8])] = &[
    (RVA_PUT_PIECE, &[0x41, 0x57, 0x41, 0x56, 0x56]),
    (RVA_UI_REFRESH_FIELD, &[0x56, 0x57, 0x48, 0x83, 0xEC, 0x28, 0x48, 0x89]),
    (RVA_UI_REFRESH_OBJECT, &[0x56, 0x57, 0x48, 0x83, 0xEC, 0x28, 0x48, 0x89]),
    (RVA_IS_WHEEL_UP, IS_WHEEL_UP_ENTRY),
    (RVA_PAD_SET_BUTTON, PAD_SET_BUTTON_ENTRY),
    (RVA_GET_NUDE_TOKEN, GET_NUDE_TOKEN_ENTRY),
    (RVA_WHITELIST_ADD, WHITELIST_ADD_ENTRY),
];

const WHEEL_ROOT: u32 = 0xaae9_639c;
const TILE_TYPE: u64 = 0x1D_1AA6_6940;

// Root field offsets (run 3 registrations, helper-J).
const R_ITEMSLOTS: usize = 0x18;
const R_CATEGORY: usize = 0x6C;
const R_ITEM_NAME: usize = 0x70;
const R_CENTRAL_NAME: usize = 0x78;
const R_FOCUS: usize = 0xFC;
const R_TAB_INDEX: usize = 0x104;
const R_TAB_WEAPONS: usize = 0x108;
const R_TAB_VEH_VIS: usize = 0x109;
const R_TAB_VEHICLE: usize = 0x10A;
const R_TAB_ITEMS: usize = 0x10B;
const R_ITEM_N: usize = 0x110;
const R_ITEM_OF: usize = 0x114;
const R_ITEM_COUNTER: usize = 0x118;
const R_USE_VISIBLE: usize = 0x13E;
const R_USE_ENABLED: usize = 0x13F;
const R_USE_LABEL: usize = 0x148;
const R_WEAR_VISIBLE: usize = 0x150;
const R_WEAR_ENABLED: usize = 0x151;
const R_WEAPONSLOTS: usize = 0x20;
const R_QUICK_LEFT: usize = 0x190;
const R_QUICK_RIGHT: usize = 0x1A0;
/// The root's members end at +0x1A9 (run 3 registrations).
const ROOT_SIZE: usize = 0x1B0;
/// The root fields we show while in the dedicated Clothing wheel page.
const OUR_ROOT_FIELDS: &[usize] =
    &[R_CATEGORY, R_ITEM_NAME, R_ITEM_N, R_ITEM_OF, R_ITEM_COUNTER, R_USE_VISIBLE, R_USE_ENABLED, R_WEAR_VISIBLE, R_WEAR_ENABLED];

// Texts: stock keys where the game has them, our own keys (served by bbc-mods' text hook) where it does not.
// Top bar pills (left -> middle -> right): WEAPONS | ITEMS (PRE_Tab_Vehicle) | CLOTHES (PRE_Tab_Items).
const WW_TAB_VEHICLE_LO: u32 = 0x155a_962c;
const WW_TAB_VEHICLE_UP: u32 = 0x8f4c_1e6f;
const WW_TAB_ITEMS_LO: u32 = 0xbdc3_1176;
const WW_TAB_ITEMS_UP: u32 = 0xf522_df79;
const TXT_CLOTHING: u32 = 0x73dd_5ef9;
const TXT_PROMPT_FALLBACK: u32 = 0xdd55_35f5;
const TXT_BRA: u32 = 0xBEBE_1001;
const TXT_UNDERWEAR: u32 = 0xBEBE_1002;
const TXT_ACCESSORIES: u32 = 0xBEBE_1003;

// Three-tab wheel state machine: RB cycles WEAPONS (0) -> ITEMS (1) -> CLOTHES (2) -> WEAPONS (0).
const TAB_WEAPONS: u8 = 0;
const TAB_ITEMS: u8 = 1;
const TAB_CLOTHES: u8 = 2;

// ioPad::SetButton indices verified from ioPad::Update (0x7a432b..0x7a444e).
const PAD_BTN_LB: u32 = 2;
const PAD_BTN_RB: u32 = 3;
const PAD_BTN_B: u32 = 5;
const PAD_BTN_A: u32 = 6;
const PAD_BTN_DPAD_DOWN: u32 = 14;

/// Fixed 6 dedicated Clothing wheel slots (0..5; slots 6..7 stay empty on the Clothing wheel page).
/// Each entry: (wheel item name, text key, slot hashes = joaat of the slot names in the outfit data).
const ITEMS: &[(&str, u32, &[u32])] = &[
    (
        "Top",
        0x3975_384e,
        &[0xb717_4333, 0x3f50_f104, 0x1b3e_549c, 0x70d4_be6a, 0xb82d_0dba, 0xac64_1c9a, 0x690f_fee0, 0x96b7_9275, 0xe067_789f, 0xac82_ad6b],
    ),
    (
        "Bra / Pasties",
        TXT_BRA,
        &[0xa997_270c /* Bras */, 0x3459_6ce1 /* basetops */, 0xb26e_035d /* lingerie */, 0x1fa3_2872 /* Swimsuit */, 0xb448_9362 /* tapes */],
    ),
    ("Bottoms", 0xe16f_0df6, &[0x1d4c_528a /* Pants */, 0x9173_11a8 /* Shorts */, 0xa0e3_ab7f /* Skirts */]),
    ("Underwear", TXT_UNDERWEAR, &[0x768b_c00a /* undies */, 0x4e34_7dc1 /* basebottoms */]),
    ("Shoes", 0xb2e0_e00e, &[0xd7c6_badd /* Shoes */, 0x777e_c6ef /* Boots */, 0x7b42_0f92 /* socks */]),
    (
        "Accessories",
        TXT_ACCESSORIES,
        &[
            0xd49a_5421, /* Shades */
            0x284f_1925, /* Necklaces */
            0xe42f_a6f7, /* Bracelets */
            0x7fe8_4e9e, /* Watches */
            0xb8f8_d0ae, /* Bandanas */
            0x7939_aa29, /* Rings */
        ],
    ),
];

/// Body slots whose item variants are logged (to find the nude variants for women other than Lucia).
const BODY_SLOTS: &[u32] = &[0x2a7a_13a4 /* bodygenitals */, 0xc8bc_4e01, 0x560b_fb65 /* bodynipples */, 0x8c8f_5410];

static ON: AtomicBool = AtomicBool::new(true);
static BASE: AtomicUsize = AtomicUsize::new(0);
static LAST_TICK: AtomicU64 = AtomicU64::new(0);
static LAST_STEP: AtomicU64 = AtomicU64::new(0);
static LAST_KEEP: AtomicU64 = AtomicU64::new(0);

// Wheel state, as the wheel script handed it to the UI in its latest refresh burst (set in the probes).
/// The live root (found and checked in the latest burst), or 0.
static ROOT: AtomicUsize = AtomicUsize::new(0);
/// Per wheel slot: the live ITEMS tile object address as the script last refreshed it, or 0.
static SLOT_TILE: [AtomicUsize; 8] = [const { AtomicUsize::new(0) }; 8];
/// Current 3-tab state: 0 = WEAPONS, 1 = ITEMS, 2 = CLOTHES.
static TAB_STATE: AtomicU8 = AtomicU8::new(TAB_WEAPONS);
/// Keep swallowing HUD_QUICK_SELECT until this timestamp (ms) after wheel close from CLOTHES tab.
static CLOTHING_SWALLOW_UNTIL: AtomicU64 = AtomicU64::new(0);
/// Timestamp (ms) when `HUD_QUICK_SELECT` was first observed closed while on CLOTHES tab (safety fallback).
static WHEEL_CLOSED_AT: AtomicU64 = AtomicU64::new(0);
/// Original trampoline for ioPad::SetButton (0x0439_EEB0).
static ORIG_PAD_SET_BUTTON: AtomicUsize = AtomicUsize::new(0);
/// Active ioPad* currently driving wheel inputs.
static WHEEL_PAD: AtomicUsize = AtomicUsize::new(0);
/// Swallow RB until physical release when transitioning ITEMS -> CLOTHES.
static SWALLOW_RB: AtomicBool = AtomicBool::new(false);
/// Swallow A / D-pad Down until physical release when toggling clothing on the CLOTHES tab.
static SWALLOW_A: AtomicBool = AtomicBool::new(false);
static SWALLOW_DOWN: AtomicBool = AtomicBool::new(false);
static WAS_RB: AtomicBool = AtomicBool::new(false);
static WAS_A: AtomicBool = AtomicBool::new(false);
static WAS_DOWN: AtomicBool = AtomicBool::new(false);
static WAS_B: AtomicBool = AtomicBool::new(false);
/// True if the player already pressed D-pad Down on the currently focused clothing slot
/// (so closing the wheel afterward does not double-toggle the same slot back).
static USED_IN_FOCUS: AtomicBool = AtomicBool::new(false);
/// True if the player pressed B (Back/Cancel) to dismiss the wheel without toggling the hovered slot.
static WHEEL_CANCELLED: AtomicBool = AtomicBool::new(false);
/// Tiles refreshed before the root was confirmed in this burst (processed by `fill_pending`), and when.
static PENDING: [AtomicUsize; 8] = [const { AtomicUsize::new(0) }; 8];
static PENDING_AT: AtomicU64 = AtomicU64::new(0);
/// The script context ([thread block]+0x1470) the wheel script runs in, seen at its refreshes.
static WHEEL_CTX: AtomicUsize = AtomicUsize::new(0);
/// The OS thread that ran the wheel script's latest refresh.
static WHEEL_TID: AtomicU32 = AtomicU32::new(0);
/// The focused clothing slot while on the CLOTHES tab (0..ITEMS.len()), else 255.
static FOCUSED_SLOT: AtomicU8 = AtomicU8::new(255);
/// The last _focusedIndex the script refreshed (u32::MAX = none seen).
static FOCUS_SEEN: AtomicU32 = AtomicU32::new(u32::MAX);
/// _focusedIndex when nothing is focused (run 3 / run 7: written when the wheel closes).
const FOCUS_NONE: u32 = 0xA;
/// The clothing slot picked by closing the wheel on our tile (255 = none): the tick takes the piece off / puts it on.
static SELECT: AtomicU8 = AtomicU8::new(255);
/// A press changed the focused slot's prompt/checkmark: redraw focused tile + root fields at the next safe moment.
static NEED_REDRAW: AtomicBool = AtomicBool::new(false);
/// Switched into CLOTHES tab via RB: redraw top bar + all 8 tiles + root fields at the next safe moment.
static NEED_FULL_REDRAW: AtomicBool = AtomicBool::new(false);
/// 1 = use (take off / put on) from pad hook, while the wheel is open on the CLOTHES tab.
static INPUT: AtomicU8 = AtomicU8::new(0);
static WHEEL_HELD: AtomicBool = AtomicBool::new(false);
static LOGS: AtomicU32 = AtomicU32::new(0);
/// The icon of a used ITEMS tile (for our clothing slots).
static ICON: AtomicU64 = AtomicU64::new(0);

#[derive(Clone, Copy, Default)]
struct NativeTileSnap {
    valid: bool,
    icon: u64,
    visible: u8,
    enabled: u8,
    active: u8,
    badge_1c: u8,
    equipped_1d: u8,
    empty: u8,
    ammo_type: u32,
    cur: u32,
    total: u32,
    counter_vis: u8,
    checked_88: u8,
}

#[derive(Clone, Copy, Default)]
struct NativeRootSnap {
    valid: bool,
    category: u32,
    item_name: u32,
    item_n: u32,
    item_of: u32,
    item_counter: u8,
    use_vis: u8,
    use_en: u8,
    wear_vis: u8,
    wear_en: u8,
}

static NATIVE_SNAP: Mutex<[NativeTileSnap; 8]> = Mutex::new([NativeTileSnap {
    valid: false,
    icon: 0,
    visible: 1,
    enabled: 0,
    active: 0,
    badge_1c: 0,
    equipped_1d: 0,
    empty: 1,
    ammo_type: 0,
    cur: 1,
    total: 1,
    counter_vis: 0,
    checked_88: 0,
}; 8]);

static NATIVE_ROOT_SNAP: Mutex<NativeRootSnap> = Mutex::new(NativeRootSnap {
    valid: false,
    category: 0,
    item_name: 0,
    item_n: 0,
    item_of: 0,
    item_counter: 0,
    use_vis: 0,
    use_en: 0,
    wear_vis: 0,
    wear_en: 0,
});

thread_local! {
    static IN_TICK: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// Set while we call the game's refresh routines ourselves (our probes then ignore the calls).
    static IN_OURS: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// The two previous root-key field refreshes on this thread (to spot the R+0x110/114/118 loop).
    static PREV_FIELDS: std::cell::Cell<[usize; 2]> = const { std::cell::Cell::new([0; 2]) };
}

/// A wheel log line (capped, so a stuck state cannot flood the log).
fn wlog(line: String) {
    if LOGS.fetch_add(1, Ordering::Relaxed) < 400 {
        log(format!("{} UNDRESS wheel: {line}", ms()));
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Piece {
    item: u32,
    variant: u32,
    slot: u32,
}

struct Step {
    piece: Piece,
    add: bool,
}

struct State {
    queue: VecDeque<Vec<Step>>,
    /// Per wheel item: the pieces taken off (to put back exactly, and to keep off meanwhile).
    taken: [Vec<Piece>; 6],
    /// The player's model when the pieces were taken off (a model swap resets everything).
    model: u32,
    /// The swapped character key on Lucia's model (0 = Lucia herself; Mandy / Vicki swap resets everything).
    who: u64,
    /// Whether the player was in the safehouse wardrobe or a clothing shop on the previous tick.
    was_in_shop: bool,
    /// Lucia's own nude pieces put on a character whose look has none (Mandy, 12-07), kept on while undressed.
    added: Vec<Piece>,
    /// Rounds of putting lost nude pieces on again since the last were added (capped: run 10 retried every second).
    readds: u32,
    /// Vicki's nude base being put on: her clothes to put back over it, and since when (ms).
    rebase: Option<(Vec<Piece>, u64)>,
    /// The character (model key) whose nude base is in place this session (0: none yet).
    base_for: u64,
}

static STATE: Mutex<State> = Mutex::new(State {
    queue: VecDeque::new(),
    taken: [const { Vec::new() }; 6],
    model: 0,
    who: u64::MAX,
    was_in_shop: false,
    added: Vec::new(),
    readds: 0,
    rebase: None,
    base_for: 0,
});

/// Mandy keeps her own bodyuppers (`0x806b_7d17`), bodylowers (`0x2d33_8191`), SKINTONE (`0x14e0_819e`),
/// body shape and body weight untouched; only Mandy-tone-group nipples `0x768f_20fb` are added on top.
const MANDY_MODEL: u64 = 0x9546_0bfd_b390_7738;
/// Mandy-tone-group nipples (`packs.rpf@3a60010`, parent = shared fr1 nipples `0x74e793f4`,
/// diffuse `d7071f8ba24e3738 -> 27d85c83d55837f1`, exact match to Mandy's own `bodyuppers`).
const MANDY_TOP: &[(u32, u32)] = &[(0x768f_20fb, 0x560b_fb65)];

/// Lucia's model name hash (archetype +0x60). With Character Swap the lead keeps this model and wears another
/// character's look (Vicki, Mandy, ...): those looks may hold no nude body under the clothes (his word: Mandy had no
/// nipples), so Lucia's own pieces are added, which fit her model.
const LUCIA_MODEL: u64 = 0x6b13_b6b4_3f95_9856;
const BASE_VARIANT: u32 = 0x44e2_1c90; // joaat("base")
/// Lucia's actor's nude pieces (council/undress/helper-B.md: actor 0x3a30a5f3), (piece, slot):
/// nipples bodynipplesgen_fr1_000 (BODYNIPPLES); genitals bodygenitalsgen_fr1_008 and pubic hair bodyhairgenitals_fr1_000.
const NUDE_TOP: &[(u32, u32)] = &[(0xc4a5_0ff5, 0x560b_fb65)];
/// Vicki's OWN nipples + areola/stage-skin overlay pieces (her file packs.rpf@3c74010; her topless
/// stage look 0x738ab724 wears all three, variant base). Lucia's piece put on Vicki's look was dropped
/// 5 times (run 13): Lucia's file is not loaded with Vicki's look; Vicki's is.
const VICKI_TOP: &[(u32, u32)] = &[
    (0xc4f3_abea, 0x560b_fb65), // bodynipplesgen_fr1_000 (Vicki's nipples)
    (0xb6eb_5ca8, 0x0458_b227), // Vicki's areola overlay (same slot as Lucia's 0x9df0_6b83)
    (0xce4d_ee0e, 0x8f42_dc14), // Vicki's stage-look body appearance overlay
];
const VICKI_MODEL: u64 = 0x6307_3d1e_e4a0_783a;
const NUDE_BOTTOM: &[(u32, u32)] = &[(0x5ba5_864b, 0xc8bc_4e01), (0x1058_a252, 0xa228_cc57)];
/// Mandy-tone-group genitals (`packs.rpf@3a60010`, diffuse `0x02c1b0930d8c1f3f`, exact match to Mandy's
/// `bodylowers 0x2d33_8191`), paired with shared pubic hair (`0x1058_a252`, from Lucia's pack).
const MANDY_BOTTOM: &[(u32, u32)] = &[(0x1ee1_efb2, 0xc8bc_4e01), (0x1058_a252, 0xa228_cc57)];
/// Vicki's exact bespoke-diffuse genitals (`packs.rpf@42a1010`, key `0x701b_45ec_e9ee_f895`, diffuse
/// `0x58bbf89c48a2b1f6` = byte-for-byte match to Vicki's `bodylowers 0x322b_75c7`), paired with shared
/// pubic hair (`0x1058_a252`, from Lucia's pack).
const VICKI_BOTTOM: &[(u32, u32)] = &[(0x0d0f_4c0d, 0xc8bc_4e01), (0x1058_a252, 0xa228_cc57)];
/// Pieces defined in `packs.rpf@3a60010` (`MANDY_NIPPLE_KEY = 0x60c2_ed33_168c_a0ab`).
const PACK_3A60010_ITEMS: &[u32] = &[0x768f_20fb, 0x1ee1_efb2];
/// Pieces defined in `packs.rpf@42a1010` (`VICKI_GENITAL_KEY = 0x701b_45ec_e9ee_f895`).
const PACK_42A1010_ITEMS: &[u32] = &[0x0d0f_4c0d];

fn on_lucias_model(ped: usize) -> bool {
    read::<usize>(ped + 0x20).and_then(|a| read::<u64>(a + 0x60)) == Some(LUCIA_MODEL)
}

/// The nude pieces that taking off wheel item `i` uncovers: Top (0) / Bra+Pasties (1) the chest,
/// Bottoms (2) / Underwear (3) below.
fn nude_for(i: usize) -> &'static [(u32, u32)] {
    let who = crate::swap::lucia_plays_as();
    match i {
        0 | 1 if who == VICKI_MODEL => VICKI_TOP,
        0 | 1 if who == MANDY_MODEL => MANDY_TOP,
        0 | 1 => NUDE_TOP,
        2 | 3 if who == MANDY_MODEL => MANDY_BOTTOM,
        2 | 3 if who == VICKI_MODEL => VICKI_BOTTOM,
        2 | 3 => NUDE_BOTTOM,
        _ => &[],
    }
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetCurrentThreadId() -> u32;
}

fn base() -> usize {
    BASE.load(Ordering::Relaxed)
}

fn write<T: Copy>(at: usize, v: T) {
    // SAFETY: only called on addresses just validated as the live wheel root / one of its tiles (readable, the
    // script's own object), on a script thread under the natives lock, like the script's own writes.
    unsafe { (at as *mut T).write_unaligned(v) }
}

// ---------------------------------------------------------------------------------------------------------------
// The player and what they wear

fn player_ped() -> Option<usize> {
    read::<usize>(base() + RVA_PLAYER_PED).filter(|&p| p != 0)
}

fn player_model(ped: usize) -> u32 {
    read::<usize>(ped + 0x20).and_then(|mi| read::<u32>(mi + 0x21C)).unwrap_or(0)
}

/// What a ped wears (clothing object found as the game's 0x1450A16E0 does; list layout as its getters read it).
fn worn(ped: usize) -> Vec<Piece> {
    let b = base();
    let mut out = Vec::new();
    let Some(handle) = read::<u32>(ped + 0x9C) else { return out };
    if handle & 0x3E_0000 != 0x6_0000 {
        return out;
    }
    let (Some(mul), Some(table), Some(pool)) =
        (read::<u32>(b + RVA_COMP_MUL), read::<usize>(b + RVA_COMP_TABLE), read::<usize>(b + RVA_COMP_POOL))
    else {
        return out;
    };
    let idx = ((handle & 0x1_FFFF).wrapping_mul(mul)).wrapping_add(7) as usize;
    let Some(e) = read::<u16>(table + idx * 2).filter(|&e| e != 0xFFFF) else { return out };
    let (Some(stride), Some(first)) = (read::<u64>(pool + 0x78), read::<u64>(pool + 0x70)) else { return out };
    let v = (e as u64).wrapping_mul(stride).wrapping_add(first) as usize;
    let count = read::<u32>(v + 0x160).unwrap_or(0).min(400) as usize;
    for i in 0..count {
        let Some(page) = read::<usize>(v + 0x168 + (i / 3) * 8) else { break };
        let Some(item) = read::<usize>(page + (i % 3) * 0x28 + 8) else { continue };
        if let Some(w) = read::<[u32; 4]>(item) {
            out.push(Piece { item: w[0], variant: w[1], slot: w[3] });
        }
    }
    out
}

fn item_of(slot: u32) -> Option<usize> {
    ITEMS.iter().position(|(_, _, slots)| slots.contains(&slot))
}

/// The variants the game has for an item (logged once per item: the nude variants for Vicki / Mandy come from these).
fn log_variants(piece: Piece) {
    static DONE: Mutex<Vec<u32>> = Mutex::new(Vec::new());
    {
        let mut d = DONE.lock().unwrap_or_else(|e| e.into_inner());
        if d.contains(&piece.item) {
            return;
        }
        d.push(piece.item);
    }
    // SAFETY: the game's item-store lookup 0x140065FB0(store 0, item), a pure lookup.
    let def = unsafe {
        let f: extern "win64" fn(u8, u32) -> usize = std::mem::transmute(base() + RVA_ITEM_DEF);
        f(0, piece.item)
    };
    if def == 0 {
        return;
    }
    let n = read::<u32>(def + 0xC).unwrap_or(0).min(64) as usize;
    let arr = read::<usize>(def + 0x10).unwrap_or(0);
    let mut s = format!("{} UNDRESS variants of {:08x} (slot {:08x}, worn {:08x}):", ms(), piece.item, piece.slot, piece.variant);
    for i in 0..n {
        let rec = arr + i * 0xB8;
        let (Some(h), Some(name)) = (read::<u32>(rec), read::<u64>(rec + 8)) else { break };
        s += &format!(" {h:08x}=mmh3:{name:016x}");
    }
    log(s);
}

// ---------------------------------------------------------------------------------------------------------------
// The wheel

/// The game's per-thread block. Title code reads it as gs:[0x58] -> [0]; mapped as a DLL by the launcher it sits in
/// the title's own TLS slot (larp-loader tls.rs redirects those loads), so read that slot.
fn thread_block() -> usize {
    let Some(index) = bbc_mods::host::title_tls_index() else { return 0 };
    let tls: usize;
    // SAFETY: reads the TEB's thread-local-storage pointer of the current thread; no memory is touched.
    unsafe { std::arch::asm!("mov {}, qword ptr gs:[0x58]", out(reg) tls, options(nostack, readonly, preserves_flags)) };
    if tls == 0 { 0 } else { read::<usize>(tls + index as usize * 8).unwrap_or(0) }
}

/// The script context of the current thread ([block]+0x1470, as 0x14133BDA0 / 0x14230C540 read it), or 0.
fn script_ctx() -> usize {
    let b = thread_block();
    if b == 0 { 0 } else { read::<usize>(b + 0x1470).unwrap_or(0) }
}

/// The current thread holds the natives lock (lock word high half = the game thread id at [block]+0x1454), as
/// it does inside every script command.
fn holds_natives_lock() -> bool {
    let b = thread_block();
    let Some(id) = (b != 0).then(|| read::<u32>(b + 0x1454)).flatten() else { return false };
    id != u32::MAX && read::<u64>(base() + RVA_NATIVES_LOCK).is_some_and(|w| (w >> 32) as u32 == id)
}

fn type_of(object: usize) -> Option<u64> {
    read::<usize>(object).filter(|&p| p > 0x10000).and_then(|p| read::<u64>(p))
}

/// The wheel root, checked: both quick-use slots are objects of one script type (not the tile type), and the
/// ItemSlots / WeaponSlots lists are set.
/// A script type qword: an address in the script image (0x1D_xxxxxxxx in runs 3-16; the image can sit elsewhere in
/// another session, run 17), so any user-space address above 4 GB that is not a heap object pointer itself.
fn script_type(t: u64) -> bool {
    (0x1..0x80).contains(&(t >> 32)) && t & 0x7 == 0
}

fn is_root(r: usize) -> bool {
    r > 0x10000
        && type_of(r + R_QUICK_LEFT)
            .is_some_and(|t| script_type(t) && t != TILE_TYPE_LIVE.load(Ordering::Relaxed) && type_of(r + R_QUICK_RIGHT) == Some(t))
        && read::<usize>(r + R_ITEMSLOTS).is_some_and(|p| p > 0x10000)
        && read::<usize>(r + R_WEAPONSLOTS).is_some_and(|p| p > 0x10000)
}

/// The tile type seen in this session (learned from the walk: a 0x1D script type whose objects carry slot ids 1..7;
/// the quick-use objects carry 0 / 0). Starts as run 3's value.
static TILE_TYPE_LIVE: AtomicU64 = AtomicU64::new(TILE_TYPE);

/// An ITEMS-list tile: (slot) if `t` is a tile object with slot id = item index < 8.
fn tile_slot(t: usize) -> Option<u32> {
    let ty = read::<u64>(t)?;
    let (slot, item) = (read::<u32>(t + 8)?, read::<u32>(t + 0xC)?);
    if slot != item || slot >= 8 {
        return None;
    }
    if ty != TILE_TYPE_LIVE.load(Ordering::Relaxed) {
        if !script_type(ty) || slot == 0 {
            return None;
        }
        let was = TILE_TYPE_LIVE.swap(ty, Ordering::Relaxed);
        wlog(format!("tile type {ty:#x} (was {was:#x})"));
    }
    Some(slot)
}

/// Returns true while `wardrobe::hook_ui_push_event` should swallow `HUD_QUICK_SELECT` events
/// (during CLOTHES tab + 250 ms grace after wheel close so native items never fire).
pub(crate) fn swallow_quick_select() -> bool {
    ON.load(Ordering::Relaxed)
        && (TAB_STATE.load(Ordering::Relaxed) == TAB_CLOTHES
            || (ms() as u64) < CLOTHING_SWALLOW_UNTIL.load(Ordering::Relaxed))
}

fn on_clothes_tab() -> bool {
    TAB_STATE.load(Ordering::Relaxed) == TAB_CLOTHES
}

/// Queries the game's native `HUD_QUICK_SELECT` screen-active check (`0x14012AC20`) and
/// quick-select active flag (`[base + 0x09DC_62D0] + 0xC`, ORed in by `0x1411764B0` / `0x1420E6350`).
fn wheel_screen_active() -> bool {
    let b = base();
    if b == 0 {
        return false;
    }
    if read::<usize>(b + RVA_QUICK_SELECT_STATE)
        .filter(|&p| p != 0)
        .and_then(|p| read::<u8>(p + 0xC))
        .is_some_and(|v| v != 0)
    {
        return true;
    }
    let Some(mgr) = read::<usize>(b + RVA_UI_SCREENS) else { return false };
    if mgr == 0 {
        return false;
    }
    // SAFETY: entry bytes of `RVA_IS_WHEEL_UP` verified at install; pure read-only query of
    // the UI screen manager singleton checked non-null above.
    unsafe {
        let f: extern "win64" fn() -> u8 = std::mem::transmute(b + RVA_IS_WHEEL_UP);
        f() != 0
    }
}

/// True when the live `WeaponWheelRoot` reports an active focused slot (`_focusedIndex < FOCUS_NONE`).
/// Measured across live runs: `_focusedIndex` is `0..=7` while the wheel is open and `0xA` (`FOCUS_NONE`)
/// when closed — works identically for both `Hold` and `Hold & Release` loadout modes.
fn root_wheel_open() -> bool {
    let r = ROOT.load(Ordering::Relaxed);
    r != 0 && is_root(r) && read::<u32>(r + R_FOCUS).is_some_and(|f| f < FOCUS_NONE)
}

/// True while the loadout wheel is open on screen (either `LB` held in Hold mode, or wheel open
/// hands-free in `Hold & Release` mode via live `WeaponWheelRoot._focusedIndex` / `HUD_QUICK_SELECT`).
fn wheel_is_open() -> bool {
    WHEEL_HELD.load(Ordering::Relaxed) || root_wheel_open() || wheel_screen_active()
}

/// True only when the live `WeaponWheelRoot` is confirmed valid AND currently on the WEAPONS tab (`_tabIndex == 0`).
/// Guards against a stale `TAB_ITEMS` right as the wheel re-opens on WEAPONS, without blocking if GC moved `ROOT`.
fn game_confirmed_weapons() -> bool {
    let r = ROOT.load(Ordering::Relaxed);
    r != 0 && is_root(r) && read::<u32>(r + R_TAB_INDEX) == Some(0)
}

/// Desired 4 bytes at R+0x108..=0x10B: (weapon, veh_vis, vehicle="ITEMS", item="CLOTHES").
fn desired_tab_flags(tab: u8) -> [u8; 4] {
    match tab {
        TAB_ITEMS => [0, 1, 1, 0],
        TAB_CLOTHES => [0, 1, 0, 1],
        _ => [1, 1, 0, 0],
    }
}

/// Sync the 4 top-bar tab booleans (`R+0x108..=0x10B`) so the pill highlights match `TAB_STATE`.
/// Must be called on the wheel script thread under the natives lock; only refreshes bytes that differ.
fn sync_tab_bar(r: usize) {
    let want = desired_tab_flags(TAB_STATE.load(Ordering::Relaxed));
    let offs = [R_TAB_WEAPONS, R_TAB_VEH_VIS, R_TAB_VEHICLE, R_TAB_ITEMS];
    let mut any = false;
    for k in 0..4 {
        if read::<u8>(r + offs[k]) != Some(want[k]) {
            any = true;
            break;
        }
    }
    if !any {
        return;
    }
    IN_OURS.with(|flag| flag.set(true));
    for k in 0..4 {
        if read::<u8>(r + offs[k]) != Some(want[k]) {
            write(r + offs[k], want[k]);
            refresh_field(r + offs[k]);
        }
    }
    IN_OURS.with(|flag| flag.set(false));
}

/// Exit the CLOTHES tab back to `new_tab` (WEAPONS or ITEMS), clearing focus and prompt label.
fn leave_clothes_tab(new_tab: u8, grace_swallow: bool) {
    let was = TAB_STATE.swap(new_tab, Ordering::Relaxed);
    WHEEL_CLOSED_AT.store(0, Ordering::Relaxed);
    USED_IN_FOCUS.store(false, Ordering::Relaxed);
    WHEEL_CANCELLED.store(false, Ordering::Relaxed);
    if grace_swallow {
        CLOTHING_SWALLOW_UNTIL.store((ms() as u64).saturating_add(250), Ordering::Relaxed);
    }
    if was == TAB_CLOTHES {
        bbc_mods::pause_entries::set_label(TXT_PROMPT_FALLBACK, None);
        FOCUSED_SLOT.store(255, Ordering::Relaxed);
        wlog(format!("left CLOTHES tab -> {new_tab} (grace={grace_swallow})"));
    }
}

/// Apply or clear the top-bar tab labels (`WEAPONS | ITEMS | CLOTHES`).
fn apply_tab_labels(on: bool) {
    bbc_mods::pause_entries::set_label(WW_TAB_VEHICLE_LO, on.then_some(c"ITEMS"));
    bbc_mods::pause_entries::set_label(WW_TAB_VEHICLE_UP, on.then_some(c"ITEMS"));
    bbc_mods::pause_entries::set_label(WW_TAB_ITEMS_LO, on.then_some(c"CLOTHES"));
    bbc_mods::pause_entries::set_label(WW_TAB_ITEMS_UP, on.then_some(c"CLOTHES"));
}

/// Bitmask of which of our 6 clothing categories (bits 0..5) the player is currently wearing.
fn worn_mask() -> u8 {
    let Some(ped) = player_ped() else { return 0 };
    let mut mask = 0u8;
    for p in worn(ped) {
        if let Some(i) = item_of(p.slot) {
            mask |= 1 << i;
        }
    }
    mask
}

/// Snapshot a native ITEMS tile's visual fields before we ever overwrite it.
fn snapshot_native_tile(tile: usize, slot: usize) {
    let snap = NativeTileSnap {
        valid: true,
        icon: read::<u64>(tile + 0x10).unwrap_or(0),
        visible: read::<u8>(tile + 0x18).unwrap_or(1),
        enabled: read::<u8>(tile + 0x19).unwrap_or(0),
        active: read::<u8>(tile + 0x1A).unwrap_or(0),
        badge_1c: read::<u8>(tile + 0x1C).unwrap_or(0),
        equipped_1d: read::<u8>(tile + 0x1D).unwrap_or(0),
        empty: read::<u8>(tile + 0x1F).unwrap_or(1),
        ammo_type: read::<u32>(tile + 0x20).unwrap_or(0),
        cur: read::<u32>(tile + 0x70).unwrap_or(1),
        total: read::<u32>(tile + 0x74).unwrap_or(1),
        counter_vis: read::<u8>(tile + 0x78).unwrap_or(0),
        checked_88: read::<u8>(tile + 0x88).unwrap_or(0),
    };
    NATIVE_SNAP.lock().unwrap_or_else(|e| e.into_inner())[slot] = snap;
}

/// Restore a native ITEMS tile's visual fields from our snapshot.
fn restore_native_tile(tile: usize, snap: NativeTileSnap) {
    write(tile + 0x10, snap.icon);
    write(tile + 0x18, snap.visible);
    write(tile + 0x19, snap.enabled);
    write(tile + 0x1A, snap.active);
    write(tile + 0x1C, snap.badge_1c);
    write(tile + 0x1D, snap.equipped_1d);
    write(tile + 0x1F, snap.empty);
    write(tile + 0x20, snap.ammo_type);
    write(tile + 0x70, snap.cur);
    write(tile + 0x74, snap.total);
    write(tile + 0x78, snap.counter_vis);
    write(tile + 0x88, snap.checked_88);
}

/// Snapshot the native root fields before entering CLOTHES tab so restoring ITEMS is instant.
fn snapshot_native_root(r: usize) {
    let snap = NativeRootSnap {
        valid: true,
        category: read::<u32>(r + R_CATEGORY).unwrap_or(0),
        item_name: read::<u32>(r + R_ITEM_NAME).unwrap_or(0),
        item_n: read::<u32>(r + R_ITEM_N).unwrap_or(1),
        item_of: read::<u32>(r + R_ITEM_OF).unwrap_or(1),
        item_counter: read::<u8>(r + R_ITEM_COUNTER).unwrap_or(0),
        use_vis: read::<u8>(r + R_USE_VISIBLE).unwrap_or(0),
        use_en: read::<u8>(r + R_USE_ENABLED).unwrap_or(0),
        wear_vis: read::<u8>(r + R_WEAR_VISIBLE).unwrap_or(0),
        wear_en: read::<u8>(r + R_WEAR_ENABLED).unwrap_or(0),
    };
    *NATIVE_ROOT_SNAP.lock().unwrap_or_else(|e| e.into_inner()) = snap;
}

/// Restore the native root fields snapshotted before entering CLOTHES tab.
fn restore_native_root(r: usize) {
    let snap = *NATIVE_ROOT_SNAP.lock().unwrap_or_else(|e| e.into_inner());
    if !snap.valid {
        return;
    }
    write(r + R_CATEGORY, snap.category);
    write(r + R_ITEM_NAME, snap.item_name);
    write(r + R_ITEM_N, snap.item_n);
    write(r + R_ITEM_OF, snap.item_of);
    write(r + R_ITEM_COUNTER, snap.item_counter);
    write(r + R_USE_VISIBLE, snap.use_vis);
    write(r + R_USE_ENABLED, snap.use_en);
    write(r + R_WEAR_VISIBLE, snap.wear_vis);
    write(r + R_WEAR_ENABLED, snap.wear_en);
    for &o in OUR_ROOT_FIELDS {
        refresh_field(r + o);
    }
}

fn set_focused(slot: u8) {
    let was = FOCUSED_SLOT.swap(slot, Ordering::Relaxed);
    if was != slot {
        USED_IN_FOCUS.store(false, Ordering::Relaxed);
        WHEEL_CANCELLED.store(false, Ordering::Relaxed);
        if slot == 255 {
            bbc_mods::pause_entries::set_label(TXT_PROMPT_FALLBACK, None);
        } else if (slot as usize) < ITEMS.len() {
            wlog(format!("clothing slot {slot} focused ({})", ITEMS[slot as usize].0));
        }
    }
}

/// Called by the probes at the ENTRY of 0x14230C540 (object refreshed) / 0x1456B6B10 (field refreshed) when the key
/// is the wheel root. Writes only at `address` (what the script is handing the UI right now) or into the root found
/// in this burst, before the original runs, so the script's own call carries our values.
/// Wheel refreshes seen and why skipped (run 17 logged nothing at all): [seen, off, ours, no lock, no tile, no root].
static WHEEL_COUNTS: [AtomicU32; 6] = [const { AtomicU32::new(0) }; 6];
static WHEEL_SAID_AT: AtomicU64 = AtomicU64::new(0);

fn wheel_count(i: usize) {
    WHEEL_COUNTS[i].fetch_add(1, Ordering::Relaxed);
    let now = ms() as u64;
    if now.saturating_sub(WHEEL_SAID_AT.load(Ordering::Relaxed)) >= 5000 {
        WHEEL_SAID_AT.store(now, Ordering::Relaxed);
        let c: Vec<u32> = WHEEL_COUNTS.iter().map(|a| a.load(Ordering::Relaxed)).collect();
        log(format!(
            "{now} UNDRESS wheel refreshes: {} seen; skipped: {} switch off, {} our own, {} no natives lock, {} not a tile, {} root not found; tile type {:#x}",
            c[0], c[1], c[2], c[3], c[4], c[5], TILE_TYPE_LIVE.load(Ordering::Relaxed)
        ));
    }
}

pub(crate) fn on_wheel_refresh(object_refresh: bool, address: usize) {
    wheel_count(0);
    if !ON.load(Ordering::Relaxed) {
        wheel_count(1);
        return;
    }
    if IN_OURS.with(|f| f.get()) {
        wheel_count(2);
        return;
    }
    if !holds_natives_lock() {
        wheel_count(3);
        static SAID: AtomicBool = AtomicBool::new(false);
        if !SAID.swap(true, Ordering::Relaxed) {
            wlog(format!("a wheel refresh without the natives lock held (TLS slot {:?}): skipped", bbc_mods::host::title_tls_index()));
        }
        return;
    }
    let ctx = script_ctx();
    if ctx != 0 {
        WHEEL_CTX.store(ctx, Ordering::Relaxed);
        WHEEL_TID.store(unsafe { GetCurrentThreadId() }, Ordering::Relaxed);
    }
    if object_refresh {
        match tile_slot(address) {
            Some(slot) => on_tile(address, slot as usize),
            None => wheel_count(4),
        }
    } else {
        if ROOT.load(Ordering::Relaxed) == 0 {
            wheel_count(5);
        }
        on_field(address);
    }
}

/// Update `TAB_STATE` from the game script's unmodified `_tabIndex` (`R+0x104`: 0 = WEAPONS, != 0 = ITEMS).
/// Returns true if the game script is currently on its ITEMS tab.
fn update_game_tab(r: usize) -> bool {
    let game_items = read::<u32>(r + R_TAB_INDEX).unwrap_or(0) != 0;
    if !game_items {
        if TAB_STATE.load(Ordering::Relaxed) != TAB_WEAPONS {
            leave_clothes_tab(TAB_WEAPONS, false);
        }
    } else if TAB_STATE.load(Ordering::Relaxed) == TAB_WEAPONS {
        TAB_STATE.store(TAB_ITEMS, Ordering::Relaxed);
    }
    sync_tab_bar(r);
    game_items
}

/// A tile refresh.
/// - On WEAPONS or ITEMS: stock tiles stay 100% untouched; on ITEMS we record live addresses & snapshots.
/// - On CLOTHES: slots 0..5 show our 6 fixed Clothing categories (with worn checkmarks) and slots 6..7 stay empty.
fn on_tile(tile: usize, slot: usize) {
    let r = ROOT.load(Ordering::Relaxed);
    if r == 0 || !is_root(r) {
        PENDING[slot].store(tile, Ordering::Relaxed);
        PENDING_AT.store(ms() as u64, Ordering::Relaxed);
        if slot == 7 {
            wlog("walk: root not confirmed yet: tiles kept for this burst".into());
        }
        return;
    }
    PENDING[slot].store(0, Ordering::Relaxed);
    let game_items = update_game_tab(r);
    if !game_items {
        return;
    }
    SLOT_TILE[slot].store(tile, Ordering::Relaxed);
    if !on_clothes_tab() {
        // Capture a clean icon from the first non-empty native ITEMS tile seen this session.
        if ICON.load(Ordering::Relaxed) == 0
            && read::<u8>(tile + 0x1F) == Some(0)
            && let Some(icon) = read::<u64>(tile + 0x10).filter(|&i| i != 0)
        {
            ICON.store(icon, Ordering::Relaxed);
        }
        snapshot_native_tile(tile, slot);
        return;
    }
    if slot < ITEMS.len() {
        let mask = worn_mask();
        write_clothing_tile(tile, (mask >> slot) & 1 != 0);
    } else {
        write_empty_tile(tile);
    }
}

/// Tiles the script refreshed earlier in this burst, before the root was confirmed.
fn fill_pending() {
    if PENDING.iter().all(|p| p.load(Ordering::Relaxed) == 0) {
        return;
    }
    let fresh = (ms() as u64).saturating_sub(PENDING_AT.load(Ordering::Relaxed)) <= 250;
    let tiles: Vec<(usize, usize)> =
        (0..8).map(|k| (k, PENDING[k].swap(0, Ordering::Relaxed))).filter(|&(_, t)| t != 0).collect();
    if !fresh {
        return;
    }
    let clothes = on_clothes_tab();
    for (k, t) in tiles {
        if tile_slot(t) != Some(k as u32) {
            continue;
        }
        on_tile(t, k);
        if clothes {
            IN_OURS.with(|f| f.set(true));
            refresh_object(t);
            IN_OURS.with(|f| f.set(false));
        }
    }
}

/// Write one of our 6 fixed dedicated Clothing slots (0..5; no counter, never grouped, clean checkmark when worn).
fn write_clothing_tile(tile: usize, is_worn: bool) {
    let icon = ICON.load(Ordering::Relaxed);
    write(tile + 0x10, icon);
    write(tile + 0x18, 1u8);
    write(tile + 0x19, 1u8);
    write(tile + 0x1A, 1u8);
    write(tile + 0x1C, 0u8);
    write(tile + 0x1D, 0u8);
    write(tile + 0x1F, 0u8);
    write(tile + 0x20, 0u32);
    write(tile + 0x70, 1u32);
    write(tile + 0x74, 1u32);
    write(tile + 0x78, 0u8);
    write(tile + 0x88, is_worn as u8);
}

/// Force unused slots 6..7 empty on the dedicated CLOTHES tab.
fn write_empty_tile(tile: usize) {
    write(tile + 0x10, 0u64);
    write(tile + 0x18, 1u8);
    write(tile + 0x19, 0u8);
    write(tile + 0x1A, 0u8);
    write(tile + 0x1C, 0u8);
    write(tile + 0x1D, 0u8);
    write(tile + 0x1F, 1u8);
    write(tile + 0x20, 0u32);
    write(tile + 0x70, 1u32);
    write(tile + 0x74, 1u32);
    write(tile + 0x78, 0u8);
    write(tile + 0x88, 0u8);
}

/// Push the center title, prompt, and focused tile for slot `f` while on the CLOTHES tab.
/// Must be called on the wheel script thread under the natives lock.
fn paint_clothes_focus(r: usize, f: usize) {
    IN_OURS.with(|flag| flag.set(true));
    write(r + R_CENTRAL_NAME, 0u64);
    refresh_field(r + R_CENTRAL_NAME);
    write(r + R_USE_LABEL, 0u64);
    refresh_field(r + R_USE_LABEL);
    if f < ITEMS.len() {
        set_focused(f as u8);
        let state = layer_state(f);
        let tile = SLOT_TILE[f].load(Ordering::Relaxed);
        if tile_slot(tile) == Some(f as u32) {
            write_clothing_tile(tile, state.0);
            refresh_object(tile);
        }
        for &o in OUR_ROOT_FIELDS {
            write_root_field(r, o, f, state);
            refresh_field(r + o);
        }
    } else {
        set_focused(255);
        if f < 8 {
            let tile = SLOT_TILE[f].load(Ordering::Relaxed);
            if tile_slot(tile) == Some(f as u32) {
                write_empty_tile(tile);
                refresh_object(tile);
            }
        }
        for &o in OUR_ROOT_FIELDS {
            write_empty_root_field(r, o);
            refresh_field(r + o);
        }
    }
    IN_OURS.with(|flag| flag.set(false));
}

/// A root-field refresh.
fn on_field(addr: usize) {
    // The script's loop over R+0x110 / +0x114 / +0x118 gives the root exactly.
    let [p1, p2] = PREV_FIELDS.with(|p| {
        let v = p.get();
        p.set([addr, v[0]]);
        v
    });
    if addr.wrapping_sub(p1) == 4 && p1.wrapping_sub(p2) == 4 {
        let r = addr.wrapping_sub(R_ITEM_COUNTER);
        if r != ROOT.load(Ordering::Relaxed) && is_root(r) {
            ROOT.store(r, Ordering::Relaxed);
            wlog(format!("root at {r:#x}"));
        }
    }
    let r = ROOT.load(Ordering::Relaxed);
    if r == 0 || addr < r || addr >= r + ROOT_SIZE || !is_root(r) {
        return;
    }
    let off = addr - r;
    // Intercept the game's writes to the 4 top-bar tab booleans BEFORE the UI sees them (zero flicker).
    if matches!(off, R_TAB_WEAPONS | R_TAB_VEH_VIS | R_TAB_VEHICLE | R_TAB_ITEMS) {
        let _ = update_game_tab(r);
        let want = desired_tab_flags(TAB_STATE.load(Ordering::Relaxed));
        write(addr, want[off - R_TAB_WEAPONS]);
        return;
    }
    let game_items = update_game_tab(r);
    fill_pending();
    if !game_items || !on_clothes_tab() {
        return;
    }
    if off == R_FOCUS {
        let f = read::<u32>(addr).unwrap_or(u32::MAX);
        if FOCUS_SEEN.swap(f, Ordering::Relaxed) != f {
            wlog(format!("CLOTHES focus {f}"));
        }
        if f == FOCUS_NONE {
            // Wheel closed while on CLOTHES tab: trigger the focused clothing slot (0..5) unless the
            // player already used D-pad Down on it or pressed B to cancel, then exit cleanly.
            let was = FOCUSED_SLOT.load(Ordering::Relaxed) as usize;
            let already_used = USED_IN_FOCUS.swap(false, Ordering::Relaxed);
            let cancelled = WHEEL_CANCELLED.swap(false, Ordering::Relaxed);
            if was < ITEMS.len() && !already_used && !cancelled {
                SELECT.store(was as u8, Ordering::Relaxed);
                wlog(format!("picked {} (wheel closed on slot {was})", ITEMS[was].0));
            }
            leave_clothes_tab(TAB_ITEMS, true);
            sync_tab_bar(r);
            return;
        }
        // Immediately push the new slot's center title, prompt, and tile checkmark (empty native slots
        // do NOT refresh R_ITEM_NAME / R_CATEGORY / R_USE_VISIBLE themselves on hover).
        paint_clothes_focus(r, f as usize);
        return;
    }
    let f = read::<u32>(r + R_FOCUS).unwrap_or(FOCUS_NONE) as usize;
    if f == FOCUS_NONE as usize {
        return;
    }
    if off == R_CENTRAL_NAME || off == R_USE_LABEL {
        write(r + off, 0u64);
        return;
    }
    if OUR_ROOT_FIELDS.contains(&off) {
        if f < ITEMS.len() {
            set_focused(f as u8);
            let state = if matches!(off, R_USE_VISIBLE | R_USE_ENABLED) { layer_state(f) } else { (false, false) };
            write_root_field(r, off, f, state);
        } else {
            set_focused(255);
            write_empty_root_field(r, off);
        }
    }
}

/// One of our root fields for clothing slot `i` (0..ITEMS.len()).
fn write_root_field(r: usize, off: usize, i: usize, (worn_here, taken_here): (bool, bool)) {
    let usable = (worn_here || taken_here) as u8;
    match off {
        R_CATEGORY => write(r + off, TXT_CLOTHING),
        R_ITEM_NAME => write(r + off, ITEMS[i].1),
        R_ITEM_N => write(r + off, 1u32),
        R_ITEM_OF => write(r + off, 1u32),
        R_ITEM_COUNTER => write(r + off, 0u8),
        R_USE_VISIBLE | R_USE_ENABLED => write(r + off, usable),
        R_WEAR_VISIBLE | R_WEAR_ENABLED => write(r + off, 0u8),
        _ => return,
    }
    if off == R_USE_VISIBLE {
        bbc_mods::pause_entries::set_label(TXT_PROMPT_FALLBACK, Some(if worn_here { c"Take Off" } else { c"Put On" }));
    }
}

/// Root fields when focusing empty slots 6..7 on the CLOTHES tab.
fn write_empty_root_field(r: usize, off: usize) {
    match off {
        R_CATEGORY => write(r + off, TXT_CLOTHING),
        R_ITEM_NAME => write(r + off, 0u32),
        R_ITEM_N => write(r + off, 1u32),
        R_ITEM_OF => write(r + off, 1u32),
        R_ITEM_COUNTER => write(r + off, 0u8),
        R_USE_VISIBLE | R_USE_ENABLED | R_WEAR_VISIBLE | R_WEAR_ENABLED => write(r + off, 0u8),
        _ => return,
    }
    if off == R_USE_VISIBLE {
        bbc_mods::pause_entries::set_label(TXT_PROMPT_FALLBACK, None);
    }
}

fn refresh_field(addr: usize) {
    // SAFETY: the script's own "field changed" native implementation (entry checked at install), same arguments,
    // called only from `redraw` / `on_field` (natives lock held, the wheel script's context on this thread).
    unsafe {
        let f: extern "win64" fn(u32, usize) = std::mem::transmute(base() + RVA_UI_REFRESH_FIELD);
        f(WHEEL_ROOT, addr);
    }
}

fn refresh_object(addr: usize) {
    // SAFETY: the script's own "object changed" native implementation (entry checked at install), same arguments,
    // called only from `redraw` / `on_field` (as above).
    unsafe {
        let f: extern "win64" fn(u32, usize) = std::mem::transmute(base() + RVA_UI_REFRESH_OBJECT);
        f(WHEEL_ROOT, addr);
    }
}

/// Redraw the wheel after pressing RB into CLOTHES (all 8 tiles + top bar + root) or using an item (focused tile + root).
/// Runs only from the natives lock on the thread running the wheel script's context.
fn redraw() {
    let full = NEED_FULL_REDRAW.load(Ordering::Relaxed);
    let partial = NEED_REDRAW.load(Ordering::Relaxed);
    if !full && !partial {
        return;
    }
    let ctx = WHEEL_CTX.load(Ordering::Relaxed);
    if ctx == 0 || script_ctx() != ctx || !holds_natives_lock() {
        return;
    }
    NEED_FULL_REDRAW.store(false, Ordering::Relaxed);
    NEED_REDRAW.store(false, Ordering::Relaxed);
    let r = ROOT.load(Ordering::Relaxed);
    if !is_root(r) || read::<u32>(r + R_TAB_INDEX).unwrap_or(0) == 0 {
        return;
    }
    let clothes = on_clothes_tab();
    sync_tab_bar(r);
    if full {
        if clothes {
            WHEEL_CLOSED_AT.store(0, Ordering::Relaxed);
            USED_IN_FOCUS.store(false, Ordering::Relaxed);
            WHEEL_CANCELLED.store(false, Ordering::Relaxed);
            snapshot_native_root(r);
            let mask = worn_mask();
            IN_OURS.with(|flag| flag.set(true));
            for slot in 0..8 {
                let tile = SLOT_TILE[slot].load(Ordering::Relaxed);
                if tile_slot(tile) == Some(slot as u32) {
                    if slot < ITEMS.len() {
                        write_clothing_tile(tile, (mask >> slot) & 1 != 0);
                    } else {
                        write_empty_tile(tile);
                    }
                    refresh_object(tile);
                }
            }
            let f = read::<u32>(r + R_FOCUS).unwrap_or(FOCUS_NONE) as usize;
            IN_OURS.with(|flag| flag.set(false));
            paint_clothes_focus(r, f);
            wlog(format!("entered CLOTHES tab via RB (focus={f}, mask={mask:06b})"));
        } else {
            bbc_mods::pause_entries::set_label(TXT_PROMPT_FALLBACK, None);
            FOCUSED_SLOT.store(255, Ordering::Relaxed);
            let snaps = *NATIVE_SNAP.lock().unwrap_or_else(|e| e.into_inner());
            IN_OURS.with(|flag| flag.set(true));
            for slot in 0..8 {
                let tile = SLOT_TILE[slot].load(Ordering::Relaxed);
                if snaps[slot].valid && tile_slot(tile) == Some(slot as u32) {
                    restore_native_tile(tile, snaps[slot]);
                    refresh_object(tile);
                }
            }
            restore_native_root(r);
            IN_OURS.with(|flag| flag.set(false));
            wlog("restored stock ITEMS tab".into());
        }
        return;
    }
    // Partial redraw: update focused clothing slot's checkmark + prompt after taking off / putting on a piece.
    if !clothes || !wheel_is_open() {
        return;
    }
    let f = read::<u32>(r + R_FOCUS).unwrap_or(FOCUS_NONE) as usize;
    if f < 8 {
        paint_clothes_focus(r, f);
    }
}

/// (the player wears a piece of this item, pieces of it are taken off and can be put back).
fn layer_state(i: usize) -> (bool, bool) {
    let Some(ped) = player_ped() else { return (false, false) };
    let w = worn(ped).iter().any(|p| item_of(p.slot) == Some(i));
    let t = !STATE.lock().unwrap_or_else(|e| e.into_inner()).taken[i].is_empty();
    (w, t)
}

// ---------------------------------------------------------------------------------------------------------------
// The tick: on a game script thread, at the natives lock

/// Called by the natives-lock hook on every script command; cheap when idle.
pub(crate) fn tick() {
    if !ON.load(Ordering::Relaxed) || IN_TICK.with(|f| f.get()) {
        return;
    }
    let now = ms() as u64;
    // A redraw is only done on a thread running the wheel script's context (fast TID check first,
    // falling back to `script_ctx()` only while a redraw is actually pending, so worker-thread
    // migration while the wheel stays toggled open never drops a redraw).
    let want_redraw = NEED_REDRAW.load(Ordering::Relaxed) || NEED_FULL_REDRAW.load(Ordering::Relaxed);
    let redraw_due = want_redraw && {
        let ctx = WHEEL_CTX.load(Ordering::Relaxed);
        ctx != 0 && (WHEEL_TID.load(Ordering::Relaxed) == unsafe { GetCurrentThreadId() } || script_ctx() == ctx)
    };
    let work_due = now.saturating_sub(LAST_TICK.load(Ordering::Relaxed)) >= 30;
    if !redraw_due && !work_due {
        return;
    }
    if work_due {
        LAST_TICK.store(now, Ordering::Relaxed);
    }
    IN_TICK.with(|f| f.set(true));
    let b = base();
    // SAFETY: the game's lock / unlock (entry of 0x140004B40 is checked by the hook that calls us) on the natives
    // lock, held around the work as the game's own script commands hold it (recursive).
    unsafe {
        let lock: extern "win64" fn(usize) = std::mem::transmute(b + RVA_LOCK);
        let unlock: extern "win64" fn(usize) = std::mem::transmute(b + RVA_UNLOCK);
        lock(b + RVA_NATIVES_LOCK);
        if redraw_due {
            redraw();
        }
        if work_due {
            work(now);
        }
        unlock(b + RVA_NATIVES_LOCK);
    }
    IN_TICK.with(|f| f.set(false));
}

fn work(now: u64) {
    let Some(player) = player_ped() else { return };

    // Safety fallback: if the wheel UI actually closed >250 ms ago and R_FOCUS=FOCUS_NONE was missed,
    // exit CLOTHES tab. Checks live wheel open state so `Hold & Release` mode never times out while open.
    if on_clothes_tab() {
        if wheel_is_open() {
            WHEEL_CLOSED_AT.store(0, Ordering::Relaxed);
        } else {
            let closed_at = WHEEL_CLOSED_AT.load(Ordering::Relaxed);
            if closed_at == 0 {
                WHEEL_CLOSED_AT.store(now, Ordering::Relaxed);
            } else if now.saturating_sub(closed_at) > 250 {
                leave_clothes_tab(TAB_ITEMS, false);
            }
        }
    }

    let picked = SELECT.swap(255, Ordering::Relaxed);
    if (picked as usize) < ITEMS.len() {
        use_item(player, picked as usize);
        NEED_REDRAW.store(true, Ordering::Relaxed);
    }

    if INPUT.swap(0, Ordering::Relaxed) == 1 && on_clothes_tab() {
        let r = ROOT.load(Ordering::Relaxed);
        let live_f = if is_root(r) { read::<u32>(r + R_FOCUS).unwrap_or(FOCUS_NONE) as usize } else { usize::MAX };
        let slot = if live_f < ITEMS.len() { live_f } else { FOCUSED_SLOT.load(Ordering::Relaxed) as usize };
        if slot < ITEMS.len() {
            set_focused(slot as u8);
            USED_IN_FOCUS.store(true, Ordering::Relaxed);
            use_item(player, slot);
            NEED_REDRAW.store(true, Ordering::Relaxed);
        }
    }

    let in_shop = crate::wardrobe::in_shop_or_wardrobe(now);
    let mut st = STATE.lock().unwrap_or_else(|e| e.into_inner());
    // A different character (model swap, story switch, OR Lucia <-> Mandy <-> Vicki character swap):
    // what was taken off belongs to the old one.
    let model = player_model(player);
    let who = if on_lucias_model(player) { crate::swap::lucia_plays_as() } else { 0 };
    if st.model != model || st.who != who {
        st.taken = Default::default();
        st.queue.clear();
        st.added.clear();
        st.readds = 0;
        st.rebase = None;
        st.base_for = 0;
        st.model = model;
        st.who = who;
        if who == MANDY_MODEL {
            // Preload 3a60010 (Mandy nipples 0x768f_20fb + Caucasian genitals 0x1ee1_efb2) and Lucia's
            // own look files (pubic hair 0x1058_a252) before the user opens the CLOTHES wheel.
            crate::swap::load_mandy_nipple_files();
            crate::swap::load_own_look_files(0);
        } else if who == VICKI_MODEL {
            // Preload Vicki's pack (nipples 0xc4f3_abea + overlays), 42a1010 (Vicki's exact-diffuse
            // genitals 0x0d0f_4c0d), and Lucia's own look files (pubic hair 0x1058_a252).
            crate::swap::load_wardrobe_pack(2);
            crate::swap::load_vicki_genital_files();
            crate::swap::load_own_look_files(0);
        }
    }
    // Vicki's nude base: once it is on (her nipples piece shows in the worn list) or after 8 s, the base's clothes come
    // off and hers go back on in ONE atomic composed (`kind == 3`) request.
    if let Some((keep, since)) = st.rebase.clone() {
        let w = worn(player);
        if w.iter().any(|p| p.item == 0xc4f3_abea) || now.saturating_sub(since) > 8000 {
            let off: Vec<Piece> = w.iter().copied().filter(|p| item_of(p.slot).is_some() && !keep.iter().any(|k| k.item == p.item)).collect();
            let on: Vec<Piece> = keep.iter().copied().filter(|k| !w.iter().any(|p| p.item == k.item)).collect();
            log(format!("{} UNDRESS Vicki: nude base on; {} of its clothing pieces off, {} of hers back on", ms(), off.len(), on.len()));
            let mut batch = Vec::with_capacity(off.len() + on.len() + 4);
            for p in off {
                batch.push(Step { piece: p, add: false });
            }
            for p in on {
                batch.push(Step { piece: p, add: true });
            }
            // If Bottoms/Underwear triggered the rebase, also apply Vicki's exact-diffuse genitals + pubic hair
            // (her look 0x738ab724 defines only chest pieces, not genitals).
            if !st.taken[2].is_empty() || !st.taken[3].is_empty() {
                crate::swap::load_vicki_genital_files();
                crate::swap::load_own_look_files(0);
                st.readds = 0;
                for &(item, slot) in VICKI_BOTTOM {
                    if !w.iter().any(|p| p.item == item) {
                        for p in &w {
                            if p.slot == slot && p.item != item {
                                batch.push(Step { piece: *p, add: false });
                            }
                        }
                        let piece = Piece { item, variant: BASE_VARIANT, slot };
                        if !st.added.iter().any(|p| p.item == item) {
                            st.added.push(piece);
                        }
                        if crate::wardrobe::item_def_exists(item) {
                            batch.push(Step { piece, add: true });
                            log(format!("{} UNDRESS Vicki rebase: adding nude piece {item:08x} in slot {slot:08x}", ms()));
                        } else {
                            log(format!("{} UNDRESS Vicki rebase: deferring nude piece {item:08x} in slot {slot:08x} until streamed", ms()));
                        }
                    }
                }
            }
            if !batch.is_empty() {
                st.queue.push_back(batch);
            }
            st.rebase = None;
            st.base_for = VICKI_MODEL;
        }
    }
    // One atomic batch per 200 ms so rapid clicks coalesce cleanly and every change uses the composer (`kind == 3`).
    if now.saturating_sub(LAST_STEP.load(Ordering::Relaxed)) >= 200
        && let Some(batch) = st.queue.pop_front()
    {
        LAST_STEP.store(now, Ordering::Relaxed);
        drop(st);
        apply_batch(player, &batch);
        if on_clothes_tab() && (FOCUSED_SLOT.load(Ordering::Relaxed) as usize) < ITEMS.len() {
            NEED_REDRAW.store(true, Ordering::Relaxed);
        }
        return;
    }
    // Pause keep-off / nude-readd while inside the safehouse wardrobe or a clothing store, and on exit
    // sync `taken` against `worn(player)` so any clothes equipped in the wardrobe/store stay on.
    if in_shop {
        st.was_in_shop = true;
        return;
    }
    if st.was_in_shop {
        st.was_in_shop = false;
        let now_worn = worn(player);
        let mut cleared = 0usize;
        for (idx, group) in st.taken.iter_mut().enumerate() {
            if !group.is_empty() && now_worn.iter().any(|w| item_of(w.slot) == Some(idx)) {
                group.clear();
                cleared += 1;
            }
        }
        if cleared > 0 {
            log(format!("{} UNDRESS synced after wardrobe/shop: cleared {} now-worn category(s)", ms(), cleared));
        }
    }
    // Keep taken-off pieces off: if the game dressed one again, take it off again.
    if st.queue.is_empty() && now.saturating_sub(LAST_KEEP.load(Ordering::Relaxed)) >= 1000 {
        LAST_KEEP.store(now, Ordering::Relaxed);
        let now_worn = worn(player);
        let again: Vec<Step> = st
            .taken
            .iter()
            .flatten()
            .filter(|p| now_worn.iter().any(|w| w.item == p.item))
            .map(|p| Step { piece: *p, add: false })
            .collect();
        if !again.is_empty() {
            log(format!("{} UNDRESS the game put {} piece(s) back on: taking them off again", ms(), again.len()));
            st.queue.push_back(again);
        }
        // The nude pieces we added, while anything is still off: if the game dressed them away, on again.
        if st.taken.iter().any(|t| !t.is_empty()) && st.readds < 5 {
            let mut lost = Vec::new();
            for p in &st.added {
                if !now_worn.iter().any(|w| w.item == p.item) && crate::wardrobe::item_def_exists(p.item) {
                    for w in &now_worn {
                        if w.slot == p.slot && w.item != p.item {
                            lost.push(Step { piece: *w, add: false });
                        }
                    }
                    lost.push(Step { piece: *p, add: true });
                }
            }
            if !lost.is_empty() {
                st.readds += 1;
                log(format!("{} UNDRESS {} added nude step(s) needed: putting them on again ({} of 5)", ms(), lost.len(), st.readds));
                if st.readds == 5 {
                    log(format!("{} UNDRESS the game keeps dropping the added nude pieces: given up", ms()));
                }
                st.queue.push_back(lost);
            }
        }
    }
}

/// Take Off / Put On for the wheel item `i`.
fn use_item(player: usize, i: usize) {
    let list = worn(player);
    for p in list.iter().filter(|p| BODY_SLOTS.contains(&p.slot)) {
        log_variants(*p);
    }
    let pieces: Vec<Piece> = list.iter().copied().filter(|p| item_of(p.slot) == Some(i)).collect();
    if !pieces.is_empty() {
        // Clear any conflicting wardrobe mix-and-match pins before locking `undress::STATE` (lock order).
        crate::wardrobe::clear_pins_for_slots(ITEMS[i].2);
    }
    let mut st = STATE.lock().unwrap_or_else(|e| e.into_inner());
    if !pieces.is_empty() {
        let who = crate::swap::lucia_plays_as();
        if who == VICKI_MODEL && st.base_for != who && st.rebase.is_none() && on_lucias_model(player) {
            // Vicki's first take-off: her nude base (look 0x738ab724) goes on, then her clothes minus these pieces.
            let keep: Vec<Piece> = list.iter().copied().filter(|p| item_of(p.slot).is_some() && !pieces.contains(p)).collect();
            log(format!("{} UNDRESS Vicki: {} off; putting her on her nude base 0x738ab724, {} clothing piece(s) go back over it", ms(), ITEMS[i].0, keep.len()));
            st.taken[i].extend(pieces);
            st.rebase = Some((keep, ms() as u64));
            drop(st);
            crate::swap::wear_vicki_nude_base();
            return;
        }
        if who == MANDY_MODEL && on_lucias_model(player) {
            // Keep Mandy's own bodyuppers, bodylowers, SKINTONE, shape and weight intact;
            // preload Mandy-tone-group nipple pack (`packs.rpf@3a60010`) so `0x768f_20fb` streams cleanly.
            crate::swap::load_mandy_nipple_files();
        }
        log(format!(
            "{} UNDRESS {}: taking off {}",
            ms(),
            ITEMS[i].0,
            pieces.iter().map(|p| format!("{:08x}/{:08x} slot {:08x}", p.item, p.variant, p.slot)).collect::<Vec<_>>().join(", ")
        ));
        let mut batch: Vec<Step> = pieces.iter().copied().map(|piece| Step { piece, add: false }).collect();
        st.taken[i].extend(pieces);
        if on_lucias_model(player) {
            // Lucia's own files are needed only for Lucia's pieces (Vicki's top comes from Vicki's pack;
            // Mandy nipples + Caucasian genitals 0x1ee1_efb2 come from 3a60010).
            let need_mandy = nude_for(i).iter().any(|&(item, _)| {
                !list.iter().any(|p| p.item == item) && PACK_3A60010_ITEMS.contains(&item)
            });
            if need_mandy {
                crate::swap::load_mandy_nipple_files();
                st.readds = 0;
            }
            let need_vicki_gen = nude_for(i).iter().any(|&(item, _)| {
                !list.iter().any(|p| p.item == item) && PACK_42A1010_ITEMS.contains(&item)
            });
            if need_vicki_gen {
                crate::swap::load_vicki_genital_files();
                st.readds = 0;
            }
            let need_vicki = nude_for(i).iter().any(|&(item, _)| {
                !list.iter().any(|p| p.item == item) && VICKI_TOP.iter().any(|v| v.0 == item)
            });
            if need_vicki {
                crate::swap::load_wardrobe_pack(2);
                st.readds = 0;
            }
            let needed = nude_for(i).iter().any(|&(item, _)| {
                !list.iter().any(|p| p.item == item)
                    && !VICKI_TOP.iter().any(|v| v.0 == item)
                    && !PACK_3A60010_ITEMS.contains(&item)
                    && !PACK_42A1010_ITEMS.contains(&item)
            });
            if needed {
                // Run 10: Lucia's pieces put on Mandy's look were dropped at once (Mandy's files define no nude piece;
                // the pieces live in Lucia's file). Ask the swap engine to load Lucia's own look's files first.
                crate::swap::load_own_look_files(0);
                st.readds = 0;
            }
            for &(item, slot) in nude_for(i) {
                if !list.iter().any(|p| p.item == item) {
                    // Remove any wrong-character piece currently occupying this nude slot.
                    for p in &list {
                        if p.slot == slot && p.item != item {
                            batch.push(Step { piece: *p, add: false });
                        }
                    }
                    let piece = Piece { item, variant: BASE_VARIANT, slot };
                    if !st.added.iter().any(|p| p.item == item) {
                        st.added.push(piece);
                    }
                    if crate::wardrobe::item_def_exists(item) {
                        batch.push(Step { piece, add: true });
                        log(format!("{} UNDRESS missing nude piece {item:08x} in slot {slot:08x}: adding", ms()));
                    } else {
                        log(format!("{} UNDRESS missing nude piece {item:08x} in slot {slot:08x}: deferring until streamed", ms()));
                    }
                }
            }
        }
        if !batch.is_empty() {
            st.queue.push_back(batch);
        }
    } else if !st.taken[i].is_empty() {
        let back = std::mem::take(&mut st.taken[i]);
        log(format!("{} UNDRESS {}: putting {} piece(s) back on", ms(), ITEMS[i].0, back.len()));
        if on_lucias_model(player) && back.iter().any(|p| !crate::wardrobe::item_def_exists(p.item)) {
            crate::swap::load_own_look_files(0);
            crate::swap::load_wardrobe_pack(1);
            crate::swap::load_wardrobe_pack(2);
            crate::swap::load_wardrobe_pack(3);
            log(format!("{} UNDRESS {}: one or more put-back defs missing; requested packs", ms(), ITEMS[i].0));
        }
        let batch: Vec<Step> = back.into_iter().map(|piece| Step { piece, add: true }).collect();
        st.queue.push_back(batch);
    } else {
        log(format!(
            "{} UNDRESS {}: nothing worn, nothing to put back; worn now (item/variant slot): {}",
            ms(),
            ITEMS[i].0,
            list.iter().map(|p| format!("{:08x}/{:08x} {:08x}", p.item, p.variant, p.slot)).collect::<Vec<_>>().join(", ")
        ));
    }
}

/// Registers an item's `0x92f4b557` genitals/nude token in the engine's global whitelist
/// (`0x1478a94e0`, checked by `req_add` at `0x141d8e224..0x141d8e25d`). Rockstar's own
/// `0x142773ff0` only whitelists Jason (`0x7d49e472`/`0x76978833`) and Lucia
/// (`0x5ba5864b`/`0x1058a252`/`0xc4a50ff5`), so `req_add` silently rejects Mandy's
/// `0x1ee1_efb2` and Vicki's `0x0d0f_4c0d` unless their tokens are registered via `0x142776a40`.
fn whitelist_nude_token(item: u32, variant: u32) {
    let b = base();
    if b == 0 {
        return;
    }
    // SAFETY: entry bytes of RVA_GET_NUDE_TOKEN and RVA_WHITELIST_ADD verified at install;
    // exact call sequence of `0x14277403f..0x142774068`, serialized under `RVA_CLOTH_LOCK`
    // (`0x147895ab8`, the same lock `req_add` acquires at `0x141d8e133`).
    unsafe {
        let item_def: extern "win64" fn(u32, u32) -> usize = std::mem::transmute(b + RVA_ITEM_DEF);
        let get_token: extern "win64" fn(u32, u32, u32) -> usize = std::mem::transmute(b + RVA_GET_NUDE_TOKEN);
        let whitelist_add: extern "win64" fn(u64) = std::mem::transmute(b + RVA_WHITELIST_ADD);
        let lock: extern "win64" fn(usize) = std::mem::transmute(b + RVA_LOCK);
        let unlock: extern "win64" fn(usize) = std::mem::transmute(b + RVA_UNLOCK);

        let def = item_def(0, item);
        if def < 0x1_0000 {
            return;
        }
        let id = read::<u32>(def).unwrap_or(item);
        let tag = get_token(id, variant, 0);
        if tag < 0x1_0000 {
            return;
        }
        let token = read::<u64>(tag + 8).unwrap_or(0);
        if token == 0 {
            return;
        }
        lock(b + RVA_CLOTH_LOCK);
        whitelist_add(token);
        unlock(b + RVA_CLOTH_LOCK);
        log(format!("{} UNDRESS whitelisted nude token {token:016x} for item {item:08x}/{variant:08x}", ms()));
    }
}

fn apply_batch(ped: usize, batch: &[Step]) {
    if batch.is_empty() {
        return;
    }
    for s in batch {
        if s.add && (PACK_3A60010_ITEMS.contains(&s.piece.item) || PACK_42A1010_ITEMS.contains(&s.piece.item)) {
            whitelist_nude_token(s.piece.item, s.piece.variant);
        }
    }
    let raw: Vec<(u32, u32, bool)> = batch.iter().map(|s| (s.piece.item, s.piece.variant, s.add)).collect();
    let res = crate::wardrobe::apply_pieces_atomic(ped, &raw);
    let desc: Vec<String> = batch
        .iter()
        .map(|s| format!("{} {:08x}/{:08x} ({:08x})", if s.add { "on" } else { "off" }, s.piece.item, s.piece.variant, s.piece.slot))
        .collect();
    log(format!("{} UNDRESS atomic [{}] -> {res:?}", ms(), desc.join(", ")));
}

// ---------------------------------------------------------------------------------------------------------------
// Pad hook (`ioPad::SetButton` at 0x0439_EEB0): handles Xbox, PlayStation, and Keyboard+Mouse uniformly.
// Cycles WEAPONS -> ITEMS -> CLOTHES -> WEAPONS on RB (Q on keyboard), swallowing RB only on ITEMS -> CLOTHES.

unsafe extern "win64" fn hook_pad_set_button(pad: usize, btn: u32, mut pressed: u32) {
    if ON.load(Ordering::Relaxed) {
        let down = pressed != 0;
        if btn == PAD_BTN_LB {
            if down {
                WHEEL_PAD.store(pad, Ordering::Relaxed);
                WHEEL_HELD.store(true, Ordering::Relaxed);
            } else if WHEEL_PAD.load(Ordering::Relaxed) == pad {
                WHEEL_HELD.store(false, Ordering::Relaxed);
            }
        } else {
            // Adopt the active pad if LB wasn't seen on it (e.g. switched between controller and KB+M
            // while the wheel stayed open in Hold & Release mode).
            let mut active_pad = WHEEL_PAD.load(Ordering::Relaxed);
            if active_pad != pad
                && down
                && matches!(btn, PAD_BTN_RB | PAD_BTN_A | PAD_BTN_DPAD_DOWN | PAD_BTN_B)
                && wheel_is_open()
            {
                WHEEL_PAD.store(pad, Ordering::Relaxed);
                active_pad = pad;
            }
            if active_pad == pad {
                if btn == PAD_BTN_RB {
                    let was = WAS_RB.swap(down, Ordering::Relaxed);
                    if down && !was {
                        let tab = TAB_STATE.load(Ordering::Relaxed);
                        let open = wheel_is_open();
                        if tab == TAB_ITEMS && open && !game_confirmed_weapons() {
                            TAB_STATE.store(TAB_CLOTHES, Ordering::Relaxed);
                            SWALLOW_RB.store(true, Ordering::Relaxed);
                            NEED_FULL_REDRAW.store(true, Ordering::Relaxed);
                        } else if tab == TAB_CLOTHES && open {
                            // Leave CLOTHES without swallow grace so the game's HUD_QUICK_SELECT
                            // tab-switch event for RB passes through and cycles back to WEAPONS.
                            leave_clothes_tab(TAB_ITEMS, false);
                        }
                    }
                    if SWALLOW_RB.load(Ordering::Relaxed) {
                        if !down {
                            SWALLOW_RB.store(false, Ordering::Relaxed);
                        }
                        pressed = 0;
                    }
                } else if btn == PAD_BTN_A {
                    // the game's `usePrompt` ("Take Off" / "Put On") is `uiInputMessageWheelQuickDown`
                    // = `INPUT_HUD_QUICK_SELECT_QUICK_USE_RDOWN` (A / Cross / Enter).
                    let was = WAS_A.swap(down, Ordering::Relaxed);
                    if down && !was && on_clothes_tab() && wheel_is_open() {
                        INPUT.store(1, Ordering::Relaxed);
                        SWALLOW_A.store(true, Ordering::Relaxed);
                    }
                    if SWALLOW_A.load(Ordering::Relaxed) {
                        if !down {
                            SWALLOW_A.store(false, Ordering::Relaxed);
                        }
                        pressed = 0;
                    }
                } else if btn == PAD_BTN_DPAD_DOWN {
                    let was = WAS_DOWN.swap(down, Ordering::Relaxed);
                    if down && !was && on_clothes_tab() && wheel_is_open() {
                        INPUT.store(1, Ordering::Relaxed);
                        SWALLOW_DOWN.store(true, Ordering::Relaxed);
                    }
                    if SWALLOW_DOWN.load(Ordering::Relaxed) {
                        if !down {
                            SWALLOW_DOWN.store(false, Ordering::Relaxed);
                        }
                        pressed = 0;
                    }
                } else if btn == PAD_BTN_B {
                    let was = WAS_B.swap(down, Ordering::Relaxed);
                    if down && !was && on_clothes_tab() && wheel_is_open() {
                        WHEEL_CANCELLED.store(true, Ordering::Relaxed);
                    }
                }
            }
        }
    }
    let orig: unsafe extern "win64" fn(usize, u32, u32) =
        unsafe { std::mem::transmute(ORIG_PAD_SET_BUTTON.load(Ordering::Acquire)) };
    unsafe { orig(pad, btn, pressed) };
}

fn get_on() -> bool {
    ON.load(Ordering::Relaxed)
}

fn set_on(on: bool) {
    ON.store(on, Ordering::Relaxed);
    apply_tab_labels(on);
    if !on {
        leave_clothes_tab(TAB_WEAPONS, false);
        SWALLOW_RB.store(false, Ordering::Relaxed);
        SWALLOW_A.store(false, Ordering::Relaxed);
        SWALLOW_DOWN.store(false, Ordering::Relaxed);
    }
}

/// Called by `wardrobe` when the player equips a new outfit or clothing piece, so Undress's
/// keep-off loop does not strip pieces in slots the player deliberately dressed.
pub(crate) fn clear_taken_for_slots(slots: &[u32]) {
    let mut st = STATE.lock().unwrap_or_else(|e| e.into_inner());
    for group in &mut st.taken {
        group.retain(|p| !slots.contains(&p.slot));
    }
    for batch in &mut st.queue {
        batch.retain(|step| step.add || !slots.contains(&step.piece.slot));
    }
    st.queue.retain(|batch| !batch.is_empty());
}

pub fn install(base: usize) {
    BASE.store(base, Ordering::Release);
    for (rva, entry) in ENTRIES {
        // SAFETY: reading the mapped image before the title runs.
        if unsafe { std::slice::from_raw_parts((base + rva) as *const u8, entry.len()) } != *entry {
            tracing::warn!("undress: this game build differs at {:#x}: mod left off", 0x1_4000_0000usize + rva);
            return;
        }
    }
    // SAFETY: entry bytes of RVA_PAD_SET_BUTTON verified above; installed before title runs.
    if let Err(e) = bbc_mods::host::detour_rip(
        base + RVA_PAD_SET_BUTTON,
        PAD_SET_BUTTON_ENTRY,
        &[],
        hook_pad_set_button as *const () as usize,
        &ORIG_PAD_SET_BUTTON,
    ) {
        tracing::warn!("undress: failed to hook pad button setter: {e}; mod left off");
        return;
    }
    bbc_mods::pause_entries::set_label(TXT_BRA, Some(c"Bra / Pasties"));
    bbc_mods::pause_entries::set_label(TXT_UNDERWEAR, Some(c"Underwear"));
    bbc_mods::pause_entries::set_label(TXT_ACCESSORIES, Some(c"Accessories"));
    bbc_mods::switches::register(bbc_mods::switches::Switch {
        group: "Undress",
        key: "undress.on",
        label: "Undress",
        help: "Adds a dedicated CLOTHES tab at the top of the loadout wheel (WEAPONS | ITEMS | CLOTHES, cycled with RB / Q) with fixed slots for Top, Bra / Pasties, Bottoms, Underwear, Shoes, and Accessories.",
        get: get_on,
        set: set_on,
    });
    apply_tab_labels(get_on());
    crate::undress_log::install(base, std::env::var("BBC_UNDRESS_LOG").ok().as_deref() == Some("1"));
    tracing::info!("undress: installed (on = {}, 3-tab WEAPONS|ITEMS|CLOTHES)", get_on());
}
