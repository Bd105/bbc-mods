//! Cross-character wardrobe tab ("Mandy and Vicki") inside the native safehouse wardrobe.
//!
//! Only injected into the safehouse Wardrobe node (`0x8B4A_FEEF` inside catalog `0xD1F7_F979`)
//! when playing on Lucia's model (Lucia, Mandy, or Vicki; never shown for Jason and never
//! shown in clothing stores).
//!
//! Architecture (verified against `game_scarlett_master.exe` 1.0.2.1):
//! 1. `RVA_CAT_SUBCATS` (`0x03E9_B500`): lazily appends a synthetic `CatalogNode` (`0xBEBE_3000`,
//!    labeled `"Mandy and Vicki"` via `bbc_mods::pause_entries::set_label`) to the safehouse
//!    `Wardrobe` node's children list. Each child node (`0xBEBE_4000 + i`) represents one curated
//!    Mandy or Vicki outfit/piece (clothing/swimwear/footwear/accessories ONLY — never body, head,
//!    hair, skin, nails, brows, lashes, piercings, or nipples) and carries a pool of real owned
//!    `ItemRef`s copied from `Wardrobe`'s tree so the wardrobe script itself builds genuine
//!    GC-managed UI rows without forging any script objects or writing fake hashes to savegames.
//! 2. `RVA_UI_PUSH_EVENT` (`0x01B9_6760`): observes `SHOP_MENU` (`0x4CE0_2008`) events while the
//!    `"Mandy and Vicki"` tab is active:
//!    - `item_focused` (`0x9847_50E7`): queues live 3D preview on the player ped.
//!    - Select (`SelectionButtonPressed` on `0x7344_6E9B`, or list `item_selected` `0xB841_988C`
//!      when `ev[2] != TAB_GROUP_ID`): commits the outfit/piece permanently, clears conflicting
//!      Undress `taken` slots, and swallows the event so the menu stays on `"Mandy and Vicki"`.
//!    - Tab switch away / `Backward` / `Exit`: restores the committed outfit if a preview was
//!      uncommitted, and leaves the tab cleanly.
//! 3. `tick()`: runs on a game script thread under the natives lock (called from `undress_log::lock_seen`),
//!    applying queued `RVA_PUT_PIECE` (`0x0385_0C10`) removals/additions safely.

use std::collections::VecDeque;
use std::ffi::CStr;
use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering};

use crate::undress_log::{log, ms, read};

// Game RVAs (1.0.2.1, verified via disassembly of 0x143850c10, 0x143e9b500, 0x141b96760).
const RVA_CATALOG_TREE: usize = 0x0ABB_8E50;
const RVA_CAT_FIND_ROOT: usize = 0x05EB_BD30;
const RVA_CAT_SUBCATS: usize = 0x03E9_B500;
const RVA_UI_PUSH_EVENT: usize = 0x01B9_6760;
const RVA_PUT_PIECE: usize = 0x0385_0C10;
const RVA_GET_PED_COMP: usize = 0x00FE_83B0;
const RVA_GET_PED_FLAGS: usize = 0x04EF_6280;
#[allow(dead_code)]
const RVA_COMP_USE_REQ: usize = 0x00AB_F950;
const RVA_GET_REQ_INFO: usize = 0x04E5_9150;
const RVA_REQ_ALLOC: usize = 0x01AD_8D40;
const RVA_REQ_INIT: usize = 0x01AA_B2B0;
const RVA_REQ_ATTACH: usize = 0x01AD_8A60;
const RVA_REQ_REMOVE: usize = 0x0277_7040;
const RVA_REQ_ADD: usize = 0x01D8_E120;
const RVA_REQ_SUBMIT: usize = 0x0279_93D0;
const RVA_PED_POOL: usize = 0x0ABB_6918;
const RVA_CB1_INVOKE: usize = 0x0279_9230;
const RVA_CB1_COPY: usize = 0x0236_C450;
const RVA_CB2_INVOKE: usize = 0x0279_9220;
const RVA_CB2_COPY: usize = 0x013B_41F0;
const RVA_CB_NOOP: usize = 0x0000_4380;
const RVA_ITEM_DEF: usize = 0x0006_5FB0;
const RVA_LOCK: usize = 0x0000_4B40;
const RVA_UNLOCK: usize = 0x04D9_DAB0;
const RVA_NATIVES_LOCK: usize = 0x0AAD_44E0;
const RVA_PLAYER_PED: usize = 0x0AB5_6E38;
const RVA_COMP_MUL: usize = 0x0ABB_EECC;
const RVA_COMP_TABLE: usize = 0x0ABB_EED8;
const RVA_COMP_POOL: usize = 0x0ABB_EEE8;

const SUBCATS_ENTRY: &[u8] = &[0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54];
const PUSH_EVENT_ENTRY: &[u8] = &[0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54];
const PUT_PIECE_ENTRY: &[u8] = &[0x41, 0x57, 0x41, 0x56, 0x56];

// Catalog & UI hashes.
const CAT_WARDROBE: u32 = 0xD1F7_F979;
const NODE_WARDROBE: u32 = 0x8B4A_FEEF;
const NODE_OUTFITS: u32 = 0x0EBA_FD9B;
const NODE_TOPS: u32 = 0xF037_FB2C;

const CHAN_SHOP_MENU: u32 = 0x4CE0_2008;
const CHAN_HUD_QUICK_SELECT: u32 = 0x2c79_0e9c;
const EV_ITEM_FOCUSED: u32 = 0x9847_50E7;
const EV_ITEM_UNFOCUSED: u32 = 0xDA4D_50F6;
const EV_ITEM_SELECTED: u32 = 0xB841_988C;
const EV_SCREEN_HOTKEY: u32 = 0x7344_6E9B;
/// Hotkey / button-prompt action event (bit 8 in `0x142329530`, observed on Exit `728e4b44`).
const EV_HOTKEY_ACTION: u32 = 0x3710_4AFD;
/// RB / LB top-level tab switch events on SHOP_MENU (observed in live capture).
const EV_TAB_NEXT: u32 = 0x29EB_385C;
const EV_TAB_PREV: u32 = 0xD4E9_057D;
/// Control hash carried in `ev[2]` by `PRE_Tab_Group` when a top-level wardrobe tab is picked.
const TAB_GROUP_ID: u32 = 0x26D9_6F23;
/// Case-kept joaat("shop_controller_menu"): the UI data root for wardrobes and clothing shops.
pub(crate) const SHOP_ROOT: u32 = 0x37a2_5411;

// Hotkey parameter hashes (lowercased & case-kept joaat).
const HK_SELECT_LO: u32 = 0xAE6E_6837;
const HK_SELECT_KEPT: u32 = 0x8D53_25BC;
const HK_BACK_LO: u32 = 0x32CE_DAF3;
const HK_BACK_KEPT: u32 = 0xD27D_430A;
const HK_EXIT_LO: u32 = 0x728E_4B44;
const HK_EXIT_KEPT: u32 = 0x7D8F_BFBA;

// Custom label hashes (disjoint from undress 0xBEBE_1xxx and radio 0xBEBE_2xxx).
const TXT_TAB_MV: u32 = 0xBEBE_3000;
const TXT_ITEM_BASE: u32 = 0xBEBE_4000;

// Character & variant hashes.
const LUCIA_MODEL: u64 = 0x6b13_b6b4_3f95_9856;
const MANDY_MODEL: u64 = 0x9546_0bfd_b390_7738;
const VICKI_MODEL: u64 = 0x6307_3d1e_e4a0_783a;
const BASE_VARIANT: u32 = 0x44e2_1c90; // joaat("base")

// Nude nipple & areola overlay pieces (only added if absent; each character uses her own pack).
const SLOT_BODYNIPPLES: u32 = 0x560b_fb65;
const SLOT_AREOLAS: u32 = 0x0458_b227;
const SLOT_VICKI_STAGE_SKIN: u32 = 0x8f42_dc14;
const LUCIA_NIPPLES: u32 = 0xc4a5_0ff5;
const MANDY_NIPPLES: u32 = 0x768f_20fb;
const VICKI_NIPPLES: u32 = 0xc4f3_abea;
const VICKI_AREOLAS: u32 = 0xb6eb_5ca8;
const VICKI_STAGE_SKIN: u32 = 0xce4d_ee0e;

// Clothing & wearable accessory slots ONLY.
// NEVER includes Heads, EYES, eyecaps, teeth, bodyuppers, bodylowers, brows, lashes,
// SKINTONE, Hair, fingernails, toenails, haircolor, BODYNIPPLES, bodygenitals, bodyhairgenitals,
// piercings, or any body-shape / nodraw parameter.
const SLOT_TSHIRTS: u32 = 0xb717_4333;
const SLOT_TANKTOPS: u32 = 0x3f50_f104;
const SLOT_SHIRTS: u32 = 0x1b3e_549c;
const SLOT_HOODIES: u32 = 0x70d4_be6a;
const SLOT_PANTS: u32 = 0x1d4c_528a;
const SLOT_SHORTS: u32 = 0x9173_11a8;
const SLOT_SKIRTS: u32 = 0xa0e3_ab7f;
const SLOT_SHOES: u32 = 0xd7c6_badd;
const SLOT_BOOTS: u32 = 0x777e_c6ef;
const SLOT_SOCKS: u32 = 0x7b42_0f92;
const SLOT_BRAS: u32 = 0xa997_270c;
const SLOT_BASETOPS: u32 = 0x3459_6ce1;
const SLOT_LINGERIE: u32 = 0xb26e_035d;
const SLOT_SWIMSUIT: u32 = 0x1fa3_2872;
const SLOT_UNDIES: u32 = 0x768b_c00a;
const SLOT_BASEBOTTOMS: u32 = 0x4e34_7dc1;
const SLOT_NECKLACES: u32 = 0x284f_1925;
const SLOT_BRACELETS: u32 = 0xe42f_a6f7;
const SLOT_WATCHES: u32 = 0x7fe8_4e9e;
const SLOT_SHADES: u32 = 0xd49a_5421;
const SLOT_BANDANAS: u32 = 0xb8f8_d0ae;
const SLOT_RINGS: u32 = 0x7939_aa29;
const SLOT_TAPES: u32 = 0xb448_9362;

const TOP_OUTER_SLOTS: &[u32] = &[
    SLOT_TSHIRTS,
    SLOT_TANKTOPS,
    SLOT_SHIRTS,
    SLOT_HOODIES,
    0xb82d_0dba,
    0xac64_1c9a,
    0x690f_fee0,
    0x96b7_9275,
    0xe067_789f,
    0xac82_ad6b,
    SLOT_SWIMSUIT,
    SLOT_LINGERIE,
];

const BRA_PIECE_STRIP: &[u32] = &[
    SLOT_TSHIRTS,
    SLOT_TANKTOPS,
    SLOT_SHIRTS,
    SLOT_HOODIES,
    0xb82d_0dba,
    0xac64_1c9a,
    0x690f_fee0,
    0x96b7_9275,
    0xe067_789f,
    0xac82_ad6b,
    SLOT_SWIMSUIT,
    SLOT_LINGERIE,
    SLOT_BRAS,
    SLOT_BASETOPS,
];

/// Strips outer tops + old tapes while preserving Bras/Corsets and Fishnet Basetops for layering.
const TAPE_PIECE_STRIP: &[u32] = &[
    SLOT_TSHIRTS,
    SLOT_TANKTOPS,
    SLOT_SHIRTS,
    SLOT_HOODIES,
    0xb82d_0dba,
    0xac64_1c9a,
    0x690f_fee0,
    0x96b7_9275,
    0xe067_789f,
    0xac82_ad6b,
    SLOT_SWIMSUIT,
    SLOT_LINGERIE,
    SLOT_TAPES,
];

/// Strips outer tops + old bras while preserving X-Pasties (`SLOT_TAPES`) and Fishnet Basetops for layering.
const CORSET_PIECE_STRIP: &[u32] = &[
    SLOT_TSHIRTS,
    SLOT_TANKTOPS,
    SLOT_SHIRTS,
    SLOT_HOODIES,
    0xb82d_0dba,
    0xac64_1c9a,
    0x690f_fee0,
    0x96b7_9275,
    0xe067_789f,
    0xac82_ad6b,
    SLOT_SWIMSUIT,
    SLOT_LINGERIE,
    SLOT_BRAS,
];

const UNDIES_PIECE_STRIP: &[u32] = &[
    SLOT_PANTS,
    SLOT_SHORTS,
    SLOT_SKIRTS,
    SLOT_SWIMSUIT,
    SLOT_LINGERIE,
    SLOT_UNDIES,
    SLOT_BASEBOTTOMS,
];

const BASEBOTTOM_PIECE_STRIP: &[u32] = &[
    SLOT_PANTS,
    SLOT_SHORTS,
    SLOT_SKIRTS,
    SLOT_SWIMSUIT,
    SLOT_BASEBOTTOMS,
];

const SHORTS_PIECE_STRIP: &[u32] = &[
    SLOT_PANTS,
    SLOT_SHORTS,
    SLOT_SKIRTS,
    SLOT_SWIMSUIT,
];

const FOOTWEAR_SLOTS: &[u32] = &[SLOT_SHOES, SLOT_BOOTS, SLOT_SOCKS];
const SLOT_HATS: u32 = 0x9925_c067;
const SLOT_SCARVES: u32 = 0x2a22_b906;
const SLOT_BELTS: u32 = 0xa6d1_34c6;
const SLOT_GLOVES: u32 = 0xeabe_0032;

const ACCESSORY_SLOT_GROUPS: &[&[u32]] = &[
    &[SLOT_NECKLACES],
    &[SLOT_BRACELETS],
    &[SLOT_WATCHES],
    &[SLOT_SHADES],
    &[SLOT_BANDANAS],
    &[SLOT_RINGS],
    &[SLOT_TAPES],
    &[SLOT_HATS],
    &[SLOT_SCARVES],
    &[SLOT_BELTS],
    &[SLOT_GLOVES],
];

const FULL_OUTFIT_STRIP: &[u32] = &[
    SLOT_TSHIRTS,
    SLOT_TANKTOPS,
    SLOT_SHIRTS,
    SLOT_HOODIES,
    0xb82d_0dba, // Jackets
    0xac64_1c9a,
    0x690f_fee0,
    0x96b7_9275,
    0xe067_789f, // Dress
    0xac82_ad6b,
    0xa292_6f9b, // Dresses
    0x8024_7d56, // Jumpsuits
    0xa90a_e93c, // Overalls
    0xbcfe_ad6c, // Rompers
    0xf2a8_5059, // Bodysuits
    0xe06d_30ce, // Coats
    0x485e_e834, // Vests
    0x1f46_faee, // Sweaters
    0x1b2a_e76c,
    SLOT_PANTS,
    SLOT_SHORTS,
    SLOT_SKIRTS,
    SLOT_SHOES,
    SLOT_BOOTS,
    SLOT_SOCKS,
    SLOT_BRAS,
    SLOT_BASETOPS,
    SLOT_LINGERIE,
    SLOT_SWIMSUIT,
    SLOT_UNDIES,
    SLOT_BASEBOTTOMS,
    SLOT_NECKLACES,
    SLOT_BRACELETS,
    SLOT_WATCHES,
    SLOT_SHADES,
    SLOT_BANDANAS,
    SLOT_RINGS,
    SLOT_TAPES,
    0x9925_c067, // Hats
    0x2a22_b906, // Scarves
    0xa6d1_34c6, // Belts
    0xeabe_0032, // Gloves
];

#[derive(Clone, Copy)]
struct Entry {
    label: &'static CStr,
    /// Pack required for these pieces: 1 = Mandy (`packs.rpf@387e010`), 2 = Vicki (`packs.rpf@3c74010`).
    pack: u8,
    /// Slots to strip before putting on `pieces` (strictly clothing/wearable-accessory slots).
    strip_slots: &'static [u32],
    /// Whether this entry leaves the chest uncovered (so own nipples should be ensured if absent).
    topless: bool,
    /// `(piece_hash, slot_hash)` — all use variant `BASE_VARIANT` (`0x44E2_1C90`).
    pieces: &'static [(u32, u32)],
}

