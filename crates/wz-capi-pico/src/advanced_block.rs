// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The option block of an advanced publisher: what its row holds beside its plain publisher.
//!
//! zenoh-pico's advanced publisher is its plain publisher plus a few options: a counter of
//! sequence numbers, a cache, a liveliness token and a heartbeat's job
//! (`vendor/zenoh-pico/src/api/advanced_publisher.c` @
//! `z_result_t ze_declare_advanced_publisher(const z_loaned_session_t *zs, ze_owned_advanced_publisher_t *pub,`),
//! and its put is the plain put with the cache handed in
//! (`vendor/zenoh-pico/src/api/advanced_publisher.c` @
//! `return _z_publisher_put_impl(z_publisher_loan(&pub->_publisher), payload, &opt.put_options, pub->_cache);`).
//! The block is that: data beside a [`PlainPublisher`], declared by the plain declarations of this
//! crate, sent through the plain publisher's own `publish`, and retracted in zenoh-pico's order. The
//! session's engine is not kept here: every call is handed the one the row's place reaches.

use alloc::sync::Arc;
use core::ffi::c_void;
use core::ptr::NonNull;
use core::sync::atomic::{AtomicBool, AtomicU32, Ordering};

use wz_capi_port::lent::GiveBack;
use wz_capi_port::Tickers as _;
use wz_capi_port::{EntityRow, QueryRow, Tick, TickerId};
use wz_ext_pubsub::advanced_cache::CacheRows;
#[cfg(feature = "advanced-time-grammar")]
use wz_ext_pubsub::advanced_cache::ChosenTime;
use wz_ext_pubsub::advanced_cache::{CacheConfig, CacheRoom, LentCache, Retained, SampleBody};
use wz_ext_pubsub::advanced_contract::AdvancedContract;
use wz_ext_pubsub::advanced_publisher::{
    heartbeat_due, publish_sample, AdvancedPutOptions, NumberOrder, OnePut, SampleKeep,
    SamplePayload, SampleStamps, Sequencing,
};
use wz_session_core::link_restriction::LinkRestriction;
use wz_session_core::publish_options::{PublishError, PublishOptions};
use wz_session_core::query_sink::QueryRef;
use wz_session_core::reliability::Reliability;
use wz_session_core::sample::{EncodingRef, SampleKind, SourceInfo, TimestampHint};
use wz_session_core::session_init_params::OutboundKeyGate;

use crate::advanced::AdvPubState;
use crate::history_storage::HistoryStorage;
use crate::last_timestamp::SessionTime;
use crate::pubsub::{
    z_publisher_options_default, z_publisher_options_t, PlainPublisher, PublisherQos,
};
use crate::query::PlainQueryable;
use crate::session_ext::NodeClockHold;
// A cache's room in the session's cache memory is the cooperative engine's alone.
use crate::result::Z_ERR_SYSTEM_OUT_OF_MEMORY;
use crate::result::{
    ZResult, Z_EINVAL, Z_ERR_FAILED_TO_SPAWN_TASK, Z_ERR_GENERIC, Z_ERR_TRANSPORT_TX_FAILED, Z_OK,
};
use crate::session::EngineHold;
use crate::write_filter::PicoSession;

/// The sets of links the parts the block of the advanced publisher at `place` declared stand on,
/// read off `engine`, its session: its token's, its cache's queryable's and its heartbeat's
/// publisher's, `None` for a part it does not hold. For a test that reads where they were declared.
///
/// # Safety
/// `place` is the object of a live advanced publisher's place whose block is `block`.
#[cfg(all(
    test,
    feature = "entity-link-table",
    feature = "link-set-reads",
    feature = "peer",
    feature = "config-policy",
    feature = "config-limits",
    feature = "app-transport",
    feature = "session-step",
    feature = "config-drive",
    feature = "connectivity",
    feature = "time-base"
))]
pub(crate) unsafe fn part_sets(
    block: &Block,
    place: *mut AdvPubState,
    engine: &EngineHold,
) -> [Option<LinkRestriction>; 3] {
    let entity = |row: Option<EntityRow>| {
        row.and_then(|row| {
            wz_capi_port::SessionApi::entity_link_set(EngineHold::as_ref(engine), row)
        })
    };
    // SAFETY: the caller's: the kept part lies in the place, read through a shared borrow.
    let kept = unsafe { &*crate::object_slot::kept_at::<AdvPubState, AdvPubKept>(place) };
    let beacon = kept
        .beacon
        .as_ref()
        .and_then(|beacon| beacon.publisher.filter_on(engine).link_set());
    [
        entity(block.token),
        entity(block.cache.as_ref().map(|cache| cache.queryable.row())),
        beacon,
    ]
}

/// What a program's `ze_advanced_publisher_options_t` asks of the block, read once at the
/// declaration and kept nowhere: the metadata is lent from the program's key for the call.
pub(crate) struct BlockOptions<'a> {
    /// What each sample carries for a subscriber to order it by.
    pub(crate) sequencing: Sequencing,
    /// The cache, when one is asked for.
    pub(crate) cache: Option<CacheConfig>,
    /// Whether the `@adv` liveliness token is declared.
    pub(crate) detection: bool,
    /// The heartbeat's period in milliseconds (at least one) and whether it is sporadic; asked
    /// only with sequence numbers.
    pub(crate) heartbeat: Option<(u64, bool)>,
    /// What stands in the `@adv` key in place of its `_` chunk.
    pub(crate) metadata: Option<&'a str>,
    /// The links the publisher and every part of it are declared on (`entity-link-restriction`):
    /// the set its session's config gives its key, or every link. The parts are one entity's, so
    /// none is told where the publisher is not.
    pub(crate) links: LinkRestriction,
    /// Whether the cache reads a query's `_time` range with zenoh's whole grammar, as its
    /// session's `advanced-time-grammar` policy says ([`reads_time_grammar`]), or as
    /// zenoh-pico's cache reads it.
    pub(crate) time_grammar: bool,
    /// The gate the session holds the keys a door declares by ([`crate::keyexpr::pico_safe_key`]):
    /// the publisher's `@adv` key is judged by it as the publisher's own key is.
    pub(crate) key_gate: OutboundKeyGate,
}

/// Whether the advanced caches of a session under `policy` read a query's `_time` range with
/// zenoh's whole grammar (RFC3339 instants, the `[t;d]` form, a duration's number read whole):
/// where its `advanced-time-grammar` policy is on, and otherwise as zenoh-pico's cache reads it.
/// A build without the capability holds only off.
pub(crate) fn reads_time_grammar(policy: &wz_session_core::policy::SessionPolicy) -> bool {
    cfg!(feature = "advanced-time-grammar") && policy.advanced_time_grammar()
}

/// An advanced publisher's `@adv` key, written where its declaration keeps it for the call: the
/// shared grammar's key in place.
pub(crate) use wz_ext_pubsub::advanced_ke::AdvKey;

/// The session's clocks an advanced publisher stamps from, handed to its declaration together:
/// how the node clock that proposes each sample's time is reached, and every time the session
/// gives, which orders it and holds the session's history clock.
pub(crate) struct SessionClocks {
    pub(crate) clock: NodeClockHold,
    pub(crate) time: SessionTime,
}

/// The block beside an advanced publisher's plain publisher.
pub(crate) struct Block {
    /// How the session's node clock is reached, which proposes each sample's time.
    clock: NodeClockHold,
    /// Every time the session gives, which orders each sample's time, as a program's
    /// `z_timestamp_new` is ordered.
    time: SessionTime,
    /// The counter of sequence numbers, for a publisher that numbers its samples.
    next: Option<KeptCounter>,
    /// The heartbeat's job on the session's table of periodic jobs.
    ticker: Option<TickerId>,
    cache: Option<Cache>,
    /// The `@adv` liveliness token's row.
    token: Option<EntityRow>,
}

