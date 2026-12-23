// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//
//! zenoh-pico's WRITE FILTER, for a publisher and a querier.
//!
//! Every pico publisher and querier creates one at declare
//! (`vendor/zenoh-pico/src/net/filtering.c` @ `_z_write_filter_create`): it asks
//! the peers, through an Interest on the entity's own key, whether anything
//! there would receive what it sends, and from then on its put, delete or get
//! is SENT only while some peer has said yes. It is created in the state
//! ACTIVE, which reads as "nothing matches", so an entity with no peer yet
//! sends nothing and says `Z_OK`.
//!
//! wz's session layer asks the same question through its matching Interest
//! (`SharedSession::declare_write_filter`); this module is the pico half — WHEN
//! to ask and HOW, which are the C library's rules and not the session's:
//!
//! - A CLIENT always asks, and asks for aggregated answers.
//! - A PEER asks only while some peer of its own is a router, and without the
//!   aggregate bit; otherwise it asks nothing and learns what peers volunteer.
//!
//! (`vendor/zenoh-pico/src/net/primitives.c` @ `_z_add_interest`, and the flag
//! composition in `_z_write_filter_create`.) Both are read at DECLARE time and
//! not again, as upstream reads them.
//!
//! Two behaviours of pico's filter are not reproduced, by decision; each is a row of section 7 of
//! `docs/upstream-parity.md`, and the peer legs of `pico_keyexpr_declaration_twice_and_diff`
//! pin each from both sides and compare everything else whole:
//!
//! - A pico peer that asked never sends the `Interest(Final)` (`_z_remove_interest` sends it
//!   for a client or a group alone), so the router keeps the interest until the session closes.
//!   wz retracts it in every mode, as zenoh does.
//! - A pico filter is opened by any declaration the session already holds whose key matches,
//!   of either kind: `_z_interest_replay_declare` replays them whatever the filter counts. A
//!   subscriber therefore opens a querier's filter: a peer's whose key meets the querier's, and a
//!   client's on the querier's key exactly, a client's interest being aggregate. pico then sends
//!   a Query nothing can answer and `z_querier_get_matching_status` reports a match. wz opens a
//!   querier's filter on queryables only, as zenoh does.
//!
//! What IS reproduced, and is what a peer's mode changes on the wire: whether it
//! asks at all (above), and that its subscriber and queryable retractions name
//! the key they were held on, which a client's do not
//! (`keyexpr::retraction_names_key`).

use core::ptr::NonNull;

use wz_capi_port::{EntityRow, FilterId, Refusal};
use wz_session_core::session_tables::own_key::Asking;
use wz_session_core::session_tables::{FilterFacts, Plane, KEY_LOAN_WORDS};
use wz_session_core::WhatAmI;

use crate::abi::z_loaned_keyexpr_t;
use crate::entity_handle::{handle_at, BlockWord, EntityHandle};
// A build of one engine calls the engine through its own type; the reads of a filter's links are
// the port's trait's alone, which is in scope for them.
#[cfg(any(feature = "matching-links", feature = "link-set-reads"))]
use crate::prelude::*;
#[cfg(wz_publisher_record)]
use crate::refusal::{refusal_code, Door};
use crate::result::{ZResult, Z_ERR_NULL, Z_ERR_SESSION_CLOSED};
use crate::session::{EngineHold, PicoSessionHandle, RowAsk};

/// This session's own role: pico's `zn->_mode`, kept in the handle at open
/// ([`crate::session_ext::PicoSessionExt`]) because nothing downstream of the
/// open can recover it.
pub(crate) fn session_mode(handle: &PicoSessionHandle) -> WhatAmI {
    handle.ext.mode
}

/// What an entity needs of the session it is declared on, lent from the session's handle for
/// the length of a declaring call: the engine the session's drive holds, which the key
/// declarations and the entities live in, and the session's role, which the write filter and the
/// retractions follow. Both are the handle's own; the view keeps no copy of either.
///
/// A composite that declares more entities later (an advanced publisher beaconing from a task)
/// keeps a count of the engine and the role where it keeps them, and lends the same view from
/// those.
///
/// The registry is the port's [`Engine`], which is all the client surface (keys,
/// publishers, subscribers, matching, write filters) and the advanced plane may
/// name (`docs/capi-pico-on-coop-engine.md`).
#[cfg(any(
    feature = "advanced",
    all(feature = "queryable", feature = "admin-space"),
    all(test, feature = "peer", feature = "link-tcp")
))]
#[derive(Clone, Copy)]
pub(crate) struct PicoSession<'a> {
    /// The session's handle, which a door's declaration reads, and every part of the view is
    /// read from.
    pub(crate) handle: &'a PicoSessionHandle,
}

