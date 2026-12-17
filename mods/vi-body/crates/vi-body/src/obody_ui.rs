//! 100% native in-game Floating Scrollable OBody Preset Window (`generic_dynamic_list`, `0x2848_F83F`).
//!
//! Uses Rockstar's own `MV_Generic_Dynamic_List_Host` (`MENU_BLADE` floating translucent side window)
//! + `generic_dynamic_list_main` (`SV_List` + `SBAR_ScrollBar` + `TXT_ItemCount_X / Y`,
//! `InputContextType = GENERIC_MENU` — full Keyboard, Mouse, Xbox & PlayStation DualSense support)
//! while keeping the targeted NPC 100% live and unobstructed in 3D right in front of you!
//!
//! Pure-C++ `UIDataModel` root (`UiGenericDynamicListDataProvider`, `CS_JOAAT = 0xCE99_55A1`):
//! - `_dynamicList` (`0xCD7E_2852`): `rage::fwuiDynamicList` populated with up to 96 `list_item_value` rows.
//! - Scrolling / hovering (`EV_ITEM_FOCUSED`) ONLY moves the highlight — it NEVER changes the ped's body.
//! - Selecting (`A` / `Enter` / `Click`) a preset or `Vanilla Stock` applies & saves it immediately while
//!   keeping OBody open (matching Wardrobe Body Studio) so you can try multiple presets or use
//!   `Save New Preset (Type Name)`.
//! - Backing out (`B` / `Esc` / `O`) closes the blade cleanly while keeping the selected body.

use std::cell::UnsafeCell;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU32, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Mutex, OnceLock};

use body_core::{BodyGender, BodyPreset};
use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleA, GetProcAddress};
use windows_sys::Win32::System::Threading::GetCurrentProcessId;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, VK_BACK, VK_ESCAPE, VK_OEM_MINUS, VK_RETURN, VK_SHIFT, VK_SPACE,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};

use crate::detour;
use crate::morphs;
use crate::obody_target::{self, TargetedPed};
use crate::rva::{
    self, CELLPHONE_APP_HASH, ENTRY_AI_TASK_UPDATE, GENERIC_DYNAMIC_LIST_APP_HASH, MAP_APP_HASH,
    PAUSE_MENU_APP_HASH, RVA_AI_TASK_UPDATE, RVA_CREATE_PAR_DATAMODEL_NODE, RVA_DYNAMIC_LIST_CTOR,
    RVA_DYNAMIC_LIST_GET_PAR_STRUCT, RVA_DYNAMIC_LIST_GET_SLOT, RVA_DYNAMIC_LIST_RESIZE,
    RVA_DYNAMIC_LIST_SET_ELEMENT, RVA_DYNAMIC_LIST_VTABLE, RVA_PAR_ATTR_BINDING_RW,
    RVA_PAR_ATTR_BINDING_RW_VTABLE, RVA_PAR_DATAMODEL_BIND, RVA_PAR_MANAGER_PTR,
    RVA_PAR_REGISTER_STATIC, RVA_PURECALL_STUB, RVA_UI_DATAMODEL_BUILD_PATH,
    RVA_UI_DATAMODEL_MGR_PTR, RVA_UI_DATAMODEL_NOTIFY_PROP, RVA_UI_DATAMODEL_REGISTER_ROOT,
    SHOP_MENU_APP_HASH, base, is_valid_ptr, rd,
};
use crate::state;
use crate::wardrobe_studio;

// =================================================================================================
// Verified Case-Sensitive & Case-Insensitive JOAAT Hashes (`data.rpf` `0x11deb000..0x11ded000`)
// =================================================================================================

const fn cs_joaat(s: &[u8]) -> u32 {
    let mut h = 0u32;
    let mut i = 0;
    while i < s.len() {
        h = h.wrapping_add(s[i] as u32);
        h = h.wrapping_add(h << 10);
        h ^= h >> 6;
        i += 1;
    }
    h = h.wrapping_add(h << 3);
    h ^= h >> 11;
    h.wrapping_add(h << 15)
}

const MAX_OBODY_ROWS: usize = 96;
const ROOT_MEMBER_COUNT: usize = 1 + MAX_OBODY_ROWS;

/// Root DataModel name (`CS_JOAAT("UiGenericDynamicListDataProvider") = 0xCE99_55A1`).
const HASH_ROOT_GDL: u32 = cs_joaat(b"UiGenericDynamicListDataProvider");
const HASH_STRUCT_ITEM: u32 = cs_joaat(b"ViObodyListItemData");
/// Root `_dynamicList` field (`CS_JOAAT("_dynamicList") = 0xCD7E_2852`).
const HASH_DYNAMIC_LIST: u32 = cs_joaat(b"_dynamicList");

/// Verified `generic_dynamic_list/controls/list_item_value` (`data.rpf@0x11deb000`) member hashes:
const HASH_ITEM_UNIQUE_ID: u32 = cs_joaat(b"_uniqueId"); // 0xD9C6_9813
const HASH_ITEM_LABEL_TEXT: u32 = cs_joaat(b"_labelText"); // 0x1B48_D98B
const HASH_ITEM_VALUE_TEXT: u32 = cs_joaat(b"_valueText"); // 0xD0F8_EA4D
const HASH_ITEM_ENABLED: u32 = cs_joaat(b"_enabled"); // 0x9862_7A91
const HASH_ITEM_VISIBLE: u32 = cs_joaat(b"_visible"); // 0x1610_352B
const HASH_ITEM_SELECTABLE: u32 = cs_joaat(b"_selectable"); // 0x3344_70BC
const HASH_ITEM_IS_VALUE_VISIBLE: u32 = cs_joaat(b"_isValueVisible"); // 0x775E_D285

const fn build_row_field_hashes() -> [u32; MAX_OBODY_ROWS] {
    let mut out = [0u32; MAX_OBODY_ROWS];
    let mut i = 0;
    while i < MAX_OBODY_ROWS {
        let d0 = b'0' + ((i / 10) as u8);
        let d1 = b'0' + ((i % 10) as u8);
        let name = [b'_', b'r', d0, d1];
        out[i] = cs_joaat(&name);
        i += 1;
    }
    out
}

const HASH_ROW_FIELDS: [u32; MAX_OBODY_ROWS] = build_row_field_hashes();

/// Unique `_uniqueId` range (`"OBD\0" | row_idx`) echoed back in `EV_ITEM_FOCUSED` / `HashParameter`.
const OBODY_UID_BASE: u32 = 0x4F42_4400;

/// Disjoint local text label hashes inside `wardrobe_studio`'s `0xBEBE_9000..=0xBEBE_97FF` table
/// (completely disjoint from VISF Pester's `0xBEBE_6000..=0xBEBE_64FF` phone app labels!):
/// - `0xBEBE_9100..0xBEBE_915F`: row label ping-pong A (96 slots)
/// - `0xBEBE_9160..0xBEBE_91BF`: row label ping-pong B (96 slots)
/// - `0xBEBE_91C0..0xBEBE_921F`: row value ping-pong A (96 slots)
/// - `0xBEBE_9220..0xBEBE_927F`: row value ping-pong B (96 slots)
const TXT_LBL_A: u32 = 0xBEBE_9100;
const TXT_LBL_B: u32 = 0xBEBE_9160;
const TXT_VAL_A: u32 = 0xBEBE_91C0;
const TXT_VAL_B: u32 = 0xBEBE_9220;

// `GENERIC_DYNAMIC_LIST` (`0x2848_F83F`) event hashes (`data.rpf@0x11deb000` & `0x11ded000`)
const EV_TYPE_ITEM_FOCUSED: u32 = 0x9847_50E7;
const EV_TYPE_ITEM_SELECTED: u32 = 0xB841_988C;
const EV_SCREEN_HOTKEY: u32 = 0x7344_6E9B;
const EV_HOTKEY_ACTION: u32 = 0x3710_4AFD;
const EV_GENERIC_ACTION: u32 = 0x4A86_5EDE;
const EV_ITEM_SELECTED_CS: u32 = 0x03B9_C2EB; // CS_JOAAT("ITEM_SELECTED")
const EV_ACCEPT_CI: u32 = 0x5DAF_DC72; // CI_JOAAT("accept")
const EV_ACCEPT_CS: u32 = 0xA67A_ED64; // CS_JOAAT("ACCEPT")
const EV_SELECT_CI: u32 = 0x4502_1B6F; // CI_JOAAT("select")
const EV_SELECT_CS: u32 = 0x8DCB_DF5D; // CS_JOAAT("SELECT")
const HK_SELECT_LO: u32 = 0xAE6E_6837;
const HK_SELECT_KEPT: u32 = 0x8D53_25BC;
const EV_BACK_CS: u32 = 0x8722_776A; // CS_JOAAT("Back")
const EV_BACK_CI: u32 = 0x3741_8674; // CI_JOAAT("back")
const EV_EXIT_CI: u32 = 0x728E_4B44; // CI_JOAAT("exit")
const EV_EXIT_CS: u32 = 0xBF6F_79CF; // CS_JOAAT("EXIT")
const TRANS_BACK: u32 = 0x3741_8674; // LinkMap key `back` -> `exit`

// `rage::parStructure` constants (verified in `fappages.rs` & `game_scarlett_master.exe` 1.0.2.1)
const PAR_TYPE_BOOL: u8 = 0x00;
const PAR_TYPE_STRING: u8 = 0x0B;
const PAR_TYPE_STRUCT: u8 = 0x0C;
const PAR_STR_SUBTYPE_HASH32: u8 = 0x07;
const PAR_STRUCT_SUBTYPE_EMBEDDED: u8 = 0x00;

// =================================================================================================
// `rage::parStructure` & `rage::fwuiDynamicList` ABI (Byte-Exact Match to `fappages.rs`)
// =================================================================================================

#[repr(C, packed)]
#[derive(Copy, Clone)]
struct ParMemberSimpleData {
    extra_attributes: u64,
    extra_data: u64,
    offset: u64,
    name_hash: u32,
    par_type: u8,
    par_subtype: u8,
    flags: u16,
    visit_flags: u16,
    extra_flags: u16,
    init_value: f64,
}

impl ParMemberSimpleData {
    const fn new(name_hash: u32, par_type: u8, init_value: f64) -> Self {
        Self {
            extra_attributes: 0,
            extra_data: 0,
            offset: 0,
            name_hash,
            par_type,
            par_subtype: 0,
            flags: 0x0001,
            visit_flags: 0xFFFF,
            extra_flags: 0,
            init_value,
        }
    }
}

#[repr(C, packed)]
#[derive(Copy, Clone)]
struct ParMemberStringData {
    extra_attributes: u64,
    extra_data: u64,
    offset: u64,
    name_hash: u32,
    par_type: u8,
    par_subtype: u8,
    flags: u16,
    visit_flags: u16,
    extra_flags: u16,
    max_len: u32,
}