/// The cache: its queryable's row and where its samples lie.
struct Cache {
    queryable: PlainQueryable,
    store: CacheOf,
    /// The publisher's key as a cached sample holds it, asked once at the declaration so a put
    /// makes nothing to hold the key with.
    key: Option<Retained>,
    /// Whether the cache kept a sample: a key no sample took goes with the publisher, as
    /// zenoh-pico's does, and one a sample took goes after the cache.
    key_cached: AtomicBool,
    /// What gives a program's bytes back once the cache lent them reads them no more.
    back: Option<GiveBack>,
}

/// The counter a sequenced publisher numbers its samples from, where it lies in its place's kept
/// part ([`AdvPubKept::next`]), beside the beacon that reads it.
struct KeptCounter(NonNull<AtomicU32>);

// SAFETY: the counter is an atomic, which any thread may read and write, and the place's kept
// part it lies in stands at least as long as the block in the place's object does.
unsafe impl Send for KeptCounter {}
// SAFETY: as `Send`.
unsafe impl Sync for KeptCounter {}

impl KeptCounter {
    /// The counter, which stands while the block holding this does.
    fn get(&self) -> &AtomicU32 {
        // SAFETY: the kept part of the block's place stands while the block does (`Self`).
        unsafe { self.0.as_ref() }
    }
}

/// The publisher a heartbeat is sent on, retracted when the heartbeat's job lets go of its place
/// ([`beacon_let_go`]), after the job's last run.
struct Beacon {
    engine: EngineHold,
    publisher: PlainPublisher,
    sporadic: bool,
    /// The counter's value when the last beacon was sent; 0 before any.
    sent: AtomicU32,
}

impl Drop for Beacon {
    fn drop(&mut self) {
        self.publisher.retract(&self.engine);
    }
}

impl AdvPubKept {
    /// Send the beacon one run of the heartbeat's job owes: whether one was sent.
    fn beat(&self) -> bool {
        let Some(beacon) = &self.beacon else {
            return false;
        };
        let next = self.next.load(Ordering::Relaxed);
        let Some(payload) = heartbeat_due(
            AdvancedContract::ZenohPico,
            beacon.sporadic,
            next,
            beacon.sent.load(Ordering::Relaxed),
        ) else {
            return false;
        };
        let mut options = beacon_options();
        // A failed send is not the job's end: the next run sends again.
        let _ = beacon
            .publisher
            .publish(&beacon.engine, &payload, Some(&mut options));
        beacon.sent.store(next, Ordering::Relaxed);
        true
    }
}

/// One run of a heartbeat's job: the beacon the publisher owes, and `false`, which ends the job,
/// once its owner let go of the publisher's place. The run reads the place's kept part alone,
/// which the job's keep holds, so a run its owner's release did not wait for (one on another
/// thread while the owner delivers for the session, or the run the release was made inside) reads
/// nothing the release dropped.
///
/// # Safety
/// `context` is the object of an `Answering<T, AdvPubKept>` place a keep of which the job holds
/// (`Block::declare_rest`), not yet let go of by [`beacon_let_go`].
unsafe fn beacon_run<T>(context: *mut c_void) -> bool {
    let place = context.cast_const().cast::<T>();
    // SAFETY: the caller's: the keep holds the place, its count and its kept part.
    unsafe {
        if !crate::object_slot::owner_holds::<T, AdvPubKept>(place) {
            return false;
        }
        (*crate::object_slot::kept_at::<T, AdvPubKept>(place)).beat();
    }
    true
}

/// The heartbeat's job let go of its place, after its last run: the beacon goes, its publisher
/// retracted, and then the job's keep, which gives the place back if its owner went first.
///
/// # Safety
/// As [`beacon_run`], once, after the last run returned.
unsafe fn beacon_let_go<T>(context: *mut c_void) {
    let place = context.cast::<T>();
    // SAFETY: the caller's: no run reads the beacon any more, and the keep parted for the job is
    // taken back once, here.
    unsafe {
        drop(
            (*crate::object_slot::kept_at::<T, AdvPubKept>(place))
                .beacon
                .take(),
        );
        drop(crate::object_slot::adopt_keep::<T, AdvPubKept>(place));
    }
}

/// Give `options` what every publish of this ABI carries: reliable, and the destination a pico put
/// takes by default, `Locality::Remote` without `local-subscriber` (pico's own put is not
/// delivered to its own subscribers when `Z_FEATURE_LOCAL_SUBSCRIBER` is 0) and `Any` with it.
fn pico_publish(options: &mut PublishOptions<'_>) {
    options.reliability = Reliability::Reliable;
    options.allowed_destination = crate::locality::default_locality!("local-subscriber");
}

/// What the heartbeat's publisher is declared with: zenoh-pico's defaults, not the program's
/// options, and a sporadic one blocking (`vendor/zenoh-pico/src/api/advanced_publisher.c` @
/// `heatbeat_opts.congestion_control = Z_CONGESTION_CONTROL_BLOCK;`): a sporadic beacon is sent
/// only when the counter moved, so a dropped one is not sent again, where a periodic one is.
fn beacon_qos(sporadic: bool) -> PublisherQos {
    let mut options = core::mem::MaybeUninit::<z_publisher_options_t>::uninit();
    // SAFETY: the default writes every field of the options.
    let mut options = unsafe {
        z_publisher_options_default(options.as_mut_ptr());
        options.assume_init()
    };
    if sporadic {
        options.congestion_control = crate::qos::Z_CONGESTION_CONTROL_BLOCK;
    }
    // SAFETY: the options were written above and hold no moved encoding.
    unsafe { PublisherQos::declared_by(&options) }
}

/// When a numbered sample takes its number: before its time in the zenoh-pico preset, as
/// zenoh-pico's publisher does, and after it, so a sample refused its time takes none, with
/// `advanced-number-after-time`.
const NUMBER_ORDER: NumberOrder = if cfg!(feature = "advanced-number-after-time") {
    NumberOrder::AfterTime
} else {
    NumberOrder::BeforeTime
};

/// What a heartbeat beacon is sent with: a plain put of this ABI.
fn beacon_options() -> PublishOptions<'static> {
    let mut options = PublishOptions::default();
    pico_publish(&mut options);
    options.kind = SampleKind::Put;
    options
}

/// What a cache is made of before its publisher's place stands: its queue in its session's cache
/// memory on the cooperative engine, which reserved that memory at its open, so the cache is data of its publisher's
/// row and a put takes no memory; or a cache over bytes the program lent it alone.
enum MadeStore {
    Rows(CacheRows),
    Lent(LentCache),
}

/// A cache as [`Block::begin`] makes it, and what gives the program's bytes back after it.
pub(crate) struct MadeCache {
    store: MadeStore,
    back: Option<GiveBack>,
}

/// Where a cache's samples lie, as the block reaches them: its queue in the session's cache memory, or the
/// cache over the program's bytes, which lies in the place's kept part ([`AdvPubKept::lent`]) for
/// the cache's queryable to answer out of.
#[derive(Clone, Copy)]
enum CacheOf {
    Rows(CacheRows),
    Lent(KeptLent),
}

/// The cache over the program's bytes where it lies in its place's kept part.
#[derive(Clone, Copy)]
struct KeptLent(NonNull<LentCache>);

// SAFETY: the cache is shareable across threads (its lock guards the bytes), and the place's kept
// part it lies in stands at least as long as the block in the place's object does.
unsafe impl Send for KeptLent {}
// SAFETY: as `Send`.
unsafe impl Sync for KeptLent {}

impl KeptLent {
    /// The cache, which stands while the block holding this does.
    fn get(&self) -> &LentCache {
        // SAFETY: the kept part of the block's place stands while the block does (`Self`).
        unsafe { self.0.as_ref() }
    }
}

