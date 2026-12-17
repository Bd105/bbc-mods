//! Native VI OBody `Make NPC Naked` toggle (`vi_body.dll`).
//!
//! Uses the exact verified 1.0.2.1 atomic clothing composer (`wardrobe_naked::apply_pieces_locked`),
//! main-thread nude pack preloading (`EveryFrameStream` `0x140C4CE10`), 613-entry female head
//! skin-tone table (`female_skin_table.rs`), and per-ped `APPLY_OUTFIT` (`0x142778520`) re-dress
//! guard so Lucia, Mandy, Vicki, strippers, Pester dates, and ambient female NPCs strip cleanly
//! with exact skin-tone-matched nude anatomy and restore their exact original outfit on toggle OFF.

use std::cell::Cell;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Mutex, OnceLock};

use body_core::CharacterSlot;

use crate::detour;
use crate::female_skin_table;
use crate::rva::{
    self, ENTRY_APPLY_OUTFIT, ENTRY_REQ_APPLY, RVA_APPLY_OUTFIT, RVA_REQ_APPLY, is_valid_ptr,
};
use crate::wardrobe_naked::{self, BASE_VARIANT, FULL_NAKED_STRIP, Step, WornPiece};

const GENITAL_VARIANT_V2: u32 = 0x9D90_363B;
const GENITAL_VARIANT_V4: u32 = 0xC152_FDC0;

const SLOT_BODYNIPPLES: u32 = 0x560B_FB65;
const SLOT_AREOLAS: u32 = 0x0458_B227;
const SLOT_FEMALE_GENITALS: u32 = 0xC8BC_4E01;
const SLOT_BODYHAIR_GENITALS: u32 = 0xA228_CC57;

const ITEM_LUCIA_NIPPLES: u32 = 0xC4A5_0FF5;
const ITEM_MANDY_NIPPLES: u32 = 0x768F_20FB;
const ITEM_VICKI_NIPPLES: u32 = 0xC4F3_ABEA;
const ITEM_VICKI_AREOLAS: u32 = 0xB6EB_5CA8;
const ITEM_VICKI_STAGE_SKIN: u32 = 0xCE4D_EE0E;

const ITEM_FR1_GENITALS: u32 = 0x5BA5_864B;
const ITEM_GENITALS_LIGHT_CAU: u32 = 0x1EE1_EFB2;
const ITEM_GENITALS_VICKI_TAN: u32 = 0x0D0F_4C0D;
const ITEM_GENITALS_DEEP_BROWN: u32 = 0xCDA1_A082;
const ITEM_GENITALS_OLIVE_LATINA: u32 = 0x2B55_A578;
const ITEM_GENITALS_FAIR_ASIAN: u32 = 0xF4E0_C036;
const ITEM_FR1_PUBIC_HAIR: u32 = 0x1058_A252;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FemaleNudeProfile {
    pub nipples: u32,
    pub areolas: u32,
    pub stage_skin: u32,
    pub genitals: u32,
    pub genitals_variant: u32,
    pub pubic_hair: u32,
    pub is_mandy: bool,
}

impl FemaleNudeProfile {
    pub const fn lucia() -> Self {
        Self {
            nipples: ITEM_LUCIA_NIPPLES,
            areolas: 0,
            stage_skin: 0,
            genitals: ITEM_FR1_GENITALS,
            genitals_variant: BASE_VARIANT,
            pubic_hair: ITEM_FR1_PUBIC_HAIR,
            is_mandy: false,
        }
    }

    pub const fn mandy() -> Self {
        Self {
            nipples: ITEM_MANDY_NIPPLES,
            areolas: 0,
            stage_skin: 0,
            genitals: ITEM_GENITALS_LIGHT_CAU,
            genitals_variant: BASE_VARIANT,
            pubic_hair: 0,
            is_mandy: true,
        }
    }

    pub const fn vicky() -> Self {
        Self {
            nipples: ITEM_VICKI_NIPPLES,
            areolas: ITEM_VICKI_AREOLAS,
            stage_skin: ITEM_VICKI_STAGE_SKIN,
            genitals: ITEM_GENITALS_VICKI_TAN,
            genitals_variant: BASE_VARIANT,
            pubic_hair: 0,
            is_mandy: false,
        }
    }

