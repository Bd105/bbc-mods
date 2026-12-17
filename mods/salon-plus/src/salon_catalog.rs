//! Dynamic `CatalogTree` (`[base + 0x0ABB_8E50]`) salon/barbershop discovery, diagnostic dump,
//! and live All-Salon Hairstyles / Hair Colors / Makeup / Facial Hair merger.
//!
//! Hooks `RVA_CAT_SUBCATS` (`0x03E9_B500`) safely via E9 chaining alongside `bbc_mods.dll`
//! (`wardrobe.rs`) and `vi_body.dll` (`wardrobe_studio.rs`), never touching Safehouse Wardrobe
//! roots (`0xD1F7_F979`, `0x5843_69CB`).

use std::collections::{HashMap, HashSet};
use std::mem::size_of;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering};

use crate::clothing::{
    self, SLOT_BEARD, SLOT_FINGERNAILS, SLOT_MAKEUP_BLUSH, SLOT_MAKEUP_EYELINER,
    SLOT_MAKEUP_EYESHADOW, SLOT_MAKEUP_LIPSTICK,
};
use crate::detour;
use crate::rva::{
    CAT_WARDROBE_JASON, CAT_WARDROBE_LUCIA, ENTRY_CAT_SUBCATS, ENTRY_UI_PUSH_EVENT,
    RVA_CAT_SUBCATS, RVA_CATALOG_TREE, RVA_UI_PUSH_EVENT, SHOP_MENU_APP_HASH, base,
    identify_protagonist, is_valid_ptr, log, lookup_text, now_ms, player_ped, rd,
};

// Verified the Xbox title salon/barbershop/makeup/manicure `CatalogNode` category hashes (`catalog_shop_sp.zmt.xml`).
pub const NODE_HAIRSTYLE: u32 = 0x30EB_82C6;
pub const NODE_HAIR_COLOR: u32 = 0x692E_CC91;
pub const NODE_CREATIVE_STYLES: u32 = 0xCDD0_2A5D;
pub const NODE_MAKEUP: u32 = 0x114C_7BD5;
pub const NODE_MANICURE: u32 = 0x02BC_56B7;
pub const NODE_FACIAL_HAIR: u32 = 0x509D_E9C8;
pub const NODE_FACIAL_HAIR_COLOR: u32 = 0x3F76_EDD7;
pub const NODE_SHAVES: u32 = 0x6683_B22B;

const GROOMING_NODE_HASHES: &[u32] = &[
    NODE_HAIRSTYLE,
    NODE_HAIR_COLOR,
    NODE_CREATIVE_STYLES,
    NODE_MAKEUP,
    NODE_MANICURE,
    NODE_FACIAL_HAIR,
    NODE_FACIAL_HAIR_COLOR,
    NODE_SHAVES,
];

const EV_ITEM_SELECTED: u32 = 0xB841_988C;
const EV_HOTKEY_ACTION: u32 = 0x3710_4AFD;
const EV_SCREEN_HOTKEY: u32 = 0x7344_6E9B;
const HK_EXIT_LO: u32 = 0x728E_4B44;
const HK_EXIT_KEPT: u32 = 0x7D8F_BFBA;

#[repr(C)]
struct CatalogRoot {
    hash: u32,
    _pad0: u32,
    kids: *mut *mut CatalogNode,
    num_kids: u16,
    cap_kids: u16,
    _pad1: u32,
    items: *mut [u8; 0x18],
    num_items: u16,
    cap_items: u16,
    _pad2: u32,
}

const _: () = assert!(size_of::<CatalogRoot>() == 0x28);

#[repr(C)]
struct CatalogNode {
    hash: u32,
    meta: [u8; 13],
    _pad0: [u8; 7],
    kids: *mut *mut CatalogNode,
    num_kids: u16,
    cap_kids: u16,
    _pad1: u32,
    items: *mut [u8; 0x18],
    num_items: u16,
    cap_items: u16,
    _pad2: u32,
}

const _: () = assert!(size_of::<CatalogNode>() == 0x38);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SalonGender {
    Female,
    Male,
    Unisex,
}