#[cfg(any(
    feature = "advanced",
    all(feature = "queryable", feature = "admin-space"),
    all(test, feature = "peer", feature = "link-tcp")
))]
impl<'a> PicoSession<'a> {
    /// The session behind a borrowed handle.
    pub(crate) fn of(handle: &'a PicoSessionHandle) -> Self {
        Self { handle }
    }

    /// The engine the session's drive holds.
    pub(crate) fn engine(self) -> &'a EngineHold {
        crate::session::engine_held(self.handle)
    }

    /// The session's role.
    pub(crate) fn mode(self) -> WhatAmI {
        session_mode(self.handle)
    }

    /// The session's `entity-key-declaration`, which an entity declared through it declares its
    /// key by.
    pub(crate) fn entity_keys(self) -> crate::session_ext::EntityKeys {
        self.handle.ext.entity_keys()
    }
}

/// What the session's declaration is asked of the write filter of a publisher or a querier of a
/// session whose role is `mode`: what it counts (`plane`), the word of what every write of the
/// entity is sent with (`word`, [`FilterFacts::word`]), whose destination says whose declarations
/// it counts, as pico's filter takes its entity's locality
/// (`vendor/zenoh-pico/src/net/filtering.c` @ `_z_write_filter_create`), the timeout every get of
/// a querier is asked with, the one node its writes are addressed to (`None` for every node), the
/// schema of its encoding, and whether a write that brings nothing of its own may go the plain way
/// (`plain`). Its Interest is asked by pico's rule of the session's role, see the module doc: a
/// client always, aggregated; a peer only while a router is among its peers.
pub(crate) fn filter_ask<'k>(
    mode: WhatAmI,
    plane: Plane,
    (word, timeout_ms): (u32, u32),
    node: Option<wz_session_core::session_zid::SessionZid>,
    schema: Option<&'k [u8]>,
    plain: bool,
) -> RowAsk<'k, 'static> {
    let client = mode == WhatAmI::Client;
    RowAsk::WriteFilter {
        plane,
        word,
        timeout_ms,
        node,
        aggregate: client,
        asks: if client {
            Asking::Always
        } else {
            Asking::WhileRouterPeer
        },
        schema,
        plain,
    }
}

#[cfg(test)]
std::thread_local! {
    /// The reads of a filter's row this thread made through [`WriteFilter`]: what a test of the
    /// takes a put makes of its session beside its send counts.
    static ROW_READS: core::cell::Cell<usize> = const { core::cell::Cell::new(0) };
}

/// How many reads of a filter's row this thread made ([`ROW_READS`]).
#[cfg(all(test, feature = "peer", feature = "link-tcp"))]
pub(crate) fn row_reads() -> usize {
    ROW_READS.with(core::cell::Cell::get)
}

/// One read of a filter's row more, counted for the tests.
#[inline(always)]
fn row_read() {
    #[cfg(test)]
    ROW_READS.with(|reads| reads.set(reads.get().saturating_add(1)));
}