    pub const fn ambient_tier(tier: u8) -> Self {
        match tier {
            0 => Self {
                nipples: 0x768F_20FB,
                areolas: 0x5B0D_65BE,
                stage_skin: 0,
                genitals: ITEM_GENITALS_LIGHT_CAU,
                genitals_variant: GENITAL_VARIANT_V2,
                pubic_hair: 0,
                is_mandy: false,
            },
            1 => Self {
                nipples: 0x42D6_759A,
                areolas: 0xB3AC_D627,
                stage_skin: 0,
                genitals: ITEM_GENITALS_DEEP_BROWN,
                genitals_variant: GENITAL_VARIANT_V2,
                pubic_hair: 0,
                is_mandy: false,
            },
            3 => Self {
                nipples: 0x1E03_60B1,
                areolas: 0x7998_A2D4,
                stage_skin: 0,
                genitals: ITEM_GENITALS_FAIR_ASIAN,
                genitals_variant: GENITAL_VARIANT_V2,
                pubic_hair: 0,
                is_mandy: false,
            },
            _ => Self {
                nipples: 0xC132_81A0,
                areolas: 0x7998_A2D4,
                stage_skin: 0,
                genitals: ITEM_GENITALS_OLIVE_LATINA,
                genitals_variant: GENITAL_VARIANT_V4,
                pubic_hair: 0,
                is_mandy: false,
            },
        }
    }
}

pub fn resolve_female_nude_profile(
    story_slot: Option<CharacterSlot>,
    worn: &[WornPiece],
) -> FemaleNudeProfile {
    match story_slot {
        Some(CharacterSlot::Mandy) => return FemaleNudeProfile::mandy(),
        Some(CharacterSlot::Vicky) => return FemaleNudeProfile::vicky(),
        Some(CharacterSlot::Lucia) => return FemaleNudeProfile::lucia(),
        Some(CharacterSlot::Jason) => return FemaleNudeProfile::lucia(),
        None => {}
    }
    for p in worn {
        if let Some(tier) = female_skin_table::lookup_head_skin_tier(p.item) {
            return FemaleNudeProfile::ambient_tier(tier);
        }
    }
    FemaleNudeProfile::lucia()
}

struct NakedNpcEntry {
    ped: usize,
    handle: u32,
    story_slot: Option<CharacterSlot>,
    profile: FemaleNudeProfile,
    pre_strip_worn: Vec<WornPiece>,
    added_nude_items: Vec<u32>,
    retries_left: u8,
    next_retry_ms: u64,
}

struct PendingRestore {
    ped: usize,
    handle: u32,
    pre_strip_worn: Vec<WornPiece>,
    added_nude_items: Vec<u32>,
    retries_left: u8,
    next_retry_ms: u64,
}

static ORIG_REQ_APPLY: AtomicUsize = AtomicUsize::new(0);
static ORIG_APPLY_OUTFIT: AtomicUsize = AtomicUsize::new(0);
static HAS_LOCKED_PEDS: AtomicBool = AtomicBool::new(false);
static PRELOAD_PENDING: AtomicBool = AtomicBool::new(false);
static PRELOAD_JOB: Mutex<Option<(usize, Option<CharacterSlot>)>> = Mutex::new(None);
static LAST_PRELOAD_KEY: AtomicU64 = AtomicU64::new(u64::MAX);
static LAST_PRELOAD_MS: AtomicU64 = AtomicU64::new(0);

static NAKED_PEDS: OnceLock<Mutex<HashMap<(usize, u32), NakedNpcEntry>>> = OnceLock::new();
static PENDING_RESTORES: OnceLock<Mutex<Vec<PendingRestore>>> = OnceLock::new();
static OUR_CLOTH_REQS: Mutex<Vec<(usize, u32, u64)>> = Mutex::new(Vec::new());

thread_local! {
    static ALLOW_OUTFIT_APPLY: Cell<bool> = const { Cell::new(false) };
    static IN_STREAM_PRELOAD: Cell<bool> = const { Cell::new(false) };
}

fn naked_map() -> &'static Mutex<HashMap<(usize, u32), NakedNpcEntry>> {
    NAKED_PEDS.get_or_init(|| Mutex::new(HashMap::new()))
}

fn pending_restores() -> &'static Mutex<Vec<PendingRestore>> {
    PENDING_RESTORES.get_or_init(|| Mutex::new(Vec::new()))
}

