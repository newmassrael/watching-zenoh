// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The gates of the session's publishers on its unicast links (`publisher-link-gate`), whose
//! rule is the session core's ([`wz_session_core::publisher_link_gate`]): which history queryables the
//! publishers name, each by the number the publisher's filter row keeps ([`HistorySources`]), and
//! each face's gate of each of them with the face's wait ([`FaceGates`]), kept with the face's
//! record and renewed as its link comes up. A put reads the gate of its publisher's number on each
//! face as it is decided ([`GatedBy`]), so every send of the put reads one verdict.

use core::num::NonZeroU32;
use core::sync::atomic::Ordering;

use wz_capi_port::{GateReport, Refusal, StatementNotHonoured};
use wz_runtime_coop::faces::FacePlaces;
use wz_session_core::publisher_link_gate::{GateDue, LinkGate};
use wz_session_core::session_tables::{DeclaredRow, DeclaredTable, WriteFilterHandle};
use wz_session_core::wire_id::EntityId;

use super::push::FilterRowOf;
use super::query::QueryableCall;
use super::{
    tables, ClockSource, CoopLinks, EngineCallbacks, EngineState, FaceWires, Reach, Session,
};

/// The history queryables the session's publishers name at once: publishers that name one share
/// its number, and every face keeps a gate of each number.
pub(super) const HISTORY_SOURCES: usize = 4;

/// One number of a history queryable.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Source {
    /// The queryable while it stands: `None` for a free number, and once it was undeclared.
    queryable: Option<EntityId>,
    /// How many publishers name it: the number is free at none.
    publishers: u16,
    /// Whether the queryable was undeclared before the last of its publishers.
    gone: bool,
}

/// The history queryables the session's publishers name ([`HISTORY_SOURCES`] of them).
#[derive(Debug)]
pub(super) struct HistorySources {
    rows: [Source; HISTORY_SOURCES],
}

impl HistorySources {
    /// No publisher names a queryable.
    pub(super) const fn new() -> Self {
        Self {
            rows: [Source {
                queryable: None,
                publishers: 0,
                gone: false,
            }; HISTORY_SOURCES],
        }
    }

    /// The number of `queryable` for one more publisher that names it: the one its other
    /// publishers share, else a free one, with whether it is new to the faces (each face's gate of
    /// it is to be closed afresh). `None` when every number names another queryable.
    pub(super) fn name(&mut self, queryable: EntityId) -> Option<(u8, bool)> {
        if let Some(at) = self.of(queryable) {
            let row = self.rows.get_mut(usize::from(at))?;
            row.publishers = row.publishers.saturating_add(1);
            return Some((at, false));
        }
        let (at, row) = self
            .rows
            .iter_mut()
            .enumerate()
            .find(|(_, row)| row.publishers == 0)?;
        let at = u8::try_from(at).ok()?;
        *row = Source {
            queryable: Some(queryable),
            publishers: 1,
            gone: false,
        };
        Some((at, true))
    }

    /// One publisher of number `at` went: the number is free once none is left.
    pub(super) fn release(&mut self, at: u8) {
        if let Some(row) = self.rows.get_mut(usize::from(at)) {
            row.publishers = row.publishers.saturating_sub(1);
            if row.publishers == 0 {
                *row = Source::default();
            }
        }
    }

    /// The number of `queryable` while it stands and a publisher names it.
    pub(super) fn of(&self, queryable: EntityId) -> Option<u8> {
        let at = self
            .rows
            .iter()
            .position(|row| row.publishers > 0 && row.queryable == Some(queryable))?;
        u8::try_from(at).ok()
    }

    /// `queryable` was undeclared: its number, whose gates open by the wait alone from here, and
    /// which its publishers report gone; `None` for a queryable no publisher names.
    pub(super) fn gone(&mut self, queryable: EntityId) -> Option<u8> {
        let at = self.of(queryable)?;
        let row = self.rows.get_mut(usize::from(at))?;
        row.queryable = None;
        row.gone = true;
        Some(at)
    }