#[derive(Clone, Copy)]
struct OrigNodeData {
    kids: *mut *mut CatalogNode,
    num_kids: u16,
    cap_kids: u16,
    items: *mut [u8; 0x18],
    num_items: u16,
    cap_items: u16,
}

// Raw pointers inside `CatalogNode` live in the game's process-lifetime heap.
unsafe impl Send for OrigNodeData {}
unsafe impl Sync for OrigNodeData {}

struct SalonCatalogState {
    dumped_sig: u64,
    merged_sig: u64,
    merged_enabled: bool,
    merged_for_male: bool,
    has_unisex_salon: bool,
    salon_root_hashes: HashSet<u32>,
    orig_nodes: HashMap<usize, OrigNodeData>,
}

static STATE_BOX: Mutex<Option<SalonCatalogState>> = Mutex::new(None);

fn with_state<R>(f: impl FnOnce(&mut SalonCatalogState) -> R) -> R {
    let mut g = STATE_BOX.lock().unwrap_or_else(|e| e.into_inner());
    let st = g.get_or_insert_with(|| SalonCatalogState {
        dumped_sig: 0,
        merged_sig: 0,
        merged_enabled: false,
        merged_for_male: false,
        has_unisex_salon: false,
        salon_root_hashes: HashSet::new(),
        orig_nodes: HashMap::new(),
    });
    f(st)
}

static ALL_SALONS_ON: AtomicBool = AtomicBool::new(true);
static ORIG_CAT_SUBCATS: AtomicUsize = AtomicUsize::new(0);
static ORIG_UI_PUSH_EVENT: AtomicUsize = AtomicUsize::new(0);
static IN_SHOP_MENU: AtomicBool = AtomicBool::new(false);
static LAST_SALON_CAT_MS: AtomicU64 = AtomicU64::new(0);
static LAST_SALON_CAT_HASH: AtomicU32 = AtomicU32::new(0);
static LAST_SHOP_EXIT_MS: AtomicU64 = AtomicU64::new(0);
static LAST_WARDROBE_CAT_MS: AtomicU64 = AtomicU64::new(0);
static LAST_ANY_SHOP_CAT_MS: AtomicU64 = AtomicU64::new(0);
static LAST_ANY_SHOP_CAT_HASH: AtomicU32 = AtomicU32::new(0);

pub fn is_shop_menu_open() -> bool {
    IN_SHOP_MENU.load(Ordering::Acquire)
}

/// Returns `true` when the active/most-recent `SHOP_MENU` catalog is a Safehouse Wardrobe
/// (`CAT_WARDROBE_LUCIA` or `CAT_WARDROBE_JASON`) rather than a Salon/Barbershop.
pub fn is_wardrobe_session() -> bool {
    let last_cat = LAST_ANY_SHOP_CAT_HASH.load(Ordering::Acquire);
    if matches!(last_cat, CAT_WARDROBE_LUCIA | CAT_WARDROBE_JASON) {
        return true;
    }
    let w_ms = LAST_WARDROBE_CAT_MS.load(Ordering::Acquire);
    let s_ms = LAST_SALON_CAT_MS.load(Ordering::Acquire);
    w_ms > 0 && w_ms >= s_ms
}

pub fn set_all_salons_enabled(on: bool) {
    ALL_SALONS_ON.store(on, Ordering::Release);
    sync_catalog_tree();
}

pub fn is_all_salons_enabled() -> bool {
    ALL_SALONS_ON.load(Ordering::Acquire)
}

pub fn last_salon_activity_ms() -> u64 {
    LAST_SALON_CAT_MS.load(Ordering::Acquire)
}

pub fn last_shop_exit_ms() -> u64 {
    LAST_SHOP_EXIT_MS.load(Ordering::Acquire)
}

