//! Salon Hairstyle & Makeup Retention Engine (`salon-plus.ini` persistence + live diff observer
//! + atomic restoration after sleep, shower, freshen up, or "Get Dressed").

use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};

use crate::clothing::{
    BASE_VARIANT, SLOT_BEARD, SLOT_BEARDCOLOR, SLOT_BROWS, SLOT_BROWSCOLOR, SLOT_HAIR,
    SLOT_HAIRCOLOR, SLOT_LASHES, SLOT_LASHESCOLOR, SLOT_MAKEUP_LASHES_COLOR, Step, WornPiece,
    count_clothing_pieces, extract_clothing_map, is_grooming_slot, is_makeup_slot, is_nail_slot,
    item_def_exists, put_pieces_atomic, slot_label, target_peds_for_protag, worn,
};
use crate::detour;
use crate::rva::{
    ENTRY_REGISTER_PROMPT, ProtagSlot, RVA_REGISTER_PROMPT, identify_protagonist,
    is_shop_menu_active, log, lookup_text, now_ms,
};
use crate::salon_catalog;

// Verified native prompt text hashes (`data.rpf` / `08d17348`).
const TXT_REMOVE_MAKEUP: u32 = 0xF8C0_D865;
const TXT_REMOVE_POLISH: u32 = 0xEF36_4213;
const TXT_GET_DRESSED_1: u32 = 0x5975_8D8D;
const TXT_GET_DRESSED_2: u32 = 0x4C69_8EA3;
const TXT_SLEEP_1: u32 = 0x0778_2097;
const TXT_SLEEP_2: u32 = 0xFF0D_FD7B;
const TXT_SHOWER_1: u32 = 0x0964_EB17;
const TXT_SHOWER_2: u32 = 0x5181_EBCA;
const TXT_FRESHEN_UP: u32 = 0x1E15_1D3C;
const TXT_MIRROR: u32 = 0x2DF5_DFCD;

static RETAIN_ON: AtomicBool = AtomicBool::new(true);
static ORIG_REGISTER_PROMPT: AtomicUsize = AtomicUsize::new(0);
static LAST_REMOVE_MAKEUP_PROMPT_MS: AtomicU64 = AtomicU64::new(0);
static LAST_REMOVE_POLISH_PROMPT_MS: AtomicU64 = AtomicU64::new(0);
static LAST_GET_DRESSED_PROMPT_MS: AtomicU64 = AtomicU64::new(0);

#[derive(Default)]
struct ProtagPersist {
    /// Saved salon/grooming pieces: `slot_hash -> (item_hash, variant_hash)`.
    saved_grooming: BTreeMap<u32, (u32, u32)>,
    /// Last observed full worn list for diff logging and shower/dressed transition detection.
    last_worn: Vec<WornPiece>,
    /// Last observed clothing/accessory map (`slot -> (item, variant)`).
    last_cloth_map: BTreeMap<u32, (u32, u32)>,
    /// Last observed grooming map (`slot -> (item, variant)`).
    last_grooming_map: BTreeMap<u32, (u32, u32)>,
    /// Last observed clothing piece count.
    last_cloth_count: usize,
    /// True if clothes were stripped alongside hair/makeup loss (e.g. entered shower/bed) and
    /// we are waiting for clothes to come back ("Get Dressed" / shower finish) before restoring.
    waiting_for_dressed: bool,
    /// Earliest timestamp (ms) at which we may submit the next atomic restore.
    next_restore_ms: u64,
    /// Consecutive restore attempt counter for the current drift signature.
    restore_attempts: u8,
    /// Hash signature of the current drift so backoff resets on a fresh drift.
    last_drift_sig: u64,
    /// Grooming snapshot taken when entering `SHOP_MENU`, so previewing & backing out
    /// or dressing in Wardrobe after a shower never overwrites the saved salon look.
    pre_shop_grooming: BTreeMap<u32, (u32, u32)>,
    /// True if a Wardrobe clothing/outfit change occurred during this session and triggered
    /// grooming protection (prevents `in_capture_window` from overwriting `saved_grooming` with
    /// the Xbox title's reverted default look!).
    cloth_wiped_in_shop: bool,
    /// Pending timestamp (ms) for an in-Wardrobe grooming restore after a clothing change.
    pending_in_shop_restore_ms: u64,
    /// Suppresses treating our own restore commit as a fresh Body Studio edit.
    ignore_save_until_ms: u64,
    /// Short settle window after leaving `SHOP_MENU` to capture final committed salon/Body Studio look.
    capture_after_shop_until_ms: u64,
    /// Was `SHOP_MENU` open on the previous tick?
    was_in_shop_menu: bool,
    /// Timestamp when `SHOP_MENU` was last seen open.
    last_in_shop_menu_ms: u64,
}

