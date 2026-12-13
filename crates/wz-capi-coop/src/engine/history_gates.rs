// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The sending end of the gate a link's live traffic crosses (`link-history-gate`, the rule of
//! [`wz_session_core::link_gate`]): a publisher gated by its history sends none of its puts on a
//! link that came up until the history queryable it names has answered the node at the link's far
//! end, or the publisher's wait has passed since the link came up.
//!
//! The gates lie in a table of their own beside the write filters' ([`PublisherGates`]), one row
//! for each gated publisher, named by its filter's handle: a filter's row, the plan its bare puts
//! are sent from and every face's record are the same with the feature as without it. A row keeps
//! the gates of the links still closed alone, since a link no gate names and an open one are sent
//! to alike, so its table is as wide as the links that come up within one wait. A put reads its
//! publisher's row once, as it is decided ([`GatedBy`]), and every face it walks after by that
//! reading.
//!
//! A link that comes up closes the gate of its node in every row. A callback of a row's history
//! queryable for a query that came over a link whose gate is closed closes it anew for as long as
//! the callback runs, so the deadline cannot open it while the answer is written and a put the
//! callback makes is kept off the link, and opens it as the callback returns. A link that goes
//! down, the last to its node, lets go of its node's gates.

use core::num::NonZeroU32;
use core::sync::atomic::Ordering;

use wz_capi_port::{EntityRow, FilterId, Refusal, StatementNotHonoured};
use wz_runtime_coop::faces::FacePlaces;
use wz_session_core::link_gate::{Admission, GatePeer, GateTicket, LinkGates};
use wz_session_core::session_tables::{DeclaredRow, DeclaredTable, WriteFilterHandle};
use wz_session_core::session_zid::SessionZid;
use wz_session_core::wire_id::EntityId;

use super::query::QueryableCall;
use super::{row_of, tables, ClockSource, CoopLinks, EngineCallbacks, EngineState, Session};

/// The publishers a session gates at once (`MAX_GATED_PUBLISHERS`); one more is refused as a full
/// table.
pub(super) const GATED_PUBLISHERS: usize = wz_session_core::caps::MAX_GATED_PUBLISHERS;

/// The links of one gated publisher whose gates are closed at once: one for each face the session
/// holds, `MAX_GATED_LINKS` at most. A link that comes up while every row is closed is not gated,
/// as a link that came up before the publisher was.
const CLOSED_LINKS: usize = if crate::arena::MAX_FACE_SETS < wz_session_core::caps::MAX_GATED_LINKS
{
    crate::arena::MAX_FACE_SETS
} else {
    wz_session_core::caps::MAX_GATED_LINKS
};

/// The milliseconds of the session's clock reading `now_us`, the time a gate is kept in.
fn ms(now_us: u64) -> u64 {
    now_us / 1_000
}

/// One gated publisher: its filter, the history queryable that opens its gates, the wait that
/// opens them without it, and the gates of the links still closed.
struct Gated {
    filter: WriteFilterHandle,
    /// `None` once the queryable was undeclared: the wait alone opens the gates from then on.
    cache: Option<EntityId>,
    wait_ms: NonZeroU32,
    gates: LinkGates<CLOSED_LINKS>,
}

/// Why a publisher was not gated ([`PublisherGates::gate`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum GateRefused {
    /// The filter is gated already, or the queryable opens another publisher's gates.
    Named,
    /// Every row names another publisher.
    Full,
}

/// The session's gated publishers, beside its table of write filters.
pub(super) struct PublisherGates {
    rows: [Option<Gated>; GATED_PUBLISHERS],
}

/// What a put reads of its publisher's gates as it is decided: the publisher and the time, so
/// every face the put walks is judged at that one time.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct GatedBy {
    filter: WriteFilterHandle,
    now_ms: u64,
}

