// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A router node as the port's [`SessionApi`].
//!
//! What a C ABI declares through an engine (a subscriber, a queryable, a liveliness token, a get,
//! a periodic job) is what the node's data plane already does for the program that holds it
//! ([`RouterState`]); this is the same operations in the port's vocabulary, so that what is
//! written over the port (the advanced subscriber's host, the first) runs on a node as it does on
//! the registry of faces.
//!
//! A node names every key whole on the wire, so the operations that exist to hold a key as an alias
//! (a declared key, a write filter that sends by it) have nothing to hold here: the declared keys
//! are none and a write is not held back. The batch windows are zenoh-pico's and a node opens
//! none.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::time::{Duration, Instant};

use wz_capi_port::cancellation::{TokenLink, TokenRef};
use wz_capi_port::{
    BatchStep, EntityOrder, EntityRow, FanoutError, FilterId, FilterPlane, FilteredPut,
    FilteredWrite, LivelinessSink, MatchId, MatchingSink, OrderKind, PeerIdentity, QblId, QueryRow,
    QueryableSink, Refusal, ReplyCallback, StatementNotHonoured, SubId, SubscriberSink, Tick,
    TickerId, TokenId, WireKey,
};
use wz_host_sync::ThreadRole;
use wz_runtime_tokio::router_forward::MatchPlane;
use wz_session_core::declare_form::{InterestAsk, RetractionKey};
use wz_session_core::face::{FaceEventSink, FaceLinkRow, FaceRowSink, FaceSnapshot, LinkTexts};
use wz_session_core::held_slab::HeldSlab;
use wz_session_core::locality::Locality;
use wz_session_core::publish_options::{PlainPutParams, PublishOptions};
use wz_session_core::query_parts::QueryAsk;
use wz_session_core::session_tables::KEY_LOAN_WORDS;
use wz_session_core::session_zid::SessionZid;
use wz_session_core::wire_id::{next_u32_id, u32_id_taken, EntityId};

use super::{RouterKept, RouterState};
use crate::deliveries::Deliveries;
use crate::faces::{Released, SinkRelease};
use wz_platform::caller_span::CallerSpan;

/// A job that runs `tick` every period on a thread of its own, until `tick` answers `false` or this
/// is dropped. Dropping tells the thread, which ends at its next wake and is not waited for: the
/// tick may be what drops it.
pub struct PeriodicJob {
    stop: Arc<(Mutex<bool>, Condvar)>,
}

impl PeriodicJob {
    /// Start the job; `None` when the thread could not be made. The first run is one period after
    /// the call, and each next one a period after the previous run ended.
    pub fn start(period: Duration, tick: Arc<dyn Fn() -> bool + Send + Sync>) -> Option<Self> {
        let stop = Arc::new((Mutex::new(false), Condvar::new()));
        let waiting = Arc::clone(&stop);
        // Each tick runs in the span current where the job is started.
        let starter = CallerSpan::current();
        static PERIODIC: ThreadRole = ThreadRole::new("zext-timer");
        PERIODIC
            .builder()
            .spawn(move || {
                let (flag, wake) = &*waiting;
                loop {
                    let guard = flag.lock().unwrap_or_else(PoisonError::into_inner);
                    let (guard, _) = wake
                        .wait_timeout_while(guard, period, |stopped| !*stopped)
                        .unwrap_or_else(PoisonError::into_inner);
                    if *guard {
                        return;
                    }
                    drop(guard);
                    if !starter.in_scope(&*tick) {
                        return;
                    }
                }
            })
            .ok()?;
        Some(Self { stop })
    }
}

impl Drop for PeriodicJob {
    fn drop(&mut self) {
        let (flag, wake) = &*self.stop;
        *flag.lock().unwrap_or_else(PoisonError::into_inner) = true;
        wake.notify_all();
    }
}

/// What a subscription the engine holds is, in the one id space the port gives subscribers and
/// liveliness subscribers together.
enum Held {
    /// A subscriber hosted on the node's data plane under its own id, with what tells when its
    /// callback has been let go of.
    Plain(SinkRelease),
    /// A liveliness subscriber of the node's own face, by its id there, with what tells when its
    /// callback has been let go of.
    Liveliness(u64, SinkRelease),
}

/// A subscription of the program's: what the node holds for it, and the key it was declared on,
/// which the program is lent back ([`wz_capi_port::SessionApi::declare_entity_on_wire`]). The key is a buffer of
/// its own, so it stays where it is when the map moves the entry.
struct Subscribed {
    held: Held,
    key: Box<str>,
    /// The words the ABI keeps beside the subscription
    /// ([`KeyLoan`](wz_session_core::session_tables::KeyLoan)), in a box of their own so they stay
    /// where they are while the map's entries move.
    loan: Box<wz_session_core::session_tables::KeyLoan>,
}

/// A queryable of the program's, which the node's data plane holds under its own id: the key it
/// was declared on, which the program is lent back
/// ([`wz_capi_port::SessionApi::declare_entity_on_wire`]). The key is a buffer of its own, so it
/// stays where it is when the map moves the entry.
struct Hosted {
    key: Box<str>,
    /// See [`Subscribed::loan`].
    loan: Box<wz_session_core::session_tables::KeyLoan>,
}

/// What the node keeps to be an engine: the clock, the ids, the subscriptions and the periodic
/// jobs it holds for the program.
pub(super) struct EngineState {
    epoch: Instant,
    /// The entity ids the program's declarations take, from 1: `u32`, upstream's `EntityId`, and
    /// refused once spent rather than wrapped ([`Self::entity_id`]). The one count of the node's
    /// entities: the data plane holds what it hosts for the program under the same id, as
    /// upstream's runtime numbers every entity from one counter
    /// (`zenoh/src/net/runtime/mod.rs` @ `self.next_id.fetch_add(1, Ordering::SeqCst)`).
    next_entity_id: AtomicU64,
    /// The ids of what the node holds for the program and never names to a peer: its periodic
    /// jobs. A space of their own, so they are not refused when the entity ids are spent.
    next_local_id: AtomicU64,
    /// The ids of the program's write filters, which the node names to no peer: a space of their
    /// own, of the 32 bits a [`FilterId`] holds, an id still held passed over as it comes round.
    next_filter_id: AtomicU32,
    subscriptions: Mutex<HashMap<SubId, Subscribed>>,
    /// The node's record of each write filter of the program's ([`FilterRecord`]), which a
    /// publisher or a querier is lent its key from ([`wz_capi_port::SessionApi::declare_write_filter`]).
    filters: Mutex<HashMap<FilterId, FilterRecord>>,
    /// The program's queryables, by the entity id each was declared under, which the node's data
    /// plane holds it under too and hands it with each query.
    queryables: Mutex<HashMap<QblId, Hosted>>,
    /// The program's liveliness tokens, by the entity id each was declared under, which the node's
    /// data plane holds it under too.
    tokens: Mutex<std::collections::HashSet<TokenId>>,
    /// The program's periodic jobs, each a thread of its own and the hold it runs the job through,
    /// which a stop waits on ([`wz_session_core::held_tick::HeldTick`]).
    jobs: Mutex<HashMap<u64, (PeriodicJob, Arc<crate::held_job::HeldJob>)>>,
    /// The node's faces as the program's watchers were last told them, and the one teller of their
    /// changes, which a history of them is read from ([`wz_capi_port::face_record`]).
    face_record: Arc<wz_capi_port::face_record::FaceRecord>,
    /// The queries the program keeps past the handlers of the node's queryables, each under the
    /// row its keep answers ([`wz_capi_port::SessionApi::keep_query`]).
    kept: Arc<HeldSlab<RouterKept>>,
    /// The deliveries of the node's own session: every callback the node calls for the program
    /// runs as one, so an undeclare made inside one does not wait for a call it may be under.
    deliveries: Deliveries,
}