pub fn install_hooks(game_base: usize) {
    let subcats_target = game_base + RVA_CAT_SUBCATS;
    match unsafe {
        detour::detour_or_chain(
            subcats_target,
            ENTRY_CAT_SUBCATS,
            &[],
            hook_cat_subcats as *const () as usize,
            &ORIG_CAT_SUBCATS,
        )
    } {
        Ok(mode) => log(&format!("hook OK: Catalog::GetSubcats (+{RVA_CAT_SUBCATS:#x}) [{mode}]")),
        Err(e) => log(&format!("hook FAILED: Catalog::GetSubcats (+{RVA_CAT_SUBCATS:#x}): {e}")),
    }

    let push_target = game_base + RVA_UI_PUSH_EVENT;
    match unsafe {
        detour::detour_or_chain(
            push_target,
            ENTRY_UI_PUSH_EVENT,
            &[],
            hook_ui_push_event as *const () as usize,
            &ORIG_UI_PUSH_EVENT,
        )
    } {
        Ok(mode) => log(&format!("hook OK: UIScriptEventMgr::PushEvent (+{RVA_UI_PUSH_EVENT:#x}) [{mode}]")),
        Err(e) => log(&format!("hook FAILED: UIScriptEventMgr::PushEvent (+{RVA_UI_PUSH_EVENT:#x}): {e}")),
    }
}

fn node_hash_label(h: u32) -> String {
    match h {
        NODE_HAIRSTYLE => "Hairstyle".to_string(),
        NODE_HAIR_COLOR => "Hair Color".to_string(),
        NODE_CREATIVE_STYLES => "Creative Styles".to_string(),
        NODE_MAKEUP => "Makeup".to_string(),
        NODE_MANICURE => "Manicure".to_string(),
        NODE_FACIAL_HAIR => "Facial Hair Style".to_string(),
        NODE_FACIAL_HAIR_COLOR => "Facial Hair Color".to_string(),
        NODE_SHAVES => "Shaves".to_string(),
        _ => lookup_text(h).unwrap_or_else(|| format!("{h:#010x}")),
    }
}

/// Recursively finds all `CatalogNode*` inside a subtree whose `hash` is in `GROOMING_NODE_HASHES`.
fn find_grooming_nodes(node_ptr: usize, depth: usize, out: &mut Vec<(u32, usize)>) {
    if !is_valid_ptr(node_ptr) || depth > 5 {
        return;
    }
    let Some(h) = rd::<u32>(node_ptr) else { return };
    if (h & 0xFFFF_F000) == 0xBEBE_6000 || h == 0xBEBE_3000 {
        return;
    }
    if GROOMING_NODE_HASHES.contains(&h) {
        out.push((h, node_ptr));
        return; // Don't recurse past the category root when collecting top-level grooming category nodes.
    }
    let kids_ptr = rd::<usize>(node_ptr + 0x18).unwrap_or(0);
    let num_kids = rd::<u16>(node_ptr + 0x20).unwrap_or(0) as usize;
    if is_valid_ptr(kids_ptr) {
        for i in 0..num_kids.min(64) {
            if let Some(child) = rd::<usize>(kids_ptr + i * 8) {
                find_grooming_nodes(child, depth + 1, out);
            }
        }
    }
}

/// Collects all `[u8; 0x18]` `ItemRef`s directly on `node_ptr` and any child subcategories,
/// keyed by `sub_node_hash` (`0` = directly on the category node itself).
fn collect_subtree_items(
    node_ptr: usize,
    depth: usize,
    sub_hash: u32,
    out: &mut HashMap<u32, (Option<[u8; 13]>, Vec<[u8; 0x18]>)>,
    orig_nodes: &HashMap<usize, OrigNodeData>,
) {
    if !is_valid_ptr(node_ptr) || depth > 5 {
        return;
    }
    let (kids_ptr, num_kids, items_ptr, num_items) = if let Some(orig) = orig_nodes.get(&node_ptr) {
        (
            orig.kids as usize,
            orig.num_kids as usize,
            orig.items as usize,
            orig.num_items as usize,
        )
    } else {
        (
            rd::<usize>(node_ptr + 0x18).unwrap_or(0),
            rd::<u16>(node_ptr + 0x20).unwrap_or(0) as usize,
            rd::<usize>(node_ptr + 0x28).unwrap_or(0),
            rd::<u16>(node_ptr + 0x30).unwrap_or(0) as usize,
        )
    };
    let meta = rd::<[u8; 13]>(node_ptr + 4);
    if is_valid_ptr(items_ptr) && num_items > 0 {
        let entry = out.entry(sub_hash).or_insert((meta, Vec::new()));
        if entry.0.is_none() {
            entry.0 = meta;
        }
        for i in 0..num_items.min(2048) {
            if let Some(raw) = rd::<[u8; 0x18]>(items_ptr + i * 0x18) {
                let key = item_ref_key(&raw);
                if key != (0, 0) && !entry.1.iter().any(|r| item_ref_key(r) == key) {
                    entry.1.push(raw);
                }
            }
        }
    }
    if is_valid_ptr(kids_ptr) && num_kids > 0 {
        for i in 0..num_kids.min(64) {
            if let Some(child) = rd::<usize>(kids_ptr + i * 8) {
                if let Some(ch) = rd::<u32>(child) {
                    collect_subtree_items(child, depth + 1, ch, out, orig_nodes);
                }
            }
        }
    }
}

