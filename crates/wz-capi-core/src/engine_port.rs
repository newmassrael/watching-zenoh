// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! This engine as the port's [`SessionApi`]: every operation is the face registry's own, so
//! an ABI that holds `Arc<dyn SessionApi>` gets exactly what it got by naming
//! [`SharedSession`] (`docs/capi-pico-on-coop-engine.md`, step 2).

use std::any::Any;

use wz_capi_port::{
    BatchStep, CalledFromReadTask, FanoutError, FilterId, FilterPlane, FilteredPut, FilteredWrite,
    MatchId, MatchingSink, PeerIdentity, ReadTaskStartRefused, Refusal, SessionClosed,
    SessionDrive, WireKey,
};
use wz_capi_port::{Declared, EntityOrder, EntityRow, OrderKind};
use wz_session_core::declare_form::{InterestAsk, RetractionKey};
use wz_session_core::link_restriction::LinkRestriction;
use wz_session_core::locality::Locality;
use wz_session_core::publish_options::{PlainPutParams, PublishOptions};
use wz_session_core::session_tables::KeyexprRef;
use wz_session_core::session_zid::SessionZid;

use std::sync::Arc;

use crate::drive::SessionState;
use crate::faces::SharedSession;

/// This registry as the port's engine, made HERE and handed out.
///
/// Turning an `Arc<SharedSession>` into an `Arc<dyn SessionApi>` instantiates the trait
/// object's vtable, and with it the registry's whole drop glue, in the crate where the turning
/// happens. Done in an ABI crate, that is a second copy of code this crate already holds:
/// measured on the pico client build, 27 KB of text, every byte of it a duplicate of a function
/// already linked (the registry's maps, dropped twice over). So an ABI asks for the engine and
/// never coerces the registry itself.
///
/// Both are `#[inline(never)]`, and that is what makes the rule hold: a function this small is
/// inlined across crates by default, and inlined into the ABI it builds the vtable there again.
impl SharedSession {
    /// This registry as the engine an ABI keeps.
    #[inline(never)]
    pub fn as_engine(self: &Arc<Self>) -> Arc<wz_capi_port::PortEngine> {
        self.clone()
    }

    /// This registry as the engine an ABI borrows for one call.
    #[inline(never)]
    pub fn engine_ref(&self) -> &wz_capi_port::PortEngine {
        self
    }
}

/// The session a C handle holds, as the port's [`SessionDrive`]. This engine drives itself on a
/// thread of its own, so pico's single-threaded calls find the work already done and answer as
/// for a live session: the one-directional divergence `docs/capi-pico-on-coop-engine.md`
/// describes, which the cooperative engine removes.
impl SessionDrive for SessionState {
    fn zid(&self) -> [u8; 16] {
        wz_capi_port::SessionApi::zid(self.shared.engine_ref())
    }

    fn close(&self) {
        SessionState::close(self)
    }

    fn is_closed(&self) -> bool {
        SessionState::is_closed(self)
    }

    fn start_read_task(&self) -> Result<(), ReadTaskStartRefused> {
        // This engine's read task is a gate on its own runtime and takes no thread to start.
        SessionState::start_read_task(self).map_err(ReadTaskStartRefused::from)
    }

    fn stop_read_task(&self) -> Result<(), CalledFromReadTask> {
        SessionState::stop_read_task(self)
    }

    fn read_task_is_running(&self) -> bool {
        SessionState::read_task_is_running(self)
    }

    fn read(&self, _single: bool) -> Result<(), SessionClosed> {
        // This engine reads continuously on its own runtime: a call processes nothing, so
        // there is no per-call read for `single` to bound.
        self.live()
    }

    fn send_keep_alive(&self) -> Result<(), SessionClosed> {
        self.live()
    }

    fn spin_once(&self) -> bool {
        // pico answers `false` only for a closed session or an idle task queue; this engine
        // has no queue to be empty.
        !SessionState::is_closed(self)
    }

    fn as_any(&self) -> &dyn Any {
        self
    }
}

/// The session a C handle holds on this engine: the session as the port's [`SessionDrive`], and
/// the engine its entities keep. The engine is reached through trait objects, so it is this drive
/// that hands the engine out, and not the port's trait, which a build of one engine reaches by the
/// engine's own type.
///
/// It reads as the session's drive ([`Deref`](core::ops::Deref)): the handle closes, steps and
/// asks the session through it.
pub struct CoreDrive {
    session: Box<dyn SessionDrive>,
    engine: Arc<wz_capi_port::PortEngine>,
}

impl CoreDrive {
    /// The engine the session's entities keep.
    pub fn engine(&self) -> Arc<wz_capi_port::PortEngine> {
        self.engine.clone()
    }

    /// The engine, borrowed for the length of one call.
    pub fn engine_ref(&self) -> &wz_capi_port::PortEngine {
        &*self.engine
    }

    /// The session's own hold of the engine, borrowed for the length of one call: a caller that
    /// keeps the engine clones it where it keeps it, and one that only reaches it counts nothing.
    pub fn engine_hold(&self) -> &Arc<wz_capi_port::PortEngine> {
        &self.engine
    }
}

impl core::ops::Deref for CoreDrive {
    type Target = dyn SessionDrive;

    fn deref(&self) -> &Self::Target {
        &*self.session
    }
}

impl SessionState {
    /// This session as the drive a C handle holds, made HERE (out of line) for the reason
    /// [`SharedSession::as_engine`] is: a trait object made in an ABI crate brings the session's
    /// drop glue there a second time. The ABI then frees the session through the drive's vtable
    /// (pico `z_session_drop`), whose drop is this crate's; a `Box<SessionState>` dropped in the
    /// ABI crate measured 35 KB of duplicate text on the pico client build.
    #[inline(never)]
    pub fn into_drive(self) -> CoreDrive {
        let engine = self.shared.as_engine();
        CoreDrive {
            session: Box::new(self),
            engine,
        }
    }

    /// What a single-threaded entry point answers: done, for a live session.
    fn live(&self) -> Result<(), SessionClosed> {
        if SessionState::is_closed(self) {
            Err(SessionClosed)
        } else {
            Ok(())
        }
    }
}

impl wz_capi_port::KeyHolds for SharedSession {
    fn release_keyexpr(&self, row: wz_session_core::session_tables::KeyexprHandle) {
        SharedSession::release_keyexpr(self, row)
    }

    fn retain_keyexpr(
        &self,
        row: wz_session_core::session_tables::KeyexprHandle,
    ) -> Result<(), wz_capi_port::HoldRefused> {
        SharedSession::retain_keyexpr(self, row)
    }

