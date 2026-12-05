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
//! ⚠ TWO DIVERGENCES ARE NOT REPRODUCED, both upstream's, both wz doing less,
//! and both measured by the peer legs of `pico_keyexpr_declaration_twice_and_diff`
//! (R2968), which pin each from both sides and compare everything else whole:
//!
//! - A pico peer that asked never sends the `Interest(Final)` —
//!   `_z_remove_interest` sends it for a client (or multicast) only — so the
//!   router keeps the interest until the session closes. wz retracts it, which
//!   no program can observe and which costs the peer nothing to hold. Copying it
//!   would be copying a leak.
//! - A pico peer's filter is opened by ANY matching declaration the session
//!   already holds, of either kind: `_z_interest_replay_declare` replays them
//!   without regard to what the filter counts. A subscriber the peer declared
//!   therefore opens a querier's filter, and pico sends a Query nothing can
//!   answer. wz opens a querier's filter on queryables only, as zenoh does. The
//!   replay is kind-blind for a peer alone: a client's interest is aggregate,
//!   and an aggregate replay matches on key equality.
//!
//! What IS reproduced, and is what a peer's mode changes on the wire: whether it
//! asks at all (above), and that its subscriber and queryable retractions name
//! the key they were held on, which a client's do not
//! (`keyexpr::retraction_names_key`).

use wz_capi_port::{
    EntityRow, FilterId, FilterPlane, FilteredPut, FilteredRequest, InterestRule, MatchingSink,
    Refusal,
};
// What a querier keeps of its key (`FilteredKey`).
#[cfg(feature = "query")]
use wz_capi_port::{KeyView, WireKey};
use wz_session_core::WhatAmI;

use crate::keyexpr::DeclaredKeyexpr;
// A build of one engine calls the engine through its own type, so the port's trait is in scope.
#[cfg(not(feature = "engine-tokio"))]
use crate::prelude::*;
use crate::refusal::{declare_refusal_code, Door};
use crate::result::{ZResult, Z_ERR_GENERIC};
use crate::session::{EngineHold, PicoSessionHandle};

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
#[derive(Clone, Copy)]
pub(crate) struct PicoSession<'a> {
    pub(crate) engine: &'a EngineHold,
    pub(crate) mode: WhatAmI,
}

impl<'a> PicoSession<'a> {
    /// The session behind a borrowed handle: its drive's engine and its role, where the handle
    /// keeps them.
    pub(crate) fn of(handle: &'a PicoSessionHandle) -> Self {
        Self {
            engine: crate::session::engine_held(handle),
            mode: handle.ext.mode,
        }
    }
}

/// Declare an entity's key `keyexpr` (`existing` when the caller's key is that declaration
/// already), its id and its write filter on `plane`, by one request to the engine
/// ([`wz_capi_port::SessionEngine::declare_filtered`]), the filter's record keeping `schema`, the
/// schema of the entity's encoding: the filter, and what the engine answered of the entity (its id,
/// its key as the record keeps it and as the wire names it). An engine whose record lends no key
/// refuses the entity, its filter undeclared, with `Z_ERR_GENERIC`; a refusal of the engine is
/// answered by its cause ([`Door::WriteFilter`]). One body for the publisher and the querier;
/// every write of the entity is limited to `links`, which its door admitted (`Any` for none),
/// and addressed to `node` alone, which its door admitted too (`None` for every node); an engine
/// that cannot honour a set or a node refuses the entity with `ZEXT_ERR_UNSUPPORTED`.
#[allow(clippy::too_many_arguments)]
pub(crate) fn declare_filtered(
    session: PicoSession<'_>,
    plane: FilterPlane,
    keyexpr: &str,
    existing: Option<&DeclaredKeyexpr>,
    count_local: bool,
    schema: Option<&[u8]>,
    links: wz_session_core::link_restriction::LinkRestriction,
    node: Option<wz_session_core::session_zid::SessionZid>,
) -> Result<(WriteFilter, wz_capi_port::DeclaredFiltered), ZResult> {
    let engine = session.engine;
    // The filter's Interest names the key by the caller's declaration, which must then be told to
    // every link the Interest is asked of: the entity's set where the engine asks only the set's
    // links, every link where it asks every link whatever set the writes go by.
    let asked_on = if links.is_restricted() && engine.asks_write_filters_on_link_set() {
        wz_session_core::link_restriction::RowLinks::keeping(links)
    } else {
        wz_session_core::link_restriction::RowLinks::ANY
    };
    let declared = engine
        .declare_filtered(FilteredRequest {
            keyexpr,
            held: existing.and_then(|existing| existing.held_on(engine, asked_on)),
            plane,
            interest: interest_rule(session.mode),
            count_local,
            schema,
            links,
            node,
        })
        .map_err(|refused| declare_refusal_code(refused, Door::WriteFilter))?;
    let filter = WriteFilter {
        id: declared.filter,
    };
    // The key is lent from the filter's record, and an engine that keeps none refuses the
    // entity, its filter undeclared.
    if declared.key.is_absent() {
        filter.retract(engine);
        return Err(Z_ERR_GENERIC);
    }
    Ok((filter, declared))
}