fn sync_has_locked_flag() {
    let any = naked_map()
        .lock()
        .map(|m| !m.is_empty())
        .unwrap_or(false);
    HAS_LOCKED_PEDS.store(any, Ordering::Release);
}

fn is_naked_ped_ptr(ped: usize) -> bool {
    if ped == 0 || !HAS_LOCKED_PEDS.load(Ordering::Acquire) {
        return false;
    }
    let Ok(m) = naked_map().try_lock() else {
        return false;
    };
    m.values().any(|e| e.ped == ped)
}

pub(crate) fn register_our_cloth_req(ped: usize, req_id: u32, now_ms: u64) {
    if let Ok(mut list) = OUR_CLOTH_REQS.lock() {
        list.retain(|&(_, _, t)| now_ms.saturating_sub(t) < 15_000);
        if list.len() >= 32 {
            list.remove(0);
        }
        if !list.iter().any(|&(p, id, _)| p == ped && id == req_id) {
            list.push((ped, req_id, now_ms));
        }
    }
}

fn take_our_cloth_req(ped: usize, req_id: u32) -> bool {
    let Ok(mut list) = OUR_CLOTH_REQS.lock() else {
        return false;
    };
    if let Some(pos) = list.iter().position(|&(p, id, _)| p == ped && id == req_id) {
        list.remove(pos);
        true
    } else {
        false
    }
}

fn with_allowed_outfit_apply<R>(f: impl FnOnce() -> R) -> R {
    struct Guard(bool);
    impl Drop for Guard {
        fn drop(&mut self) {
            ALLOW_OUTFIT_APPLY.with(|c| c.set(self.0));
        }
    }
    let prev = ALLOW_OUTFIT_APPLY.with(|c| c.replace(true));
    let _g = Guard(prev);
    f()
}

extern "win64" fn hook_req_apply(ped: usize, req_id: u32, cb_ok: usize, cb_fail: usize) -> u8 {
    let orig_addr = ORIG_REQ_APPLY.load(Ordering::Acquire);
    if orig_addr == 0 {
        return 0;
    }
    let orig: extern "win64" fn(usize, u32, usize, usize) -> u8 =
        unsafe { std::mem::transmute(orig_addr) };
    if take_our_cloth_req(ped, req_id) {
        with_allowed_outfit_apply(|| orig(ped, req_id, cb_ok, cb_fail))
    } else {
        orig(ped, req_id, cb_ok, cb_fail)
    }
}

extern "win64" fn hook_apply_outfit(
    ped: usize,
    appearance: usize,
    mode: u8,
    a4: usize,
    a5: usize,
    a6: usize,
    a7: usize,
    a8: usize,
) -> u8 {
    if is_naked_ped_ptr(ped)
        && rva::local_player_ped() != Some(ped)
        && !ALLOW_OUTFIT_APPLY.with(|c| c.get())
    {
        return 0;
    }
    let orig_addr = ORIG_APPLY_OUTFIT.load(Ordering::Acquire);
    if orig_addr != 0 {
        let orig: extern "win64" fn(usize, usize, u8, usize, usize, usize, usize, usize) -> u8 =
            unsafe { std::mem::transmute(orig_addr) };
        orig(ped, appearance, mode, a4, a5, a6, a7, a8)
    } else {
        0
    }
}

pub fn install(base_addr: usize) {
    match unsafe {
        detour::detour_or_chain(
            base_addr + RVA_REQ_APPLY,
            ENTRY_REQ_APPLY,
            &[],
            hook_req_apply as *const () as usize,
            &ORIG_REQ_APPLY,
        )
    } {
        Ok(mode) => tracing::info!("vi_body [obody/naked]: REQ_APPLY hook placed ({mode})"),
        Err(e) => tracing::warn!("vi_body [obody/naked]: REQ_APPLY hook failed: {e}"),
    }

    match unsafe {
        detour::detour_or_chain(
            base_addr + RVA_APPLY_OUTFIT,
            ENTRY_APPLY_OUTFIT,
            &[],
            hook_apply_outfit as *const () as usize,
            &ORIG_APPLY_OUTFIT,
        )
    } {
        Ok(mode) => tracing::info!("vi_body [obody/naked]: APPLY_OUTFIT re-dress guard placed ({mode})"),
        Err(e) => tracing::warn!("vi_body [obody/naked]: APPLY_OUTFIT guard failed: {e}"),
    }
}

