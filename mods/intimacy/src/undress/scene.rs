use super::*;
use crate::outfit::{Focus, Group};

fn group(slot: u32) -> Option<Group> {
    match slot {
        SLOT_NECKLACES | 0x1B2A_E76C => Some(Group::Accessories),
        SLOT_BRAS | 0x3459_6CE1 | 0xB26E_035D | 0x1FA3_2872 | 0xB448_9362 => Some(Group::Bra),
        SLOT_UNDIES | 0x4E34_7DC1 => Some(Group::Underwear),
        SLOT_SHOES | SLOT_BOOTS | 0x7B42_0F92 => Some(Group::Shoes),
        _ if TOP_SLOTS.contains(&slot) => Some(Group::Top),
        _ if BOTTOMS_ONLY_SLOTS.contains(&slot) => Some(Group::Bottoms),
        _ if FULL_EXTRA_SLOTS.contains(&slot) => Some(Group::Accessories),
        _ => None,
    }
}

fn contains(pieces: &[Piece], p: &Piece) -> bool {
    pieces.iter().any(|w| w.item == p.item)
}

fn wearing(pieces: &[Piece], p: &Piece) -> bool {
    pieces.iter().any(|w| {
        w.item == p.item && w.slot == p.slot && wear_variant(w.variant) == wear_variant(p.variant)
    })
}

