// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The delivery plan of each key a peer declared: which subscribers a message from that peer on
//! the key reaches, compiled where what decides it changes and read, never worked out, where the
//! message arrives. The receive is a control plane that writes the session's routing state and a
//! data plane that carries out what it compiled, as a forwarding element's RIB compiles its FIB
//! (RFC 3746, the ForCES framework): no message pays for a match, and none pays more for its
//! traffic's shape (`docs/design/one-message-paths.md`, Receive).
//!
//! A plan is compiled where a message reads it at an epoch of the subscribers' rows and the key
//! gate other than the one it was compiled at ([`crate::pubsub::LocalSubscribers::epoch`]): a
//! move of the rows walks no plan, and the walk a message would make is made once for every
//! message after it until the rows move again. Its fields are this module's.

use core::num::NonZeroU8;

use super::Presence;
use crate::bounded::{Described, SeqPlace, Storage};
use crate::caps;
use crate::key_gate::{ClassId, KeyGate};
use crate::keyexpr_match::KeyFacts;
use crate::link_restriction::FaceLink;
use crate::match_set::PlaceSet;
use crate::pubsub::{past_matcher_depth, peer_admission, row_reaches, HeardFrom, RowRef};
use crate::slot_map::{SlotMap, SlotsLend};

/// The build's bound of the plans: one for each key the peers of a session may hold declared to
/// it at once.
pub const PLAN_ROWS: usize = caps::SESSION_MAX_PEER_KEYEXPR_ALIASES;

/// The plans' table.
type Plans<P> = SlotMap<super::kind::Plan, PlanRow, PLAN_ROWS, P>;

/// The plans' table where the policy keeps one ([`Storage::PlanPresence`]).
type PlansKept<P> = <<P as Storage>::PlanPresence as Presence>::Table<Plans<P>>;

/// What the tables' set lends the plans' table.
pub(super) type PlansLend<P> = SlotsLend<PlanRow, PLAN_ROWS, P>;

/// The plan of each key a peer declared, and the keys left with none.
pub(super) struct PlanTable<P: Storage> {
    /// The plans: none on a policy that keeps no plan, whose peers' messages walk the rows.
    plans: PlansKept<P>,
    /// The keys a peer declared that were left with no plan for want of a row, over the table's
    /// life: a message on each walks the rows.
    unplanned: u32,
}

impl<P: Storage> PlanTable<P> {
    /// No plan.
    pub(super) fn new() -> Self {
        Self {
            plans: <P::PlanPresence as Presence>::empty(),
            unplanned: 0,
        }
    }