/// A publisher's or querier's write filter, and the matching listeners declared on it.
/// Retracting it retires its listeners and releases the Interest it took.
///
/// A matching listener is the filter's: pico registers its callback on the entity's
/// filter (`vendor/zenoh-pico/src/api/api.c` @
/// `ret = _z_matching_listener_register(&_listener_id, _Z_RC_IN_VAL(&sess_rc), &querier->_filter.ctx,`),
/// so it counts what the filter counts, and goes when the filter goes: the engine keeps the
/// listener as a callback of the filter's row and retires it with the filter. A background
/// listener, which has no handle, goes with it too.
///
/// It is all a publisher and a querier are past their session: their row keeps the key and its
/// declaration, how the wire names the key, the loan of it, the id, what every write or get is
/// sent with and the set of links, and lets it all go with the filter. It names no engine: its
/// owner reaches the engine of the session it is declared in and hands it to each call, and
/// retracts the filter with it before it lets go of it, while the declaration the filter's Interest
/// names still stands: upstream's order (`_z_undeclare_publisher` clears the filter, then the key).
/// A program's block holds it with that engine ([`FilterHandle`]); a composite keeps it beside what
/// it adds, as an advanced publisher is a `z_declare_publisher` and another one for its beacon
/// (`vendor/zenoh-pico/src/api/advanced_publisher.c` @
/// `_Z_RETURN_IF_ERR(z_declare_publisher(zs, &pub->_val._publisher, keyexpr, &opt.publisher_options));`).
#[repr(C)]
pub(crate) struct WriteFilter {
    /// Its row: what the filter counts, on which key and whether the session's own entities count
    /// are the row's, and its listeners count the same.
    row: BlockWord,
    /// The loan of the entity's key, in the words of its row, written at its declaration, with the
    /// facts of the entity beside it ([`FilterFacts::beside_loan`]): its id and the word of what it
    /// sends every write with, which a write reads whole with no lock and a change of a publisher's
    /// settings stores whole. A row stays where it was put while it stands under every storage
    /// policy (`Storage::Rows`: a fixed or lent buffer, an on-use column taken whole at its first
    /// row, a growable one's chunks only ever added), so the address holds while the filter does,
    /// which is while its entity does.
    loan: NonNull<[usize; KEY_LOAN_WORDS]>,
}

/// What a publisher's and a querier's owned C block holds: a weak hold of its session's engine, as
/// zenoh-pico's publisher holds its session (`vendor/zenoh-pico/src/api/api.c` @
/// `_z_session_rc_t sess_rc = _z_session_weak_upgrade_if_open(&pub->_zn);`), and its write filter.
pub(crate) type FilterHandle = EntityHandle<WriteFilter>;

/// The handle the owned or loaned block of a publisher or a querier at `block` holds; `None` for a
/// null pointer and a null block.
///
/// # Safety
/// `block` is null or a publisher's or a querier's owned or loaned block, whose handle stands while
/// it is borrowed.
pub(crate) unsafe fn filtered_at<'a>(block: *const core::ffi::c_void) -> Option<&'a FilterHandle> {
    // SAFETY: the caller's.
    unsafe { handle_at(block) }
}

