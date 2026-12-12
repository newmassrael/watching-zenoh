// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The delivery plan of each key a message is delivered on: which rows of the one table of
//! entities a message, a token or a query on the key reaches, compiled where what decides it
//! changes and read, never worked out, where the message arrives. The receive is a control plane that writes the session's routing state and a
//! data plane that carries out what it compiled, as a forwarding element's RIB compiles its FIB
//! (RFC 3746, the ForCES framework): no message pays for a match, and none pays more for its
//! traffic's shape (`docs/design/one-message-paths.md`, Receive).
//!
//! A plan holds the rows whose patterns meet its key, which is all a key decides: what a row decides
//! alone (whom it hears from, through which faces, what it is handed) is read off each row a plan
//! names, so one plan answers every message on its key from any face. A declaration, an
//! undeclaration and a key gate replaced write no plan: each moves the table's count of moves
//! ([`PlanTable::moved`]), and a plan compiled under another count is compiled again as it is
//! next read, so the control plane pays for a move once per key read after it and a message
//! read where nothing moved matches no row.
//!
//! The keys planned are the keys a peer declared, each bound with its alias and let go with it,
//! and the keys messages were seen on, kept in the rows left for them
//! ([`PlanTable::keep_seen`]): a key no plan holds is a miss, compiled by the control plane the
//! message calls into, kept where a row is left and delivered by the plan it compiled either way.
//! A seen key's plan goes to make room for another by the clock's second chance (Corbato, "A
//! Paging Experiment with the Multics System", 1968): a plan read since the hand last passed it
//! is passed once more.

use core::num::NonZeroU8;

use super::Presence;
use crate::bounded::{Described, KeyBacking, SeqPlace, Storage};
use crate::caps;
use crate::key_gate::{ClassId, KeyGate};
use crate::match_set::PlaceSet;
use crate::pubsub::peer_admission;
use crate::slot_map::{SlotMap, SlotsLend, SlotsMut};

/// The build's bound of the plans of keys seen on messages: as many as the receive match cache
/// remembers keys, the larger of its two counts.
pub const SEEN_PLAN_ROWS: usize = if caps::MATCH_MEMO_SLOTS > caps::MATCH_MEMO_FIXED_SLOTS {
    caps::MATCH_MEMO_SLOTS
} else {
    caps::MATCH_MEMO_FIXED_SLOTS
};

/// The build's bound of the plans: one for each key the peers of a session may hold declared to
/// it at once, and the plans of keys seen beside them, so a row is never short for either.
pub const PLAN_ROWS: usize = caps::SESSION_MAX_PEER_KEYEXPR_ALIASES + SEEN_PLAN_ROWS;

/// The plans of keys seen on messages a table of policy `P` keeps, the session stating
/// `stated` (`MATCH_MEMO_SLOTS`): a table that grows with the allocator keeps the stated count, a
/// table of fixed size the build's `MATCH_MEMO_FIXED_SLOTS`, and a table whose rows are lent at
/// open none, its plans' rows being the aliases' alone. A message on a key no plan holds is then
/// delivered by a plan compiled for it alone.
pub(crate) const fn seen_rows<P: Storage>(stated: usize) -> usize {
    let rows = if P::LENT_AT_OPEN {
        0
    } else if P::ENFORCES_CAPACITY {
        caps::MATCH_MEMO_FIXED_SLOTS
    } else {
        stated
    };
    if rows < SEEN_PLAN_ROWS {
        rows
    } else {
        SEEN_PLAN_ROWS
    }
}

/// The plans' table.
type Plans<P> = SlotMap<super::kind::Plan, PlanRow<<P as Storage>::Key>, PLAN_ROWS, P>;

/// The plans' table where the policy keeps one ([`Storage::PlanPresence`]).
type PlansKept<P> = <<P as Storage>::PlanPresence as Presence>::Table<Plans<P>>;

/// What the tables' set lends the plans' table.
pub(super) type PlansLend<P> = SlotsLend<PlanRow<<P as Storage>::Key>, PLAN_ROWS, P>;

/// The plans' table, lent.
type PlansMut<'a, P> =
    SlotsMut<'a, super::kind::Plan, PlanRow<<P as Storage>::Key>, <P as Storage>::Layout>;