#[inline]
fn item_ref_key(raw: &[u8; 0x18]) -> (u32, u32) {
    let h0 = u32::from_le_bytes([raw[0], raw[1], raw[2], raw[3]]);
    let h1 = u32::from_le_bytes([raw[4], raw[5], raw[6], raw[7]]);
    (h0, h1)
}

fn classify_salon_gender(
    grooming_nodes: &[(u32, usize)],
    orig_nodes: &HashMap<usize, OrigNodeData>,
) -> SalonGender {
    let has_makeup = grooming_nodes
        .iter()
        .any(|&(h, _)| matches!(h, NODE_MAKEUP | NODE_MANICURE));
    let has_facial = grooming_nodes
        .iter()
        .any(|&(h, _)| matches!(h, NODE_FACIAL_HAIR | NODE_FACIAL_HAIR_COLOR | NODE_SHAVES));
    if has_makeup && !has_facial {
        return SalonGender::Female;
    }
    if has_facial && !has_makeup {
        return SalonGender::Male;
    }
    if has_makeup && has_facial {
        return SalonGender::Unisex;
    }
    // Fallback: inspect `ItemDef` slots of items inside the root's grooming nodes.
    let mut saw_makeup = false;
    let mut saw_beard = false;
    for &(_, ptr) in grooming_nodes {
        let mut items = HashMap::new();
        collect_subtree_items(ptr, 0, 0, &mut items, orig_nodes);
        for (_, (_, refs)) in items {
            for r in refs.iter().take(16) {
                let (h0, h1) = item_ref_key(r);
                for h in [h0, h1] {
                    if let Some(sl) = clothing::item_def_slot(h) {
                        if matches!(
                            sl,
                            SLOT_MAKEUP_BLUSH
                                | SLOT_MAKEUP_EYELINER
                                | SLOT_MAKEUP_EYESHADOW
                                | SLOT_MAKEUP_LIPSTICK
                                | SLOT_FINGERNAILS
                        ) {
                            saw_makeup = true;
                        } else if sl == SLOT_BEARD {
                            saw_beard = true;
                        }
                    }
                }
            }
        }
    }
    match (saw_makeup, saw_beard) {
        (true, false) => SalonGender::Female,
        (false, true) => SalonGender::Male,
        _ => SalonGender::Unisex,
    }
}

fn backup_node_if_needed(st: &mut SalonCatalogState, node_ptr: usize) {
    if st.orig_nodes.contains_key(&node_ptr) || !is_valid_ptr(node_ptr) {
        return;
    }
    unsafe {
        let n = &*(node_ptr as *const CatalogNode);
        st.orig_nodes.insert(
            node_ptr,
            OrigNodeData {
                kids: n.kids,
                num_kids: n.num_kids,
                cap_kids: n.cap_kids,
                items: n.items,
                num_items: n.num_items,
                cap_items: n.cap_items,
            },
        );
    }
}