/// What an advanced publisher's place keeps past its object for the queryable of its cache and the
/// heartbeat's job, each of which holds a keep of the place: the cache's queue in the session's
/// cache memory or the cache over the program's bytes, the counter of sequence numbers and the beacon,
/// written once at the declaration before the queryable or the job stands.
#[derive(Default)]
pub(crate) struct AdvPubKept {
    cache: Option<CacheRows>,
    /// The cache over the program's bytes, let go of as the publisher is retracted, before the
    /// bytes are given back; a query still on its way then finds it empty.
    lent: Option<LentCache>,
    /// The publisher's key as the cache's answer names its samples, written before the queryable
    /// stands and kept until the place goes back, since a query on its way reads it after the
    /// publisher is retracted. It holds the key's text alone: the declaration goes with the key
    /// the block holds, in zenoh-pico's order ([`Block::retract`]).
    key: Option<crate::keyexpr::DeclaredKeyexpr>,
    /// Whether the cache's answer reads a query's `_time` range with zenoh's whole grammar
    /// ([`BlockOptions::time_grammar`]).
    time_grammar: bool,
    /// The number the next sample takes, which the block's puts take ([`KeptCounter`]) and the
    /// heartbeat's job reads.
    next: AtomicU32,
    /// The heartbeat's beacon, taken out by the job's let-go ([`beacon_let_go`]).
    beacon: Option<Beacon>,
}

// The rows and the counter are plain data, and the beacon goes with the job that reads it; the
// cache over the program's bytes holds a lock, which the place ends as it goes back, as the
// queryable that reads it may hold the place last.
impl crate::object_slot::KeptPast for AdvPubKept {
    const END: Option<unsafe fn(*mut Self)> = Some(end_kept);
}

/// End what an advanced publisher's place keeps as the place goes back: the cache over the
/// program's bytes, whose bytes were given back when the publisher was retracted, and the key its
/// answers named their samples with.
///
/// # Safety
/// `kept` is the kept part of a place going back, read by nothing any more, ended once.
unsafe fn end_kept(kept: *mut AdvPubKept) {
    // SAFETY: the caller's.
    unsafe {
        core::ptr::drop_in_place(core::ptr::addr_of_mut!((*kept).lent));
        core::ptr::drop_in_place(core::ptr::addr_of_mut!((*kept).key));
    }
}

/// A cache of `config` in `engine`'s session's cache memory, declared in its table before anything
/// is declared (`Z_ERR_SYSTEM_OUT_OF_MEMORY` when the session keeps none or its table has no chunk
/// free for the cache's queue), or over the bytes `storage` lends (`Z_EINVAL` for bytes too few
/// for a sample, which are given back).
fn cache_of(
    engine: &EngineHold,
    config: CacheConfig,
    storage: Option<HistoryStorage>,
) -> Result<MadeCache, ZResult> {
    if let Some(HistoryStorage {
        lent,
        overflow,
        back,
    }) = storage
    {
        // SAFETY: the door's contract: the bytes are the library's until `back` gives them back,
        // which goes after the cache let them go (`let_go_made`, `Block::retract`).
        let lent = unsafe { LentCache::over(config, overflow, lent.span()) }.ok_or(Z_EINVAL)?;
        return Ok(MadeCache {
            store: MadeStore::Lent(lent),
            back: Some(back),
        });
    }
    let memory =
        wz_capi_port::SessionApi::cache_chunks(&**engine).ok_or(Z_ERR_SYSTEM_OUT_OF_MEMORY)?;
    let mut rows = None;
    memory.with_cache_table(&mut |table| rows = CacheRows::declare(config, table));
    Ok(MadeCache {
        store: MadeStore::Rows(rows.ok_or(Z_ERR_SYSTEM_OUT_OF_MEMORY)?),
        back: None,
    })
}

/// Let go of a cache no queryable answered out of yet, and then give the program's bytes back.
fn let_go_made(made: MadeCache, engine: &EngineHold) {
    let MadeCache { store, back } = made;
    {
        match store {
            MadeStore::Rows(rows) => let_go_of(CacheOf::Rows(rows), engine),
            MadeStore::Lent(lent) => {
                lent.let_go();
                drop(lent);
            }
        }
    }
    drop(back);
}

/// The cache as the block reaches it once its place stands: a cache over the program's bytes is
/// moved into the place's kept part, where the cache's queryable reads it.
///
/// # Safety
/// `place` is the object of a live advanced publisher's place, whose owner holds it and whose
/// kept part holds no cache yet.
unsafe fn placed(store: MadeStore, place: *mut AdvPubState) -> CacheOf {
    match store {
        MadeStore::Rows(rows) => CacheOf::Rows(rows),
        MadeStore::Lent(lent) => {
            // SAFETY: the caller's: the kept part lies in the place and is written here once,
            // before the queryable that reads it stands.
            let at = unsafe {
                (*crate::object_slot::kept_at::<AdvPubState, AdvPubKept>(place))
                    .lent
                    .insert(lent)
            };
            CacheOf::Lent(KeptLent(NonNull::from(at)))
        }
    }
}

/// Keep a sample a put published in `cache` in the `room` its admission took, with the stamps it
/// went out with: copied into the chunks of the session's cache memory under its lock, or of the
/// program's bytes under the cache's.
fn keep_in(
    cache: &CacheOf,
    engine: &EngineHold,
    room: CacheRoom,
    body: SampleBody<'_>,
    source_info: Option<&SourceInfo>,
    timestamp: &TimestampHint,
) {
    let rows = match cache {
        CacheOf::Rows(rows) => rows,
        CacheOf::Lent(lent) => {
            lent.get().keep(room, body, source_info, timestamp);
            return;
        }
    };
    // The cache memory stands while the engine does, and the cache was declared in it: there is one.
    let Some(memory) = wz_capi_port::SessionApi::cache_chunks(&**engine) else {
        return;
    };
    let mut parts = Some((room, body));
    memory.with_cache_table(&mut |table| {
        if let Some((room, body)) = parts.take() {
            rows.keep(table, room, body, source_info, timestamp);
        }
    });
}

/// A block's cache as the one put body keeps a sample in it, through its session's engine.
struct KeepIn<'a> {
    cache: &'a CacheOf,
    engine: &'a EngineHold,
}

impl SampleKeep for KeepIn<'_> {
    fn check_room(&self, body: &SampleBody<'_>) -> Result<CacheRoom, PublishError> {
        let rows = match self.cache {
            CacheOf::Rows(rows) => rows,
            CacheOf::Lent(lent) => return lent.get().check_room(body),
        };
        let mut room = Err(PublishError::ExceedsCacheRoom);
        if let Some(memory) = wz_capi_port::SessionApi::cache_chunks(&**self.engine) {
            memory.with_cache_table(&mut |table| room = rows.check_room(table, body));
        }
        room
    }

    fn keep(
        &self,
        room: CacheRoom,
        body: SampleBody<'_>,
        source_info: Option<&SourceInfo>,
        timestamp: &TimestampHint,
    ) {
        keep_in(self.cache, self.engine, room, body, source_info, timestamp);
    }

    fn withdraw(&self, room: CacheRoom) {
        let rows = match self.cache {
            CacheOf::Rows(rows) => rows,
            CacheOf::Lent(lent) => return lent.get().withdraw(room),
        };
        if let Some(memory) = wz_capi_port::SessionApi::cache_chunks(&**self.engine) {
            let mut room = Some(room);
            memory.with_cache_table(&mut |table| {
                if let Some(room) = room.take() {
                    rows.withdraw(table, room);
                }
            });
        }
    }
}

/// Let the samples of `cache` go: from its session's cache memory, so their chunks and its queue's come
/// back to the session's other caches, or from the program's bytes, which the cache then reads no
/// more; a query in flight then finds none.
fn let_go_of(cache: CacheOf, engine: &EngineHold) {
    match cache {
        CacheOf::Rows(rows) => {
            if let Some(memory) = wz_capi_port::SessionApi::cache_chunks(&**engine) {
                memory.with_cache_table(&mut |table| rows.retract(table));
            }
        }
        CacheOf::Lent(lent) => lent.get().let_go(),
    }
}