/// A write filter of the program's as the node keeps it: the key it was declared on, which its
/// publisher or querier is lent (a buffer of its own, so it stays where it is when the map moves
/// the record), what it counts, and the matching listeners declared on it, which go with it.
struct FilterRecord {
    key: LentText,
    /// The declaration a write of the filter's entity names the whole key by, `0` for the
    /// literal, as the declaring ABI made it.
    mapping_id: wz_session_core::wire_id::ExprId,
    plane: FilterPlane,
    /// Whose declarations it counts ([`crate::faces::filter_counts`]).
    counted: Locality,
    listeners: Vec<MatchId>,
    /// The words the ABI keeps of the filter's entity, a loan of its key and its facts, in a box
    /// that stays where it is while the record moves.
    words: Box<wz_capi_port::FilterWords>,
    /// The schema the filter's entity was declared with, as given.
    schema: Option<Box<[u8]>>,
}

/// A key's text, owned in a buffer of its own that a loan of it reads by address. A `Box` moved
/// with its record would claim its bytes as its alone again and leave the loan's pointer behind;
/// the buffer is held by a pointer, which a move copies and claims nothing by.
struct LentText(core::ptr::NonNull<str>);

impl LentText {
    fn new(text: &str) -> Self {
        Self(core::ptr::NonNull::from(Box::leak(Box::<str>::from(text))))
    }

    fn text(&self) -> &str {
        // SAFETY: the buffer is this value's own until it drops, and nothing writes it.
        unsafe { self.0.as_ref() }
    }
}

impl Drop for LentText {
    fn drop(&mut self) {
        // SAFETY: the buffer was leaked from a `Box` by `new`, and is let go of once, here.
        drop(unsafe { Box::from_raw(self.0.as_ptr()) });
    }
}

// SAFETY: the value owns its buffer as a `Box<str>` would, and lends it only to be read.
unsafe impl Send for LentText {}
// SAFETY: as above: a shared value reads its buffer and nothing else.
unsafe impl Sync for LentText {}

impl EngineState {
    pub(super) fn new() -> Self {
        Self {
            epoch: Instant::now(),
            next_entity_id: AtomicU64::new(1),
            next_local_id: AtomicU64::new(1),
            next_filter_id: AtomicU32::new(1),
            subscriptions: Mutex::new(HashMap::new()),
            filters: Mutex::new(HashMap::new()),
            queryables: Mutex::new(HashMap::new()),
            tokens: Mutex::new(std::collections::HashSet::new()),
            jobs: Mutex::new(HashMap::new()),
            face_record: Arc::new(wz_capi_port::face_record::FaceRecord::new()),
            kept: Arc::new(HeldSlab::new()),
            deliveries: Deliveries::new(),
        }
    }

    /// The node's kept queries, as a holder of its queryables keeps them: weakly, the slab being
    /// the node's.
    pub(super) fn kept_queries(&self) -> std::sync::Weak<HeldSlab<RouterKept>> {
        Arc::downgrade(&self.kept)
    }

    /// The next entity id, or `None` once every `u32` one has been handed out.
    fn entity_id(&self) -> Option<EntityId> {
        u32_id_taken(self.next_entity_id.try_update(
            Ordering::Relaxed,
            Ordering::Relaxed,
            next_u32_id,
        ))
    }

    fn local_id(&self) -> u64 {
        self.next_local_id.fetch_add(1, Ordering::Relaxed)
    }

    /// A write filter on `keyexpr` counting what `plane` names, of whom `counted` says: its id,
    /// and the record kept of it. The node holds no write back, so the
    /// record is all there is of the filter.
    fn filter_declared(
        &self,
        keyexpr: &str,
        mapping_id: wz_session_core::wire_id::ExprId,
        plane: FilterPlane,
        counted: Locality,
        schema: Option<&[u8]>,
    ) -> wz_capi_port::Declared<FilterId> {
        // Named whole, as the node names every key: the text its record keeps, at one address
        // until the filter is undeclared.
        let key = LentText::new(keyexpr);
        let words = Box::new(wz_capi_port::FilterWords::new());
        // SAFETY: the words are new, lent to no one; the text is the record's own buffer, which
        // stays where it is when the map moves the record and goes with it.
        unsafe { words.key_loan().lend(key.text(), None) };
        let mut filters = self.filters.lock().unwrap_or_else(PoisonError::into_inner);
        // The next id no record holds, `0` passed over: the 32 bits come round only after as many
        // filters, and the records held are fewer than the ids.
        let id = loop {
            let id = self.next_filter_id.fetch_add(1, Ordering::Relaxed);
            if id != 0 && !filters.contains_key(&id) {
                break id;
            }
        };
        filters.insert(
            id,
            FilterRecord {
                key,
                mapping_id,
                plane,
                counted,
                listeners: Vec::new(),
                words,
                schema: schema.map(Box::from),
            },
        );
        wz_capi_port::Declared { id }
    }

    /// The key a write of filter `id`'s entity is published on and how the wire names it, as the
    /// record keeps them; `None` when no filter is `id`.
    fn filter_wire(&self, id: FilterId) -> Option<(String, WireKey)> {
        let filters = self.filters.lock().unwrap_or_else(PoisonError::into_inner);
        let record = filters.get(&id)?;
        let wire = if record.mapping_id == 0 {
            WireKey::literal()
        } else {
            WireKey::aliased_tail(record.mapping_id, 0)
        };
        Some((record.key.text().to_string(), wire))
    }

    /// What filter `id` counts, on which key and of whom; `None` when no filter is `id`.
    fn filter_facts(&self, id: FilterId) -> Option<(FilterPlane, String, Locality)> {
        let filters = self.filters.lock().unwrap_or_else(PoisonError::into_inner);
        let record = filters.get(&id)?;
        Some((record.plane, record.key.text().to_string(), record.counted))
    }

    /// Put the matching listener `listener` on filter `id`'s record, which retires it with the
    /// filter: `false`, holding nothing, when no filter is `id` any more.
    fn filter_holds_listener(&self, id: FilterId, listener: MatchId) -> bool {
        let mut filters = self.filters.lock().unwrap_or_else(PoisonError::into_inner);
        let Some(record) = filters.get_mut(&id) else {
            return false;
        };
        record.listeners.push(listener);
        true
    }

    /// Take the matching listener `listener` off the record of the filter it is on, if any:
    /// whether one held it.
    fn listener_retracted(&self, listener: MatchId) -> bool {
        let mut filters = self.filters.lock().unwrap_or_else(PoisonError::into_inner);
        let mut held = false;
        for record in filters.values_mut() {
            let before = record.listeners.len();
            record.listeners.retain(|&on| on != listener);
            held |= record.listeners.len() != before;
        }
        held
    }