struct PersistState {
    per_protag: [ProtagPersist; 4],
    seen_prompts: HashSet<(u32, u32)>,
    loaded_ini: bool,
}

static STATE: Mutex<Option<PersistState>> = Mutex::new(None);

fn with_state<R>(f: impl FnOnce(&mut PersistState) -> R) -> R {
    let mut g = STATE.lock().unwrap_or_else(|e| e.into_inner());
    let st = g.get_or_insert_with(|| PersistState {
        per_protag: [
            ProtagPersist::default(),
            ProtagPersist::default(),
            ProtagPersist::default(),
            ProtagPersist::default(),
        ],
        seen_prompts: HashSet::new(),
        loaded_ini: false,
    });
    f(st)
}

pub fn set_retain_enabled(on: bool) {
    RETAIN_ON.store(on, Ordering::Release);
    save_ini();
}

pub fn is_retain_enabled() -> bool {
    RETAIN_ON.load(Ordering::Acquire)
}

fn ini_path() -> PathBuf {
    PathBuf::from("salon-plus.ini")
}

pub fn load_ini() {
    let Ok(content) = fs::read_to_string(ini_path()) else {
        with_state(|st| st.loaded_ini = true);
        return;
    };
    with_state(|st| {
        st.loaded_ini = true;
        let mut cur_section = String::new();
        for raw_line in content.lines() {
            let line = raw_line.trim();
            if line.is_empty() || line.starts_with('#') || line.starts_with(';') {
                continue;
            }
            if line.starts_with('[') && line.ends_with(']') {
                cur_section = line[1..line.len() - 1].trim().to_ascii_lowercase();
                continue;
            }
            let Some((k, v)) = line.split_once('=') else {
                continue;
            };
            let key = k.trim().to_ascii_lowercase();
            let val = v.trim();
            if cur_section == "settings" {
                let on = matches!(val.to_ascii_lowercase().as_str(), "1" | "true" | "on" | "yes");
                if key == "retain" {
                    RETAIN_ON.store(on, Ordering::Release);
                } else if key == "all_salons" {
                    salon_catalog::set_all_salons_enabled(on);
                }
                continue;
            }
            let protag = match cur_section.as_str() {
                "lucia" => Some(ProtagSlot::Lucia),
                "mandy" => Some(ProtagSlot::Mandy),
                "vicky" => Some(ProtagSlot::Vicky),
                "jason" => Some(ProtagSlot::Jason),
                _ => None,
            };
            let Some(slot_id) = protag else { continue };
            let Ok(slot_hash) = u32::from_str_radix(key.trim_start_matches("0x"), 16) else {
                continue;
            };
            if !is_grooming_slot(slot_hash) {
                continue;
            }
            let (item_s, var_s) = val.split_once(':').unwrap_or((val, "44e21c90"));
            let Ok(item) = u32::from_str_radix(item_s.trim().trim_start_matches("0x"), 16) else {
                continue;
            };
            let var = u32::from_str_radix(var_s.trim().trim_start_matches("0x"), 16)
                .unwrap_or(BASE_VARIANT);
            if item != 0 {
                st.per_protag[slot_id as usize]
                    .saved_grooming
                    .insert(slot_hash, (item, var));
            }
        }
        let summary: Vec<String> = ProtagSlot::ALL
            .iter()
            .map(|&p| format!("{}={}", p.key_name(), st.per_protag[p as usize].saved_grooming.len()))
            .collect();
        log(&format!(
            "ini: loaded salon-plus.ini (retain={}, all_salons={}, saved: {})",
            RETAIN_ON.load(Ordering::Relaxed),
            salon_catalog::is_all_salons_enabled(),
            summary.join(", ")
        ));
    });
}