/// A callback of a history queryable under way for a query of a link whose gate it closed anew
/// ([`PublisherGates::history_began`]): what opens that gate as the callback returns.
#[derive(Clone, Copy, Debug)]
pub(super) struct HistoryHold {
    filter: WriteFilterHandle,
    peer: GatePeer,
    ticket: GateTicket,
}

impl PublisherGates {
    /// No publisher gated.
    pub(super) const fn new() -> Self {
        const NONE: Option<Gated> = None;
        Self {
            rows: [NONE; GATED_PUBLISHERS],
        }
    }

    fn row(&self, filter: WriteFilterHandle) -> Option<&Gated> {
        self.rows.iter().flatten().find(|row| row.filter == filter)
    }

    fn row_mut(&mut self, filter: WriteFilterHandle) -> Option<&mut Gated> {
        self.rows
            .iter_mut()
            .flatten()
            .find(|row| row.filter == filter)
    }

    /// Gate the publisher of `filter` by the history queryable `cache`, the links that stand
    /// left open.
    pub(super) fn gate(
        &mut self,
        filter: WriteFilterHandle,
        cache: EntityId,
        wait_ms: NonZeroU32,
    ) -> Result<(), GateRefused> {
        let named = self
            .rows
            .iter()
            .flatten()
            .any(|row| row.filter == filter || row.cache == Some(cache));
        if named {
            return Err(GateRefused::Named);
        }
        let free = self
            .rows
            .iter_mut()
            .find(|row| row.is_none())
            .ok_or(GateRefused::Full)?;
        *free = Some(Gated {
            filter,
            cache: Some(cache),
            wait_ms,
            gates: LinkGates::new(),
        });
        Ok(())
    }

    /// What a put of `filter`'s entity reads of its gates, at the time `now_us` reads: `None`
    /// for a publisher no row gates, with no clock read.
    pub(super) fn gated_by(
        &self,
        filter: Option<WriteFilterHandle>,
        now_us: impl FnOnce() -> u64,
    ) -> Option<GatedBy> {
        let filter = filter?;
        self.row(filter)?;
        Some(GatedBy {
            filter,
            now_ms: ms(now_us()),
        })
    }

    /// Whether a put that read `gate` goes on a face whose link reaches `peer`: always for a put
    /// no gate holds, a publisher no row gates any more, and a face whose node is not named; never
    /// on a link whose gate was closed when the put was decided.
    pub(super) fn passes(&self, gate: Option<GatedBy>, peer: Option<&SessionZid>) -> bool {
        let (Some(gate), Some(peer)) = (gate, peer) else {
            return true;
        };
        self.row(gate.filter).is_none_or(|row| {
            row.gates.admission(&peer.to_padded(), gate.now_ms) != Admission::Closed
        })
    }

    /// A link to `peer` came up at `now_us`: every publisher's gate of it closes until the
    /// publisher's wait has passed. A row that holds no place for it leaves the link open.
    pub(super) fn link_up(&mut self, peer: &SessionZid, now_us: u64) {
        let (peer, now_ms) = (peer.to_padded(), ms(now_us));
        for row in self.rows.iter_mut().flatten() {
            row.gates.retain_closed(now_ms);
            let until = now_ms.saturating_add(u64::from(row.wait_ms.get()));
            let _ = row.gates.close(peer, until);
        }
    }

    /// The last link to `peer` went: no gate names it, and the next link to it is closed anew.
    pub(super) fn link_down(&mut self, peer: &SessionZid) {
        let peer = peer.to_padded();
        for row in self.rows.iter_mut().flatten() {
            row.gates.forget(&peer);
        }
    }

    /// A callback of the queryable `cache` begins at `now_us` for a query that came over a link
    /// to `peer`: where it is a gated publisher's history and that link's gate is closed, the gate
    /// is closed anew until the publisher's wait has passed from now, and what opens it is
    /// answered. `None` for any other queryable and any other link.
    pub(super) fn history_began(
        &mut self,
        cache: EntityId,
        peer: &SessionZid,
        now_us: u64,
    ) -> Option<HistoryHold> {
        let row = self
            .rows
            .iter_mut()
            .flatten()
            .find(|row| row.cache == Some(cache))?;
        let (peer, now_ms) = (peer.to_padded(), ms(now_us));
        if row.gates.admission(&peer, now_ms) != Admission::Closed {
            return None;
        }
        let until = now_ms.saturating_add(u64::from(row.wait_ms.get()));
        let ticket = row.gates.close(peer, until).ok()?;
        Some(HistoryHold {
            filter: row.filter,
            peer,
            ticket,
        })
    }