const MV_CATALOG: &[Entry] = &[
    // --- Mandy's Bikini & mix-and-match ---
    Entry {
        label: c"Mandy's Bikini",
        pack: 1,
        strip_slots: FULL_OUTFIT_STRIP,
        topless: false,
        pieces: &[
            (0x662d_9bf7, SLOT_BRAS),
            (0x191c_995c, SLOT_UNDIES),
            (0x9690_a6d0, SLOT_SHOES),
            (0xbcb9_eef9, SLOT_NECKLACES),
        ],
    },
    Entry {
        label: c"Mandy's Bikini Top",
        pack: 1,
        strip_slots: BRA_PIECE_STRIP,
        topless: false,
        pieces: &[(0x662d_9bf7, SLOT_BRAS)],
    },
    Entry {
        label: c"Mandy's Bikini Bottom",
        pack: 1,
        strip_slots: UNDIES_PIECE_STRIP,
        topless: false,
        pieces: &[(0x191c_995c, SLOT_UNDIES)],
    },
    // --- Vicki's Bikinis, Fishnets & mix-and-match ---
    Entry {
        label: c"Vicki's G-String Bikini",
        pack: 2,
        strip_slots: FULL_OUTFIT_STRIP,
        topless: false,
        pieces: &[
            (0x4a3a_9b7b, SLOT_BRAS),
            (0xd4eb_5470, SLOT_UNDIES),
            (0xfb74_931b, SLOT_BOOTS),
            (0x5981_b546, SLOT_NECKLACES),
            (0x0358_22c8, SLOT_BRACELETS),
        ],
    },
    Entry {
        label: c"Vicki's Fishnet Bikini",
        pack: 2,
        strip_slots: FULL_OUTFIT_STRIP,
        topless: false,
        pieces: &[
            (0xaa0b_c8d2, SLOT_BRAS),
            (0x5445_1fcd, SLOT_UNDIES),
            (0x11a1_bdcf, SLOT_BASETOPS),
            (0x18b3_299a, SLOT_BASEBOTTOMS),
            (0xb987_1841, SLOT_BOOTS),
            (0x5981_b546, SLOT_NECKLACES),
        ],
    },
    Entry {
        label: c"Vicki's Bikini & Hotpants",
        pack: 2,
        strip_slots: FULL_OUTFIT_STRIP,
        topless: false,
        pieces: &[
            (0x1da8_d37c, SLOT_BRAS),
            (0x8927_e475, SLOT_SHORTS),
            (0xcb81_cbef, SLOT_BANDANAS),
            (0x2bef_8f94, SLOT_SHOES),
            (0x7d9f_739f, SLOT_SHADES),
        ],
    },
    Entry {
        label: c"Vicki's Fishnet Stockings",
        pack: 2,
        strip_slots: FULL_OUTFIT_STRIP,
        topless: true,
        pieces: &[
            (0x11a1_bdcf, SLOT_BASETOPS),
            (0x5445_1fcd, SLOT_UNDIES),
            (0x18b3_299a, SLOT_BASEBOTTOMS),
            (0xb987_1841, SLOT_BOOTS),
            (0x5981_b546, SLOT_NECKLACES),
        ],
    },
    Entry {
        label: c"Vicki's Corset & X-Pasties",
        pack: 3,
        strip_slots: FULL_OUTFIT_STRIP,
        topless: false,
        pieces: &[
            (0xfe94_1ccf, SLOT_TAPES),
            (0x8445_3f32, SLOT_BRAS),
            (0x11a1_bdcf, SLOT_BASETOPS),
            (0xd4eb_5470, SLOT_UNDIES),
            (0xf964_2950, SLOT_BOOTS),
            (0x5981_b546, SLOT_NECKLACES),
        ],
    },
    Entry {
        label: c"Vicki's X-Pasties (Tape)",
        pack: 3,
        strip_slots: TAPE_PIECE_STRIP,
        topless: false,
        pieces: &[(0xfe94_1ccf, SLOT_TAPES)],
    },
    Entry {
        label: c"Vicki's Black Corset",
        pack: 3,
        strip_slots: CORSET_PIECE_STRIP,
        topless: false,
        pieces: &[(0x8445_3f32, SLOT_BRAS)],
    },
    Entry {
        label: c"Vicki's G-String Bikini Top",
        pack: 2,
        strip_slots: BRA_PIECE_STRIP,
        topless: false,
        pieces: &[(0x4a3a_9b7b, SLOT_BRAS)],
    },
    Entry {
        label: c"Vicki's G-String",
        pack: 2,
        strip_slots: UNDIES_PIECE_STRIP,
        topless: false,
        pieces: &[(0xd4eb_5470, SLOT_UNDIES)],
    },
    Entry {
        label: c"Vicki's Fishnet Top",
        pack: 2,
        strip_slots: TOP_OUTER_SLOTS,
        topless: false,
        pieces: &[(0x11a1_bdcf, SLOT_BASETOPS)],
    },
    Entry {
        label: c"Vicki's Fishnet Stockings (Bottom)",
        pack: 2,
        strip_slots: BASEBOTTOM_PIECE_STRIP,
        topless: false,
        pieces: &[(0x18b3_299a, SLOT_BASEBOTTOMS)],
    },
    Entry {
        label: c"Vicki's Hotpants",
        pack: 2,
        strip_slots: SHORTS_PIECE_STRIP,
        topless: false,
        pieces: &[(0x8927_e475, SLOT_SHORTS)],
    },
    // --- Mandy's Outfits ---
    Entry {
        label: c"Mandy - Tank & Jean Shorts",
        pack: 1,
        strip_slots: FULL_OUTFIT_STRIP,
        topless: false,
        pieces: &[
            (0x00f9_06ae, SLOT_TANKTOPS),
            (0xf7b4_7268, SLOT_SHORTS),
            (0xe043_fc8f, SLOT_UNDIES),
            (0x2bef_8f94, SLOT_SHOES),
            (0xbcb9_eef9, SLOT_NECKLACES),
            (0x4c86_26cc, SLOT_WATCHES),
            (0x9a93_3fc0, SLOT_BRACELETS),
        ],
    },
    Entry {
        label: c"Mandy - Track Shorts & Tank",
        pack: 1,
        strip_slots: FULL_OUTFIT_STRIP,
        topless: false,
        pieces: &[
            (0x61ad_21ef, SLOT_TANKTOPS),
            (0xcb95_73b8, SLOT_SHORTS),
            (0x0578_91bc, SLOT_SHOES),
        ],
    },
    Entry {
        label: c"Mandy - Crop Tee & Leggings",
        pack: 1,
        strip_slots: FULL_OUTFIT_STRIP,
        topless: false,
        pieces: &[
            (0x8871_00b9, SLOT_TSHIRTS),
            (0x7c6c_19e0, SLOT_BASEBOTTOMS),
            (0xa3d8_46fc, SLOT_SHOES),
            (0x4c86_26cc, SLOT_WATCHES),
            (0xe0f6_28fc, SLOT_BRACELETS),
        ],
    },
    Entry {
        label: c"Mandy - Cropped Tank & Shades",
        pack: 1,
        strip_slots: FULL_OUTFIT_STRIP,
        topless: false,
        pieces: &[
            (0xd7fd_97fb, SLOT_TANKTOPS),
            (0x255d_a35f, SLOT_SHORTS),
            (0x2bef_8f94, SLOT_SHOES),
            (0x4c86_26cc, SLOT_WATCHES),
            (0x9e71_d9b2, SLOT_BRACELETS),
            (0xaa7a_4bd8, SLOT_SHADES),
        ],
    },
    Entry {
        label: c"Mandy - Zip Hoodie & Shorts",
        pack: 1,
        strip_slots: FULL_OUTFIT_STRIP,
        topless: false,
        pieces: &[
            (0x614c_ddf5, SLOT_HOODIES),
            (0xea10_17fb, SLOT_BASEBOTTOMS),
            (0x0f04_1bfd, SLOT_SHOES),
            (0xbcb9_eef9, SLOT_NECKLACES),
        ],
    },
    Entry {
        label: c"Mandy - Cropped Tank & Denim",
        pack: 1,
        strip_slots: FULL_OUTFIT_STRIP,
        topless: false,
        pieces: &[
            (0x8824_ce5a, SLOT_TANKTOPS),
            (0x9ace_2691, SLOT_SHORTS),
            (0x0f04_1bfd, SLOT_SHOES),
            (0xcb5b_a5db, SLOT_NECKLACES),
            (0x4c86_26cc, SLOT_WATCHES),
        ],
    },
    Entry {
        label: c"Mandy - Bikini Top & Shorts",
        pack: 1,
        strip_slots: FULL_OUTFIT_STRIP,
        topless: false,
        pieces: &[
            (0xa285_e721, SLOT_BRAS),
            (0xdfbf_3156, SLOT_SHORTS),
            (0x0f04_1bfd, SLOT_SHOES),
            (0xcb5b_a5db, SLOT_NECKLACES),
            (0x4c86_26cc, SLOT_WATCHES),
            (0x09b9_91c8, SLOT_SHADES),
        ],
    },
    Entry {
        label: c"Mandy - Crop Tee & Denim Shorts",
        pack: 1,
        strip_slots: FULL_OUTFIT_STRIP,
        topless: false,
        pieces: &[
            (0x808a_45fc, SLOT_TSHIRTS),
            (0x515a_25c4, SLOT_SHORTS),
            (0x0f04_1bfd, SLOT_SHOES),
            (0xcb5b_a5db, SLOT_NECKLACES),
            (0x4c86_26cc, SLOT_WATCHES),
        ],
    },
    // --- Vicki's Outfits ---
    Entry {
        label: c"Vicki - Cropped Tank & Shades",
        pack: 2,
        strip_slots: FULL_OUTFIT_STRIP,
        topless: false,
        pieces: &[
            (0x0505_c0fb, SLOT_TANKTOPS),
            (0xc679_fde8, SLOT_SHORTS),
            (0x2bef_8f94, SLOT_SHOES),
            (0x740e_5646, SLOT_SHADES),
            (0x96be_1377, SLOT_NECKLACES),
            (0x25f7_f467, SLOT_BRACELETS),
        ],
    },
    Entry {
        label: c"Vicki - Tied Shirt & Boots",
        pack: 2,
        strip_slots: FULL_OUTFIT_STRIP,
        topless: false,
        pieces: &[
            (0xaece_8040, SLOT_SHIRTS),
            (0x4cb0_48c7, SLOT_TANKTOPS),
            (0xc05e_42c8, SLOT_SHORTS),
            (0x112b_02cc, SLOT_BOOTS),
            (0x2bfb_2b15, SLOT_BANDANAS),
            (0xa617_fc3f, SLOT_NECKLACES),
            (0x25f7_f467, SLOT_BRACELETS),
        ],
    },
    Entry {
        label: c"Vicki - Cropped Tank & Boots",
        pack: 2,
        strip_slots: FULL_OUTFIT_STRIP,
        topless: false,
        pieces: &[
            (0x0505_c0fb, SLOT_TANKTOPS),
            (0x25a8_2663, SLOT_SHORTS),
            (0x112b_02cc, SLOT_BOOTS),
            (0xf55c_61e5, SLOT_NECKLACES),
            (0x11d8_b4d8, SLOT_BRACELETS),
            (0x0f7c_9d2b, SLOT_RINGS),
        ],
    },
    Entry {
        label: c"Vicki - Casual Tank & Sneakers",
        pack: 2,
        strip_slots: FULL_OUTFIT_STRIP,
        topless: false,
        pieces: &[
            (0x3757_7d7d, SLOT_TANKTOPS),
            (0xcd98_5a30, SLOT_SHORTS),
            (0xd014_5b07, SLOT_SHOES),
            (0xa617_fc3f, SLOT_NECKLACES),
            (0x25f7_f467, SLOT_BRACELETS),
        ],
    },
    Entry {
        label: c"Vicki - Jeans & Bandana",
        pack: 2,
        strip_slots: FULL_OUTFIT_STRIP,
        topless: false,
        pieces: &[
            (0x532c_d958, SLOT_TANKTOPS),
            (0x42df_9030, SLOT_PANTS),
            (0x2bef_8f94, SLOT_SHOES),
            (0x9529_1f3d, SLOT_BANDANAS),
            (0xa617_fc3f, SLOT_NECKLACES),
            (0x25f7_f467, SLOT_BRACELETS),
        ],
    },
    Entry {
        label: c"Vicki - Aviators & Logger Boots",
        pack: 2,
        strip_slots: FULL_OUTFIT_STRIP,
        topless: false,
        pieces: &[
            (0x0505_c0fb, SLOT_TANKTOPS),
            (0x25a8_2663, SLOT_SHORTS),
            (0x112b_02cc, SLOT_BOOTS),
            (0x740e_5646, SLOT_SHADES),
        ],
    },
    Entry {
        label: c"Vicki - Sports Tank & Chinos",
        pack: 2,
        strip_slots: FULL_OUTFIT_STRIP,
        topless: false,
        pieces: &[
            (0xeeae_616a, SLOT_TANKTOPS),
            (0x48bb_6d10, SLOT_SHORTS),
            (0x2bef_8f94, SLOT_SHOES),
            (0x7d9f_739f, SLOT_SHADES),
            (0xa617_fc3f, SLOT_NECKLACES),
            (0x25f7_f467, SLOT_BRACELETS),
        ],
    },
    Entry {
        label: c"Vicki - Loose Tank & Boots",
        pack: 2,
        strip_slots: FULL_OUTFIT_STRIP,
        topless: false,
        pieces: &[
            (0x84e4_6b10, SLOT_TANKTOPS),
            (0xf92e_c956, SLOT_SHORTS),
            (0x112b_02cc, SLOT_BOOTS),
            (0xa617_fc3f, SLOT_NECKLACES),
            (0x25f7_f467, SLOT_BRACELETS),
        ],
    },
    Entry {
        label: c"Vicki - Casual Tank & Chinos",
        pack: 2,
        strip_slots: FULL_OUTFIT_STRIP,
        topless: false,
        pieces: &[
            (0x7415_e5fd, SLOT_TANKTOPS),
            (0x48bb_6d10, SLOT_SHORTS),
            (0x2bef_8f94, SLOT_SHOES),
            (0xa617_fc3f, SLOT_NECKLACES),
            (0x25f7_f467, SLOT_BRACELETS),
        ],
    },
    Entry {
        label: c"Vicki - Bandana & Jean Shorts",
        pack: 2,
        strip_slots: FULL_OUTFIT_STRIP,
        topless: false,
        pieces: &[
            (0xf851_c44b, SLOT_TANKTOPS),
            (0xf92e_c956, SLOT_SHORTS),
            (0x2bef_8f94, SLOT_SHOES),
            (0x9529_1f3d, SLOT_BANDANAS),
            (0xa617_fc3f, SLOT_NECKLACES),
            (0x25f7_f467, SLOT_BRACELETS),
        ],
    },
];

/// Native `CatalogNode` (`0x38` bytes), verified against `0x143e9b500`, `0x143e9b730`, `0x143e9b820`.
#[repr(C)]
struct CatalogNode {
    hash: u32,
    meta: [u8; 13],
    _pad0: [u8; 7],
    kids: *mut *mut CatalogNode,
    num_kids: u16,
    cap_kids: u16,
    _pad1: u32,
    items: *mut u8,
    num_items: u16,
    cap_items: u16,
    _pad2: u32,
}

const _: () = assert!(size_of::<CatalogNode>() == 0x38);

#[derive(Clone, Copy, PartialEq, Eq)]
struct WornPiece {
    item: u32,
    variant: u32,
    slot: u32,
}