/// Declare the cache's queryable on the `@adv` key, answering out of the cache's queue in
/// the session's cache memory: a plain function over the publisher's place, which the queryable keeps while it
/// stands ([`answer_cache`]), so the answer takes no memory and holds no count of the session.
/// The rows are written in the place's kept part first, so the first query finds them; a cache over
/// the program's bytes lies there already ([`placed`]).
///
/// # Safety
/// `place` is the object of a live advanced publisher's place (`crate::advanced::AdvPubPlace`),
/// whose owner holds it.
unsafe fn declare_cache_queryable(
    session: PicoSession<'_>,
    keyexpr: &str,
    cache: &CacheOf,
    sample_key: crate::keyexpr::DeclaredKeyexpr,
    place: *mut AdvPubState,
    options: &BlockOptions<'_>,
) -> Result<PlainQueryable, ZResult> {
    // SAFETY: the caller's: the kept part lies in the place, written once here before anything
    // reads it; the keep taken for the queryable holds the place until `let_go_cache_answer`
    // takes it back, once, and `answer_cache` reads the place only while it is held.
    let sink = unsafe {
        let kept = crate::object_slot::kept_at::<AdvPubState, AdvPubKept>(place);
        if let CacheOf::Rows(rows) = cache {
            (*kept).cache = Some(*rows);
        }
        (*kept).key = Some(sample_key);
        (*kept).time_grammar = options.time_grammar;
        let _parted =
            crate::object_slot::keep_entity::<AdvPubState, AdvPubKept>(place).into_place();
        crate::callbacks::PicoQueryable::raw(
            answer_cache,
            place.cast::<c_void>(),
            Some(let_go_cache_answer),
        )
    };
    // INCOMPLETE, the only honest answer a bounded cache can give.
    PlainQueryable::declare_cache(session, keyexpr, sink, options.links).map_err(|_| Z_ERR_GENERIC)
}

/// One query of an advanced publisher's cache, answered out of the cache's queue in the session's
/// cache memory or out of the program's bytes, the wall clock read before the lock is taken. A publisher
/// retracted while the query was on its way let its records go, and the answer finds none.
///
/// # Safety
/// `context` is the object of an advanced publisher's place a keep of which the queryable holds
/// (`declare_cache_queryable`): the place, its kept part and its lender stand.
unsafe fn answer_cache(context: *mut c_void, view: &QueryRef<'_>, row: QueryRow) {
    let place = context.cast::<AdvPubState>();
    // SAFETY: the caller's: the kept part is read through a shared borrow.
    let grammar =
        unsafe { (*crate::object_slot::kept_at::<AdvPubState, AdvPubKept>(place)).time_grammar };
    // One answer for both readings, the one this cache reads chosen per query.
    #[cfg(feature = "advanced-time-grammar")]
    let filter = if grammar {
        ChosenTime::Grammar(wz_ext_pubsub::advanced_cache::TimeGrammar(time_number))
    } else {
        ChosenTime::Pico(wz_ext_pubsub::advanced_cache::PicoTimeReader(time_head))
    };
    #[cfg(not(feature = "advanced-time-grammar"))]
    let filter = {
        // A build without the grammar never asks for it (`reads_time_grammar`).
        debug_assert!(!grammar);
        wz_ext_pubsub::advanced_cache::PicoTimeReader(time_head)
    };
    // SAFETY: the caller's.
    unsafe { answer_cache_with(place, view, row, &filter) };
}

/// [`answer_cache`] with the cache's `_time` reading, `filter`.
///
/// # Safety
/// As [`answer_cache`]'s, for `place`.
unsafe fn answer_cache_with<F: wz_ext_pubsub::advanced_cache::TimeFilter>(
    place: *mut AdvPubState,
    view: &QueryRef<'_>,
    row: QueryRow,
    filter: &F,
) {
    // SAFETY: the caller's: the kept part is read through a shared borrow, and the engine is the
    // one the place's lender holds, which stands with the place.
    let (lent, cache, key, engine) = unsafe {
        let kept = crate::object_slot::kept_at::<AdvPubState, AdvPubKept>(place);
        (
            (*kept).lent.as_ref(),
            (*kept).cache,
            (*kept).key.as_ref(),
            crate::object_slot::entity_engine(place.cast_const()),
        )
    };
    // Written before the queryable stood, so a query finds it.
    let Some(key) = key.map(crate::keyexpr::DeclaredKeyexpr::literal) else {
        return;
    };
    let now = wz_node_time::timestamp_source::wall_clock_ntp64();
    if let Some(lent) = lent {
        let _ = wz_capi_port::SessionApi::answer_query(&**engine, row, view.keyexpr, &mut |out| {
            lent.answer(key, view, &mut *out, now, filter);
        });
        return;
    }
    let Some(cache) = cache else {
        return;
    };
    let Some(memory) = wz_capi_port::SessionApi::cache_chunks(&**engine) else {
        return;
    };
    let _ = wz_capi_port::SessionApi::answer_query(&**engine, row, view.keyexpr, &mut |out| {
        memory
            .with_cache_table(&mut |table| cache.answer(table, key, view, &mut *out, now, filter));
    });
}

/// Whether the cache of the advanced publisher at `place` reads a query's `_time` with zenoh's
/// whole grammar, as its declaration wrote.
///
/// # Safety
/// `place` is the object of a live advanced publisher's place.
#[cfg(all(test, feature = "peer", feature = "config-policy"))]
pub(crate) unsafe fn cache_reads_time_grammar(place: *mut AdvPubState) -> bool {
    // SAFETY: the caller's.
    unsafe { (*crate::object_slot::kept_at::<AdvPubState, AdvPubKept>(place)).time_grammar }
}

/// The queryable of an advanced publisher's cache let go of its callback: the keep of the place it
/// held goes, which gives the place back if its owner went first.
///
/// # Safety
/// As [`answer_cache`]'s, called once, after the last call.
unsafe fn let_go_cache_answer(context: *mut c_void) {
    // SAFETY: the caller's: the keep parted by `declare_cache_queryable` is taken back once, here.
    drop(unsafe {
        crate::object_slot::adopt_keep::<AdvPubState, AdvPubKept>(context.cast::<AdvPubState>())
    });
}

impl Block {
    /// Begin an advanced publisher on `keyexpr`: what can be refused without a declaration is
    /// refused first (an `@adv` key no peer could take, `Z_EINVAL` where the session's outbound key
    /// gate judges keys, as it judges the publisher's own key; cache memory with no chunk for a cache's queue,
    /// `Z_ERR_SYSTEM_OUT_OF_MEMORY`; lent bytes that hold no record, `Z_EINVAL`), then its plain
    /// publisher is declared with `declared` (`Z_ERR_GENERIC` refused). The bytes `storage` lends
    /// the cache are given back on every refusal, after the cache let them go. Answers the
    /// publisher, the block with nothing declared beside it,
    /// and the cache [`Self::declare_rest`] declares the queryable of, with the `@adv` key the rest
    /// is declared on written in `adv_keyexpr`: the rest needs the publisher's place, which its
    /// queryable and its heartbeat's job hold.
    pub(crate) fn begin(
        session: PicoSession<'_>,
        keyexpr: &str,
        declared: PublisherQos,
        options: &BlockOptions<'_>,
        clocks: SessionClocks,
        storage: Option<HistoryStorage>,
        adv_keyexpr: &mut AdvKey,
    ) -> Result<(PlainPublisher, Self, Option<MadeCache>), ZResult> {
        let zid = session.engine.session_zid();
        // `@adv/pub/<zid>/<eid|uhlc>/<meta|_>`, written in place: the entity id is the
        // publisher's, which does not exist before it is declared, and is digits that cannot change
        // whether the key parses, so the check reads it with the most digits an id has, and a key
        // that fits then fits with the publisher's own.
        let write_adv_keyexpr = |key: &mut AdvKey, eid: u32| {
            key.clear();
            wz_ext_pubsub::advanced_ke::write_entity_adv_ke(
                key,
                AdvancedContract::ZenohPico,
                keyexpr,
                wz_ext_pubsub::advanced_ke::KE_ADV_PUB,
                zid.as_slice(),
                (options.sequencing == Sequencing::SequenceNumber).then_some(eid),
                options.metadata,
            );
        };
        write_adv_keyexpr(&mut *adv_keyexpr, u32::MAX);
        // A key longer than a session stores is one no session would declare.
        let widest = adv_keyexpr.finish().map_err(|_| Z_ERR_GENERIC)?;
        crate::keyexpr::pico_safe_key(widest, options.key_gate)?;
        let cache = match options.cache {
            Some(config) => Some(cache_of(session.engine, config, storage)?),
            // Lent bytes and no cache to lend them to: the declaration's own refusal.
            None if storage.is_some() => return Err(Z_EINVAL),
            None => None,
        };
        let publisher = match PlainPublisher::declare(session, keyexpr, declared, options.links) {
            Ok(publisher) => publisher,
            Err(_) => {
                if let Some(cache) = cache {
                    let_go_made(cache, session.engine);
                }
                return Err(Z_ERR_GENERIC);
            }
        };
        write_adv_keyexpr(&mut *adv_keyexpr, publisher.entity_id(session.engine));
        let SessionClocks { clock, time } = clocks;
        let block = Self {
            clock,
            time,
            next: None,
            ticker: None,
            cache: None,
            token: None,
        };
        Ok((publisher, block, cache))
    }