impl ParMemberStringData {
    const fn new(name_hash: u32, par_subtype: u8, extra_flags: u16) -> Self {
        Self {
            extra_attributes: 0,
            extra_data: 0,
            offset: 0,
            name_hash,
            par_type: PAR_TYPE_STRING,
            par_subtype,
            flags: 0x0001,
            visit_flags: 0xFFFF,
            extra_flags,
            max_len: 0,
        }
    }
}

#[repr(C, packed)]
#[derive(Copy, Clone)]
struct ParMemberStructData {
    extra_attributes: u64,
    extra_data: u64,
    offset: u64,
    name_hash: u32,
    par_type: u8,
    par_subtype: u8,
    flags: u16,
    visit_flags: u16,
    extra_flags: u16,
    structure_ptr: u64,
    _reserved: [u8; 20],
}

impl ParMemberStructData {
    const fn new_embedded(name_hash: u32) -> Self {
        Self {
            extra_attributes: 0,
            extra_data: 0,
            offset: 0,
            name_hash,
            par_type: PAR_TYPE_STRUCT,
            par_subtype: PAR_STRUCT_SUBTYPE_EMBEDDED,
            flags: 0x0001,
            visit_flags: 0xFFFF,
            extra_flags: 0,
            structure_ptr: 0,
            _reserved: [0u8; 20],
        }
    }
}

#[repr(C, packed)]
struct ParStructureStaticData<const N: usize> {
    par_struct: usize,
    blob_ptr: usize,
    struct_name_hash: u32,
    struct_size: u32,
    flags: u16,
    member_offsets: [u32; N],
}

#[repr(C, align(8))]
struct DynamicListStorage {
    raw: [u8; 0x138],
}

#[repr(C, align(8))]
struct UiDataModelPathBuf {
    span_ptr: usize,
    span_len: usize,
    hashes: [u32; 48],
    count: i32,
    _pad: i32,
}

impl UiDataModelPathBuf {
    fn pair(h0: u32, h1: u32) -> Self {
        let mut hashes = [0u32; 48];
        hashes[0] = h0;
        hashes[1] = h1;
        Self {
            span_ptr: 0,
            span_len: 2,
            hashes,
            count: 2,
            _pad: 0,
        }
    }

    #[inline]
    fn fix_span_ptr(&mut self) {
        self.span_ptr = self.hashes.as_ptr() as usize;
    }
}

#[repr(C)]
#[derive(Copy, Clone, Default)]
struct SharedPtr16 {
    ptr: usize,
    ctrl: usize,
}

struct SyncCell<T>(UnsafeCell<T>);
unsafe impl<T> Sync for SyncCell<T> {}
impl<T> SyncCell<T> {
    const fn new(v: T) -> Self {
        Self(UnsafeCell::new(v))
    }
    #[inline]
    fn get(&self) -> *mut T {
        self.0.get()
    }
}

#[repr(C, align(8))]
#[derive(Copy, Clone)]
struct ObodyListItemData {
    unique_id: u32,
    label_text: u32,
    value_text: u32,
    enabled: u8,
    visible: u8,
    selectable: u8,
    is_value_visible: u8,
}

#[repr(C, align(8))]
struct ObodyRootData {
    dynamic_list: DynamicListStorage,
    items: [ObodyListItemData; MAX_OBODY_ROWS],
}

#[repr(C, packed)]
struct ObodyItemBlob {
    blob_flags: u8,
    member_count: u16,
    rel_offsets: [u16; 7],
    m_unique_id: ParMemberStringData,
    m_label_text: ParMemberStringData,
    m_value_text: ParMemberStringData,
    m_enabled: ParMemberSimpleData,
    m_visible: ParMemberSimpleData,
    m_selectable: ParMemberSimpleData,
    m_is_value_visible: ParMemberSimpleData,
}

impl ObodyItemBlob {
    const fn new() -> Self {
        Self {
            blob_flags: 0,
            member_count: 7,
            rel_offsets: [
                core::mem::offset_of!(Self, m_unique_id) as u16,
                core::mem::offset_of!(Self, m_label_text) as u16,
                core::mem::offset_of!(Self, m_value_text) as u16,
                core::mem::offset_of!(Self, m_enabled) as u16,
                core::mem::offset_of!(Self, m_visible) as u16,
                core::mem::offset_of!(Self, m_selectable) as u16,
                core::mem::offset_of!(Self, m_is_value_visible) as u16,
            ],
            m_unique_id: ParMemberStringData::new(HASH_ITEM_UNIQUE_ID, PAR_STR_SUBTYPE_HASH32, 0x0000),
            m_label_text: ParMemberStringData::new(HASH_ITEM_LABEL_TEXT, PAR_STR_SUBTYPE_HASH32, 0x0000),
            m_value_text: ParMemberStringData::new(HASH_ITEM_VALUE_TEXT, PAR_STR_SUBTYPE_HASH32, 0x0000),
            m_enabled: ParMemberSimpleData::new(HASH_ITEM_ENABLED, PAR_TYPE_BOOL, 1.0),
            m_visible: ParMemberSimpleData::new(HASH_ITEM_VISIBLE, PAR_TYPE_BOOL, 1.0),
            m_selectable: ParMemberSimpleData::new(HASH_ITEM_SELECTABLE, PAR_TYPE_BOOL, 1.0),
            m_is_value_visible: ParMemberSimpleData::new(HASH_ITEM_IS_VALUE_VISIBLE, PAR_TYPE_BOOL, 1.0),
        }
    }
}

#[repr(C, packed)]
struct ObodyRootBlob {
    blob_flags: u8,
    member_count: u16,
    rel_offsets: [u16; ROOT_MEMBER_COUNT],
    m_dynamic_list: ParMemberStructData,
    m_rows: [ParMemberStructData; MAX_OBODY_ROWS],
}

impl ObodyRootBlob {
    const fn new() -> Self {
        let mut rel_offsets = [0u16; ROOT_MEMBER_COUNT];
        let base_list = core::mem::offset_of!(Self, m_dynamic_list);
        let base_rows = core::mem::offset_of!(Self, m_rows);
        let stride = core::mem::size_of::<ParMemberStructData>();
        rel_offsets[0] = base_list as u16;
        let mut i = 0;
        while i < MAX_OBODY_ROWS {
            rel_offsets[1 + i] = (base_rows + i * stride) as u16;
            i += 1;
        }
        let mut m_rows = [ParMemberStructData::new_embedded(0); MAX_OBODY_ROWS];
        let mut j = 0;
        while j < MAX_OBODY_ROWS {
            m_rows[j] = ParMemberStructData::new_embedded(HASH_ROW_FIELDS[j]);
            j += 1;
        }
        Self {
            blob_flags: 0,
            member_count: ROOT_MEMBER_COUNT as u16,
            rel_offsets,
            m_dynamic_list: ParMemberStructData::new_embedded(HASH_DYNAMIC_LIST),
            m_rows,
        }
    }
}

const fn build_root_member_offsets() -> [u32; ROOT_MEMBER_COUNT] {
    let mut offs = [0u32; ROOT_MEMBER_COUNT];
    offs[0] = core::mem::offset_of!(ObodyRootData, dynamic_list) as u32;
    let items_base = core::mem::offset_of!(ObodyRootData, items);
    let stride = core::mem::size_of::<ObodyListItemData>();
    let mut i = 0;
    while i < MAX_OBODY_ROWS {
        offs[1 + i] = (items_base + i * stride) as u32;
        i += 1;
    }
    offs
}

const fn init_items() -> [ObodyListItemData; MAX_OBODY_ROWS] {
    let mut out = [ObodyListItemData {
        unique_id: 0,
        label_text: 0,
        value_text: 0,
        enabled: 1,
        visible: 1,
        selectable: 1,
        is_value_visible: 1,
    }; MAX_OBODY_ROWS];
    let mut i = 0;
    while i < MAX_OBODY_ROWS {
        out[i].unique_id = OBODY_UID_BASE + i as u32;
        out[i].label_text = TXT_LBL_A + i as u32;
        out[i].value_text = TXT_VAL_A + i as u32;
        i += 1;
    }
    out
}

const _: () = {
    assert!(core::mem::size_of::<ParMemberSimpleData>() == 44);
    assert!(core::mem::size_of::<ParMemberStringData>() == 40);
    assert!(core::mem::size_of::<ParMemberStructData>() == 64);
    assert!(core::mem::size_of::<DynamicListStorage>() == 0x138);
    assert!(core::mem::size_of::<ObodyListItemData>() == 16);
    assert!(core::mem::offset_of!(UiDataModelPathBuf, hashes) == 0x10);
    assert!(core::mem::offset_of!(UiDataModelPathBuf, count) == 0xD0);
    assert!(HASH_ROOT_GDL == 0xCE99_55A1);
    assert!(HASH_DYNAMIC_LIST == 0xCD7E_2852);
    assert!(HASH_ITEM_UNIQUE_ID == 0xD9C6_9813);
    assert!(HASH_ITEM_LABEL_TEXT == 0x1B48_D98B);
    assert!(HASH_ITEM_VALUE_TEXT == 0xD0F8_EA4D);
    assert!(HASH_ITEM_ENABLED == 0x9862_7A91);
    assert!(HASH_ITEM_VISIBLE == 0x1610_352B);
    assert!(HASH_ITEM_SELECTABLE == 0x3344_70BC);
    assert!(HASH_ITEM_IS_VALUE_VISIBLE == 0x775E_D285);
};

static ROOT_DATA: SyncCell<ObodyRootData> = SyncCell::new(ObodyRootData {
    dynamic_list: DynamicListStorage { raw: [0u8; 0x138] },
    items: init_items(),
});
static DYNAMIC_LIST_VTABLE_CLONE: SyncCell<[usize; 24]> = SyncCell::new([0usize; 24]);
static ITEM_BLOB: SyncCell<ObodyItemBlob> = SyncCell::new(ObodyItemBlob::new());
static ROOT_BLOB: SyncCell<ObodyRootBlob> = SyncCell::new(ObodyRootBlob::new());
static ITEM_STATIC: SyncCell<ParStructureStaticData<7>> = SyncCell::new(ParStructureStaticData {
    par_struct: 0,
    blob_ptr: 0,
    struct_name_hash: HASH_STRUCT_ITEM,
    struct_size: core::mem::size_of::<ObodyListItemData>() as u32,
    flags: 0x0180,
    member_offsets: [
        core::mem::offset_of!(ObodyListItemData, unique_id) as u32,
        core::mem::offset_of!(ObodyListItemData, label_text) as u32,
        core::mem::offset_of!(ObodyListItemData, value_text) as u32,
        core::mem::offset_of!(ObodyListItemData, enabled) as u32,
        core::mem::offset_of!(ObodyListItemData, visible) as u32,
        core::mem::offset_of!(ObodyListItemData, selectable) as u32,
        core::mem::offset_of!(ObodyListItemData, is_value_visible) as u32,
    ],
});
static ROOT_STATIC: SyncCell<ParStructureStaticData<ROOT_MEMBER_COUNT>> =
    SyncCell::new(ParStructureStaticData {
        par_struct: 0,
        blob_ptr: 0,
        struct_name_hash: HASH_ROOT_GDL,
        struct_size: core::mem::size_of::<ObodyRootData>() as u32,
        flags: 0x0180,
        member_offsets: build_root_member_offsets(),
    });