#[derive(Clone, Copy)]
struct Step {
    item: u32,
    variant: u32,
    add: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum NativeTab {
    Unknown,
    Full,        // Outfits / One Pieces
    Tops,        // Tops
    Bottoms,     // Bottoms
    Footwear,    // Footwear
    Accessories, // Accessories
}

struct TreeState {
    injected: bool,
    wardrobe_node: usize,
    orig_kids: u16,
    tops_idx: Option<usize>,
    tab_hashes: Vec<u32>,
}

enum PendingAction {
    ApplyEntry {
        idx: usize,
        target: Vec<WornPiece>,
        commit: bool,
        since_ms: u64,
        apply_at: u64,
        pack_asked: bool,
    },
    RestoreCommitted {
        not_before_ms: u64,
    },
    ApplySalvage {
        target: Vec<WornPiece>,
        topless: bool,
        not_before_ms: u64,
    },
}

#[derive(Clone)]
struct Pin {
    /// `(item, variant, slot)` so both Mandy/Vicki items (`BASE_VARIANT`) and salvaged native
    /// items (preserving chosen color swatch variants) re-apply identically.
    pieces: Vec<(u32, u32, u32)>,
    strip_slots: &'static [u32],
    baseline_native: Vec<u32>,
    topless: bool,
}

struct WardrobeState {
    in_wardrobe: bool,
    on_mv_tab: bool,
    preview_dirty: bool,
    preview_applied: bool,
    focused_idx: usize,
    cur_shop_tab: u32,
    cur_native_tab: NativeTab,
    tab_bar_visible: bool,
    last_native_select_ms: u64,
    native_hover_ms: u64,
    last_tab_switch_ms: u64,
    mv_tab_idx: u32,
    wardrobe_root_ms: u64,
    wardrobe_exit_ms: u64,
    committed_worn: Vec<WornPiece>,
    native_baseline: Vec<WornPiece>,
    pins: Vec<Pin>,
    reapply_pins_at: Option<u64>,
    restore_needed: bool,
    restore_since_ms: u64,
    restore_attempts: u8,
    restore_pack_asked: bool,
    last_restored_ped: usize,
    active_mv: Option<(usize, Vec<WornPiece>, bool)>,
    reapply_mv_at: Option<u64>,
    reapply_mv_budget: u8,
    last_reapply_ms: u64,
    last_apply_done_ms: u64,
    pending: Option<PendingAction>,
    queue: VecDeque<(usize, Vec<Step>)>,
}

/// Recent `LUCIA_MODEL` peds seen in `APPLY_OUTFIT` (captures the safehouse wardrobe preview/clone ped
/// in addition to `RVA_PLAYER_PED`), stored as `(ped_ptr, last_seen_ms)`.
static LUCIA_PEDS: Mutex<Vec<(usize, u64)>> = Mutex::new(Vec::new());

static BASE: AtomicUsize = AtomicUsize::new(0);
static MV_TAB_ON: AtomicBool = AtomicBool::new(true);
static ORIG_SUBCATS: AtomicUsize = AtomicUsize::new(0);
static ORIG_PUSH_EVENT: AtomicUsize = AtomicUsize::new(0);
static HAS_WORK: AtomicBool = AtomicBool::new(false);
static RESTORE_PENDING: AtomicBool = AtomicBool::new(false);
static IN_APPLY: AtomicBool = AtomicBool::new(false);
static LAST_TICK: AtomicU64 = AtomicU64::new(0);
static LAST_BURST: AtomicU64 = AtomicU64::new(0);
static SHOP_ACTIVE_UNTIL: AtomicU64 = AtomicU64::new(0);
static LOG_COUNT: AtomicU32 = AtomicU32::new(0);
static PINS_FILE_LOCK: Mutex<()> = Mutex::new(());

static TREE: Mutex<TreeState> = Mutex::new(TreeState {
    injected: false,
    wardrobe_node: 0,
    orig_kids: 0,
    tops_idx: None,
    tab_hashes: Vec::new(),
});
static STATE: Mutex<WardrobeState> = Mutex::new(WardrobeState {
    in_wardrobe: false,
    on_mv_tab: false,
    preview_dirty: false,
    preview_applied: false,
    focused_idx: 0,
    cur_shop_tab: u32::MAX,
    cur_native_tab: NativeTab::Unknown,
    tab_bar_visible: true,
    last_native_select_ms: 0,
    native_hover_ms: 0,
    last_tab_switch_ms: 0,
    mv_tab_idx: u32::MAX,
    wardrobe_root_ms: 0,
    wardrobe_exit_ms: 0,
    committed_worn: Vec::new(),
    native_baseline: Vec::new(),
    pins: Vec::new(),
    reapply_pins_at: None,
    restore_needed: false,
    restore_since_ms: 0,
    restore_attempts: 0,
    restore_pack_asked: false,
    last_restored_ped: 0,
    active_mv: None,
    reapply_mv_at: None,
    reapply_mv_budget: 0,
    last_reapply_ms: 0,
    last_apply_done_ms: 0,
    pending: None,
    queue: VecDeque::new(),
});

thread_local! {
    static IN_TICK: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

fn wlog(msg: String) {
    if LOG_COUNT.fetch_add(1, Ordering::Relaxed) < 2000 {
        log(format!("{} WARDROBE {msg}", ms()));
    }
}

fn player_ped() -> Option<usize> {
    let b = BASE.load(Ordering::Relaxed);
    read::<usize>(b + RVA_PLAYER_PED).filter(|&p| p != 0)
}

fn active_female_key() -> &'static str {
    if crate::swap::settings::restore() {
        return "lucia";
    }
    crate::swap::settings::character(0).id
}

fn wardrobe_pins_path() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let dir = exe.parent()?;
    let root = if dir.file_name().is_some_and(|n| n.eq_ignore_ascii_case("bin")) {
        dir.parent().unwrap_or(dir)
    } else {
        dir
    };
    Some(root.join("wardrobe-pins.ini"))
}

fn strip_tag_for(strip_slots: &[u32]) -> String {
    if strip_slots == TOP_OUTER_SLOTS {
        return "top_outer".into();
    }
    if strip_slots == BRA_PIECE_STRIP {
        return "bra".into();
    }
    if strip_slots == TAPE_PIECE_STRIP {
        return "tape".into();
    }
    if strip_slots == CORSET_PIECE_STRIP {
        return "corset".into();
    }
    if strip_slots == UNDIES_PIECE_STRIP {
        return "undies".into();
    }
    if strip_slots == BASEBOTTOM_PIECE_STRIP {
        return "basebottom".into();
    }
    if strip_slots == SHORTS_PIECE_STRIP {
        return "shorts".into();
    }
    if strip_slots == FOOTWEAR_SLOTS {
        return "footwear".into();
    }
    if strip_slots == FULL_OUTFIT_STRIP {
        return "full".into();
    }
    if strip_slots.len() == 1 {
        return format!("acc:{:08x}", strip_slots[0]);
    }
    "full".into()
}

fn strip_slots_from_tag(tag: &str) -> Option<&'static [u32]> {
    match tag {
        "top_outer" => Some(TOP_OUTER_SLOTS),
        "bra" => Some(BRA_PIECE_STRIP),
        "tape" => Some(TAPE_PIECE_STRIP),
        "corset" => Some(CORSET_PIECE_STRIP),
        "undies" => Some(UNDIES_PIECE_STRIP),
        "basebottom" => Some(BASEBOTTOM_PIECE_STRIP),
        "shorts" => Some(SHORTS_PIECE_STRIP),
        "footwear" => Some(FOOTWEAR_SLOTS),
        "full" => Some(FULL_OUTFIT_STRIP),
        _ => {
            let hex = tag.strip_prefix("acc:")?;
            let slot = u32::from_str_radix(hex, 16).ok()?;
            ACCESSORY_SLOT_GROUPS.iter().copied().find(|g| g.len() == 1 && g[0] == slot)
        }
    }
}

fn serialize_pin_line(pin: &Pin) -> Option<String> {
    if pin.pieces.is_empty() && !pin.topless {
        return None;
    }
    let tag = strip_tag_for(pin.strip_slots);
    let topless = u8::from(pin.topless);
    let mut pieces = String::new();
    for (i, &(item, var, slot)) in pin.pieces.iter().enumerate() {
        if i > 0 {
            pieces.push(',');
        }
        pieces.push_str(&format!("{item:08x}:{var:08x}:{slot:08x}"));
    }
    Some(format!("pin = {tag}|{topless}|{pieces}"))
}

fn parse_pin_line(val: &str) -> Option<Pin> {
    let mut parts = val.splitn(3, '|');
    let tag = parts.next()?.trim();
    let topless = parts.next()?.trim() == "1";
    let pieces_str = parts.next()?.trim();
    let strip_slots = strip_slots_from_tag(tag)?;
    let mut pieces = Vec::new();
    if !pieces_str.is_empty() {
        for tok in pieces_str.split(',') {
            let mut triple = tok.trim().split(':');
            let item = u32::from_str_radix(triple.next()?.trim(), 16).ok()?;
            let var = u32::from_str_radix(triple.next()?.trim(), 16).ok()?;
            let slot = u32::from_str_radix(triple.next()?.trim(), 16).ok()?;
            if !pieces.iter().any(|&(it, _, _)| it == item) {
                pieces.push((item, var, slot));
            }
        }
    }
    if pieces.is_empty() && !topless {
        return None;
    }
    Some(Pin { pieces, strip_slots, baseline_native: Vec::new(), topless })
}

fn parse_pins_ini(text: &str, character: &str) -> Vec<Pin> {
    let mut in_section = false;
    let mut out = Vec::new();
    for raw in text.lines() {
        let line = raw.split(';').next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        if let Some(sec) = line.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
            in_section = sec.trim().eq_ignore_ascii_case(character);
            continue;
        }
        if !in_section {
            continue;
        }
        if let Some((k, v)) = line.split_once('=') {
            if k.trim().eq_ignore_ascii_case("pin") {
                if let Some(pin) = parse_pin_line(v.trim()) {
                    out.push(pin);
                }
            }
        }
    }
    out
}

fn rewrite_pins_ini(existing: &str, character: &str, pins: &[Pin]) -> String {
    let mut sections: Vec<(String, Vec<String>)> = Vec::new();
    let mut cur_idx: Option<usize> = None;
    for raw in existing.lines() {
        let line = raw.split(';').next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        if let Some(sec) = line.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
            let name = sec.trim().to_ascii_lowercase();
            if let Some(pos) = sections.iter().position(|(n, _)| *n == name) {
                cur_idx = Some(pos);
            } else {
                sections.push((name, Vec::new()));
                cur_idx = Some(sections.len() - 1);
            }
            continue;
        }
        if let Some(idx) = cur_idx {
            sections[idx].1.push(line.to_string());
        }
    }
    let key = character.to_ascii_lowercase();
    let new_lines: Vec<String> = pins.iter().filter_map(serialize_pin_line).collect();
    if let Some(pos) = sections.iter().position(|(n, _)| *n == key) {
        sections[pos].1 = new_lines;
    } else if !new_lines.is_empty() {
        sections.push((key, new_lines));
    }
    sections.retain(|(_, lines)| !lines.is_empty());

    let mut out = String::from(
        "; Saved Mandy & Vicki Wardrobe mix-and-match pins (auto-managed by bbc_mods.dll).\r\n",
    );
    for (name, lines) in sections {
        out.push_str(&format!("\r\n[{name}]\r\n"));
        for l in lines {
            out.push_str(&l);
            out.push_str("\r\n");
        }
    }
    out
}

fn save_pins_to_disk(character: &str, pins: &[Pin]) {
    let Some(path) = wardrobe_pins_path() else { return };
    let _held = PINS_FILE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let existing = std::fs::read_to_string(&path).unwrap_or_default();
    let updated = rewrite_pins_ini(&existing, character, pins);
    if let Err(e) = std::fs::write(&path, updated) {
        wlog(format!("failed to write {}: {e}", path.display()));
    } else {
        let kept = pins.iter().filter(|p| !p.pieces.is_empty() || p.topless).count();
        wlog(format!("saved {kept} pin(s) for [{character}] to wardrobe-pins.ini"));
    }
}

fn load_pins_from_disk(character: &str) -> Vec<Pin> {
    let Some(path) = wardrobe_pins_path() else { return Vec::new() };
    let _held = PINS_FILE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let Ok(text) = std::fs::read_to_string(&path) else {
        return Vec::new();
    };
    parse_pins_ini(&text, character)
}

fn request_packs_for_pins(pins: &[Pin]) {
    let mut packs = [false; 4];
    for pin in pins {
        for &(item, _, _) in &pin.pieces {
            let mut matched = false;
            for entry in MV_CATALOG {
                if entry.pieces.iter().any(|&(p, _)| p == item) {
                    matched = true;
                    if (entry.pack as usize) < packs.len() {
                        packs[entry.pack as usize] = true;
                    }
                    if entry.pack == 3 {
                        packs[2] = true;
                    }
                }
            }
            if !matched {
                // Salvaged native Lucia piece on Mandy/Vicki: ensure Lucia's own pack is also loaded.
                packs[0] = true;
            }
        }
    }
    for (pack, needed) in packs.iter().enumerate() {
        if *needed {
            crate::swap::load_wardrobe_pack(pack as u8);
        }
    }
}

fn arm_saved_pins_for_active_character(reason: &str) {
    let who = active_female_key();
    let loaded = load_pins_from_disk(who);
    let now = ms() as u64;
    let has_pins = !loaded.is_empty();
    {
        let mut st = STATE.lock().unwrap_or_else(|e| e.into_inner());
        st.pins = loaded;
        st.native_baseline.clear();
        st.reapply_pins_at = if has_pins { Some(now.saturating_add(450)) } else { None };
        st.restore_needed = has_pins;
        st.restore_since_ms = now;
        st.restore_attempts = 0;
        st.restore_pack_asked = false;
        st.last_restored_ped = 0;
        if reason == "session start" {
            st.in_wardrobe = false;
            st.on_mv_tab = false;
            st.preview_dirty = false;
            st.preview_applied = false;
            st.wardrobe_exit_ms = 0;
            st.pending = None;
            st.queue.clear();
        }
        if has_pins {
            request_packs_for_pins(&st.pins);
            wlog(format!(
                "loaded {} saved pin(s) for [{who}] ({reason}); requested packs & armed restore",
                st.pins.len()
            ));
        }
    }
    RESTORE_PENDING.store(has_pins, Ordering::Release);
    if has_pins {
        HAS_WORK.store(true, Ordering::Release);
    }
}

/// Called by `swap::wears::create_entered` on session start / save load.
/// Loads any persisted Mandy/Vicki pins for the active female character and preloads required packs.
pub(crate) fn on_session_start() {
    arm_saved_pins_for_active_character("session start");
}

/// Called by `swap::wears::tick` when Lucia switches character in Mod Settings > Character Swap.
/// Switches active pins cleanly to the newly chosen character's saved pins.
pub(crate) fn on_character_swapped() {
    arm_saved_pins_for_active_character("character swapped");
}

/// Called by `swap::wears::outfit_entered` whenever ANY ped of Lucia's model is dressed.
/// Records non-player peds (e.g. the safehouse wardrobe preview/clone ped) so wardrobe previews
/// and equips update the onscreen ped in front of the wardrobe camera as well as `player_ped()`,
/// and schedules a quick mix-and-match pin re-check when a native wardrobe tab rebuilds the ped.
pub(crate) fn note_lucia_ped(ped: usize, caller_rva: u64) {
    if ped < 0x1_0000 {
        return;
    }
    let now = ms() as u64;
    let is_player = player_ped() == Some(ped);
    {
        let mut peds = LUCIA_PEDS.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(slot) = peds.iter_mut().find(|(p, _)| *p == ped) {
            slot.1 = now;
        } else {
            if peds.len() >= 8 {
                peds.remove(0);
            }
            peds.push((ped, now));
            wlog(format!("saw LUCIA_MODEL ped {ped:#x} (is_player={is_player}, from game+{caller_rva:#x})"));
        }
    }
    if !IN_APPLY.load(Ordering::Relaxed) {
        let mut save_after: Option<(&'static str, Vec<Pin>)> = None;
        if let Ok(mut st) = STATE.try_lock() {
            if st.in_wardrobe && st.on_mv_tab && st.active_mv.is_some() && st.reapply_mv_budget > 0 {
                // When hovering or selecting on "Mandy and Vicki", the game's wardrobe script
                // finishes processing `EV_ITEM_FOCUSED` for the node's borrowed `ItemRef` (e.g.
                // the previously worn top) right after our `apply`, overwriting the preview ped.
                // Re-apply at most once per `queue_entry` so our own async apply never loops.
                st.reapply_mv_at = Some(now + 40);
                HAS_WORK.store(true, Ordering::Release);
            } else if st.in_wardrobe && !st.on_mv_tab && !st.pins.is_empty() {
                // If the game just dressed `player_ped` right after a native Select press (e.g. a
                // flat tab like Outfits where `tab_bar_visible` stays true), unpin conflicting slots
                // immediately so `build_pin_steps` never strips the newly equipped native piece.
                if is_player
                    && st.last_native_select_ms != 0
                    && now.saturating_sub(st.last_native_select_ms) <= 600
                {
                    st.last_native_select_ms = 0;
                    let tab = st.cur_native_tab;
                    if unpin_for_tab(&mut st, tab, "native commit on player_ped") {
                        save_after = Some((active_female_key(), st.pins.clone()));
                    }
                }
                if !st.pins.is_empty() {
                    // Wait for both this async `APPLY_OUTFIT` (~220 ms) and any recent apply of ours
                    // to settle into `worn(ped)` so we never drop an immediately-following game
                    // overwrite (e.g. 254 ms after our apply) and never loop when our own apply
                    // finishes (diff is empty).
                    let due = now.saturating_add(280).max(st.last_apply_done_ms.saturating_add(450));
                    st.reapply_pins_at = Some(due);
                    HAS_WORK.store(true, Ordering::Release);
                }
            } else if !st.in_wardrobe && is_player && !st.pins.is_empty() && now >= SHOP_ACTIVE_UNTIL.load(Ordering::Relaxed) {
                // Session-start save load, character swap, or newly streamed player ped (e.g. switching
                // back from Jason or respawning): re-arm persisted Mandy/Vicki pins cleanly.
                let new_ped = st.last_restored_ped != 0 && st.last_restored_ped != ped;
                if new_ped && !st.restore_needed {
                    st.restore_needed = true;
                    st.restore_since_ms = now;
                    st.restore_attempts = 0;
                    st.restore_pack_asked = false;
                    RESTORE_PENDING.store(true, Ordering::Release);
                }
                if st.restore_needed {
                    let due = now.saturating_add(320).max(st.last_apply_done_ms.saturating_add(450));
                    st.reapply_pins_at = Some(due);
                    HAS_WORK.store(true, Ordering::Release);
                }
            }
        }
        if let Some((who, pins)) = save_after {
            save_pins_to_disk(who, &pins);
        }
    }
}

fn strip_slots_for(slot: u32) -> &'static [u32] {
    if matches!(slot, SLOT_PANTS | SLOT_SHORTS | SLOT_SKIRTS) {
        SHORTS_PIECE_STRIP
    } else if matches!(slot, SLOT_UNDIES | SLOT_BASEBOTTOMS) {
        UNDIES_PIECE_STRIP
    } else if matches!(slot, SLOT_BRAS | SLOT_BASETOPS) {
        BRA_PIECE_STRIP
    } else if slot == SLOT_TAPES {
        TAPE_PIECE_STRIP
    } else if TOP_OUTER_SLOTS.contains(&slot) && !matches!(slot, SLOT_SWIMSUIT | SLOT_LINGERIE) {
        TOP_OUTER_SLOTS
    } else if FOOTWEAR_SLOTS.contains(&slot) {
        FOOTWEAR_SLOTS
    } else if let Some(&grp) = ACCESSORY_SLOT_GROUPS.iter().find(|g| g.contains(&slot)) {
        grp
    } else {
        FULL_OUTFIT_STRIP
    }
}