    /// Whether the queryable of number `at` was undeclared before its publishers.
    pub(super) fn is_gone(&self, at: u8) -> bool {
        self.rows.get(usize::from(at)).is_some_and(|row| row.gone)
    }
}

/// One face's gates, of each number of [`HistorySources`], and the wait of its link's current
/// incarnation, which every gate of the face reads.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct FaceGates {
    due: GateDue,
    gates: [LinkGate; HISTORY_SOURCES],
}

impl FaceGates {
    /// The gates of a face no link of which came up: closed, and no wait.
    pub(super) const CLOSED: Self = Self {
        due: GateDue::UNSET,
        gates: [LinkGate::CLOSED; HISTORY_SOURCES],
    };

    /// The face's link came up: a new incarnation, whose wait is unset and each of whose gates is
    /// closed, what each knows of its queryable kept.
    pub(super) fn renew(&mut self) {
        self.due = GateDue::UNSET;
        for gate in &mut self.gates {
            *gate = gate.renewed();
        }
    }

    /// Number `at` names a queryable afresh: its gate closed, knowing nothing of one.
    pub(super) fn reset(&mut self, at: u8) {
        if let Some(gate) = self.gates.get_mut(usize::from(at)) {
            *gate = LinkGate::CLOSED;
        }
    }

    /// The link's first declarations are over both ways at `now_us`: its gates may open `wait_ms`
    /// later. The first time stands.
    pub(super) fn settle(&mut self, now_us: u64, wait_ms: NonZeroU32) {
        self.due.settle(now_us, wait_ms);
    }

    /// A callback of number `at`'s queryable began at `now_us` for a query of the link.
    pub(super) fn began(&mut self, at: u8, now_us: u64) {
        let due = self.due;
        if let Some(gate) = self.gates.get_mut(usize::from(at)) {
            gate.query_began(due, now_us);
        }
    }

    /// That callback returned.
    pub(super) fn returned(&mut self, at: u8) {
        if let Some(gate) = self.gates.get_mut(usize::from(at)) {
            gate.query_returned();
        }
    }

    /// Number `at`'s queryable was undeclared.
    pub(super) fn gone(&mut self, at: u8) {
        if let Some(gate) = self.gates.get_mut(usize::from(at)) {
            gate.queryable_gone();
        }
    }

    /// Whether a put gated by number `at` goes on the link at `now_us`.
    pub(super) fn is_open(&self, at: u8, now_us: u64) -> bool {
        self.gates
            .get(usize::from(at))
            .is_some_and(|gate| gate.is_open(self.due, now_us))
    }
}

/// What a put's reach reads of its publisher's gate: the number of the publisher's history and the
/// time the put was decided at, so each face is judged as the put was decided.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct GatedBy {
    pub(super) at: u8,
    pub(super) now_us: u64,
}

impl GatedBy {
    /// Whether the put goes on a face whose gates are `gates`.
    pub(super) fn admits(self, gates: &FaceGates) -> bool {
        gates.is_open(self.at, self.now_us)
    }
}

/// Settle the wait of face `at`'s gates once the first declarations of its link are over both
/// ways, by the one rule every engine reads that by (`wz_capi_port::LinkFacts::synced`): called
/// where either end of them is read (the session's replay to the link finishing, a Declare of the
/// peer dispatched), so the second end settles it as it happens. A session that states no wait
/// settles none, and a face whose wait is settled keeps it.
pub(super) fn settle<
    L: CoopLinks + 'static,
    C: ClockSource + Clone + 'static,
    Abi: EngineCallbacks,