    /// What the block declares after the publisher, in zenoh-pico's order (the cache's queryable,
    /// the token, the heartbeat's publisher and its job), each part written into the block as it
    /// stands, so a refusal (`Z_ERR_GENERIC`, or `Z_ERR_FAILED_TO_SPAWN_TASK` for the heartbeat's
    /// job) leaves the block holding exactly what its owner
    /// retracts ([`Self::retract`]). `place` is the publisher's place, which the block lies in.
    ///
    /// # Safety
    /// `place` is the object of the live advanced publisher's place this block lies in, whose
    /// owner holds it.
    pub(crate) unsafe fn declare_rest(
        &mut self,
        session: PicoSession<'_>,
        publisher: &PlainPublisher,
        adv_keyexpr: &str,
        cache: Option<MadeCache>,
        options: &BlockOptions<'_>,
        place: *mut AdvPubState,
    ) -> Result<(), ZResult> {
        if let Some(MadeCache { store, back }) = cache {
            // SAFETY: the caller's: the place's kept part holds no cache before this.
            let store = unsafe { placed(store, place) };
            // The key a sample holds is the publisher's own declaration, as pico's cached sample
            // copies it; a key whose declaration's count has no room keeps nothing.
            let key = publisher.key_copy(session.engine).ok();
            // The answer names the samples with the key's text alone, so the declaration goes
            // where the block's key goes.
            let sample_key = match &key {
                Some(key) => key.text_share(),
                None => {
                    let text = publisher.keyexpr(session.engine);
                    crate::keyexpr::DeclaredKeyexpr::of_record(session.engine, None, text, text)
                }
            };
            // SAFETY: the caller's.
            let queryable = match sample_key.and_then(|sample_key| unsafe {
                declare_cache_queryable(session, adv_keyexpr, &store, sample_key, place, options)
            }) {
                Ok(queryable) => queryable,
                Err(code) => {
                    let_go_of(store, session.engine);
                    drop(back);
                    return Err(code);
                }
            };
            self.cache = Some(Cache {
                queryable,
                store,
                key: key.map(|key| Retained::new(Arc::new(key))),
                key_cached: AtomicBool::new(false),
                back,
            });
        }
        if options.detection {
            self.token = Some(
                crate::liveliness::declare_token(session, adv_keyexpr, None, options.links)
                    .map_err(|_| Z_ERR_GENERIC)?,
            );
        }
        if options.sequencing != Sequencing::SequenceNumber {
            return Ok(());
        }
        // SAFETY: the caller's: the kept part lies in the place, which stands at least as long as
        // the block in its object.
        let kept = unsafe { crate::object_slot::kept_at::<AdvPubState, AdvPubKept>(place) };
        // SAFETY: as above; the counter is reached through its own pointer, apart from the rest.
        self.next = Some(KeptCounter(unsafe {
            NonNull::new_unchecked(core::ptr::addr_of_mut!((*kept).next))
        }));
        let Some((period_ms, sporadic)) = options.heartbeat else {
            return Ok(());
        };
        let beacon =
            PlainPublisher::declare(session, adv_keyexpr, beacon_qos(sporadic), options.links)
                .map_err(|_| Z_ERR_GENERIC)?;
        // SAFETY: the caller's: the beacon is written once, before the job that reads it stands;
        // the job's keep, parted into its context, holds the place until `beacon_let_go` takes it
        // back, once, after the last run, and the beacon's atomics and publisher may be used from
        // any thread.
        let tick = unsafe {
            (*kept).beacon = Some(Beacon {
                engine: EngineHold::clone(session.engine),
                publisher: beacon,
                sporadic,
                sent: AtomicU32::new(0),
            });
            let _parted =
                crate::object_slot::keep_entity::<AdvPubState, AdvPubKept>(place).into_place();
            Tick::raw(
                beacon_run::<AdvPubState>,
                place.cast::<c_void>(),
                Some(beacon_let_go::<AdvPubState>),
            )
        };
        // An engine that runs no periodic job lets the tick go, and with it the beacon; the
        // declaration is refused and its owner retracts what stood, as zenoh-pico's is
        // (`vendor/zenoh-pico/src/api/advanced_publisher.c` @ `return _Z_ERR_FAILED_TO_SPAWN_TASK;`).
        self.ticker = Some(
            session
                .engine
                .start_ticker(period_ms, tick)
                .map_err(|_| Z_ERR_FAILED_TO_SPAWN_TASK)?,
        );
        Ok(())
    }

    /// Publish one sample of `kind` through `publisher` on `engine`, its session, by the one put
    /// body every host's advanced publisher takes ([`publish_sample`]): the plain publisher's
    /// `publish` with the block's stamps, the time ordered by the session's times, and the sample
    /// kept in the cache's rows.
    // Out of line: the put and the delete are one body, as zenoh-pico's are one
    // `_z_publisher_put_impl`; inlined, each door carried a copy of the stamps and the retention.
    #[inline(never)]
    pub(crate) fn publish(
        &self,
        publisher: &PlainPublisher,
        engine: &EngineHold,
        payload: &[u8],
        encoding: Option<EncodingRef<'_>>,
        attachment: Option<&[u8]>,
        kind: SampleKind,
    ) -> Result<(), PublishError> {
        let mut options = AdvancedPutOptions::default();
        if let Some(encoding) = encoding {
            options = options.with_encoding_ref(encoding);
        }
        if let Some(attachment) = attachment {
            options = options.with_attachment_lent(attachment);
        }
        let keep = self.cache.as_ref().map(|cache| KeepIn {
            cache: &cache.store,
            engine,
        });
        let zid = engine.session_zid();
        let clock = self.clock.view(EngineHold::as_ref(engine));
        let mut wire = PublishOptions::put();
        pico_publish(&mut wire);
        publish_sample(
            &OnePut {
                keyexpr: publisher.keyexpr(engine),
                payload: SamplePayload::Bytes(payload),
                options,
                kind,
            },
            SampleStamps {
                zid: zid.as_slice(),
                eid: publisher.entity_id(engine),
                counter: self.next.as_ref().map(KeptCounter::get),
                order: NUMBER_ORDER,
            },
            keep.as_ref(),
            || self.time.history_stamp(clock),
            wire,
            |options| {
                match publisher.publish(engine, payload, Some(options)) {
                    code if code == Z_OK => Ok(payload.len()),
                    // Dropped behind a held conduit: the same drop the plain put answers.
                    code if code == Z_ERR_TRANSPORT_TX_FAILED => Err(PublishError::HeldConduit),
                    _ => Err(PublishError::ExceedsCapacity),
                }
            },
        )?;
        if let Some(cache) = &self.cache {
            cache.key_cached.store(true, Ordering::Relaxed);
        }
        Ok(())
    }

