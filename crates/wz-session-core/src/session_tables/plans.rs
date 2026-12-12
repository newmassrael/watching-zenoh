// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The delivery plan of each key a peer declared: which subscribers a message from that peer on
//! the key reaches, compiled where what decides it changes and read, never worked out, where the
//! message arrives. The receive is a control plane that writes the session's routing state and a
//! data plane that carries out what it compiled, as a forwarding element's RIB compiles its FIB
//! (RFC 3746, the ForCES framework): no message pays for a match, and none pays more for its
//! traffic's shape (`docs/design/one-message-paths.md`, Receive).
//!
//! A plan holds the rows whose patterns meet its key, which is all a key decides: what a row decides
//! alone (whom it hears from, through which faces) is read off each row a plan names, so one plan
//! answers a message from any face. It is compiled when its key is bound, and kept as the rows
//! move by the declaration that moves them ([`PlanTable::entity_written`],
//! [`PlanTable::entity_gone`]): no message compiles a plan, and none matches a row.

use core::num::NonZeroU8;

use super::Presence;
use crate::bounded::{Described, KeyBacking, SeqPlace, Storage};
use crate::caps;
use crate::key_gate::{ClassId, KeyGate};
use crate::keyexpr_match::KeyFacts;
use crate::match_set::PlaceSet;
use crate::pubsub::{key_reaches, past_matcher_depth, peer_admission, RowRef};
use crate::slot_map::{SlotMap, SlotsLend};

/// The build's bound of the plans: one for each key the peers of a session may hold declared to
/// it at once.
pub const PLAN_ROWS: usize = caps::SESSION_MAX_PEER_KEYEXPR_ALIASES;

/// The plans' table.
type Plans<P> = SlotMap<super::kind::Plan, PlanRow<<P as Storage>::Key>, PLAN_ROWS, P>;

/// The plans' table where the policy keeps one ([`Storage::PlanPresence`]).
type PlansKept<P> = <<P as Storage>::PlanPresence as Presence>::Table<Plans<P>>;

/// What the tables' set lends the plans' table.
pub(super) type PlansLend<P> = SlotsLend<PlanRow<<P as Storage>::Key>, PLAN_ROWS, P>;

/// A key the plans' table has no row for: the declaration that would have bound it is refused, as
/// a declaration past its table's bound is, so no message is ever left without a plan.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PlansExhausted;

/// The plan of each key a peer declared, and the keys left with none.
pub(super) struct PlanTable<P: Storage> {
    /// The plans: none on a policy that keeps no plan, whose peers' messages walk the rows.
    plans: PlansKept<P>,
    /// The keys a peer declared that were refused for want of a plan's row, over the table's life.
    refused: u32,
}

impl<P: Storage> PlanTable<P> {
    /// No plan.
    pub(super) fn new() -> Self {
        Self {
            plans: <P::PlanPresence as Presence>::empty(),
            refused: 0,
        }
    }

    /// Plan `key`, which the peer of the face at `owner` declared, against the rows `rows` gives:
    /// the plan's handle. `Ok(None)`, and nothing planned, on a policy that keeps no plan;
    /// [`PlansExhausted`], counted, where the table has no row for it.
    pub(super) fn bind<'r>(
        &mut self,
        lend: PlansLend<P>,
        owner: u32,
        key: P::Key,
        rows: impl Iterator<Item = (usize, RowRef<'r>)>,
    ) -> Result<Option<super::PlanHandle>, PlansExhausted> {
        let Some(plans) = <P::PlanPresence as Presence>::get_mut(&mut self.plans) else {
            return Ok(None);
        };
        let Some(vacant) = plans.vacant_in(lend) else {
            self.refused = self.refused.saturating_add(1);
            return Err(PlansExhausted);
        };
        let rows = compiled(key.as_str(), rows);
        Ok(Some(vacant.insert(PlanRow::bound(owner, key, rows)).0))
    }

    /// Let the plan `handle` names go.
    pub(super) fn unbind(&mut self, lend: PlansLend<P>, handle: super::PlanHandle) {
        if let Some(plans) = <P::PlanPresence as Presence>::get_mut(&mut self.plans) {
            let _ = plans.lend(lend).discard(handle);
        }
    }

    /// Let every plan of a key the peer of the face at `owner` declared go: the face went.
    pub(super) fn forget_owner(&mut self, lend: PlansLend<P>, owner: u32) {
        let Some(plans) = <P::PlanPresence as Presence>::get_mut(&mut self.plans) else {
            return;
        };
        let mut plans = plans.lend(lend);
        let mut cursor = 0;
        while let Some((handle, owned)) = plans
            .next_from(&mut cursor)
            .map(|(handle, plan)| (handle, plan.owned_by(owner)))
        {
            if owned {
                let _ = plans.discard(handle);
            }
        }
    }