#[cfg(test)]
std::thread_local! {
    /// The reads of a filter's row this thread made through [`WriteFilter`]: what a test of the
    /// takes a put makes of its session beside its send counts.
    static ROW_READS: core::cell::Cell<usize> = const { core::cell::Cell::new(0) };
}

/// How many reads of a filter's row this thread made ([`ROW_READS`]).
#[cfg(all(test, not(feature = "engine-tokio"), feature = "peer"))]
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
/// It names no engine: its owner reaches the engine of the session it is declared in (through its
/// place's lender, for an entity a program holds) and hands it to each call, and retracts the
/// filter with it ([`Self::retract`]) before it lets go of the filter, while the declaration the
/// filter's Interest names still stands: upstream's order (`_z_undeclare_publisher` clears the
/// filter, then the key).
#[repr(transparent)]
pub(crate) struct WriteFilter {
    /// What the filter counts, on which key and whether the session's own entities count are the
    /// engine's, kept with this id, and its listeners count the same.
    id: FilterId,
}

impl WriteFilter {
    /// The engine's name of this filter, through which a get of the querier holding it is asked
    /// ([`wz_capi_port::SessionEngine::get_through_filter`]).
    #[cfg(feature = "query")]
    pub(crate) fn id(&self) -> FilterId {
        self.id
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
        sink: MatchingSink,
    ) -> Result<EntityRow, Refusal> {
        engine.declare_filter_matching_listener(self.id, sink)
    }

    /// pico `_z_write_filter_active`: `true` when nothing has said it matches,
    /// which is when the entity must send nothing.
    pub(crate) fn active(&self, engine: &EngineHold) -> bool {
        engine.write_filter_active(self.id)
    }

    /// Whether the filter keeps a get from being sent: [`Self::active`], unless the session
    /// holds a multicast group, where pico sends whatever the filter says (the engine's
    /// `write_filter_holds_back`). A matching status still reads [`Self::active`]; a put and
    /// a delete are judged by the engine in the step that sends them ([`Self::publish`]).
    #[cfg(feature = "query")]
    pub(crate) fn holds_back(&self, engine: &EngineHold) -> bool {
        engine.write_filter_holds_back(self.id)
    }

    /// State how a write of this filter's entity that brings nothing of its own goes the plain
    /// way, once, at the entity's declare: the filter's row in the engine keeps it.
    pub(crate) fn keep_plain(
        &self,
        engine: &EngineHold,
        plain: Option<(
            wz_session_core::publish_options::PlainPutParams,
            wz_session_core::session_tables::KeyexprRef,
        )>,
    ) {
        engine.keep_write_filter_plain(self.id, plain);
    }

    /// A put or a delete of the entity this filter is for, unless the filter holds it back: the
    /// engine's one entry for it (`publish_filtered`), on the key the engine's record of the filter
    /// keeps and names. A write with no options of its own (`FilteredWrite::Bare`, how the entity
    /// rides) goes the plain way the row keeps ([`Self::keep_plain`]), or comes back `NotPlain`,
    /// for the caller to send it again with the options it is sent with.
    pub(crate) fn publish(
        &self,
        engine: &EngineHold,
        payload: &[u8],
        write: wz_capi_port::FilteredWrite<'_>,
    ) -> FilteredPut {
        engine.publish_filtered(self.id, payload, write)
    }