    /// Filter `id` undeclared: its record goes, the key with it, and is answered with the
    /// listeners on it, for the caller to retire with no lock held.
    /// What `read` reads off filter `id`'s record, under the records' lock; `None` when no filter
    /// is `id`.
    fn filter_record<T>(&self, id: FilterId, read: impl FnOnce(&FilterRecord) -> T) -> Option<T> {
        let filters = self.filters.lock().unwrap_or_else(PoisonError::into_inner);
        filters.get(&id).map(read)
    }

    fn filter_retracted(&self, id: FilterId) -> Option<FilterRecord> {
        self.filters
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(&id)
    }
}

impl RouterState {
    /// This node as the engine an ABI keeps. Made here and handed out, as the registry's is
    /// ([`SharedSession::as_engine`](crate::faces::SharedSession::as_engine)): turning an
    /// `Arc<RouterState>` into an `Arc<dyn SessionApi>` in an ABI crate would instantiate the
    /// vtable's drop glue there a second time.
    #[inline(never)]
    pub fn as_engine(self: &Arc<Self>) -> Arc<wz_capi_port::PortEngine> {
        self.clone()
    }
}

fn plane_of(plane: FilterPlane) -> MatchPlane {
    match plane {
        FilterPlane::Subscribers => MatchPlane::Subscribers,
        FilterPlane::Queryables { complete_required } => {
            MatchPlane::Queryables { complete_required }
        }
    }
}

impl wz_capi_port::KeyHolds for RouterState {
    /// The node holds no declaration: `acquire_keyexpr` refuses every key, so no hold reaches
    /// here and there is nothing to give back.
    fn release_keyexpr(&self, _row: wz_session_core::session_tables::KeyexprHandle) {}

    // No row is the node's: every key is named whole.
    fn declared_prefix(
        &self,
        _row: wz_session_core::session_tables::KeyexprHandle,
        _key: &str,
    ) -> Option<(wz_session_core::wire_id::ExprId, usize)> {
        None
    }
}

impl wz_capi_port::Tickers for RouterState {
    fn start_ticker(&self, period_ms: u64, tick: Tick) -> Result<TickerId, Refusal> {
        // At least a millisecond, so that a job cannot make the node spin. A job runs on a thread
        // of its own, so a host with no thread left to give holds no more of them.
        let held = crate::held_job::HeldJob::of(tick);
        let runs = Arc::clone(&held);
        let job = PeriodicJob::start(
            Duration::from_millis(period_ms.max(1)),
            Arc::new(move || runs.run()),
        )
        .ok_or(Refusal::TableFull)?;
        let id = self.engine.local_id();
        self.engine
            .jobs
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(id, (job, held));
        Ok(id)
    }

    fn stop_ticker(&self, id: TickerId) {
        // Stopped outside the lock: the job's run may be what called in, and a run in flight on
        // another thread is waited for.
        let job = self
            .engine
            .jobs
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(&id);
        if let Some((job, held)) = job {
            held.stop(wz_capi_port::EngineDeliveries::delivers_here(
                &self.engine.deliveries,
            ));
            drop(job);
        }
    }
}

impl RouterState {
    /// End the matching watch `id`, returning once its handler is let go of, unless this thread
    /// delivers for the node now, where the handler may be the caller's own frame and is let go
    /// of once that call returns.
    fn end_matching_watch(&self, id: MatchId) {
        let wait = !wz_capi_port::EngineDeliveries::delivers_here(&self.engine.deliveries);
        self.unwatch_matching_then(id, wait);
    }
}

/// The node's faces as the record of its port's watches reads them: the forwarder's watch, and
/// its faces.
impl wz_capi_port::face_record::FaceFeed for RouterState {
    fn feed_faces(&self, sink: FaceEventSink) {
        self.forwarder.watch_faces(sink);
    }

    fn standing_faces(&self) -> Vec<FaceSnapshot> {
        self.forwarder.face_snapshots()
    }
}

// Whether this thread is inside a callback of the node's session: the one mark its callbacks run
// under.
impl wz_capi_port::EngineDeliveries for RouterState {
    fn delivers_here(&self) -> bool {
        wz_capi_port::EngineDeliveries::delivers_here(&self.engine.deliveries)
    }
}

impl wz_capi_port::SessionApi for RouterState {
    type Callbacks = wz_capi_port::PortCallbacks;