    fn declared_prefix(
        &self,
        row: wz_session_core::session_tables::KeyexprHandle,
        key: &str,
    ) -> Option<(wz_session_core::wire_id::ExprId, usize)> {
        SharedSession::declared_prefix(self, row, key)
    }
}

impl wz_capi_port::Tickers for SharedSession {
    #[cfg(feature = "advanced")]
    fn start_ticker(
        &self,
        period_ms: u64,
        tick: wz_capi_port::Tick,
    ) -> Result<wz_capi_port::TickerId, Refusal> {
        self.declared(|| Some(SharedSession::start_ticker(self, period_ms, tick)))
    }

    #[cfg(feature = "advanced")]
    fn stop_ticker(&self, id: wz_capi_port::TickerId) {
        SharedSession::stop_ticker(self, id);
    }
}

/// The registry's faces as the record of its port's watches reads them: its own watch, and its
/// faces with each joined group's members, as the port lists them.
impl wz_capi_port::face_record::FaceFeed for SharedSession {
    fn feed_faces(&self, sink: wz_session_core::face::FaceEventSink) {
        SharedSession::watch_faces(self, sink);
    }

    fn standing_faces(&self) -> Vec<wz_session_core::face::FaceSnapshot> {
        wz_capi_port::SessionApi::face_snapshots(self)
    }
}

/// The one value of a C ABI's the session keeps for its life ([`wz_capi_port::SessionApi::keep_abi_value`]):
/// a block of the heap of the value's layout, and the drop the ABI handed with it, run once as the
/// session goes, after its other fields, the record of its faces' watchers among them.
pub(crate) struct AbiValue(std::sync::Mutex<Option<KeptValue>>);

/// A value an ABI kept: its block, its layout and its drop.
struct KeptValue {
    place: core::ptr::NonNull<u8>,
    layout: core::alloc::Layout,
    drop: unsafe fn(core::ptr::NonNull<u8>),
}

// SAFETY: the block is the session's, reached from any thread under the lock and by the ABI that
// kept it, whose value `keep_abi_value`'s contract says any thread reaches.
unsafe impl Send for KeptValue {}

impl AbiValue {
    /// None kept yet.
    pub(crate) fn new() -> Self {
        Self(std::sync::Mutex::new(None))
    }

    /// The value kept, under its lock.
    fn held(&self) -> std::sync::MutexGuard<'_, Option<KeptValue>> {
        self.0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Keep a value of `layout` dropped by `drop`: a block of the heap for it, once; none for a
    /// value of no bytes, a second value, or a heap that refuses the block.
    fn keep(
        &self,
        layout: core::alloc::Layout,
        drop: unsafe fn(core::ptr::NonNull<u8>),
    ) -> Option<core::ptr::NonNull<u8>> {
        let mut held = self.held();
        if held.is_some() || layout.size() == 0 {
            return None;
        }
        // SAFETY: the layout's size is not zero.
        let place = core::ptr::NonNull::new(unsafe { std::alloc::alloc(layout) })?;
        *held = Some(KeptValue {
            place,
            layout,
            drop,
        });
        Some(place)
    }

    /// Where the value kept lies, none before it was kept.
    fn kept(&self) -> Option<core::ptr::NonNull<u8>> {
        self.held().as_ref().map(|kept| kept.place)
    }
}

impl Drop for AbiValue {
    fn drop(&mut self) {
        let Some(KeptValue {
            place,
            layout,
            drop,
        }) = self.held().take()
        else {
            return;
        };
        // SAFETY: the ABI wrote a value in the block when it kept it, which this drop is the one
        // of, and the block is given back once, after it; nothing reaches the value once the
        // session went.
        unsafe {
            drop(place);
            std::alloc::dealloc(place.as_ptr(), layout);
        }
    }
}

// Whether this thread is inside a callback of the session: the one mark its callbacks run under.
impl wz_capi_port::EngineDeliveries for SharedSession {
    fn delivers_here(&self) -> bool {
        wz_capi_port::EngineDeliveries::delivers_here(&self.deliveries())
    }
}

impl wz_capi_port::SessionApi for SharedSession {
    // The registry numbers its links (`faces::link_slot_of_face`) and honours a set on every
    // operation that states one, so none of the link-set operations refuses.
    type Callbacks = wz_capi_port::PortCallbacks;

    fn declare_entity_on_wire(
        &self,
        keyexpr: &str,
        wire: WireKey,
        retraction: Option<RetractionKey>,
        order: EntityOrder,
    ) -> Result<Declared<EntityRow>, Refusal> {
        wz_capi_port::SessionApi::declare_entity_on_link_set(
            self,
            keyexpr,
            wire,
            LinkRestriction::Any,
            retraction,
            order,
        )
    }

    fn declare_entity_on_link_set(
        &self,
        keyexpr: &str,
        wire: WireKey,
        links: LinkRestriction,
        retraction: Option<RetractionKey>,
        order: EntityOrder,
    ) -> Result<Declared<EntityRow>, Refusal> {
        match order.into_kind() {
            OrderKind::Subscriber {
                allowed_origin,
                sink,
            } => {
                #[cfg(feature = "advanced")]
                let sink = self.router().subscriber_sink(sink);
                let (sink, release) = crate::faces::face_sink(sink, self.deliveries());
                let declared = self.declared_on_wire(wire, |wire| {
                    SharedSession::declare_subscriber_on_links(
                        self,
                        keyexpr.to_owned(),
                        wire,
                        allowed_origin,
                        links,
                        retraction,
                        sink,
                    )
                })?;
                self.keep_sink_release(declared.id, release);
                Ok(declared.by_id())
            }
            #[cfg(feature = "queryable")]
            // The runtime keeps no rows for history caches: a cache's queryable is any queryable.
            OrderKind::Queryable {
                history: _,
                complete,
                allowed_origin,
                sink,
            } => self
                .declared_on_wire(wire, |wire| {
                    self.declare_port_queryable_on_links(
                        keyexpr.to_owned(),
                        wire,
                        complete,
                        allowed_origin,
                        links,
                        retraction,
                        sink,
                    )
                })
                .map(Declared::by_id),
            // The runtime's token names in its retraction the key it was declared on, which is the
            // key `retraction` names: so whether it names one is all it needs. No door lends a
            // token's key.
            #[cfg(feature = "liveliness")]
            OrderKind::Token => self
                .declared_on_wire(wire, |wire| {
                    SharedSession::declare_liveliness_token_on_links(
                        self,
                        keyexpr.to_owned(),
                        wire,
                        crate::runtime::session::LivelinessOptions::new()
                            .with_retraction_naming_the_key(retraction.is_some()),
                        links,
                    )
                })
                .map(|id| Declared {
                    id: EntityRow::by_id(id),
                    key: wz_capi_port::KeyView::ABSENT,
                }),
            #[cfg(feature = "liveliness")]
            OrderKind::LivelinessSubscriber { history, sink } => {
                // `#[non_exhaustive]`: built from its default and narrowed.
                let mut options = crate::runtime::session::LivelinessSubscriberOptions::default();
                options.history = history;
                #[cfg(feature = "advanced")]
                let sink = self.router().liveliness_sink(sink);
                let (sink, release) = crate::faces::face_liveliness_sink(sink, self.deliveries());
                let declared = self.declared_on_wire(wire, |wire| {
                    SharedSession::declare_liveliness_subscriber_on_links(
                        self,
                        keyexpr.to_owned(),
                        wire,
                        options,
                        links,
                        sink,
                    )
                })?;
                self.keep_sink_release(declared.id, release);
                Ok(declared.by_id())
            }
            // A kind this build keeps no entry of, which another crate of the build turned on in the
            // port (a router node hosts every kind): what the order handed goes with the refusal.
            _ => Err(Refusal::NotBuilt),
        }
    }