fn restore_all_nodes(st: &mut SalonCatalogState) {
    for (&node_ptr, orig) in &st.orig_nodes {
        if !is_valid_ptr(node_ptr) {
            continue;
        }
        unsafe {
            let n = &mut *(node_ptr as *mut CatalogNode);
            n.kids = orig.kids;
            n.num_kids = orig.num_kids;
            n.cap_kids = orig.cap_kids;
            n.items = orig.items;
            n.num_items = orig.num_items;
            n.cap_items = orig.cap_items;
        }
    }
    st.merged_enabled = false;
}

/// Scans `CatalogTree` (`[base + 0x0ABB_8E50]`), dumps every discovered salon catalog once for
/// verification, and merges/restores grooming `CatalogNode`s according to `ALL_SALONS_ON`.
pub fn sync_catalog_tree() {
    let b = base();
    if b == 0 {
        return;
    }
    let Some(tree) = rd::<usize>(b + RVA_CATALOG_TREE) else {
        return;
    };
    if !is_valid_ptr(tree) {
        return;
    }
    let Some(roots_ptr) = rd::<usize>(tree + 0x10) else {
        return;
    };
    let num_roots = rd::<u16>(tree + 0x18).unwrap_or(0) as usize;
    if !is_valid_ptr(roots_ptr) || num_roots == 0 || num_roots > 4096 {
        return;
    }

    let active_is_male = player_ped()
        .and_then(|p| {
            let w: Vec<u32> = clothing::worn(p).into_iter().map(|x| x.item).collect();
            identify_protagonist(p, &w)
        })
        .is_some_and(|slot| slot.is_male());

    let want_merge = ALL_SALONS_ON.load(Ordering::Acquire);
    let sig = ((roots_ptr as u64) << 16) ^ (num_roots as u64);

    with_state(|st| {
        if st.dumped_sig == sig
            && st.merged_sig == sig
            && st.merged_enabled == want_merge
            && (!want_merge || !st.has_unisex_salon || st.merged_for_male == active_is_male)
        {
            return;
        }

        // First discover every salon/barber/makeup CatalogRoot in CatalogTree.
        let mut salons: Vec<(u32, SalonGender, Vec<(u32, usize)>)> = Vec::new();
        for i in 0..num_roots {
            let r_ptr = roots_ptr + i * size_of::<CatalogRoot>();
            let Some(root_hash) = rd::<u32>(r_ptr) else { continue };
            if root_hash == CAT_WARDROBE_LUCIA || root_hash == CAT_WARDROBE_JASON {
                continue;
            }
            let kids_ptr = rd::<usize>(r_ptr + 0x08).unwrap_or(0);
            let num_kids = rd::<u16>(r_ptr + 0x10).unwrap_or(0) as usize;
            if !is_valid_ptr(kids_ptr) || num_kids == 0 {
                continue;
            }
            let mut gnodes = Vec::new();
            for k in 0..num_kids.min(64) {
                if let Some(child) = rd::<usize>(kids_ptr + k * 8) {
                    find_grooming_nodes(child, 0, &mut gnodes);
                }
            }
            if !gnodes.is_empty() {
                let gender = classify_salon_gender(&gnodes, &st.orig_nodes);
                st.salon_root_hashes.insert(root_hash);
                salons.push((root_hash, gender, gnodes));
            }
        }

        // One-time detailed diagnostic dump per CatalogTree signature.
        if st.dumped_sig != sig {
            st.dumped_sig = sig;
            log(&format!(
                "catalog: scanned CatalogTree roots={num_roots}, discovered {} salon/barber roots",
                salons.len()
            ));
            for (rhash, gender, gnodes) in &salons {
                let rname = lookup_text(*rhash).unwrap_or_default();
                let mut parts = Vec::new();
                for &(nh, nptr) in gnodes {
                    let mut sub = HashMap::new();
                    collect_subtree_items(nptr, 0, 0, &mut sub, &st.orig_nodes);
                    let total_items: usize = sub.values().map(|(_, v)| v.len()).sum();
                    parts.push(format!(
                        "{}({:#010x}: {} subs, {} items)",
                        node_hash_label(nh),
                        nh,
                        sub.len(),
                        total_items
                    ));
                }
                log(&format!(
                    "  salon root={rhash:#010x} '{rname}' gender={gender:?} -> {}",
                    parts.join(", ")
                ));
                // Log up to 2 sample ItemRefs per grooming category for the first 3 salon roots.
                for &(nh, nptr) in gnodes.iter().take(4) {
                    let mut sub = HashMap::new();
                    collect_subtree_items(nptr, 0, 0, &mut sub, &st.orig_nodes);
                    if let Some((&sh, (_, refs))) = sub.iter().next() {
                        for raw in refs.iter().take(2) {
                            let w: [u32; 6] = [
                                u32::from_le_bytes([raw[0], raw[1], raw[2], raw[3]]),
                                u32::from_le_bytes([raw[4], raw[5], raw[6], raw[7]]),
                                u32::from_le_bytes([raw[8], raw[9], raw[10], raw[11]]),
                                u32::from_le_bytes([raw[12], raw[13], raw[14], raw[15]]),
                                u32::from_le_bytes([raw[16], raw[17], raw[18], raw[19]]),
                                u32::from_le_bytes([raw[20], raw[21], raw[22], raw[23]]),
                            ];
                            let sl0 = clothing::item_def_slot(w[0]).unwrap_or(0);
                            let sl1 = clothing::item_def_slot(w[1]).unwrap_or(0);
                            let t0 = lookup_text(w[0]).unwrap_or_default();
                            let t1 = lookup_text(w[1]).unwrap_or_default();
                            log(&format!(
                                "    sample {} sub={sh:#010x}: [{:#010x},{:#010x},{:#010x},{:#010x},{:#010x},{:#010x}] sl0={sl0:#010x} sl1={sl1:#010x} txt='{t0}'/'{t1}'",
                                node_hash_label(nh),
                                w[0], w[1], w[2], w[3], w[4], w[5]
                            ));
                        }
                    }
                }
            }
        }

        if !want_merge {
            if st.merged_enabled {
                restore_all_nodes(st);
                log("catalog: All Styles at Every Salon OFF -> restored stock salon catalogs");
            }
            st.merged_sig = sig;
            return;
        }

        if salons.is_empty() {
            st.merged_sig = sig;
            return;
        }

        // Build per-gender union pools for each grooming category hash:
        // (gender_bucket: bool /* is_male */, cat_hash: u32) -> Map<sub_hash, (meta, Vec<ItemRef>)>
        let mut pools: HashMap<(bool, u32), HashMap<u32, (Option<[u8; 13]>, Vec<[u8; 0x18]>)>> =
            HashMap::new();

        for &(_, gender, ref gnodes) in &salons {
            for &(cat_hash, node_ptr) in gnodes {
                let mut local = HashMap::new();
                collect_subtree_items(node_ptr, 0, 0, &mut local, &st.orig_nodes);
                // Decide which gender bucket(s) this grooming category contributes to.
                let targets: &[bool] = match cat_hash {
                    NODE_MAKEUP => &[false],
                    NODE_FACIAL_HAIR | NODE_FACIAL_HAIR_COLOR | NODE_SHAVES => &[true],
                    _ => match gender {
                        SalonGender::Female => &[false],
                        SalonGender::Male => &[true],
                        SalonGender::Unisex => &[active_is_male],
                    },
                };
                for &is_m in targets {
                    let bucket = pools.entry((is_m, cat_hash)).or_default();
                    for (sub_h, (meta, refs)) in &local {
                        let e = bucket.entry(*sub_h).or_insert((*meta, Vec::new()));
                        if e.0.is_none() {
                            e.0 = *meta;
                        }
                        for r in refs {
                            let k = item_ref_key(r);
                            if !e.1.iter().any(|x| item_ref_key(x) == k) {
                                e.1.push(*r);
                            }
                        }
                    }
                }
            }
        }

        // Apply merged pools onto every matching grooming node in every salon root.
        let mut updated_nodes = 0usize;
        for &(_, gender, ref gnodes) in &salons {
            for &(cat_hash, node_ptr) in gnodes {
                let is_m = match cat_hash {
                    NODE_MAKEUP => false,
                    NODE_FACIAL_HAIR | NODE_FACIAL_HAIR_COLOR | NODE_SHAVES => true,
                    _ => match gender {
                        SalonGender::Female => false,
                        SalonGender::Male => true,
                        SalonGender::Unisex => active_is_male,
                    },
                };
                let Some(pool) = pools.get(&(is_m, cat_hash)) else {
                    continue;
                };
                if pool.is_empty() {
                    continue;
                }

                backup_node_if_needed(st, node_ptr);
                let orig = st.orig_nodes[&node_ptr];

                // Case 1: direct items on the category node itself (`sub_hash == 0`).
                if let Some((_, direct_refs)) = pool.get(&0) {
                    if direct_refs.len() > orig.num_items as usize {
                        let leaked: &'static mut [[u8; 0x18]] =
                            Box::leak(direct_refs.clone().into_boxed_slice());
                        let len = leaked.len().min(u16::MAX as usize) as u16;
                        unsafe {
                            let n = &mut *(node_ptr as *mut CatalogNode);
                            n.items = leaked.as_mut_ptr();
                            n.num_items = len;
                            n.cap_items = len;
                        }
                        updated_nodes += 1;
                    }
                }

                // Case 2: subcategories (`sub_hash != 0`) under this category node.
                let sub_entries: Vec<(u32, Option<[u8; 13]>, Vec<[u8; 0x18]>)> = pool
                    .iter()
                    .filter(|&(&sh, _)| sh != 0)
                    .map(|(&sh, (m, v))| (sh, *m, v.clone()))
                    .collect();
                if !sub_entries.is_empty() {
                    let mut existing_kids: Vec<*mut CatalogNode> = Vec::new();
                    let mut existing_map: HashMap<u32, usize> = HashMap::new();
                    if is_valid_ptr(orig.kids as usize) {
                        for i in 0..(orig.num_kids as usize).min(64) {
                            if let Some(cp) = rd::<usize>(orig.kids as usize + i * 8) {
                                if is_valid_ptr(cp) {
                                    if let Some(ch) = rd::<u32>(cp) {
                                        existing_map.insert(ch, cp);
                                    }
                                    existing_kids.push(cp as *mut CatalogNode);
                                }
                            }
                        }
                    }

                    let mut kids_grew = false;
                    for (sh, meta_opt, refs) in sub_entries {
                        if refs.is_empty() {
                            continue;
                        }
                        if let Some(&child_ptr) = existing_map.get(&sh) {
                            backup_node_if_needed(st, child_ptr);
                            let c_orig = st.orig_nodes[&child_ptr];
                            if refs.len() > c_orig.num_items as usize {
                                let leaked: &'static mut [[u8; 0x18]] =
                                    Box::leak(refs.into_boxed_slice());
                                let len = leaked.len().min(u16::MAX as usize) as u16;
                                unsafe {
                                    let cn = &mut *(child_ptr as *mut CatalogNode);
                                    cn.items = leaked.as_mut_ptr();
                                    cn.num_items = len;
                                    cn.cap_items = len;
                                }
                                updated_nodes += 1;
                            }
                        } else {
                            // Synthesize missing subcategory node with merged real ItemRefs.
                            let leaked_items: &'static mut [[u8; 0x18]] =
                                Box::leak(refs.into_boxed_slice());
                            let len = leaked_items.len().min(u16::MAX as usize) as u16;
                            let new_node = Box::leak(Box::new(CatalogNode {
                                hash: sh,
                                meta: meta_opt.unwrap_or([0u8; 13]),
                                _pad0: [0u8; 7],
                                kids: std::ptr::null_mut(),
                                num_kids: 0,
                                cap_kids: 0,
                                _pad1: 0,
                                items: leaked_items.as_mut_ptr(),
                                num_items: len,
                                cap_items: len,
                                _pad2: 0,
                            }));
                            existing_kids.push(new_node as *mut CatalogNode);
                            kids_grew = true;
                            updated_nodes += 1;
                        }
                    }

                    if kids_grew {
                        let leaked_kids: &'static mut [*mut CatalogNode] =
                            Box::leak(existing_kids.into_boxed_slice());
                        let klen = leaked_kids.len().min(u16::MAX as usize) as u16;
                        unsafe {
                            let n = &mut *(node_ptr as *mut CatalogNode);
                            n.kids = leaked_kids.as_mut_ptr();
                            n.num_kids = klen;
                            n.cap_kids = klen;
                        }
                    }
                }
            }
        }

        st.merged_sig = sig;
        st.merged_enabled = true;
        st.merged_for_male = active_is_male;
        st.has_unisex_salon = salons.iter().any(|&(_, g, _)| g == SalonGender::Unisex);
        log(&format!(
            "catalog: merged all-salon styles (salons={}, updated_nodes={}, active_male={active_is_male}, unisex={})",
            salons.len(),
            updated_nodes,
            st.has_unisex_salon
        ));
    });
}