static OWN_ROOT_SP: SyncCell<SharedPtr16> = SyncCell::new(SharedPtr16 { ptr: 0, ctrl: 0 });

// =================================================================================================
// Runtime State, Session & Event Queue
// =================================================================================================

#[derive(Clone, Debug, PartialEq, Eq)]
enum RowKind {
    Header,
    SaveAsNewPreset,
    RandomPreset,
    ToggleNaked,
    SwitchTarget,
    VanillaStock,
    Preset { slug: String, name: String },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum GdlAction {
    Ignore,
    FocusRow(usize),
    SelectRow(Option<usize>),
    Back,
}

struct ObodySession {
    target: TargetedPed,
    /// Alternate target if both a stared NPC and female player are available (for `Switch Target`).
    alt_target: Option<TargetedPed>,
    rows: Vec<RowKind>,
    focused_row: usize,
    /// Currently active & saved preset slug on `target` (empty string = Vanilla Stock).
    active_slug: String,
    opened_ms: u64,
    ping_pong: bool,
    rng_state: u64,
}

const OBODY_NAMING_CHARSET: &[u8] =
    b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789 -_";
const OBODY_NAMING_MAX_LEN: usize = 28;
const OBODY_NAMING_VKS: &[i32] = &[
    0x41, 0x42, 0x43, 0x44, 0x45, 0x46, 0x47, 0x48, 0x49, 0x4A, 0x4B, 0x4C, 0x4D,
    0x4E, 0x4F, 0x50, 0x51, 0x52, 0x53, 0x54, 0x55, 0x56, 0x57, 0x58, 0x59, 0x5A,
    0x30, 0x31, 0x32, 0x33, 0x34, 0x35, 0x36, 0x37, 0x38, 0x39,
    VK_SPACE as i32,
    VK_OEM_MINUS as i32,
    VK_BACK as i32,
    VK_RETURN as i32,
    VK_ESCAPE as i32,
];

struct ObodyNamingState {
    buf: String,
    pad_char_idx: usize,
    pad_picking: bool,
    started_ms: u64,
    last_pad_repeat_ms: u64,
    last_blink_bucket: u64,
    prev_keys: [bool; 64],
    prev_pad_buttons: u16,
}

static REGISTERED: AtomicBool = AtomicBool::new(false);
static REGISTERING: AtomicBool = AtomicBool::new(false);
static OPEN: AtomicBool = AtomicBool::new(false);
static NAMING_ACTIVE: AtomicBool = AtomicBool::new(false);
static IGNORE_GDL_UNTIL_MS: AtomicU64 = AtomicU64::new(0);
static HELD_NPC_PED: AtomicUsize = AtomicUsize::new(0);
static ORIG_AI_TASK_UPDATE: AtomicUsize = AtomicUsize::new(0);
static ACTIVE_ROW_COUNT: AtomicU32 = AtomicU32::new(0);
static PREV_KB_DOWN: AtomicBool = AtomicBool::new(false);
static PREV_PAD_DOWN: AtomicBool = AtomicBool::new(false);
static LAST_TOGGLE_MS: AtomicU64 = AtomicU64::new(0);
static PENDING_CLOSE_CHECK_MS: AtomicU64 = AtomicU64::new(0);
static LOG_EV_BUDGET: AtomicU32 = AtomicU32::new(24);

static SESSION: Mutex<Option<ObodySession>> = Mutex::new(None);
static NAMING: Mutex<Option<ObodyNamingState>> = Mutex::new(None);
static PENDING_EVENTS: Mutex<VecDeque<GdlAction>> = Mutex::new(VecDeque::new());

// =================================================================================================
// Hold Targeted NPC Still (`aiTaskTree::UpdateTask` `0x14044BE70`)
// =================================================================================================

unsafe extern "system" fn hook_ai_task_update(tree: usize, task: usize, dt: f32) -> i32 {
    let held = HELD_NPC_PED.load(Ordering::Acquire);
    if held != 0 && is_valid_ptr(task) {
        if unsafe { rd::<usize>(task + 0x10) } == Some(held) {
            return 0; // FSM_Continue — holds ONLY the single targeted NPC still while picking!
        }
    }
    let orig = ORIG_AI_TASK_UPDATE.load(Ordering::Acquire);
    if orig != 0 {
        let f: unsafe extern "system" fn(usize, usize, f32) -> i32 =
            unsafe { std::mem::transmute(orig) };
        return unsafe { f(tree, task, dt) };
    }
    0
}

pub fn install(base_addr: usize) {
    match unsafe {
        detour::detour_or_chain(
            base_addr + RVA_AI_TASK_UPDATE,
            ENTRY_AI_TASK_UPDATE,
            &[],
            hook_ai_task_update as *const () as usize,
            &ORIG_AI_TASK_UPDATE,
        )
    } {
        Ok(mode) => tracing::info!("vi_body [obody]: aiTaskTree::UpdateTask hold-still hook placed ({mode})"),
        Err(e) => tracing::warn!("vi_body [obody]: aiTaskTree::UpdateTask hook failed: {e}"),
    }
}

#[allow(dead_code)]
#[inline]
pub fn is_open() -> bool {
    OPEN.load(Ordering::Acquire)
}

// =================================================================================================
// Pure `GENERIC_DYNAMIC_LIST` Event Classifier (Unit-Tested)
// =================================================================================================

#[inline]
fn row_idx_from_uid(uid: u32) -> Option<usize> {
    if uid >= OBODY_UID_BASE && uid < OBODY_UID_BASE + MAX_OBODY_ROWS as u32 {
        Some((uid - OBODY_UID_BASE) as usize)
    } else {
        None
    }
}

#[inline]
fn is_back_or_exit(h: u32) -> bool {
    matches!(h, EV_BACK_CS | EV_BACK_CI | EV_EXIT_CI | EV_EXIT_CS)
}

#[inline]
fn is_select_param(h: u32) -> bool {
    matches!(
        h,
        EV_TYPE_ITEM_SELECTED
            | EV_ITEM_SELECTED_CS
            | EV_ACCEPT_CI
            | EV_ACCEPT_CS
            | EV_SELECT_CI
            | EV_SELECT_CS
            | HK_SELECT_LO
            | HK_SELECT_KEPT
    )
}

fn classify_gdl_event(ev: [u32; 6]) -> GdlAction {
    let ev_type = ev[0];
    let p1 = ev[1];
    let p2 = ev[2];

    if ev_type == EV_TYPE_ITEM_FOCUSED {
        if let Some(idx) = row_idx_from_uid(p2).or_else(|| row_idx_from_uid(p1)) {
            return GdlAction::FocusRow(idx);
        }
        return GdlAction::Ignore;
    }

    // Check Back / Exit BEFORE EV_TYPE_ITEM_SELECTED: the game's `uiScreenHotkeyBehavior` emits
    // `ev[0] == EV_TYPE_ITEM_SELECTED` with `ev[2] == Back` when the user presses B / Esc!
    if is_back_or_exit(p2) || is_back_or_exit(p1) || is_back_or_exit(ev_type) {
        return GdlAction::Back;
    }

    if ev_type == EV_TYPE_ITEM_SELECTED
        || is_select_param(p2)
        || is_select_param(p1)
        || matches!(ev_type, EV_SCREEN_HOTKEY | EV_HOTKEY_ACTION | EV_GENERIC_ACTION)
            && (is_select_param(p2) || is_select_param(p1) || row_idx_from_uid(p2).is_some())
    {
        let explicit = row_idx_from_uid(p2)
            .or_else(|| row_idx_from_uid(p1))
            .or_else(|| {
                (ev_type == EV_TYPE_ITEM_SELECTED
                    && p2 == EV_TYPE_ITEM_SELECTED
                    && (p1 as usize) < MAX_OBODY_ROWS)
                    .then_some(p1 as usize)
            });
        return GdlAction::SelectRow(explicit);
    }

    GdlAction::Ignore
}

/// Called from `wardrobe_studio::hook_ui_push_event` on the Xbox title's UI thread whenever an event fires
/// on channel `GENERIC_DYNAMIC_LIST` (`0x2848_F83F`). Returns `true` if swallowed.
pub(crate) fn on_gdl_push_event(ev: [u32; 6]) -> bool {
    if !OPEN.load(Ordering::Acquire) {
        return false;
    }
    if NAMING_ACTIVE.load(Ordering::Acquire) {
        // Swallow all OBody list/hotkey events while typing a custom preset name so
        // typing letters, Enter, Esc, A, B, or D-Pad never scrolls, changes preview, or closes OBody!
        return true;
    }
    let action = classify_gdl_event(ev);
    if action != GdlAction::Ignore && crate::now_ms() < IGNORE_GDL_UNTIL_MS.load(Ordering::Acquire) {
        // Swallow the releasing Enter/A/Esc/B edge right after exiting inline Preset Naming mode.
        return true;
    }
    let always_log = !matches!(action, GdlAction::FocusRow(_));
    if always_log
        || LOG_EV_BUDGET
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_sub(1))
            .is_ok()
    {
        tracing::info!(
            "vi_body [obody/ev]: ev=[{:08x} {:08x} {:08x} {:08x}] -> {action:?}",
            ev[0], ev[1], ev[2], ev[3]
        );
    }
    if action != GdlAction::Ignore {
        if let Ok(mut q) = PENDING_EVENTS.lock() {
            q.push_back(action);
        }
        // Swallow handled script events (Focus/Select/Back — `xml_11ded000` confirmed `back` only
        // fires a ScriptEventOp and expects our script handler to trigger `TRANS_BACK`), while
        // never swallowing unrelated internal UI lifecycle events (`GdlAction::Ignore`).
        return true;
    }
    false
}

// =================================================================================================
// DataModel & `rage::fwuiDynamicList` Registration (Runs Once on Script/UI Thread)
// =================================================================================================

fn get_ui_datamodel_mgr(b: usize) -> Option<usize> {
    let mgr = unsafe { rd::<usize>(b + RVA_UI_DATAMODEL_MGR_PTR)? };
    if !is_valid_ptr(mgr) {
        return None;
    }
    if unsafe { rd::<u8>(mgr + 0x82B10) } != Some(1) {
        return None;
    }
    Some(mgr)
}