    fn declare_matching_listener(
        &self,
        plane: FilterPlane,
        keyexpr: &str,
        sink: MatchingSink,
        count_local: bool,
    ) -> Result<MatchId, Refusal> {
        Ok(SharedSession::declare_plane_matching_listener(
            self,
            plane,
            keyexpr.to_owned(),
            sink,
            count_local,
        ))
    }

    fn declare_matching_listener_in(
        &self,
        plane: FilterPlane,
        keyexpr: &str,
        sink: MatchingSink,
        locality: Locality,
    ) -> Result<MatchId, Refusal> {
        Ok(SharedSession::declare_matching_listener_in(
            self,
            plane,
            keyexpr.to_owned(),
            sink,
            locality,
        ))
    }

    fn matching_status(
        &self,
        plane: FilterPlane,
        keyexpr: &str,
        locality: Locality,
    ) -> Option<bool> {
        Some(SharedSession::matching_verdict(
            self, plane, keyexpr, locality,
        ))
    }

    fn declare_filter_matching_listener(
        &self,
        filter: FilterId,
        sink: MatchingSink,
    ) -> Result<EntityRow, Refusal> {
        SharedSession::declare_filter_matching_listener(self, filter, sink)
            .map(EntityRow::of_matching)
    }

    fn undeclare_matching_listener(&self, id: MatchId) {
        SharedSession::undeclare_matching_listener(self, id)
    }

    fn declare_write_filter(
        &self,
        plane: FilterPlane,
        keyexpr: &str,
        wire: &WireKey,
        ask: Option<InterestAsk<'_>>,
        destination: Locality,
        schema: Option<&[u8]>,
    ) -> Result<wz_capi_port::Declared<FilterId>, Refusal> {
        // A closed session declares nothing: a filter on it would hold every write back for good.
        if SharedSession::is_closed(self) {
            return Err(Refusal::Closed);
        }
        let declared = SharedSession::declare_write_filter(
            self,
            plane,
            keyexpr.to_owned(),
            wire,
            ask,
            destination,
        )?;
        // Stated before the filter's id is handed out, so nothing reads the entry without it.
        SharedSession::keep_write_filter_schema(self, declared.id, schema);
        Ok(declared)
    }

    // The entry's box holds the words, which stay where they are while the entries move.
    fn filter_key_loan(
        &self,
        id: FilterId,
    ) -> Option<core::ptr::NonNull<[usize; wz_session_core::session_tables::KEY_LOAN_WORDS]>> {
        SharedSession::filter_key_loan(self, id)
    }

    // As `filter_key_loan`.
    fn filter_facts(
        &self,
        id: FilterId,
    ) -> Option<core::ptr::NonNull<[usize; wz_session_core::session_tables::FILTER_FACTS_WORDS]>>
    {
        SharedSession::filter_facts(self, id)
    }

    // The entry's boxed bytes stay where they are while the entries move.
    fn filter_schema(&self, id: FilterId) -> Option<wz_capi_port::BytesView> {
        SharedSession::filter_schema(self, id)
    }

    fn write_filter_active(&self, id: FilterId) -> bool {
        SharedSession::write_filter_active(self, id)
    }

    fn write_filter_holds_back(&self, id: FilterId) -> bool {
        SharedSession::write_filter_holds_back(self, id)
    }

    fn write_filter_links(&self, id: FilterId) -> Option<wz_capi_port::FilterLinks> {
        SharedSession::write_filter_links(self, id)
    }

    fn write_filter_link_set(&self, id: FilterId) -> Option<LinkRestriction> {
        SharedSession::write_filter_link_set(self, id)
    }

    fn undeclare_write_filter(&self, id: FilterId) {
        SharedSession::undeclare_write_filter(self, id)
    }

    // A publisher's set, which each write of it that states none of its own is sent on
    // (`SharedSession::publish_through_filter`); the policy is its door's to apply.
    fn limit_write_filter_links(
        &self,
        filter: FilterId,
        links: LinkRestriction,
    ) -> Result<(), Refusal> {
        if !links.is_restricted() || SharedSession::limit_write_filter_links(self, filter, links) {
            Ok(())
        } else {
            Err(Refusal::Closed)
        }
    }

    fn keep_write_filter_plain(
        &self,
        filter: FilterId,
        plain: Option<(PlainPutParams, KeyexprRef)>,
    ) {
        SharedSession::keep_write_filter_plain(
            self,
            filter,
            plain.map(|(params, key)| (params, key.id)),
        )
    }

    fn is_closed(&self) -> bool {
        SharedSession::is_closed(self)
    }

    fn next_entity_id(&self) -> Option<wz_session_core::wire_id::EntityId> {
        SharedSession::next_entity_id(self)
    }

    // Read off the entry the id names, whose text stays where it is while the entry does.
    fn entity_key(&self, row: EntityRow) -> wz_capi_port::KeyView {
        row.as_id().map_or(wz_capi_port::KeyView::ABSENT, |id| {
            SharedSession::entity_key(self, id)
        })
    }

    // Each entry of the registry keeps the words in a box of its own, found by the entity's id.
    fn entity_key_loan(
        &self,
        row: EntityRow,
    ) -> Option<core::ptr::NonNull<[usize; wz_session_core::session_tables::KEY_LOAN_WORDS]>> {
        SharedSession::entity_key_loan(self, row.as_id()?)
    }