    // A node names every key whole, so neither the key's wire name nor its retraction is read.
    fn declare_entity_on_wire(
        &self,
        keyexpr: &str,
        _wire: WireKey,
        _retraction: Option<RetractionKey>,
        order: EntityOrder,
    ) -> Result<wz_capi_port::Declared<EntityRow>, Refusal> {
        match order.into_kind() {
            OrderKind::Subscriber {
                allowed_origin,
                sink,
            } => self.declare_subscription(keyexpr, allowed_origin, sink),
            // The router keeps no rows for history caches: a cache's queryable is any queryable.
            OrderKind::Queryable {
                history: _,
                complete,
                allowed_origin,
                sink,
            } => self.declare_hosted_queryable(keyexpr, complete, allowed_origin, sink),
            OrderKind::Token => self.declare_hosted_token(keyexpr),
            OrderKind::LivelinessSubscriber { history, sink } => {
                self.declare_liveliness_subscription(keyexpr, history, sink)
            }
            // The node states every kind the port has (`router-node`); one the port gains later is
            // refused until the node hosts it, its callback let go of with the refusal.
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
        // The node's own entities count only where its snapshot has its own put or get reach
        // them, as a session's do.
        let origin = if count_local && crate::faces::counts_own(self.session_policy(), plane) {
            Locality::Any
        } else {
            Locality::Remote
        };
        let deliveries = self.engine.deliveries;
        Ok(self.watch_matching(
            plane_of(plane),
            keyexpr,
            origin,
            Box::new(move |matching| deliveries.within(|| sink.call(matching))),
        ))
    }

    fn declare_matching_listener_in(
        &self,
        plane: FilterPlane,
        keyexpr: &str,
        sink: MatchingSink,
        locality: Locality,
    ) -> Result<MatchId, Refusal> {
        let deliveries = self.engine.deliveries;
        Ok(self.watch_matching(
            plane_of(plane),
            keyexpr,
            locality,
            Box::new(move |matching| deliveries.within(|| sink.call(matching))),
        ))
    }

    fn matching_status(
        &self,
        plane: FilterPlane,
        keyexpr: &str,
        locality: Locality,
    ) -> Option<bool> {
        Some(RouterState::matching_status(
            self,
            plane_of(plane),
            keyexpr,
            locality,
        ))
    }

    fn declare_filter_matching_listener(
        &self,
        filter: FilterId,
        sink: MatchingSink,
    ) -> Result<EntityRow, Refusal> {
        // What the filter's record counts, on its key, as a listener of the key would; the record
        // then holds it, and retires it with the filter, as zenoh-pico's filter takes its
        // callbacks with it.
        let (plane, key, counted) = self.engine.filter_facts(filter).ok_or(Refusal::Closed)?;
        let id = wz_capi_port::SessionApi::declare_matching_listener_in(
            self, plane, &key, sink, counted,
        )?;
        if !self.engine.filter_holds_listener(filter, id) {
            // The filter went meanwhile: the listener goes too.
            self.end_matching_watch(id);
            return Err(Refusal::Closed);
        }
        Ok(EntityRow::of_matching(id))
    }

    fn undeclare_matching_listener(&self, id: MatchId) {
        self.engine.listener_retracted(id);
        self.end_matching_watch(id);
    }

    fn declare_write_filter(
        &self,
        plane: FilterPlane,
        keyexpr: &str,
        wire: &WireKey,
        _ask: Option<InterestAsk<'_>>,
        destination: Locality,
        schema: Option<&[u8]>,
    ) -> Result<wz_capi_port::Declared<FilterId>, Refusal> {
        // A node holds no write back: the router forwards by what the faces declared, and asks
        // nothing, so the filter takes no entity id. It keeps the key, which its entity is lent,
        // what it counts, which its matching listeners read, and its entity's schema. The node's
        // own entities count only where its snapshot has its own put or get reach them.
        let counted = crate::faces::filter_counts(
            destination.allows_local() && crate::faces::counts_own(self.session_policy(), plane),
            destination.allows_remote(),
        );
        Ok(self
            .engine
            .filter_declared(keyexpr, wire.mapping_id, plane, counted, schema))
    }

    // The record's box holds the words, which stay where they are while the record moves.
    fn filter_key_loan(&self, id: FilterId) -> Option<core::ptr::NonNull<[usize; KEY_LOAN_WORDS]>> {
        self.engine.filter_record(id, |record| record.words.loan())
    }

    // As `filter_key_loan`.
    fn filter_facts(
        &self,
        id: FilterId,
    ) -> Option<core::ptr::NonNull<[u32; wz_session_core::session_tables::FILTER_FACTS_WORDS]>>
    {
        self.engine.filter_record(id, |record| record.words.facts())
    }

    // The record's boxed bytes stay where they are while the record moves.
    fn filter_schema(&self, id: FilterId) -> Option<wz_capi_port::BytesView> {
        self.engine
            .filter_record(id, |record| {
                record.schema.as_deref().map(wz_capi_port::BytesView::of)
            })
            .flatten()
    }

    fn write_filter_active(&self, _id: FilterId) -> bool {
        false
    }

    fn write_filter_holds_back(&self, _id: FilterId) -> bool {
        false
    }

    fn undeclare_write_filter(&self, id: FilterId) {
        if let Some(record) = self.engine.filter_retracted(id) {
            for listener in record.listeners {
                self.end_matching_watch(listener);
            }
        }
    }

    // The node keeps no plain form: every write goes its general publish.
    fn keep_write_filter_plain(
        &self,
        _filter: FilterId,
        _plain: Option<(
            wz_session_core::publish_options::QosLevels,
            wz_session_core::session_tables::KeyexprRef,
        )>,
    ) {
    }

    fn is_closed(&self) -> bool {
        RouterState::is_closed(self)
    }

    fn next_entity_id(&self) -> Option<EntityId> {
        self.engine.entity_id()
    }

    // A subscription's and a queryable's words lie in their entries' boxes; no door lends a
    // token's key, so a token keeps none.
    fn entity_key_loan(
        &self,
        row: EntityRow,
    ) -> Option<core::ptr::NonNull<[usize; KEY_LOAN_WORDS]>> {
        let id = row.as_id()?;
        if let Some(found) = self
            .engine
            .subscriptions
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(&id)
        {
            return Some(found.loan.words());
        }
        self.engine
            .queryables
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(&id)
            .map(|found| found.loan.words())
    }

    // Returns once a subscriber's callback has been let go of after its last call, unless this
    // thread delivers for the node now (`SinkRelease::wait`). An entity no map holds is one a
    // close let go of, on a closed node.
    fn undeclare_entity(&self, row: EntityRow) -> wz_capi_port::Retraction {
        // A listener on a filter is named as an entity is, and retracted off its filter's record.
        if let Some(listener) = row.as_matching() {
            let held = self.engine.listener_retracted(listener);
            self.end_matching_watch(listener);
            return wz_capi_port::Retraction::found(held, || RouterState::is_closed(self));
        }
        let retracted = self.retract_entity(row);
        let held = retracted.is_some();
        if let Some(Some((release, key))) = retracted {
            release.wait();
            // The key the program was lent goes once the subscription is let go of.
            drop(key);
        }
        // A subscriber's column goes with its row.
        #[cfg(feature = "advanced")]
        crate::column::detach(core::ptr::from_ref(self).cast(), row);
        wz_capi_port::Retraction::found(held, || RouterState::is_closed(self))
    }

    // Returns at once: the callback goes with the last call in flight that holds it, and the key
    // the program was lent with the retraction, which ends what the port lent it for.
    fn undeclare_entity_detached(&self, row: EntityRow) {
        if let Some(listener) = row.as_matching() {
            self.engine.listener_retracted(listener);
            self.unwatch_matching_then(listener, false);
            return;
        }
        let _retracted = self.retract_entity(row);
        #[cfg(feature = "advanced")]
        crate::column::detach(core::ptr::from_ref(self).cast(), row);
    }

    // As the registry's: a column's let-go runs where its last holder lets it go.
    fn join_let_gos(&self) {
        #[cfg(feature = "advanced")]
        crate::column::join_detached(core::ptr::from_ref(self).cast(), self);
    }

    fn publish_on_wire_all(
        &self,
        keyexpr: &str,
        _wire: &WireKey,
        payload: &[u8],
        opts: &PublishOptions,
    ) -> Result<usize, FanoutError> {
        // The router writes to its faces by its own tables: it numbers no link, offers no frame
        // without waiting and reserves none, so a publish that states a set of links, a retry or
        // the all-or-none form is refused by name, before anything is sent.
        StatementNotHonoured::of_publish(opts)?;
        self.forwarder
            .publish_with(keyexpr, payload, opts)
            .map(|()| payload.len())
            .map_err(|_| FanoutError::ExceedsCapacity)
    }

    #[cfg(feature = "transport-shm")]
    fn has_shm_peer(&self) -> bool {
        RouterState::has_shm_peer(self)
    }

    #[cfg(feature = "transport-shm")]
    fn publish_shm_on_wire_all(
        &self,
        keyexpr: &str,
        _wire: &WireKey,
        payload: wz_session_core::extshm::ShmSendHandle,
        opts: &PublishOptions,
    ) -> Result<usize, FanoutError> {
        StatementNotHonoured::of_publish(opts)?;
        let size = payload.bytes().len();
        self.publish_shm(keyexpr, payload, opts)
            .map(|()| size)
            .map_err(|_| FanoutError::ExceedsCapacity)
    }

    fn put_plain_filtered(
        &self,
        _filter: FilterId,
        _payload: &[u8],
        _params: &PlainPutParams,
    ) -> FilteredPut {
        // The caller takes the general publish, which is the node's.
        FilteredPut::NotPlain
    }

    fn publish_filtered(
        &self,
        filter: FilterId,
        payload: &[u8],
        write: FilteredWrite<'_>,
    ) -> FilteredPut {
        // The node's filters hold nothing back and keep no plain way: a bare write goes the
        // general way by the facts its entity was declared with. A write goes on the key its
        // filter's record keeps, as it names it; a filter gone has no entity to write for.
        let kept;
        let opts = match write {
            FilteredWrite::Options(opts) => opts,
            FilteredWrite::Bare(facts) => {
                kept = facts.options(wz_session_core::sample::SampleKind::Put, &|| {
                    // SAFETY: the record keeps the schema while the filter stands, which it does
                    // while its entity writes through it, as this write does.
                    wz_capi_port::SessionApi::filter_schema(self, filter)
                        .map(|view| unsafe { view.bytes() })
                });
                &kept
            }
        };
        match self.engine.filter_wire(filter) {
            Some((keyexpr, wire)) => {
                FilteredPut::Sent(self.publish_on_wire_all(&keyexpr, &wire, payload, opts))
            }
            None => FilteredPut::Suppressed,
        }
    }

    fn batch_all(&self, _step: BatchStep) -> usize {
        0
    }

    // A query by one leg of the node's own face, the liveliness tokens by another, on every link:
    // the node reads no set of links, which it refuses by name as the provided answer does, and no
    // querier's filter, which leaves every link the get may use. A key the door read must be asked
    // in its canon form is written first, and asked as its text.
    fn issue_get(
        &self,
        order: &wz_capi_port::GetOrder<'_>,
        token: Option<TokenRef>,
        callback: ReplyCallback,
    ) -> Result<usize, Refusal> {
        wz_capi_port::LinksNotHonoured::unless_unrestricted(order.links)?;
        if let Some(dialect) = order.canon {
            return wz_capi_port::in_canon_form(order.keyexpr, dialect, |form| {
                wz_capi_port::SessionApi::issue_get(
                    self,
                    &order.in_form(form, &WireKey::literal()),
                    token,
                    callback,
                )
            })
            .unwrap_or(Err(Refusal::KeyTooLong));
        }
        // A closed node asks nothing, as upstream's query on a session whose primitives are gone
        // fails (`zenoh/src/api/session.rs` @ `let primitives = state.primitives()?;`).
        if RouterState::is_closed(self) {
            return Err(Refusal::Closed);
        }
        // The get's fan, registered on its token before any leg is asked, as upstream's session
        // registers a query's cancellation before it sends it, and held by the get's callback,
        // which is all the node keeps of a get.
        let token_fan = wz_capi_port::cancellation::fan_on(token, crate::fan_undo::canceller())?;
        let fan = token_fan.as_deref();
        match order.of {
            wz_capi_port::GetOf::Query(query) => {
                // An owner's get is given a fan of its own, which its owner's undeclaration
                // cancels.
                let (own, callback) = crate::fan_undo::owned_get(fan, query.owner, callback);
                let callback = crate::fan_undo::holding_fan(token_fan.clone(), callback);
                self.query_get(order.keyexpr, query, own.as_deref().or(fan), callback)
            }
            #[cfg(feature = "liveliness-get")]
            wz_capi_port::GetOf::Tokens { .. } => {
                let callback = crate::fan_undo::holding_fan(token_fan.clone(), callback);
                self.tokens_get(order.keyexpr, fan, callback)
            }
            #[cfg(not(feature = "liveliness-get"))]
            wz_capi_port::GetOf::Tokens { .. } => Err(Refusal::NotBuilt),
        }
    }

    // The fans the owner's gets were given ([`crate::fan_undo::owned_get`]), cancelled.
    fn cancel_gets_of(&self, owner: wz_capi_port::GetsOwner, wait: bool) {
        crate::fan_undo::cancel_owned(owner, wait, self);
    }

    #[cfg(feature = "transport-shm")]
    fn get_shm_on_wire(
        &self,
        keyexpr: &str,
        _wire: &WireKey,
        query: &QueryAsk<'_>,
        value: wz_session_core::extshm::ShmSendHandle,
        token: Option<TokenRef>,
        callback: ReplyCallback,
    ) -> Result<usize, Refusal> {
        // Refused on a closed node, and when it states what the router does not read, as a
        // query's `issue_get` is.
        if RouterState::is_closed(self) {
            return Err(Refusal::Closed);
        }
        StatementNotHonoured::of_query(query)?;
        // Registered on its token, and given a fan of its own when it is an owner's, as a query's
        // `get` is.
        let token_fan = wz_capi_port::cancellation::fan_on(token, crate::fan_undo::canceller())?;
        let fan = token_fan.as_deref();
        let (own, callback) = crate::fan_undo::owned_get(fan, query.owner, callback);
        let callback = crate::fan_undo::holding_fan(token_fan.clone(), callback);
        let fan = own.as_deref().or(fan);
        // The node keeps the query past the call, as options: the slots the caller lent are copied.
        let opts = &query.to_owned_options();
        // One leg, as a query's `issue_get`'s, holding a count of the get's callback as it does: the
        // node's own face asks, with the chunk as the value, and the router sends its descriptor
        // to a face that negotiated shared memory and its bytes to any other
        // (`RouterState::get_numbered_shm`).
        let callback = Arc::new(callback);
        let leg = Arc::clone(&callback);
        let deliveries = self.engine.deliveries;
        let id = self
            .get_numbered_shm(
                keyexpr,
                opts,
                value,
                None,
                Box::new(move |view| deliveries.within(|| leg.call(view))),
                Box::new(|| {}),
            )
            // The node fails to ask a query its codec cannot build, or a chunk it cannot send.
            .map_err(|_| Refusal::ExceedsCapacity)?;
        if let Some(fan) = fan {
            let face = Arc::clone(&self.liveliness);
            crate::fan_undo::record(fan, Box::new(move || face.cancel_query(id)));
        }
        Ok(1)
    }

    // A reply by the row of a call goes into the responder the forwarder lent the call; one by a
    // kept row holds the keep's value while it runs, so a release from another thread meanwhile
    // sends the final once the reply has gone out. The forwarder's hold answers under the key it
    // keeps itself, so the caller's is not read.
    fn reply_query(
        &self,
        row: QueryRow,
        _query_key: &str,
        answer: &wz_session_core::query_sink::QueryAnswer<'_>,
        from: wz_session_core::query_sink::ReplyFrom<'_>,
    ) -> Result<(), wz_session_core::query_sink::ReplyError> {
        if RouterState::is_closed(self) {
            return Ok(());
        }
        if let Some(staged) = wz_capi_port::answering::reply(self.answering_id(), row, |out| {
            answer.write_as(from, out)
        }) {
            return staged;
        }
        let kept = self
            .engine
            .kept
            .get(row)
            .ok_or(wz_session_core::query_sink::ReplyError::NoQuery)?;
        let mut staged = Ok(());
        kept.held
            .reply(&mut |out| staged = answer.write_as(from, out));
        staged
    }

    fn keep_query(&self, row: QueryRow) -> Result<Option<QueryRow>, Refusal> {
        if RouterState::is_closed(self) {
            return Err(Refusal::Closed);
        }
        wz_capi_port::answering::keep(self.answering_id(), row)
    }

    fn release_query(&self, row: QueryRow) {
        self.engine.kept.release(row);
    }

    // A column of the process's table, walked under its own lock and let go of with the
    // subscription's callback ([`crate::column`]).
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
                self.engine.deliveries,
                row,
                machine,
                life,
                |held| {
                    self.engine
                        .subscriptions
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner)
                        .get(&id)
                        .is_some_and(|subscribed| match &subscribed.held {
                            Held::Plain(release) => release.keep_until_let_go(held),
                            Held::Liveliness(..) => false,
                        })
                },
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
            wz_capi_port::SessionApi::now_ms(self)
        });
    }

    fn session_zid(&self) -> wz_session_core::session_zid::SessionZid {
        *RouterState::zid(self)
    }

    fn now_ms(&self) -> u64 {
        u64::try_from(self.engine.epoch.elapsed().as_millis()).unwrap_or(u64::MAX)
    }

    /// A peer's key is its place among the node's faces.
    fn next_peer(&self, from: u64) -> Option<(u64, PeerIdentity)> {
        self.forwarder
            .face_snapshots()
            .into_iter()
            .enumerate()
            .skip(usize::try_from(from).ok()?)
            .find_map(|(at, face)| {
                Some((
                    at as u64,
                    PeerIdentity {
                        zid: SessionZid::new(&face.zid).ok()?,
                        whatami: face.whatami,
                    },
                ))
            })
    }

    fn face_snapshots(&self) -> Vec<FaceSnapshot> {
        self.forwarder.face_snapshots()
    }

    fn face_link_at(&self, at: usize) -> Option<(FaceLinkRow, LinkTexts)> {
        self.forwarder.face_link_at(at)
    }

    // Every watch of the port is the record's, which watches the node once: the node tells a face
    // from the thread that released the tables, so only the record orders the changes two threads
    // tell.
    fn watch_faces(&self, sink: FaceEventSink) -> Result<u64, Refusal> {
        if RouterState::is_closed(self) {
            return Err(Refusal::Closed);
        }
        Ok(self.engine.face_record.watch_faces(self, sink))
    }

    fn watch_face_rows(&self, sink: FaceRowSink) -> Result<u64, Refusal> {
        if RouterState::is_closed(self) {
            return Err(Refusal::Closed);
        }
        Ok(self.engine.face_record.watch_face_rows(self, sink))
    }

    fn unwatch_faces(&self, id: u64) -> bool {
        self.engine.face_record.unwatch(id)
    }

    fn listen_locators(&self) -> Vec<String> {
        RouterState::listen_locators(self).to_vec()
    }

    fn has_router_peer(&self) -> bool {
        // 0 is the router's role in its 2-bit wire form.
        self.forwarder
            .face_snapshots()
            .iter()
            .any(|face| face.whatami == 0)
    }

    // The node's router holds no key gate: a closed key set is a session's tables', and a node
    // admits every key its hosted entities are declared on.
    fn admit_declared(
        &self,
        _keyexpr: &str,
        _kind: wz_session_core::key_gate::EntityKind,
    ) -> Result<(), Refusal> {
        Ok(())
    }

    fn longest_key(&self) -> wz_session_core::limit_binding::Quota {
        self.session_limits().max_keyexpr_bytes()
    }

    fn acquire_keyexpr(&self, _keyexpr: &str) -> Result<wz_capi_port::KeyHold, Refusal> {
        // A node names every key whole: there is no alias to hold.
        Err(Refusal::NotBuilt)
    }
}