    /// Plan the keys the peer of the face at `owner` declares, one at a time, the rows standing
    /// at `epoch`: the plan's handle, compiled by the first message read through it. `None`, and
    /// nothing planned, on a policy that keeps no plan, and where the table has no row for it,
    /// which is counted.
    pub(super) fn bind(
        &mut self,
        lend: PlansLend<P>,
        owner: u32,
        epoch: u64,
    ) -> Option<super::PlanHandle> {
        let plans = <P::PlanPresence as Presence>::get_mut(&mut self.plans)?;
        let planned = plans
            .vacant_in(lend)
            .map(|vacant| vacant.insert(PlanRow::bound(owner, epoch)).0);
        if planned.is_none() {
            self.unplanned = self.unplanned.saturating_add(1);
        }
        planned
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

    /// What the plan `handle` names answers a message on `key` from a face of `class` through
    /// `link` ([`PlanRow::answer`]), the rows and the gate standing at `at`: compiled first
    /// against the rows `rows` gives where it was compiled at another epoch, class or link;
    /// `None` for a plan let go.
    #[inline]
    pub(super) fn answer<'r, I>(
        &mut self,
        lend: PlansLend<P>,
        handle: super::PlanHandle,
        key: &str,
        face: (Option<ClassId>, FaceLink),
        at: (u64, KeyGate<'_>),
        rows: impl FnOnce() -> I,
    ) -> Option<Planned<'_>>
    where
        I: Iterator<Item = (usize, RowRef<'r>)>,
    {
        <P::PlanPresence as Presence>::get_mut(&mut self.plans)?
            .get_mut_in(lend, handle)
            .map(|plan| plan.answer(key, face, at, rows))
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

    /// The keys a peer declared that were left with no plan for want of a row.
    pub(super) const fn unplanned(&self) -> u32 {
        self.unplanned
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

/// The face a plan is compiled for: the place of the face whose peer declared the key in the
/// session's table of faces, which the plan goes with ([`super::SessionTables::forget_face_plans`]),
/// the class the key gate asks the key for, and the link the subscribers' rows admit a message
/// through.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PlanFace {
    /// The face's place in the session's table of faces.
    pub owner: u32,
    /// The declared peer the face's peer is, `None` for one the image does not declare.
    pub class: Option<ClassId>,
    /// The link the face came in on.
    pub link: FaceLink,
}

/// What a plan answers a message on its key from the face it was asked for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Planned<'a> {
    /// Hand it to the subscribers' rows at these places of the one table of entities, in their
    /// order: the key gate admitted the key.
    Reaches(&'a PlannedRows),
    /// The key gate refused the key: count the refusal in this counter
    /// ([`KeyGate::count_refusal`]), and reach no row.
    Refused(NonZeroU8),
    /// The key reaches a row past the places a plan holds, which only a table that grows past
    /// the build's bound places one at: the message walks the rows.
    Unplanned,
}

/// A plan's answer, as it keeps it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Answer {
    Reaches(PlannedRows),
    Refused(NonZeroU8),
    Unplanned,
}

/// A row of the plans' table: the face whose peer declared a key, the epoch of the subscribers'
/// rows and of the key gate the plan was compiled at, and what a message on the key reaches.
///
/// A plan is compiled where a message reads it and finds it compiled at another epoch or for
/// another class or link, and is read as it stands until either moves: no move of the rows or of
/// the gate walks the plans, and a message on a key whose rows did not move matches no row. The
/// key is the message's own, which names the plan's alias by its id alone, so the plan keeps none.
#[derive(Debug)]
pub struct PlanRow {
    face: PlanFace,
    compiled_at: u64,
    answer: Answer,
}

impl PlanRow {
    /// The plan of a key the peer of the face at `owner` declared, compiled at no epoch, so the
    /// first message on it compiles it: `epoch` is the epoch the rows stand at as it is bound.
    const fn bound(owner: u32, epoch: u64) -> Self {
        Self {
            face: PlanFace {
                owner,
                class: None,
                link: FaceLink::UNNAMED,
            },
            compiled_at: epoch.wrapping_sub(1),
            answer: Answer::Unplanned,
        }
    }

    /// What the plan answers a message on `key` from a face of `class` through `link`, the
    /// rows standing at `epoch` and the key gate being `gate`: compiled first against them and
    /// the subscribers' rows `rows` gives, where it was compiled at another epoch or for another
    /// class or link.
    fn answer<'r, I>(
        &mut self,
        key: &str,
        (class, link): (Option<ClassId>, FaceLink),
        (epoch, gate): (u64, KeyGate<'_>),
        rows: impl FnOnce() -> I,
    ) -> Planned<'_>
    where
        I: Iterator<Item = (usize, RowRef<'r>)>,
    {
        if self.compiled_at != epoch || self.face.class != class || self.face.link != link {
            self.face.class = class;
            self.face.link = link;
            self.compiled_at = epoch;
            self.answer = compiled(key, class, link, gate, rows());
        }
        match &self.answer {
            Answer::Reaches(set) => Planned::Reaches(set),
            Answer::Refused(counter) => Planned::Refused(*counter),
            Answer::Unplanned => Planned::Unplanned,
        }
    }

    /// Whether the plan is of a key the peer of the face at `owner` declared.
    const fn owned_by(&self, owner: u32) -> bool {
        self.face.owner == owner
    }
}

/// What a message on `key` from a face of `class` through `link` reaches: the key gate asked of
/// the key, a copy of it so that no refusal is counted for a message no one sent, then every row
/// matched by the rule every walk of the subscribers keeps ([`row_reaches`]). Out of line: one
/// body for every reader of a plan.
#[inline(never)]
fn compiled<'r>(
    key: &str,
    class: Option<ClassId>,
    link: FaceLink,
    gate: KeyGate<'_>,
    rows: impl Iterator<Item = (usize, RowRef<'r>)>,
) -> Answer {
    #[cfg(test)]
    COMPILES.with(|count| count.set(count.get() + 1));
    let mut asked = gate;
    let facts = KeyFacts::of(key);
    match peer_admission(&mut asked, key, class) {
        Err(refusal) => Answer::Refused(refusal.counter()),
        // A key deeper than the matcher's bound reaches no row.
        Ok(_) if past_matcher_depth(key, facts) => Answer::Reaches(PlannedRows::EMPTY),
        Ok(_) => {
            let mut set = PlannedRows::EMPTY;
            for (place, row) in rows {
                if row_reaches(&row, key, facts, HeardFrom::Peer(link)) && !set.insert(place) {
                    return Answer::Unplanned;
                }
            }
            Answer::Reaches(set)
        }
    }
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

    /// A plan is its face, the epoch it was compiled at and its answer, and nothing beside: the
    /// sum of the parts, rounded up to the row's alignment. Turned red by a field added to a plan,
    /// which every row of the plans' table would carry.
    #[test]
    fn a_plan_row_is_its_face_epoch_and_answer() {
        let parts = size_of::<PlanFace>() + size_of::<u64>() + size_of::<Answer>();
        let align = align_of::<PlanRow>();
        assert!(
            size_of::<PlanRow>() <= parts.div_ceil(align) * align,
            "a plan is {} bytes, its parts {parts}",
            size_of::<PlanRow>()
        );
        assert_eq!(
            size_of::<PlannedRows>(),
            super::super::SUBSCRIBER_ROWS.div_ceil(64) * 8,
            "a plan's rows are a word of bits for each 64 places of the table of entities"
        );
    }
}