    /// The words the ABI keeps the loan of the entity's key in, where the filter's record on
    /// `engine` keeps them; `None` once the filter is gone or its session closed.
    pub(crate) fn key_loan(
        &self,
        engine: &EngineHold,
    ) -> Option<core::ptr::NonNull<[usize; wz_session_core::session_tables::KEY_LOAN_WORDS]>> {
        row_read();
        engine.filter_key_loan(self.id)
    }

    /// The words the ABI keeps its facts of the entity in, where the filter's record on `engine`
    /// keeps them; `None` as [`Self::key_loan`] answers none.
    pub(crate) fn facts(
        &self,
        engine: &EngineHold,
    ) -> Option<core::ptr::NonNull<[usize; wz_session_core::session_tables::FILTER_FACTS_WORDS]>>
    {
        row_read();
        engine.filter_facts(self.id)
    }

    /// The schema the entity was declared with, where the filter's record on `engine` keeps it
    /// while the filter stands; `None` for none.
    pub(crate) fn schema(&self, engine: &EngineHold) -> Option<wz_capi_port::BytesView> {
        row_read();
        engine.filter_schema(self.id)
    }

    /// Retract the filter from `engine`, the session it was declared in: the engine retires its
    /// listeners first, each closure's `drop(context)` run by the time it returns (unless this is
    /// inside a callback), then the filter, which releases the Interest it took. Its owner calls it
    /// once, on every path that lets go of the filter (`z_undeclare_*` and `z_*_drop` alike), and
    /// uses the filter no more.
    pub(crate) fn retract(&self, engine: &EngineHold) {
        engine.undeclare_write_filter(self.id);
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

    /// What the filter answers link by link (`SessionEngine::write_filter_links`): `None` from an
    /// engine with no such answer in this build, and once the filter's session is closed.
    #[cfg(feature = "matching-links")]
    pub(crate) fn links(self) -> Option<wz_capi_port::FilterLinks> {
        self.engine.write_filter_links(self.filter.id)
    }

    /// The set of links every write of the filter's entity is limited to
    /// (`SessionEngine::write_filter_link_set`): `None` from an engine that keeps no set in this
    /// build, and once the filter's session is closed.
    #[cfg(feature = "link-set-reads")]
    pub(crate) fn link_set(self) -> Option<wz_session_core::link_restriction::LinkRestriction> {
        self.engine.write_filter_link_set(self.filter.id)
    }
}

/// A publisher's or a querier's write filter, its key as the session's record of the filter keeps
/// it and the key as the entity names it on the wire: what both are declared with, in pico's
/// order. The record holds the declaration the key is named by and keeps the key until the filter
/// is undeclared, which retracts the filter's Interest before it lets the declaration go
/// (upstream's `_z_undeclare_publisher` clears the filter, then the key): the entity keeps no
/// copy of its key.
#[cfg(feature = "query")]
pub(crate) struct FilteredKey {
    pub(crate) filter: WriteFilter,
    /// The key as the record lent it ([`wz_capi_port::SessionEngine::declare_write_filter`]).
    key: KeyView,
    pub(crate) wire: WireKey,
    /// The `eid` half of the global id the unstable API reports for the entity.
    #[cfg(feature = "unstable-api")]
    pub(crate) eid: wz_session_core::wire_id::EntityId,
}

#[cfg(feature = "query")]
impl FilteredKey {
    /// Declare the entity's key `keyexpr` (`existing` when the caller's key is that declaration
    /// already), its id and its write filter on `plane`, by one request to the engine
    /// ([`wz_capi_port::SessionEngine::declare_filtered`]), which keeps pico's order:
    /// `_z_declare_publisher` and `_z_declare_querier` declare the key and take the id before the
    /// filter is made, whose Interest takes the next id and names the key's declaration, and whose
    /// record takes over the key's hold. `count_local` is pico's `ctx->allow_local`: the session's
    /// own subscribers or queryables count too, which they do for an entity whose destination
    /// admits session-local traffic in a build with the local switch
    /// (`vendor/zenoh-pico/src/net/filtering.c` @ `_z_write_filter_session_register`).
    ///
    /// Refused with nothing held or declared: a refused key at the key's door; a session that has
    /// handed out every id with `Z_ERR_GENERIC`, the code a refused declaration gets here; a
    /// refused filter with the code pico's filter answers for the cause ([`Door::WriteFilter`]).
    /// One body for the publisher and the querier. `links` is the set the entity's writes are
    /// limited to, which the filter's record keeps from its declaration and its key and Interest
    /// are told on ([`declare_filtered`]); `Any` for none.
    #[cfg(any(
        feature = "query",
        all(test, not(feature = "engine-tokio"), feature = "peer")
    ))]
    pub(crate) fn declare(
        session: PicoSession<'_>,
        plane: FilterPlane,
        keyexpr: &str,
        existing: Option<&DeclaredKeyexpr>,
        count_local: bool,
        links: wz_session_core::link_restriction::LinkRestriction,
    ) -> Result<Self, ZResult> {
        let mut filtered = core::mem::MaybeUninit::<Self>::uninit();
        // SAFETY: room for one, which a refusal leaves holding none.
        unsafe {
            Self::declare_at(
                filtered.as_mut_ptr(),
                session,
                plane,
                keyexpr,
                existing,
                count_local,
                links,
            )?;
            Ok(filtered.assume_init())
        }
    }

    /// [`Self::declare`], written at `at`, where its holder keeps it, so a publisher's key and
    /// filter are not moved through the stack on their way to its place. Refused, nothing is
    /// written there.
    ///
    /// # Safety
    /// `at` is valid for the write of a `FilteredKey` and holds none.
    pub(crate) unsafe fn declare_at(
        at: *mut Self,
        session: PicoSession<'_>,
        plane: FilterPlane,
        keyexpr: &str,
        existing: Option<&DeclaredKeyexpr>,
        count_local: bool,
        links: wz_session_core::link_restriction::LinkRestriction,
    ) -> Result<(), ZResult> {
        let (filter, declared) = declare_filtered(
            session,
            plane,
            keyexpr,
            existing,
            count_local,
            None,
            links,
            None,
        )?;
        // SAFETY: the caller's: `at` is room for one, written field by field, once each.
        unsafe {
            core::ptr::addr_of_mut!((*at).filter).write(filter);
            core::ptr::addr_of_mut!((*at).key).write(declared.key);
            core::ptr::addr_of_mut!((*at).wire).write(declared.wire);
            #[cfg(feature = "unstable-api")]
            core::ptr::addr_of_mut!((*at).eid).write(declared.entity);
        }
        Ok(())
    }
}