    /// Retract `publisher` and everything the block declared on `engine`, their session, in
    /// zenoh-pico's order (`vendor/zenoh-pico/src/api/advanced_publisher.c` @
    /// `z_result_t _ze_undeclare_advanced_publisher_clear(_ze_advanced_publisher_t *pub) {`): the
    /// publisher, the key no cached sample took, the token, the heartbeat's job and its count, the
    /// cache's queryable, its samples, and last the key a cached sample took. One body for an
    /// undeclare and for a declaration refused part way.
    // Out of line: the undeclare and a refused declaration call this one body.
    #[inline(never)]
    pub(crate) fn retract(&mut self, publisher: &PlainPublisher, engine: &EngineHold) {
        publisher.retract(engine);
        let cached_key = self.cache.as_mut().and_then(|cache| {
            let key = cache.key.take();
            if *cache.key_cached.get_mut() {
                key
            } else {
                drop(key);
                None
            }
        });
        if let Some(token) = self.token.take() {
            engine.undeclare_entity(token);
        }
        // The job, whose let-go retracts the beacon: at once when no run is under way, else after
        // the run, which reads only what the job's keep holds; none starts after the job stopped.
        if let Some(ticker) = self.ticker.take() {
            engine.stop_ticker(ticker);
        }
        if let Some(Cache {
            queryable,
            store,
            back,
            ..
        }) = self.cache.take()
        {
            queryable.retract(engine);
            let_go_of(store, engine);
            // The cache reads the program's bytes no more, an answer under way having finished.
            drop(back);
        }
        drop(cached_key);
    }

    /// The number the next sample takes, `None` for a publisher that numbers none.
    #[cfg(all(test, feature = "peer"))]
    pub(crate) fn next_number(&self) -> Option<u32> {
        self.next
            .as_ref()
            .map(|next| next.get().load(Ordering::Relaxed))
    }

    /// Whether the heartbeat's job stands on the session's table.
    #[cfg(all(test, feature = "peer"))]
    pub(crate) fn has_job(&self) -> bool {
        self.ticker.is_some()
    }
}

/// Run the heartbeat's job of the advanced publisher whose state is at `state` once, as the engine
/// runs it: whether a beacon was sent.
///
/// # Safety
/// `state` is a live advanced publisher's state, whose owner holds it.
#[cfg(all(test, feature = "peer"))]
pub(crate) unsafe fn beat_at(state: *const AdvPubState) -> bool {
    // SAFETY: the caller's: the place's kept part stands while its owner holds it.
    unsafe { (*crate::object_slot::kept_at::<AdvPubState, AdvPubKept>(state)).beat() }
}

/// The number of a `_time` selector, read by the C library's own reader as zenoh-pico reads it:
/// `strtod` in the C locale ([`crate::os::strtod_c`]) over a NUL-terminated copy of the literal
/// wz's grammar admitted ([`decimal_text`](wz_session_core::time_range::decimal_text)), so the
/// value is the literal correctly rounded, whatever locale the program set, and the library links
/// no float reader of its own.
#[cfg(all(
    feature = "os-host",
    any(unix, windows),
    feature = "advanced-time-grammar"
))]
fn time_number(text: &str) -> Result<f64, wz_session_core::time_range::FloatError> {
    use wz_session_core::time_range::{decimal_text, Decimal, FloatError};
    let mut written = [0u8; wz_session_core::time_range::DECIMAL_TEXT];
    match decimal_text(text, &mut written)? {
        Decimal::Read(value) => Ok(value),
        Decimal::Written(len) => read_whole(&written, len).ok_or(FloatError::Invalid),
    }
}

/// `strtod` in the C locale over the `len` bytes `written` holds before a NUL: `None` when it
/// stops before their end, or the C locale cannot be made.
#[cfg(all(
    feature = "os-host",
    any(unix, windows),
    feature = "advanced-time-grammar"
))]
fn read_whole(
    written: &[u8; wz_session_core::time_range::DECIMAL_TEXT],
    len: usize,
) -> Option<f64> {
    let mut end: *mut core::ffi::c_char = core::ptr::null_mut();
    // SAFETY: `written` holds a NUL at `len`, so the reader reads inside the array, and `end` is
    // the place the reader writes where it stopped.
    let value = unsafe { crate::os::strtod_c(written.as_ptr().cast(), &mut end) }?;
    (end.cast_const().cast::<u8>() == written.as_ptr().wrapping_add(len)).then_some(value)
}

/// A host whose C library's reader is not named here reads with core's.
#[cfg(all(
    not(all(feature = "os-host", any(unix, windows))),
    feature = "advanced-time-grammar"
))]
use wz_session_core::time_range::core_float as time_number;

/// The most bytes of a duration's text the C library's reader is handed: past them a number's
/// digits round to the same value.
#[cfg(all(feature = "os-host", any(unix, windows)))]
const HEAD_TEXT: usize = 128;

/// The number at the head of a duration's text, read by the C library's `strtod` in the C locale
/// as zenoh-pico's cache reads it ([`wz_ext_pubsub::pico_time_range::HeadRead`]): over a
/// NUL-terminated copy of the text, `0.0` when no number heads it or the C locale cannot be made.
#[cfg(all(feature = "os-host", any(unix, windows)))]
fn time_head(text: &str) -> f64 {
    let mut copy = [0u8; HEAD_TEXT];
    let len = text.len().min(HEAD_TEXT - 1);
    if let (Some(to), Some(from)) = (copy.get_mut(..len), text.as_bytes().get(..len)) {
        to.copy_from_slice(from);
    }
    // SAFETY: `copy` holds a NUL at `len` or after it, so the reader reads inside the array, and
    // a null end is one the reader writes nothing through.
    unsafe { crate::os::strtod_c(copy.as_ptr().cast(), core::ptr::null_mut()) }.unwrap_or(0.0)
}

/// A host whose C library's reader is not named here reads a duration's head with core's.
#[cfg(not(all(feature = "os-host", any(unix, windows))))]
use wz_ext_pubsub::pico_time_range::core_head as time_head;

/// The C library's reader reads a `_time` number as core's does, and refuses what core refuses.
/// Turned red by a literal handed to the reader in another form than the one it reads (the
/// halfway point `1 + 2^-53` and the literals a digit either side of it, which a reading short of
/// their digits rounds the wrong way), or a grammar the platform reader admits more of.
#[cfg(all(
    test,
    feature = "os-host",
    any(unix, windows),
    feature = "advanced-time-grammar"
))]
mod time_number_tests {
    use wz_session_core::time_range::{core_float, DECIMAL_TEXT};

    #[test]
    fn the_c_librarys_reader_reads_a_time_as_core_does() {
        const HALF: &str = "1.00000000000000011102230246251565404236316680908203125";
        let zeros = "0".repeat(DECIMAL_TEXT);
        let long = [
            std::format!("{HALF}{zeros}"),
            std::format!("{HALF}{zeros}1"),
        ];
        let next = f64::from_bits(1.0_f64.to_bits() + 1);
        for (text, value) in [
            (HALF, 1.0),
            (
                "1.00000000000000011102230246251565404236316680908203124",
                1.0,
            ),
            (
                "1.00000000000000011102230246251565404236316680908203126",
                next,
            ),
            (long[0].as_str(), 1.0),
            (long[1].as_str(), next),
        ] {
            assert_eq!(
                super::time_number(text).map(f64::to_bits),
                Ok(value.to_bits()),
                "{text:?} is rounded as its digits say"
            );
        }
        for text in [
            "30",
            "1.5",
            "-0.25",
            "2.5e-3",
            "1e400",
            "4.9e-324",
            "0.30000000000000004",
            "123456789012345678901234567890123456789012345678901234567890",
            "inf",
            "nan",
            "",
            "1,5",
            "0x10",
            " 1",
        ]
        .into_iter()
        .chain([HALF, long[0].as_str(), long[1].as_str()])
        {
            match (super::time_number(text), core_float(text)) {
                (Ok(a), Ok(b)) => assert!(
                    a.to_bits() == b.to_bits() || (a.is_nan() && b.is_nan()),
                    "{text:?}: {a} against {b}"
                ),
                (a, b) => assert_eq!(a.map(f64::to_bits), b.map(f64::to_bits), "{text:?}"),
            }
        }
    }
}