    // The registry names its entities by their ids, which the rows it answers are. An entity no
    // list holds is one a close let go of, on a closed session.
    fn undeclare_entity(&self, row: EntityRow) -> wz_capi_port::Retraction {
        if let Some(listener) = row.as_matching() {
            let held = SharedSession::retract_matching_listener(self, listener, true);
            return wz_capi_port::Retraction::found(held, || SharedSession::is_closed(self));
        }
        #[cfg(any(
            feature = "remote-declaration-watch",
            feature = "declarations-synced-event"
        ))]
        if let Some(watch) = row.as_decl_watch() {
            let held = SharedSession::undeclare_decl_watch(self, watch, true);
            return wz_capi_port::Retraction::found(held, || SharedSession::is_closed(self));
        }
        let held = row
            .as_id()
            .is_some_and(|id| SharedSession::undeclare_entity(self, id));
        // A subscriber's column goes with its row.
        #[cfg(feature = "advanced")]
        crate::column::detach(core::ptr::from_ref(self).cast(), row);
        wz_capi_port::Retraction::found(held, || SharedSession::is_closed(self))
    }

    fn undeclare_entity_detached(&self, row: EntityRow) {
        if let Some(listener) = row.as_matching() {
            SharedSession::retract_matching_listener(self, listener, false);
            return;
        }
        #[cfg(any(
            feature = "remote-declaration-watch",
            feature = "declarations-synced-event"
        ))]
        if let Some(watch) = row.as_decl_watch() {
            SharedSession::undeclare_decl_watch(self, watch, false);
            return;
        }
        if let Some(id) = row.as_id() {
            SharedSession::undeclare_entity_detached(self, id);
        }
        #[cfg(feature = "advanced")]
        crate::column::detach(core::ptr::from_ref(self).cast(), row);
    }

    // The let-go a column's place owes runs where its last holder lets it go, a job's task or a
    // walk the undeclaration did not join: waited for here. Every other let-go of this engine is
    // joined by the undeclaration that makes it.
    fn join_let_gos(&self) {
        #[cfg(feature = "advanced")]
        crate::column::join_detached(core::ptr::from_ref(self).cast(), self);
    }

    // The registry names its entities by their ids, which the rows it answers are.
    fn entity_link_set(&self, row: EntityRow) -> Option<LinkRestriction> {
        SharedSession::entity_link_set(self, row.as_id()?)
    }

    #[cfg(feature = "liveliness")]
    fn token_state(&self, row: EntityRow) -> Option<wz_capi_port::TokenState> {
        SharedSession::token_state(self, row.as_id()?)
    }

    fn publish_on_wire_all(
        &self,
        keyexpr: &str,
        wire: &WireKey,
        payload: &[u8],
        opts: &PublishOptions,
    ) -> Result<usize, FanoutError> {
        SharedSession::publish_on_wire_all(self, keyexpr, wire, payload, opts)
    }

    fn put_plain_declared(
        &self,
        keyexpr: &str,
        mapping_id: wz_session_core::wire_id::ExprId,
        payload: &[u8],
        params: &PlainPutParams,
    ) -> Option<Result<usize, FanoutError>> {
        SharedSession::put_plain_declared(self, keyexpr, mapping_id, payload, params)
    }

    #[cfg(feature = "transport-shm")]
    fn has_shm_peer(&self) -> bool {
        SharedSession::has_shm_peer(self)
    }

    #[cfg(feature = "transport-shm")]
    fn publish_shm_on_wire_all(
        &self,
        keyexpr: &str,
        wire: &WireKey,
        payload: wz_session_core::extshm::ShmSendHandle,
        opts: &PublishOptions,
    ) -> Result<usize, FanoutError> {
        SharedSession::publish_shm_handle_on_wire_all(self, keyexpr, wire, payload, opts)
    }

    fn put_plain_filtered(
        &self,
        filter: FilterId,
        payload: &[u8],
        params: &PlainPutParams,
    ) -> FilteredPut {
        // This engine names a plain put's key on each face from that face's own record of the
        // session's declarations, which it keys by id: the filter's entry keeps the id its entity's
        // writes name the whole key by.
        SharedSession::put_plain_filtered(self, filter, payload, params)
    }

    fn publish_filtered(
        &self,
        filter: FilterId,
        payload: &[u8],
        write: FilteredWrite<'_>,
    ) -> FilteredPut {
        // A bare write rides as the plain way the session's filter entry keeps, which its send
        // reads where it decides how it waits.
        match write {
            // A link that names keys its own way is sent a bare write the general way.
            #[cfg(feature = "shared-key-ids")]
            FilteredWrite::Bare(_) if SharedSession::names_keys_by_link(self) => {
                if SharedSession::write_filter_holds_back(self, filter) {
                    FilteredPut::Suppressed
                } else {
                    FilteredPut::NotPlain
                }
            }
            FilteredWrite::Bare(_) => SharedSession::put_kept_plain(self, filter, payload),
            // On the key the filter's entry keeps, named as it names it, to the links the session's
            // `write-filter-scope` sends it to.
            FilteredWrite::Options(opts) => {
                SharedSession::publish_through_filter(self, filter, payload, opts)
            }
        }
    }

    fn has_transport(&self) -> bool {
        !self.face_set().is_empty() || !SharedSession::listen_locators(self).is_empty()
    }

    fn batch_all(&self, step: BatchStep) -> usize {
        match step {
            BatchStep::Start => SharedSession::batch_start_all(self),
            BatchStep::Flush => SharedSession::batch_flush_all(self),
            BatchStep::Stop => SharedSession::batch_stop_all(self),
        }
    }

    // A query by the registry's fan; the liveliness tokens by one leg per connected face, as the
    // snapshot get always fanned. Each leg names the key as its face's link names it in the ask's
    // `wire` form.
    #[cfg(feature = "query")]
    fn get(
        &self,
        ask: wz_capi_port::GetAsk<'_, '_>,
        token: Option<wz_capi_port::cancellation::TokenRef>,
        callback: wz_capi_port::ReplyCallback,
    ) -> Result<usize, Refusal> {
        self.get_reaching(ask, None, token, callback)
    }

    // Under `write-filter-scope = link` the querier's get is asked only where a peer declared a
    // queryable its filter counts; under the other scopes, and for a filter gone, as `get` is.
    #[cfg(feature = "query")]
    fn get_through_filter(
        &self,
        filter: FilterId,
        ask: wz_capi_port::GetAsk<'_, '_>,
        token: Option<wz_capi_port::cancellation::TokenRef>,
        callback: wz_capi_port::ReplyCallback,
    ) -> Result<usize, Refusal> {
        let reach = SharedSession::filter_reach(self, filter);
        let matching = reach
            .as_ref()
            .map(|(plane, keyexpr)| crate::faces::FilterMatch::of(*plane, keyexpr));
        self.get_reaching(ask, matching, token, callback)
    }

    // The fans the owner's gets were given ([`crate::fan_undo::owned_get`]), cancelled.
    #[cfg(feature = "query")]
    fn cancel_gets_of(&self, owner: wz_capi_port::GetsOwner, wait: bool) {
        crate::fan_undo::cancel_owned(owner, wait, self);
    }

    #[cfg(all(feature = "transport-shm", feature = "query"))]
    fn get_shm_on_wire(
        &self,
        keyexpr: &str,
        _wire: &WireKey,
        opts: &wz_session_core::query_options::QueryOptionsOf<'_>,
        value: wz_session_core::extshm::ShmSendHandle,
        token: Option<wz_capi_port::cancellation::TokenRef>,
        callback: wz_capi_port::ReplyCallback,
    ) -> Result<usize, Refusal> {
        if SharedSession::is_closed(self) {
            return Err(Refusal::Closed);
        }
        // Refused past the session's pending gets, as `get`'s is.
        let place = self.pending_queries.admit().ok_or(Refusal::TableFull)?;
        // Registered on its token, as `get`'s is.
        let token_fan = wz_capi_port::cancellation::fan_on(token, crate::fan_undo::canceller())?;
        let fan = token_fan.as_deref();
        // An owner's get is given a fan of its own, which its owner's undeclaration cancels, as
        // `get`'s is.
        let (own, callback) = crate::fan_undo::owned_get(fan, callback);
        let fan = own.as_deref().or(fan);
        // Each leg keeps its options past the call: the slots the caller lent are copied.
        let opts = &opts.to_owned_options();
        // Each leg holds a count of the get's one callback, as `get`'s does, its fan and its place.
        let callback = Arc::new(crate::pending_gets::PlacedGet {
            callback,
            _fan: token_fan.clone(),
            _place: place,
        });
        // `get`'s fan, each leg asking with the chunk (`QueryLeg::query_shm`): a face that
        // negotiated shared memory is sent its descriptor and every other leg the bytes. A query
        // whose value is a chunk names its key literally, as the registry's own getter does, so
        // `wire` is not used.
        let mut issued = 0;
        self.fan_query(
            opts.allowed_destination,
            crate::faces::QueryReach::of(opts),
            fan,
            |query_leg| {
                let rid = query_leg
                    .query_shm(keyexpr, opts.clone(), &value, self.face_leg(&callback))
                    .ok()
                    .map(|handle| handle.rid());
                issued += usize::from(rid.is_some());
                rid
            },
        );
        Ok(issued)
    }

    // The liveliness tokens on the links of `links`; a query states its links in its options, so
    // one asked with a set here is refused as the provided answer refuses it.
    #[cfg(feature = "liveliness-get")]
    fn get_on_link_set(
        &self,
        ask: wz_capi_port::GetAsk<'_, '_>,
        links: LinkRestriction,
        token: Option<wz_capi_port::cancellation::TokenRef>,
        callback: wz_capi_port::ReplyCallback,
    ) -> Result<usize, Refusal> {
        match ask.of {
            wz_capi_port::GetOf::Tokens { timeout_ms, told } => self.liveliness_get_on_port(
                ask.keyexpr,
                ask.wire,
                (timeout_ms, told),
                links,
                token,
                callback,
            ),
            wz_capi_port::GetOf::Query(_) => {
                wz_capi_port::LinksNotHonoured::unless_unrestricted(links)?;
                wz_capi_port::SessionApi::get(self, ask, token, callback)
            }
        }
    }

    // A reply by the row of a call goes into the responder the face lent the call; one by a kept
    // row holds the keep's value while it runs, so a release from another thread meanwhile sends
    // the Final once the reply has gone out. The runtime's hold answers under the key it keeps
    // itself, so the caller's is not read.
    #[cfg(feature = "queryable")]
    fn answer_query(
        &self,
        row: wz_capi_port::QueryRow,
        _query_key: &str,
        write: &mut dyn FnMut(&mut dyn wz_session_core::query_sink::ReplyOut),
    ) -> Result<(), wz_session_core::query_sink::ReplyError> {
        if SharedSession::is_closed(self) {
            return Ok(());
        }
        let engine = Arc::as_ptr(&self.kept_queries) as usize;
        if wz_capi_port::answering::reply(engine, row, |out| write(out)).is_some() {
            return Ok(());
        }
        let kept = self
            .kept_queries
            .get(row)
            .ok_or(wz_session_core::query_sink::ReplyError::NoQuery)?;
        kept.held.reply(|out| write(out));
        Ok(())
    }

    #[cfg(feature = "queryable")]
    fn keep_query(
        &self,
        row: wz_capi_port::QueryRow,
    ) -> Result<Option<wz_capi_port::QueryRow>, Refusal> {
        if SharedSession::is_closed(self) {
            return Err(Refusal::Closed);
        }
        wz_capi_port::answering::keep(Arc::as_ptr(&self.kept_queries) as usize, row)
    }

    #[cfg(feature = "queryable")]
    fn release_query(&self, row: wz_capi_port::QueryRow) {
        self.kept_queries.release(row);
    }

    // A column of the process's table, walked under its own lock and let go of with the
    // subscriber's callback ([`crate::column`]).
    #[cfg(feature = "advanced")]
    unsafe fn attach_column(
        &self,
        row: EntityRow,
        machine: wz_capi_port::column::Column,
        life: core::ptr::NonNull<wz_capi_port::column::ColumnLife>,
    ) -> Result<(), Refusal> {
        let id = row.as_id().ok_or(Refusal::NotBuilt)?;
        // SAFETY: the caller's.
        let attached = unsafe {
            crate::column::attach(
                core::ptr::from_ref(self).cast(),
                self.deliveries(),
                row,
                machine,
                life,
                |held| SharedSession::keep_until_let_go(self, id, held),
            )
        };
        if attached {
            Ok(())
        } else {
            Err(Refusal::NotBuilt)
        }
    }

    #[cfg(feature = "advanced")]
    fn walk_column(&self, row: EntityRow, entry: wz_capi_port::column::Entry<'_>) {
        crate::column::walk(core::ptr::from_ref(self).cast(), row, entry, || {
            SharedSession::now_ms(self)
        });
    }

    // A block of the heap the session keeps for its life (`AbiValue`).
    unsafe fn keep_abi_value(
        &self,
        layout: core::alloc::Layout,
        drop: unsafe fn(core::ptr::NonNull<u8>),
    ) -> Option<core::ptr::NonNull<u8>> {
        self.abi_value.keep(layout, drop)
    }

    fn abi_value(&self) -> Option<core::ptr::NonNull<u8>> {
        self.abi_value.kept()
    }

    fn session_zid(&self) -> SessionZid {
        SharedSession::session_zid(self)
    }

    fn now_ms(&self) -> u64 {
        SharedSession::now_ms(self)
    }

    /// A peer's key is its place among the faces, in the order of their ids.
    fn next_peer(&self, from: u64) -> Option<(u64, PeerIdentity)> {
        SharedSession::face_sessions(self)
            .into_iter()
            .enumerate()
            .skip(usize::try_from(from).ok()?)
            .find_map(|(at, session)| {
                let actions = session.actions();
                Some((
                    at as u64,
                    PeerIdentity {
                        zid: SessionZid::new(&actions.peer_zid()?).ok()?,
                        whatami: actions.peer_whatami_wire()?,
                    },
                ))
            })
    }

    /// A member's key is its place in the list of every group's members.
    #[cfg(feature = "multicast-transport")]
    fn next_group_member(&self, from: u64) -> Option<(u64, SessionZid)> {
        SharedSession::group_member_zids(self)
            .into_iter()
            .enumerate()
            .skip(usize::try_from(from).ok()?)
            .find_map(|(at, zid)| Some((at as u64, SessionZid::new(&zid).ok()?)))
    }

    #[cfg(feature = "multicast-transport")]
    fn send_join_on_groups(&self) -> Result<usize, Refusal> {
        if SharedSession::is_closed(self) {
            return Err(Refusal::Closed);
        }
        Ok(SharedSession::send_join_on_groups(self))
    }

    fn listen_locators(&self) -> Vec<String> {
        SharedSession::listen_locators(self)
    }

    fn node_timestamp(&self) -> Option<wz_session_core::sample::TimestampHint> {
        SharedSession::node_timestamp(self)
    }

    fn has_router_peer(&self) -> bool {
        SharedSession::has_router_peer(self)
    }

    #[cfg(feature = "shared-key-ids")]
    fn names_keys_by_link(&self) -> bool {
        SharedSession::names_keys_by_link(self)
    }

    #[cfg(feature = "advanced")]
    fn ext_listeners(&self) -> Option<&wz_session_core::ext_listeners::ExtListenerRows> {
        Some(&self.ext_listeners)
    }

    #[cfg(feature = "resource-snapshot")]
    fn message_reading(&self) -> Option<wz_session_core::resource_snapshot::BuildMessageReading> {
        Some(SharedSession::message_reading(self))
    }

    fn face_snapshots(&self) -> Vec<wz_session_core::face::FaceSnapshot> {
        // Each unicast face, then each member of each group the session joined, which pico lists
        // as a multicast transport of its own.
        #[cfg_attr(not(feature = "multicast-transport"), allow(unused_mut))]
        let mut all = SharedSession::face_snapshots(self);
        #[cfg(feature = "multicast-transport")]
        all.extend(self.group_member_snapshots());
        all
    }

    // Each unicast face's row is read off its session's actions where the face keeps them, then
    // each joined group's member's where the group keeps it, in the order `face_snapshots` lists
    // them: no face is snapshotted to read one row.
    fn face_link_at(
        &self,
        at: usize,
    ) -> Option<(
        wz_session_core::face::FaceLinkRow,
        wz_session_core::face::LinkTexts,
    )> {
        let mut names = wz_session_core::face::EndNames::default();
        match SharedSession::unicast_link_at(self, at, &mut names) {
            Ok((_, row)) => Some(wz_session_core::face::LinkTexts::copied(&row, &names)),
            #[cfg(feature = "multicast-transport")]
            Err(rest) => self.group_member_link_at(rest),
            #[cfg(not(feature = "multicast-transport"))]
            Err(_) => None,
        }
    }

    // Each unicast face's facts are read off its session's actions as its row is: the role its
    // establishment noted, both sides of its declarations, and what the link at the row's place
    // among the session's links did not write. A group's member is one by its row.
    #[cfg(feature = "link-facts")]
    fn face_link_facts_at(
        &self,
        at: usize,
    ) -> Option<(
        wz_session_core::face::FaceLinkRow,
        wz_session_core::face::LinkTexts,
        wz_capi_port::LinkFacts,
    )> {
        use wz_capi_port::{LinkFacts, LinkRole};
        use wz_session_core::face::{EndNames, LinkTexts};
        let mut names = EndNames::default();
        match SharedSession::unicast_link_at(self, at, &mut names) {
            Ok((session, row)) => {
                let actions = session.actions();
                let facts = LinkFacts {
                    role: if actions.link_accepted() {
                        LinkRole::Accepted
                    } else {
                        LinkRole::Dialled
                    },
                    declarations_synced: LinkFacts::synced(
                        actions.declarations_synced(),
                        actions.meets_remote_as_peer_hat(),
                        actions.peer_declarations_settled(),
                    ),
                    lost_frames: actions.link_lost_frames_at(row.link),
                    messages_lost_this_life: actions.link_messages_lost_at(row.link),
                };
                let (row, texts) = LinkTexts::copied(&row, &names);
                Some((row, texts, facts))
            }
            #[cfg(feature = "multicast-transport")]
            Err(rest) => self.group_member_link_at(rest).map(|(row, texts)| {
                let facts = LinkFacts::unstated(&row);
                (row, texts, facts)
            }),
            #[cfg(not(feature = "multicast-transport"))]
            Err(_) => None,
        }
    }

    // Every watch of the port is the record's, which watches the registry once: the registry tells
    // a face from the task that changed it, outside its lock, so only the record orders what a
    // history reads against what is told after it.
    fn watch_faces(&self, sink: wz_session_core::face::FaceEventSink) -> Result<u64, Refusal> {
        if SharedSession::is_closed(self) {
            return Err(Refusal::Closed);
        }
        Ok(self.face_record.watch_faces(self, sink))
    }

    fn watch_face_rows(&self, sink: wz_session_core::face::FaceRowSink) -> Result<u64, Refusal> {
        if SharedSession::is_closed(self) {
            return Err(Refusal::Closed);
        }
        Ok(self.face_record.watch_face_rows(self, sink))
    }

    fn unwatch_faces(&self, id: u64) -> bool {
        self.face_record.unwatch(id)
    }

    fn begin_face_history(&self, register: &mut dyn FnMut(u64)) {
        self.face_record.begin_history(self, register);
    }

    fn announced_face_link_at(
        &self,
        at: usize,
    ) -> Option<(
        wz_session_core::face::FaceLinkRow,
        wz_session_core::face::LinkTexts,
    )> {
        self.face_record.announced_face_link_at(at)
    }

    fn end_face_history(&self) {
        self.face_record.end_history();
    }

    // The registry watches its faces' peers in a build with either capability that reads the
    // watch; without them the provided refusal stands, and the build carries none of the watch.
    #[cfg(any(
        feature = "remote-declaration-watch",
        feature = "declarations-synced-event"
    ))]
    fn declare_decl_watch(
        &self,
        plane: wz_session_core::decl_watch::DeclPlane,
        key: wz_session_core::decl_watch::DeclWatchKey<'_>,
        sink: wz_capi_port::DeclWatchSink,
    ) -> Result<EntityRow, Refusal> {
        SharedSession::declare_decl_watch(self, plane, key, sink).map(EntityRow::of_decl_watch)
    }

    fn linkstate_regions(&self) -> Vec<(String, String)> {
        SharedSession::linkstate_regions(self)
    }

    // The entry is the one the id its box keeps names.
    unsafe fn key_of_loan(
        &self,
        words: core::ptr::NonNull<[usize; wz_session_core::session_tables::KEY_LOAN_WORDS]>,
    ) -> wz_capi_port::KeyView {
        // SAFETY: the caller's.
        unsafe { SharedSession::key_of_loan(self, words) }
    }

    fn longest_key(&self) -> wz_session_core::limit_binding::Quota {
        self.session_limits().max_keyexpr_bytes()
    }

    fn acquire_keyexpr(&self, keyexpr: &str) -> Result<wz_capi_port::KeyHold, Refusal> {
        self.declared(|| SharedSession::acquire_keyexpr(self, keyexpr.to_owned()))
    }

    // A closed session admits: what follows refuses its declaration as it refuses any.
    fn admit_declared(
        &self,
        keyexpr: &str,
        kind: wz_session_core::key_gate::EntityKind,
    ) -> Result<(), Refusal> {
        if self.is_closed() {
            return Ok(());
        }
        SharedSession::admit_declared(self, keyexpr, kind).map_err(Refusal::from)
    }

    fn acquire_keyexpr_on(
        &self,
        keyexpr: &str,
        links: LinkRestriction,
    ) -> Result<wz_capi_port::KeyHold, Refusal> {
        self.declared(|| SharedSession::acquire_keyexpr_on(self, keyexpr.to_owned(), links))
    }
}