/// Called by `swap::wears::outfit_entered` when the game tried to commit a composed (`kind == 3`)
/// wardrobe outfit onto `player_ped` using the previous character's body (e.g., Mandy's or Lucia's
/// saved body after swapping to Vicki) and `wears` replaced it with the new character's default
/// preset look. Salvages the newly equipped native clothes (plus active mix-and-match pins) from
/// the live preview ped and schedules an atomic apply right after the clean character body settles.
pub(crate) fn on_wrong_body_outfit_replaced(ped: usize, rejected: &[(u32, u32)]) {
    if player_ped() != Some(ped) {
        return;
    }
    let now = ms() as u64;
    let preview_ped = {
        let peds = LUCIA_PEDS.lock().unwrap_or_else(|e| e.into_inner());
        peds.iter()
            .rev()
            .find(|&&(p, t)| p != ped && now.saturating_sub(t) <= 180_000)
            .map(|&(p, _)| p)
    };
    let Some(prev_ped) = preview_ped else { return };
    let preview_worn = worn(prev_ped);
    let target_clothes: Vec<WornPiece> = preview_worn
        .into_iter()
        .filter(|w| FULL_OUTFIT_STRIP.contains(&w.slot))
        .collect();
    if target_clothes.is_empty() {
        return;
    }
    let Ok(mut st) = STATE.try_lock() else { return };
    if !st.in_wardrobe || st.on_mv_tab {
        return;
    }
    // Pin any salvaged native pieces that came from the rejected commit so backing out of the
    // swatch bar or re-opening the wardrobe keeps the newly equipped native clothes on Vicki/Mandy.
    let mut salvaged_count = 0usize;
    for w in &target_clothes {
        if !rejected.iter().any(|&(item, _)| item == w.item) {
            continue;
        }
        if st.pins.iter().any(|p| p.pieces.iter().any(|&(it, _, _)| it == w.item)) {
            continue;
        }
        let strip = strip_slots_for(w.slot);
        for pin in &mut st.pins {
            pin.pieces.retain(|&(_, _, s)| !strip.contains(&s));
            if strip.iter().any(|s| BRA_PIECE_STRIP.contains(s)) {
                pin.topless = false;
            }
        }
        st.pins.retain(|pin| {
            !pin.pieces.is_empty() || pin.topless || !pin.strip_slots.iter().any(|s| strip.contains(s))
        });
        let base = baseline_items_for(&st, strip);
        st.pins.push(Pin {
            pieces: vec![(w.item, w.variant, w.slot)],
            strip_slots: strip,
            baseline_native: base,
            topless: false,
        });
        salvaged_count += 1;
    }
    let topless = st.pins.iter().any(|p| p.topless);
    st.committed_worn = target_clothes.clone();
    st.reapply_pins_at = None;
    st.queue.clear();
    st.pending = Some(PendingAction::ApplySalvage {
        target: target_clothes.clone(),
        topless,
        not_before_ms: now.saturating_add(320),
    });
    HAS_WORK.store(true, Ordering::Release);
    let clear_slots: Vec<u32> = target_clothes.iter().map(|w| w.slot).collect();
    let pins_snapshot = st.pins.clone();
    drop(st);
    save_pins_to_disk(active_female_key(), &pins_snapshot);
    crate::undress::clear_taken_for_slots(&clear_slots);
    wlog(format!(
        "salvaged {} native piece(s) ({} total clothes) from wrong-body commit on ped {ped:#x}",
        salvaged_count,
        target_clothes.len()
    ));
}

/// Called by `undress` when the player takes off clothes so wardrobe pins never fight Undress.
/// Leaves `wardrobe-pins.ini` intact so temporary Undress strips don't permanently erase saved outfits.
pub(crate) fn clear_pins_for_slots(slots: &[u32]) {
    let mut st = STATE.lock().unwrap_or_else(|e| e.into_inner());
    let before = st.pins.len();
    for pin in &mut st.pins {
        pin.pieces.retain(|&(_, _, slot)| !slots.contains(&slot));
        if slots.iter().any(|s| BRA_PIECE_STRIP.contains(s)) {
            pin.topless = false;
        }
    }
    st.pins.retain(|pin| {
        !pin.pieces.is_empty() || (!pin.topless && !pin.strip_slots.iter().any(|s| slots.contains(s)))
    });
    if st.pins.len() != before {
        wlog(format!("undress cleared {} mix-and-match pin(s)", before - st.pins.len()));
    }
}

fn is_mv_item(item: u32) -> bool {
    MV_CATALOG.iter().any(|e| e.pieces.iter().any(|&(p, _)| p == item))
}

/// Returns the most recently seen live wardrobe preview/clone ped if one exists, otherwise `player_ped()`.
fn preferred_snapshot_ped(now: u64) -> Option<usize> {
    let pp = player_ped();
    let peds = target_lucia_peds(now);
    peds.iter().rev().copied().find(|&p| Some(p) != pp).or(pp)
}

/// Returns all live `LUCIA_MODEL` peds to dress (`player_ped()` first, plus any recent live
/// clone/preview ped seen in `APPLY_OUTFIT`).
fn target_lucia_peds(now: u64) -> Vec<usize> {
    let mut out = Vec::new();
    if let Some(p) = player_ped() {
        if on_lucias_model(p) {
            out.push(p);
        }
    }
    let b = BASE.load(Ordering::Relaxed);
    let get_comp: extern "win64" fn(u32) -> usize = unsafe { std::mem::transmute(b + RVA_GET_PED_COMP) };
    let mut peds = LUCIA_PEDS.lock().unwrap_or_else(|e| e.into_inner());
    peds.retain(|&(p, t)| {
        if now.saturating_sub(t) > 180_000 {
            return false;
        }
        if !on_lucias_model(p) {
            return false;
        }
        let Some(h) = read::<u32>(p + 0x9C) else { return false };
        if (h & 0x3E_0000) != 0x6_0000 {
            return false;
        }
        let comp = get_comp(h);
        if comp < 0x1_0000 {
            return false;
        }
        if !out.contains(&p) {
            out.push(p);
        }
        true
    });
    out
}

fn on_lucias_model(ped: usize) -> bool {
    read::<usize>(ped + 0x20).and_then(|a| read::<u64>(a + 0x60)) == Some(LUCIA_MODEL)
}

fn worn(ped: usize) -> Vec<WornPiece> {
    let b = BASE.load(Ordering::Relaxed);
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
            out.push(WornPiece { item: w[0], variant: w[1], slot: w[3] });
        }
    }
    out
}

/// Returns true while the player is inside the safehouse wardrobe or a clothing store menu,
/// so `undress` pauses its keep-off loop and syncs newly equipped clothes on exit.
pub(crate) fn in_shop_or_wardrobe(now: u64) -> bool {
    if now < SHOP_ACTIVE_UNTIL.load(Ordering::Relaxed) {
        return true;
    }
    STATE.try_lock().is_ok_and(|st| st.in_wardrobe)
}

pub(crate) fn item_def_exists(item: u32) -> bool {
    let b = BASE.load(Ordering::Relaxed);
    if b == 0 {
        return false;
    }
    // SAFETY: pure C++ item-store lookup `0x140065FB0(store 0, hash)`.
    let def = unsafe {
        let f: extern "win64" fn(u8, u32) -> usize = std::mem::transmute(b + RVA_ITEM_DEF);
        f(0, item)
    };
    def != 0
}

/// Applies removals and additions in ONE atomic composed (`kind == 3`) game clothing request
/// (`req_alloc -> req_init -> req_attach -> req_remove* -> req_add* -> req_submit`), usable on
/// both `kind == 3` (Lucia) and `kind == 4` (Mandy/Vicki preset) peds so active layer count
/// stays at 1 and never overflows `APPLY_OUTFIT`'s 24-layer limit (`0x1427785df`).
pub(crate) fn apply_pieces_atomic(ped: usize, steps: &[(u32, u32, bool)]) -> Result<(), u8> {
    let converted: Vec<Step> = steps.iter().map(|&(item, variant, add)| Step { item, variant, add }).collect();
    put_pieces_atomic(ped, &converted)
}

#[allow(dead_code)]
fn put_piece(ped: usize, item: u32, variant: u32, add: bool) {
    let b = BASE.load(Ordering::Relaxed);
    // SAFETY: entry bytes verified at install; called on script thread under natives lock.
    unsafe {
        let f: extern "win64" fn(usize, *const u32, *const u32, u8) -> u64 = std::mem::transmute(b + RVA_PUT_PIECE);
        f(ped, &item, &variant, add as u8);
    }
}

/// Applies an entire set of removals and additions in ONE atomic game clothing request
/// (exact instruction sequence of `0x143850c10`: `req_alloc -> req_init -> req_attach ->
/// req_remove* -> req_add* -> req_submit`), preventing back-to-back single-piece requests from
/// overwriting each other or stacking `kind == 1` layers past `APPLY_OUTFIT`'s 24-layer limit
/// (`0x1427785df`) on `kind == 4` preset peds (Mandy/Vicki). Returns `Ok(())` if submitted
/// atomically, or `Err(code)` (1=handle, 2=comp, 3=flags_busy, 5=info, 6=pool, 7=alloc).
fn put_pieces_atomic(ped: usize, steps: &[Step]) -> Result<(), u8> {
    if steps.is_empty() {
        return Ok(());
    }
    let b = BASE.load(Ordering::Relaxed);
    if b == 0 {
        return Err(1);
    }
    let Some(ped_handle) = read::<u32>(ped + 0x9C) else { return Err(1) };
    // SAFETY: exact function sequence & calling conventions verified from `0x143850c10..0x143850e2a`,
    // `0x141ad8e10` (handles `kind != 3` preset looks), and `0x1427782f0`, called on a script thread
    // while holding `RVA_NATIVES_LOCK`.
    unsafe {
        let get_comp: extern "win64" fn(u32) -> usize = std::mem::transmute(b + RVA_GET_PED_COMP);
        let comp = get_comp(ped_handle);
        if comp < 0x1_0000 {
            return Err(2);
        }
        let get_flags: extern "win64" fn(u32) -> usize = std::mem::transmute(b + RVA_GET_PED_FLAGS);
        let fl = get_flags(ped_handle);
        if fl >= 0x1_0000 {
            let b94 = read::<u8>(fl + 0x94).unwrap_or(0);
            let b120 = read::<u8>(fl + 0x120).unwrap_or(0);
            if (b94 & 0x80) != 0 || (b120 & 0x80) != 0 {
                return Err(3);
            }
        }
        let get_info: extern "win64" fn(u32) -> usize = std::mem::transmute(b + RVA_GET_REQ_INFO);
        let info = get_info(ped_handle);
        if info < 0x1_0000 {
            return Err(5);
        }
        let req_flags = read::<u8>(info + 0x2A).unwrap_or(0);

        let pool = read::<usize>(b + RVA_PED_POOL).unwrap_or(0);
        if pool < 0x1_0000 {
            return Err(6);
        }
        let (Some(pool_base), Some(pool_stride), Some(pool_flags)) =
            (read::<usize>(pool), read::<u32>(pool + 0x08), read::<usize>(pool + 0x28))
        else {
            return Err(6);
        };
        if pool_stride == 0 || ped < pool_base || pool_flags < 0x1_0000 {
            return Err(6);
        }
        let idx = (ped - pool_base) / (pool_stride as usize);
        let Some(slot_word) = read::<u32>(pool_flags + idx * 4) else { return Err(6) };
        let guid = (slot_word & 0x07FE_0000) | ((idx as u32) & 0x1_FFFF);

        let req_alloc: extern "win64" fn(*mut u32, *mut [u8; 24], u8) = std::mem::transmute(b + RVA_REQ_ALLOC);
        let req_init: extern "win64" fn(u32) = std::mem::transmute(b + RVA_REQ_INIT);
        let req_attach: extern "win64" fn(usize, u32) = std::mem::transmute(b + RVA_REQ_ATTACH);
        let req_remove: extern "win64" fn(u32, u32) = std::mem::transmute(b + RVA_REQ_REMOVE);
        let req_add: extern "win64" fn(*const [u32; 2], u32, u32, u32) = std::mem::transmute(b + RVA_REQ_ADD);
        let req_submit: extern "win64" fn(u32, u8, *const [usize; 4], *const [usize; 4]) =
            std::mem::transmute(b + RVA_REQ_SUBMIT);

        let mut req_id = 0xFFFF_FFFFu32;
        let mut tmp = [0u8; 24];
        req_alloc(&mut req_id, &mut tmp, req_flags);
        if (req_id as u16) == 0xFFFF {
            return Err(7);
        }
        req_init(req_id);
        req_attach(ped, req_id);
        // Apply all removals first, then all additions, inside the same request.
        for s in steps.iter().filter(|s| !s.add) {
            req_remove(s.item, req_id);
        }
        for s in steps.iter().filter(|s| s.add) {
            let pair = [s.item, s.variant];
            req_add(&pair, req_id, 0, 0);
        }

        let ctx1: [u32; 2] = [guid, req_id];
        let ctx2: u32 = req_id;
        let cb1: [usize; 4] = [
            ctx1.as_ptr() as usize,
            b + RVA_CB1_INVOKE,
            b + RVA_CB1_COPY,
            b + RVA_CB_NOOP,
        ];
        let cb2: [usize; 4] = [
            (&ctx2 as *const u32) as usize,
            b + RVA_CB2_INVOKE,
            b + RVA_CB2_COPY,
            b + RVA_CB_NOOP,
        ];
        req_submit(req_id, 1, &cb1, &cb2);
        Ok(())
    }
}

/// Recursively collects up to `max` `0x18`-byte `ItemRef` entries from a `CatalogNode` subtree,
/// prioritizing any whose first `u32` matches a currently worn piece so the wardrobe's ownership
/// check is guaranteed to pass for every child node in our custom tab.
fn collect_item_refs(node_ptr: usize, depth: usize, worn_items: &[u32], prioritized: &mut Vec<[u8; 0x18]>, fallback: &mut Vec<[u8; 0x18]>) {
    if node_ptr < 0x1_0000 || depth > 5 || (prioritized.len() >= 16 && fallback.len() >= 64) {
        return;
    }
    let Some(items_ptr) = read::<usize>(node_ptr + 0x28) else { return };
    let num_items = read::<u16>(node_ptr + 0x30).unwrap_or(0) as usize;
    if items_ptr >= 0x1_0000 && num_items > 0 {
        let limit = num_items.min(128);
        for i in 0..limit {
            if let Some(raw) = read::<[u8; 0x18]>(items_ptr + i * 0x18) {
                let h0 = u32::from_le_bytes([raw[0], raw[1], raw[2], raw[3]]);
                let h1 = u32::from_le_bytes([raw[4], raw[5], raw[6], raw[7]]);
                if (worn_items.contains(&h0) || worn_items.contains(&h1)) && prioritized.len() < 16 {
                    if !prioritized.contains(&raw) {
                        prioritized.push(raw);
                    }
                } else if fallback.len() < 64 && !fallback.contains(&raw) {
                    // Sample across multiple categories (at most 8 per leaf) so we hit items from
                    // Outfits, Tops, Bottoms, Footwear, One Pieces, and Accessories.
                    if i < 8 {
                        fallback.push(raw);
                    }
                }
            }
        }
    }
    let Some(kids_ptr) = read::<usize>(node_ptr + 0x18) else { return };
    let num_kids = read::<u16>(node_ptr + 0x20).unwrap_or(0) as usize;
    if kids_ptr >= 0x1_0000 && num_kids > 0 {
        for i in 0..num_kids.min(64) {
            if let Some(child) = read::<usize>(kids_ptr + i * 8) {
                collect_item_refs(child, depth + 1, worn_items, prioritized, fallback);
            }
        }
    }
}

/// Finds the first descendant leaf (`num_items > 0`) under `node_ptr` to borrow genuine metadata bytes.
fn find_leaf_meta(node_ptr: usize, depth: usize) -> Option<[u8; 13]> {
    if node_ptr < 0x1_0000 || depth > 4 {
        return None;
    }
    if read::<u16>(node_ptr + 0x30).unwrap_or(0) > 0 {
        return read::<[u8; 13]>(node_ptr + 4);
    }
    let kids_ptr = read::<usize>(node_ptr + 0x18)?;
    let num_kids = read::<u16>(node_ptr + 0x20).unwrap_or(0) as usize;
    for i in 0..num_kids.min(32) {
        if let Some(child) = read::<usize>(kids_ptr + i * 8) {
            if let Some(m) = find_leaf_meta(child, depth + 1) {
                return Some(m);
            }
        }
    }
    None
}