/// Detour of `RVA_CAT_SUBCATS` (`0x03E9_B500`).
unsafe extern "win64" fn hook_cat_subcats(catalog: u32, path_arr: usize, flags: u32) -> usize {
    let now = now_ms();
    LAST_ANY_SHOP_CAT_MS.store(now, Ordering::Release);
    LAST_ANY_SHOP_CAT_HASH.store(catalog, Ordering::Release);

    sync_catalog_tree();

    if matches!(catalog, CAT_WARDROBE_LUCIA | CAT_WARDROBE_JASON) {
        LAST_WARDROBE_CAT_MS.store(now, Ordering::Release);
    }

    let is_salon = with_state(|st| st.salon_root_hashes.contains(&catalog));
    if is_salon {
        let prev = LAST_SALON_CAT_HASH.swap(catalog, Ordering::AcqRel);
        if prev != catalog || now.saturating_sub(LAST_SALON_CAT_MS.load(Ordering::Relaxed)) > 5000 {
            log(&format!("salon: entered/queried salon catalog {catalog:#010x}"));
        }
        LAST_SALON_CAT_MS.store(now, Ordering::Release);
    }

    let orig = ORIG_CAT_SUBCATS.load(Ordering::Acquire);
    if orig != 0 {
        let f: unsafe extern "win64" fn(u32, usize, u32) -> usize =
            unsafe { std::mem::transmute(orig) };
        unsafe { f(catalog, path_arr, flags) }
    } else {
        0
    }
}