impl SharedSession {
    /// The body of the port's `get` and `get_through_filter`: the get `ask` names, a query asked
    /// of the faces and groups `matching` leaves (a querier's under `write-filter-scope = link`),
    /// or of every one for `None`.
    #[cfg(feature = "query")]
    fn get_reaching(
        &self,
        ask: wz_capi_port::GetAsk<'_, '_>,
        matching: Option<crate::faces::FilterMatch<'_>>,
        token: Option<wz_capi_port::cancellation::TokenRef>,
        callback: wz_capi_port::ReplyCallback,
    ) -> Result<usize, Refusal> {
        let wz_capi_port::GetAsk { keyexpr, wire, of } = ask;
        let opts = match of {
            wz_capi_port::GetOf::Query(opts) => opts,
            #[cfg(feature = "liveliness-get")]
            wz_capi_port::GetOf::Tokens { timeout_ms, told } => {
                return self.liveliness_get_on_port(
                    keyexpr,
                    wire,
                    (timeout_ms, told),
                    LinkRestriction::Any,
                    token,
                    callback,
                );
            }
            #[cfg(not(feature = "liveliness-get"))]
            wz_capi_port::GetOf::Tokens { .. } => return Err(Refusal::NotBuilt),
        };
        // A closed session asks nothing; one that is open but reaches nobody issues no leg.
        if SharedSession::is_closed(self) {
            return Err(Refusal::Closed);
        }
        // A get past the session's pending gets is refused before anything is asked, its
        // callback let go of here (`crate::pending_gets`).
        let place = self.pending_queries.admit().ok_or(Refusal::TableFull)?;
        // A get its callback names a token of is registered on it before any leg is asked.
        let token_fan = wz_capi_port::cancellation::fan_on(token, crate::fan_undo::canceller())?;
        let fan = token_fan.as_deref();
        // An owner's get is given a fan of its own, which its owner's undeclaration cancels.
        let (own, callback) = crate::fan_undo::owned_get(fan, callback);
        let fan = own.as_deref().or(fan);
        // Counted until it is let go of, so the close joins a call or an end of it on any thread.
        let callback = self.live_gets.counted(callback);
        // Each leg keeps its options past the call: the slots the caller lent are copied.
        let opts = &opts.to_owned_options();
        // The registry's fan: one leg per face (and group), and the local plane where the
        // options admit it, each a query of its own holding a count of the get's one callback,
        // as does this issue until it returns, so the callback goes with the last of them and
        // stands while the fan is read. A leg whose issue fails (a face mid-teardown, an alias the
        // face was never told) drops its count with its rolled-back pending entry, so it cannot
        // hold the get open; it is not counted. The get's place goes with the callback.
        let callback = Arc::new(crate::pending_gets::PlacedGet {
            callback,
            _fan: token_fan.clone(),
            _place: place,
        });
        let mut issued = 0;
        self.fan_query(
            opts.allowed_destination,
            crate::faces::QueryReach {
                matching,
                ..crate::faces::QueryReach::of(opts)
            },
            fan,
            |query_leg| {
                let rid = query_leg
                    .query_on_wire(keyexpr, wire, opts.clone(), self.face_leg(&callback))
                    .ok()
                    .map(|handle| handle.rid());
                issued += usize::from(rid.is_some());
                rid
            },
        );
        Ok(issued)
    }