/// Lazily injects `MANDY_VICKI_TAB_NODE` (`0xBEBE_3000`) into the safehouse `Wardrobe` (`0x8B4A_FEEF`)
/// catalog node, then toggles its visibility based on whether the player is on Lucia's model.
fn sync_wardrobe_tree(show_tab: bool) {
    let mut tree = TREE.lock().unwrap_or_else(|e| e.into_inner());
    if !tree.injected {
        let b = BASE.load(Ordering::Relaxed);
        let Some(cat_tree) = read::<usize>(b + RVA_CATALOG_TREE).filter(|&p| p >= 0x1_0000) else {
            return;
        };
        let (Some(arr), Some(count)) = (read::<usize>(cat_tree + 0x10), read::<u16>(cat_tree + 0x18)) else {
            return;
        };
        // SAFETY: `RVA_CAT_FIND_ROOT` is the game's read-only catalog root lookup called by `0x143e9b500`.
        let root = unsafe {
            let f: extern "win64" fn(usize, u32, u32) -> usize = std::mem::transmute(b + RVA_CAT_FIND_ROOT);
            f(arr, u32::from(count), CAT_WARDROBE)
        };
        if root < 0x1_0000 {
            return;
        }
        let (Some(root_kids), Some(root_num)) = (read::<usize>(root + 0x08), read::<u16>(root + 0x10)) else {
            return;
        };
        let mut wardrobe_ptr = 0usize;
        for i in 0..(root_num as usize).min(64) {
            if let Some(child) = read::<usize>(root_kids + i * 8) {
                if read::<u32>(child) == Some(NODE_WARDROBE) {
                    wardrobe_ptr = child;
                    break;
                }
            }
        }
        if wardrobe_ptr < 0x1_0000 {
            return;
        }
        let (Some(w_kids), Some(w_num)) = (read::<usize>(wardrobe_ptr + 0x18), read::<u16>(wardrobe_ptr + 0x20)) else {
            return;
        };
        if w_kids < 0x1_0000 || w_num == 0 || w_num > 64 {
            return;
        }
        // Borrow authentic metadata bytes from sibling `Tops` (or first sibling tab with children).
        let mut tab_meta = [0u8; 13];
        let mut leaf_meta = [0u8; 13];
        let mut donor_tab = 0usize;
        for i in 0..w_num as usize {
            if let Some(c) = read::<usize>(w_kids + i * 8) {
                if read::<u32>(c) == Some(NODE_TOPS) {
                    donor_tab = c;
                    break;
                }
                if donor_tab == 0 && read::<u16>(c + 0x20).unwrap_or(0) > 0 {
                    donor_tab = c;
                }
            }
        }
        if donor_tab >= 0x1_0000 {
            tab_meta = read::<[u8; 13]>(donor_tab + 4).unwrap_or([0; 13]);
            leaf_meta = find_leaf_meta(donor_tab, 0).unwrap_or(tab_meta);
        }

        // Gather real `ItemRef`s from non-Outfits tabs (Tops, Bottoms, Footwear, One Pieces, Accessories)
        // so every child passes the owned check without ever borrowing Outfits/trunk entries.
        let worn_items: Vec<u32> = player_ped().map(|p| worn(p).into_iter().map(|w| w.item).collect()).unwrap_or_default();
        let mut prioritized = Vec::new();
        let mut fallback = Vec::new();
        for i in 0..w_num as usize {
            if let Some(child) = read::<usize>(w_kids + i * 8) {
                if read::<u32>(child) != Some(NODE_OUTFITS) {
                    collect_item_refs(child, 1, &worn_items, &mut prioritized, &mut fallback);
                }
            }
        }
        if prioritized.is_empty() && fallback.is_empty() {
            collect_item_refs(wardrobe_ptr, 0, &worn_items, &mut prioritized, &mut fallback);
        }
        // Keep currently-worn items first so hovering synthetic rows doesn't flash unrelated
        // multi-swatch One Pieces (like Rompers) onto the preview ped, followed by fallback refs.
        let mut pool: Vec<[u8; 0x18]> = prioritized;
        for r in fallback {
            if pool.len() >= 64 {
                break;
            }
            if !pool.contains(&r) {
                pool.push(r);
            }
        }
        if pool.is_empty() {
            wlog("catalog tree has 0 item refs yet; deferring injection".into());
            return;
        }
        let pool_len = pool.len() as u16;
        let pool_leaked: &'static mut [[u8; 0x18]] = Box::leak(pool.into_boxed_slice());
        let pool_ptr = pool_leaked.as_mut_ptr() as *mut u8;

        // Allocate static leaked child nodes (one per curated Mandy/Vicki entry).
        let mut child_nodes: Vec<CatalogNode> = Vec::with_capacity(MV_CATALOG.len());
        for i in 0..MV_CATALOG.len() {
            child_nodes.push(CatalogNode {
                hash: TXT_ITEM_BASE + i as u32,
                meta: leaf_meta,
                _pad0: [0; 7],
                kids: std::ptr::null_mut(),
                num_kids: 0,
                cap_kids: 0,
                _pad1: 0,
                items: pool_ptr,
                num_items: pool_len,
                cap_items: pool_len,
                _pad2: 0,
            });
        }
        let children_leaked: &'static mut [CatalogNode] = Box::leak(child_nodes.into_boxed_slice());
        let mut child_ptrs: Vec<*mut CatalogNode> = Vec::with_capacity(children_leaked.len());
        for node in children_leaked.iter_mut() {
            child_ptrs.push(node as *mut CatalogNode);
        }
        let child_ptrs_leaked: &'static mut [*mut CatalogNode] = Box::leak(child_ptrs.into_boxed_slice());

        // Allocate the top-level `"Mandy and Vicki"` tab node.
        let tab_node: &'static mut CatalogNode = Box::leak(Box::new(CatalogNode {
            hash: TXT_TAB_MV,
            meta: tab_meta,
            _pad0: [0; 7],
            kids: child_ptrs_leaked.as_mut_ptr(),
            num_kids: MV_CATALOG.len() as u16,
            cap_kids: MV_CATALOG.len() as u16,
            _pad1: 0,
            items: std::ptr::null_mut(),
            num_items: 0,
            cap_items: 0,
            _pad2: 0,
        }));

        // Copy Wardrobe's original child pointers and append our tab node at the end.
        let mut new_kids: Vec<*mut CatalogNode> = Vec::with_capacity(w_num as usize + 1);
        let mut tab_hashes: Vec<u32> = Vec::with_capacity(w_num as usize);
        let mut tops_idx: Option<usize> = None;
        for i in 0..w_num as usize {
            let Some(p) = read::<usize>(w_kids + i * 8) else { return };
            let h = read::<u32>(p).unwrap_or(0);
            if h == NODE_TOPS {
                tops_idx = Some(i);
            }
            tab_hashes.push(h);
            new_kids.push(p as *mut CatalogNode);
        }
        new_kids.push(tab_node as *mut CatalogNode);
        let new_kids_leaked: &'static mut [*mut CatalogNode] = Box::leak(new_kids.into_boxed_slice());

        // SAFETY: `wardrobe_ptr` is the live `Wardrobe` `CatalogNode` (`0x38` bytes), serialized under
        // the natives lock (caller is `GET_CATALOG_SUBCATEGORIES`) and our `TREE` mutex.
        unsafe {
            let wn = &mut *(wardrobe_ptr as *mut CatalogNode);
            wn.kids = new_kids_leaked.as_mut_ptr();
            wn.cap_kids = (w_num + 1) as u16;
            wn.num_kids = if show_tab { w_num + 1 } else { w_num };
        }
        tree.injected = true;
        tree.wardrobe_node = wardrobe_ptr;
        tree.orig_kids = w_num;
        tree.tops_idx = tops_idx;
        tree.tab_hashes = tab_hashes.clone();
        let tab_desc: Vec<String> = tab_hashes
            .iter()
            .enumerate()
            .map(|(i, h)| format!("{i}:{h:08x}"))
            .collect();
        wlog(format!(
            "injected 'Mandy and Vicki' tab ({} entries, {} shared item refs) into Wardrobe {wardrobe_ptr:#x} (orig tabs={w_num}, tops_idx={tops_idx:?}, hashes=[{}], shown={show_tab})",
            MV_CATALOG.len(),
            pool_len,
            tab_desc.join(" ")
        ));
        return;
    }

    // Already injected: toggle visibility based on whether player is Lucia/Mandy/Vicki vs Jason.
    // SAFETY: `tree.wardrobe_node` is the static catalog tree node verified above.
    unsafe {
        let wn = &mut *(tree.wardrobe_node as *mut CatalogNode);
        wn.num_kids = if show_tab { tree.orig_kids + 1 } else { tree.orig_kids };
    }
}

/// Reads the first up to 3 hashes from the C# path array passed to `GET_CATALOG_SUBCATEGORIES`.
fn read_path(path_arr: usize) -> (u32, [u32; 3]) {
    if path_arr < 0x1_0000 {
        return (0, [0; 3]);
    }
    let count = read::<u32>(path_arr + 0x08).unwrap_or(0);
    let stride = read::<u32>(path_arr + 0x10).unwrap_or(4) as usize;
    let mut elems = [0u32; 3];
    for (i, slot) in elems.iter_mut().enumerate() {
        if (i as u32) < count {
            *slot = read::<u32>(path_arr + 0x28 + i * stride).unwrap_or(0);
        }
    }
    (count, elems)
}

fn classify_native_tab_idx(idx: usize, tops_idx: Option<usize>, orig_kids: usize) -> NativeTab {
    if idx >= orig_kids {
        return NativeTab::Unknown;
    }
    let tops = tops_idx.unwrap_or(2);
    if idx < tops {
        NativeTab::Full
    } else if idx == tops {
        NativeTab::Tops
    } else if idx == tops + 1 {
        NativeTab::Bottoms
    } else if idx == tops + 2 {
        NativeTab::Footwear
    } else {
        NativeTab::Accessories
    }
}

fn native_tab_for_idx(tab_idx: u32) -> NativeTab {
    let tree = TREE.lock().unwrap_or_else(|e| e.into_inner());
    classify_native_tab_idx(tab_idx as usize, tree.tops_idx, tree.orig_kids as usize)
}

fn native_tab_for_hash(tab_hash: u32) -> NativeTab {
    if tab_hash == NODE_OUTFITS {
        return NativeTab::Full;
    }
    if tab_hash == NODE_TOPS {
        return NativeTab::Tops;
    }
    let tree = TREE.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(i) = tree.tab_hashes.iter().position(|&h| h == tab_hash) {
        return classify_native_tab_idx(i, tree.tops_idx, tree.orig_kids as usize);
    }
    NativeTab::Unknown
}

/// Disjoint primary slots per native tab (intentionally excludes shared `SLOT_SWIMSUIT` /
/// `SLOT_LINGERIE` so equipping Bottoms never unpins `Mandy's Bikini Top` and vice versa).
const TOP_PRIMARY_SLOTS: &[u32] = &[
    SLOT_TSHIRTS,
    SLOT_TANKTOPS,
    SLOT_SHIRTS,
    SLOT_HOODIES,
    SLOT_BRAS,
    SLOT_BASETOPS,
];
const BOTTOM_PRIMARY_SLOTS: &[u32] = &[
    SLOT_PANTS,
    SLOT_SHORTS,
    SLOT_SKIRTS,
    SLOT_UNDIES,
    SLOT_BASEBOTTOMS,
];

fn pin_conflicts_tab(pin: &Pin, tab: NativeTab) -> bool {
    match tab {
        NativeTab::Full => true,
        NativeTab::Tops => pin.topless || pin.strip_slots.iter().any(|s| TOP_PRIMARY_SLOTS.contains(s)),
        NativeTab::Bottoms => pin.strip_slots.iter().any(|s| BOTTOM_PRIMARY_SLOTS.contains(s)),
        NativeTab::Footwear => pin.strip_slots.iter().any(|s| FOOTWEAR_SLOTS.contains(s)),
        NativeTab::Accessories | NativeTab::Unknown => false,
    }
}

fn unpin_for_tab(st: &mut WardrobeState, tab: NativeTab, reason: &str) -> bool {
    if st.pins.is_empty() || matches!(tab, NativeTab::Unknown | NativeTab::Accessories) {
        return false;
    }
    let before = st.pins.len();
    st.pins.retain(|pin| !pin_conflicts_tab(pin, tab));
    if st.pins.len() != before {
        wlog(format!(
            "unpinned {} group(s) for {tab:?} ({reason}, {} pin(s) left)",
            before - st.pins.len(),
            st.pins.len()
        ));
        return true;
    }
    false
}

fn update_native_baseline(st: &mut WardrobeState, cur: &[WornPiece]) {
    // Keep native baseline fresh for every clothing slot not currently suppressed by an active pin.
    for w in cur {
        if !FULL_OUTFIT_STRIP.contains(&w.slot) || is_mv_item(w.item) {
            continue;
        }
        let suppressed = st.pins.iter().any(|p| p.strip_slots.contains(&w.slot));
        if suppressed {
            continue;
        }
        st.native_baseline.retain(|b| b.slot != w.slot);
        st.native_baseline.push(*w);
    }
}

fn baseline_items_for(st: &WardrobeState, strip_slots: &[u32]) -> Vec<u32> {
    let mut out = Vec::new();
    for src in [&st.native_baseline, &st.committed_worn] {
        for w in src {
            if strip_slots.contains(&w.slot) && !is_mv_item(w.item) && !out.contains(&w.item) {
                out.push(w.item);
            }
        }
    }
    out
}

fn record_pins(st: &mut WardrobeState, entry: &Entry) {
    if entry.strip_slots.len() == FULL_OUTFIT_STRIP.len() {
        // Full outfit: split into per-category pins so the user can immediately mix-and-match
        // any single category (e.g. swap native Bottoms or Shoes) without losing the rest!
        let mut new_pins = Vec::new();
        let top_pieces: Vec<(u32, u32, u32)> = entry
            .pieces
            .iter()
            .copied()
            .filter(|&(_, s)| BRA_PIECE_STRIP.contains(&s))
            .map(|(it, s)| (it, BASE_VARIANT, s))
            .collect();
        if !top_pieces.is_empty() || entry.topless {
            new_pins.push(Pin {
                pieces: top_pieces,
                strip_slots: BRA_PIECE_STRIP,
                baseline_native: baseline_items_for(st, BRA_PIECE_STRIP),
                topless: entry.topless,
            });
        }
        let bot_pieces: Vec<(u32, u32, u32)> = entry
            .pieces
            .iter()
            .copied()
            .filter(|&(_, s)| UNDIES_PIECE_STRIP.contains(&s))
            .map(|(it, s)| (it, BASE_VARIANT, s))
            .collect();
        if !bot_pieces.is_empty() {
            new_pins.push(Pin {
                pieces: bot_pieces,
                strip_slots: UNDIES_PIECE_STRIP,
                baseline_native: baseline_items_for(st, UNDIES_PIECE_STRIP),
                topless: false,
            });
        }
        let foot_pieces: Vec<(u32, u32, u32)> = entry
            .pieces
            .iter()
            .copied()
            .filter(|&(_, s)| FOOTWEAR_SLOTS.contains(&s))
            .map(|(it, s)| (it, BASE_VARIANT, s))
            .collect();
        if !foot_pieces.is_empty() {
            new_pins.push(Pin {
                pieces: foot_pieces,
                strip_slots: FOOTWEAR_SLOTS,
                baseline_native: baseline_items_for(st, FOOTWEAR_SLOTS),
                topless: false,
            });
        }
        for &grp in ACCESSORY_SLOT_GROUPS {
            let acc_pieces: Vec<(u32, u32, u32)> = entry
                .pieces
                .iter()
                .copied()
                .filter(|&(_, s)| grp.contains(&s))
                .map(|(it, s)| (it, BASE_VARIANT, s))
                .collect();
            let base = baseline_items_for(st, grp);
            if !acc_pieces.is_empty() || !base.is_empty() {
                new_pins.push(Pin {
                    pieces: acc_pieces,
                    strip_slots: grp,
                    baseline_native: base,
                    topless: false,
                });
            }
        }
        st.pins = new_pins;
    } else {
        // Single-piece mix-and-match entry: only supersede pinned pieces whose slots this entry strips.
        let base = baseline_items_for(st, entry.strip_slots);
        for pin in &mut st.pins {
            pin.pieces.retain(|&(_, _, s)| !entry.strip_slots.contains(&s));
            if entry.strip_slots.iter().any(|s| BRA_PIECE_STRIP.contains(s)) {
                pin.topless = false;
            }
        }
        st.pins.retain(|pin| {
            !pin.pieces.is_empty()
                || (pin.topless)
                || !pin.strip_slots.iter().any(|s| entry.strip_slots.contains(s))
        });
        st.pins.push(Pin {
            pieces: entry.pieces.iter().copied().map(|(it, s)| (it, BASE_VARIANT, s)).collect(),
            strip_slots: entry.strip_slots,
            baseline_native: base,
            topless: entry.topless,
        });
    }
    wlog(format!(
        "recorded {} mix-and-match pin(s) for {}",
        st.pins.len(),
        entry.label.to_string_lossy()
    ));
}