/// Detour of `RVA_UI_PUSH_EVENT` (`0x01B9_6760`).
/// Tracks live `SHOP_MENU` (`0x4CE0_2008`) open/exit state reliably for Wardrobe, Body Studio,
/// and Salons without swallowing any event.
unsafe extern "win64" fn hook_ui_push_event(mgr: usize, channel: u32, ev: usize) {
    if channel == SHOP_MENU_APP_HASH && is_valid_ptr(ev) {
        if let Some(words) = rd::<[u32; 6]>(ev) {
            let ev_id = words[0];
            let p1 = words[1];
            let p2 = words[2];
            let is_exit = (ev_id == EV_ITEM_SELECTED && (p2 == HK_EXIT_LO || p2 == HK_EXIT_KEPT))
                || ((ev_id == EV_HOTKEY_ACTION || ev_id == EV_SCREEN_HOTKEY)
                    && (p1 == HK_EXIT_LO || p1 == HK_EXIT_KEPT || p2 == HK_EXIT_LO || p2 == HK_EXIT_KEPT));
            if is_exit {
                if IN_SHOP_MENU.swap(false, Ordering::AcqRel) {
                    log("shop: SHOP_MENU closed");
                }
                LAST_SHOP_EXIT_MS.store(now_ms(), Ordering::Release);
            } else if !IN_SHOP_MENU.swap(true, Ordering::AcqRel) {
                log(&format!("shop: SHOP_MENU active (ev={ev_id:#010x})"));
            }
        }
    }
    let orig = ORIG_UI_PUSH_EVENT.load(Ordering::Acquire);
    if orig != 0 {
        let f: unsafe extern "win64" fn(usize, u32, usize) =
            unsafe { std::mem::transmute(orig) };
        unsafe { f(mgr, channel, ev) };
    }
}