fn schedule_preload(ped: usize, story_slot: Option<CharacterSlot>) {
    if !is_valid_ptr(ped) || matches!(story_slot, Some(CharacterSlot::Jason)) {
        return;
    }
    if let Ok(mut g) = PRELOAD_JOB.lock() {
        *g = Some((ped, story_slot));
        PRELOAD_PENDING.store(true, Ordering::Release);
    }
}

/// Called from `wardrobe_naked::hook_every_frame_stream` on the main-thread streaming-safe window.
pub(crate) fn on_every_frame_stream() {
    if !PRELOAD_PENDING.load(Ordering::Acquire) {
        return;
    }
    let entered = IN_STREAM_PRELOAD.with(|f| {
        if f.get() {
            false
        } else {
            f.set(true);
            true
        }
    });
    if !entered {
        return;
    }
    if PRELOAD_PENDING.swap(false, Ordering::AcqRel) {
        let job = PRELOAD_JOB.lock().ok().and_then(|mut g| g.take());
        if let Some((ped, story_slot)) = job {
            if is_valid_ptr(ped) {
                let model_num = rva::ped_model_number(ped).unwrap_or(u32::MAX);
                let slot_id: u64 = match story_slot {
                    Some(CharacterSlot::Lucia) => 1,
                    Some(CharacterSlot::Mandy) => 2,
                    Some(CharacterSlot::Vicky) => 3,
                    Some(CharacterSlot::Jason) => 4,
                    None => 5,
                };
                let key = ((model_num as u64) << 8) | slot_id;
                let now = crate::now_ms();
                let recently_done = model_num != u32::MAX
                    && LAST_PRELOAD_KEY.load(Ordering::Acquire) == key
                    && now.saturating_sub(LAST_PRELOAD_MS.load(Ordering::Acquire)) < 10_000;
                if !recently_done {
                    LAST_PRELOAD_KEY.store(key, Ordering::Release);
                    LAST_PRELOAD_MS.store(now, Ordering::Release);
                    if let Some(slot) = story_slot {
                        rva::preload_female_nude_packs(ped, slot);
                    } else {
                        rva::preload_ambient_female_nude_packs(ped);
                    }
                }
            }
        }
    }
    IN_STREAM_PRELOAD.with(|f| f.set(false));
}

pub fn is_ped_naked(ped: usize, handle: u32) -> bool {
    naked_map()
        .lock()
        .map(|m| m.contains_key(&(ped, handle)))
        .unwrap_or(false)
}