#[cfg(feature = "query")]
impl FilteredKey {
    /// The entity's key, where the session's record of its filter keeps it.
    pub(crate) fn keyexpr(&self) -> &str {
        // SAFETY: the record keeps the text, which was a `str` there, at one address until the
        // filter is undeclared, which is when `self.filter` goes, and `self` with it.
        unsafe {
            core::str::from_utf8_unchecked(core::slice::from_raw_parts(
                self.key.start,
                self.key.len,
            ))
        }
    }

    /// The loan of the entity's key: the record's text, and `record`, written here, naming
    /// `engine`, the session the entity is on, and the declaration
    /// ([`crate::keyexpr::record_loan`]). `self`, `engine` and `record` must stay at their address
    /// while the loan is read: `record` lies in the entity's state beside `self`, and `engine` is
    /// the count the entity reaches its session through.
    pub(crate) fn lend(
        &self,
        engine: &EngineHold,
        record: &mut crate::keyexpr::RecordKey,
    ) -> crate::abi::z_loaned_keyexpr_t {
        *record = crate::keyexpr::RecordKey::lent(engine, self.key.own);
        crate::keyexpr::record_loan(self.key, record)
    }

    /// The key as a message sent once on `engine`, the entity's session, names it: the record's
    /// declaration and the rest of the key.
    #[cfg(feature = "query")]
    pub(crate) fn wire_once(&self, engine: &EngineHold) -> WireKey {
        crate::keyexpr::record_wire(
            engine,
            self.key.own,
            self.key.len,
            EngineHold::as_ref(engine),
        )
    }