    /// The callback `hold` was taken for returned: its link's gate opens, unless the link went or
    /// came up again since, and its row is let go of. Whether it opened.
    pub(super) fn history_returned(&mut self, hold: HistoryHold) -> bool {
        let Some(row) = self.row_mut(hold.filter) else {
            return false;
        };
        let opened = row.gates.open(hold.ticket);
        if opened {
            row.gates.forget(&hold.peer);
        }
        opened
    }

    /// The write filter `filter` went: its publisher is gated no more.
    pub(super) fn filter_gone(&mut self, filter: WriteFilterHandle) {
        for row in &mut self.rows {
            if row.as_ref().is_some_and(|row| row.filter == filter) {
                *row = None;
            }
        }
    }

    /// The queryable `cache` went: the gates it opened open by the wait alone from now on.
    pub(super) fn cache_gone(&mut self, cache: EntityId) {
        for row in self.rows.iter_mut().flatten() {
            if row.cache == Some(cache) {
                row.cache = None;
            }
        }
    }
}

/// Face place `at`, whose link reached `peer`, is losing it: where no other face's link reaches
/// that node, its gates are let go of.
pub(super) fn link_down<L: CoopLinks + 'static, C: ClockSource + 'static, Abi: EngineCallbacks>(
    core: &mut EngineState<L, C, Abi>,
    at: usize,
    peer: &SessionZid,
) {
    let another = core.faces.placed().any(|(other, place)| {
        other != at
            && place
                .face
                .facts(place.row)
                .and_then(|facts| facts.peer.as_ref())
                == Some(peer)
    });
    if !another {
        core.engine.history_gates.link_down(peer);
    }
}

/// The entity `row` names is going: where it is a queryable that opens a publisher's gates,
/// they open by the wait alone from here.
pub(super) fn queryable_gone<
    L: CoopLinks + 'static,
    C: ClockSource + 'static,
    Abi: EngineCallbacks,
>(
    core: &mut EngineState<L, C, Abi>,
    row: DeclaredRow,
) {
    if row.table != DeclaredTable::Queryables {
        return;
    }
    if let Some((id, _)) = tables(&core.app).entity_of(row) {
        core.engine.history_gates.cache_gone(id);
    }
}