/// A key the plans' table has no row for: the declaration that would have bound it is refused, as
/// a declaration past its table's bound is, so no message is ever left without a plan.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PlansExhausted;

/// The plan of each key a peer declared and of the keys seen on messages, and what the table
/// counts of them.
pub(super) struct PlanTable<P: Storage> {
    /// The plans: none on a policy that keeps no plan, every message of which is delivered by a
    /// plan compiled for it alone.
    plans: PlansKept<P>,
    /// The rows the aliases' plans may take ([`Self::limit_to`]), and how many they take.
    alias_rows: usize,
    aliases: usize,
    /// The plans of keys seen on messages, and what the clock reads of them.
    seen: SeenPlans,
    /// The keys a peer declared that were refused for want of a plan's row, over the table's life.
    refused: u32,
    /// The moves of the rows of the one table of entities and of the key gate the plans are read
    /// under ([`Self::moved`]); `0` before the first, which no row was written under.
    epoch: u32,
}

/// The plans of keys seen on messages the table keeps: a handle for each of its rows, looked
/// through for a key no alias names and passed by the clock's hand for one to let go.
struct SeenPlans {
    /// The plans kept, at most `rows` of them.
    kept: [Option<super::PlanHandle>; SEEN_PLAN_ROWS],
    /// The rows the table keeps seen plans in ([`seen_rows`]).
    rows: usize,
    /// The row the clock's hand stands at.
    hand: usize,
    /// The messages delivered on a key no plan held, and the seen plans let go to make room for
    /// another, over the table's life.
    missed: u32,
    evicted: u32,
}

impl<P: Storage> PlanTable<P> {
    /// Whether a table of the policy may keep a plan of a key seen on a message: a policy whose
    /// rows are lent at open, or whose build keeps no row for them, keeps none, and its messages
    /// on a key no alias names are each delivered by a plan compiled for it.
    pub(super) const KEEPS_SEEN: bool = <P::PlanPresence as Presence>::KEPT
        && SEEN_PLAN_ROWS > 0
        && !P::LENT_AT_OPEN
        && !(P::ENFORCES_CAPACITY && caps::MATCH_MEMO_FIXED_SLOTS == 0);

    /// No plan, room kept for the seen keys the build's default states.
    pub(super) fn new() -> Self {
        Self {
            plans: <P::PlanPresence as Presence>::empty(),
            alias_rows: caps::SESSION_MAX_PEER_KEYEXPR_ALIASES,
            aliases: 0,
            seen: SeenPlans {
                kept: [None; SEEN_PLAN_ROWS],
                rows: seen_rows::<P>(
                    <crate::limits::MatchMemoSlots as crate::limit_binding::LimitSpec>::DEFAULT,
                ),
                hand: 0,
                missed: 0,
                evicted: 0,
            },
            refused: 0,
            epoch: 0,
        }
    }

    /// Plan `key`, which the peer of the face at `owner` declared, to be compiled as it is first
    /// read: the plan's handle. `Ok(None)`, and nothing planned, on a policy that keeps no plan;
    /// [`PlansExhausted`], counted, where the table has no row for it.
    pub(super) fn bind(
        &mut self,
        lend: PlansLend<P>,
        owner: u32,
        key: P::Key,
    ) -> Result<Option<super::PlanHandle>, PlansExhausted> {
        let Some(plans) = <P::PlanPresence as Presence>::get_mut(&mut self.plans) else {
            return Ok(None);
        };
        // The seen keys' rows are theirs alone: an alias takes none of them.
        let vacant = if self.aliases < self.alias_rows {
            plans.vacant_in(lend)
        } else {
            None
        };
        let Some(vacant) = vacant else {
            self.refused = self.refused.saturating_add(1);
            return Err(PlansExhausted);
        };
        self.aliases = self.aliases.saturating_add(1);
        Ok(Some(
            vacant
                .insert(PlanRow::new(
                    PlanOf::Alias { owner },
                    key,
                    PlannedRows::EMPTY,
                    0,
                ))
                .0,
        ))
    }