fn pieces_for(entries: &[(usize, Vec<Piece>)], ped: usize) -> &[Piece] {
    entries
        .iter()
        .find(|(id, _)| *id == ped)
        .map_or(&[], |(_, pieces)| pieces)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Wardrobe {
    available: Vec<Piece>,
    visible: Vec<Piece>,
}

impl Wardrobe {
    fn from_pieces(worn: &[Piece], saved: &[Piece], added: &[Piece]) -> Self {
        let visible: Vec<_> = worn.iter().copied().filter(|p| group(p.slot).is_some()).collect();
        let mut available = visible.clone();
        // Prefer the active stage outfit over a street garment in the same slot.
        for &piece in saved {
            if group(piece.slot).is_some()
                && !visible.iter().any(|p| p.slot == piece.slot)
                && !contains(&available, &piece)
            {
                available.push(piece);
            }
        }
        for &piece in added {
            if group(piece.slot).is_some() && !available.iter().any(|p| p.slot == piece.slot) {
                available.push(piece);
            }
        }
        Self { available, visible }
    }

    fn status(&self, g: Group) -> Option<bool> {
        let matches = |p: &Piece| group(p.slot) == Some(g);
        self.available
            .iter()
            .any(matches)
            .then(|| self.visible.iter().any(matches))
    }

    fn toggle(&mut self, g: Group) -> bool {
        match self.status(g) {
            None => return false,
            Some(true) => self.visible.retain(|p| group(p.slot) != Some(g)),
            Some(false) => self
                .visible
                .extend(self.available.iter().filter(|p| group(p.slot) == Some(g))),
        }
        true
    }

    fn coverage(&self, previous: StripLevel) -> StripLevel {
        let exposed = |a, b, was_exposed| {
            let statuses = [self.status(a), self.status(b)];
            !statuses.contains(&Some(true)) && (was_exposed || statuses.contains(&Some(false)))
        };
        let upper = exposed(
            Group::Top,
            Group::Bra,
            matches!(previous, StripLevel::Top | StripLevel::Full),
        );
        let one_piece = |p: &Piece| {
            matches!(
                p.slot,
                0xE067_789F
                    | 0xAC82_AD6B
                    | 0xA292_6F9B
                    | 0x8024_7D56
                    | 0xA90A_E93C
                    | 0xBCFE_AD6C
                    | 0xF2A8_5059
                    | 0x1FA3_2872
            )
        };
        let lower = !self.visible.iter().any(one_piece)
            && exposed(
                Group::Bottoms,
                Group::Underwear,
                matches!(previous, StripLevel::BottomsOnly | StripLevel::Full)
                    || self.available.iter().any(one_piece),
            );
        match (upper, lower) {
            (true, true) => StripLevel::Full,
            (true, false) => StripLevel::Top,
            (false, true) => StripLevel::BottomsOnly,
            (false, false) => StripLevel::None,
        }
    }

    fn changes(&self, cur: &[Piece], added: &[Piece], level: StripLevel) -> (Vec<Piece>, Vec<Piece>) {
        let remove = cur
            .iter()
            .copied()
            .filter(|p| {
                if group(p.slot).is_some() {
                    return !wearing(&self.visible, p);
                }
                if !contains(added, p) {
                    return false;
                }
                match p.slot {
                    SLOT_BODYNIPPLES | SLOT_AREOLAS | SLOT_VICKI_STAGE_SKIN => {
                        !matches!(level, StripLevel::Top | StripLevel::Full)
                    }
                    SLOT_MALE_GENITALS | SLOT_FEMALE_GENITALS | SLOT_BODYHAIR_GENITALS => {
                        !matches!(level, StripLevel::BottomsOnly | StripLevel::Full)
                    }
                    _ => false,
                }
            })
            .collect();
        let restore = self.visible.iter().copied().filter(|p| !wearing(cur, p)).collect();
        (remove, restore)
    }
}

pub(super) struct Menu {
    focus: Option<Focus>,
    edits: VecDeque<Focus>,
    dirty: bool,
    shown: bool,
    refresh: u64,
}

impl Menu {
    pub(super) const fn new() -> Self {
        Self {
            focus: None,
            edits: VecDeque::new(),
            dirty: false,
            shown: false,
            refresh: 0,
        }
    }

    pub(super) fn reset(&mut self) {
        self.edits.clear();
        self.focus = None;
        self.dirty = self.shown;
    }

    pub(super) fn pending(&self) -> bool {
        self.focus.is_some() || self.shown || !self.edits.is_empty()
    }
}

pub(crate) fn select(focus: Option<Focus>, toggle: bool) {
    let Ok(mut st) = STATE.lock() else { return };
    let menu = &mut st.menu;
    if menu.focus != focus {
        menu.focus = focus;
        menu.dirty = true;
    }
    if let Some(f) = focus.filter(|_| toggle) {
        menu.edits.push_back(f);
    }
    HAS_WORK.store(true, Ordering::Release);
}

pub(crate) fn customized() -> bool {
    STATE
        .lock()
        .is_ok_and(|st| !st.menu.edits.is_empty() || st.targets.iter().any(|t| t.custom.is_some()))
}

fn current(st: &DressState, ped: usize, cur: &[Piece]) -> Wardrobe {
    st.targets
        .iter()
        .find(|t| t.ped == ped)
        .and_then(|t| t.custom.clone())
        .unwrap_or_else(|| Wardrobe::from_pieces(cur, pieces_for(&st.saved, ped), pieces_for(&st.added_nude, ped)))
}

fn required(target: &ActiveTarget, cur: &[Piece]) -> Vec<Piece> {
    let pieces = if target.is_female {
        required_female_pieces(target.profile, cur, target.level)
    } else {
        required_male_pieces(target.male_profile, cur, target.level)
    };
    pieces
        .into_iter()
        .filter(|p| !contains(cur, p) && item_def_exists(p.item))
        .collect()
}

fn reconcile(st: &mut DressState, target: &ActiveTarget, cur: &[Piece], required: Vec<Piece>) {
    let Some(wardrobe) = &target.custom else { return };
    let ped = target.ped;
    let (mut remove, mut add) = wardrobe.changes(cur, pieces_for(&st.added_nude, ped), target.level);
    // Native removal uses only the item ID. Save the original variant for scene
    // exit even if streaming has since replaced it with the default variant.
    for piece in &mut remove {
        if let Some(original) = wardrobe.available.iter().find(|p| p.item == piece.item) {
            *piece = *original;
        }
    }
    add.extend(required);
    if !remove.is_empty() || !add.is_empty() {
        queue_changes(st, ped, remove, add, "scene clothing");
        if let Some(t) = st.targets.iter_mut().find(|t| t.ped == ped) {
            t.nude_retries = t.nude_retries.saturating_add(1);
        }
    }
}

pub(super) fn maintain(target: &ActiveTarget) {
    if target.nude_retries >= 6 {
        return;
    }
    let cur = worn_pieces(target.ped);
    let need = required(target, &cur);
    let Ok(mut st) = STATE.lock() else { return };
    if !cur.is_empty()
        && !st.atomic_batches.iter().any(|b| b.ped == target.ped)
        && st
            .targets
            .iter()
            .any(|t| t.ped == target.ped && t.custom == target.custom)
    {
        reconcile(&mut st, target, &cur, need);
    }
}

fn edit(f: Focus) {
    let cur = worn_pieces(f.ped);
    let (wardrobe, level) = {
        let Ok(mut st) = STATE.lock() else { return };
        if st.menu.edits.front() != Some(&f) || st.atomic_batches.iter().any(|b| b.ped == f.ped) {
            return;
        }
        let mut wardrobe = current(&st, f.ped, &cur);
        if cur.is_empty() || !wardrobe.toggle(f.group) {
            st.menu.edits.pop_front();
            st.menu.dirty = true;
            return;
        }
        let previous = st
            .targets
            .iter()
            .find(|t| t.ped == f.ped)
            .map_or(StripLevel::None, |t| t.level);
        let level = wardrobe.coverage(previous);
        (wardrobe, level)
    };
    let mut target = prepare_target(f.ped, level, f.female);
    target.custom = Some(wardrobe);
    let need = required(&target, &cur);
    let Ok(mut st) = STATE.lock() else { return };
    if st.menu.edits.front() != Some(&f) {
        return;
    }
    st.menu.edits.pop_front();
    st.menu.dirty = true;
    add_outfit_locked_ped(f.ped);
    st.targets.retain(|t| t.ped != f.ped);
    st.targets.push(target.clone());
    reconcile(&mut st, &target, &cur, need);
    tracing::info!(
        "intimacy: scene clothing ped={:#x} group={:?} coverage={level:?}",
        f.ped,
        f.group
    );
}

pub(super) fn pump(now: u64) {
    let edit_request = STATE.lock().ok().and_then(|st| st.menu.edits.front().copied());
    if let Some(f) = edit_request {
        edit(f);
    }
    let focus = {
        let Ok(st) = STATE.lock() else { return };
        if !st.menu.dirty && (!st.menu.shown || now < st.menu.refresh) {
            return;
        }
        st.menu.focus
    };
    let shown = if let Some(f) = focus {
        let cur = worn_pieces(f.ped);
        let status = {
            let Ok(st) = STATE.lock() else { return };
            current(&st, f.ped, &cur).status(f.group)
        };
        crate::rva::set_native_objective_text(&f.label(status), 8_000)
    } else {
        crate::rva::clear_native_objective_text();
        false
    };
    if let Ok(mut st) = STATE.lock() {
        st.menu.shown = shown;
        st.menu.dirty = st.menu.focus != focus || (focus.is_some() && !shown);
        st.menu.refresh = now + 5_000;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const JACKET: Piece = Piece {
        slot: 0xb82d0dba,
        item: 0x446da60c,
        variant: BASE_VARIANT,
    };
    const TANK: Piece = Piece {
        slot: 0x3f50f104,
        item: 0x6a97658e,
        variant: BASE_VARIANT,
    };
    const PANTS: Piece = Piece {
        slot: 0x1d4c528a,
        item: 0xa3201269,
        variant: BASE_VARIANT,
    };
    const SHOES: Piece = Piece {
        slot: SLOT_SHOES,
        item: 0xa233319,
        variant: BASE_VARIANT,
    };
    const UNDIES: Piece = Piece {
        slot: SLOT_UNDIES,
        item: 0xd4eb5470,
        variant: BASE_VARIANT,
    };
    const BASE: Piece = Piece {
        slot: 0x4e347dc1,
        item: 0x87cbd03d,
        variant: BASE_VARIANT,
    };
    const EARRINGS: Piece = Piece {
        slot: 0x1b2ae76c,
        item: 0xecd83aaa,
        variant: 0xaf819f22,
    };

    #[test]
    fn bottoms_only_preserves_both_top_layers_and_shoes() {
        let cur = [JACKET, TANK, PANTS, SHOES];
        let mut outfit = Wardrobe::from_pieces(&cur, &[], &[]);
        assert!(outfit.toggle(Group::Bottoms));
        let level = outfit.coverage(StripLevel::None);
        assert_eq!(level, StripLevel::BottomsOnly);
        assert_eq!(outfit.changes(&cur, &[], level), (vec![PANTS], vec![]));
        assert!(outfit.toggle(Group::Bottoms));
        assert_eq!(
            outfit.changes(&[JACKET, TANK, SHOES], &[], StripLevel::None),
            (vec![], vec![PANTS])
        );
    }

    #[test]
    fn restoring_only_top_after_full_preset_keeps_lower_body_and_removes_only_injected_parts() {
        let chest = Piece {
            slot: SLOT_BODYNIPPLES,
            item: ITEM_FR1_NIPPLES,
            variant: BASE_VARIANT,
        };
        let lower = Piece {
            slot: SLOT_FEMALE_GENITALS,
            item: ITEM_FR1_GENITALS,
            variant: BASE_VARIANT,
        };
        let body = [chest, lower];
        let mut outfit = Wardrobe::from_pieces(&body, &[JACKET, TANK, PANTS, SHOES], &body);
        assert!(outfit.toggle(Group::Top));
        let level = outfit.coverage(StripLevel::Full);
        assert_eq!(level, StripLevel::BottomsOnly);
        assert_eq!(outfit.changes(&body, &body, level), (vec![chest], vec![JACKET, TANK]));
        assert_eq!(outfit.changes(&body, &[lower], level).0, vec![]);
    }

    #[test]
    fn stage_layers_keep_exact_variants_and_missing_groups_do_nothing() {
        let cur = [UNDIES, BASE, EARRINGS, SHOES];
        let mut outfit = Wardrobe::from_pieces(&cur, &[], &[]);
        assert!(!outfit.toggle(Group::Bottoms));
        assert!(!outfit.toggle(Group::Top));
        assert!(outfit.toggle(Group::Underwear));
        assert_eq!(
            outfit.changes(&cur, &[], StripLevel::BottomsOnly),
            (vec![UNDIES, BASE], vec![])
        );
        assert!(outfit.toggle(Group::Accessories));
        assert!(outfit.toggle(Group::Accessories));
        assert_eq!(
            outfit.changes(&[SHOES], &[], StripLevel::BottomsOnly),
            (vec![], vec![EARRINGS])
        );
    }

    #[test]
    fn custom_outfit_replaces_a_reloaded_variant_but_accepts_the_base_alias() {
        let mut outfit = Wardrobe::from_pieces(&[EARRINGS, SHOES], &[], &[]);
        assert!(outfit.toggle(Group::Accessories));
        assert!(outfit.toggle(Group::Accessories));
        let other = Piece { variant: BASE_VARIANT, ..EARRINGS };
        let shoes = Piece { variant: 0, ..SHOES };
        assert_eq!(
            outfit.changes(&[other, shoes], &[], StripLevel::None),
            (vec![other], vec![EARRINGS])
        );
        assert_eq!(
            outfit.changes(&[EARRINGS, shoes], &[], StripLevel::None),
            (vec![], vec![])
        );
    }

    #[test]
    fn repairing_a_reloaded_variant_keeps_the_original_for_scene_exit() {
        let mut st = DressState::new();
        let target = ActiveTarget {
            custom: Some(Wardrobe::from_pieces(&[EARRINGS], &[], &[])),
            ped: 11,
            is_female: true,
            profile: FemaleNudeProfile::lucia_default(),
            male_profile: MaleNudeProfile::jason_native(),
            level: StripLevel::None,
            nude_retries: 0,
            model_num: u32::MAX,
            baseline_non_cloth: 0,
            head_eviction_healed: false,
            skip_nude_inject: false,
        };
        let other = Piece { variant: BASE_VARIANT, ..EARRINGS };
        reconcile(&mut st, &target, &[other], vec![]);
        assert_eq!(st.atomic_batches[0].steps.len(), 2);
        assert_eq!(st.atomic_batches[0].steps[1], (EARRINGS.item, EARRINGS.variant, true));
        queue_restore_all(&mut st);
        assert_eq!(st.atomic_batches.len(), 1);
        assert_eq!(st.atomic_batches[0].steps, [(EARRINGS.item, EARRINGS.variant, true)]);
    }

    #[test]
    fn independent_underlayers_and_all_six_groups_round_trip() {
        let bra = Piece {
            slot: SLOT_BRAS,
            item: ITEM_STAGE_BIKINI_TOP,
            variant: BASE_VARIANT,
        };
        let original = [JACKET, TANK, bra, PANTS, UNDIES, BASE, EARRINGS, SHOES];
        let groups = [
            Group::Top,
            Group::Bra,
            Group::Bottoms,
            Group::Underwear,
            Group::Shoes,
            Group::Accessories,
        ];
        for mask in 0..64 {
            let mut outfit = Wardrobe::from_pieces(&original, &[], &[]);
            for (i, &g) in groups.iter().enumerate() {
                if mask & (1 << i) != 0 {
                    assert!(outfit.toggle(g));
                }
            }
            let level = outfit.coverage(StripLevel::None);
            assert_eq!(matches!(level, StripLevel::Top | StripLevel::Full), mask & 3 == 3);
            assert_eq!(
                matches!(level, StripLevel::BottomsOnly | StripLevel::Full),
                mask & 12 == 12
            );
            let remaining = outfit.visible.clone();
            let (removed, added) = outfit.changes(&original, &[], level);
            assert!(added.is_empty());
            assert_eq!(removed.len() + remaining.len(), original.len());
            for &g in groups.iter().rev() {
                if outfit.status(g) == Some(false) {
                    assert!(outfit.toggle(g));
                }
            }
            let (hidden, restored) = outfit.changes(&remaining, &[], StripLevel::None);
            assert!(hidden.is_empty());
            assert_eq!(restored.len(), removed.len());
            assert!(restored.iter().all(|p| removed.contains(p)));
        }
    }
}