>(
    core: &mut EngineState<L, C, Abi>,
    at: usize,
) {
    let Some(wait) = core.engine.config.link_gate_wait else {
        return;
    };
    let synced = core.faces.place(at).is_some_and(|place| {
        place.face.up.facts.get().is_some_and(|facts| {
            wz_capi_port::LinkFacts::synced(
                place.face.up.replay.finished(),
                facts.peer_hat,
                place
                    .row
                    .peer
                    .remote_subscribers()
                    .initial_declarations_final(),
            )
        })
    });
    if !synced {
        return;
    }
    let now_us = core.engine.now_us();
    if let Some(face) = core.faces.face_mut(at) {
        face.up.gates.settle(now_us, wait.ms);
    }
}

/// A callback of the queryable `id` began (`began`) or returned for a query that came over the
/// link of `generation` at face place `at`: counted by the face's gate of the queryable's number,
/// while a publisher names it and the face holds that link still. Whether it was counted.
fn tell_query<L: CoopLinks + 'static, C: ClockSource + Clone + 'static, Abi: EngineCallbacks>(
    core: &mut EngineState<L, C, Abi>,
    id: EntityId,
    at: usize,
    generation: u64,
    began: bool,
) -> bool {
    let Some(number) = core.engine.link_gates.of(id) else {
        return false;
    };
    let now_us = core.engine.now_us();
    let Some(face) = core.faces.face_mut(at) else {
        return false;
    };
    if face
        .up
        .facts
        .get()
        .is_none_or(|facts| facts.generation != generation)
    {
        return false;
    }
    if began {
        face.up.gates.began(number, now_us);
    } else {
        face.up.gates.returned(number);
    }
    true
}

/// The entity `row` names goes: where it is a history queryable a publisher names, its number's
/// gates on every face open by the wait alone from here, and its publishers report it gone.
pub(super) fn queryable_gone<
    L: CoopLinks + 'static,
    C: ClockSource + Clone + 'static,
    Abi: EngineCallbacks,
>(
    core: &mut EngineState<L, C, Abi>,
    row: DeclaredRow,
) {
    if row.table != DeclaredTable::Queryables {
        return;
    }
    let Some((id, _)) = tables(&core.app).entity_of(row) else {
        return;
    };
    let Some(number) = core.engine.link_gates.gone(id) else {
        return;
    };
    for at in 0..core.faces.places() {
        if let Some(face) = core.faces.face_mut(at) {
            face.up.gates.gone(number);
        }
    }
}

/// Write filter `filter` goes: one publisher of its history's number less.
pub(super) fn release<
    L: CoopLinks + 'static,
    C: ClockSource + Clone + 'static,
    Abi: EngineCallbacks,
>(
    core: &mut EngineState<L, C, Abi>,
    filter: WriteFilterHandle,
) {
    let number = tables(&core.app)
        .kept_write_filter(filter)
        .and_then(FilterRowOf::gate);
    if let Some(number) = number {
        core.engine.link_gates.release(number);
    }
}

/// Count on the publisher's row `row` the sends of a put decided with `reach` that its gate keeps
/// off a face: the faces the put would go to were every gate open, less those it goes to.
pub(super) fn count_kept_off<
    L: CoopLinks + 'static,
    C: ClockSource + Clone + 'static,
    Abi: EngineCallbacks,
>(
    core: &EngineState<L, C, Abi>,
    reach: Reach<'_>,
    row: &FilterRowOf,
) {
    if reach.gate().is_none() {
        return;
    }
    let every = core.up_wires_on(reach.ungated()).count();
    let goes = core.up_wires_on(reach).count();
    row.count_gated(u64::try_from(every.saturating_sub(goes)).unwrap_or(u64::MAX));
}