/// What the forwarder calls for each query of a queryable the node hosts for a program.
type QueryHandler = Box<
    dyn FnMut(
            &wz_session_core::query_sink::QueryRef<'_>,
            &mut dyn wz_session_core::query_sink::ReplyOut,
            EntityId,
        ) + Send,
>;

/// How the node answers the queries of its queryables by row ([`wz_capi_port::answering`]).
impl RouterState {
    /// What the node's answers by row name it by: where its slab of kept queries lies, which a
    /// handler reaches without holding the node.
    fn answering_id(&self) -> usize {
        Arc::as_ptr(&self.engine.kept) as usize
    }

    /// The handler the forwarder calls for each query of a queryable whose callback is `sink`:
    /// the query is handed to it with the row of the call and the id the forwarder hosts the
    /// queryable under, the one the program names it by, and its replies by that row go into the
    /// responder the forwarder lends the handler; a keep by it is held in the node's slab, through
    /// the node held weakly, as the node holds the handler.
    fn answering_handler(
        &self,
        sink: QueryableSink,
    ) -> impl FnMut(
        &wz_session_core::query_sink::QueryRef<'_>,
        &mut dyn wz_session_core::query_sink::ReplyOut,
        EntityId,
    ) + Send
           + 'static {
        let holder = self.node_query_holder();
        let engine = self.answering_id();
        move |query: &wz_session_core::query_sink::QueryRef<'_>,
              out: &mut dyn wz_session_core::query_sink::ReplyOut,
              queryable: EntityId| {
            let keep = |view: &wz_session_core::query_sink::QueryRef<'_>| holder.keep_query(view);
            wz_capi_port::answering::answering(engine, query, out, &keep, |row| {
                sink.call(query, row, queryable);
            });
        }
    }

    /// `Self::answering_handler`, for a host that marks no delivery of its own around the
    /// callbacks the node calls for it.
    pub fn query_handler(&self, sink: QueryableSink) -> QueryHandler {
        Box::new(self.answering_handler(sink))
    }

    /// [`Self::answering_handler`], each call run as one of the node's deliveries, as every
    /// callback the node calls for a program of the port is.
    fn port_query_handler(&self, sink: QueryableSink) -> QueryHandler {
        let mut handler = self.answering_handler(sink);
        let deliveries = self.engine.deliveries;
        Box::new(
            move |query: &wz_session_core::query_sink::QueryRef<'_>,
                  out: &mut dyn wz_session_core::query_sink::ReplyOut,
                  queryable: EntityId| {
                deliveries.within(|| handler(query, out, queryable));
            },
        )
    }
}