impl<L: CoopLinks + 'static, C: ClockSource + Clone + 'static, Abi: EngineCallbacks>
    Session<L, C, Abi>
{
    /// The session's [`wz_capi_port::SessionApi::gate_write_filter_links`]: the publisher of
    /// write filter `filter` gated by the queryable `cache` names, with the wait `wait_ms`.
    /// Refused as the session's close where the filter or the queryable is not held, or `cache`
    /// names no queryable; as a statement the session does not carry out for a filter gated
    /// already or a queryable that opens another publisher's gates; and as a full table where
    /// every row gates another publisher. The links that stand are not gated.
    pub fn gate_write_filter_links(
        &self,
        filter: FilterId,
        cache: EntityRow,
        wait_ms: NonZeroU32,
    ) -> Result<(), Refusal> {
        let mut core = self.live().ok_or(Refusal::Closed)?;
        let core = &mut core.0;
        let handle: WriteFilterHandle = row_of(filter).ok_or(Refusal::Closed)?;
        tables(&core.app)
            .kept_write_filter(handle)
            .ok_or(Refusal::Closed)?;
        let cache = DeclaredRow::from_bits(cache.bits())
            .filter(|row| row.table == DeclaredTable::Queryables)
            .ok_or(Refusal::Closed)?;
        let (cache, _) = tables(&core.app).entity_of(cache).ok_or(Refusal::Closed)?;
        core.engine
            .history_gates
            .gate(handle, cache, wait_ms)
            .map_err(|refused| match refused {
                GateRefused::Named => Refusal::NotHonoured(StatementNotHonoured::LinkHistory),
                GateRefused::Full => Refusal::TableFull,
            })?;
        self.gated_once.store(true, Ordering::Release);
        // A prepared put goes where the take that prepared it found the row's put reached, with no
        // gate read: forgotten as this hold lets the session go.
        #[cfg(wz_prepared_puts)]
        core.engine.republish();
        Ok(())
    }

    /// A callback of the queryable `call` was begun on begins for a query that came over the link
    /// of `generation` at face place `at`: where it is a gated publisher's history and that link's
    /// gate is closed, the gate is held closed until it returns ([`Self::history_returned`]).
    /// No lock is taken while no publisher of the session was ever gated.
    pub(super) fn history_began(
        &self,
        call: &QueryableCall<Abi>,
        at: Option<usize>,
        generation: u64,
    ) -> Option<HistoryHold> {
        if !self.gated_once.load(Ordering::Acquire) {
            return None;
        }
        let (cache, at) = (call.queryable_id()?, at?);
        let mut core = self.live()?;
        let core = &mut core.0;
        let peer = core
            .faces
            .place(at)
            .and_then(|place| place.face.up.facts.get())
            .filter(|facts| facts.generation == generation)
            .and_then(|facts| facts.peer)?;
        let now_us = core.engine.now_us();
        core.engine
            .history_gates
            .history_began(cache, &peer, now_us)
    }

    /// The callback `hold` was taken for returned: its link's gate opens.
    pub(super) fn history_returned(&self, hold: HistoryHold) {
        if let Some(mut core) = self.live() {
            core.0.engine.history_gates.history_returned(hold);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const WAIT: NonZeroU32 = match NonZeroU32::new(50) {
        Some(wait) => wait,
        None => panic!("a wait"),
    };

    fn filter(n: u32) -> WriteFilterHandle {
        row_of(u64::from(n) | (1 << 16)).expect("a handle")
    }

    /// What a put of filter 1 reads of `gates` at `us`.
    fn read(gates: &PublisherGates, us: u64) -> Option<GatedBy> {
        gates.gated_by(Some(filter(1)), || us)
    }

    fn node(byte: u8) -> SessionZid {
        SessionZid::new(&[byte]).expect("a zid")
    }

    /// A publisher is gated once, by a queryable no other publisher names, and one past the table
    /// is refused. Turned red by `PublisherGates::gate` that takes a second row for a filter or a
    /// queryable already named.
    #[test]
    fn a_publisher_is_gated_once_and_the_table_is_bounded() {
        let mut gates = PublisherGates::new();
        assert_eq!(gates.gate(filter(1), 10, WAIT), Ok(()));
        assert_eq!(gates.gate(filter(1), 11, WAIT), Err(GateRefused::Named));
        assert_eq!(gates.gate(filter(2), 10, WAIT), Err(GateRefused::Named));
        for n in 2..=GATED_PUBLISHERS as u32 {
            assert_eq!(gates.gate(filter(n), 10 + n, WAIT), Ok(()));
        }
        assert_eq!(gates.gate(filter(99), 99, WAIT), Err(GateRefused::Full));
        gates.filter_gone(filter(1));
        assert_eq!(gates.gate(filter(99), 99, WAIT), Ok(()), "a row let go of");
    }

    /// A link that comes up is closed to a gated publisher alone, until its deadline or until a
    /// callback of the history for that link returns; a link that stood before is open. Turned
    /// red by `PublisherGates::passes` that reads another publisher's row, or `link_up` that
    /// sets no deadline.
    #[test]
    fn a_link_that_comes_up_is_closed_to_the_gated_publisher_until_its_history_or_deadline() {
        let mut gates = PublisherGates::new();
        gates.link_up(&node(9), 0);
        gates.gate(filter(1), 10, WAIT).unwrap();
        let (a, b) = (node(1), node(2));
        gates.link_up(&a, 1_000_000);
        gates.link_up(&b, 1_000_000);
        assert!(!gates.passes(read(&gates, 1_000_000), Some(&a)));
        assert!(!gates.passes(read(&gates, 1_000_000), Some(&b)));
        assert!(
            gates.passes(read(&gates, 1_000_000), Some(&node(9))),
            "a link that stood"
        );
        assert!(
            gates.passes(read(&gates, 1_000_000), None),
            "a face with no node"
        );
        assert_eq!(gates.gated_by(Some(filter(2)), || unreachable!()), None);
        assert!(gates.passes(None, Some(&a)), "a put no gate holds");
        let hold = gates
            .history_began(10, &a, 1_010_000)
            .expect("a's gate is closed");
        assert!(
            !gates.passes(read(&gates, 1_020_000), Some(&a)),
            "held while the callback runs"
        );
        assert!(gates.history_returned(hold));
        assert!(
            gates.passes(read(&gates, 1_020_000), Some(&a)),
            "opened by its history"
        );
        assert!(
            !gates.passes(read(&gates, 1_020_000), Some(&b)),
            "the other link waits"
        );
        assert!(
            gates.passes(read(&gates, 1_050_000), Some(&b)),
            "its deadline opens it"
        );
        assert!(
            gates.history_began(10, &a, 1_030_000).is_none(),
            "an open gate is held by no callback"
        );
        assert!(
            gates.history_began(11, &b, 1_030_000).is_none(),
            "another queryable"
        );
    }

    /// A callback that runs past the deadline the link came up with keeps the gate closed, the
    /// gate a callback of an earlier closing held is not opened by it, and a link that went is
    /// opened by no callback. Turned red by `history_began` that keeps the first deadline, or
    /// `history_returned` that opens a gate closed again since.
    #[test]
    fn a_callback_holds_the_gate_past_the_first_deadline_and_opens_its_own_closing_alone() {
        let mut gates = PublisherGates::new();
        gates.gate(filter(1), 10, WAIT).unwrap();
        let a = node(1);
        gates.link_up(&a, 0);
        let hold = gates.history_began(10, &a, 40_000).expect("closed");
        assert!(
            !gates.passes(read(&gates, 60_000), Some(&a)),
            "past the first deadline"
        );
        // The link comes up again while the callback runs: its new closing is not the callback's.
        gates.link_up(&a, 70_000);
        assert!(!gates.history_returned(hold));
        assert!(!gates.passes(read(&gates, 80_000), Some(&a)));
        let hold = gates.history_began(10, &a, 80_000).expect("closed anew");
        gates.link_down(&a);
        assert!(!gates.history_returned(hold), "a link that went");
        assert!(
            gates.passes(read(&gates, 80_000), Some(&a)),
            "no gate names it"
        );
    }

    /// A queryable that goes leaves its publisher's gates to their deadlines, and a filter that
    /// goes leaves no gate. Turned red by `cache_gone` that frees the row, or `filter_gone` that
    /// keeps it.
    #[test]
    fn a_history_that_goes_leaves_the_deadline_and_a_filter_that_goes_leaves_nothing() {
        let mut gates = PublisherGates::new();
        gates.gate(filter(1), 10, WAIT).unwrap();
        let a = node(1);
        gates.link_up(&a, 0);
        gates.cache_gone(10);
        assert!(gates.history_began(10, &a, 1_000).is_none());
        assert!(!gates.passes(read(&gates, 1_000), Some(&a)));
        assert!(gates.passes(read(&gates, 50_000), Some(&a)));
        gates.link_up(&a, 60_000);
        gates.filter_gone(filter(1));
        assert_eq!(gates.gated_by(Some(filter(1)), || unreachable!()), None);
    }
}