    /// A declaration the registry makes, as the port answers it: refused on a closed session,
    /// which declares nothing (`made` is not run, so the sink it holds is let go of), and
    /// refused for want of an id when the registry made none, which on a registry whose tables
    /// grow is the one way it refuses.
    fn declared<T>(&self, made: impl FnOnce() -> Option<T>) -> Result<T, Refusal> {
        if self.is_closed() {
            return Err(Refusal::Closed);
        }
        made().ok_or(Refusal::NoEntityId)
    }

    /// [`Self::declared`] for a declaration on `wire`, which `made` is handed: a closed session,
    /// which runs nothing, lets the key go; the registry holds the declarations it names for as
    /// long as it records the entry, and answers its own refusal (no entity id left, or a
    /// declaration the key names with no room for one more holder).
    fn declared_on_wire<T>(
        &self,
        wire: WireKey,
        made: impl FnOnce(WireKey) -> Result<T, Refusal>,
    ) -> Result<T, Refusal> {
        if self.is_closed() {
            return Err(Refusal::Closed);
        }
        made(wire)
    }

    /// The registry's walk of a liveliness get, as the port answers it: refused on a closed session,
    /// which asks nothing, and the number of legs issued on an open one, each holding a count of the
    /// get's one `callback`, as this walk does until it returns.
    #[cfg(feature = "liveliness-get")]
    fn liveliness_get_on_port(
        &self,
        keyexpr: &str,
        wire: &WireKey,
        (timeout_ms, told): (u32, wz_session_core::reply_sink::DeadlineTold),
        links: LinkRestriction,
        token: Option<wz_capi_port::cancellation::TokenRef>,
        callback: wz_capi_port::ReplyCallback,
    ) -> Result<usize, Refusal> {
        if self.is_closed() {
            return Err(Refusal::Closed);
        }
        // As a query's: refused past the session's pending snapshots, and joined by the close.
        let place = self
            .pending_liveliness_gets
            .admit()
            .ok_or(Refusal::TableFull)?;
        // Registered on the token its callback names, as a query's is.
        let token_fan = wz_capi_port::cancellation::fan_on(token, crate::fan_undo::canceller())?;
        let fan = token_fan.as_deref();
        let callback = Arc::new(crate::pending_gets::PlacedGet {
            callback: self.live_gets.counted(callback),
            _fan: token_fan.clone(),
            _place: place,
        });
        let mut leg = || self.face_leg(&callback);
        let opts = crate::runtime::session::LivelinessGetOptions::default()
            .with_timeout_ms(timeout_ms)
            .with_deadline_told(told);
        Ok(self.liveliness_get_on_links(keyexpr, wire, opts, links, fan, &mut leg))
    }
}