/// The two kinds of get of the node, which the port's one get ([`wz_capi_port::SessionApi::issue_get`]) picks by
/// the kind its ask names.
impl RouterState {
    /// A query of the node ([`wz_capi_port::SessionApi::issue_get`]): one leg, the node's own face asking.
    fn query_get(
        &self,
        keyexpr: &str,
        query: &QueryAsk<'_>,
        fan: Option<&TokenLink>,
        callback: ReplyCallback,
    ) -> Result<usize, Refusal> {
        // A get limited to some links or addressed to one node is refused by that statement: the
        // router reads neither, and asking every link would widen it.
        StatementNotHonoured::of_query(query)?;
        // The node keeps the query past the call, as options: the slots the caller lent are copied.
        let opts = &query.to_owned_options();
        // One leg: the node's own face asks, and the router routes the query to the queryables of
        // every face and of the node itself. The leg holds a count of the get's callback, let go
        // when the query ends, and this issue holds one until it returns, so the callback, and
        // the fan its caller keeps with it, stand while the fan is read.
        let callback = Arc::new(callback);
        let leg = Arc::clone(&callback);
        let deliveries = self.engine.deliveries;
        let id = self
            .get_numbered(
                keyexpr,
                opts,
                None,
                Box::new(move |view| deliveries.within(|| leg.call(view))),
                Box::new(|| {}),
            )
            // The one way the node fails to ask: a query its codec cannot build.
            .map_err(|_| Refusal::ExceedsCapacity)?;
        if let Some(fan) = fan {
            let face = Arc::clone(&self.liveliness);
            crate::fan_undo::record(fan, Box::new(move || face.cancel_query(id)));
        }
        Ok(1)
    }