fn enter_mv_tab() {
    let now = ms() as u64;
    // Always snapshot `player_ped()` first: it holds the player's true committed outfit, whereas
    // `preview_ped` may temporarily show an uncommitted native hover or a game-reverted preset.
    let snap_ped = player_ped()
        .filter(|&p| on_lucias_model(p))
        .or_else(|| preferred_snapshot_ped(now));
    let default_tab = TREE.lock().unwrap_or_else(|e| e.into_inner()).orig_kids as u32;
    let mut st = STATE.lock().unwrap_or_else(|e| e.into_inner());
    if !st.on_mv_tab {
        st.on_mv_tab = true;
        st.preview_dirty = false;
        st.preview_applied = false;
        st.focused_idx = 0;
        st.reapply_pins_at = None;
        st.active_mv = None;
        st.reapply_mv_at = None;
        st.reapply_mv_budget = 0;
        if st.cur_shop_tab != u32::MAX && st.cur_shop_tab > 0 {
            st.mv_tab_idx = st.cur_shop_tab;
        } else if st.mv_tab_idx == u32::MAX && default_tab > 0 {
            st.mv_tab_idx = default_tab;
        }
        let cur = snap_ped.map(worn).unwrap_or_default();
        update_native_baseline(&mut st, &cur);
        st.committed_worn = cur;
        wlog(format!(
            "entered 'Mandy and Vicki' tab (cur_tab={}, mv_tab={}, snap_ped={:#x}, snapshot={} worn pieces, pins={})",
            st.cur_shop_tab,
            st.mv_tab_idx,
            snap_ped.unwrap_or(0),
            st.committed_worn.len(),
            st.pins.len()
        ));
    }
}

/// Called from `undress_log::probe_entry` when `shop_controller_menu` (`SHOP_ROOT`) refreshes a field
/// or `shop_item` object. Tracks both the active tab index (`StartCategoryIndex / CategoryListVisible`)
/// and live `shop_item` labels (`0xBEBE_4000..`) so returning to a cached `"Mandy and Vicki"` tab
/// after changing regular clothes always re-activates our hook cleanly.
pub(crate) fn on_shop_refresh(is_object: bool, addr: usize) {
    if addr < 0x1_0000 {
        return;
    }
    if is_object {
        // Object refresh (`ui_reply` on SHOP_ROOT): inspect `shop_item` header words for our custom item labels.
        let Some(words) = read::<[u32; 12]>(addr) else { return };
        let item_end = TXT_ITEM_BASE + MV_CATALOG.len() as u32;
        if words.iter().any(|&w| w >= TXT_ITEM_BASE && w < item_end) {
            let need_enter = {
                let st = STATE.lock().unwrap_or_else(|e| e.into_inner());
                // Live `shop_item` labels (`0xBEBE_4000..`) only refresh when our tab is actually
                // displayed; do NOT require `cur_shop_tab == mv_tab_idx` because RB/LB switching
                // back to a cached tab does not re-emit `SHOP_TAB`.
                st.in_wardrobe && !st.on_mv_tab && st.wardrobe_exit_ms == 0
            };
            if need_enter {
                wlog("re-entered 'Mandy and Vicki' via live shop_item label".into());
                enter_mv_tab();
            }
        }
        return;
    }
    let Some(w) = read::<[u32; 4]>(addr) else { return };
    let tab_idx = w[0];
    let vis = (w[1] & 0xFF) as u8;
    let en = ((w[1] >> 8) & 0xFF) as u8;
    let cat_list = (w[2] as usize) | ((w[3] as usize) << 32);
    // Validate this is the `StartCategoryIndex / CategoryListVisible / CategoryList` refresh block.
    if tab_idx >= 32 || vis > 1 || en > 1 || !(0x1_0000_0000..0x7FFF_FFFF_FFFF).contains(&cat_list) {
        return;
    }
    let (default_tab, resolved_tab) = {
        let tree = TREE.lock().unwrap_or_else(|e| e.into_inner());
        (
            tree.orig_kids as u32,
            classify_native_tab_idx(tab_idx as usize, tree.tops_idx, tree.orig_kids as usize),
        )
    };
    let action: i8 = {
        let mut st = STATE.lock().unwrap_or_else(|e| e.into_inner());
        if !st.in_wardrobe {
            return;
        }
        if st.mv_tab_idx == u32::MAX && default_tab > 0 {
            st.mv_tab_idx = default_tab;
        }
        st.tab_bar_visible = vis != 0;
        if vis != 0 && en == 0 {
            st.native_hover_ms = 0;
        }
        if vis == 0 {
            if st.on_mv_tab { -1 } else { 0 }
        } else {
            st.cur_shop_tab = tab_idx;
            if st.mv_tab_idx == u32::MAX || tab_idx != st.mv_tab_idx {
                if resolved_tab != NativeTab::Unknown {
                    st.cur_native_tab = resolved_tab;
                }
            }
            if st.mv_tab_idx != u32::MAX {
                if tab_idx == st.mv_tab_idx {
                    if !st.on_mv_tab { 1 } else { 0 }
                } else if st.on_mv_tab {
                    -1
                } else {
                    0
                }
            } else if st.on_mv_tab && tab_idx == 0 {
                -1
            } else {
                0
            }
        }
    };
    wlog(format!("SHOP_TAB idx={tab_idx} vis={vis} en={en} action={action}"));
    if action > 0 {
        enter_mv_tab();
    } else if action < 0 {
        leave_mv_tab(true, "shop tab/submenu changed");
    }
}

fn leave_mv_tab(restore_if_dirty: bool, reason: &str) {
    let mut st = STATE.lock().unwrap_or_else(|e| e.into_inner());
    if !st.on_mv_tab {
        return;
    }
    let was_dirty = st.preview_dirty;
    let was_applied = st.preview_applied;
    st.on_mv_tab = false;
    st.preview_dirty = false;
    st.preview_applied = false;
    st.active_mv = None;
    st.reapply_mv_at = None;
    st.native_hover_ms = 0;
    if matches!(st.pending, Some(PendingAction::ApplyEntry { commit: false, .. })) {
        st.pending = None;
    }
    if restore_if_dirty && was_dirty && was_applied {
        st.queue.clear();
        // Wait for any just-submitted async preview `put_pieces_atomic` (~220ms) to settle into
        // `worn(ped)` before diffing against `committed_worn`, so restore never runs as a no-op.
        let not_before_ms = st.last_apply_done_ms.saturating_add(320);
        st.pending = Some(PendingAction::RestoreCommitted { not_before_ms });
        HAS_WORK.store(true, Ordering::Release);
        wlog(format!("left 'Mandy and Vicki' tab ({reason}): restoring committed outfit"));
    } else {
        wlog(format!("left 'Mandy and Vicki' tab ({reason})"));
    }
}

fn queue_entry(idx: usize, commit: bool) {
    if idx >= MV_CATALOG.len() {
        return;
    }
    let entry = &MV_CATALOG[idx];
    let now = ms() as u64;
    let mut pins_to_save: Option<Vec<Pin>> = None;
    {
        let mut st = STATE.lock().unwrap_or_else(|e| e.into_inner());
        st.focused_idx = idx;
        let target = predicted_worn(&st.committed_worn, entry);
        if commit {
            st.preview_dirty = false;
            st.preview_applied = false;
            record_pins(&mut st, entry);
            st.committed_worn = target.clone();
            st.restore_needed = false;
            RESTORE_PENDING.store(false, Ordering::Release);
            pins_to_save = Some(st.pins.clone());
            // Clear any conflicting Undress taken slots (both stripped slots and all slots worn in target)
            // so Undress never strips the newly equipped or restored outfit pieces.
            let mut clear_slots: Vec<u32> = entry.strip_slots.to_vec();
            for w in &target {
                if FULL_OUTFIT_STRIP.contains(&w.slot) && !clear_slots.contains(&w.slot) {
                    clear_slots.push(w.slot);
                }
            }
            crate::undress::clear_taken_for_slots(&clear_slots);
        } else {
            st.preview_dirty = true;
        }
        st.active_mv = Some((idx, target.clone(), commit));
        st.reapply_mv_at = None;
        st.reapply_mv_budget = 1;
        st.queue.clear();
        // Debounce uncommitted hover previews by 140 ms so tapping RB/LB past "Mandy and Vicki"
        // never fires a stray preview onto the player ped; commits apply immediately (0 ms).
        let apply_at = if commit { now } else { now.saturating_add(140) };
        st.pending = Some(PendingAction::ApplyEntry { idx, target, commit, since_ms: now, apply_at, pack_asked: false });
        HAS_WORK.store(true, Ordering::Release);
    }
    if let Some(pins) = pins_to_save {
        save_pins_to_disk(active_female_key(), &pins);
    }
}

/// Detour on `RVA_CAT_SUBCATS` (`0x03E9_B500`):
/// `extern "win64" fn(catalog: u32, path_arr: usize, flags: u32) -> usize`
unsafe extern "win64" fn hook_cat_subcats(catalog: u32, path_arr: usize, flags: u32) -> usize {
    if catalog == CAT_WARDROBE {
        let is_female = player_ped().is_some_and(on_lucias_model);
        let tab_enabled = MV_TAB_ON.load(Ordering::Relaxed);
        sync_wardrobe_tree(is_female && tab_enabled);
        let (count, elems) = read_path(path_arr);
        let now = ms() as u64;
        if count == 1 && elems[0] == NODE_WARDROBE {
            let default_tab = TREE.lock().unwrap_or_else(|e| e.into_inner()).orig_kids as u32;
            {
                let mut st = STATE.lock().unwrap_or_else(|e| e.into_inner());
                st.in_wardrobe = true;
                st.wardrobe_root_ms = now;
                st.wardrobe_exit_ms = 0;
                st.native_hover_ms = 0;
                st.tab_bar_visible = true;
                if st.mv_tab_idx == u32::MAX && default_tab > 0 {
                    st.mv_tab_idx = default_tab;
                }
                if st.cur_shop_tab == u32::MAX {
                    st.cur_shop_tab = 0;
                    st.cur_native_tab = native_tab_for_idx(0);
                }
                if !st.pins.is_empty() {
                    st.reapply_pins_at = Some(now + 350);
                    HAS_WORK.store(true, Ordering::Release);
                }
            }
            if is_female && tab_enabled {
                // Preload Mandy (pack 1), Vicki (pack 2), and Dancer/Corset+Pasties (pack 3) packs for Lucia's model.
                crate::swap::load_wardrobe_pack(1);
                crate::swap::load_wardrobe_pack(2);
                crate::swap::load_wardrobe_pack(3);
            }
            leave_mv_tab(true, "wardrobe root queried");
        } else if count == 2 && elems[0] == NODE_WARDROBE && elems[1] == TXT_TAB_MV {
            if is_female && tab_enabled {
                crate::swap::load_wardrobe_pack(1);
                crate::swap::load_wardrobe_pack(2);
                crate::swap::load_wardrobe_pack(3);
                // Only treat a `count == 2` query as tab entry if it arrived right after a user
                // RB/LB tab switch (within 150 ms), never during background catalog scans.
                let from_tab_switch = {
                    let mut st = STATE.lock().unwrap_or_else(|e| e.into_inner());
                    if st.in_wardrobe
                        && st.wardrobe_exit_ms == 0
                        && st.last_tab_switch_ms != 0
                        && now.saturating_sub(st.last_tab_switch_ms) <= 150
                    {
                        if st.mv_tab_idx != u32::MAX {
                            st.cur_shop_tab = st.mv_tab_idx;
                        }
                        !st.on_mv_tab
                    } else {
                        false
                    }
                };
                if from_tab_switch {
                    enter_mv_tab();
                }
            }
        } else if count == 2 && elems[0] == NODE_WARDROBE && elems[1] != TXT_TAB_MV {
            let from_tab_switch = {
                let st = STATE.lock().unwrap_or_else(|e| e.into_inner());
                st.in_wardrobe
                    && st.wardrobe_exit_ms == 0
                    && st.last_tab_switch_ms != 0
                    && now.saturating_sub(st.last_tab_switch_ms) <= 150
            };
            if from_tab_switch {
                let matched_idx = {
                    let tree = TREE.lock().unwrap_or_else(|e| e.into_inner());
                    tree.tab_hashes.iter().position(|&h| h == elems[1]).map(|i| i as u32)
                };
                if let Some(idx) = matched_idx {
                    let tab = native_tab_for_idx(idx);
                    let mut st = STATE.lock().unwrap_or_else(|e| e.into_inner());
                    st.cur_shop_tab = idx;
                    if tab != NativeTab::Unknown {
                        st.cur_native_tab = tab;
                    }
                }
                leave_mv_tab(true, "native tab queried after RB/LB");
            }
        } else if count >= 3 && elems[0] == NODE_WARDROBE && elems[1] != TXT_TAB_MV {
            // Drilling into a native subcategory (e.g. `Bottoms -> Shorts`) is always user-driven,
            // never a background top-level tab scan.
            let tab = native_tab_for_hash(elems[1]);
            if tab != NativeTab::Unknown {
                let mut st = STATE.lock().unwrap_or_else(|e| e.into_inner());
                st.cur_native_tab = tab;
            }
            leave_mv_tab(true, "native wardrobe subcategory queried");
        }
    } else {
        // Clothing store or other catalog queried: ensure wardrobe state is off,
        // and mark shop activity so Undress pauses while shopping.
        SHOP_ACTIVE_UNTIL.store((ms() as u64).saturating_add(1500), Ordering::Relaxed);
        let was_in = {
            let mut st = STATE.lock().unwrap_or_else(|e| e.into_inner());
            let w = st.in_wardrobe;
            st.in_wardrobe = false;
            w
        };
        if was_in {
            leave_mv_tab(false, "non-wardrobe catalog");
        }
    }
    let orig: extern "win64" fn(u32, usize, u32) -> usize =
        unsafe { std::mem::transmute(ORIG_SUBCATS.load(Ordering::Relaxed)) };
    orig(catalog, path_arr, flags)
}

fn is_select_hk(h: u32) -> bool {
    matches!(h, HK_SELECT_LO | HK_SELECT_KEPT)
}

fn is_exit_hk(h: u32) -> bool {
    matches!(h, HK_EXIT_LO | HK_EXIT_KEPT)
}

fn is_back_or_exit_hk(h: u32) -> bool {
    matches!(h, HK_BACK_LO | HK_BACK_KEPT | HK_EXIT_LO | HK_EXIT_KEPT)
}