fn notify_datamodel_property(path: &[u32]) {
    let b = base();
    if b == 0 || path.is_empty() {
        return;
    }
    let Some(ui_mgr) = get_ui_datamodel_mgr(b) else {
        return;
    };
    let build_path: unsafe extern "win64" fn(*mut [u32; 2], *const u32, usize) =
        unsafe { core::mem::transmute(b + RVA_UI_DATAMODEL_BUILD_PATH) };
    let notify: unsafe extern "win64" fn(usize, *const [u32; 2]) =
        unsafe { core::mem::transmute(b + RVA_UI_DATAMODEL_NOTIFY_PROP) };
    let mut pair = [0u32; 2];
    unsafe {
        build_path(&mut pair, path.as_ptr(), path.len());
        notify(ui_mgr, &pair);
    }
}

unsafe fn register_par_structure<const N: usize>(
    b: usize,
    static_data: *mut ParStructureStaticData<N>,
    blob_ptr: *mut u8,
    rw_attr_ptr: usize,
) -> Option<usize> {
    unsafe {
        let count = core::ptr::read_unaligned(blob_ptr.add(1) as *const u16) as usize;
        debug_assert_eq!(count, N);
        for i in 0..count {
            let rel_off = core::ptr::read_unaligned(blob_ptr.add(3 + i * 2) as *const u16) as usize;
            core::ptr::write_unaligned(blob_ptr.add(rel_off) as *mut u64, rw_attr_ptr as u64);
        }
        core::ptr::write_unaligned(core::ptr::addr_of_mut!((*static_data).blob_ptr), blob_ptr as usize);
    }
    let register_static: unsafe extern "win64" fn(usize, usize) -> usize =
        unsafe { core::mem::transmute(b + RVA_PAR_REGISTER_STATIC) };
    let par_struct = unsafe { register_static(static_data as usize, 0) };
    is_valid_ptr(par_struct).then_some(par_struct)
}

unsafe fn bind_and_register_node(
    b: usize,
    ui_mgr: usize,
    root_hash: u32,
    par_struct: usize,
    cpp_struct: usize,
    own_slot: *mut SharedPtr16,
) -> bool {
    let create_node: unsafe extern "win64" fn(*mut SharedPtr16, *const u32) =
        unsafe { core::mem::transmute(b + RVA_CREATE_PAR_DATAMODEL_NODE) };
    let mut sp = SharedPtr16::default();
    let hash_val = root_hash;
    unsafe { create_node(&mut sp, &hash_val) };
    if !is_valid_ptr(sp.ptr) || !is_valid_ptr(sp.ctrl) {
        return false;
    }

    let bind_node: unsafe extern "win64" fn(usize, usize, usize, u32) =
        unsafe { core::mem::transmute(b + RVA_PAR_DATAMODEL_BIND) };
    unsafe { bind_node(sp.ptr, cpp_struct, par_struct, 0) };
    unsafe { *own_slot = sp };

    let strong_ref = unsafe { &*((sp.ctrl + 8) as *const AtomicI32) };
    strong_ref.fetch_add(1, Ordering::AcqRel);
    let mut sp_iface = SharedPtr16 {
        ptr: sp.ptr + 8,
        ctrl: sp.ctrl,
    };
    let register_root: unsafe extern "win64" fn(usize, *mut SharedPtr16) =
        unsafe { core::mem::transmute(b + RVA_UI_DATAMODEL_REGISTER_ROOT) };
    unsafe { register_root(ui_mgr, &mut sp_iface) };
    true
}

unsafe extern "win64" fn obody_dynamic_list_populate_range(this: usize, start_idx: u32, end_idx: u32) {
    let b = base();
    if b == 0 || !is_valid_ptr(this) {
        return;
    }
    let get_slot: unsafe extern "win64" fn(usize, u32) -> u32 =
        unsafe { core::mem::transmute(b + RVA_DYNAMIC_LIST_GET_SLOT) };
    let set_elem: unsafe extern "win64" fn(usize, u32, u32, *const UiDataModelPathBuf, *const u32) =
        unsafe { core::mem::transmute(b + RVA_DYNAMIC_LIST_SET_ELEMENT) };
    let max_n = ACTIVE_ROW_COUNT.load(Ordering::Acquire).min(MAX_OBODY_ROWS as u32);
    let total = unsafe { rd::<u32>(this + 0x128) }.unwrap_or(max_n).min(max_n);
    if total == 0 {
        return;
    }

    let populate_one = |idx: u32| {
        let i = idx as usize;
        if i >= MAX_OBODY_ROWS {
            return;
        }
        let slot = unsafe { get_slot(this, idx) };
        if slot == u32::MAX {
            return;
        }
        let mut path = UiDataModelPathBuf::pair(HASH_ROOT_GDL, HASH_ROW_FIELDS[i]);
        path.fix_span_ptr();
        let prefab_hash: u32 = 0; // Uses DefaultType = "generic_dynamic_list/controls/list_item_value"
        unsafe { set_elem(this, idx, slot, &path, &prefab_hash) };
    };

    if start_idx < end_idx {
        let clamped_end = end_idx.min(total);
        for idx in start_idx..clamped_end {
            populate_one(idx);
        }
    } else if start_idx != 0 || end_idx != 0 {
        for idx in start_idx..total {
            populate_one(idx);
        }
        for idx in 0..end_idx.min(total) {
            populate_one(idx);
        }
    }
}

unsafe fn resize_and_populate_list(b: usize, count: usize) -> bool {
    let count_u32 = count.min(MAX_OBODY_ROWS) as u32;
    ACTIVE_ROW_COUNT.store(count_u32, Ordering::Release);
    let list_ptr = unsafe { core::ptr::addr_of_mut!((*ROOT_DATA.get()).dynamic_list) as usize };
    let resize_elems: unsafe extern "win64" fn(usize, u32) =
        unsafe { core::mem::transmute(b + RVA_DYNAMIC_LIST_RESIZE) };
    unsafe { resize_elems(list_ptr + 0x100, count_u32) };

    let elem_count = unsafe { rd::<u32>(list_ptr + 0x104) }.unwrap_or(0);
    let elem_data = unsafe { rd::<usize>(list_ptr + 0x108) }.unwrap_or(0);
    if elem_count != count_u32 || (count_u32 > 0 && !is_valid_ptr(elem_data)) {
        tracing::warn!(
            "vi_body [obody]: fwuiDynamicList resize failed (want={count_u32}, got={elem_count}, data={elem_data:#x})"
        );
        return false;
    }

    unsafe {
        ((list_ptr + 0x118) as *mut u32).write(0);
        ((list_ptr + 0x11C) as *mut u32).write(count_u32);
        ((list_ptr + 0x120) as *mut u32).write(0);
        ((list_ptr + 0x124) as *mut u32).write(0);
        ((list_ptr + 0x128) as *mut u32).write(count_u32);
        obody_dynamic_list_populate_range(list_ptr, 0, count_u32);
    }
    true
}

unsafe fn register_datamodel_inner(b: usize, ui_mgr: usize, rw_attr_ptr: usize) -> bool {
    unsafe {
        let get_par_struct: unsafe extern "win64" fn() -> usize =
            core::mem::transmute(b + RVA_DYNAMIC_LIST_GET_PAR_STRUCT);
        let dyn_list_par = get_par_struct();
        if !is_valid_ptr(dyn_list_par) {
            tracing::warn!("vi_body [obody]: fwuiDynamicList::GetStaticParStructure failed");
            return false;
        }

        let src_vt = b + RVA_DYNAMIC_LIST_VTABLE;
        let expected_purecall = b + RVA_PURECALL_STUB;
        let actual_slot4 = rd::<usize>(src_vt + 4 * 8).unwrap_or(0);
        if actual_slot4 != expected_purecall {
            tracing::warn!(
                "vi_body [obody]: fwuiDynamicList vtable slot[4]={actual_slot4:#x} != purecall={expected_purecall:#x}"
            );
            return false;
        }
        let clone_vt = DYNAMIC_LIST_VTABLE_CLONE.get();
        for i in 0..24 {
            (*clone_vt)[i] = rd::<usize>(src_vt + i * 8).unwrap_or(0);
        }
        (*clone_vt)[4] = obody_dynamic_list_populate_range as *const () as usize;

        let list_ptr = core::ptr::addr_of_mut!((*ROOT_DATA.get()).dynamic_list) as usize;
        let ctor: unsafe extern "win64" fn(usize) -> usize =
            core::mem::transmute(b + RVA_DYNAMIC_LIST_CTOR);
        ctor(list_ptr);
        (list_ptr as *mut usize).write(clone_vt as usize);

        let Some(item_ps) =
            register_par_structure(b, ITEM_STATIC.get(), ITEM_BLOB.get() as *mut u8, rw_attr_ptr)
        else {
            tracing::warn!("vi_body [obody]: failed to register ViObodyListItemData parStructure");
            return false;
        };

        // Wire `structure_ptr` on `_dynamicList` and all 96 embedded `_r00.._r95` struct fields!
        let root_blob = ROOT_BLOB.get();
        core::ptr::write_unaligned(
            core::ptr::addr_of_mut!((*root_blob).m_dynamic_list.structure_ptr),
            dyn_list_par as u64,
        );
        for i in 0..MAX_OBODY_ROWS {
            let row_ptr = core::ptr::addr_of_mut!((*root_blob).m_rows)
                .cast::<ParMemberStructData>()
                .add(i);
            core::ptr::write_unaligned(core::ptr::addr_of_mut!((*row_ptr).structure_ptr), item_ps as u64);
        }

        let Some(root_ps) =
            register_par_structure(b, ROOT_STATIC.get(), root_blob as *mut u8, rw_attr_ptr)
        else {
            tracing::warn!("vi_body [obody]: failed to register UiGenericDynamicListDataProvider");
            return false;
        };

        bind_and_register_node(
            b,
            ui_mgr,
            HASH_ROOT_GDL,
            root_ps,
            ROOT_DATA.get() as usize,
            OWN_ROOT_SP.get(),
        )
    }
}

fn ensure_datamodel_registered() -> bool {
    if REGISTERED.load(Ordering::Acquire) {
        return true;
    }
    let b = base();
    if b == 0 {
        return false;
    }
    let Some(ui_mgr) = get_ui_datamodel_mgr(b) else {
        return false;
    };
    let Some(par_mgr) = (unsafe { rd::<usize>(b + RVA_PAR_MANAGER_PTR) }) else {
        return false;
    };
    if !is_valid_ptr(par_mgr) {
        return false;
    }
    let rw_attr_ptr = b + RVA_PAR_ATTR_BINDING_RW;
    if unsafe { rd::<usize>(rw_attr_ptr) } != Some(b + RVA_PAR_ATTR_BINDING_RW_VTABLE) {
        tracing::warn!("vi_body [obody]: rw_attr vtable mismatch — aborting DataModel registration");
        return false;
    }
    if REGISTERING
        .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
        .is_err()
    {
        return REGISTERED.load(Ordering::Acquire);
    }

    let ok = unsafe { register_datamodel_inner(b, ui_mgr, rw_attr_ptr) };

    if ok {
        REGISTERED.store(true, Ordering::Release);
        tracing::info!(
            "vi_body [obody]: registered native UiGenericDynamicListDataProvider ({HASH_ROOT_GDL:#010x}, {MAX_OBODY_ROWS} rows)"
        );
    } else {
        REGISTERING.store(false, Ordering::Release);
    }
    ok
}