    /// Retract the entity's filter from `engine` ([`WriteFilter::retract`]), which lets the
    /// record go and the declaration it holds with it: once, by the entity's owner, before it lets
    /// go of the entity.
    pub(crate) fn retract(&self, engine: &EngineHold) {
        self.filter.retract(engine);
    }
}

/// When the entity's write filter asks the peers — pico's rule by the session's role, see the
/// module doc: a client always, aggregated; a peer only while a router is among its peers.
fn interest_rule(mode: WhatAmI) -> InterestRule {
    if mode == WhatAmI::Client {
        InterestRule::Aggregated
    } else {
        InterestRule::WhileRouterPeer
    }
}

#[cfg(all(test, not(feature = "engine-tokio"), feature = "peer"))]
mod tests {
    use super::*;
    use crate::session::{
        engine_held, listening_on_loopback, session_handle, z_session_drop, z_session_loan,
        z_session_move,
    };

    /// A door that declares on a session borrows the handle's own facts: the engine where the
    /// session's drive holds it, and the session's role; the view is made of those each time and
    /// keeps no count of the engine. Turned red by a view kept beside the drive (its engine at
    /// another address), or one that takes a count when it is made.
    #[test]
    fn a_door_borrows_the_view_its_session_was_opened_with() {
        let mut session = listening_on_loopback();
        // SAFETY: the session is live and owned by this frame.
        let handle = unsafe { session_handle(z_session_loan(&session)) }
            .expect("an open session has its handle");
        let held = crate::session::EngineHold::holders(engine_held(handle));
        let view = PicoSession::of(handle);
        assert!(
            core::ptr::eq(view.engine, engine_held(handle)),
            "the drive's own count, lent"
        );
        assert_eq!(
            crate::session::EngineHold::holders(view.engine),
            held,
            "the view takes no count"
        );
        assert!(view.mode == session_mode(handle));
        // SAFETY: the session is live and owned here, and given up by this call.
        unsafe { z_session_drop(z_session_move(&mut session)) };
    }

    /// pico's rule of a filter's Interest by the session's role: a client asks always, for an
    /// aggregated answer; a peer only while a router is among its peers. Turned red by the roles
    /// read the other way round.
    #[test]
    fn a_clients_filter_asks_aggregated_and_a_peers_while_a_router_is_a_peer() {
        assert_eq!(interest_rule(WhatAmI::Client), InterestRule::Aggregated);
        assert_eq!(interest_rule(WhatAmI::Peer), InterestRule::WhileRouterPeer);
    }

    /// An entity's key is declared and named on the wire by its own declaration, its id comes off
    /// the session's counter, and the filter it gets holds back what it sends while nothing on a
    /// session with no peer matches.
    #[cfg(feature = "query")]
    #[test]
    fn a_filtered_key_names_its_declaration_and_starts_held_back() {
        let mut session = listening_on_loopback();
        // SAFETY: the session is live and owned by this frame.
        let handle = unsafe { session_handle(z_session_loan(&session)) }
            .expect("an open session has its handle");
        let pico = PicoSession::of(handle);
        let filtered = FilteredKey::declare(
            pico,
            FilterPlane::Subscribers,
            "demo/filtered",
            None,
            false,
            wz_session_core::link_restriction::LinkRestriction::Any,
        )
        .unwrap_or_else(|code| panic!("a session with room declares the key, not {code}"));
        assert_eq!(filtered.keyexpr(), "demo/filtered");
        let (id, rest) = filtered.wire.names_in(filtered.keyexpr());
        assert_ne!(id, 0, "the wire names the key's own declaration");
        assert_eq!(rest, None, "the declaration names the whole key");
        assert!(
            filtered.filter.active(pico.engine),
            "nothing matches on a session with no peer"
        );
        #[cfg(feature = "unstable-api")]
        {
            let next = wz_capi_port::SessionEngine::next_entity_id(
                crate::session::EngineHold::as_ref(pico.engine),
            )
            .expect("the session has ids left");
            assert!(next > filtered.eid, "the entity's id was taken first");
        }
        filtered.retract(pico.engine);
        // SAFETY: the session is live and owned here, and given up by this call.
        unsafe { z_session_drop(z_session_move(&mut session)) };
    }
}