/// The C library's reader reads the number at the head of a duration's text as `strtod` reads it,
/// the text after it unread, as zenoh-pico's cache reads a `_time` duration. Turned red by a
/// reader that refuses the text after the number, or reads it into the number.
#[cfg(all(test, feature = "os-host", any(unix, windows)))]
mod time_head_tests {
    #[test]
    fn the_c_librarys_reader_reads_the_head_of_a_duration() {
        assert_eq!(super::time_head("10ms"), 10.0);
        assert_eq!(super::time_head("-1.5e3s"), -1_500.0);
        assert_eq!(super::time_head("5x"), 5.0);
        assert_eq!(super::time_head("x"), 0.0);
    }
}

/// A time is read with a point whatever locale the program set: under a locale whose radix is
/// `,`, which the plain `strtod` follows (`in_comma_locale` holds that it does), the readers
/// read `1.5` and the grammar's literals as the C locale reads them. Turned red by a reader that
/// follows the program's locale. A Unix host with no such locale installed reads nothing here and
/// says so; every Windows has one.
#[cfg(all(
    test,
    feature = "os-host",
    any(target_os = "linux", target_vendor = "apple", windows)
))]
mod time_locale_tests {
    #[test]
    fn a_time_is_read_with_a_point_whatever_locale_the_program_set() {
        let read =
            crate::os::in_comma_locale(|| (super::time_head("1.5s"), super::time_head("0.25ms")));
        #[cfg(windows)]
        assert!(read.is_some(), "every Windows has the de-DE locale");
        let Some((head, short)) = read else {
            std::eprintln!("no locale with a comma radix on this host: nothing read");
            return;
        };
        assert_eq!(head, 1.5);
        assert_eq!(short, 0.25);
    }