/// Detour on `RVA_UI_PUSH_EVENT` (`0x01B9_6760`):
/// `extern "win64" fn(mgr: usize, channel: u32, ev: *const [u32; 6])`
unsafe extern "win64" fn hook_ui_push_event(mgr: usize, channel: u32, ev_ptr: *const [u32; 6]) {
    if channel == CHAN_HUD_QUICK_SELECT && crate::undress::swallow_quick_select() {
        // Allow focus/unfocus events through so the wheel script updates R_FOCUS (+0xFC) on hover,
        // while swallowing all native action events (ItemUse, CHANGE_WEAR_STYLE, oneLeft/Right, etc.).
        let pass_focus = read::<[u32; 6]>(ev_ptr as usize)
            .is_some_and(|ev| matches!(ev[0], EV_ITEM_FOCUSED | EV_ITEM_UNFOCUSED));
        if !pass_focus {
            return;
        }
    }
    if channel == CHAN_SHOP_MENU {
        SHOP_ACTIVE_UNTIL.store((ms() as u64).saturating_add(1500), Ordering::Relaxed);
        if let Some(ev) = read::<[u32; 6]>(ev_ptr as usize) {
            // Note wardrobe Exit globally (on any tab) so `in_wardrobe` auto-expires shortly after
            // closing the wardrobe, keeping freeroam and cutscenes completely untouched.
            if (ev[0] == EV_ITEM_SELECTED && is_exit_hk(ev[2]))
                || (matches!(ev[0], EV_SCREEN_HOTKEY | EV_HOTKEY_ACTION)
                    && (is_exit_hk(ev[1]) || is_exit_hk(ev[2])))
            {
                let mut st = STATE.lock().unwrap_or_else(|e| e.into_inner());
                if st.in_wardrobe {
                    st.wardrobe_exit_ms = ms() as u64;
                    HAS_WORK.store(true, Ordering::Release);
                }
                drop(st);
                leave_mv_tab(true, "wardrobe exited");
            }
            // Track tab switches regardless of whether we are currently on our tab.
            if matches!(ev[0], EV_ITEM_SELECTED | EV_ITEM_FOCUSED) && ev[2] == TAB_GROUP_ID {
                let resolved_tab = native_tab_for_idx(ev[1]);
                let is_female = player_ped().is_some_and(on_lucias_model) && MV_TAB_ON.load(Ordering::Relaxed);
                let mut action: i8 = 0;
                {
                    let mut st = STATE.lock().unwrap_or_else(|e| e.into_inner());
                    st.cur_shop_tab = ev[1];
                    if resolved_tab != NativeTab::Unknown {
                        st.cur_native_tab = resolved_tab;
                    }
                    if st.mv_tab_idx != u32::MAX {
                        if ev[1] == st.mv_tab_idx && st.in_wardrobe && is_female && !st.on_mv_tab {
                            action = 1;
                        } else if ev[1] != st.mv_tab_idx && st.on_mv_tab {
                            action = -1;
                        }
                    }
                }
                wlog(format!(
                    "TAB_GROUP ev={:08x} idx={} action={action}",
                    ev[0], ev[1]
                ));
                if action > 0 {
                    enter_mv_tab();
                } else if action < 0 {
                    leave_mv_tab(true, "tab bar switched away");
                }
            } else if matches!(ev[0], EV_TAB_NEXT | EV_TAB_PREV) {
                // RB / LB tab navigation: step `cur_shop_tab` modulo total tabs so cycling away
                // and back to a cached "Mandy and Vicki" tab immediately re-enters `on_mv_tab`
                // even when the game does not re-emit `SHOP_TAB`.
                let now = ms() as u64;
                let default_orig = TREE.lock().unwrap_or_else(|e| e.into_inner()).orig_kids as u32;
                let is_female = player_ped().is_some_and(on_lucias_model) && MV_TAB_ON.load(Ordering::Relaxed);
                let (action, prev_tab, next_tab, vis) = {
                    let mut st = STATE.lock().unwrap_or_else(|e| e.into_inner());
                    st.last_tab_switch_ms = now;
                    if st.mv_tab_idx == u32::MAX && default_orig > 0 {
                        st.mv_tab_idx = default_orig;
                    }
                    let prev = st.cur_shop_tab;
                    if !st.in_wardrobe || !st.tab_bar_visible {
                        (if st.on_mv_tab { -1i8 } else { 0i8 }, prev, prev, st.tab_bar_visible)
                    } else {
                        let total_tabs = if is_female && st.mv_tab_idx != u32::MAX {
                            st.mv_tab_idx + 1
                        } else if default_orig > 0 {
                            default_orig
                        } else {
                            0
                        };
                        let next = if total_tabs > 1 && prev < total_tabs {
                            if ev[0] == EV_TAB_NEXT {
                                (prev + 1) % total_tabs
                            } else {
                                (prev + total_tabs - 1) % total_tabs
                            }
                        } else {
                            u32::MAX
                        };
                        if next != u32::MAX {
                            st.cur_shop_tab = next;
                            let resolved = native_tab_for_idx(next);
                            if resolved != NativeTab::Unknown {
                                st.cur_native_tab = resolved;
                            }
                        }
                        let act = if is_female && st.mv_tab_idx != u32::MAX && next == st.mv_tab_idx {
                            if !st.on_mv_tab { 1 } else { 0 }
                        } else if st.on_mv_tab {
                            -1
                        } else {
                            0
                        };
                        (act, prev, next, st.tab_bar_visible)
                    }
                };
                wlog(format!(
                    "RB/LB ev={:08x} vis={} tab {} -> {} action={action}",
                    ev[0], vis as u8, prev_tab, next_tab
                ));
                if action > 0 {
                    enter_mv_tab();
                } else if action < 0 {
                    leave_mv_tab(true, "RB/LB tab switch");
                }
            } else {
                let (on_tab, in_wardrobe, cur_tab) = {
                    let st = STATE.lock().unwrap_or_else(|e| e.into_inner());
                    (st.on_mv_tab, st.in_wardrobe, st.cur_shop_tab)
                };
                if !on_tab && in_wardrobe {
                    if !matches!(ev[0], EV_ITEM_FOCUSED | EV_ITEM_UNFOCUSED) {
                        wlog(format!(
                            "SHOP_MENU(!mv tab={cur_tab}) ev=[{:08x} {:08x} {:08x} {:08x}]",
                            ev[0], ev[1], ev[2], ev[3]
                        ));
                    }
                    if ev[0] == EV_ITEM_FOCUSED && ev[2] != TAB_GROUP_ID {
                        let now = ms() as u64;
                        let mut st = STATE.lock().unwrap_or_else(|e| e.into_inner());
                        // Ignore automatic initial focus on wardrobe open or tab switch so opening
                        // the wardrobe on tab 0 (`Outfits`) does not yield committed pins on `preview_ped`.
                        let past_open_settle = now.saturating_sub(st.wardrobe_root_ms) > 1200
                            && now.saturating_sub(st.last_tab_switch_ms) > 350;
                        if !st.tab_bar_visible || (past_open_settle && (ev[1] != 0 || st.native_hover_ms != 0)) {
                            st.native_hover_ms = now;
                        }
                    }
                    // Player explicitly selected a native wardrobe item (e.g. Denim Shorts in Bottoms):
                    // unpin conflicting Mandy/Vicki slots even if the chosen item was in `baseline_native`.
                    let is_native_select = (ev[0] == EV_ITEM_SELECTED && ev[2] == 0)
                        || (matches!(ev[0], EV_SCREEN_HOTKEY | EV_HOTKEY_ACTION)
                            && (is_select_hk(ev[1]) || is_select_hk(ev[2])));
                    if is_native_select {
                        let now = ms() as u64;
                        let mut save_after: Option<Vec<Pin>> = None;
                        {
                            let mut st = STATE.lock().unwrap_or_else(|e| e.into_inner());
                            st.last_native_select_ms = now;
                            if !st.tab_bar_visible {
                                // Inside a subcategory list (e.g. Bottoms -> Shorts): Select commits immediately.
                                let tab = st.cur_native_tab;
                                if unpin_for_tab(&mut st, tab, "native item selected") {
                                    save_after = Some(st.pins.clone());
                                }
                                if !st.pins.is_empty() {
                                    st.reapply_pins_at = Some(now + 120);
                                    HAS_WORK.store(true, Ordering::Release);
                                }
                            }
                        }
                        if let Some(pins) = save_after {
                            save_pins_to_disk(active_female_key(), &pins);
                        }
                    }
                }
                if on_tab {
                    if ev[0] != EV_ITEM_UNFOCUSED {
                        wlog(format!(
                            "SHOP_MENU ev=[{:08x} {:08x} {:08x} {:08x}]",
                            ev[0], ev[1], ev[2], ev[3]
                        ));
                    }
                    match ev[0] {
                        EV_ITEM_FOCUSED if ev[2] != TAB_GROUP_ID => {
                            let idx = ev[1] as usize;
                            if idx < MV_CATALOG.len() {
                                queue_entry(idx, false);
                            }
                        }
                        EV_ITEM_SELECTED if is_back_or_exit_hk(ev[2]) => {
                            // Exit / Back prompt selected (e.g. ev[2] == 0x728e4b44): leave tab and pass through!
                            leave_mv_tab(true, "exit/back item_selected");
                        }
                        EV_ITEM_SELECTED => {
                            // Genuine list item selected: commit & swallow so we stay on our tab!
                            let idx = {
                                let i = ev[1] as usize;
                                if i < MV_CATALOG.len() {
                                    i
                                } else {
                                    STATE.lock().unwrap_or_else(|e| e.into_inner()).focused_idx
                                }
                            };
                            wlog(format!(
                                "commit via item_selected idx={idx} ({})",
                                MV_CATALOG[idx].label.to_string_lossy()
                            ));
                            queue_entry(idx, true);
                            return;
                        }
                        EV_SCREEN_HOTKEY | EV_HOTKEY_ACTION
                            if is_select_hk(ev[1]) || is_select_hk(ev[2]) =>
                        {
                            let idx = STATE.lock().unwrap_or_else(|e| e.into_inner()).focused_idx;
                            if idx < MV_CATALOG.len() {
                                wlog(format!(
                                    "commit via SelectionButtonPressed idx={idx} ({})",
                                    MV_CATALOG[idx].label.to_string_lossy()
                                ));
                                queue_entry(idx, true);
                            }
                            // Swallow so the wardrobe stays on "Mandy and Vicki" instead of drilling down.
                            return;
                        }
                        EV_SCREEN_HOTKEY | EV_HOTKEY_ACTION
                            if is_back_or_exit_hk(ev[1]) || is_back_or_exit_hk(ev[2]) =>
                        {
                            leave_mv_tab(true, "back/exit pressed");
                        }
                        _ => {}
                    }
                }
            }
        }
    }
    let orig: extern "win64" fn(usize, u32, *const [u32; 6]) =
        unsafe { std::mem::transmute(ORIG_PUSH_EVENT.load(Ordering::Relaxed)) };
    orig(mgr, channel, ev_ptr);
}

/// Ensures the active female character (Lucia, Mandy, or Vicki) always wears her own
/// skin-tone-matched `SLOT_BODYNIPPLES` piece (`c4a50ff5`, `768f20fb`, or `c4f3abea`), plus
/// Vicki's own stage-look areola/skin overlays (`b6eb5ca8` in slot `0x0458b227` and `ce4dee0e`
/// in slot `0x8f42dc14`, which Vicki's Look 0 omits). The game's own opaque tops/bras
/// automatically cull `BODYNIPPLES`, while sheer/open/underbust pieces (`Vicki's Fishnet Top`,
/// `Black Corset`, `X-Pasties`, `Fishnet Stockings`, or bare-chest mix-and-match combos) always
/// show intact, tone-matched nipples and areolas.
fn ensure_own_nipples(cur: &[WornPiece], steps: &mut Vec<Step>) {
    let who = crate::swap::lucia_plays_as();
    let required: &[(u32, u32)] = match who {
        MANDY_MODEL => {
            crate::swap::load_mandy_nipple_files();
            &[(MANDY_NIPPLES, SLOT_BODYNIPPLES)]
        }
        VICKI_MODEL => {
            crate::swap::load_wardrobe_pack(2);
            &[
                (VICKI_NIPPLES, SLOT_BODYNIPPLES),
                (VICKI_AREOLAS, SLOT_AREOLAS),
                (VICKI_STAGE_SKIN, SLOT_VICKI_STAGE_SKIN),
            ]
        }
        _ => &[(LUCIA_NIPPLES, SLOT_BODYNIPPLES)],
    };
    for &(item, slot) in required {
        if cur.iter().any(|p| p.item == item) || !item_def_exists(item) {
            continue;
        }
        for p in cur {
            if p.slot == slot && p.item != item && !steps.iter().any(|s| !s.add && s.item == p.item) {
                steps.push(Step { item: p.item, variant: p.variant, add: false });
            }
        }
        if !steps.iter().any(|s| s.add && s.item == item) {
            steps.push(Step { item, variant: BASE_VARIANT, add: true });
        }
    }
}

/// Builds the exact clothing-only diff to transition `ped` from its current clothes to `target`
/// (preserving model, head, hair, face, body, skin tone, body shape, and weight, while ensuring
/// the active character's own tone-matched `SLOT_BODYNIPPLES` piece stays intact).
fn build_target_steps(ped: usize, target: &[WornPiece], _topless: bool) -> Vec<Step> {
    let cur = worn(ped);
    let mut steps = Vec::new();
    // 1. Remove currently worn clothing pieces that are not in `target` (matching exact variant).
    for p in &cur {
        if FULL_OUTFIT_STRIP.contains(&p.slot)
            && !target.iter().any(|t| t.item == p.item && t.variant == p.variant)
        {
            steps.push(Step { item: p.item, variant: p.variant, add: false });
        }
    }
    // 2. Add target clothing pieces that are not currently worn (matching exact variant).
    for t in target {
        if FULL_OUTFIT_STRIP.contains(&t.slot)
            && !cur.iter().any(|p| p.item == t.item && p.variant == t.variant)
        {
            steps.push(Step { item: t.item, variant: t.variant, add: true });
        }
    }
    // 3. Ensure tone-matched nipples only when clothing is actually changing (or explicitly topless)
    //    so already-worn opaque tops never re-submit redundant nipple-only requests.
    if !steps.is_empty() || _topless {
        ensure_own_nipples(&cur, &mut steps);
    }
    steps
}

/// Called from `undress_log::lock_seen` on a game script thread. Virtually free when idle.
pub(crate) fn tick() {
    let has_work = HAS_WORK.load(Ordering::Acquire);
    let restore_pending = RESTORE_PENDING.load(Ordering::Acquire);
    if (!has_work && !restore_pending) || IN_TICK.with(|f| f.get()) {
        return;
    }
    let now = ms() as u64;
    let min_interval = if has_work { 20 } else { 350 };
    if now.saturating_sub(LAST_TICK.load(Ordering::Relaxed)) < min_interval {
        return;
    }
    LAST_TICK.store(now, Ordering::Relaxed);
    if !has_work && restore_pending {
        if !player_ped().is_some_and(on_lucias_model) {
            return;
        }
        HAS_WORK.store(true, Ordering::Release);
    }
    IN_TICK.with(|f| f.set(true));
    let b = BASE.load(Ordering::Relaxed);
    // SAFETY: recursive lock/unlock of the game's natives lock (same pattern as `undress::tick`).
    unsafe {
        let lock: extern "win64" fn(usize) = std::mem::transmute(b + RVA_LOCK);
        let unlock: extern "win64" fn(usize) = std::mem::transmute(b + RVA_UNLOCK);
        lock(b + RVA_NATIVES_LOCK);
        work(now);
        unlock(b + RVA_NATIVES_LOCK);
    }
    IN_TICK.with(|f| f.set(false));
}

fn pin_can_be_edited_on_tab(pin: &Pin, tab: NativeTab) -> bool {
    match tab {
        NativeTab::Accessories => pin
            .strip_slots
            .iter()
            .any(|s| ACCESSORY_SLOT_GROUPS.iter().any(|g| g.contains(s))),
        NativeTab::Unknown => false,
        other => pin_conflicts_tab(pin, other),
    }
}

fn pin_has_new_native(pin: &Pin, cur: &[WornPiece]) -> bool {
    cur.iter().any(|w| {
        pin.strip_slots.contains(&w.slot)
            && !pin.pieces.iter().any(|&(item, _, _)| item == w.item)
            && !is_mv_item(w.item)
            && !pin.baseline_native.contains(&w.item)
    })
}

fn build_pin_steps(ped: usize, pins: &[Pin], yield_tab: NativeTab) -> Vec<Step> {
    let cur = worn(ped);
    let mut steps: Vec<Step> = Vec::new();
    for pin in pins {
        // Yield cleanly while browsing a conflicting native wardrobe tab on `preview_ped` (e.g.
        // hovering Denim Shorts in Bottoms while a Bikini Bottom is pinned). Never skip active
        // pins on `player_ped` (`yield_tab == NativeTab::Unknown`) or unrelated tabs — otherwise
        // Lucia's underlying vanilla shorts can wrongly suppress a pinned Mandy/Vicki shorts group.
        if pin_conflicts_tab(pin, yield_tab) {
            continue;
        }
        if yield_tab == NativeTab::Accessories && pin_can_be_edited_on_tab(pin, yield_tab) && pin_has_new_native(pin, &cur) {
            continue;
        }
        // Only apply a pin whose pieces are loaded (avoids retrying unloaded packs).
        if !pin.pieces.iter().all(|&(item, _, _)| item_def_exists(item)) {
            continue;
        }
        for w in &cur {
            if pin.strip_slots.contains(&w.slot)
                && !pin.pieces.iter().any(|&(item, var, _)| item == w.item && var == w.variant)
                && !steps.iter().any(|s| !s.add && s.item == w.item)
            {
                steps.push(Step { item: w.item, variant: w.variant, add: false });
            }
        }
        for &(item, var, _) in &pin.pieces {
            if !cur.iter().any(|w| w.item == item && w.variant == var)
                && !steps.iter().any(|s| s.add && s.item == item)
            {
                steps.push(Step { item, variant: var, add: true });
            }
        }
    }
    if !steps.is_empty() {
        ensure_own_nipples(&cur, &mut steps);
    }
    steps
}

