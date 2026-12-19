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

use wz_capi_port::{
    EntityRow, FilterId, FilterPlane, FilteredPut, FilteredRequest, InterestRule, Refusal,
};
use wz_session_core::WhatAmI;

use crate::keyexpr::DeclaredKeyexpr;
// A build of one engine calls the engine through its own type; the reads of a filter's links are
// the port's trait's alone, which is in scope for them.
#[cfg(any(feature = "matching-links", feature = "link-set-reads"))]
use crate::prelude::*;
#[cfg(wz_publisher_record)]
use crate::refusal::refusal_code;
use crate::refusal::{declare_refusal_code, Door};
use crate::result::ZResult;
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
    /// The session's `entity-key-declaration`, which an entity declared through it declares its
    /// key by: kept in the builds whose composites declare a token or a queryable through it.
    #[cfg(any(
        all(
            feature = "liveliness",
            any(
                feature = "advanced",
                all(test, feature = "peer", feature = "link-tcp")
            )
        ),
        all(
            feature = "queryable",
            any(feature = "advanced", feature = "admin-space")
        )
    ))]
    pub(crate) entity_keys: crate::session_ext::EntityKeys,
}

impl<'a> PicoSession<'a> {
    /// The session behind a borrowed handle: its drive's engine, its role and the rule its
    /// entities declare their keys by, where the handle keeps them.
    pub(crate) fn of(handle: &'a PicoSessionHandle) -> Self {
        Self {
            engine: crate::session::engine_held(handle),
            mode: handle.ext.mode,
            #[cfg(any(
                all(
                    feature = "liveliness",
                    any(
                        feature = "advanced",
                        all(test, feature = "peer", feature = "link-tcp")
                    )
                ),
                all(
                    feature = "queryable",
                    any(feature = "advanced", feature = "admin-space")
                )
            ))]
            entity_keys: handle.ext.entity_keys(),
        }
    }
}

/// A filtered entity as its declaration left it ([`declare_filtered`]): its write filter and what
/// the engine answered of it.
pub(crate) struct Filtered {
    /// The entity's write filter.
    pub(crate) filter: WriteFilter,
    /// What the engine answered of the entity: its id, its key as the record keeps it and as its
    /// declaration names it, and the row's words the key is lent from, the loan written there.
    pub(crate) declared: wz_capi_port::DeclaredFiltered,
}

/// Declare an entity's key `keyexpr` (`existing` when the caller's key is that declaration
/// already), its id and its write filter on `plane`, by one request to the engine
/// ([`wz_capi_port::SessionApi::declare_filtered`]), the filter's record keeping `schema`, the
/// schema of the entity's encoding, its id and `plain`, the plain way a write of it that brings
/// nothing of its own is sent (`None` for the general way); then the loan of its key written in
/// the row's words the engine names, which are all its handle reads it by. An engine whose record
/// lends no key or no words refuses the entity as a closed session's, `Z_ERR_GENERIC`; every
/// refusal of the engine is answered by its cause ([`Door::WriteFilter`]). One body for the
/// publisher and the querier; `destination` is where the entity sends, which says whose
/// declarations its filter counts, as pico's takes its entity's locality
/// (`vendor/zenoh-pico/src/net/filtering.c` @ `_z_write_filter_create`);
/// every write of the entity is limited to `links`, which its door admitted (`Any` for none),
/// and addressed to `node` alone, which its door admitted too (`None` for every node); an engine
/// that cannot honour a set or a node refuses the entity with `ZEXT_ERR_UNSUPPORTED`. Where
/// `canon` names a dialect, the entity is declared on that canonical form of `keyexpr`, which the
/// engine keeps where it keeps its keys (`crate::keyexpr::declared_form`).
#[allow(clippy::too_many_arguments)]
pub(crate) fn declare_filtered(
    session: PicoSession<'_>,
    plane: FilterPlane,
    keyexpr: &str,
    existing: Option<&DeclaredKeyexpr>,
    destination: wz_session_core::locality::Locality,
    schema: Option<&[u8]>,
    links: wz_session_core::link_restriction::EntityLinks,
    node: Option<wz_session_core::session_zid::SessionZid>,
    plain: Option<wz_session_core::publish_options::QosLevels>,
    canon: Option<wz_session_core::keyexpr_canon::KeyexprDialect>,
) -> Result<Filtered, ZResult> {
    let engine = session.engine;
    // The filter's Interest names the key by the caller's declaration, which must then be told to
    // every link the Interest is asked of: the entity's set where the engine asks only the set's
    // links, every link where it asks every link whatever set the writes go by.
    let asked_on = if links.set().is_restricted() && engine.asks_write_filters_on_link_set() {
        wz_session_core::link_restriction::RowLinks::keeping(links.set())
    } else {
        wz_session_core::link_restriction::RowLinks::ANY
    };
    let declared = engine
        .declare_filtered(FilteredRequest {
            keyexpr,
            held: existing.and_then(|existing| existing.held_on(engine, asked_on)),
            plane,
            interest: interest_rule(session.mode),
            destination,
            schema,
            links,
            node,
            plain,
            canon,
        })
        .map_err(|refused| declare_refusal_code(refused, Door::WriteFilter))?;
    // SAFETY: the words lie in the filter's row, which stands until the entity's owner retracts
    // it, and no one reads them before the entity's handle is handed out; that handle holds a
    // count of the engine the loan names while the loan is lent.
    unsafe { crate::keyexpr::write_row_owner(declared.loan, engine) };
    Ok(Filtered {
        filter: WriteFilter {
            id: declared.filter,
        },
        declared,
    })
}