/// What a query of one face's queryable is kept through: the face's session, on which a query kept
/// answers, and the node's latch, which says whether its session is closed. A query kept is kept
/// in the registry's slab ([`SharedSession`]'s `kept_queries`), held weakly: the slab is the
/// session's, and a face's queryable outlives no session.
#[cfg(feature = "queryable")]
struct FaceHolder {
    face: wz_runtime_tokio::session::TokioQueryHolder,
    closed: Arc<std::sync::atomic::AtomicBool>,
    kept: std::sync::Weak<wz_session_core::held_slab::HeldSlab<FaceKept>>,
}

/// What the registry keeps of a query a program keeps past its handler: the runtime's hold of it,
/// which answers on the face the query came in on and owes its Final until dropped. The program's
/// copy keeps the query's key and parameters itself.
#[cfg(feature = "queryable")]
pub(crate) struct FaceKept {
    held: wz_runtime_tokio::session::TokioHeldQuery,
}

#[cfg(feature = "queryable")]
impl FaceHolder {
    /// Keep the query `view` describes, which a call of the face's queryable was handed, in the
    /// registry's slab: the row the keep answers. Refused with [`Refusal::Closed`] once the
    /// session is closed or gone.
    fn keep_query(
        &self,
        view: &wz_session_core::query_sink::QueryRef<'_>,
    ) -> Result<Option<wz_capi_port::QueryRow>, Refusal> {
        if self.closed.load(std::sync::atomic::Ordering::SeqCst) {
            return Err(Refusal::Closed);
        }
        let kept = self.kept.upgrade().ok_or(Refusal::Closed)?;
        kept.keep(
            view.rid,
            FaceKept {
                // A queryable of the node's shared half is held on the face the query arrived
                // on, which the row's registration does not name.
                held: match wz_runtime_tokio::session::TokioQueryHolder::arrived() {
                    Some(arrived) => arrived.hold_query(view),
                    None => self.face.hold_query(view),
                },
            },
        )
        .map(Some)
        .map_err(|_full| Refusal::TableFull)
    }
}