    /// The liveliness tokens alive on `keyexpr` ([`wz_capi_port::SessionApi::issue_get`]).
    #[cfg(feature = "liveliness-get")]
    fn tokens_get(
        &self,
        keyexpr: &str,
        fan: Option<&TokenLink>,
        callback: ReplyCallback,
    ) -> Result<usize, Refusal> {
        // One leg: the node's own face tells the tokens the router's tables hold and the ones the
        // program declared, and then those a router above the node answers, as upstream's peer
        // hat sends its session's current interest to a gateway; a router tells a peer below it
        // no token it was not asked for. The leg ends at that router's end of its answers (or the
        // node's deadline for them), or at once on a node that asks no router: its callback is
        // let go then, with no timeout reply whichever way the get asked its deadline told. A
        // token whose cancel has already started is told nothing, and a cancel ends the leg with
        // what it was told. The key is asked literally, so the ask's wire form, timeout and
        // `told` are not read.
        use super::{FinalHandler, KeyHandler};
        let held: Arc<Mutex<Option<ReplyCallback>>> = Arc::new(Mutex::new(None));
        let told = Arc::clone(&held);
        let ended = Arc::clone(&held);
        let face = Arc::clone(&self.liveliness);
        let deliveries = self.engine.deliveries;
        let on_key: KeyHandler = Box::new(move |key: &str| {
            let held = told.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
            if let Some(callback) = held.as_ref() {
                deliveries.within(|| {
                    callback.call(&wz_session_core::reply_sink::ReplyRef::new(
                        0,
                        key,
                        wz_runtime_tokio::reply_sink::ReplyKind::Put,
                        &[],
                    ));
                });
            }
        });
        let on_final: FinalHandler = Box::new(move || {
            ended
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .take();
        });
        // The get's id is taken before its cancel is recorded, so a cancel at any point names it;
        // one that comes before the get is asked ends nothing, and the leg's callback, not yet
        // held, is not called.
        let id = face.tokens_get_id();
        let cancel_face = Arc::clone(&face);
        // A fan already cancelled issues no leg: the get is over, having asked nobody.
        if fan.is_some_and(|fan| {
            !crate::fan_undo::record(fan, Box::new(move || cancel_face.end_tokens_get(id)))
        }) {
            return Ok(0);
        }
        *held.lock().unwrap_or_else(PoisonError::into_inner) = Some(callback);
        face.get_tokens(id, keyexpr, on_key, on_final);
        Ok(1)
    }
}

/// The program's entities on the node, one body for each kind, which the port's one declaration
/// ([`wz_capi_port::SessionApi::declare_entity_on_wire`]) picks by the kind its order names.
impl RouterState {
    /// How the node walks a side subscription's deliveries through the column its route names.
    #[cfg(feature = "advanced")]
    fn router(&self) -> crate::column::Router {
        /// The node at `engine`'s clock.
        ///
        /// # Safety
        /// `engine` is a node that stands.
        unsafe fn now_of(engine: *const ()) -> u64 {
            // SAFETY: the caller's.
            wz_capi_port::SessionApi::now_ms(unsafe { &*engine.cast::<RouterState>() })
        }
        // SAFETY: the node's clock is read from any thread, and a row's callback is called only
        // while the node that holds the row stands.
        unsafe { crate::column::Router::new(core::ptr::from_ref(self).cast(), now_of) }
    }

    /// A subscriber of the program's, hosted on the node's one data plane.
    fn declare_subscription(
        &self,
        keyexpr: &str,
        allowed_origin: Locality,
        sink: SubscriberSink,
    ) -> Result<wz_capi_port::Declared<EntityRow>, Refusal> {
        // The id first, so a session with none left hosts nothing.
        let id = self.engine.entity_id().ok_or(Refusal::NoEntityId)?;
        let deliveries = self.engine.deliveries;
        #[cfg(feature = "advanced")]
        let sink = self.router().subscriber_sink(sink);
        let (sink, release) = Released::new(sink, deliveries);
        // One callback for the node's one data plane, where a registry mints one for each face.
        self.forwarder.host_subscriber_from(
            id,
            keyexpr,
            allowed_origin,
            Box::new(move |sample: &wz_session_core::sink::SampleRef<'_>| {
                deliveries.within(|| sink.call(sample));
            }),
        );
        // Named whole, as the node names every key: the text its record keeps, a buffer of its own
        // that stays where it is when the map moves the entry.
        let key: Box<str> = keyexpr.into();
        let loan = lent_whole(&key);
        self.engine
            .subscriptions
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(
                id,
                Subscribed {
                    held: Held::Plain(release),
                    key,
                    loan,
                },
            );
        Ok(wz_capi_port::Declared { id }.by_id())
    }

    /// A queryable of the program's, hosted on the node's one data plane.
    fn declare_hosted_queryable(
        &self,
        keyexpr: &str,
        complete: bool,
        allowed_origin: Locality,
        sink: QueryableSink,
    ) -> Result<wz_capi_port::Declared<EntityRow>, Refusal> {
        // The id first, so a session with none left hosts nothing.
        let id = self.engine.entity_id().ok_or(Refusal::NoEntityId)?;
        self.forwarder.host_queryable_from(
            id,
            keyexpr,
            complete,
            allowed_origin,
            self.port_query_handler(sink),
        );
        // Named whole, as the node names every key: the text its record keeps, a buffer of its own
        // that stays where it is when the map moves the entry.
        let key: Box<str> = keyexpr.into();
        let loan = lent_whole(&key);
        self.engine
            .queryables
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(id, Hosted { key, loan });
        Ok(wz_capi_port::Declared { id }.by_id())
    }

    /// A liveliness token of the program's, declared by the node's own face. No door lends a
    /// token's key.
    fn declare_hosted_token(
        &self,
        keyexpr: &str,
    ) -> Result<wz_capi_port::Declared<EntityRow>, Refusal> {
        // The id first, so a session with none left declares nothing.
        let id = self.engine.entity_id().ok_or(Refusal::NoEntityId)?;
        self.declare_token(id, keyexpr);
        self.engine
            .tokens
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(id);
        Ok(wz_capi_port::Declared {
            id: EntityRow::by_id(id),
        })
    }

    /// Retract the entity `row` names, of whichever kind, and hand back, for a subscription, what
    /// tells when its callback has been let go of and the key the program was lent. The node names its entities by their ids, which
    /// the rows it answers are, and hands every kind its id from one count (`entity_id`), so the id
    /// is in one map alone. `None` for a row no map holds.
    fn retract_entity(&self, row: EntityRow) -> Option<Option<(SinkRelease, Box<str>)>> {
        let id = row.as_id()?;
        let gone = self
            .engine
            .subscriptions
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(&id);
        if let Some(Subscribed { held, key, .. }) = gone {
            let release = match held {
                Held::Plain(release) => {
                    self.forwarder.unhost_subscriber(id);
                    release
                }
                Held::Liveliness(face, release) => {
                    self.liveliness.unsubscribe(face);
                    release
                }
            };
            return Some(Some((release, key)));
        }
        let hosted = self
            .engine
            .queryables
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(&id);
        if let Some(Hosted { key, .. }) = hosted {
            self.forwarder.unhost_queryable(id);
            // The key the program was lent goes once the queryable is let go of.
            drop(key);
            return Some(None);
        }
        let held = self
            .engine
            .tokens
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(&id);
        if !held {
            return None;
        }
        self.undeclare_token(id);
        Some(None)
    }

    /// A liveliness subscriber of the program's, of the node's own face.
    fn declare_liveliness_subscription(
        &self,
        keyexpr: &str,
        history: bool,
        sink: LivelinessSink,
    ) -> Result<wz_capi_port::Declared<EntityRow>, Refusal> {
        // The id first, so a session with none left subscribes nothing.
        let id = self.engine.entity_id().ok_or(Refusal::NoEntityId)?;
        let deliveries = self.engine.deliveries;
        #[cfg(feature = "advanced")]
        let sink = self.router().liveliness_sink(sink);
        let (sink, release) = Released::new(sink, deliveries);
        let face = self.liveliness.subscribe(
            keyexpr,
            history,
            Box::new(
                move |sample: wz_session_core::declare::liveliness_sample::LivelinessSample<'_>| {
                    deliveries.within(|| sink.call(sample));
                },
            ),
        );
        // Named whole, as the node names every key: the text its record keeps, a buffer of its own
        // that stays where it is when the map moves the entry.
        let key: Box<str> = keyexpr.into();
        let loan = lent_whole(&key);
        self.engine
            .subscriptions
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(
                id,
                Subscribed {
                    held: Held::Liveliness(face, release),
                    key,
                    loan,
                },
            );
        Ok(wz_capi_port::Declared { id }.by_id())
    }
}