/// What the door of a filtered entity reads before the entity is declared ([`door_entity`]).
pub(crate) struct DoorEntity<'a> {
    /// The session's handle, whose policy a publisher reads what its doors admit by.
    #[cfg(any(
        feature = "publish-retry",
        feature = "publication-targets",
        feature = "congestion-control-check"
    ))]
    pub(crate) handle: &'a PicoSessionHandle,
    pub(crate) session: PicoSession<'a>,
    pub(crate) key: &'a str,
    /// The declaration the caller's key is, where it is one.
    pub(crate) existing: Option<&'a DeclaredKeyexpr>,
    /// The set of links the entity's writes are limited to.
    pub(crate) links: wz_session_core::link_restriction::EntityLinks,
}

/// What the publisher's door and the querier's read before they declare their entity: the session
/// and the key (`crate::session::declaration_prologue`, a closed session met by the declaration),
/// and the set of links the door admitted (`links`), or, for a door that stated none, the one the
/// entity's own row of the closed key set names, the row of `kind` on the key.
///
/// # Safety
/// `zs` and `keyexpr` are null or live loans, which outlive the answer.
#[inline(never)]
pub(crate) unsafe fn door_entity<'a>(
    zs: *const crate::session::z_loaned_session_t,
    keyexpr: *const crate::abi::z_loaned_keyexpr_t,
    kind: wz_session_core::key_gate::EntityKind,
    links: wz_session_core::link_restriction::EntityLinks,
) -> Result<DoorEntity<'a>, ZResult> {
    #[cfg(feature = "entity-link-table")]
    let mut set = links.set();
    // SAFETY: the caller's.
    let (handle, key) = unsafe {
        crate::session::declaration_prologue(
            zs,
            keyexpr,
            crate::session::OnClosed::Declare,
            crate::session::Told::Filter,
            #[cfg(feature = "entity-link-table")]
            (Some(kind), &mut set),
        )
    }?;
    #[cfg(feature = "entity-link-table")]
    let links = links.with_set(set);
    #[cfg(not(feature = "entity-link-table"))]
    let _ = kind;
    Ok(DoorEntity {
        #[cfg(any(
            feature = "publish-retry",
            feature = "publication-targets",
            feature = "congestion-control-check"
        ))]
        handle,
        session: PicoSession::of(handle),
        key,
        // SAFETY: the caller's: `keyexpr` is a live loan, which the prologue read.
        existing: unsafe { crate::keyexpr::declared_of(keyexpr) },
        links,
    })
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
    /// ([`wz_capi_port::GetOrder::filter`]), and an advanced publisher's gate on
    /// its links is stated on (`link-history-gate`).
    #[cfg(any(feature = "query", feature = "link-history-gate"))]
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
        sink: crate::session::Matching,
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
        engine.keep_write_filter_plain(self.id, plain);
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
        engine.change_write_filter(self.id, change)
    }

    /// Whether every write of this filter's entity is addressed to one node, which is fixed when
    /// the entity is declared (`wz_capi_coop::Session::write_filter_addressed`).
    #[cfg(feature = "publication-targets")]
    pub(crate) fn addressed(&self, engine: &EngineHold) -> bool {
        engine.write_filter_addressed(self.id)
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

    /// A put or a delete of the entity this filter is for, unless the filter holds it back: the
    /// engine's one entry for it (`publish_filtered`), on the key the engine's record of the filter
    /// keeps and names. A write with no options of its own (`FilteredWrite::Bare`, the row's
    /// facts) goes the plain way the row keeps from the declaration, or the general way by those
    /// facts where it is not plain on the node.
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
    // Read by the tests of a peer's lent keys alone, which reach a router over TCP.
    #[cfg(all(test, feature = "peer", feature = "link-tcp"))]
    pub(crate) fn key_loan(
        &self,
        engine: &EngineHold,
    ) -> Option<core::ptr::NonNull<[usize; wz_session_core::session_tables::KEY_LOAN_WORDS]>> {
        row_read();
        engine.filter_key_loan(self.id)
    }

    /// The words the ABI keeps its facts of the entity in, where the filter's record on `engine`
    /// keeps them; `None` once the filter is gone or its session closed.
    // Read by the querier's id door, which a build has with queries and the unstable API, and by
    // the tests of a peer's lent keys, which reach a router over TCP.
    #[cfg(any(
        all(feature = "query", feature = "unstable-api"),
        all(test, feature = "peer", feature = "link-tcp")
    ))]
    pub(crate) fn facts(
        &self,
        engine: &EngineHold,
    ) -> Option<core::ptr::NonNull<[u32; wz_session_core::session_tables::FILTER_FACTS_WORDS]>>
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
            .keep_filter_room(self.id, bytes)
            .map_err(|refused| refusal_code(refused, Door::WriteFilter))
    }

    /// The bytes the filter's record on `engine` keeps for this ABI ([`Self::keep_room`]); `None`
    /// as [`Self::key_loan`] answers none, and where none was asked for.
    #[cfg(wz_publisher_record)]
    pub(crate) fn room(&self, engine: &EngineHold) -> Option<core::ptr::NonNull<[u8]>> {
        row_read();
        engine.filter_room(self.id)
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
            .reserve_matching_listeners(self.id, count)
            .map_err(|refused| refusal_code(refused, Door::WriteFilter))
    }

    /// How many matching listeners are reserved for this filter's entity
    /// ([`Self::reserve_listeners`]).
    #[cfg(feature = "publisher-metadata")]
    pub(crate) fn reserved_listeners(&self, engine: &EngineHold) -> u32 {
        row_read();
        u32::from(engine.reserved_matching_listeners(self.id))
    }

    /// Retract the filter from `engine`, the session it was declared in: the engine retires its
    /// listeners first, each closure's `drop(context)` run by the time it returns (unless this is
    /// inside a callback), then the filter, which releases the Interest it took. Its owner calls it
    /// once, on every path that lets go of the filter (`z_undeclare_*` and `z_*_drop` alike), and
    /// uses the filter no more.
    pub(crate) fn retract(&self, engine: &crate::session::Engine) {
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

    /// What the filter answers link by link (`wz_capi_port::SessionApi::write_filter_links`): `None` from an
    /// engine with no such answer in this build, and once the filter's session is closed.
    #[cfg(feature = "matching-links")]
    pub(crate) fn links(self) -> Option<wz_capi_port::FilterLinks> {
        self.engine.write_filter_links(self.filter.id)
    }

    /// The set of links every write of the filter's entity is limited to
    /// (`wz_capi_port::SessionApi::write_filter_link_set`): `None` from an engine that keeps no set in this
    /// build, and once the filter's session is closed.
    #[cfg(feature = "link-set-reads")]
    pub(crate) fn link_set(self) -> Option<wz_session_core::link_restriction::LinkRestriction> {
        self.engine.write_filter_link_set(self.filter.id)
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
    /// the session's counter, the loan of its key and its id lie in its filter's row's own words,
    /// and the filter it gets holds back what it sends while nothing on a session with no peer
    /// matches. Turned red by a `declare_filtered` that answers the caller's key rather than the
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
        let Filtered { filter, declared } = declare_filtered(
            pico,
            FilterPlane::Subscribers,
            "demo/filtered",
            None,
            wz_session_core::locality::Locality::Remote,
            None,
            wz_session_core::link_restriction::EntityLinks::ANY,
            None,
            None,
            None,
        )
        .unwrap_or_else(|code| panic!("a session with room declares the key, not {code}"));
        let loan = declared.loan;
        // SAFETY: the engine lent the key in the record's words, which stand until the filter is
        // retracted below.
        let keyexpr = unsafe { wz_session_core::session_tables::KeyLoan::lent_text(loan) };
        assert_eq!(keyexpr, "demo/filtered");
        assert_ne!(
            declared.own.id, 0,
            "the wire names the key's own declaration"
        );
        assert_eq!(
            filter.key_loan(pico.engine),
            Some(loan),
            "the loan lies in the filter's row"
        );
        let lent = loan.as_ptr().cast::<crate::abi::z_loaned_keyexpr_t>();
        // SAFETY: the words hold the loan written at the declaration, standing until the retract.
        unsafe {
            assert_eq!(crate::keyexpr::keyexpr_str(lent), Some("demo/filtered"));
            assert_eq!((*lent)._start, keyexpr.as_ptr(), "the record's text");
        }
        let facts = filter
            .facts(pico.engine)
            .expect("the filter's row keeps facts");
        // SAFETY: as the loan's: written at the declaration.
        let [eid] = unsafe { facts.as_ptr().read() };
        assert_eq!(eid, declared.entity, "the row keeps the entity's id");
        assert!(
            filter.active(pico.engine),
            "nothing matches on a session with no peer"
        );
        #[cfg(feature = "unstable-api")]
        {
            let next = wz_capi_port::SessionApi::next_entity_id(
                crate::session::EngineHold::as_ref(pico.engine),
            )
            .expect("the session has ids left");
            assert!(next > declared.entity, "the entity's id was taken first");
        }
        filter.retract(pico.engine);
        // SAFETY: the session is live and owned here, and given up by this call.
        unsafe { z_session_drop(z_session_move(&mut session)) };
    }
}
