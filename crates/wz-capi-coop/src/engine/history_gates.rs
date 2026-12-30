// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What the engine asks of a session's publishers gated by their history (`link-history-gate`): the
//! gates and their rule are [`wz_session_core::link_gate::publishers`]'s, kept in its table beside
//! the write filters', and here are the engine's answers of which entity a callback runs for and
//! what a call of the port meets. A link is numbered by its generation, under which its queries are
//! answered. A filter's row, the plan its bare puts are sent from and every face's record are the
//! same with the feature as without it.

use core::num::NonZeroU32;
use core::sync::atomic::Ordering;

use wz_capi_port::{EntityRow, FilterId, Refusal, StatementNotHonoured};
#[cfg(all(feature = "router", feature = "push"))]
use wz_runtime_coop::faces::FacePlaces;
pub(super) use wz_session_core::link_gate::publishers::GatedBy;
use wz_session_core::link_gate::publishers::{self, GateRefused, Gated, HistoryHold};
use wz_session_core::session_tables::{DeclaredRow, DeclaredTable, WriteFilterHandle};

use super::table_rows::{RowsHeld, UnmadeRows};
use super::{
    row_of, tables, ClockSource, CoopLinks, EngineCallbacks, EngineState, FaceLocked, FaceRec,
    Session,
};

/// The links of one gated publisher whose gates are closed at once: one for each face the session
/// holds, `MAX_GATED_LINKS` at most. A link that comes up while every row is closed is not gated,
/// as a link that came up before the publisher was.
const CLOSED_LINKS: usize = if crate::arena::MAX_FACE_SETS < wz_session_core::caps::MAX_GATED_LINKS
{
    crate::arena::MAX_FACE_SETS
} else {
    wz_session_core::caps::MAX_GATED_LINKS
};

/// The session's gated publishers, beside its table of write filters: `MAX_GATED_PUBLISHERS` rows,
/// and one publisher more is refused as a full table.
pub(super) type PublisherGates = publishers::PublisherGates<
    { wz_session_core::caps::MAX_GATED_PUBLISHERS },
    CLOSED_LINKS,
    RowsHeld,
>;
/// Their rows, which the open hands the table's maker.
pub(super) type GateRows =
    UnmadeRows<Gated<CLOSED_LINKS>, { wz_session_core::caps::MAX_GATED_PUBLISHERS }>;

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

/// Whether a put that read `gate` goes on the link `face` of the session `core` holds: the one
/// question of a gate, asked of each face a put is about to go to, whether the session's walk
/// picked it or its router did (`Session::gate_admits`).
pub(super) fn passes_gate<
    L: CoopLinks + 'static,
    C: ClockSource + 'static,
    Abi: EngineCallbacks,
>(
    core: &EngineState<L, C, Abi>,
    gate: Option<GatedBy>,
    face: &FaceLocked<C, L, Abi>,
) -> bool {
    let link = FaceRec::facts(face).map(|facts| facts.generation);
    core.engine.history_gates.passes(gate, link)
}

/// What the router asks for the session's gated publishers.
#[cfg(all(feature = "router", feature = "push"))]
impl<L: CoopLinks + 'static, C: ClockSource + Clone + 'static, Abi: EngineCallbacks>
    Session<L, C, Abi>
{
    /// What the gates of a put's publisher read now, for a put the router is to send: `row` is
    /// the write filter whose row names the put, `named` the one its options name. `Some(None)`
    /// where no gate holds it, and `None` for a publisher that is gone and for a closed session,
    /// whose put goes nowhere. No lock is taken for a put no publisher made, nor for a row's while
    /// no publisher of the session was ever gated.
    pub(super) fn gate_of(
        &self,
        row: Option<FilterId>,
        named: Option<FilterId>,
    ) -> Option<Option<GatedBy>> {
        let row = row.filter(|_| self.gated_once.load(Ordering::Acquire));
        let Some(filter) = row.or(named) else {
            return Some(None);
        };
        Self::gates_of_publisher(&self.live()?.0, filter)
    }

    /// Whether a put that read `gate` goes on the link the face at `at` holds
    /// ([`passes_gate`]), as the router picks the face. The router asks it with its
    /// tables held, which are never taken under the session's lock, so the two are always taken in
    /// this order. A face that holds no link any more is the send's to refuse.
    pub(super) fn gate_admits(&self, gate: GatedBy, at: usize) -> bool {
        self.live().is_some_and(|core| {
            let core = &core.0;
            core.faces
                .face(at)
                .is_none_or(|face| passes_gate(core, Some(gate), face))
        })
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
        let cache = tables(&core.app)
            .row_of_entity_word(cache.bits())
            .ok()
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

    /// A callback of the queryable `entity` begins for a query that came over the link of
    /// `generation`: where it is a gated publisher's history and that link's gate is closed, the
    /// gate is held closed until it returns ([`Self::history_returned`]). No lock is taken while no
    /// publisher of the session was ever gated.
    pub(super) fn history_began(
        &self,
        entity: &super::EntityLatched<Abi>,
        generation: u64,
    ) -> Option<HistoryHold> {
        if !self.gated_once.load(Ordering::Acquire) {
            return None;
        }
        let cache = super::query::queryable_id::<Abi>(entity)?;
        let mut core = self.live()?;
        let core = &mut core.0;
        let now_us = core.engine.now_us();
        core.engine
            .history_gates
            .history_began(cache, generation, now_us)
    }

    /// The callback `hold` was taken for returned: its link's gate opens.
    pub(super) fn history_returned(&self, hold: HistoryHold) {
        if let Some(mut core) = self.live() {
            core.0.engine.history_gates.history_returned(hold);
        }
    }
}