#[cfg(feature = "queryable")]
impl SharedSession {
    /// The queryable the port declares ([`wz_capi_port::SessionApi::declare_entity_on_link_set`]), limited
    /// to the links of `links` (policy `entity-link-restriction`, see
    /// [`Self::declare_queryable_on_links`]).
    #[allow(clippy::too_many_arguments)]
    fn declare_port_queryable_on_links(
        &self,
        keyexpr: String,
        wire: WireKey,
        complete: bool,
        allowed_origin: Locality,
        links: LinkRestriction,
        retraction: Option<RetractionKey>,
        sink: wz_capi_port::QueryableSink,
    ) -> Result<wz_capi_port::Declared<wz_capi_port::QblId>, Refusal> {
        // The registry mints a callback per face with the face's own session; each calls the one
        // sink the port was handed with the row of the call, its replies by that row written into
        // the face's responder and its keeps held on that session, beside the node's closed latch.
        let closed = self.closed_latch();
        let kept = Arc::downgrade(&self.kept_queries);
        let engine = std::sync::Weak::as_ptr(&kept) as usize;
        let deliveries = self.deliveries();
        let sink = Arc::new(sink);
        self.declare_queryable_on_links(
            keyexpr,
            wire,
            complete,
            allowed_origin,
            links,
            retraction,
            Arc::new(
                move |face: &wz_runtime_tokio::session::TokioQueryHolder, queryable| {
                    let holder = FaceHolder {
                        face: face.clone(),
                        closed: closed.clone(),
                        kept: kept.clone(),
                    };
                    let sink = Arc::clone(&sink);
                    Box::new(
                    move |query: &wz_session_core::query_sink::QueryRef<'_>,
                          out: &mut dyn wz_session_core::query_sink::ReplyOut| {
                        let keep = |view: &wz_session_core::query_sink::QueryRef<'_>| {
                            holder.keep_query(view)
                        };
                        deliveries.within(|| {
                            wz_capi_port::answering::answering(engine, query, out, &keep, |row| {
                                sink.call(query, row, queryable);
                            });
                        });
                    },
                ) as Box<_>
                },
            ),
        )
    }
}