    /// Let the plan of an alias `handle` names go.
    pub(super) fn unbind(&mut self, lend: PlansLend<P>, handle: super::PlanHandle) {
        if let Some(plans) = <P::PlanPresence as Presence>::get_mut(&mut self.plans) {
            if plans.lend(lend).discard(handle).is_some() {
                self.aliases = self.aliases.saturating_sub(1);
            }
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
            if owned && plans.discard(handle).is_some() {
                self.aliases = self.aliases.saturating_sub(1);
            }
        }
    }

    /// The plan the table keeps of `key`, seen on a message that named it by no alias: its
    /// handle, the plan marked read so the clock passes it once more. `None` where none is kept.
    pub(super) fn find_seen(&mut self, lend: PlansLend<P>, key: &str) -> Option<super::PlanHandle> {
        if !Self::KEEPS_SEEN {
            return None;
        }
        let plans = <P::PlanPresence as Presence>::get_mut(&mut self.plans)?;
        let mut plans = plans.lend(lend);
        let kept = self.seen.kept.get(..self.seen.rows).unwrap_or(&[]);
        kept.iter().flatten().copied().find(|handle| {
            plans.get_mut(*handle).is_some_and(|plan| {
                let found = plan.key.as_str() == key;
                if found {
                    plan.of = PlanOf::Seen { read: true };
                }
                found
            })
        })
    }

    /// Count a message delivered on a key no plan held: what the plans kept missed.
    pub(super) fn miss(&mut self) {
        if !Self::KEEPS_SEEN {
            return;
        }
        self.seen.missed = self.seen.missed.saturating_add(1);
    }

    /// Keep the plan of `key`, seen on a message no plan held, reaching `rows`: its handle, the
    /// plan the clock's hand passes unread let go where the seen plans' rows are all taken.
    /// `None`, nothing kept, where the table keeps no plan of a seen key.
    pub(super) fn keep_seen(
        &mut self,
        lend: PlansLend<P>,
        key: P::Key,
        rows: PlannedRows,
    ) -> Option<super::PlanHandle> {
        if !Self::KEEPS_SEEN || self.seen.rows == 0 {
            return None;
        }
        let at = self.epoch;
        let plans = <P::PlanPresence as Presence>::get_mut(&mut self.plans)?;
        let row = self.seen.row_for::<P>(&mut plans.lend(lend))?;
        let (handle, _) = plans.vacant_in(lend)?.insert(PlanRow::new(
            PlanOf::Seen { read: false },
            key,
            rows,
            at,
        ));
        *self.seen.kept.get_mut(row)? = Some(handle);
        Some(handle)
    }

    /// What the plan `handle` names answers a message on its key, the plan marked read: the
    /// rows it names where `gate` is `None`, the message put to no key gate, else what the key
    /// gate answers a face of the class it holds ([`PlanRow::answer`]). A plan compiled under
    /// another count of moves than the table's ([`Self::moved`]) is compiled again first, by
    /// `compile`, and asks the key gate again. `None` for a plan let go.
    #[inline]
    pub(super) fn read(
        &mut self,
        lend: PlansLend<P>,
        handle: super::PlanHandle,
        gate: Option<(Option<ClassId>, KeyGate<'_>)>,
        compile: impl FnOnce(&str) -> PlannedRows,
    ) -> Option<Planned<'_>> {
        let epoch = self.epoch;
        let plan =
            <P::PlanPresence as Presence>::get_mut(&mut self.plans)?.get_mut_in(lend, handle)?;
        if let PlanOf::Seen { read } = &mut plan.of {
            *read = true;
        }
        if plan.at != epoch {
            plan.rows = compile(plan.key.as_str());
            plan.gate = GateAnswer::Unasked;
            plan.at = epoch;
        }
        Some(match gate {
            Some((class, gate)) => plan.answer(class, gate),
            None => Planned::Reaches(&plan.rows),
        })
    }

    /// The rows of the one table of entities or the key gate moved: every plan is compiled again
    /// as it is next read. The count is compared for equality alone; it wraps to `1`, never to
    /// `0`, which a plan bound and not compiled yet carries, and every plan is marked so as it
    /// wraps, so a plan last compiled a whole turn of the count ago is not taken as current. Out of
    /// line: one body for every write and going of a row and every gate replaced.
    #[inline(never)]
    pub(super) fn moved(&mut self, lend: PlansLend<P>) {
        if let Some(next) = self.epoch.checked_add(1) {
            self.epoch = next;
            return;
        }
        self.epoch = 1;
        if let Some(plans) = <P::PlanPresence as Presence>::get_mut(&mut self.plans) {
            for (_, plan) in plans.lend(lend).iter_mut() {
                plan.at = 0;
            }
        }
    }