fn work(now: u64) {
    let Some(ped) = player_ped() else {
        HAS_WORK.store(false, Ordering::Relaxed);
        return;
    };
    if !on_lucias_model(ped) {
        let mut st = STATE.lock().unwrap_or_else(|e| e.into_inner());
        st.on_mv_tab = false;
        st.preview_dirty = false;
        st.pending = None;
        st.reapply_pins_at = None;
        st.queue.clear();
        // Keep `st.pins` and `st.restore_needed` / `RESTORE_PENDING` intact so switching from
        // Jason back to Lucia/Mandy/Vicki restores saved outfits immediately.
        HAS_WORK.store(false, Ordering::Relaxed);
        return;
    }

    // 1. Expand pending preview/commit/restore action once required item defs are loaded,
    //    re-apply pinned mix-and-match Mandy/Vicki pieces when native wardrobe tabs rebuild the ped,
    //    and restore persisted pins cleanly after game restart / save load / character swap.
    let mut batches: Vec<(usize, Vec<Step>)> = Vec::new();
    let mut more_work = false;
    let mut save_pins_after: Option<(&'static str, Vec<Pin>)> = None;
    let peds = target_lucia_peds(now);
    {
        let mut st = STATE.lock().unwrap_or_else(|e| e.into_inner());
        // Expire `in_wardrobe` 3.0 s after Exit so delayed wardrobe-close rebuilds still preserve
        // mixed outfits while freeroam/cutscenes remain untouched.
        if st.wardrobe_exit_ms != 0 {
            if now.saturating_sub(st.wardrobe_exit_ms) > 3000 {
                st.in_wardrobe = false;
                st.wardrobe_exit_ms = 0;
                st.reapply_pins_at = None;
                st.restore_needed = false;
                RESTORE_PENDING.store(false, Ordering::Release);
                st.last_restored_ped = ped;
            } else {
                more_work = true;
            }
        }
        if let Some(pending) = st.pending.take() {
            match pending {
                PendingAction::ApplyEntry { idx, target, commit, since_ms, apply_at, mut pack_asked } => {
                    if now < apply_at {
                        st.pending = Some(PendingAction::ApplyEntry {
                            idx,
                            target,
                            commit,
                            since_ms,
                            apply_at,
                            pack_asked,
                        });
                        more_work = true;
                    } else {
                        let entry = &MV_CATALOG[idx];
                        let ready = entry.pieces.iter().all(|&(item, _)| item_def_exists(item));
                        if !ready {
                            if !pack_asked {
                                crate::swap::load_wardrobe_pack(entry.pack);
                                if entry.pack == 3 {
                                    crate::swap::load_wardrobe_pack(2);
                                }
                                pack_asked = true;
                            }
                            if now.saturating_sub(since_ms) < 5000 {
                                st.pending = Some(PendingAction::ApplyEntry {
                                    idx,
                                    target,
                                    commit,
                                    since_ms,
                                    apply_at,
                                    pack_asked,
                                });
                                more_work = true;
                            } else {
                                wlog(format!(
                                    "pack {} still missing defs after 5s for {}; applying available pieces",
                                    entry.pack,
                                    entry.label.to_string_lossy()
                                ));
                                for &p in &peds {
                                    let steps: Vec<Step> = build_target_steps(p, &target, entry.topless)
                                        .into_iter()
                                        .filter(|s| !s.add || item_def_exists(s.item))
                                        .collect();
                                    if !steps.is_empty() {
                                        if !commit {
                                            st.preview_applied = true;
                                        }
                                        st.queue.push_back((p, steps));
                                    }
                                }
                            }
                        } else {
                            for &p in &peds {
                                let steps = build_target_steps(p, &target, entry.topless);
                                if !steps.is_empty() {
                                    if !commit {
                                        st.preview_applied = true;
                                    }
                                    st.queue.push_back((p, steps));
                                }
                            }
                        }
                    }
                }
                PendingAction::RestoreCommitted { not_before_ms } => {
                    if now < not_before_ms {
                        st.pending = Some(PendingAction::RestoreCommitted { not_before_ms });
                        more_work = true;
                    } else {
                        for &p in &peds {
                            let steps = build_target_steps(p, &st.committed_worn, false);
                            if !steps.is_empty() {
                                st.queue.push_back((p, steps));
                            }
                        }
                    }
                }
                PendingAction::ApplySalvage { target, topless, not_before_ms } => {
                    if now < not_before_ms {
                        st.pending = Some(PendingAction::ApplySalvage { target, topless, not_before_ms });
                        more_work = true;
                    } else {
                        for &p in &peds {
                            let steps: Vec<Step> = build_target_steps(p, &target, topless)
                                .into_iter()
                                .filter(|s| !s.add || item_def_exists(s.item))
                                .collect();
                            if !steps.is_empty() {
                                st.queue.push_back((p, steps));
                            }
                        }
                    }
                }
            }
        }

        // Keep our active "Mandy and Vicki" preview/commit locked on both peds if the game's
        // wardrobe script overwrites `preview_ped` with the synthetic node's borrowed `ItemRef`.
        if st.in_wardrobe && st.on_mv_tab {
            if let Some(at) = st.reapply_mv_at {
                if now >= at && now.saturating_sub(st.last_reapply_ms) >= 90 {
                    st.reapply_mv_at = None;
                    st.reapply_mv_budget = st.reapply_mv_budget.saturating_sub(1);
                    if let Some((idx, target, _commit)) = st.active_mv.clone() {
                        let entry = &MV_CATALOG[idx];
                        let mut queued_any = false;
                        for &p in &peds {
                            let steps: Vec<Step> = build_target_steps(p, &target, entry.topless)
                                .into_iter()
                                .filter(|s| !s.add || item_def_exists(s.item))
                                .collect();
                            if !steps.is_empty() {
                                st.queue.push_back((p, steps));
                                queued_any = true;
                            }
                        }
                        if queued_any {
                            st.last_reapply_ms = now;
                        }
                    }
                } else {
                    more_work = true;
                }
            }
        }

        // Seamless mix-and-match: while browsing/equipping in native wardrobe tabs, keep pinned
        // Mandy/Vicki pieces on top of any non-conflicting native clothes, and unpin cleanly ONLY
        // if the player commits a new native piece in a slot that belongs to the active native tab.
        if st.in_wardrobe && !st.on_mv_tab && !st.pins.is_empty() {
            if let Some(at) = st.reapply_pins_at {
                if now >= at && now.saturating_sub(st.last_reapply_ms) >= 90 {
                    st.reapply_pins_at = None;
                    let p_cur = worn(ped);
                    let edit_tab = st.cur_native_tab;
                    let before = st.pins.len();
                    st.pins.retain(|pin| !(pin_can_be_edited_on_tab(pin, edit_tab) && pin_has_new_native(pin, &p_cur)));
                    if st.pins.len() != before {
                        wlog(format!(
                            "unpinned {} group(s) on {edit_tab:?}: player committed new native piece(s)",
                            before - st.pins.len()
                        ));
                        save_pins_after = Some((active_female_key(), st.pins.clone()));
                    }
                    update_native_baseline(&mut st, &p_cur);
                    if !st.pins.is_empty() {
                        let pins_snapshot = st.pins.clone();
                        // Only yield conflicting pins on `preview_ped` while inside a native
                        // subcategory item list (`!tab_bar_visible`) or actively hovering a native
                        // item — never on initial wardrobe open (`idx=0 Outfits, vis=1`) so the
                        // player's committed Mandy/Vicki outfit stays visible immediately!
                        let actively_browsing_native = !st.tab_bar_visible
                            || (st.native_hover_ms != 0 && now.saturating_sub(st.native_hover_ms) <= 1500);
                        let preview_yield_tab = if st.wardrobe_exit_ms == 0 && actively_browsing_native {
                            st.cur_native_tab
                        } else {
                            NativeTab::Unknown
                        };
                        let mut queued_any = false;
                        for &p in &peds {
                            let yield_tab = if p == ped { NativeTab::Unknown } else { preview_yield_tab };
                            let steps = build_pin_steps(p, &pins_snapshot, yield_tab);
                            if !steps.is_empty() {
                                st.queue.push_back((p, steps));
                                queued_any = true;
                            }
                        }
                        if queued_any {
                            st.last_reapply_ms = now;
                        }
                    }
                } else {
                    more_work = true;
                }
            }
        }

        // Session-start / save-load / character-swap restore: once the game finishes dressing
        // Lucia/Mandy/Vicki and the needed Mandy/Vicki clothing packs have streamed into the item
        // store, atomically re-apply persisted pins on top of the loaded vanilla clothes.
        if !st.in_wardrobe && st.restore_needed && !st.pins.is_empty() {
            let due = st.reapply_pins_at.unwrap_or(now);
            if now >= due && now.saturating_sub(st.last_reapply_ms) >= 200 {
                let p_cur = worn(ped);
                if p_cur.is_empty() {
                    // Wait for the game to finish putting the initial outfit on the ped.
                    st.reapply_pins_at = Some(now.saturating_add(300));
                    more_work = true;
                } else {
                    let all_ready = st
                        .pins
                        .iter()
                        .all(|pin| pin.pieces.iter().all(|&(item, _, _)| item_def_exists(item)));
                    let elapsed = now.saturating_sub(st.restore_since_ms);
                    if !all_ready && elapsed < 15_000 {
                        if !st.restore_pack_asked || elapsed % 2000 < 350 {
                            request_packs_for_pins(&st.pins);
                            st.restore_pack_asked = true;
                        }
                        st.reapply_pins_at = Some(now.saturating_add(300));
                        more_work = true;
                    } else {
                        st.reapply_pins_at = None;
                        update_native_baseline(&mut st, &p_cur);
                        let steps = build_pin_steps(ped, &st.pins, NativeTab::Unknown);
                        if !steps.is_empty() && st.restore_attempts < 6 {
                            st.restore_attempts += 1;
                            st.last_reapply_ms = now;
                            st.queue.push_back((ped, steps));
                            // Schedule one follow-up verification in case a late post-spawn
                            // `APPLY_OUTFIT` overwrote our first pass.
                            st.reapply_pins_at = Some(now.saturating_add(950));
                            more_work = true;
                            wlog(format!(
                                "restoring saved pins onto ped={ped:#x} (attempt {}/6, all_ready={all_ready})",
                                st.restore_attempts
                            ));
                        } else {
                            // Either all pinned pieces are already worn cleanly or we hit the retry cap.
                            st.restore_needed = false;
                            st.last_restored_ped = ped;
                            RESTORE_PENDING.store(false, Ordering::Release);
                            wlog(format!(
                                "saved pins restore complete on ped={ped:#x} (attempts={}, all_ready={all_ready})",
                                st.restore_attempts
                            ));
                        }
                    }
                }
            } else {
                more_work = true;
            }
        } else if !st.in_wardrobe && st.restore_needed && st.pins.is_empty() {
            st.restore_needed = false;
            RESTORE_PENDING.store(false, Ordering::Release);
        }

        // 2. Submit all queued per-ped atomic clothing requests (70 ms cooldown so rapid scrolling coalesces).
        if !st.queue.is_empty() && now.saturating_sub(LAST_BURST.load(Ordering::Relaxed)) >= 70 {
            LAST_BURST.store(now, Ordering::Relaxed);
            batches.extend(st.queue.drain(..));
        }
        more_work |= !st.queue.is_empty()
            || st.pending.is_some()
            || st.reapply_pins_at.is_some()
            || st.reapply_mv_at.is_some()
            || (st.restore_needed && !st.in_wardrobe);
    }

    if let Some((who, pins)) = save_pins_after {
        save_pins_to_disk(who, &pins);
    }

    if !batches.is_empty() {
        IN_APPLY.store(true, Ordering::Relaxed);
        let mut ped_busy = false;
        for (p, to_run) in batches {
            let rm = to_run.iter().filter(|s| !s.add).count();
            let add = to_run.iter().filter(|s| s.add).count();
            let res = put_pieces_atomic(p, &to_run);
            wlog(format!(
                "apply ped={p:#x} (is_player={}, total_peds={}) rm={rm} add={add} atomic={res:?}",
                p == ped,
                peds.len()
            ));
            if let Err(code) = res {
                if code == 4 {
                    // `use_req == 0` (direct synchronous mode): safe to apply each step directly.
                    for step in to_run {
                        put_piece(p, step.item, step.variant, step.add);
                    }
                } else if code == 3 && p == ped {
                    // Ped flags bit 7 is set (hidden/busy during fade-in): retry cleanly if restoring.
                    ped_busy = true;
                }
            }
        }
        IN_APPLY.store(false, Ordering::Relaxed);
        if let Ok(mut st) = STATE.try_lock() {
            let done_now = ms() as u64;
            st.last_apply_done_ms = done_now;
            if ped_busy && st.restore_needed {
                st.restore_attempts = st.restore_attempts.saturating_sub(1);
                st.reapply_pins_at = Some(done_now.saturating_add(450));
                more_work = true;
            }
        }
    }

    if !more_work {
        HAS_WORK.store(false, Ordering::Release);
    }
}

/// Computes the expected worn list after `entry` finishes applying, so subsequent previews and
/// back-outs restore to this newly committed look even if the user immediately scrolls again.
fn predicted_worn(cur: &[WornPiece], entry: &Entry) -> Vec<WornPiece> {
    let mut out: Vec<WornPiece> = cur
        .iter()
        .copied()
        .filter(|p| !entry.strip_slots.contains(&p.slot) || entry.pieces.iter().any(|&(item, _)| item == p.item))
        .collect();
    for &(item, slot) in entry.pieces {
        if !out.iter().any(|p| p.item == item) {
            out.push(WornPiece { item, variant: BASE_VARIANT, slot });
        }
    }
    out
}

pub fn install(base: usize) {
    BASE.store(base, Ordering::Release);
    // Verify put_piece entry bytes before placing hooks (safety against wrong game build).
    let put_ok = unsafe { std::slice::from_raw_parts((base + RVA_PUT_PIECE) as *const u8, PUT_PIECE_ENTRY.len()) == PUT_PIECE_ENTRY };
    if !put_ok {
        tracing::warn!("wardrobe: game build differs at put_piece: mod left off");
        return;
    }

    // Register custom localized labels for the tab and all 30 entries.
    bbc_mods::pause_entries::set_label(TXT_TAB_MV, Some(c"Mandy and Vicki"));
    for (i, entry) in MV_CATALOG.iter().enumerate() {
        bbc_mods::pause_entries::set_label(TXT_ITEM_BASE + i as u32, Some(entry.label));
    }

    // SAFETY: entry bytes are checked by `detour`; runs once before the title starts.
    if let Err(e) = bbc_mods::host::detour_rip(
        base + RVA_CAT_SUBCATS,
        SUBCATS_ENTRY,
        &[],
        hook_cat_subcats as *const () as usize,
        &ORIG_SUBCATS,
    ) {
        tracing::warn!("wardrobe: subcats hook NOT placed: {e}");
        return;
    }
    if let Err(e) = bbc_mods::host::detour_rip(
        base + RVA_UI_PUSH_EVENT,
        PUSH_EVENT_ENTRY,
        &[],
        hook_ui_push_event as *const () as usize,
        &ORIG_PUSH_EVENT,
    ) {
        tracing::warn!("wardrobe: push_event hook NOT placed: {e}");
        return;
    }
    bbc_mods::switches::register(bbc_mods::switches::Switch {
        group: "Undress",
        key: "wardrobe.mv_tab",
        label: "Mandy & Vicki Wardrobe Tab",
        help: "Adds a 'Mandy and Vicki' mix-and-match tab with 33 outfits & pieces to Lucia/Mandy/Vicki's safehouse wardrobe.",
        get: || MV_TAB_ON.load(Ordering::Relaxed),
        set: |on| {
            MV_TAB_ON.store(on, Ordering::Relaxed);
            if !on {
                leave_mv_tab(false, "wardrobe tab disabled");
            }
        },
    });
    tracing::info!("wardrobe: installed ('Mandy and Vicki' safehouse tab, {} entries)", MV_CATALOG.len());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pins_ini_roundtrip_preserves_other_characters() {
        let mandy_pins = vec![
            Pin {
                pieces: vec![(0xf7b4_7268, BASE_VARIANT, SLOT_SHORTS), (0xe043_fc8f, BASE_VARIANT, SLOT_UNDIES)],
                strip_slots: UNDIES_PIECE_STRIP,
                baseline_native: Vec::new(),
                topless: false,
            },
            Pin {
                pieces: vec![(0xbcb9_eef9, BASE_VARIANT, SLOT_NECKLACES)],
                strip_slots: &[SLOT_NECKLACES],
                baseline_native: Vec::new(),
                topless: false,
            },
        ];
        let vicki_pins = vec![Pin {
            pieces: vec![(0x8927_e475, BASE_VARIANT, SLOT_SHORTS)],
            strip_slots: SHORTS_PIECE_STRIP,
            baseline_native: Vec::new(),
            topless: false,
        }];

        let text1 = rewrite_pins_ini("", "mandy", &mandy_pins);
        let text2 = rewrite_pins_ini(&text1, "vicki", &vicki_pins);

        let parsed_mandy = parse_pins_ini(&text2, "mandy");
        let parsed_vicki = parse_pins_ini(&text2, "vicki");
        assert_eq!(parsed_mandy.len(), 2);
        assert_eq!(parsed_mandy[0].pieces, mandy_pins[0].pieces);
        assert_eq!(parsed_mandy[0].strip_slots, UNDIES_PIECE_STRIP);
        assert_eq!(parsed_mandy[1].pieces, mandy_pins[1].pieces);
        assert_eq!(parsed_mandy[1].strip_slots, &[SLOT_NECKLACES]);
        assert_eq!(parsed_vicki.len(), 1);
        assert_eq!(parsed_vicki[0].pieces, vicki_pins[0].pieces);
        assert_eq!(parsed_vicki[0].strip_slots, SHORTS_PIECE_STRIP);

        // Clearing Mandy must keep Vicki intact.
        let text3 = rewrite_pins_ini(&text2, "mandy", &[]);
        assert!(parse_pins_ini(&text3, "mandy").is_empty());
        assert_eq!(parse_pins_ini(&text3, "vicki").len(), 1);
    }

    #[test]
    fn vanilla_top_commit_never_unpins_mandy_shorts() {
        let shorts_pin = Pin {
            pieces: vec![(0xf7b4_7268, BASE_VARIANT, SLOT_SHORTS)],
            strip_slots: UNDIES_PIECE_STRIP,
            baseline_native: Vec::new(), // empty when starting from Mandy/Vicki!
            topless: false,
        };
        let top_pin = Pin {
            pieces: vec![(0x00f9_06ae, BASE_VARIANT, SLOT_TANKTOPS)],
            strip_slots: BRA_PIECE_STRIP,
            baseline_native: Vec::new(),
            topless: false,
        };
        // Game rebuilds ped after selecting a vanilla top: new vanilla top + Lucia's vanilla shorts.
        let p_cur = vec![
            WornPiece { item: 0x1111_2222, variant: BASE_VARIANT, slot: SLOT_TANKTOPS },
            WornPiece { item: 0x3333_4444, variant: BASE_VARIANT, slot: SLOT_SHORTS },
        ];
        // On NativeTab::Tops, only the Top pin should be unpinned — Shorts pin MUST stay!
        assert!(pin_can_be_edited_on_tab(&top_pin, NativeTab::Tops) && pin_has_new_native(&top_pin, &p_cur));
        assert!(!(pin_can_be_edited_on_tab(&shorts_pin, NativeTab::Tops) && pin_has_new_native(&shorts_pin, &p_cur)));
        // On NativeTab::Bottoms, selecting vanilla shorts DOES unpin the Shorts pin.
        assert!(pin_can_be_edited_on_tab(&shorts_pin, NativeTab::Bottoms) && pin_has_new_native(&shorts_pin, &p_cur));
    }
}