/// `body` run on the write filter of the publisher or the querier whose block is `block`, on its
/// session's engine held for the call: what a matching door reads the status of and declares a
/// listener on. On `Z_ERR_NULL` for a null pointer or a null block, and `Z_ERR_SESSION_CLOSED` once
/// its session is gone.
///
/// # Safety
/// As [`filtered_at`]'s, for the call.
pub(crate) unsafe fn with_filter<R>(
    block: *const core::ffi::c_void,
    body: impl FnOnce(Result<FilterOn<'_>, ZResult>) -> R,
) -> R {
    // SAFETY: the caller's.
    let Some(handle) = (unsafe { filtered_at(block) }) else {
        return body(Err(Z_ERR_NULL));
    };
    match handle.engine() {
        Some(engine) => body(Ok(handle.entity().filter_on(&engine))),
        None => body(Err(Z_ERR_SESSION_CLOSED)),
    }
}

impl FilterHandle {
    /// The loan `z_publisher_keyexpr` and `z_querier_keyexpr` hand back ([`WriteFilter::lend`]);
    /// null once the entity's session is gone.
    pub(crate) fn loaned_keyexpr(&self) -> *const z_loaned_keyexpr_t {
        self.engine()
            .map_or(core::ptr::null(), |engine| self.entity().lend(&engine))
    }

    /// What `z_publisher_id` and `z_querier_id` report: the `eid` the filter's row keeps, with the
    /// engine whose session's zid it is said of; the null id's `eid`, `0`, once the session closed;
    /// none once it is gone.
    #[cfg(feature = "unstable-api")]
    pub(crate) fn global_id(&self) -> Option<(EngineHold, wz_session_core::wire_id::EntityId)> {
        let engine = self.engine()?;
        let eid = self.entity().entity_id(&engine);
        Some((engine, eid))
    }
}

impl WriteFilter {
    /// The write filter the session of `engine` declared as `row`, whose key is lent in `loan`
    /// ([`crate::door::declare_by`]), the engine written as the owner of that loan.
    pub(crate) fn declared(
        engine: &EngineHold,
        (row, loan): (EntityRow, NonNull<[usize; KEY_LOAN_WORDS]>),
    ) -> Self {
        // SAFETY: the words lie in the filter's row, which stands until the entity's owner retracts
        // it, and no one reads them before the entity's handle is handed out; that handle holds a
        // count of the engine the loan names while the loan is lent.
        unsafe { crate::keyexpr::write_row_owner(loan, engine) };
        Self {
            row: BlockWord::new(row.bits()),
            loan,
        }
    }

    /// The filter's row.
    fn row(&self) -> EntityRow {
        EntityRow::from_bits(self.row.get())
    }

    /// The engine's name of this filter, which a write or a get of its entity is asked through
    /// ([`wz_capi_port::GetOrder::filter`]), and an advanced publisher's gate on its links is stated
    /// on (`link-history-gate`).
    pub(crate) fn id(&self) -> FilterId {
        self.row().row_id()
    }

    /// The filter on `engine`, its session's.
    pub(crate) fn filter_on<'a>(&'a self, engine: &'a EngineHold) -> FilterOn<'a> {
        FilterOn {
            filter: self,
            engine,
        }
    }

    /// The loan of the entity's key, in the words of the filter's row, written as it was
    /// declared; null once its session on `engine` is closed. Read where the entity keeps
    /// it, with no lock of the session taken.
    pub(crate) fn lend(&self, engine: &EngineHold) -> *const z_loaned_keyexpr_t {
        if engine.is_closed() {
            return core::ptr::null();
        }
        self.loan.as_ptr().cast_const().cast()
    }

    /// The words of the filter's row the entity's key is lent in, which stand while the entity
    /// does.
    #[cfg(feature = "query")]
    pub(crate) fn key_words(&self) -> NonNull<[usize; KEY_LOAN_WORDS]> {
        self.loan
    }

    /// The facts the filter's row keeps of the entity beside the loan of its key, read where they
    /// lie with no lock of the session taken; `None` once its session on `engine` is closed, which
    /// undeclares the row.
    pub(crate) fn facts<'a>(&'a self, engine: &EngineHold) -> Option<&'a FilterFacts> {
        if engine.is_closed() {
            return None;
        }
        // SAFETY: the loan is the row's, which stands while the entity does on an open session: its
        // owner retracts the filter only as it lets the entity go.
        Some(unsafe { self.facts_standing() })
    }

    /// [`Self::facts`] of a row that stands.
    ///
    /// # Safety
    /// The filter's row stands for `'a`: its session is open and held so, or the caller holds the
    /// row.
    pub(crate) unsafe fn facts_standing(&self) -> &FilterFacts {
        // SAFETY: the caller's.
        unsafe { FilterFacts::beside_loan(self.loan) }
    }

    /// The `eid` half of the global id of the entity, as the filter's row on `engine` keeps it;
    /// `0`, the null id's, once its session closed.
    #[cfg(any(feature = "advanced", feature = "unstable-api"))]
    // Out of line: the id doors read it by this one body.
    #[inline(never)]
    pub(crate) fn entity_id(&self, engine: &EngineHold) -> wz_session_core::wire_id::EntityId {
        self.facts(engine).map_or(0, FilterFacts::entity)
    }

    /// Declare a matching listener on this filter (pico `_z_matching_listener_register` on
    /// the entity's filter): `sink` is told whether what the filter counts matches, now and
    /// each time that changes. The engine retires it with the filter ([`Self::retract`]). Answers
    /// the listener's row, which an entity's handle keeps and the one undeclaration retracts.
    ///
    /// A listener the engine refuses is answered by its cause, with `sink` let go of.
    pub(crate) fn declare_matching_listener(
        &self,
        engine: &EngineHold,
        sink: crate::session::Matching,
    ) -> Result<EntityRow, Refusal> {
        engine.declare_filter_matching_listener(self.id(), sink)
    }

    /// pico `_z_write_filter_active`: `true` when nothing has said it matches,
    /// which is when the entity must send nothing.
    pub(crate) fn active(&self, engine: &EngineHold) -> bool {
        engine.write_filter_active(self.id())
    }

    /// Whether the filter keeps a get from being sent: [`Self::active`], unless the session
    /// holds a multicast group, where pico sends whatever the filter says (the engine's
    /// `write_filter_holds_back`). A matching status still reads [`Self::active`]; a put and
    /// a delete are judged by the engine in the step that sends them ([`Self::publish`]).
    #[cfg(feature = "query")]
    pub(crate) fn holds_back(&self, engine: &EngineHold) -> bool {
        engine.write_filter_holds_back(self.id())
    }

    /// State again how a write of this filter's entity that brings nothing of its own goes the
    /// plain way, which the entity's declaration stated first: the filter's row in the engine
    /// keeps it, `None` the general way.
    #[cfg(feature = "publisher-metadata")]
    pub(crate) fn keep_plain(
        &self,
        engine: &EngineHold,
        plain: Option<(
            wz_session_core::publish_options::QosLevels,
            wz_session_core::session_tables::KeyexprRef,
        )>,
    ) {
        engine.keep_write_filter_plain(self.id(), plain);
    }

    /// Change what this filter's entity sends with under one hold of its session: `change` is lent
    /// the filter's row and answers, beside what it makes, the destination it moved the entity's
    /// to, which the row then counts by and its listeners are told of
    /// (`wz_capi_coop::Session::change_write_filter`). `None`, `change` not called, on a closed
    /// session.
    #[cfg(feature = "publisher-settings")]
    pub(crate) fn change<R>(
        &self,
        engine: &EngineHold,
        change: impl FnOnce(
            &crate::session::HeldFilter<'_>,
        ) -> (R, Option<wz_session_core::locality::Locality>),
    ) -> Option<R> {
        engine.change_write_filter(self.id(), change)
    }

    /// Whether every write of this filter's entity is addressed to one node, which is fixed when
    /// the entity is declared (`wz_capi_coop::Session::write_filter_addressed`).
    #[cfg(feature = "publication-targets")]
    pub(crate) fn addressed(&self, engine: &EngineHold) -> bool {
        engine.write_filter_addressed(self.id())
    }

    /// Keep `bytes` zero bytes with the filter's row under the hold `held` is lent under, or find
    /// those it keeps already, as [`Self::room`] reads them; the refusal's code where the session
    /// has no room for them.
    #[cfg(wz_publisher_record)]
    pub(crate) fn keep_room_held(
        held: &crate::session::HeldFilter<'_>,
        bytes: usize,
    ) -> Result<core::ptr::NonNull<[u8]>, ZResult> {
        held.keep_room(bytes)
            .map_err(|refused| refusal_code(refused, Door::WriteFilter))
    }

    /// The words the ABI keeps the loan of the entity's key in, where the filter's record on
    /// `engine` keeps them; `None` once the filter is gone or its session closed.
    // Read by the tests of a peer's lent keys alone, which reach a router over TCP.
    #[cfg(all(test, feature = "peer", feature = "link-tcp"))]
    pub(crate) fn key_loan(
        &self,
        engine: &EngineHold,
    ) -> Option<core::ptr::NonNull<[usize; wz_session_core::session_tables::KEY_LOAN_WORDS]>> {
        row_read();
        engine.filter_key_loan(self.id())
    }

    /// The schema the entity was declared with, where the filter's record on `engine` keeps it
    /// while the filter stands; `None` for none.
    pub(crate) fn schema<'a>(&'a self, engine: &EngineHold) -> Option<&'a [u8]> {
        row_read();
        // SAFETY: the filter's row keeps the schema while the filter stands, which it does while
        // its entity does: its owner retracts it only as it lets the entity go, after whatever the
        // schema is lent for.
        engine
            .filter_schema(self.id())
            .map(|view| unsafe { view.bytes::<'a>() })
    }

    /// `bytes` zero bytes the filter's record on `engine` keeps for this ABI while the filter
    /// stands, at one address, or those it keeps already (`wz_capi_coop::Session::keep_filter_room`);
    /// the refusal's code where the session is closed or has no room for them.
    #[cfg(feature = "publisher-metadata")]
    pub(crate) fn keep_room(
        &self,
        engine: &EngineHold,
        bytes: usize,
    ) -> Result<core::ptr::NonNull<[u8]>, ZResult> {
        engine
            .keep_filter_room(self.id(), bytes)
            .map_err(|refused| refusal_code(refused, Door::WriteFilter))
    }

    /// The bytes the filter's record on `engine` keeps for this ABI ([`Self::keep_room`]); `None`
    /// as [`Self::key_loan`] answers none, and where none was asked for.
    #[cfg(wz_publisher_record)]
    pub(crate) fn room(&self, engine: &EngineHold) -> Option<core::ptr::NonNull<[u8]>> {
        row_read();
        engine.filter_room(self.id())
    }

    /// Reserve `count` of the session's matching listeners for this filter's entity
    /// (`wz_capi_coop::Session::reserve_matching_listeners`); the refusal's code where the session
    /// is closed or has too few left.
    #[cfg(feature = "publisher-metadata")]
    pub(crate) fn reserve_listeners(&self, engine: &EngineHold, count: u32) -> Result<(), ZResult> {
        if count == 0 {
            return Ok(());
        }
        // A session bounds its listeners below what a row counts.
        let count = u16::try_from(count).map_err(|_| crate::result::Z_ERR_SYSTEM_OUT_OF_MEMORY)?;
        engine
            .reserve_matching_listeners(self.id(), count)
            .map_err(|refused| refusal_code(refused, Door::WriteFilter))
    }

    /// How many matching listeners are reserved for this filter's entity
    /// ([`Self::reserve_listeners`]).
    #[cfg(feature = "publisher-metadata")]
    pub(crate) fn reserved_listeners(&self, engine: &EngineHold) -> u32 {
        row_read();
        u32::from(engine.reserved_matching_listeners(self.id()))
    }

    /// Retract the filter from `engine`, the session it was declared in: the engine retires its
    /// listeners first, each closure's `drop(context)` run by the time it returns (unless this is
    /// inside a callback), then the filter, which releases the Interest it took. Its owner calls it
    /// once, on every path that lets go of the filter (`z_undeclare_*` and `z_*_drop` alike), and
    /// uses the filter no more.
    #[cfg(any(
        feature = "advanced",
        feature = "publisher-metadata",
        all(test, feature = "peer", feature = "link-tcp")
    ))]
    pub(crate) fn retract(&self, engine: &crate::session::Engine) {
        let _ = engine.undeclare_entity(self.row());
    }
}