    /// Set the count of moves to `epoch`, as that many moves would.
    #[cfg(test)]
    pub(super) fn moves_at(&mut self, epoch: u32) {
        self.epoch = epoch;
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

    /// The messages delivered on a key no plan held, and the seen keys' plans let go to make room
    /// for another, over the table's life.
    pub(super) const fn missed(&self) -> (u32, u32) {
        (self.seen.missed, self.seen.evicted)
    }

    /// The rows the table keeps plans of seen keys in.
    pub(super) const fn seen_rows(&self) -> usize {
        if Self::KEEPS_SEEN {
            self.seen.rows
        } else {
            0
        }
    }

    /// Hold the aliases' plans to at most `rows` from here on, under the build's bound, and the
    /// seen keys' to theirs beside them.
    pub(super) fn limit_to(&mut self, rows: usize) {
        self.alias_rows = rows;
        let seen = self.seen_rows();
        if let Some(plans) = <P::PlanPresence as Presence>::get_mut(&mut self.plans) {
            plans.limit_to(rows.saturating_add(seen));
        }
    }

    /// Keep plans of seen keys in the rows a session stating `stated` (`MATCH_MEMO_SLOTS`) is
    /// given ([`seen_rows`]), letting go of every one kept so far.
    pub(super) fn limit_seen_to(&mut self, lend: PlansLend<P>, stated: usize) {
        if !Self::KEEPS_SEEN {
            return;
        }
        if let Some(plans) = <P::PlanPresence as Presence>::get_mut(&mut self.plans) {
            let mut kept = plans.lend(lend);
            for handle in self.seen.kept.iter_mut().filter_map(Option::take) {
                let _ = kept.discard(handle);
            }
        }
        self.seen.rows = seen_rows::<P>(stated);
        self.seen.hand = 0;
        let aliases = self.alias_rows;
        self.limit_to(aliases);
    }
}

impl SeenPlans {
    /// The row of the seen plans a new one is kept in: the first free, else the row of the plan
    /// the clock's hand finds unread since it last passed, let go of, the read ones it passes
    /// marked unread. A plan let go elsewhere leaves its row as free as one never taken. `None`
    /// where no row is kept.
    fn row_for<P: Storage>(&mut self, plans: &mut PlansMut<'_, P>) -> Option<usize> {
        let kept = self.kept.get_mut(..self.rows)?;
        if let Some(free) = kept
            .iter()
            .position(|kept| kept.is_none_or(|handle| plans.get_mut(handle).is_none()))
        {
            return Some(free);
        }
        // Every row holds a plan: two turns of the hand find one, the first marking unread every
        // plan it passes. No row kept ends the walk at its first step.
        loop {
            let at = self.hand;
            let rows = kept.len();
            let slot = kept.get_mut(at)?;
            self.hand = at.checked_add(1).filter(|next| *next < rows).unwrap_or(0);
            let Some(handle) = *slot else {
                return Some(at);
            };
            match plans.get_mut(handle) {
                Some(PlanRow {
                    of: PlanOf::Seen { read },
                    ..
                }) if *read => *read = false,
                _ => {
                    let _ = plans.discard(handle);
                    *slot = None;
                    self.evicted = self.evicted.saturating_add(1);
                    return Some(at);
                }
            }
        }
    }
}

#[cfg(feature = "alloc")]
impl PlanTable<crate::bounded::OnUse> {
    /// Hold the plans' table of all zero bytes to `rows` rows of the aliases' plans and the seen
    /// keys' the build keeps beside them ([`SlotMap::count_to`]).
    pub(super) fn count_to(&mut self, rows: usize) {
        self.alias_rows = rows;
        if Self::KEEPS_SEEN {
            self.seen.rows = seen_rows::<crate::bounded::OnUse>(0);
        }
        let seen = self.seen_rows();
        if let Some(plans) =
            <<crate::bounded::OnUse as Storage>::PlanPresence as Presence>::get_mut(&mut self.plans)
        {
            plans.count_to(rows.saturating_add(seen));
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

/// The places of the one table of entities a plan reaches: a bit for every place the table has at
/// the build's bound, so a plan of a table held to that bound names every row its key reaches,
/// whatever place the row took.
pub type PlannedRows = PlaceSet<{ super::SUBSCRIBER_ROWS.div_ceil(64) }>;

/// What a plan answers a message on its key.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Planned<'a> {
    /// Hand it to the rows at these places of the one table of entities, in their order, each
    /// that is handed the message's record and hears it: the key gate admitted the key, or the
    /// message was put to none.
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

/// Who named a plan's key: the peer of a face, by an alias the plan goes with, or a message that
/// named it by no alias, whose plan is `read` since the clock's hand last passed it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PlanOf {
    Alias { owner: u32 },
    Seen { read: bool },
}

/// A row of the plans' table: who named a key, the key, the rows whose patterns meet it, what
/// the key gate answered for it, and the count of moves both were read under.
///
/// The rows are compiled as the plan is first read after the rows of the one table of entities or
/// the key gate moved ([`PlanTable::moved`]); the gate is asked at the first message from a face
/// of a class it was not asked for since. A message read where nothing moved matches no row.
#[derive(Debug)]
pub struct PlanRow<K> {
    of: PlanOf,
    key: K,
    rows: PlannedRows,
    gate: GateAnswer,
    at: u32,
}

impl<K: KeyBacking> PlanRow<K> {
    /// The plan of `key`, named as `of` says, reaching `rows` as compiled under the count of
    /// moves `at`.
    const fn new(of: PlanOf, key: K, rows: PlannedRows, at: u32) -> Self {
        Self {
            of,
            key,
            rows,
            gate: GateAnswer::Unasked,
            at,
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
                let refused = refusal_of(gate, self.key.as_str(), class);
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
        matches!(self.of, PlanOf::Alias { owner: of } if of == owner)
    }
}

/// What the key gate `gate` answers a message on `key` from a face of `class`: the counter of its
/// refusal, `None` where it admits the key. Asked of a copy, so that no refusal is counted for a
/// message no one sent. Out of line: one body for a plan's answer and a missed key's.
#[inline(never)]
pub(super) fn refusal_of(
    mut gate: KeyGate<'_>,
    key: &str,
    class: Option<ClassId>,
) -> Option<NonZeroU8> {
    peer_admission(&mut gate, key, class)
        .err()
        .map(|refusal| refusal.counter())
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

    /// A plan is who named its key, its key, its rows, the gate's answer and the count of moves
    /// they were read under, and nothing beside:
    /// the sum of the parts, rounded up to the row's alignment. Turned red by a field added to a
    /// plan, which every row of the plans' table would carry.
    #[test]
    fn a_plan_row_is_its_naming_key_rows_gate_and_count() {
        type Key = <crate::bounded::Static as Storage>::Key;
        let parts = size_of::<PlanOf>()
            + size_of::<Key>()
            + size_of::<PlannedRows>()
            + size_of::<GateAnswer>()
            + size_of::<u32>();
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
        assert!(
            size_of::<PlanOf>() <= 2 * size_of::<u32>(),
            "who named a key is an owner's place or a mark"
        );
    }

    /// A table whose rows are lent at open keeps no seen plan, a table of fixed size the build's
    /// fixed count and a growing one the count stated, none past the build's bound. Turned red by
    /// `seen_rows` reading the stated count for a lent policy.
    #[test]
    fn the_seen_plans_kept_follow_the_policy_and_the_build() {
        assert_eq!(seen_rows::<crate::bounded::Region>(8), 0);
        assert_eq!(seen_rows::<crate::bounded::Lent>(8), 0);
        assert_eq!(
            seen_rows::<crate::bounded::Static>(8),
            caps::MATCH_MEMO_FIXED_SLOTS,
            "the seen rows' bound is at least the fixed count"
        );
        #[cfg(feature = "alloc")]
        {
            assert_eq!(seen_rows::<crate::bounded::Heap>(1), 1.min(SEEN_PLAN_ROWS));
            assert_eq!(
                seen_rows::<crate::bounded::Heap>(usize::MAX),
                SEEN_PLAN_ROWS,
                "never past the build's bound"
            );
        }
    }
}