pub fn save_ini() {
    let text = with_state(|st| {
        let mut out = String::new();
        out.push_str("; Salon Plus configuration and saved salon hairstyle/makeup looks\n");
        out.push_str("[settings]\n");
        out.push_str(&format!(
            "retain={}\n",
            if RETAIN_ON.load(Ordering::Acquire) { 1 } else { 0 }
        ));
        out.push_str(&format!(
            "all_salons={}\n",
            if salon_catalog::is_all_salons_enabled() { 1 } else { 0 }
        ));
        for p in ProtagSlot::ALL {
            let map = &st.per_protag[p as usize].saved_grooming;
            if map.is_empty() {
                continue;
            }
            out.push_str(&format!("\n[{}]\n", p.key_name()));
            for (&slot_hash, &(item, var)) in map {
                out.push_str(&format!(
                    "0x{slot_hash:08x}=0x{item:08x}:0x{var:08x} ; {}\n",
                    slot_label(slot_hash)
                ));
            }
        }
        out
    });
    let _ = fs::write(ini_path(), text);
}

pub fn install_hooks(game_base: usize) {
    let target = game_base + RVA_REGISTER_PROMPT;
    match unsafe {
        detour::detour_or_chain(
            target,
            ENTRY_REGISTER_PROMPT,
            &[],
            hook_register_prompt as *const () as usize,
            &ORIG_REGISTER_PROMPT,
        )
    } {
        Ok(mode) => log(&format!(
            "hook OK: RegisterPrompt (+{RVA_REGISTER_PROMPT:#x}) [{mode}]"
        )),
        Err(e) => log(&format!(
            "hook FAILED: RegisterPrompt (+{RVA_REGISTER_PROMPT:#x}): {e}"
        )),
    }
}

/// Passive read-only observer of `RegisterPromptImpl` (`0x143758B00`).
/// Logs safehouse/salon interaction prompts once and tracks `"Get Dressed"`, `"Remove Makeup"`,
/// and `"Remove Polish"` prompt activity.
unsafe extern "win64" fn hook_register_prompt(
    out_handle: usize,
    action_hash: u32,
    text_hash: u32,
    arg4: u64,
    flags: u64,
) -> usize {
    let now = now_ms();
    for h in [action_hash, text_hash] {
        match h {
            TXT_REMOVE_MAKEUP => LAST_REMOVE_MAKEUP_PROMPT_MS.store(now, Ordering::Release),
            TXT_REMOVE_POLISH => LAST_REMOVE_POLISH_PROMPT_MS.store(now, Ordering::Release),
            TXT_GET_DRESSED_1 | TXT_GET_DRESSED_2 => {
                LAST_GET_DRESSED_PROMPT_MS.store(now, Ordering::Release);
            }
            _ => {}
        }
    }

    let is_interesting_hash = [action_hash, text_hash].iter().any(|&h| {
        matches!(
            h,
            TXT_REMOVE_MAKEUP
                | TXT_REMOVE_POLISH
                | TXT_GET_DRESSED_1
                | TXT_GET_DRESSED_2
                | TXT_SLEEP_1
                | TXT_SLEEP_2
                | TXT_SHOWER_1
                | TXT_SHOWER_2
                | TXT_FRESHEN_UP
                | TXT_MIRROR
        )
    });
    let need_log = with_state(|st| st.seen_prompts.insert((action_hash, text_hash)));
    if need_log {
        let resolved = lookup_text(text_hash)
            .or_else(|| lookup_text(action_hash))
            .unwrap_or_default();
        let low = resolved.to_ascii_lowercase();
        let interesting_text = low.contains("mirror")
            || low.contains("shower")
            || low.contains("freshen")
            || low.contains("dress")
            || low.contains("sleep")
            || low.contains("makeup")
            || low.contains("polish")
            || low.contains("hair")
            || low.contains("salon")
            || low.contains("barber")
            || low.contains("wardrobe");
        if is_interesting_hash || interesting_text {
            log(&format!(
                "prompt: action={action_hash:#010x} text={text_hash:#010x} '{resolved}' flags={flags:#x}"
            ));
        }
    }

    let orig = ORIG_REGISTER_PROMPT.load(Ordering::Acquire);
    if orig != 0 {
        let f: unsafe extern "win64" fn(usize, u32, u32, u64, u64) -> usize =
            unsafe { std::mem::transmute(orig) };
        unsafe { f(out_handle, action_hash, text_hash, arg4, flags) }
    } else {
        0
    }
}