/// The loan of `key`, the text a record of the node keeps in a buffer of its own, named whole as
/// the node names every key.
fn lent_whole(key: &str) -> Box<wz_session_core::session_tables::KeyLoan> {
    let loan = Box::new(wz_session_core::session_tables::KeyLoan::zero());
    // SAFETY: the loan is new, lent to no one; the record keeps the text in a buffer of its own,
    // which stays where it is when the map moves the record and goes with it, beside the loan.
    unsafe { loan.lend(key, None) };
    loan
}

#[cfg(test)]
mod tests {
    use super::*;

    use std::sync::atomic::AtomicUsize;

    /// The node's entity ids are `u32`: it hands out `u32::MAX` and then refuses, and stays
    /// refusing, while the ids of what it never names to a peer go on.
    #[test]
    fn the_node_hands_out_its_last_entity_id_and_then_refuses() {
        let state = EngineState::new();
        assert_eq!(state.entity_id(), Some(1), "the first entity id is 1");
        state
            .next_entity_id
            .store(u64::from(u32::MAX), Ordering::Relaxed);
        assert_eq!(state.entity_id(), Some(u32::MAX));
        assert_eq!(state.entity_id(), None);
        assert_eq!(state.entity_id(), None, "a spent space stays spent");
        let local = state.local_id();
        assert_eq!(
            state.local_id(),
            local + 1,
            "a write filter or a job takes no entity id"
        );
    }

    /// A write filter's record keeps the key it was declared on, which its publisher or querier is
    /// lent named whole: the text lies where the record keeps it, stays there while other filters
    /// come and go, and goes with the filter's undeclaration. Turned red by a record that keeps no
    /// key, lends a copy, moves the text when the map grows, names a declaration, or outlives the
    /// undeclaration.
    #[test]
    fn a_write_filters_record_lends_its_key_until_it_is_undeclared() {
        let state = EngineState::new();
        let key = "demo/node/pub";
        let wz_capi_port::Declared { id: filter } =
            state.filter_declared(key, 0, FilterPlane::Subscribers, Locality::Remote, None);
        let at = state
            .filters
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(&filter)
            .map(|kept| kept.words.loan())
            .expect("the record's words");
        // SAFETY: the record stands until the filter is undeclared below, after the last read of
        // the text, and nothing else reads its words.
        let (lent, declared) = unsafe {
            (
                wz_session_core::session_tables::KeyLoan::lent_text(at),
                (*at.as_ptr())[2],
            )
        };
        assert_eq!(declared, 0, "a node names every key whole");
        assert_ne!(
            lent.as_ptr(),
            key.as_ptr(),
            "the record's own text, not the caller's"
        );
        let others: Vec<FilterId> = (0..64)
            .map(|at| {
                state
                    .filter_declared(
                        &format!("demo/node/other/{at}"),
                        0,
                        FilterPlane::Subscribers,
                        Locality::Remote,
                        None,
                    )
                    .id
            })
            .collect();
        let record = |id: FilterId| {
            state
                .filters
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .get(&id)
                .map(|kept| (kept.key.text().as_ptr(), kept.key.text().len()))
        };
        assert_eq!(
            record(filter),
            Some((lent.as_ptr(), lent.len())),
            "the text stays where it was lent while the records move"
        );
        assert_eq!(lent, key);
        assert!(state.filter_retracted(filter).is_some());
        assert_eq!(record(filter), None, "gone with the filter");
        assert!(
            others.iter().all(|&other| record(other).is_some()),
            "CONTROL: the other filters stand"
        );
    }

    /// A periodic job ticks on its period and stops when it is dropped: the count rises while the
    /// job lives and does not move once it is let go.
    ///
    /// # Control
    ///
    /// Making `Drop for PeriodicJob` do nothing reds the last assertion, the count still rising
    /// after the drop.
    #[test]
    fn a_periodic_job_ticks_until_it_is_dropped() {
        let ticks = Arc::new(AtomicUsize::new(0));
        let counted = Arc::clone(&ticks);
        let job = PeriodicJob::start(
            Duration::from_millis(10),
            Arc::new(move || {
                counted.fetch_add(1, Ordering::SeqCst);
                true
            }),
        )
        .expect("a thread for the job");
        let deadline = Instant::now() + Duration::from_secs(5);
        while ticks.load(Ordering::SeqCst) < 3 && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(ticks.load(Ordering::SeqCst) >= 3, "the job never ticked");

        drop(job);
        // A tick that was already under way may land; none starts after the thread has woken.
        std::thread::sleep(Duration::from_millis(100));
        let settled = ticks.load(Ordering::SeqCst);
        std::thread::sleep(Duration::from_millis(200));
        assert_eq!(
            ticks.load(Ordering::SeqCst),
            settled,
            "the job went on ticking after it was dropped"
        );
    }

    /// A job whose tick answers `false` ends by itself.
    #[test]
    fn a_periodic_job_ends_when_its_tick_says_so() {
        let ticks = Arc::new(AtomicUsize::new(0));
        let counted = Arc::clone(&ticks);
        let _job = PeriodicJob::start(
            Duration::from_millis(10),
            Arc::new(move || counted.fetch_add(1, Ordering::SeqCst) + 1 < 2),
        )
        .expect("a thread for the job");
        std::thread::sleep(Duration::from_millis(300));
        assert_eq!(
            ticks.load(Ordering::SeqCst),
            2,
            "the job ticks until its tick says stop, and no more"
        );
    }
}