impl<L: CoopLinks + 'static, C: ClockSource + Clone + 'static, Abi: EngineCallbacks>
    Session<L, C, Abi>
{
    /// The session's [`wz_capi_port::SessionApi::gate_write_filter`]: write filter `filter` gated
    /// by the queryable `history` names. Refused as a statement the session does not carry out
    /// where it states no wait (`CoopConfig::link_gate_wait`) and for a filter gated already, which
    /// keeps its gate; as the session's close where the filter or the queryable is not held, or
    /// `history` names no queryable; and as a full table where every number names another
    /// queryable. A number named afresh closes every face's gate of it.
    pub fn gate_write_filter(
        &self,
        filter: wz_capi_port::FilterId,
        history: wz_capi_port::EntityRow,
    ) -> Result<(), Refusal> {
        let not_honoured = Refusal::NotHonoured(StatementNotHonoured::HistoryGate);
        let mut core = self.live().ok_or(Refusal::Closed)?;
        let core = &mut core.0;
        if core.engine.config.link_gate_wait.is_none() {
            return Err(not_honoured);
        }
        let handle = super::row_of(filter).ok_or(Refusal::Closed)?;
        let history = DeclaredRow::from_bits(history.bits())
            .filter(|row| row.table == DeclaredTable::Queryables)
            .ok_or(Refusal::Closed)?;
        let (id, _) = tables(&core.app)
            .entity_of(history)
            .ok_or(Refusal::Closed)?;
        let gated = tables(&core.app)
            .kept_write_filter(handle)
            .ok_or(Refusal::Closed)?
            .gate();
        if gated.is_some() {
            return Err(not_honoured);
        }
        let (number, fresh) = core.engine.link_gates.name(id).ok_or(Refusal::TableFull)?;
        if fresh {
            for at in 0..core.faces.places() {
                if let Some(face) = core.faces.face_mut(at) {
                    face.up.gates.reset(number);
                }
            }
        }
        tables(&core.app).gate_write_filter(handle, number);
        self.gated_once.store(true, Ordering::Release);
        // A prepared put goes where its take found the row's put reached, which the gate moves:
        // forgotten as this hold lets the session go (`Declarations::publish_verdicts`).
        #[cfg(wz_prepared_puts)]
        core.engine.republish();
        Ok(())
    }

    /// The session's [`wz_capi_port::SessionApi::write_filter_gate_report`].
    pub fn write_filter_gate_report(&self, filter: wz_capi_port::FilterId) -> Option<GateReport> {
        let handle = super::row_of(filter)?;
        let core = self.live()?;
        let row = tables(&core.0.app).kept_write_filter(handle)?;
        let number = row.gate()?;
        Some(GateReport {
            held_back: row.gated(),
            history_gone: core.0.engine.link_gates.is_gone(number),
        })
    }

    /// A callback of the queryable `call` was begun on begins for a query that came over the link
    /// of `generation`, whose replies go to face place `at`: the face's gate of the queryable's
    /// number counts it as running. The place it was counted at, which its return is told at
    /// ([`Self::gate_query_returned`]); `None` where no gate counts it, with no lock taken while
    /// no publisher of the session was ever gated.
    pub(super) fn gate_query_began(
        &self,
        call: &QueryableCall<Abi>,
        at: Option<usize>,
        generation: u64,
    ) -> Option<GatedQuery> {
        if !self.gated_once.load(Ordering::Acquire) {
            return None;
        }
        let (id, at) = (call.queryable_id()?, at?);
        let mut core = self.live()?;
        tell_query(&mut core.0, id, at, generation, true).then_some(GatedQuery {
            id,
            at,
            generation,
        })
    }

    /// The callback a gate counted as it began (`gated`) returned: the face's gate opens, unless its
    /// queryable went first or its link since.
    pub(super) fn gate_query_returned(&self, gated: GatedQuery) {
        if let Some(mut core) = self.live() {
            tell_query(&mut core.0, gated.id, gated.at, gated.generation, false);
        }
    }
}

/// A queryable's callback a face's gate counts as running: the queryable, the face's place and the
/// link of the query it answers.
#[derive(Clone, Copy, Debug)]
pub(super) struct GatedQuery {
    id: EntityId,
    at: usize,
    generation: u64,
}

#[cfg(test)]
mod tests {
    use super::*;