fn extract_grooming_map(worn_list: &[WornPiece]) -> BTreeMap<u32, (u32, u32)> {
    let mut map = BTreeMap::new();
    for w in worn_list {
        if is_grooming_slot(w.slot) {
            map.insert(w.slot, (w.item, w.variant));
        }
    }
    map
}

fn compute_drift_sig(cur: &BTreeMap<u32, (u32, u32)>, saved: &BTreeMap<u32, (u32, u32)>) -> u64 {
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    for (&slot, &(item, var)) in saved {
        let c = cur.get(&slot).copied().unwrap_or((0, 0));
        if c != (item, var) {
            h ^= (slot as u64) << 32 | (item as u64);
            h = h.wrapping_mul(0x0000_0100_0000_01b3);
            h ^= (c.0 as u64) << 32 | (c.1 as u64);
            h = h.wrapping_mul(0x0000_0100_0000_01b3);
        }
    }
    h
}

fn build_restore_steps(
    cur_grooming: &BTreeMap<u32, (u32, u32)>,
    saved_grooming: &BTreeMap<u32, (u32, u32)>,
) -> (Vec<Step>, Vec<String>) {
    let mut steps = Vec::new();
    let mut changed_labels = Vec::new();
    let mut touched_slots = HashSet::new();

    for (&slot, &(saved_item, saved_var)) in saved_grooming {
        let cur = cur_grooming.get(&slot).copied();
        if cur == Some((saved_item, saved_var)) {
            continue;
        }
        if !item_def_exists(saved_item) {
            continue;
        }
        if let Some((cur_item, cur_var)) = cur {
            steps.push(Step {
                item: cur_item,
                variant: cur_var,
                add: false,
            });
        }
        steps.push(Step {
            item: saved_item,
            variant: saved_var,
            add: true,
        });
        touched_slots.insert(slot);
        changed_labels.push(format!(
            "{}({:#010x}->{:#010x})",
            slot_label(slot),
            cur.map(|x| x.0).unwrap_or(0),
            saved_item
        ));
    }

    // Re-submit companion strand pieces when a strand color slot was restored so the Xbox title
    // immediately re-evaluates the strand dye LUT even if the base hair/lash/brow/beard hash matched.
    for &(color_slot, strand_slot) in &[
        (SLOT_HAIRCOLOR, SLOT_HAIR),
        (SLOT_BROWSCOLOR, SLOT_BROWS),
        (SLOT_LASHESCOLOR, SLOT_LASHES),
        (SLOT_MAKEUP_LASHES_COLOR, SLOT_LASHES),
        (SLOT_BEARDCOLOR, SLOT_BEARD),
    ] {
        if touched_slots.contains(&color_slot) && !touched_slots.contains(&strand_slot) {
            if let Some(&(s_item, s_var)) = saved_grooming
                .get(&strand_slot)
                .or_else(|| cur_grooming.get(&strand_slot))
            {
                if s_item != 0 && item_def_exists(s_item) {
                    steps.push(Step {
                        item: s_item,
                        variant: s_var,
                        add: true,
                    });
                    touched_slots.insert(strand_slot);
                }
            }
        }
    }

    (steps, changed_labels)
}