/// Builds the atomic strip + skin-tone-matched nude anatomy steps for a live female ped.
/// Returns `(steps, newly_added_items, waiting_for_stream)`.
fn build_strip_steps_for_profile(
    cur: &[WornPiece],
    story_slot: Option<CharacterSlot>,
    prof: FemaleNudeProfile,
    pre_strip_worn: &[WornPiece],
) -> (Vec<Step>, Vec<u32>, bool) {
    let mut steps = Vec::new();
    let mut added_items = Vec::new();
    let mut waiting_for_stream = false;

    for p in cur {
        if FULL_NAKED_STRIP.contains(&p.slot) {
            steps.push(Step {
                item: p.item,
                variant: p.variant,
                add: false,
            });
        }
    }

    let mut ensure = |slot_h: u32, primary: u32, primary_var: u32, fallback: Option<(u32, u32)>| {
        if primary == 0 {
            return;
        }
        if wardrobe_naked::item_def_exists(primary) {
            if cur
                .iter()
                .any(|p| p.slot == slot_h && p.item == primary && (p.variant == primary_var || p.variant == 0))
            {
                return;
            }
            for p in cur.iter().filter(|p| p.slot == slot_h) {
                steps.push(Step {
                    item: p.item,
                    variant: p.variant,
                    add: false,
                });
            }
            steps.push(Step {
                item: primary,
                variant: primary_var,
                add: true,
            });
            if !pre_strip_worn.iter().any(|w| w.item == primary) {
                added_items.push(primary);
            }
        } else {
            waiting_for_stream = true;
            if cur.iter().any(|p| p.slot == slot_h) {
                return;
            }
            if let Some((fb_item, fb_var)) = fallback {
                if wardrobe_naked::item_def_exists(fb_item) {
                    steps.push(Step {
                        item: fb_item,
                        variant: fb_var,
                        add: true,
                    });
                    if !pre_strip_worn.iter().any(|w| w.item == fb_item) {
                        added_items.push(fb_item);
                    }
                }
            }
        }
    };

    ensure(
        SLOT_BODYNIPPLES,
        prof.nipples,
        BASE_VARIANT,
        (prof.nipples != ITEM_LUCIA_NIPPLES).then_some((ITEM_LUCIA_NIPPLES, BASE_VARIANT)),
    );
    if prof.areolas != 0 {
        ensure(SLOT_AREOLAS, prof.areolas, BASE_VARIANT, None);
    }
    ensure(
        SLOT_FEMALE_GENITALS,
        prof.genitals,
        prof.genitals_variant,
        (prof.genitals != ITEM_FR1_GENITALS).then_some((ITEM_FR1_GENITALS, BASE_VARIANT)),
    );

    let allow_default_pubic = match story_slot {
        Some(slot) => matches!(
            crate::body_details::desired_details(slot).pubic_hair_style,
            body_core::PubicHairStyle::Default | body_core::PubicHairStyle::Natural
        ),
        None => true,
    };
    if prof.pubic_hair != 0 && allow_default_pubic {
        ensure(SLOT_BODYHAIR_GENITALS, prof.pubic_hair, BASE_VARIANT, None);
    }
    drop(ensure);

    if prof.stage_skin != 0 && !cur.iter().any(|p| p.item == prof.stage_skin) {
        if wardrobe_naked::item_def_exists(prof.stage_skin) {
            steps.push(Step {
                item: prof.stage_skin,
                variant: BASE_VARIANT,
                add: true,
            });
            if !pre_strip_worn.iter().any(|w| w.item == prof.stage_skin) {
                added_items.push(prof.stage_skin);
            }
        } else {
            waiting_for_stream = true;
        }
    }

    (steps, added_items, waiting_for_stream)
}

/// Builds the atomic restore steps to remove any nude overlays we added and put back `pre_strip_worn`.
pub(crate) fn build_restore_steps(
    cur: &[WornPiece],
    pre_strip_worn: &[WornPiece],
    added_nude_items: &[u32],
) -> Vec<Step> {
    let mut steps = Vec::new();
    for p in cur {
        if added_nude_items.contains(&p.item) && !pre_strip_worn.iter().any(|w| w.item == p.item) {
            steps.push(Step {
                item: p.item,
                variant: p.variant,
                add: false,
            });
        }
    }
    for orig in pre_strip_worn {
        if !cur.iter().any(|c| c.item == orig.item) {
            steps.push(Step {
                item: orig.item,
                variant: if orig.variant != 0 {
                    orig.variant
                } else {
                    BASE_VARIANT
                },
                add: true,
            });
        }
    }
    steps
}