    #[cfg(feature = "advanced-time-grammar")]
    #[test]
    fn a_time_literal_is_read_with_a_point_whatever_locale_the_program_set() {
        let read =
            crate::os::in_comma_locale(|| (super::time_number("2.25"), super::time_number("1e-3")));
        #[cfg(windows)]
        assert!(read.is_some(), "every Windows has the de-DE locale");
        let Some(numbers) = read else {
            std::eprintln!("no locale with a comma radix on this host: nothing read");
            return;
        };
        assert_eq!(numbers, (Ok(2.25), Ok(1e-3)));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A session's caches read a query's `_time` as zenoh-pico's cache does unless its
    /// `advanced-time-grammar` policy is on, and a build without the capability refuses it on.
    /// Turned red by a reading the build alone decides (`reads_time_grammar`).
    #[test]
    fn a_cache_reads_the_time_grammar_only_under_its_policy() {
        use wz_session_core::policy::{AdvancedTimeGrammar, SessionPolicy};
        let mut policy = SessionPolicy::defaults();
        policy
            .select_advanced_time_grammar(AdvancedTimeGrammar::Off)
            .expect("every build admits advanced-time-grammar off");
        assert!(!reads_time_grammar(&policy), "off, as zenoh-pico's cache");
        #[cfg(feature = "advanced-time-grammar")]
        {
            policy
                .select_advanced_time_grammar(AdvancedTimeGrammar::On)
                .expect("a build carrying advanced-time-grammar admits it on");
            assert!(reads_time_grammar(&policy));
        }
        #[cfg(not(feature = "advanced-time-grammar"))]
        assert!(
            policy
                .select_advanced_time_grammar(AdvancedTimeGrammar::On)
                .is_err(),
            "a build without the capability refuses it on"
        );
    }

    /// A heartbeat's job that runs after its publisher's owner let go of the place answers
    /// `false`, which ends it, and sends nothing; while the owner holds the place it goes on, and
    /// its let-go gives the place back. Turned red by a run that reads the place its owner let go
    /// of (`beacon_run` with no `owner_holds`), one that ends a job whose publisher stands, or a
    /// let-go that keeps the place.
    #[cfg(feature = "peer")]
    #[test]
    #[cfg(feature = "link-tcp")]
    fn a_beacon_that_runs_after_its_publisher_went_sends_nothing_and_ends() {
        use crate::object_slot::{keep_entity, retire_entity, Answering, Kind, Slot};
        use crate::session::{
            engine_held, listening_on_loopback, session_handle, z_session_drop, z_session_loan,
            z_session_move,
        };

        let mut session = listening_on_loopback();
        // SAFETY: the session is live and owned by this frame.
        let handle = unsafe { session_handle(z_session_loan(&session)) };
        let engine = engine_held(handle.expect("an open session has its handle")).clone();
        // How many advanced publisher places `engine` has free: each claimed, then all given back.
        let free = |engine: &EngineHold| {
            let claimed: alloc::vec::Vec<Slot<u64>> =
                core::iter::from_fn(|| Slot::<u64>::take_entity(engine, Kind::AdvancedPublisher))
                    .collect();
            claimed.len()
        };
        let places = free(&engine);

        let kept = AdvPubKept {
            next: AtomicU32::new(3),
            ..AdvPubKept::default()
        };
        let object = Slot::take_entity(&engine, Kind::AdvancedPublisher)
            .expect("an advanced publisher's place")
            .fill(Answering::keeping(0u64, kept))
            .cast::<u64>();
        // SAFETY: `object` was filled for an `Answering<u64, AdvPubKept>` just above and its owner
        // holds it; the keep is parted for the job as a declaration parts it.
        let context = unsafe {
            let _parted = keep_entity::<u64, AdvPubKept>(object).into_place();
            object.cast::<c_void>()
        };
        // SAFETY: the job's keep holds the place.
        assert!(
            unsafe { beacon_run::<u64>(context) },
            "the publisher stands"
        );
        // SAFETY: as above.
        let next = unsafe { &(*crate::object_slot::kept_at::<u64, AdvPubKept>(object)).next };
        assert_eq!(next.load(Ordering::Relaxed), 3, "a run takes no number");
        // SAFETY: the owner lets go of `object` once, here.
        unsafe { retire_entity::<u64, AdvPubKept>(object) };
        assert_eq!(free(&engine), places - 1, "the job's keep holds the place");
        // SAFETY: as above.
        assert!(
            !unsafe { beacon_run::<u64>(context) },
            "the publisher is gone"
        );
        // SAFETY: as above, after the last run.
        unsafe { beacon_let_go::<u64>(context) };
        assert_eq!(
            free(&engine),
            places,
            "the job's let-go gave the place back"
        );

        drop(engine);
        // SAFETY: the session is live and owned here, and given up by this call.
        unsafe { z_session_drop(z_session_move(&mut session)) };
    }

    /// A heartbeat publisher on a session whose table of periodic jobs is full is refused with
    /// zenoh-pico's code, its publisher, token and place given back; one with no heartbeat is
    /// declared. Turned red by `declare_rest` declaring without the beacon's job, or keeping its
    /// place after the refusal.
    #[cfg(feature = "peer")]
    #[test]
    #[cfg(feature = "link-tcp")]
    fn a_heartbeat_whose_job_is_refused_refuses_the_declaration() {
        use crate::object_slot::{Kind, Slot};
        use crate::session::{
            listening_on_loopback, session_handle, z_session_drop, z_session_loan, z_session_move,
        };

        /// A job that runs on and reads nothing.
        unsafe fn goes_on(_: *mut c_void) -> bool {
            true
        }

        let mut session = listening_on_loopback();
        // SAFETY: the session is live and owned by this frame.
        let handle = unsafe { session_handle(z_session_loan(&session)) }
            .expect("an open session has its handle");
        let pico = PicoSession::of(handle);
        let free = || {
            let claimed: alloc::vec::Vec<Slot<u64>> = core::iter::from_fn(|| {
                Slot::<u64>::take_entity(pico.engine, Kind::AdvancedPublisher)
            })
            .collect();
            claimed.len()
        };
        let places = free();
        // Every row of the session's table of jobs taken.
        let mut fillers = alloc::vec::Vec::new();
        // SAFETY: the job reads no context and lets nothing go.
        while let Ok(id) = pico.engine.start_ticker(60_000, unsafe {
            Tick::raw(goes_on, core::ptr::null_mut(), None)
        }) {
            fillers.push(id);
        }
        let declare = |heartbeat| {
            let slot = Slot::take_entity(pico.engine, Kind::AdvancedPublisher)
                .expect("an advanced publisher's place");
            let options = BlockOptions {
                sequencing: Sequencing::SequenceNumber,
                cache: None,
                detection: true,
                heartbeat,
                metadata: None,
                links: LinkRestriction::Any,
                time_grammar: false,
                key_gate: OutboundKeyGate::Canon,
            };
            // SAFETY: the slot is a place of the session's, which this frame holds.
            unsafe {
                crate::advanced::declare_advanced_in(
                    slot,
                    pico,
                    "demo/beat/refused",
                    PublisherQos::pico_default(),
                    &options,
                    crate::advanced_block::SessionClocks {
                        clock: handle.ext.clock.clone(),
                        time: handle.ext.time.clone(),
                    },
                    None,
                )
            }
        };
        assert_eq!(
            declare(Some((10, false))).err(),
            Some(Z_ERR_FAILED_TO_SPAWN_TASK)
        );
        assert_eq!(
            free(),
            places,
            "the refused declaration gave its place back"
        );
        let state = declare(None).expect("no heartbeat, no job");
        // SAFETY: the state is live, and let go of once, here.
        unsafe { crate::advanced::free_advanced_publisher(state) };
        assert_eq!(free(), places);

        for id in fillers {
            pico.engine.stop_ticker(id);
        }
        // SAFETY: the session is live and owned here, and given up by this call.
        unsafe { z_session_drop(z_session_move(&mut session)) };
    }

    /// The door's periodic beacon beats before its publisher's first sample, as zenoh-pico's does,
    /// and its sporadic one does not. Turned red by `AdvPubKept::beat` handing zenoh's rule, whose
    /// periodic beacon waits for the first sample.
    #[cfg(feature = "peer")]
    #[test]
    #[cfg(feature = "link-tcp")]
    fn the_doors_periodic_beacon_beats_before_the_first_sample() {
        use crate::session::{
            listening_on_loopback, session_handle, z_session_drop, z_session_loan, z_session_move,
        };

        let mut session = listening_on_loopback();
        // SAFETY: the session is live and owned by this frame.
        let handle = unsafe { session_handle(z_session_loan(&session)) }
            .expect("an open session has its handle");
        let pico = PicoSession::of(handle);
        for (sporadic, beats) in [(false, true), (true, false)] {
            let publisher = PlainPublisher::declare(
                pico,
                "demo/beacon/@adv/pub/1/2/_",
                beacon_qos(sporadic),
                LinkRestriction::Any,
            )
            .expect("the beacon's publisher");
            let kept = AdvPubKept {
                beacon: Some(Beacon {
                    engine: EngineHold::clone(pico.engine),
                    publisher,
                    sporadic,
                    sent: AtomicU32::new(0),
                }),
                ..AdvPubKept::default()
            };
            assert_eq!(kept.beat(), beats, "sporadic: {sporadic}");
        }

        // SAFETY: the session is live and owned here, and given up by this call.
        unsafe { z_session_drop(z_session_move(&mut session)) };
    }

    /// A sporadic heartbeat's publisher is declared blocking and a periodic one with zenoh-pico's
    /// defaults, which drop; the rest of each is the defaults. Turned red by `beacon_qos` declaring
    /// both with the defaults, or the sporadic one blocking past its congestion control.
    #[test]
    fn a_sporadic_beacon_is_declared_blocking_and_a_periodic_one_dropping() {
        use wz_session_core::qos::CongestionControl;
        let defaults = PublisherQos::pico_default().levels();
        let periodic = beacon_qos(false).levels();
        assert_eq!(periodic, defaults);
        assert_eq!(periodic.congestion_control(), CongestionControl::Drop);
        let sporadic = beacon_qos(true).levels();
        assert_eq!(sporadic.congestion_control(), CongestionControl::Block);
        assert_eq!(
            sporadic.with_congestion_control(CongestionControl::Drop),
            defaults,
            "only the congestion control differs"
        );
    }

    /// The one put body numbers the block's samples from its counter, 0, 1, 2 in order, and a block
    /// with no beacon sends none. Turned red by a counter the put does not read, or a beacon from a
    /// block that declared none.
    #[test]
    fn the_counter_numbers_from_zero_and_no_beacon_beats_without_a_publisher() {
        let kept = AdvPubKept::default();
        let mut numbers = [None; 3];
        for number in &mut numbers {
            let sent = publish_sample(
                &OnePut {
                    keyexpr: "demo/numbered",
                    payload: SamplePayload::Bytes(b"x"),
                    options: AdvancedPutOptions::default(),
                    kind: SampleKind::Put,
                },
                SampleStamps {
                    zid: &[0x01],
                    eid: 7,
                    counter: Some(&kept.next),
                    order: NUMBER_ORDER,
                },
                None::<&KeepIn<'_>>,
                || Ok(1),
                PublishOptions::put(),
                |options| {
                    *number = options.source_info.as_ref().map(|source| source.sn);
                    Ok(1)
                },
            );
            assert_eq!(sent, Ok(1));
        }
        assert_eq!(numbers, [Some(0), Some(1), Some(2)]);
        assert!(!kept.beat());
    }

    /// A put refused for want of a time spends a number in the zenoh-pico preset, as zenoh-pico's
    /// publisher takes its number first, and none with `advanced-number-after-time`. Turned red by
    /// the door handing the one order whatever its build names.
    #[test]
    fn a_put_refused_its_time_spends_a_number_as_the_build_says() {
        let next = AtomicU32::new(0);
        let refused = publish_sample(
            &OnePut {
                keyexpr: "demo/numbered",
                payload: SamplePayload::Bytes(b"x"),
                options: AdvancedPutOptions::default(),
                kind: SampleKind::Put,
            },
            SampleStamps {
                zid: &[0x01],
                eid: 7,
                counter: Some(&next),
                order: NUMBER_ORDER,
            },
            None::<&KeepIn<'_>>,
            || Err(PublishError::TimestampExhausted),
            PublishOptions::put(),
            |_| Ok(1),
        );
        assert_eq!(refused, Err(PublishError::TimestampExhausted));
        let spent = u32::from(!cfg!(feature = "advanced-number-after-time"));
        assert_eq!(next.load(Ordering::Relaxed), spent);
    }
}

/// A library without the node clock (`advanced-node-clock`, off in the zenoh-pico preset) holds
/// none for its sessions: an advanced publisher proposes the system clock's time, which the
/// session's times then order, as zenoh-pico's publisher stamps with `z_timestamp_new`, and a
/// `trusted-only` policy has no clock to hold back. The tokio engine holds the clock whatever is
/// named, and a registrable clock brings its own, so the case is the cooperative engine's alone.
#[cfg(all(
    test,
    not(feature = "advanced-node-clock"),
    not(feature = "clock-source")
))]
mod no_node_clock_tests {
    use wz_node_time::node_clock::{DataStamp, NodeHlc, TimestampingEnabled};
    use wz_session_core::policy::SessionPolicy;
    use wz_session_core::WhatAmI;

    /// The session's clock, as its open builds it, is no clock: it takes no memory, stamps
    /// nothing, and tells the publisher to fall back to the system clock. Turned red by the node
    /// clock left in `advanced` (the manifest's `wz-node-time/time-hlc`).
    #[test]
    fn a_session_without_the_node_clock_stamps_from_the_system_clock() {
        let hlc = NodeHlc::for_node_by(
            &[0x11; 16],
            WhatAmI::Peer,
            TimestampingEnabled::all(true),
            &SessionPolicy::defaults(),
            &wz_session_core::limits::RuntimeLimits::BUILD,
        );
        assert_eq!(core::mem::size_of::<NodeHlc>(), 0);
        assert!(!hlc.is_stamping());
        assert_eq!(hlc.data_stamp(), DataStamp::NoClock);
    }
}