/// Runs on the Xbox title's script thread while `RVA_NATIVES_LOCK` is held (~every 150ms).
pub fn tick_locked(ped: usize) {
    let now = now_ms();
    let cur_worn = worn(ped);
    if cur_worn.is_empty() {
        return;
    }
    let item_ids: Vec<u32> = cur_worn.iter().map(|w| w.item).collect();
    let Some(protag) = identify_protagonist(ped, &item_ids) else {
        return;
    };

    let in_shop_menu = salon_catalog::is_shop_menu_open() || is_shop_menu_active();
    let in_wardrobe = in_shop_menu && salon_catalog::is_wardrobe_session();
    let cur_grooming = extract_grooming_map(&cur_worn);
    let cur_cloth_map = extract_clothing_map(&cur_worn);
    let cur_cloth_count = count_clothing_pieces(&cur_worn);

    let mut need_save_ini = false;
    let mut pending_steps: Vec<Step> = Vec::new();
    let mut pending_reason: Option<String> = None;
    let mut apply_to_all_targets = false;

    with_state(|st| {
        let pp = &mut st.per_protag[protag as usize];
        let cloth_changed = !pp.last_worn.is_empty() && cur_cloth_map != pp.last_cloth_map;
        let grooming_changed = !pp.last_worn.is_empty() && cur_grooming != pp.last_grooming_map;

        // Log any grooming or major clothing transitions for live verification.
        if !pp.last_worn.is_empty() && pp.last_worn != cur_worn {
            let mut added = Vec::new();
            let mut removed = Vec::new();
            for w in &cur_worn {
                if !pp.last_worn.contains(w) && is_grooming_slot(w.slot) {
                    added.push(format!(
                        "+{}({:#010x}:{:#010x})",
                        slot_label(w.slot),
                        w.item,
                        w.variant
                    ));
                }
            }
            for w in &pp.last_worn {
                if !cur_worn.contains(w) && is_grooming_slot(w.slot) {
                    removed.push(format!(
                        "-{}({:#010x}:{:#010x})",
                        slot_label(w.slot),
                        w.item,
                        w.variant
                    ));
                }
            }
            if !added.is_empty() || !removed.is_empty() || cloth_changed || pp.last_cloth_count != cur_cloth_count {
                log(&format!(
                    "diff [{}] shop={in_shop_menu} wardrobe={in_wardrobe} cloth={}->{}(chg={cloth_changed}) {} {}",
                    protag.key_name(),
                    pp.last_cloth_count,
                    cur_cloth_count,
                    removed.join(" "),
                    added.join(" ")
                ));
            }
        }

        if in_shop_menu {
            if !pp.was_in_shop_menu {
                pp.pre_shop_grooming = cur_grooming.clone();
                pp.cloth_wiped_in_shop = false;
                pp.pending_in_shop_restore_ms = 0;
            }
            pp.last_in_shop_menu_ms = now;
        }
        let just_left_shop = pp.was_in_shop_menu && !in_shop_menu;
        if just_left_shop {
            pp.pending_in_shop_restore_ms = 0;
            if pp.cloth_wiped_in_shop {
                // Clothing change inside Wardrobe wiped grooming — do NOT capture the wiped look!
                pp.capture_after_shop_until_ms = 0;
                pp.restore_attempts = 0;
                pp.next_restore_ms = now.saturating_add(250);
            } else {
                pp.capture_after_shop_until_ms = now.saturating_add(1600);
            }
        }
        let in_capture_window = !in_shop_menu && now <= pp.capture_after_shop_until_ms;
        let recently_in_shop = in_shop_menu
            || in_capture_window
            || (!pp.cloth_wiped_in_shop && now.saturating_sub(pp.last_in_shop_menu_ms) < 2500)
            || now.saturating_sub(salon_catalog::last_salon_activity_ms()) < 4000
            || (!pp.cloth_wiped_in_shop && now.saturating_sub(salon_catalog::last_shop_exit_ms()) < 2500);
        pp.was_in_shop_menu = in_shop_menu;

        // 0. Live Wardrobe protection & instant Body Studio save:
        //    - Pure grooming edits in Body Studio (`grooming_changed && !cloth_changed`) save IMMEDIATELY
        //      to `saved_grooming` + `salon-plus.ini` so switching to Outfits/Tops in the SAME
        //      Wardrobe session already has the new hair/makeup/nails protected!
        //    - Clothing/outfit swaps inside Wardrobe (`cloth_changed`) NEVER overwrite `saved_grooming`;
        //      instead they immediately restore `saved_grooming` on BOTH the player ped AND the
        //      Wardrobe preview clone ped!
        if in_wardrobe {
            if cloth_changed && RETAIN_ON.load(Ordering::Acquire) && !pp.saved_grooming.is_empty() {
                pp.cloth_wiped_in_shop = true;
                pp.pending_in_shop_restore_ms = now.saturating_add(220);
                pp.restore_attempts = 0;
                log(&format!(
                    "wardrobe [{}]: clothing changed -> protecting {} saved grooming piece(s)",
                    protag.key_name(),
                    pp.saved_grooming.len()
                ));
            } else if grooming_changed
                && !cloth_changed
                && pp.pending_in_shop_restore_ms == 0
                && now >= pp.ignore_save_until_ms
                && !cur_grooming.is_empty()
            {
                pp.saved_grooming = cur_grooming.clone();
                pp.cloth_wiped_in_shop = false;
                pp.waiting_for_dressed = false;
                pp.restore_attempts = 0;
                need_save_ini = true;
                log(&format!(
                    "save [{}]: instant Body Studio save ({} grooming piece(s))",
                    protag.key_name(),
                    pp.saved_grooming.len()
                ));
            }

            if pp.pending_in_shop_restore_ms != 0
                && now >= pp.pending_in_shop_restore_ms
                && RETAIN_ON.load(Ordering::Acquire)
                && !pp.saved_grooming.is_empty()
            {
                let (steps, changed_labels) = build_restore_steps(&cur_grooming, &pp.saved_grooming);
                if steps.is_empty() {
                    pp.pending_in_shop_restore_ms = 0;
                    pp.restore_attempts = 0;
                    pp.cloth_wiped_in_shop = false;
                } else if pp.restore_attempts < 3 {
                    pp.restore_attempts += 1;
                    pp.pending_in_shop_restore_ms = now.saturating_add(500);
                    pp.ignore_save_until_ms = now.saturating_add(900);
                    pending_steps = steps;
                    apply_to_all_targets = true;
                    pending_reason = Some(format!(
                        "wardrobe-restore [{}] attempt {}: {}",
                        protag.key_name(),
                        pp.restore_attempts,
                        changed_labels.join(", ")
                    ));
                } else {
                    pp.pending_in_shop_restore_ms = 0;
                }
            }
        }

        // 1. Intentional updates:
        //    - After leaving a Salon (or Body Studio session with no clothing wipe), if the player's
        //      grooming changed vs `pre_shop_grooming`, commit `cur_grooming` as the new saved look!
        //    - If player just had "Remove Makeup" or "Remove Polish" prompt active and those slots
        //      disappeared -> drop those slots from saved look instead of restoring them!
        if in_capture_window && !pp.cloth_wiped_in_shop {
            let changed_in_shop = cur_grooming != pp.pre_shop_grooming;
            if !cur_grooming.is_empty()
                && cur_grooming != pp.saved_grooming
                && (changed_in_shop || pp.saved_grooming.is_empty())
            {
                pp.saved_grooming = cur_grooming.clone();
                pp.waiting_for_dressed = false;
                pp.restore_attempts = 0;
                need_save_ini = true;
                log(&format!(
                    "save [{}]: captured {} grooming piece(s) after salon/wardrobe session",
                    protag.key_name(),
                    pp.saved_grooming.len()
                ));
            }
        } else if !in_shop_menu {
            // Check intentional "Remove Makeup" / "Remove Polish" prompt usage.
            if now.saturating_sub(LAST_REMOVE_MAKEUP_PROMPT_MS.load(Ordering::Acquire)) < 4000 {
                let had_saved_makeup = pp.saved_grooming.keys().any(|&s| is_makeup_slot(s));
                let has_cur_makeup = cur_grooming.keys().any(|&s| is_makeup_slot(s));
                if had_saved_makeup && !has_cur_makeup {
                    pp.saved_grooming.retain(|&s, _| !is_makeup_slot(s));
                    need_save_ini = true;
                    log(&format!(
                        "save [{}]: cleared saved makeup after Remove Makeup prompt",
                        protag.key_name()
                    ));
                }
            }
            if now.saturating_sub(LAST_REMOVE_POLISH_PROMPT_MS.load(Ordering::Acquire)) < 4000 {
                let had_saved_nails = pp.saved_grooming.keys().any(|&s| is_nail_slot(s));
                let has_cur_nails = cur_grooming.keys().any(|&s| is_nail_slot(s));
                if had_saved_nails && !has_cur_nails {
                    pp.saved_grooming.retain(|&s, _| !is_nail_slot(s));
                    need_save_ini = true;
                    log(&format!(
                        "save [{}]: cleared saved nails after Remove Polish prompt",
                        protag.key_name()
                    ));
                }
            }

            // If we don't have a saved look yet for this character, seed from their current worn
            // grooming slots on first valid freeroam tick (only if clothed).
            if pp.saved_grooming.is_empty() && !cur_grooming.is_empty() && cur_cloth_count > 0 {
                pp.saved_grooming = cur_grooming.clone();
                need_save_ini = true;
                log(&format!(
                    "seed [{}]: initialized baseline look ({} grooming pieces)",
                    protag.key_name(),
                    pp.saved_grooming.len()
                ));
            }
        }

        // 2. Detect shower / undress-for-activity vs "Get Dressed" transition:
        if !recently_in_shop {
            // Clothes dropped to 0 at the same time grooming drifted -> wait until dressed again!
            if pp.last_cloth_count > 0 && cur_cloth_count == 0 {
                pp.waiting_for_dressed = true;
                log(&format!(
                    "state [{}]: clothes stripped (shower/bed) -> holding restore until dressed",
                    protag.key_name()
                ));
            } else if pp.waiting_for_dressed && cur_cloth_count > 0 {
                pp.waiting_for_dressed = false;
                pp.restore_attempts = 0;
                pp.next_restore_ms = now.saturating_add(450);
                log(&format!(
                    "state [{}]: player dressed again (cloth={cur_cloth_count}) -> scheduling salon look restore",
                    protag.key_name()
                ));
            }
        }

        // 3. Auto-restore drifted grooming slots when retention is enabled and settled.
        if RETAIN_ON.load(Ordering::Acquire)
            && !recently_in_shop
            && !pp.waiting_for_dressed
            && !pp.saved_grooming.is_empty()
            && now >= pp.next_restore_ms
        {
            let (steps, changed_labels) = build_restore_steps(&cur_grooming, &pp.saved_grooming);
            if !steps.is_empty() {
                let sig = compute_drift_sig(&cur_grooming, &pp.saved_grooming);
                if sig != pp.last_drift_sig {
                    pp.last_drift_sig = sig;
                    pp.restore_attempts = 0;
                    // Short debounce on brand-new drift (250ms after wardrobe wipe, 650ms for sleep/shower).
                    let delay = if pp.cloth_wiped_in_shop { 250 } else { 650 };
                    pp.next_restore_ms = now.saturating_add(delay);
                } else if pp.restore_attempts < 3 {
                    pp.restore_attempts += 1;
                    pp.next_restore_ms = now.saturating_add(1500);
                    pp.ignore_save_until_ms = now.saturating_add(900);
                    pending_steps = steps;
                    pending_reason = Some(format!(
                        "restore [{}] attempt {}: {}",
                        protag.key_name(),
                        pp.restore_attempts,
                        changed_labels.join(", ")
                    ));
                }
            } else {
                pp.restore_attempts = 0;
                pp.last_drift_sig = 0;
                pp.cloth_wiped_in_shop = false;
            }
        }

        pp.last_worn = cur_worn;
        pp.last_cloth_map = cur_cloth_map;
        pp.last_grooming_map = cur_grooming;
        pp.last_cloth_count = cur_cloth_count;
    });

    if need_save_ini {
        save_ini();
    }

    if !pending_steps.is_empty() {
        if apply_to_all_targets {
            let targets = target_peds_for_protag(ped, protag);
            let mut results = Vec::with_capacity(targets.len());
            for tped in targets {
                results.push(put_pieces_atomic(tped, &pending_steps));
            }
            if let Some(reason) = pending_reason {
                log(&format!("{reason} on {} ped(s) -> {results:?}", results.len()));
            }
        } else {
            let res = put_pieces_atomic(ped, &pending_steps);
            if let Some(reason) = pending_reason {
                log(&format!("{reason} -> {res:?}"));
            }
        }
    }
}