/// Toggles OBody Naked mode (`OFF` <-> `ON`) on the targeted female ped.
/// Returns `Ok(true)` if now naked, `Ok(false)` if clothes were restored.
pub fn toggle_naked_for_ped(
    ped: usize,
    handle: u32,
    story_slot: Option<CharacterSlot>,
    now_ms: u64,
) -> Result<bool, &'static str> {
    if !rva::is_ped_handle_live(ped, handle) {
        return Err("target ped is no longer live");
    }
    let key = (ped, handle);

    // 1. If currently stripped by OBody -> toggle OFF and restore saved clothes!
    let existing = naked_map().lock().ok().and_then(|mut m| m.remove(&key));
    if let Some(entry) = existing {
        sync_has_locked_flag();
        let cur = wardrobe_naked::worn_pieces(ped);
        let steps = build_restore_steps(&cur, &entry.pre_strip_worn, &entry.added_nude_items);
        let res = wardrobe_naked::apply_pieces_locked(ped, &steps);
        match res {
            Ok(()) => {
                tracing::info!(
                    "vi_body [obody/naked]: restored outfit on ped={ped:#x} ({} steps)",
                    steps.len()
                );
            }
            Err(code) => {
                tracing::info!(
                    "vi_body [obody/naked]: restore deferred (err={code}) on ped={ped:#x}, queuing retry"
                );
                if let Ok(mut q) = pending_restores().lock() {
                    q.push(PendingRestore {
                        ped,
                        handle,
                        pre_strip_worn: entry.pre_strip_worn,
                        added_nude_items: entry.added_nude_items,
                        retries_left: 8,
                        next_retry_ms: now_ms.saturating_add(180),
                    });
                }
            }
        }
        return Ok(false);
    }

    // Remove any pending restore for this ped before re-stripping.
    if let Ok(mut q) = pending_restores().lock() {
        q.retain(|r| !(r.ped == ped && r.handle == handle));
    }

    // 2. Toggle ON -> snapshot worn clothes, detect skin-tone profile, preload if needed, strip!
    let pre_strip_worn = wardrobe_naked::worn_pieces(ped);
    let profile = resolve_female_nude_profile(story_slot, &pre_strip_worn);
    let (steps, added_nude_items, waiting_for_stream) =
        build_strip_steps_for_profile(&pre_strip_worn, story_slot, profile, &pre_strip_worn);

    if waiting_for_stream {
        schedule_preload(ped, story_slot);
    }

    let apply_res = wardrobe_naked::apply_pieces_locked(ped, &steps);
    let need_retry = waiting_for_stream || apply_res.is_err();
    let retries_left = if need_retry { 12 } else { 0 };

    if let Ok(mut m) = naked_map().lock() {
        m.insert(
            key,
            NakedNpcEntry {
                ped,
                handle,
                story_slot,
                profile,
                pre_strip_worn,
                added_nude_items,
                retries_left,
                next_retry_ms: now_ms.saturating_add(250),
            },
        );
    }
    sync_has_locked_flag();

    tracing::info!(
        "vi_body [obody/naked]: stripped ped={ped:#x} slot={story_slot:?} genitals={:#x}/{:#x} steps={} waiting_stream={} res={apply_res:?}",
        profile.genitals,
        profile.genitals_variant,
        steps.len(),
        waiting_for_stream
    );
    Ok(true)
}