/// A write filter and the engine of the session it is declared in, as the filter's owner reaches
/// it: what a matching door reads the status of and declares a listener on.
#[derive(Clone, Copy)]
pub(crate) struct FilterOn<'a> {
    pub(crate) filter: &'a WriteFilter,
    pub(crate) engine: &'a EngineHold,
}

impl FilterOn<'_> {
    /// pico's matching status of the filter's entity: whether what the filter counts has a match
    /// (`!_z_write_filter_active`).
    pub(crate) fn matches(self) -> bool {
        !self.filter.active(self.engine)
    }

    /// What the filter answers link by link (`wz_capi_port::SessionApi::write_filter_links`): `None` from an
    /// engine with no such answer in this build, and once the filter's session is closed.
    #[cfg(feature = "matching-links")]
    pub(crate) fn links(self) -> Option<wz_capi_port::FilterLinks> {
        self.engine.write_filter_links(self.filter.id())
    }

    /// The set of links every write of the filter's entity is limited to
    /// (`wz_capi_port::SessionApi::write_filter_link_set`): `None` from an engine that keeps no set in this
    /// build, and once the filter's session is closed.
    #[cfg(feature = "link-set-reads")]
    pub(crate) fn link_set(self) -> Option<wz_session_core::link_restriction::LinkRestriction> {
        self.engine.write_filter_link_set(self.filter.id())
    }
}