    /// What the plan `handle` names answers a message on its key from a face of `class`, the key
    /// gate being `gate` ([`PlanRow::answer`]); `None` for a plan let go.
    #[inline]
    pub(super) fn answer(
        &mut self,
        lend: PlansLend<P>,
        handle: super::PlanHandle,
        class: Option<ClassId>,
        gate: KeyGate<'_>,
    ) -> Option<Planned<'_>> {
        <P::PlanPresence as Presence>::get_mut(&mut self.plans)?
            .get_mut_in(lend, handle)
            .map(|plan| plan.answer(class, gate))
    }

    /// Hold every plan to the row written at `place` of the one table of entities: `sample`, the
    /// row as a message's match reads it, where it is one a sample is handed, `None` for a row
    /// of another kind. A plan whose key the row's pattern meets names the place, and every other
    /// plan does not, whatever the row at the place was before.
    pub(super) fn entity_written(
        &mut self,
        lend: PlansLend<P>,
        place: usize,
        sample: Option<RowRef<'_>>,
    ) {
        self.each_plan(lend, |plan| {
            let key = plan.key.as_str();
            let facts = KeyFacts::of(key);
            let reaches = sample
                .as_ref()
                .is_some_and(|row| !past_matcher_depth(key, facts) && key_reaches(row, key, facts));
            if reaches {
                plan.rows.insert(place);
            } else {
                plan.rows.remove(place);
            }
        });
    }

    /// Take the place `place` of the one table of entities out of every plan: its row went.
    pub(super) fn entity_gone(&mut self, lend: PlansLend<P>, place: usize) {
        self.each_plan(lend, |plan| plan.rows.remove(place));
    }

    /// Forget what every plan read of the key gate: the gate was replaced.
    pub(super) fn gate_replaced(&mut self, lend: PlansLend<P>) {
        self.each_plan(lend, |plan| plan.gate = GateAnswer::Unasked);
    }

    /// `change` each plan the table holds.
    fn each_plan(&mut self, lend: PlansLend<P>, mut change: impl FnMut(&mut PlanRow<P::Key>)) {
        let Some(plans) = <P::PlanPresence as Presence>::get_mut(&mut self.plans) else {
            return;
        };
        let mut plans = plans.lend(lend);
        let mut cursor = 0;
        while let Some(handle) = plans.next_from(&mut cursor).map(|(handle, _)| handle) {
            if let Some(plan) = plans.get_mut(handle) {
                change(plan);
            }
        }
    }

    /// Whether the plan `handle` names stands.
    #[cfg(test)]
    pub(super) fn holds(&self, lend: PlansLend<P>, handle: super::PlanHandle) -> bool {
        <P::PlanPresence as Presence>::get(&self.plans)
            .is_some_and(|plans| plans.get_in(lend, handle).is_some())
    }

    /// How many plans the table holds.
    pub(super) fn plans(&self) -> usize {
        <P::PlanPresence as Presence>::get(&self.plans).map_or(0, SlotMap::len)
    }

    /// The keys a peer declared that were refused for want of a plan's row.
    pub(super) const fn refused(&self) -> u32 {
        self.refused
    }

    /// Hold at most `rows` plans from here on, under the build's bound.
    pub(super) fn limit_to(&mut self, rows: usize) {
        if let Some(plans) = <P::PlanPresence as Presence>::get_mut(&mut self.plans) {
            plans.limit_to(rows);
        }
    }
}

impl<P: Described> PlanTable<P> {
    /// The two lines of the plans' table of a table at `at`, none where the policy keeps no plan.
    pub(super) const fn places_at(at: usize) -> Option<[SeqPlace; 2]> {
        if <P::PlanPresence as Presence>::KEPT {
            Some(Plans::<P>::places(
                at.wrapping_add(core::mem::offset_of!(Self, plans)),
            ))
        } else {
            None
        }
    }
}

#[cfg(feature = "alloc")]
impl PlanTable<crate::bounded::OnUse> {
    /// Hold the plans' table of all zero bytes to `rows` rows ([`SlotMap::count_to`]).
    pub(super) fn count_to(&mut self, rows: usize) {
        if let Some(plans) =
            <<crate::bounded::OnUse as Storage>::PlanPresence as Presence>::get_mut(&mut self.plans)
        {
            plans.count_to(rows);
        }
    }
}

/// The places of the one table of entities a plan reaches: a bit for every place the table has at
/// the build's bound, so a plan of a table held to that bound names every row its key reaches,
/// whatever place the row took.
pub type PlannedRows = PlaceSet<{ super::SUBSCRIBER_ROWS.div_ceil(64) }>;