    const WAIT: NonZeroU32 = match NonZeroU32::new(50) {
        Some(wait) => wait,
        None => panic!("a wait"),
    };

    fn id(n: u32) -> EntityId {
        n
    }

    /// Publishers that name one queryable share its number, another queryable takes another, and
    /// once every number is taken a further queryable is refused; a number is free once its last
    /// publisher went, and a free number named again is new to the faces. Turned red by a
    /// publisher that takes a number of its own for a queryable already named, or a number freed
    /// while a publisher still names it.
    #[test]
    fn publishers_of_one_history_share_its_number_until_the_last_goes() {
        let mut sources = HistorySources::new();
        assert_eq!(sources.name(id(7)), Some((0, true)));
        assert_eq!(sources.name(id(7)), Some((0, false)), "the same queryable");
        assert_eq!(sources.name(id(8)), Some((1, true)));
        assert_eq!(sources.name(id(9)), Some((2, true)));
        assert_eq!(sources.name(id(10)), Some((3, true)));
        assert_eq!(sources.name(id(11)), None, "every number is taken");
        sources.release(0);
        assert_eq!(sources.of(id(7)), Some(0), "one publisher still names it");
        sources.release(0);
        assert_eq!(sources.of(id(7)), None);
        assert_eq!(
            sources.name(id(11)),
            Some((0, true)),
            "a free number, new to the faces"
        );
    }

    /// A queryable undeclared before its publishers is named by none from then on and reports
    /// gone until its number is free; one no publisher names is not marked. Turned red by
    /// `HistorySources::gone` that keeps matching the queryable, or forgets it went.
    #[test]
    fn a_history_gone_before_its_publishers_is_reported_and_matched_no_more() {
        let mut sources = HistorySources::new();
        assert_eq!(sources.gone(id(7)), None, "no publisher names it");
        let (at, _) = sources.name(id(7)).expect("a number");
        assert!(!sources.is_gone(at), "CONTROL");
        assert_eq!(sources.gone(id(7)), Some(at));
        assert!(sources.is_gone(at));
        assert_eq!(sources.of(id(7)), None, "matched no more");
        sources.release(at);
        assert!(!sources.is_gone(at), "a free number");
    }

    /// Each number's gate is a face's own: one opened by an answer leaves another closed, the
    /// wait opens every gate no callback holds, a link that comes up again closes them, and a
    /// number named afresh forgets its queryable went. Turned red by gates of one number read for
    /// another, `FaceGates::renew` that keeps the wait or an opened gate, or `FaceGates::reset`
    /// that keeps what the gate knew.
    #[test]
    fn a_faces_gates_are_each_numbers_own_and_close_as_its_link_comes_again() {
        let mut gates = FaceGates::CLOSED;
        gates.began(0, 0);
        gates.returned(0);
        assert!(gates.is_open(0, 0));
        assert!(!gates.is_open(1, 0), "another number's gate");
        assert!(!gates.is_open(9, u64::MAX), "no gate past the numbers");
        gates.began(2, 0);
        gates.settle(1_000, WAIT);
        assert!(
            gates.is_open(1, 51_000),
            "the wait opens a gate no callback holds"
        );
        assert!(!gates.is_open(2, 51_000), "a callback of number 2 runs");
        gates.gone(3);
        gates.renew();
        assert!(
            !gates.is_open(0, u64::MAX),
            "the next link starts closed, with no wait"
        );
        gates.began(3, 0);
        gates.returned(3);
        assert!(
            !gates.is_open(3, 0),
            "the next link knows number 3's queryable went"
        );
        gates.reset(3);
        gates.began(3, 0);
        gates.returned(3);
        assert!(gates.is_open(3, 0), "a number named afresh");
        let put = GatedBy { at: 3, now_us: 0 };
        assert!(put.admits(&gates));
        assert!(!GatedBy { at: 1, now_us: 0 }.admits(&gates));
    }
}