/// Called every script-thread tick from `obody_ui::tick`:
/// - Cleans up despawned peds so no stale `APPLY_OUTFIT` guard ever lingers.
/// - Retries deferred nude-pack anatomy upgrades once streamed in (`item_def_exists`).
/// - Retries deferred outfit restores if the composer was temporarily busy.
pub fn tick(now_ms: u64) {
    // 1. Prune despawned peds and collect due strip/stream-upgrade retries.
    let mut strip_work: Vec<(usize, u32)> = Vec::new();
    let mut pruned = false;
    if let Ok(mut m) = naked_map().lock() {
        let before = m.len();
        m.retain(|&(ped, handle), _| rva::is_ped_handle_live(ped, handle));
        pruned = m.len() != before;
        for (&key, entry) in m.iter() {
            if entry.retries_left > 0 && now_ms >= entry.next_retry_ms {
                strip_work.push(key);
            }
        }
    }
    if pruned {
        sync_has_locked_flag();
    }

    for key in strip_work {
        let snap = naked_map().lock().ok().and_then(|m| {
            m.get(&key).map(|e| (e.ped, e.story_slot, e.profile, e.pre_strip_worn.clone()))
        });
        let Some((ped, story_slot, profile, pre_strip_worn)) = snap else {
            continue;
        };
        let cur = wardrobe_naked::worn_pieces(ped);
        let (steps, newly_added, waiting_for_stream) =
            build_strip_steps_for_profile(&cur, story_slot, profile, &pre_strip_worn);
        if waiting_for_stream {
            schedule_preload(ped, story_slot);
        }
        let apply_res = if steps.is_empty() {
            Ok(())
        } else {
            wardrobe_naked::apply_pieces_locked(ped, &steps)
        };
        if let Ok(mut m) = naked_map().lock() {
            if let Some(entry) = m.get_mut(&key) {
                for id in newly_added {
                    if !entry.added_nude_items.contains(&id) {
                        entry.added_nude_items.push(id);
                    }
                }
                if !waiting_for_stream && apply_res.is_ok() {
                    entry.retries_left = 0;
                    tracing::info!(
                        "vi_body [obody/naked]: finished streaming nude upgrade on ped={ped:#x}"
                    );
                } else {
                    entry.retries_left = entry.retries_left.saturating_sub(1);
                    entry.next_retry_ms = now_ms.saturating_add(250);
                }
            }
        }
    }

    // 2. Process any deferred outfit restore retries.
    let due_restores = {
        let Ok(mut q) = pending_restores().lock() else {
            return;
        };
        q.retain(|r| r.retries_left > 0 && rva::is_ped_handle_live(r.ped, r.handle));
        let mut ready = Vec::new();
        let mut i = 0;
        while i < q.len() {
            if now_ms >= q[i].next_retry_ms {
                ready.push(q.swap_remove(i));
            } else {
                i += 1;
            }
        }
        ready
    };

    for mut r in due_restores {
        let cur = wardrobe_naked::worn_pieces(r.ped);
        let steps = build_restore_steps(&cur, &r.pre_strip_worn, &r.added_nude_items);
        if wardrobe_naked::apply_pieces_locked(r.ped, &steps).is_err() && r.retries_left > 1 {
            r.retries_left -= 1;
            r.next_retry_ms = now_ms.saturating_add(200);
            if let Ok(mut q) = pending_restores().lock() {
                q.push(r);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_story_and_ambient_skin_tone_profiles() {
        assert_eq!(
            resolve_female_nude_profile(Some(CharacterSlot::Lucia), &[]),
            FemaleNudeProfile::lucia()
        );
        assert_eq!(
            resolve_female_nude_profile(Some(CharacterSlot::Mandy), &[]),
            FemaleNudeProfile::mandy()
        );
        assert_eq!(
            resolve_female_nude_profile(Some(CharacterSlot::Vicky), &[]),
            FemaleNudeProfile::vicky()
        );
        // Verified entries from FEMALE_HEAD_SKIN_TABLE:
        // 0x0014EF91 -> tier 0 (Cau v2), 0x0135CC72 -> tier 1 (Black v2),
        // 0x00E93E8F -> tier 2 (Latina v4), 0x00B2DB16 -> tier 3 (Asian v2).
        let mk = |item: u32| [WornPiece { item, variant: BASE_VARIANT, slot: 0 }];
        assert_eq!(
            resolve_female_nude_profile(None, &mk(0x0014_EF91)).genitals,
            ITEM_GENITALS_LIGHT_CAU
        );
        assert_eq!(
            resolve_female_nude_profile(None, &mk(0x0135_CC72)).genitals,
            ITEM_GENITALS_DEEP_BROWN
        );
        let lat = resolve_female_nude_profile(None, &mk(0x00E9_3E8F));
        assert_eq!(lat.genitals, ITEM_GENITALS_OLIVE_LATINA);
        assert_eq!(lat.genitals_variant, GENITAL_VARIANT_V4);
        assert_eq!(
            resolve_female_nude_profile(None, &mk(0x00B2_DB16)).genitals,
            ITEM_GENITALS_FAIR_ASIAN
        );
    }

    #[test]
    fn restore_steps_remove_only_added_nude_items_and_readd_missing_clothes() {
        let orig_top = WornPiece { item: 0x1111, variant: 0x2222, slot: 0xB717_4333 };
        let orig_body = WornPiece { item: 0x3333, variant: BASE_VARIANT, slot: 0x9999 };
        let orig_nip = WornPiece { item: ITEM_LUCIA_NIPPLES, variant: BASE_VARIANT, slot: SLOT_BODYNIPPLES };
        let added_gen = WornPiece { item: ITEM_GENITALS_DEEP_BROWN, variant: GENITAL_VARIANT_V2, slot: SLOT_FEMALE_GENITALS };

        let pre = vec![orig_top, orig_body, orig_nip];
        let cur = vec![orig_body, orig_nip, added_gen];
        let added = vec![ITEM_GENITALS_DEEP_BROWN, ITEM_LUCIA_NIPPLES];

        let steps = build_restore_steps(&cur, &pre, &added);
        assert_eq!(steps.len(), 2);
        // Removes added genitals (not in pre), keeps orig_nip (was in pre), re-adds orig_top.
        assert!(steps.iter().any(|s| s.item == ITEM_GENITALS_DEEP_BROWN && !s.add));
        assert!(steps.iter().any(|s| s.item == 0x1111 && s.variant == 0x2222 && s.add));
        assert!(!steps.iter().any(|s| s.item == ITEM_LUCIA_NIPPLES && !s.add));
    }
}
