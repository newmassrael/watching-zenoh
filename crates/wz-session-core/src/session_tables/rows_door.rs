// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The one door every move of the subscribers' rows and of the key gate passes through, and every
//! plan of a key a peer declared ([`super::plans`]): the epoch a sample's match cache and every
//! plan is read under and the readers told of the rows apart from the tables (`RowsPublished`)
//! are moved by the same call, so a move that reaches one reaches all. Their fields are this
//! module's alone: the tables cannot move a row without the epoch the plans are read at, nor bind
//! a plan but here.

use core::ptr::NonNull;

use super::plans::{PlanRow, Planned};
use super::{Presence, RowsPublished};
use crate::bounded::{Described, SeqPlace, Storage};
use crate::caps;
use crate::key_gate::{ClassId, KeyGate};
use crate::link_restriction::FaceLink;
use crate::pubsub::RowRef;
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

/// The epoch of the subscribers' rows, where their moves are told, and the plans they move.
pub(super) struct RowsDoor<Pub, P: Storage> {
    /// Moves with every row a peer's message may reach written or going, and with every key gate
    /// that replaces another ([`crate::pubsub::LocalSubscribers::epoch`]): a plan compiled at
    /// another epoch is compiled again where it is read.
    epoch: u64,
    /// Where the rows are told: no one until the session names where
    /// ([`super::SessionTables::publish_rows_to`]).
    published: Pub,
    /// The plan of each key a peer declared: none on a policy that keeps no plan, whose peers'
    /// messages walk the rows.
    plans: PlansKept<P>,
    /// The keys a peer declared that were left with no plan for want of a row, over the door's
    /// life: a message on each walks the rows.
    unplanned: u32,
}

impl<Pub: Default, P: Storage> RowsDoor<Pub, P> {
    /// No move yet, told to no one, and no plan.
    pub(super) fn new() -> Self {
        Self {
            epoch: 0,
            published: Pub::default(),
            plans: <P::PlanPresence as Presence>::empty(),
            unplanned: 0,
        }
    }
}

impl<Pub, P: Storage> RowsDoor<Pub, P> {
    /// The epoch the rows stand at.
    #[inline]
    pub(super) const fn epoch(&self) -> u64 {
        self.epoch
    }

    /// The subscriber's row at `place` of the one table of entities was written at `row`: every
    /// plan is read at a new epoch from here on, and the readers apart from the tables are told.
    pub(super) fn written<Row>(&mut self, place: usize, row: NonNull<Row>)
    where
        Pub: RowsPublished<Row>,
    {
        self.epoch = self.epoch.wrapping_add(1);
        if Pub::TOLD {
            self.published.written(place, row);
        }
    }

    /// The row at `place` of the one table of entities goes: every plan is read at a new epoch
    /// from here on, and the row is told before its slot is touched, where it is a row the readers
    /// apart from the tables read (`read_apart`, a subscriber's).
    pub(super) fn going<Row>(&mut self, place: usize, read_apart: bool)
    where
        Pub: RowsPublished<Row>,
    {
        self.epoch = self.epoch.wrapping_add(1);
        if read_apart && Pub::TOLD {
            self.published.withdrawn(place);
        }
    }

    /// A key gate that admits a peer's message without asking anything of it (`open`), or one
    /// that asks, replaces the one before it: every plan is read at a new epoch from here on.
    pub(super) fn gated<Row>(&mut self, open: bool)
    where
        Pub: RowsPublished<Row>,
    {
        self.epoch = self.epoch.wrapping_add(1);
        self.published.gated(open);
    }

    /// Tell `to` from here on, and no one told before.
    pub(super) fn publish_to(&mut self, to: Pub) {
        self.published = to;
    }

    /// Plan the keys the peer of the face at `owner` declares, one at a time: the plan's handle,
    /// compiled by the first message read through it. `None`, and nothing planned, on a policy
    /// that keeps no plan, and where the table has no row for it, which is counted.
    pub(super) fn bind(&mut self, lend: PlansLend<P>, owner: u32) -> Option<super::PlanHandle> {
        let plans = <P::PlanPresence as Presence>::get_mut(&mut self.plans)?;
        let planned = plans
            .vacant_in(lend)
            .map(|vacant| vacant.insert(PlanRow::bound(owner, self.epoch)).0);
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
    /// `link` ([`PlanRow::answer`]), compiled first against `gate` and the rows `rows` gives
    /// where it stands at another epoch, class or link; `None` for a plan let go.
    #[inline]
    pub(super) fn answer<'r, I>(
        &mut self,
        lend: PlansLend<P>,
        handle: super::PlanHandle,
        key: &str,
        face: (Option<ClassId>, FaceLink),
        gate: KeyGate<'_>,
        rows: impl FnOnce() -> I,
    ) -> Option<Planned<'_>>
    where
        I: Iterator<Item = (usize, RowRef<'r>)>,
    {
        let epoch = self.epoch;
        <P::PlanPresence as Presence>::get_mut(&mut self.plans)?
            .get_mut_in(lend, handle)
            .map(|plan| plan.answer(key, face, epoch, gate, rows))
    }

    /// Whether the plan `handle` names stands.
    #[cfg(test)]
    pub(super) fn holds(&self, lend: PlansLend<P>, handle: super::PlanHandle) -> bool {
        <P::PlanPresence as Presence>::get(&self.plans)
            .is_some_and(|plans| plans.get_in(lend, handle).is_some())
    }

    /// How many plans the door holds.
    pub(super) fn plans(&self) -> usize {
        <P::PlanPresence as Presence>::get(&self.plans).map_or(0, SlotMap::len)
    }

    /// The keys a peer declared that were left with no plan for want of a row.
    pub(super) const fn unplanned(&self) -> u32 {
        self.unplanned
    }

    /// Hold at most `rows` plans from here on, under the build's bound.
    pub(super) fn limit_plans_to(&mut self, rows: usize) {
        if let Some(plans) = <P::PlanPresence as Presence>::get_mut(&mut self.plans) {
            plans.limit_to(rows);
        }
    }
}

impl<Pub, P: Described> RowsDoor<Pub, P> {
    /// The two lines of the plans' table of a door at `at`, none where the policy keeps no plan.
    pub(super) const fn plans_at(at: usize) -> Option<[SeqPlace; 2]> {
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
impl<Pub> RowsDoor<Pub, crate::bounded::OnUse> {
    /// Hold the plans' table of all zero bytes to `rows` rows ([`SlotMap::count_to`]).
    pub(super) fn count_plans_to(&mut self, rows: usize) {
        if let Some(plans) =
            <<crate::bounded::OnUse as Storage>::PlanPresence as Presence>::get_mut(&mut self.plans)
        {
            plans.count_to(rows);
        }
    }
}