#[cfg(all(test, feature = "peer"))]
mod tests {
    use super::*;
    #[cfg(feature = "link-tcp")]
    use crate::session::{
        engine_held, listening_on_loopback, session_handle, z_session_drop, z_session_loan,
        z_session_move,
    };

    /// A door that declares on a session borrows the handle's own facts: the engine where the
    /// session's drive holds it, and the session's role; the view is made of those each time and
    /// keeps no count of the engine. Turned red by a view kept beside the drive (its engine at
    /// another address), or one that takes a count when it is made.
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on the host's network, a free port and its \
                  sockets, which the interpreter does not have"
    )]
    #[cfg(feature = "link-tcp")]
    fn a_door_borrows_the_view_its_session_was_opened_with() {
        let mut session = listening_on_loopback();
        // SAFETY: the session is live and owned by this frame.
        let handle = unsafe { session_handle(z_session_loan(&session)) }
            .expect("an open session has its handle");
        let held = crate::session::EngineHold::holders(engine_held(handle));
        let view = PicoSession::of(handle);
        assert!(
            core::ptr::eq(view.engine(), engine_held(handle)),
            "the drive's own count, lent"
        );
        assert_eq!(
            crate::session::EngineHold::holders(view.engine()),
            held,
            "the view takes no count"
        );
        assert!(view.mode() == session_mode(handle));
        // SAFETY: the session is live and owned here, and given up by this call.
        unsafe { z_session_drop(z_session_move(&mut session)) };
    }

    /// pico's rule of a filter's Interest by the session's role: a client asks always, for an
    /// aggregated answer; a peer only while a router is among its peers. Turned red by the roles
    /// read the other way round.
    #[test]
    fn a_clients_filter_asks_aggregated_and_a_peers_while_a_router_is_a_peer() {
        let asked = |mode| match filter_ask(mode, Plane::Subscribers, (0, 0), None, None, false) {
            RowAsk::WriteFilter {
                aggregate, asks, ..
            } => (aggregate, asks),
            RowAsk::Listener(_) => panic!("a write filter is asked"),
        };
        assert_eq!(asked(WhatAmI::Client), (true, Asking::Always));
        assert_eq!(asked(WhatAmI::Peer), (false, Asking::WhileRouterPeer));
    }

    /// An entity's key is declared and named on the wire by its own declaration, its id comes off
    /// the session's counter, the loan of its key and its id lie in its filter's row's own words,
    /// and the filter it gets holds back what it sends while nothing on a session with no peer
    /// matches. Turned red by a declaration that answers the caller's key rather than the
    /// record's, a loan or an id not written in the row (the session's loan and the facts' write
    /// there), or a filter declared matched.
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on the host's network, a free port and its \
                  sockets, which the interpreter does not have"
    )]
    #[cfg(feature = "link-tcp")]
    fn a_filtered_key_names_its_declaration_and_starts_held_back() {
        let mut session = listening_on_loopback();
        // SAFETY: the session is live and owned by this frame.
        let handle = unsafe { session_handle(z_session_loan(&session)) }
            .expect("an open session has its handle");
        let pico = PicoSession::of(handle);
        // SAFETY: no options, zenoh-pico's defaults.
        let filter = unsafe {
            crate::pubsub::declare_publisher_part(
                pico,
                "demo/filtered",
                (core::ptr::null(), None),
                wz_session_core::link_restriction::EntityLinks::ANY,
            )
        }
        .unwrap_or_else(|code| panic!("a session with room declares the key, not {code}"));
        let loan = filter.loan;
        // SAFETY: the engine lent the key in the record's words, which stand until the filter is
        // retracted below.
        let keyexpr = unsafe { wz_session_core::session_tables::KeyLoan::lent_text(loan) };
        assert_eq!(keyexpr, "demo/filtered");
        // SAFETY: the loan is the filter's row's, as above.
        let named = unsafe { crate::keyexpr::declared_of(filter.lend(pico.engine())) }
            .expect("a key of the session's")
            .wire(EngineHold::as_ref(pico.engine()));
        assert_ne!(
            named.mapping_id, 0,
            "the wire names the key's own declaration"
        );
        assert_eq!(
            filter.key_loan(pico.engine()),
            Some(loan),
            "the loan lies in the filter's row"
        );
        let lent = loan.as_ptr().cast::<crate::abi::z_loaned_keyexpr_t>();
        // SAFETY: the words hold the loan written at the declaration, standing until the retract.
        unsafe {
            assert_eq!(crate::keyexpr::keyexpr_str(lent), Some("demo/filtered"));
            assert_eq!((*lent)._start, keyexpr.as_ptr(), "the record's text");
        }
        // SAFETY: the loan is the filter's row's, which stands until the retract.
        let facts = unsafe { wz_session_core::session_tables::FilterFacts::beside_loan(loan) };
        assert_ne!(facts.entity(), 0, "the row keeps the entity's id");
        assert!(
            filter.active(pico.engine()),
            "nothing matches on a session with no peer"
        );
        #[cfg(feature = "unstable-api")]
        {
            let next = wz_capi_port::SessionApi::next_entity_id(
                crate::session::EngineHold::as_ref(pico.engine()),
            )
            .expect("the session has ids left");
            assert!(next > facts.entity(), "the entity's id was taken first");
        }
        filter.retract(pico.engine());
        // SAFETY: the session is live and owned here, and given up by this call.
        unsafe { z_session_drop(z_session_move(&mut session)) };
    }
}