/// What a plan answers a message on its key.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Planned<'a> {
    /// Hand it to the subscribers' rows at these places of the one table of entities, in their
    /// order, each that hears the message's face: the key gate admitted the key.
    Reaches(&'a PlannedRows),
    /// The key gate refused the key: count the refusal in this counter
    /// ([`KeyGate::count_refusal`]), and reach no row.
    Refused(NonZeroU8),
}

/// What a plan read of the key gate for its key: nothing yet, or the gate's answer to a face of
/// one class, its refusal's counter where it refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum GateAnswer {
    Unasked,
    Asked {
        class: Option<ClassId>,
        refused: Option<NonZeroU8>,
    },
}

/// A row of the plans' table: the face whose peer declared a key, the key, the rows whose
/// patterns meet it, and what the key gate answered for it.
///
/// The rows are compiled when the key is bound and kept by every declaration and undeclaration of
/// a row after it; the gate is asked at the first message from a face of a class it was not asked
/// for, and again after it is replaced. No message on the key matches a row.
#[derive(Debug)]
pub struct PlanRow<K> {
    owner: u32,
    key: K,
    rows: PlannedRows,
    gate: GateAnswer,
}

impl<K: KeyBacking> PlanRow<K> {
    /// The plan of `key`, which the peer of the face at `owner` declared, reaching `rows`.
    const fn bound(owner: u32, key: K, rows: PlannedRows) -> Self {
        Self {
            owner,
            key,
            rows,
            gate: GateAnswer::Unasked,
        }
    }

    /// What the plan answers a message on its key from a face of `class`, the key gate being
    /// `gate`: asked first, a copy of it so that no refusal is counted for a message no one sent,
    /// where it was asked for another class or not since it was replaced.
    fn answer(&mut self, class: Option<ClassId>, gate: KeyGate<'_>) -> Planned<'_> {
        let refused = match self.gate {
            GateAnswer::Asked {
                class: asked,
                refused,
            } if asked == class => refused,
            _ => {
                let mut asked = gate;
                let refused = peer_admission(&mut asked, self.key.as_str(), class)
                    .err()
                    .map(|refusal| refusal.counter());
                self.gate = GateAnswer::Asked { class, refused };
                refused
            }
        };
        match refused {
            Some(counter) => Planned::Refused(counter),
            None => Planned::Reaches(&self.rows),
        }
    }

    /// Whether the plan is of a key the peer of the face at `owner` declared.
    const fn owned_by(&self, owner: u32) -> bool {
        self.owner == owner
    }
}

/// The rows of `rows` whose patterns meet `key` ([`key_reaches`]), none for a key deeper than
/// the matcher's bound. Out of line: one body for every binding of a plan.
#[inline(never)]
fn compiled<'r>(key: &str, rows: impl Iterator<Item = (usize, RowRef<'r>)>) -> PlannedRows {
    #[cfg(test)]
    COMPILES.with(|count| count.set(count.get() + 1));
    let facts = KeyFacts::of(key);
    let mut set = PlannedRows::EMPTY;
    if past_matcher_depth(key, facts) {
        return set;
    }
    for (place, row) in rows {
        if key_reaches(&row, key, facts) {
            let held = set.insert(place);
            debug_assert!(held, "a plan has a bit for every place of the table");
        }
    }
    set
}

// How many plans were compiled on this thread: a test reads the difference.
#[cfg(test)]
std::thread_local! {
    pub(crate) static COMPILES: core::cell::Cell<usize> = const { core::cell::Cell::new(0) };
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::mem::{align_of, size_of};

    /// A plan is its owner, its key, its rows and the gate's answer, and nothing beside: the sum
    /// of the parts, rounded up to the row's alignment. Turned red by a field added to a plan,
    /// which every row of the plans' table would carry.
    #[test]
    fn a_plan_row_is_its_owner_key_rows_and_gate() {
        type Key = <crate::bounded::Static as Storage>::Key;
        let parts = size_of::<u32>()
            + size_of::<Key>()
            + size_of::<PlannedRows>()
            + size_of::<GateAnswer>();
        let align = align_of::<PlanRow<Key>>();
        assert!(
            size_of::<PlanRow<Key>>() <= parts.div_ceil(align) * align,
            "a plan is {} bytes, its parts {parts}",
            size_of::<PlanRow<Key>>()
        );
        assert_eq!(
            size_of::<PlannedRows>(),
            super::super::SUBSCRIBER_ROWS.div_ceil(64) * 8,
            "a plan's rows are a word of bits for each 64 places of the table of entities"
        );
    }
}