// =================================================================================================
// Input Polling (Keyboard + XInput Controller)
// =================================================================================================

#[repr(C)]
#[derive(Copy, Clone, Default)]
struct XInputGamepad {
    buttons: u16,
    left_trigger: u8,
    right_trigger: u8,
    thumb_lx: i16,
    thumb_ly: i16,
    thumb_rx: i16,
    thumb_ry: i16,
}

#[repr(C)]
#[derive(Copy, Clone, Default)]
struct XInputState {
    packet_number: u32,
    gamepad: XInputGamepad,
}

type FnXInputGetState = unsafe extern "system" fn(u32, *mut XInputState) -> u32;
static XINPUT_GET_STATE: OnceLock<Option<FnXInputGetState>> = OnceLock::new();

fn poll_gamepad_buttons() -> u16 {
    let f = *XINPUT_GET_STATE.get_or_init(|| unsafe {
        for dll in [b"xinput1_4.dll\0".as_slice(), b"xinput1_3.dll\0", b"xinput9_1_0.dll\0"] {
            let h = GetModuleHandleA(dll.as_ptr());
            if !h.is_null() {
                if let Some(p) = GetProcAddress(h, b"XInputGetState\0".as_ptr()) {
                    return Some(std::mem::transmute(p));
                }
            }
        }
        None
    });
    let Some(get_state) = f else {
        return 0;
    };
    let mut combined = 0u16;
    for slot in 0..4u32 {
        let mut st = XInputState::default();
        if unsafe { get_state(slot, &mut st) } == 0 {
            combined |= st.gamepad.buttons;
        }
    }
    combined
}

fn is_game_window_focused() -> bool {
    unsafe {
        let fg = GetForegroundWindow();
        if fg.is_null() {
            return false;
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(fg, &mut pid);
        pid == GetCurrentProcessId()
    }
}

fn is_gameplay_input_safe() -> bool {
    !rva::is_uiapp_active(PAUSE_MENU_APP_HASH)
        && !rva::is_uiapp_active(MAP_APP_HASH)
        && !rva::is_uiapp_active(CELLPHONE_APP_HASH)
        && !rva::is_uiapp_active(SHOP_MENU_APP_HASH)
}

#[inline]
fn rising_edge(prev: &AtomicBool, down: bool) -> bool {
    let was_down = prev.swap(down, Ordering::AcqRel);
    down && !was_down
}

fn poll_trigger_pressed(now_ms: u64) -> bool {
    let cfg = state::obody_config();
    if !cfg.enabled || !state::is_enabled() {
        PREV_KB_DOWN.store(false, Ordering::Relaxed);
        PREV_PAD_DOWN.store(false, Ordering::Relaxed);
        return false;
    }

    let focused = is_game_window_focused();

    // 1. Keyboard chord (only when game window has OS focus)
    let kb_down = if focused && cfg.kb_key_vk > 0 {
        let key_now = unsafe { (GetAsyncKeyState(cfg.kb_key_vk) as u16 & 0x8000) != 0 };
        let mod_ok = if cfg.kb_modifier_vk > 0 {
            unsafe { (GetAsyncKeyState(cfg.kb_modifier_vk) as u16 & 0x8000) != 0 }
        } else {
            true
        };
        key_now && mod_ok
    } else {
        false
    };
    let kb_edge = rising_edge(&PREV_KB_DOWN, kb_down);

    // 2. Controller chord (XInput, also gated on foreground window focus)
    let pad_down = if focused && cfg.pad_button != 0 {
        let btns = poll_gamepad_buttons();
        let mod_ok = cfg.pad_modifier == 0 || (btns & cfg.pad_modifier) == cfg.pad_modifier;
        mod_ok && (btns & cfg.pad_button) == cfg.pad_button
    } else {
        false
    };
    let pad_edge = rising_edge(&PREV_PAD_DOWN, pad_down);

    if !(kb_edge || pad_edge) {
        return false;
    }
    let last = LAST_TOGGLE_MS.load(Ordering::Relaxed);
    if now_ms.saturating_sub(last) < 250 {
        return false;
    }
    LAST_TOGGLE_MS.store(now_ms, Ordering::Release);
    true
}

// =================================================================================================
// Row Building, Live Preview, Commit & Revert
// =================================================================================================

fn build_rows_for_session_with_presets(
    presets: Vec<(String, String)>,
    has_alt_target: bool,
) -> Vec<RowKind> {
    let mut rows = Vec::with_capacity(MAX_OBODY_ROWS);
    rows.push(RowKind::Header);
    rows.push(RowKind::SaveAsNewPreset);
    rows.push(RowKind::RandomPreset);
    rows.push(RowKind::ToggleNaked);
    if has_alt_target {
        rows.push(RowKind::SwitchTarget);
    }
    let reserved_overhead = rows.len() + 1; // +1 for trailing `VanillaStock`
    let max_presets = MAX_OBODY_ROWS.saturating_sub(reserved_overhead);
    for (slug, name) in presets.into_iter().take(max_presets) {
        rows.push(RowKind::Preset { slug, name });
    }
    rows.push(RowKind::VanillaStock);
    rows
}

fn build_rows_for_session(has_alt_target: bool) -> Vec<RowKind> {
    build_rows_for_session_with_presets(state::female_preset_list(), has_alt_target)
}

fn preset_display_name_for_slug(rows: &[RowKind], slug: &str) -> String {
    if slug.is_empty() {
        return "Vanilla Stock".to_owned();
    }
    for r in rows {
        if let RowKind::Preset { slug: s, name } = r {
            if s == slug {
                return name.clone();
            }
        }
    }
    slug.to_owned()
}

fn snapshot_obody_naming_keys() -> [bool; 64] {
    let mut keys = [false; 64];
    if !is_game_window_focused() {
        return keys;
    }
    for (i, &vk) in OBODY_NAMING_VKS.iter().enumerate() {
        keys[i] = unsafe { (GetAsyncKeyState(vk) as u16 & 0x8000) != 0 };
    }
    keys
}

fn start_obody_naming(now_ms: u64) {
    let prev_keys = snapshot_obody_naming_keys();
    let prev_pad_buttons = poll_gamepad_buttons();
    if let Ok(mut q) = PENDING_EVENTS.lock() {
        q.clear();
    }
    if let Ok(mut g) = NAMING.lock() {
        *g = Some(ObodyNamingState {
            buf: String::new(),
            pad_char_idx: 0,
            pad_picking: false,
            started_ms: now_ms,
            last_pad_repeat_ms: now_ms,
            last_blink_bucket: now_ms / 450,
            prev_keys,
            prev_pad_buttons,
        });
    }
    NAMING_ACTIVE.store(true, Ordering::Release);
    if let Ok(mut guard) = SESSION.lock() {
        if let Some(sess) = guard.as_mut() {
            sync_rows_to_datamodel(sess, true);
        }
    }
}

fn clear_obody_naming_state() {
    NAMING_ACTIVE.store(false, Ordering::Release);
    if let Ok(mut g) = NAMING.lock() {
        *g = None;
    }
}

fn current_obody_naming_display(now_ms: u64) -> Option<(String, String, String, String)> {
    let guard = NAMING.try_lock().ok()?;
    let ns = guard.as_ref()?;
    let cursor = if (now_ms / 450) % 2 == 0 { "_" } else { " " };
    if ns.pad_picking {
        let ch = OBODY_NAMING_CHARSET
            .get(ns.pad_char_idx % OBODY_NAMING_CHARSET.len())
            .copied()
            .unwrap_or(b'A') as char;
        let shown = if ch == ' ' { "SPC".to_owned() } else { ch.to_string() };
        let row_lbl = format!("Name: {}[{shown}] (U/D=Char R=Add X=Del A=Save)", ns.buf);
        let row_val = "A=SAVE".to_owned();
        let hdr_lbl = "~y~TYPE PRESET NAME (B=Cancel)~s~".to_owned();
        let hdr_val = format!("{}[{shown}]", ns.buf);
        Some((row_lbl, row_val, hdr_lbl, hdr_val))
    } else {
        let row_lbl = if ns.buf.is_empty() {
            format!("Name: {cursor} (Type or Enter/A=Auto | Esc/B=Cancel)")
        } else {
            format!("Name: {}{cursor} (Enter/A=Save | Esc/B=Cancel)", ns.buf)
        };
        let row_val = "ENTER=SAVE".to_owned();
        let hdr_lbl = "~y~TYPE PRESET NAME (Esc=Cancel)~s~".to_owned();
        let hdr_val = format!("{}{cursor}", ns.buf);
        Some((row_lbl, row_val, hdr_lbl, hdr_val))
    }
}

fn sync_rows_to_datamodel(sess: &mut ObodySession, notify_existing: bool) {
    sess.ping_pong = !sess.ping_pong;
    let lbl_base = if sess.ping_pong { TXT_LBL_B } else { TXT_LBL_A };
    let val_base = if sess.ping_pong { TXT_VAL_B } else { TXT_VAL_A };

    let saved_slug = state::saved_slug_for_target(sess.target.story_slot, sess.target.model_key);
    let cur_name = preset_display_name_for_slug(&sess.rows, &sess.active_slug);
    let naming_ui = if NAMING_ACTIVE.load(Ordering::Acquire) {
        current_obody_naming_display(crate::now_ms())
    } else {
        None
    };
    let n = sess.rows.len().min(MAX_OBODY_ROWS);

    for i in 0..n {
        let lbl_h = lbl_base + i as u32;
        let val_h = val_base + i as u32;
        let (lbl, val, enabled, selectable, show_val) = match &sess.rows[i] {
            RowKind::Header => {
                if let Some((_, _, ref hdr_lbl, ref hdr_val)) = naming_ui {
                    (hdr_lbl.clone(), hdr_val.clone(), true, false, true)
                } else {
                    (
                        format!("~y~OBODY  -  {}~s~", sess.target.display_name),
                        cur_name.clone(),
                        true,
                        false,
                        true,
                    )
                }
            }
            RowKind::RandomPreset => (
                "Random Installed CBBE Preset".to_owned(),
                "ROLL".to_owned(),
                true,
                true,
                true,
            ),
            RowKind::ToggleNaked => {
                let lbl = if sess.target.is_player {
                    "Make Naked".to_owned()
                } else {
                    "Make NPC Naked".to_owned()
                };
                let tag = if crate::obody_naked::is_ped_naked(sess.target.ped, sess.target.handle) {
                    "ON".to_owned()
                } else {
                    "OFF".to_owned()
                };
                (lbl, tag, true, true, true)
            }
            RowKind::SaveAsNewPreset => {
                if let Some((ref row_lbl, ref row_val, _, _)) = naming_ui {
                    (row_lbl.clone(), row_val.clone(), true, true, true)
                } else {
                    (
                        "Save New Preset (Type Name)".to_owned(),
                        "TYPE".to_owned(),
                        true,
                        true,
                        true,
                    )
                }
            }
            RowKind::SwitchTarget => {
                let alt_nm = sess
                    .alt_target
                    .as_ref()
                    .map(|t| t.display_name.as_str())
                    .unwrap_or("Player");
                (format!("Switch Target → {alt_nm}"), "SWAP".to_owned(), true, true, true)
            }
            RowKind::VanillaStock => {
                let tag = if sess.active_slug.is_empty() {
                    "ACTIVE".to_owned()
                } else {
                    "STOCK".to_owned()
                };
                ("Vanilla Stock (Reset)".to_owned(), tag, true, true, true)
            }
            RowKind::Preset { slug, name } => {
                let tag = if slug == &sess.active_slug {
                    "ACTIVE".to_owned()
                } else if slug == &saved_slug {
                    "SAVED".to_owned()
                } else {
                    "CBBE".to_owned()
                };
                (name.clone(), tag, true, true, true)
            }
        };

        wardrobe_studio::set_local_label(lbl_h, &lbl);
        wardrobe_studio::set_local_label(val_h, &val);

        unsafe {
            let item = &mut (*ROOT_DATA.get()).items[i];
            item.unique_id = OBODY_UID_BASE + i as u32;
            item.label_text = lbl_h;
            item.value_text = val_h;
            item.enabled = u8::from(enabled);
            item.visible = 1;
            item.selectable = u8::from(selectable);
            item.is_value_visible = u8::from(show_val);
        }

        if notify_existing {
            let row_field = HASH_ROW_FIELDS[i];
            notify_datamodel_property(&[HASH_ROOT_GDL, row_field, HASH_ITEM_LABEL_TEXT]);
            notify_datamodel_property(&[HASH_ROOT_GDL, row_field, HASH_ITEM_VALUE_TEXT]);
        }
    }
}

fn open_window_for_target(now_ms: u64) {
    if !is_gameplay_input_safe() {
        tracing::info!(
            "vi_body [obody]: trigger ignored while another UIApp is active (pause={} map={} phone={} shop={})",
            rva::is_uiapp_active(PAUSE_MENU_APP_HASH),
            rva::is_uiapp_active(MAP_APP_HASH),
            rva::is_uiapp_active(CELLPHONE_APP_HASH),
            rva::is_uiapp_active(SHOP_MENU_APP_HASH),
        );
        return;
    }
    // `state == 1` is normal idle/closed; ONLY force-close if `generic_dynamic_list` is still active (`2`).
    let pre_state = rva::uiapp_state(GENERIC_DYNAMIC_LIST_APP_HASH);
    if pre_state == Some(2) {
        tracing::info!("vi_body [obody]: closing already-active generic_dynamic_list (state=2) before reopen");
        let _ = rva::close_uiapp(GENERIC_DYNAMIC_LIST_APP_HASH);
    }

    let cfg = state::obody_config();
    let stared = obody_target::find_stared_female_npc(cfg.max_target_dist_m);
    let self_fem = obody_target::target_local_female_player();

    let (target, alt_target) = match (stared, self_fem) {
        (Some(npc), alt) => (npc, alt),
        (None, Some(me)) => (me, None),
        (None, None) => {
            unsafe {
                rva::post_feed_toast(
                    "VI OBody",
                    "Look directly at a female NPC (or play as Lucia/Mandy/Vicky) and press O.",
                    3.0,
                );
            }
            return;
        }
    };

    if !ensure_datamodel_registered() {
        tracing::warn!("vi_body [obody]: DataModel not ready yet");
        return;
    }

    let active_slug = state::active_slug_for_ped(
        target.ped,
        target.handle,
        target.model_key,
        target.is_male,
        target.is_player,
        target.story_slot,
    );
    let rows = build_rows_for_session(alt_target.is_some());
    let mut sess = ObodySession {
        target: target.clone(),
        alt_target,
        rows,
        focused_row: 1,
        active_slug,
        opened_ms: now_ms,
        ping_pong: false,
        rng_state: now_ms ^ (target.handle as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ 0xA5A5_5A5A,
    };

    sync_rows_to_datamodel(&mut sess, false);
    let row_count = sess.rows.len();

    let b = base();
    if !unsafe { resize_and_populate_list(b, row_count) } {
        return;
    }
    notify_datamodel_property(&[HASH_ROOT_GDL, HASH_DYNAMIC_LIST]);

    LOG_EV_BUDGET.store(40, Ordering::Relaxed);
    PENDING_CLOSE_CHECK_MS.store(0, Ordering::Release);
    IGNORE_GDL_UNTIL_MS.store(0, Ordering::Release);
    clear_obody_naming_state();
    state::clear_obody_preview();
    if let Ok(mut q) = PENDING_EVENTS.lock() {
        q.clear();
    }
    if let Ok(mut guard) = SESSION.lock() {
        *guard = Some(sess);
    }

    // Only freeze wandering ambient NPCs (`story_slot.is_none()`); NEVER freeze story companion
    // protagonists (Lucia/Mandy/Vicky), because starving their safehouse/companion `aiTaskTree`
    // causes Rockstar's script to reset/despawn them the moment the freeze releases!
    if cfg.hold_npc_still && !target.is_player && target.story_slot.is_none() {
        HELD_NPC_PED.store(target.ped, Ordering::Release);
    } else {
        HELD_NPC_PED.store(0, Ordering::Release);
    }

    OPEN.store(true, Ordering::Release);
    let rc = rva::launch_uiapp(GENERIC_DYNAMIC_LIST_APP_HASH, 0);
    tracing::info!(
        "vi_body [obody]: opened native generic_dynamic_list (rc={rc}, pre_state={pre_state:?}) for {:?} ped={:#x} model={:#018x} ({} rows)",
        target.display_name,
        target.ped,
        target.model_key,
        row_count
    );
    // `rc == 0` (launched) or `rc == 1` (queued onto UI thread). Anything else (e.g. `3` = failed) must roll back immediately!
    if rc > 1 {
        tracing::warn!("vi_body [obody]: launch_uiapp failed with rc={rc}; rolling back session");
        close_window(false);
    }
}

/// Applies `chosen` immediately to `target` AND persists it to disk:
/// - Story characters (`Lucia`/`Mandy`/`Vicky`) -> `assignments.json` (clearing stale per-instance
///   `npc_overrides` whenever Tier 4 is active so independent Face Presets stay merged and future
///   Wardrobe Body Studio changes are never shadowed).
/// - All other NPCs -> `obody.json` (`npc_model_assignments`) + live `(ped, handle)` override.
fn commit_target_preset(target: &TargetedPed, chosen: Option<String>) {
    let key = (target.ped, target.handle);
    state::clear_obody_preview();
    state::save_preset_for_target(target.story_slot, target.model_key, chosen.clone());
    let story_uses_slot_tier = target.story_slot.is_some() && (target.is_player || state::apply_to_npcs());
    if story_uses_slot_tier {
        state::restore_npc_instance_override(key, None);
    } else {
        state::set_npc_instance_override(key, chosen.clone());
    }
    if chosen.is_none() && rva::is_ped_handle_live(target.ped, target.handle) {
        morphs::restore_vanilla_bodyshape(target.ped, target.is_male, target.story_slot);
    }
}

fn apply_and_save_selection(sess: &mut ObodySession, slug: Option<&str>) -> (&'static str, String) {
    let chosen = slug.filter(|s| !s.is_empty()).map(str::to_owned);
    sess.active_slug = chosen.clone().unwrap_or_default();
    commit_target_preset(&sess.target, chosen.clone());
    sync_rows_to_datamodel(sess, true);
    let pname = preset_display_name_for_slug(&sess.rows, &sess.active_slug);
    tracing::info!(
        "vi_body [obody]: selected & saved {:?} onto {:?} (slot={:?}, model={:#018x})",
        chosen.as_deref().unwrap_or("Vanilla Stock"),
        sess.target.display_name,
        sess.target.story_slot,
        sess.target.model_key
    );
    (
        "VI OBody Saved",
        format!("Saved {pname} for {}.", sess.target.display_name),
    )
}

fn close_window(close_native_app: bool) {
    clear_obody_naming_state();
    OPEN.store(false, Ordering::Release);
    HELD_NPC_PED.store(0, Ordering::Release);
    state::clear_obody_preview();

    if let Some(sess) = SESSION.lock().ok().and_then(|mut g| g.take()) {
        tracing::info!(
            "vi_body [obody]: closed cleanly for {:?} (active={:?})",
            sess.target.display_name,
            if sess.active_slug.is_empty() {
                "Vanilla Stock"
            } else {
                sess.active_slug.as_str()
            }
        );
    }

    if close_native_app {
        let st_before = rva::uiapp_state(GENERIC_DYNAMIC_LIST_APP_HASH);
        // 1. Trigger `generic_dynamic_list`'s own `back -> exit` transition (`0x3741_8674`) first.
        // 2. If that returns false, force-close via `UIAppMgr::CloseAllAppsExcept(mgr, 0, 1, 1)` (`0x142308A30`).
        let trans_ok = rva::request_uiapp_transition(GENERIC_DYNAMIC_LIST_APP_HASH, TRANS_BACK);
        let force_ok = if !trans_ok {
            rva::close_all_uiapps_except(0, true, true)
        } else {
            // Schedule a 200 ms check: if `TRANS_BACK` (`LINK_TO_EXTERNAL`) didn't exit `generic_dynamic_list`
            // back to idle (`state != 2`), force-close cleanly via `CloseAllAppsExcept(0, 1, 1)`.
            PENDING_CLOSE_CHECK_MS.store(crate::now_ms().saturating_add(200), Ordering::Release);
            false
        };
        tracing::info!(
            "vi_body [obody]: closing generic_dynamic_list (trans_ok={trans_ok}, force_ok={force_ok}, state_before={st_before:?})"
        );
    }
}

fn next_random_preset_slug(sess: &mut ObodySession) -> Option<String> {
    let slugs: Vec<&str> = sess
        .rows
        .iter()
        .filter_map(|r| match r {
            RowKind::Preset { slug, .. } => Some(slug.as_str()),
            _ => None,
        })
        .collect();
    if slugs.is_empty() {
        return None;
    }
    // xorshift64* step
    let mut x = sess.rng_state.max(1);
    x ^= x >> 12;
    x ^= x << 25;
    x ^= x >> 27;
    sess.rng_state = x;
    let pick_raw = (x.wrapping_mul(0x2545_F491_4F6C_DD1D) as usize) % slugs.len();
    // Avoid picking the exact same preset twice in a row when >= 2 presets exist.
    let idx = if slugs.len() > 1 && slugs[pick_raw] == sess.active_slug {
        (pick_raw + 1) % slugs.len()
    } else {
        pick_raw
    };
    Some(slugs[idx].to_owned())
}

fn handle_gdl_action(action: GdlAction, now_ms: u64) {
    match action {
        GdlAction::Ignore => {}
        GdlAction::Back => {
            // `SCRN_Generic_Dynamic_List_Main` `back` hotkey emits `ScriptEventOp("Back")` with
            // no FlowOp, so we cleanly trigger `TRANS_BACK` (`back -> exit`) on the UIApp while
            // keeping whichever preset the user selected/saved!
            close_window(true);
        }
        GdlAction::FocusRow(idx) => {
            // Hovering/scrolling ONLY tracks the focused row — it NEVER morphs the ped's body!
            if let Ok(mut guard) = SESSION.lock() {
                if let Some(sess) = guard.as_mut() {
                    if idx < sess.rows.len() {
                        sess.focused_row = idx;
                    }
                }
            }
        }
        GdlAction::SelectRow(explicit_idx) => {
            let mut toast: Option<(&'static str, String)> = None;

            if let Ok(mut guard) = SESSION.lock() {
                if let Some(sess) = guard.as_mut() {
                    let idx = explicit_idx.unwrap_or(sess.focused_row);
                    if idx < sess.rows.len() {
                        sess.focused_row = idx;
                    }
                    if let Some(row) = sess.rows.get(idx).cloned() {
                        match row {
                            RowKind::Header => {}
                            RowKind::RandomPreset => {
                                if let Some(slug) = next_random_preset_slug(sess) {
                                    toast = Some(apply_and_save_selection(sess, Some(&slug)));
                                }
                            }
                            RowKind::ToggleNaked => {
                                match crate::obody_naked::toggle_naked_for_ped(
                                    sess.target.ped,
                                    sess.target.handle,
                                    sess.target.story_slot,
                                    now_ms,
                                ) {
                                    Ok(true) => {
                                        sync_rows_to_datamodel(sess, true);
                                        toast = Some((
                                            "VI OBody",
                                            format!("Stripped {}.", sess.target.display_name),
                                        ));
                                    }
                                    Ok(false) => {
                                        sync_rows_to_datamodel(sess, true);
                                        toast = Some((
                                            "VI OBody",
                                            format!("Restored clothes on {}.", sess.target.display_name),
                                        ));
                                    }
                                    Err(e) => {
                                        toast = Some(("VI OBody", format!("Naked toggle failed: {e}")));
                                    }
                                }
                            }
                            RowKind::SaveAsNewPreset => {
                                drop(guard);
                                start_obody_naming(now_ms);
                                return;
                            }
                            RowKind::SwitchTarget => {
                                if let Some(next_target) = sess.alt_target.take() {
                                    let old_target = core::mem::replace(&mut sess.target, next_target);
                                    sess.alt_target = Some(old_target);
                                    sess.active_slug = state::active_slug_for_ped(
                                        sess.target.ped,
                                        sess.target.handle,
                                        sess.target.model_key,
                                        sess.target.is_male,
                                        sess.target.is_player,
                                        sess.target.story_slot,
                                    );
                                    sess.opened_ms = now_ms;
                                    let cfg = state::obody_config();
                                    if cfg.hold_npc_still
                                        && !sess.target.is_player
                                        && sess.target.story_slot.is_none()
                                    {
                                        HELD_NPC_PED.store(sess.target.ped, Ordering::Release);
                                    } else {
                                        HELD_NPC_PED.store(0, Ordering::Release);
                                    }
                                    sync_rows_to_datamodel(sess, true);
                                }
                            }
                            RowKind::VanillaStock => {
                                toast = Some(apply_and_save_selection(sess, None));
                            }
                            RowKind::Preset { slug, .. } => {
                                toast = Some(apply_and_save_selection(sess, Some(&slug)));
                            }
                        }
                    }
                }
            }

            if let Some((title, body)) = toast {
                unsafe {
                    rva::post_feed_toast(title, &body, 2.5);
                }
            }
        }
    }
}

/// Persists the currently active/selected body under a brand-new user-typed preset name
/// (`mods/body_studio/presets/<slug>.json`), assigns & saves it for the targeted character/NPC,
/// and refreshes the live OBody preset list immediately while keeping OBody open.
fn confirm_save_as_new_preset(typed: &str) {
    let mut toast_msg: Option<(&'static str, String)> = None;
    let mut new_row_count: Option<usize> = None;

    if let Ok(mut guard) = SESSION.lock() {
        if let Some(sess) = guard.as_mut() {
            let base_preset = if sess.active_slug.is_empty() {
                BodyPreset::stock(
                    "Custom Preset",
                    if sess.target.is_male {
                        BodyGender::Male
                    } else {
                        BodyGender::Female
                    },
                )
            } else {
                state::load_preset_by_slug(&sess.active_slug).unwrap_or_else(|| {
                    BodyPreset::stock(
                        "Custom Preset",
                        if sess.target.is_male {
                            BodyGender::Male
                        } else {
                            BodyGender::Female
                        },
                    )
                })
            };

            match state::save_named_new_preset_for_target(
                sess.target.story_slot,
                sess.target.model_key,
                &sess.target.display_name,
                typed,
                &base_preset,
            ) {
                Ok((new_slug, new_name)) => {
                    let key = (sess.target.ped, sess.target.handle);
                    state::clear_obody_preview();
                    let story_uses_slot_tier =
                        sess.target.story_slot.is_some() && (sess.target.is_player || state::apply_to_npcs());
                    if story_uses_slot_tier {
                        state::restore_npc_instance_override(key, None);
                    } else {
                        state::set_npc_instance_override(key, Some(new_slug.clone()));
                    }
                    sess.active_slug = new_slug;
                    sess.rows = build_rows_for_session(sess.alt_target.is_some());
                    sync_rows_to_datamodel(sess, true);
                    new_row_count = Some(sess.rows.len());
                    tracing::info!(
                        "vi_body [obody]: created & saved named preset {:?} for {:?} (slot={:?}, model={:#018x})",
                        new_name,
                        sess.target.display_name,
                        sess.target.story_slot,
                        sess.target.model_key
                    );
                    toast_msg = Some((
                        "VI OBody Saved",
                        format!("Saved '{new_name}' for {}.", sess.target.display_name),
                    ));
                }
                Err(e) => {
                    tracing::warn!("vi_body [obody]: save_named_new_preset_for_target failed: {e}");
                    sync_rows_to_datamodel(sess, true);
                    toast_msg = Some(("VI OBody", format!("Save failed: {e}")));
                }
            }
        }
    }

    if let Some(cnt) = new_row_count {
        let b = base();
        if b != 0 && unsafe { resize_and_populate_list(b, cnt) } {
            notify_datamodel_property(&[HASH_ROOT_GDL, HASH_DYNAMIC_LIST]);
        }
    }
    if let Some((title, body)) = toast_msg {
        unsafe {
            rva::post_feed_toast(title, &body, 2.5);
        }
    }
}

/// Polls direct keyboard typing AND controller character-picker input while inline OBody Preset
/// Naming mode is active (identical UX & controls to Wardrobe Body Studio's Preset Naming mode).
fn tick_obody_naming(now_ms: u64) -> bool {
    if !NAMING_ACTIVE.load(Ordering::Acquire) {
        return false;
    }
    enum Action {
        None,
        Refresh,
        Cancel,
        Confirm(String),
    }

    let focused_win = is_game_window_focused();
    let cur_keys = snapshot_obody_naming_keys();
    let shift = focused_win
        && unsafe { (GetAsyncKeyState(VK_SHIFT as i32) as u16 & 0x8000) != 0 };
    let cur_pad_btns = if focused_win { poll_gamepad_buttons() } else { 0 };

    let action = {
        let mut guard = NAMING.lock().unwrap_or_else(|e| e.into_inner());
        let Some(ns) = guard.as_mut() else {
            NAMING_ACTIVE.store(false, Ordering::Release);
            return false;
        };
        let mut act = Action::None;
        let ready_confirm = now_ms.saturating_sub(ns.started_ms) >= 180;

        // 1. Direct keyboard input (A-Z, 0-9, Space, -/_, Backspace, Enter, Esc)
        for (i, &vk) in OBODY_NAMING_VKS.iter().enumerate() {
            let pressed = cur_keys[i] && !ns.prev_keys[i];
            ns.prev_keys[i] = cur_keys[i];
            if !pressed {
                continue;
            }
            if vk == VK_ESCAPE as i32 {
                if ready_confirm {
                    act = Action::Cancel;
                    break;
                }
            } else if vk == VK_RETURN as i32 {
                if ready_confirm {
                    let mut final_text = ns.buf.clone();
                    if ns.pad_picking && final_text.chars().count() < OBODY_NAMING_MAX_LEN {
                        if let Some(&b) = OBODY_NAMING_CHARSET.get(ns.pad_char_idx % OBODY_NAMING_CHARSET.len()) {
                            final_text.push(b as char);
                        }
                    }
                    act = Action::Confirm(final_text);
                    break;
                }
            } else if vk == VK_BACK as i32 {
                if ns.pad_picking {
                    ns.pad_picking = false;
                } else {
                    ns.buf.pop();
                }
                act = Action::Refresh;
            } else {
                if ns.pad_picking {
                    ns.pad_picking = false;
                }
                if ns.buf.chars().count() < OBODY_NAMING_MAX_LEN {
                    let ch = if (0x41..=0x5A).contains(&vk) {
                        let c = (vk as u8) as char;
                        let auto_cap = ns.buf.is_empty() || ns.buf.ends_with(' ');
                        if shift || auto_cap { c } else { c.to_ascii_lowercase() }
                    } else if (0x30..=0x39).contains(&vk) {
                        (vk as u8) as char
                    } else if vk == VK_SPACE as i32 {
                        ' '
                    } else if vk == VK_OEM_MINUS as i32 {
                        if shift { '_' } else { '-' }
                    } else {
                        '\0'
                    };
                    if ch != '\0' {
                        ns.buf.push(ch);
                        act = Action::Refresh;
                    }
                }
            }
        }

        // 2. Controller input (D-Pad Up/Down=Char, Right=Add, Left/X=Backspace, A=Save, B=Cancel)
        if matches!(act, Action::None | Action::Refresh) {
            let edge_pad = cur_pad_btns & !ns.prev_pad_buttons;
            ns.prev_pad_buttons = cur_pad_btns;

            const PAD_UP: u16 = 0x0001;
            const PAD_DOWN: u16 = 0x0002;
            const PAD_LEFT: u16 = 0x0004;
            const PAD_RIGHT: u16 = 0x0008;
            const PAD_A: u16 = 0x1000;
            const PAD_B: u16 = 0x2000;
            const PAD_X: u16 = 0x4000;

            let held_ud = (cur_pad_btns & (PAD_UP | PAD_DOWN)) != 0
                && now_ms.saturating_sub(ns.last_pad_repeat_ms) >= 160;

            if ready_confirm && (edge_pad & PAD_B) != 0 {
                act = Action::Cancel;
            } else if ready_confirm && (edge_pad & PAD_A) != 0 {
                let mut final_text = ns.buf.clone();
                if ns.pad_picking && final_text.chars().count() < OBODY_NAMING_MAX_LEN {
                    if let Some(&b) = OBODY_NAMING_CHARSET.get(ns.pad_char_idx % OBODY_NAMING_CHARSET.len()) {
                        final_text.push(b as char);
                    }
                }
                act = Action::Confirm(final_text);
            } else if (edge_pad & (PAD_LEFT | PAD_X)) != 0 {
                if ns.pad_picking {
                    ns.pad_picking = false;
                } else {
                    ns.buf.pop();
                }
                act = Action::Refresh;
            } else if (edge_pad & PAD_RIGHT) != 0 {
                if ns.pad_picking {
                    if ns.buf.chars().count() < OBODY_NAMING_MAX_LEN {
                        if let Some(&b) = OBODY_NAMING_CHARSET.get(ns.pad_char_idx % OBODY_NAMING_CHARSET.len()) {
                            ns.buf.push(b as char);
                        }
                    }
                    ns.pad_char_idx = if ns.buf.ends_with(' ') { 0 } else { 26 };
                } else {
                    ns.pad_picking = true;
                    ns.pad_char_idx = if ns.buf.is_empty() || ns.buf.ends_with(' ') { 0 } else { 26 };
                }
                act = Action::Refresh;
            } else if (edge_pad & PAD_UP) != 0 || (held_ud && (cur_pad_btns & PAD_UP) != 0) {
                ns.last_pad_repeat_ms = now_ms;
                if !ns.pad_picking {
                    ns.pad_picking = true;
                    ns.pad_char_idx = if ns.buf.is_empty() || ns.buf.ends_with(' ') { 0 } else { 26 };
                } else {
                    ns.pad_char_idx = (ns.pad_char_idx + 1) % OBODY_NAMING_CHARSET.len();
                }
                act = Action::Refresh;
            } else if (edge_pad & PAD_DOWN) != 0 || (held_ud && (cur_pad_btns & PAD_DOWN) != 0) {
                ns.last_pad_repeat_ms = now_ms;
                if !ns.pad_picking {
                    ns.pad_picking = true;
                    ns.pad_char_idx = if ns.buf.is_empty() || ns.buf.ends_with(' ') { 0 } else { 26 };
                } else {
                    ns.pad_char_idx =
                        (ns.pad_char_idx + OBODY_NAMING_CHARSET.len() - 1) % OBODY_NAMING_CHARSET.len();
                }
                act = Action::Refresh;
            }
        }

        // 3. Smooth 450ms blinking cursor
        let bucket = now_ms / 450;
        if matches!(act, Action::None) && !ns.pad_picking && bucket != ns.last_blink_bucket {
            ns.last_blink_bucket = bucket;
            act = Action::Refresh;
        }
        act
    };

    match action {
        Action::None => {}
        Action::Refresh => {
            if let Ok(mut guard) = SESSION.lock() {
                if let Some(sess) = guard.as_mut() {
                    sync_rows_to_datamodel(sess, true);
                }
            }
        }
        Action::Cancel => {
            clear_obody_naming_state();
            IGNORE_GDL_UNTIL_MS.store(now_ms.saturating_add(220), Ordering::Release);
            if let Ok(mut guard) = SESSION.lock() {
                if let Some(sess) = guard.as_mut() {
                    sync_rows_to_datamodel(sess, true);
                }
            }
        }
        Action::Confirm(typed) => {
            clear_obody_naming_state();
            IGNORE_GDL_UNTIL_MS.store(now_ms.saturating_add(220), Ordering::Release);
            confirm_save_as_new_preset(&typed);
        }
    }
    true
}

/// Called every script-thread tick (`hook_scr_update_all`):
/// - Polls inline Preset Naming mode when typing a custom preset name.
/// - Polls customizable keyboard + controller OBody trigger.
/// - Drains native `GENERIC_DYNAMIC_LIST` focus/select/back events on the script thread.
/// - Monitors external close or target despawn/death so no NPC is ever left frozen.
pub fn tick(now_ms: u64) {
    // Tick OBody NPC naked streaming/restore retries and despawn cleanup.
    crate::obody_naked::tick(now_ms);

    // 0. Inline native Preset Naming mode owns all keyboard & controller input until Save or Cancel.
    let naming_active = tick_obody_naming(now_ms);

    // 1. Drain queued `GENERIC_DYNAMIC_LIST` UI events cleanly on the script thread.
    if !naming_active {
        loop {
            let next = PENDING_EVENTS.lock().ok().and_then(|mut q| q.pop_front());
            let Some(action) = next else { break };
            handle_gdl_action(action, now_ms);
        }
    }

    // 2. Watch for external close or target despawn while open.
    if OPEN.load(Ordering::Acquire) {
        let should_cleanup = SESSION.lock().ok().and_then(|g| {
            let sess = g.as_ref()?;
            let past_grace = now_ms.saturating_sub(sess.opened_ms) >= 650;
            let app_gone = past_grace && !rva::is_uiapp_active(GENERIC_DYNAMIC_LIST_APP_HASH);
            let ped_gone = !rva::is_ped_handle_live(sess.target.ped, sess.target.handle)
                || rva::is_ped_dead_or_dying(sess.target.ped);
            (app_gone || ped_gone).then_some(ped_gone)
        });
        if let Some(close_app) = should_cleanup {
            close_window(close_app);
        }
    }

    // 2b. Verify `generic_dynamic_list` actually closed after `TRANS_BACK`; force-close if still state 2.
    if !OPEN.load(Ordering::Acquire) {
        let due = PENDING_CLOSE_CHECK_MS.load(Ordering::Acquire);
        if due != 0 && now_ms >= due {
            PENDING_CLOSE_CHECK_MS.store(0, Ordering::Release);
            let st = rva::uiapp_state(GENERIC_DYNAMIC_LIST_APP_HASH);
            if st == Some(2) {
                let forced = rva::close_all_uiapps_except(0, true, true);
                tracing::info!(
                    "vi_body [obody]: TRANS_BACK left generic_dynamic_list active (state=2) -> force-closed (ok={forced})"
                );
            } else {
                tracing::info!(
                    "vi_body [obody]: verified generic_dynamic_list closed cleanly (state={st:?})"
                );
            }
        }
    }

    // 3. Poll customizable keyboard / controller keybind (paused while typing so 'O' doesn't close OBody!).
    if !NAMING_ACTIVE.load(Ordering::Acquire) && poll_trigger_pressed(now_ms) {
        if OPEN.load(Ordering::Acquire) {
            close_window(true);
        } else {
            open_window_for_target(now_ms);
        }
    }
}

/// Refreshes preset list rows live if the player imports a new CBBE `.xml`/`.zip` while OBody is open!
pub fn on_presets_hot_reloaded() {
    if !OPEN.load(Ordering::Acquire) {
        return;
    }
    let b = base();
    if b == 0 {
        return;
    }
    let new_count = if let Ok(mut guard) = SESSION.lock() {
        if let Some(sess) = guard.as_mut() {
            sess.rows = build_rows_for_session(sess.alt_target.is_some());
            sync_rows_to_datamodel(sess, true);
            Some(sess.rows.len())
        } else {
            None
        }
    } else {
        None
    };
    if let Some(cnt) = new_count {
        if unsafe { resize_and_populate_list(b, cnt) } {
            notify_datamodel_property(&[HASH_ROOT_GDL, HASH_DYNAMIC_LIST]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn row_field_hashes_are_unique() {
        let mut set = HashSet::new();
        assert!(set.insert(HASH_DYNAMIC_LIST));
        for h in HASH_ROW_FIELDS {
            assert!(set.insert(h), "duplicate row field hash {h:#010x}");
        }
        assert_eq!(set.len(), ROOT_MEMBER_COUNT);
    }

    #[test]
    fn rising_edge_resets_on_release_and_retriggers() {
        let prev = AtomicBool::new(false);
        assert!(!rising_edge(&prev, false));
        assert!(rising_edge(&prev, true)); // 1st press
        assert!(!rising_edge(&prev, true)); // held
        assert!(!rising_edge(&prev, false)); // release MUST clear `prev`!
        assert!(rising_edge(&prev, true)); // 2nd press MUST re-trigger!
        assert!(!rising_edge(&prev, true)); // held again
    }

    #[test]
    fn gdl_event_classifier_prioritizes_back_before_select() {
        assert_eq!(
            classify_gdl_event([EV_TYPE_ITEM_FOCUSED, 0, OBODY_UID_BASE + 5, 0, 0, 0]),
            GdlAction::FocusRow(5)
        );
        // Critical the Xbox title quirk: `uiScreenHotkeyBehavior` sends `EV_TYPE_ITEM_SELECTED` + `Back`!
        assert_eq!(
            classify_gdl_event([EV_TYPE_ITEM_SELECTED, 0, EV_BACK_CS, 0, 0, 0]),
            GdlAction::Back
        );
        assert_eq!(
            classify_gdl_event([EV_TYPE_ITEM_SELECTED, 0, EV_BACK_CI, 0, 0, 0]),
            GdlAction::Back
        );
        assert_eq!(
            classify_gdl_event([EV_TYPE_ITEM_SELECTED, 0, EV_ITEM_SELECTED_CS, 0, 0, 0]),
            GdlAction::SelectRow(None)
        );
        assert_eq!(
            classify_gdl_event([EV_TYPE_ITEM_SELECTED, 4, EV_TYPE_ITEM_SELECTED, 0, 0, 0]),
            GdlAction::SelectRow(Some(4))
        );
        assert_eq!(
            classify_gdl_event([EV_TYPE_ITEM_SELECTED, 0, OBODY_UID_BASE + 7, 0, 0, 0]),
            GdlAction::SelectRow(Some(7))
        );
    }

    #[test]
    fn obody_rows_place_random_and_save_above_presets() {
        let presets = vec![
            ("curvy".to_owned(), "Curvy".to_owned()),
            ("slim".to_owned(), "Slim".to_owned()),
        ];
        let rows = build_rows_for_session_with_presets(presets, true);
        assert_eq!(rows[0], RowKind::Header);
        assert_eq!(rows[1], RowKind::SaveAsNewPreset);
        assert_eq!(rows[2], RowKind::RandomPreset);
        assert_eq!(rows[3], RowKind::ToggleNaked);
        assert_eq!(rows[4], RowKind::SwitchTarget);
        assert!(matches!(rows[5], RowKind::Preset { ref slug, .. } if slug == "curvy"));
        assert!(matches!(rows[6], RowKind::Preset { ref slug, .. } if slug == "slim"));
        assert_eq!(rows[7], RowKind::VanillaStock);
    }
}
