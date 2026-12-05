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

// The cooperative engine is its own type, so its periodic jobs are the trait's methods in scope;
// the tokio engine is a trait object, whose methods need no import.
#[cfg(feature = "engine-tokio")]
use wz_capi_port::QueryableSink;
#[cfg(not(feature = "engine-tokio"))]
use wz_capi_port::Tickers as _;
use wz_capi_port::{EntityRow, QueryRow, Tick, TickerId};
#[cfg(not(feature = "engine-tokio"))]
use wz_ext_pubsub::advanced_cache::CacheRows;
#[cfg(feature = "engine-tokio")]
use wz_ext_pubsub::advanced_cache::CacheStore;
use wz_ext_pubsub::advanced_cache::{CacheConfig, LentCache, Retained, SampleBody};
use wz_ext_pubsub::advanced_contract::AdvancedContract;
use wz_ext_pubsub::advanced_publisher::{
    heartbeat_due, publish_sample, AdvancedPutOptions, NumberOrder, OnePut, SampleKeep,
    SamplePayload, SampleStamps, Sequencing,
};
use wz_session_core::link_restriction::LinkRestriction;
use wz_session_core::publish_options::{PublishError, PublishOptions};
use wz_session_core::query_sink::QueryRef;
#[cfg(feature = "engine-tokio")]
use wz_session_core::query_sink::ReplyOut;
use wz_session_core::reliability::Reliability;
use wz_session_core::sample::{EncodingRef, SampleKind, SourceInfo, TimestampHint};
use wz_session_core::session_init_params::OutboundKeyGate;

use crate::advanced::AdvPubState;
use crate::history_storage::{GiveBack, HistoryStorage};
use crate::last_timestamp::SessionTime;
use crate::session_ext::NodeClockHold;
// The engine's operations, which the cooperative engine's own type reaches through the trait.
#[cfg(not(feature = "engine-tokio"))]
use crate::prelude::*;
use crate::pubsub::{
    z_publisher_options_default, z_publisher_options_t, PlainPublisher, PublisherQos,
};
use crate::query::PlainQueryable;
// A cache's room in the session's ring is the cooperative engine's alone.
#[cfg(not(feature = "engine-tokio"))]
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
    not(feature = "engine-tokio"),
    feature = "peer",
    feature = "config-policy",
    feature = "config-limits"
))]
pub(crate) unsafe fn part_sets(
    block: &Block,
    place: *mut AdvPubState,
    engine: &EngineHold,
) -> [Option<LinkRestriction>; 3] {
    let entity = |row: Option<EntityRow>| {
        row.and_then(|row| {
            wz_capi_port::SessionEngine::entity_link_set(EngineHold::as_ref(engine), row)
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

/// What a cache is made of before its publisher's place stands: rows of its session's ring on the
/// cooperative engine, which reserved the ring at its open, so the cache is data of its publisher's
/// row and a put takes no memory; or a cache over bytes the program lent it alone.
#[cfg(not(feature = "engine-tokio"))]
enum MadeStore {
    Rows(CacheRows),
    Lent(LentCache),
}
/// On the tokio engine, a store on the heap or over the program's bytes, whose sessions keep no
/// ring of cached samples, and whose build keeps a cache's heap form (`cache-heap`).
#[cfg(feature = "engine-tokio")]
type MadeStore = CacheStore;

/// A cache as [`Block::begin`] makes it, and what gives the program's bytes back after it.
pub(crate) struct MadeCache {
    store: MadeStore,
    back: Option<GiveBack>,
}

/// Where a cache's samples lie, as the block reaches them: its rows in the session's ring, or the
/// cache over the program's bytes, which lies in the place's kept part ([`AdvPubKept::lent`]) for
/// the cache's queryable to answer out of.
#[cfg(not(feature = "engine-tokio"))]
#[derive(Clone, Copy)]
enum CacheOf {
    Rows(CacheRows),
    Lent(KeptLent),
}
/// The store on the tokio engine, which its queryable's handler shares.
#[cfg(feature = "engine-tokio")]
type CacheOf = CacheStore;

/// The cache over the program's bytes where it lies in its place's kept part.
#[cfg(not(feature = "engine-tokio"))]
#[derive(Clone, Copy)]
struct KeptLent(NonNull<LentCache>);

// SAFETY: the cache is shareable across threads (its lock guards the bytes), and the place's kept
// part it lies in stands at least as long as the block in the place's object does.
#[cfg(not(feature = "engine-tokio"))]
unsafe impl Send for KeptLent {}
// SAFETY: as `Send`.
#[cfg(not(feature = "engine-tokio"))]
unsafe impl Sync for KeptLent {}

#[cfg(not(feature = "engine-tokio"))]
impl KeptLent {
    /// The cache, which stands while the block holding this does.
    fn get(&self) -> &LentCache {
        // SAFETY: the kept part of the block's place stands while the block does (`Self`).
        unsafe { self.0.as_ref() }
    }
}

/// What an advanced publisher's place keeps past its object for the queryable of its cache and the
/// heartbeat's job, each of which holds a keep of the place: the cache's rows in the session's
/// ring or the cache over the program's bytes, the counter of sequence numbers and the beacon,
/// written once at the declaration before the queryable or the job stands.
#[derive(Default)]
pub(crate) struct AdvPubKept {
    #[cfg(not(feature = "engine-tokio"))]
    cache: Option<CacheRows>,
    /// The cache over the program's bytes, let go of as the publisher is retracted, before the
    /// bytes are given back; a query still on its way then finds it empty.
    #[cfg(not(feature = "engine-tokio"))]
    lent: Option<LentCache>,
    /// Whether the cache's answer reads a query's `_time` range with zenoh's whole grammar
    /// ([`BlockOptions::time_grammar`]).
    #[cfg(not(feature = "engine-tokio"))]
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
#[cfg(not(feature = "engine-tokio"))]
impl crate::object_slot::KeptPast for AdvPubKept {
    const END: Option<unsafe fn(*mut Self)> = Some(end_kept);
}

// The tokio engine's cache is its store, which its handler shares, so the place keeps nothing to
// end.
#[cfg(feature = "engine-tokio")]
impl crate::object_slot::KeptPast for AdvPubKept {}

/// End what an advanced publisher's place keeps as the place goes back: the cache over the
/// program's bytes, whose bytes were given back when the publisher was retracted.
///
/// # Safety
/// `kept` is the kept part of a place going back, read by nothing any more, ended once.
#[cfg(not(feature = "engine-tokio"))]
unsafe fn end_kept(kept: *mut AdvPubKept) {
    // SAFETY: the caller's.
    unsafe { core::ptr::drop_in_place(core::ptr::addr_of_mut!((*kept).lent)) };
}

/// A cache of `config` in `engine`'s session's ring, registered before anything is declared
/// (`Z_ERR_SYSTEM_OUT_OF_MEMORY` when the session keeps no ring or it holds no record), or over
/// the bytes `storage` lends (`Z_EINVAL` for bytes that hold no record, which are given back).
#[cfg(not(feature = "engine-tokio"))]
fn cache_of(
    engine: &EngineHold,
    config: CacheConfig,
    storage: Option<HistoryStorage>,
) -> Result<MadeCache, ZResult> {
    if let Some(HistoryStorage {
        span,
        overflow,
        back,
    }) = storage
    {
        // SAFETY: the door's contract: the bytes are the library's until `back` gives them back,
        // which goes after the cache let them go (`let_go_made`, `Block::retract`).
        let lent = unsafe { LentCache::over(config, overflow, span) }.ok_or(Z_EINVAL)?;
        return Ok(MadeCache {
            store: MadeStore::Lent(lent),
            back: Some(back),
        });
    }
    let ring =
        wz_capi_port::SessionEngine::cache_bytes(&**engine).ok_or(Z_ERR_SYSTEM_OUT_OF_MEMORY)?;
    let mut rows = None;
    ring.with_cache_bytes(&mut |span| rows = CacheRows::register(config, span));
    Ok(MadeCache {
        store: MadeStore::Rows(rows.ok_or(Z_ERR_SYSTEM_OUT_OF_MEMORY)?),
        back: None,
    })
}

/// A cache of `config` on the heap, or over the bytes `storage` lends (`Z_EINVAL` for bytes
/// that hold no record, which are given back).
#[cfg(feature = "engine-tokio")]
fn cache_of(
    engine: &EngineHold,
    config: CacheConfig,
    storage: Option<HistoryStorage>,
) -> Result<MadeCache, ZResult> {
    let _ = engine;
    let Some(HistoryStorage {
        span,
        overflow,
        back,
    }) = storage
    else {
        return Ok(MadeCache {
            store: CacheStore::new(config),
            back: None,
        });
    };
    // SAFETY: as the cooperative form's.
    let lent = unsafe { LentCache::over(config, overflow, span) }.ok_or(Z_EINVAL)?;
    Ok(MadeCache {
        store: CacheStore::lent(config, lent),
        back: Some(back),
    })
}

/// Let go of a cache no queryable answered out of yet, and then give the program's bytes back.
fn let_go_made(made: MadeCache, engine: &EngineHold) {
    let MadeCache { store, back } = made;
    #[cfg(not(feature = "engine-tokio"))]
    {
        match store {
            MadeStore::Rows(rows) => let_go_of(CacheOf::Rows(rows), engine),
            MadeStore::Lent(lent) => {
                lent.let_go();
                drop(lent);
            }
        }
    }
    #[cfg(feature = "engine-tokio")]
    let_go_of(store, engine);
    drop(back);
}

/// The cache as the block reaches it once its place stands: a cache over the program's bytes is
/// moved into the place's kept part, where the cache's queryable reads it.
///
/// # Safety
/// `place` is the object of a live advanced publisher's place, whose owner holds it and whose
/// kept part holds no cache yet.
#[cfg(not(feature = "engine-tokio"))]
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

/// The store, which needs no place on the tokio engine.
///
/// # Safety
/// None beyond the cooperative form's, whose signature this keeps.
#[cfg(feature = "engine-tokio")]
unsafe fn placed(store: MadeStore, place: *mut AdvPubState) -> CacheOf {
    let _ = place;
    store
}

/// Keep a sample a put published in `cache`, with the stamps it went out with: copied into a
/// record of the session's ring under the ring's lock, or of the program's bytes under the cache's.
#[cfg(not(feature = "engine-tokio"))]
fn keep_in(
    cache: &CacheOf,
    engine: &EngineHold,
    body: SampleBody<'_>,
    source_info: Option<&SourceInfo>,
    timestamp: &TimestampHint,
) {
    let rows = match cache {
        CacheOf::Rows(rows) => rows,
        CacheOf::Lent(lent) => {
            lent.get().keep(body, source_info, timestamp);
            return;
        }
    };
    let Some(ring) = wz_capi_port::SessionEngine::cache_bytes(&**engine) else {
        return;
    };
    let mut body = Some(body);
    ring.with_cache_bytes(&mut |span| {
        if let Some(body) = body.take() {
            rows.keep(span, body, source_info, timestamp);
        }
    });
}

/// Keep a sample a put published in `cache`, on the heap or in the program's bytes.
#[cfg(feature = "engine-tokio")]
fn keep_in(
    cache: &CacheOf,
    engine: &EngineHold,
    body: SampleBody<'_>,
    source_info: Option<&SourceInfo>,
    timestamp: &TimestampHint,
) {
    let _ = engine;
    cache.retain(body, source_info, timestamp);
}

/// A block's cache as the one put body keeps a sample in it, through its session's engine.
struct KeepIn<'a> {
    cache: &'a CacheOf,
    engine: &'a EngineHold,
}

impl SampleKeep for KeepIn<'_> {
    fn check_room(&self, body: &SampleBody<'_>) -> Result<(), PublishError> {
        #[cfg(not(feature = "engine-tokio"))]
        let room = match self.cache {
            CacheOf::Rows(rows) => rows.check_room(body),
            CacheOf::Lent(lent) => lent.get().check_room(body),
        };
        #[cfg(feature = "engine-tokio")]
        let room = self.cache.check_room(body);
        room
    }

    fn keep(
        &self,
        body: SampleBody<'_>,
        source_info: Option<&SourceInfo>,
        timestamp: &TimestampHint,
    ) {
        keep_in(self.cache, self.engine, body, source_info, timestamp);
    }

    fn withdraw(&self, body: &SampleBody<'_>) {
        #[cfg(not(feature = "engine-tokio"))]
        if let CacheOf::Lent(lent) = self.cache {
            lent.get().withdraw(body);
        }
        #[cfg(feature = "engine-tokio")]
        self.cache.withdraw(body);
    }
}

/// Let the records of `cache` go: from its session's ring, so their bytes come back to the
/// session's other caches, or from the program's bytes, which the cache then reads no more; a
/// query in flight then finds none.
#[cfg(not(feature = "engine-tokio"))]
fn let_go_of(cache: CacheOf, engine: &EngineHold) {
    match cache {
        CacheOf::Rows(rows) => {
            if let Some(ring) = wz_capi_port::SessionEngine::cache_bytes(&**engine) {
                ring.with_cache_bytes(&mut |span| rows.forget(span));
            }
        }
        CacheOf::Lent(lent) => lent.get().let_go(),
    }
}

/// Let go of `cache`'s samples: on the heap with the last clone, and in the program's bytes at
/// once, whatever clone the queryable's handler still holds.
#[cfg(feature = "engine-tokio")]
fn let_go_of(cache: CacheOf, engine: &EngineHold) {
    let _ = engine;
    cache.let_go();
    drop(cache);
}

/// Declare the cache's queryable on the `@adv` key, answering out of the cache's rows in the
/// session's ring: a plain function over the publisher's place, which the queryable keeps while it
/// stands ([`answer_cache`]), so the answer takes no memory and holds no count of the session.
/// The rows are written in the place's kept part first, so the first query finds them; a cache over
/// the program's bytes lies there already ([`placed`]).
///
/// # Safety
/// `place` is the object of a live advanced publisher's place (`crate::advanced::AdvPubPlace`),
/// whose owner holds it.
#[cfg(not(feature = "engine-tokio"))]
unsafe fn declare_cache_queryable(
    session: PicoSession<'_>,
    keyexpr: &str,
    cache: &CacheOf,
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
        (*kept).time_grammar = options.time_grammar;
        let _parted =
            crate::object_slot::keep_entity::<AdvPubState, AdvPubKept>(place).into_place();
        crate::callbacks::PicoQueryable::raw(
            answer_cache,
            place.cast::<c_void>(),
            Some(let_go_cache_answer),
        )
    };
    // INCOMPLETE, the only honest answer a bounded ring can give.
    PlainQueryable::declare_cache(session, keyexpr, sink, options.links).map_err(|_| Z_ERR_GENERIC)
}

/// Declare the cache's queryable on the `@adv` key, answering out of the heap's samples: one
/// handler, kept in its row, sharing them with the publisher.
///
/// # Safety
/// None beyond the cooperative form's, whose signature this keeps.
#[cfg(feature = "engine-tokio")]
unsafe fn declare_cache_queryable(
    session: PicoSession<'_>,
    keyexpr: &str,
    cache: &CacheOf,
    place: *mut AdvPubState,
    options: &BlockOptions<'_>,
) -> Result<PlainQueryable, ZResult> {
    let _ = place;
    // Weak: the queryable lives in the session, which a strong hold would keep standing through
    // its own declaration.
    let engine = crate::session::EngineHold::downgrade(session.engine);
    let now = wz_node_time::timestamp_source::wall_clock_ntp64;
    #[cfg(feature = "advanced-time-grammar")]
    let sink = if options.time_grammar {
        cache_sink(
            engine,
            cache.query_handler_filtering(
                now,
                wz_ext_pubsub::advanced_cache::TimeGrammar(time_number),
            ),
        )
    } else {
        cache_sink(
            engine,
            cache.query_handler_filtering(
                now,
                wz_ext_pubsub::advanced_cache::PicoTimeReader(time_head),
            ),
        )
    };
    // A build without the grammar is never asked for it (`reads_time_grammar`).
    #[cfg(not(feature = "advanced-time-grammar"))]
    debug_assert!(!options.time_grammar);
    #[cfg(not(feature = "advanced-time-grammar"))]
    let sink = cache_sink(
        engine,
        cache.query_handler_filtering(
            now,
            wz_ext_pubsub::advanced_cache::PicoTimeReader(time_head),
        ),
    );
    PlainQueryable::declare_cache(session, keyexpr, sink, options.links).map_err(|_| Z_ERR_GENERIC)
}

/// The sink of a cache's queryable over the heap, answering each query by `answer` through the
/// row its call is handed, on the session `engine` names; a session that is gone answers nothing.
#[cfg(feature = "engine-tokio")]
fn cache_sink(
    engine: crate::session::EngineHandle,
    answer: impl Fn(&QueryRef<'_>, &mut dyn ReplyOut) + Send + Sync + 'static,
) -> QueryableSink {
    QueryableSink::shared(move |query: &QueryRef<'_>, row: QueryRow| {
        if let Some(engine) = engine.upgrade() {
            let _ = engine.answer_query(row, query.keyexpr, &mut |out| answer(query, out));
        }
    })
}

/// One query of an advanced publisher's cache, answered out of the cache's rows in the session's
/// ring or out of the program's bytes, the wall clock read before the lock is taken. A publisher
/// retracted while the query was on its way let its records go, and the answer finds none.
///
/// # Safety
/// `context` is the object of an advanced publisher's place a keep of which the queryable holds
/// (`declare_cache_queryable`): the place, its kept part and its lender stand.
#[cfg(not(feature = "engine-tokio"))]
unsafe fn answer_cache(context: *mut c_void, view: &QueryRef<'_>, row: QueryRow) {
    let place = context.cast::<AdvPubState>();
    // SAFETY: the caller's: the kept part is read through a shared borrow.
    let grammar =
        unsafe { (*crate::object_slot::kept_at::<AdvPubState, AdvPubKept>(place)).time_grammar };
    #[cfg(feature = "advanced-time-grammar")]
    if grammar {
        let filter = wz_ext_pubsub::advanced_cache::TimeGrammar(time_number);
        // SAFETY: the caller's.
        unsafe { answer_cache_with(place, view, row, &filter) };
        return;
    }
    // A build without the grammar never asks for it (`reads_time_grammar`).
    debug_assert!(!grammar);
    let filter = wz_ext_pubsub::advanced_cache::PicoTimeReader(time_head);
    // SAFETY: the caller's.
    unsafe { answer_cache_with(place, view, row, &filter) };
}

/// [`answer_cache`] with the cache's `_time` reading, `filter`.
///
/// # Safety
/// As [`answer_cache`]'s, for `place`.
#[cfg(not(feature = "engine-tokio"))]
unsafe fn answer_cache_with<F: wz_ext_pubsub::advanced_cache::TimeFilter>(
    place: *mut AdvPubState,
    view: &QueryRef<'_>,
    row: QueryRow,
    filter: &F,
) {
    // SAFETY: the caller's: the kept part is read through a shared borrow, and the engine is the
    // one the place's lender holds, which stands with the place.
    let (lent, cache, engine) = unsafe {
        let kept = crate::object_slot::kept_at::<AdvPubState, AdvPubKept>(place);
        (
            (*kept).lent.as_ref(),
            (*kept).cache,
            crate::object_slot::entity_engine(place.cast_const()),
        )
    };
    let now = wz_node_time::timestamp_source::wall_clock_ntp64();
    if let Some(lent) = lent {
        let _ =
            wz_capi_port::SessionEngine::answer_query(&**engine, row, view.keyexpr, &mut |out| {
                lent.answer(view, &mut *out, now, filter);
            });
        return;
    }
    let Some(cache) = cache else {
        return;
    };
    let Some(ring) = wz_capi_port::SessionEngine::cache_bytes(&**engine) else {
        return;
    };
    let _ = wz_capi_port::SessionEngine::answer_query(&**engine, row, view.keyexpr, &mut |out| {
        ring.with_cache_bytes(&mut |span| cache.answer(span, view, &mut *out, now, filter));
    });
}

/// Whether the cache of the advanced publisher at `place` reads a query's `_time` with zenoh's
/// whole grammar, as its declaration wrote.
///
/// # Safety
/// `place` is the object of a live advanced publisher's place.
#[cfg(all(
    test,
    not(feature = "engine-tokio"),
    feature = "peer",
    feature = "config-policy"
))]
pub(crate) unsafe fn cache_reads_time_grammar(place: *mut AdvPubState) -> bool {
    // SAFETY: the caller's.
    unsafe { (*crate::object_slot::kept_at::<AdvPubState, AdvPubKept>(place)).time_grammar }
}

/// The queryable of an advanced publisher's cache let go of its callback: the keep of the place it
/// held goes, which gives the place back if its owner went first.
///
/// # Safety
/// As [`answer_cache`]'s, called once, after the last call.
#[cfg(not(feature = "engine-tokio"))]
unsafe fn let_go_cache_answer(context: *mut c_void) {
    // SAFETY: the caller's: the keep parted by `declare_cache_queryable` is taken back once, here.
    drop(unsafe {
        crate::object_slot::adopt_keep::<AdvPubState, AdvPubKept>(context.cast::<AdvPubState>())
    });
}

impl Block {
    /// Begin an advanced publisher on `keyexpr`: what can be refused without a declaration is
    /// refused first (an `@adv` key no peer could take, `Z_EINVAL` where the session's outbound key
    /// gate judges keys, as it judges the publisher's own key; a ring with no room for a cache,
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
            // SAFETY: the caller's.
            let queryable = match unsafe {
                declare_cache_queryable(session, adv_keyexpr, &store, place, options)
            } {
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
                // The key a sample holds is the publisher's own declaration, as pico's cached
                // sample copies it; a key whose declaration's count has no room keeps nothing.
                key: publisher
                    .key_copy(session.engine)
                    .ok()
                    .map(|key| Retained::new(Arc::new(key))),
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
    #[cfg(all(test, not(feature = "engine-tokio"), feature = "peer"))]
    pub(crate) fn next_number(&self) -> Option<u32> {
        self.next
            .as_ref()
            .map(|next| next.get().load(Ordering::Relaxed))
    }

    /// Whether the heartbeat's job stands on the session's table.
    #[cfg(all(test, not(feature = "engine-tokio"), feature = "peer"))]
    pub(crate) fn has_job(&self) -> bool {
        self.ticker.is_some()
    }
}

/// Run the heartbeat's job of the advanced publisher whose state is at `state` once, as the engine
/// runs it: whether a beacon was sent.
///
/// # Safety
/// `state` is a live advanced publisher's state, whose owner holds it.
#[cfg(all(test, not(feature = "engine-tokio"), feature = "peer"))]
pub(crate) unsafe fn beat_at(state: *const AdvPubState) -> bool {
    // SAFETY: the caller's: the place's kept part stands while its owner holds it.
    unsafe { (*crate::object_slot::kept_at::<AdvPubState, AdvPubKept>(state)).beat() }
}

/// The number of a `_time` selector, read by the C library's own reader as zenoh-pico reads it:
/// `strtod` over a NUL-terminated copy of the literal wz's grammar admitted
/// ([`decimal_text`](wz_session_core::time_range::decimal_text)), so the value is the literal
/// correctly rounded and the library links no float reader of its own. A reader that stops before
/// the copy's end reads a radix character other than `.` (the locale a program set), and the
/// literal is read again as
/// [`decimal_digits`](wz_session_core::time_range::decimal_digits) writes it, with none.
#[cfg(all(unix, feature = "advanced-time-grammar"))]
fn time_number(text: &str) -> Result<f64, wz_session_core::time_range::FloatError> {
    use wz_session_core::time_range::{decimal_digits, decimal_text, Decimal, FloatError};
    let mut written = [0u8; wz_session_core::time_range::DECIMAL_TEXT];
    let len = match decimal_text(text, &mut written)? {
        Decimal::Read(value) => return Ok(value),
        Decimal::Written(len) => len,
    };
    if let Some(value) = read_whole(&written, len) {
        return Ok(value);
    }
    match decimal_digits(text, &mut written)? {
        Decimal::Read(value) => Ok(value),
        Decimal::Written(len) => read_whole(&written, len).ok_or(FloatError::Invalid),
    }
}

/// `strtod` over the `len` bytes `written` holds before a NUL: `None` when it stops before their
/// end.
#[cfg(all(unix, feature = "advanced-time-grammar"))]
fn read_whole(
    written: &[u8; wz_session_core::time_range::DECIMAL_TEXT],
    len: usize,
) -> Option<f64> {
    let mut end: *mut libc::c_char = core::ptr::null_mut();
    // SAFETY: `written` holds a NUL at `len`, so the reader reads inside the array, and `end` is
    // the place the reader writes where it stopped.
    let value = unsafe { libc::strtod(written.as_ptr().cast(), &mut end) };
    (end.cast_const().cast::<u8>() == written.as_ptr().wrapping_add(len)).then_some(value)
}

/// A host whose C library's reader is not named here reads with core's.
#[cfg(all(not(unix), feature = "advanced-time-grammar"))]
use wz_session_core::time_range::core_float as time_number;

/// The most bytes of a duration's text the C library's reader is handed: past them a number's
/// digits round to the same value.
#[cfg(unix)]
const HEAD_TEXT: usize = 128;

/// The number at the head of a duration's text, read by the C library's `strtod` as zenoh-pico's
/// cache reads it ([`wz_ext_pubsub::pico_time_range::HeadRead`]): over a NUL-terminated copy of
/// the text, `0.0` when no number heads it.
#[cfg(unix)]
fn time_head(text: &str) -> f64 {
    let mut copy = [0u8; HEAD_TEXT];
    let len = text.len().min(HEAD_TEXT - 1);
    if let (Some(to), Some(from)) = (copy.get_mut(..len), text.as_bytes().get(..len)) {
        to.copy_from_slice(from);
    }
    // SAFETY: `copy` holds a NUL at `len` or after it, so the reader reads inside the array, and
    // a null end is one the reader writes nothing through.
    unsafe { libc::strtod(copy.as_ptr().cast(), core::ptr::null_mut()) }
}

/// A host whose C library's reader is not named here reads a duration's head with core's.
#[cfg(not(unix))]
use wz_ext_pubsub::pico_time_range::core_head as time_head;

/// The C library's reader reads a `_time` number as core's does, and refuses what core refuses.
/// Turned red by a literal handed to the reader in another form than the one it reads (the
/// halfway point `1 + 2^-53` and the literals a digit either side of it, which a reading short of
/// their digits rounds the wrong way), or a grammar the platform reader admits more of.
#[cfg(all(test, unix, feature = "advanced-time-grammar"))]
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
#[cfg(all(test, unix))]
mod time_head_tests {
    #[test]
    fn the_c_librarys_reader_reads_the_head_of_a_duration() {
        assert_eq!(super::time_head("10ms"), 10.0);
        assert_eq!(super::time_head("-1.5e3s"), -1_500.0);
        assert_eq!(super::time_head("5x"), 5.0);
        assert_eq!(super::time_head("x"), 0.0);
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
    #[cfg(all(not(feature = "engine-tokio"), feature = "peer"))]
    #[test]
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
    #[cfg(all(not(feature = "engine-tokio"), feature = "peer"))]
    #[test]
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
    #[cfg(all(not(feature = "engine-tokio"), feature = "peer"))]
    #[test]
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
    not(feature = "clock-source"),
    not(feature = "engine-tokio")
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

#[cfg(all(test, feature = "engine-tokio"))]
mod engine_tests {
    use super::*;

    use wz_capi_core::faces::SharedSession;
    use wz_capi_core::runtime::runtime_impl::TokioTime;
    use wz_node_time::node_clock::{NodeHlc, TimestampingEnabled};
    use wz_node_time::timestamp_source::SystemEpoch;
    use wz_session_core::WhatAmI;

    const ZID: [u8; 16] = [0x11; 16];

    /// A session of the tokio engine with no peer.
    fn shared_session() -> Arc<SharedSession> {
        Arc::new(
            SharedSession::new(
                TokioTime::new(),
                ZID.into(),
                wz_session_core::policy::SessionPolicy::defaults(),
            )
            .expect("test host entropy"),
        )
    }

    /// The session's node clock, under the `trusted-only` policy (`true`) or `always` (`false`).
    fn node_clock(trusted_only: bool) -> NodeHlc {
        NodeHlc::for_node_over_source_by(
            &ZID,
            WhatAmI::Peer,
            TimestampingEnabled::all(true),
            SystemEpoch,
            &wz_session_core::policy::SessionPolicy::defaults(),
            &wz_session_core::limits::RuntimeLimits::BUILD,
        )
        .with_trusted_only_stamping(trusted_only)
    }

    /// The advanced publisher `options` ask for on `session`, declared in a place of the session's
    /// as the door declares it ([`crate::advanced::declare_advanced_in`]), with what stood
    /// retracted on a refusal.
    fn declared(
        session: PicoSession<'_>,
        keyexpr: &str,
        options: &BlockOptions<'_>,
        clock: NodeClockHold,
        time: SessionTime,
    ) -> Result<*mut AdvPubState, ZResult> {
        let slot = crate::object_slot::Slot::take_entity(
            session.engine,
            crate::object_slot::Kind::AdvancedPublisher,
        )
        .expect("an advanced publisher's place");
        // SAFETY: the slot is a place of the session's, which the caller holds for the call.
        unsafe {
            crate::advanced::declare_advanced_in(
                slot,
                session,
                keyexpr,
                PublisherQos::pico_default(),
                options,
                SessionClocks { clock, time },
                None,
            )
        }
    }

    /// Let go of the advanced publisher at `state` as its undeclare does.
    fn undeclared(state: *mut AdvPubState) {
        // SAFETY: the state is live, and let go of once, here.
        unsafe { crate::advanced::free_advanced_publisher(state) };
    }

    /// Options for a publisher with no cache, no token and no numbers.
    fn plain_options() -> BlockOptions<'static> {
        BlockOptions {
            sequencing: Sequencing::None,
            cache: None,
            detection: false,
            heartbeat: None,
            metadata: None,
            links: LinkRestriction::Any,
            time_grammar: false,
            key_gate: OutboundKeyGate::Canon,
        }
    }

    /// Every part the block declared is retracted by its one retraction, and the block keeps no
    /// count of the engine: no key its publisher, its cache's queryable or its token declared
    /// stands after it. Turned red by a part the retraction leaves declared, or a block that keeps
    /// a count of the engine beside the cache's ring.
    #[test]
    fn the_blocks_parts_are_retracted_by_its_one_retraction() {
        for cached in [false, true] {
            let shared = shared_session();
            let engine = shared.as_engine();
            let before = Arc::strong_count(&shared);
            let session = PicoSession {
                engine: &engine,
                mode: WhatAmI::Peer,
            };
            let options = BlockOptions {
                sequencing: Sequencing::SequenceNumber,
                cache: cached.then(CacheConfig::default),
                detection: true,
                ..plain_options()
            };
            let state = declared(
                session,
                "demo/pico/retract",
                &options,
                NodeClockHold::over(NodeHlc::default()),
                SessionTime::new(),
            )
            .expect("the declaration is accepted");
            if !cached {
                assert_eq!(
                    Arc::strong_count(&shared),
                    before + 1,
                    "the publisher, the token and the block keep no count; the state keeps one"
                );
            }
            assert!(
                !shared.keyexpr_declarations().is_empty(),
                "the publisher's key and its `@adv` key are declared"
            );
            undeclared(state);
            let left = shared.keyexpr_declarations();
            assert!(
                left.is_empty(),
                "every part was retracted (cached: {cached}): {left:?}"
            );
            assert_eq!(
                Arc::strong_count(&shared),
                before,
                "the cache's ring went with it (cached: {cached})"
            );
        }
    }

    /// A publisher whose `@adv` key is longer than a session stores is refused before anything is
    /// declared: its key is written in place, as long as the longest a session stores, and checked
    /// with the most digits an entity id has before the publisher is declared.
    ///
    /// # Control
    ///
    /// Checking the key after the publisher is declared leaves the publisher's key declared, which
    /// reds the second assertion.
    #[test]
    fn a_publisher_whose_adv_key_does_not_fit_declares_nothing() {
        let shared = shared_session();
        let engine = shared.as_engine();
        // Room for the publisher's own key, none for the `@adv` chunks after it.
        let keyexpr = "k".repeat(wz_session_core::caps::MAX_KEYEXPR_BYTES - 8);
        let refused = declared(
            PicoSession {
                engine: &engine,
                mode: WhatAmI::Peer,
            },
            &keyexpr,
            &plain_options(),
            NodeClockHold::over(NodeHlc::default()),
            SessionTime::new(),
        )
        .err();
        assert_eq!(refused, Some(Z_ERR_GENERIC));
        assert!(
            shared.keyexpr_declarations().is_empty(),
            "nothing was declared for it"
        );
    }

    /// A block of `options` on a session with no peer, whose node clock is `hlc` and whose times
    /// are `time`. The session and its engine are returned so they outlive the publisher.
    fn declared_over(
        hlc: &NodeHlc,
        time: &SessionTime,
    ) -> (Arc<SharedSession>, EngineHold, *mut AdvPubState) {
        let shared = shared_session();
        let engine = shared.as_engine();
        let state = declared(
            PicoSession {
                engine: &engine,
                mode: WhatAmI::Peer,
            },
            "demo/pico/ts",
            &plain_options(),
            NodeClockHold::over(hlc.clone()),
            time.clone(),
        )
        .expect("the declaration is accepted");
        (shared, engine, state)
    }

    /// A put, or a delete, with no value metadata.
    fn put(
        block: &Block,
        publisher: &PlainPublisher,
        engine: &EngineHold,
        kind: SampleKind,
    ) -> Result<(), PublishError> {
        block.publish(publisher, engine, b"x", None, None, kind)
    }

    /// With the policy off, the default and upstream's, a sample is stamped through the session's
    /// last time given: the next time the session gives is after it. Turned red by a put that
    /// stamps past the session's times.
    #[test]
    fn with_the_policy_off_a_sample_takes_the_sessions_next_time() {
        let hlc = node_clock(false);
        let time = SessionTime::new();
        let (_shared, engine, state) = declared_over(&hlc, &time);
        // SAFETY: the state stands until its undeclare below.
        let (publisher, block) = unsafe { (*state).parts() };
        assert_eq!(put(block, publisher, &engine, SampleKind::Put), Ok(()));
        let next = time.give(0).expect("time left");
        assert!(
            next >> 32 > 1_700_000_000,
            "the sample's time, the node clock's over the system clock, is the last given: {}",
            next >> 32
        );
        undeclared(state);
    }

    /// A session that already gave the greatest time there is refuses the sample. Turned red by a
    /// put that sends a time the session did not give.
    #[test]
    fn a_session_with_no_time_left_refuses_a_put_and_a_delete() {
        let hlc = node_clock(false);
        let time = SessionTime::new();
        assert_eq!(time.give(u64::MAX), Some(u64::MAX));
        let (_shared, engine, state) = declared_over(&hlc, &time);
        // SAFETY: the state stands until its undeclare below.
        let (publisher, block) = unsafe { (*state).parts() };
        assert_eq!(
            put(block, publisher, &engine, SampleKind::Put),
            Err(PublishError::TimestampExhausted)
        );
        assert_eq!(
            put(block, publisher, &engine, SampleKind::Del),
            Err(PublishError::TimestampExhausted)
        );
        undeclared(state);
    }

    /// What a test storage's release counted.
    struct Released(core::sync::atomic::AtomicUsize);

    unsafe extern "C" fn count_release(_bytes: *mut c_void, context: *mut c_void) {
        // SAFETY: the tests hand a live `Released`.
        unsafe {
            (*context.cast::<Released>())
                .0
                .fetch_add(1, Ordering::SeqCst)
        };
    }

    /// Storage over `words` that a full cache handles by `overflow`, its release counted in
    /// `released`.
    fn lent(words: &mut [u64], overflow: u8, released: &Released) -> HistoryStorage {
        let storage = crate::history_storage::zext_history_storage_t {
            bytes: words.as_mut_ptr().cast(),
            len: words.len() * 8,
            release: Some(count_release),
            release_context: core::ptr::from_ref(released).cast_mut().cast(),
            overflow,
            reserved: [0; 7],
        };
        // SAFETY: the bundle and its bytes are live, and the bytes outlive the publisher.
        unsafe { crate::history_storage::take(&storage) }
            .expect("storage the door takes")
            .expect("bytes lent")
    }

    /// A publisher whose cache lies in lent bytes that refuse a new sample keeps its depth and
    /// refuses the put past it with nothing sent, and its bytes are released by its undeclare,
    /// once; a declaration that names lent bytes and no cache is refused and releases them before
    /// it answers. Turned red by a lent cache that lets its oldest go, a retraction that does not
    /// give the bytes back, or a refused declaration that keeps them.
    #[test]
    fn a_publisher_in_lent_bytes_refuses_new_past_its_depth_and_gives_them_back() {
        let shared = shared_session();
        let engine = shared.as_engine();
        let session = PicoSession {
            engine: &engine,
            mode: WhatAmI::Peer,
        };
        let released = Released(core::sync::atomic::AtomicUsize::new(0));
        let mut words = vec![0u64; 128];
        let options = BlockOptions {
            sequencing: Sequencing::SequenceNumber,
            cache: Some(CacheConfig {
                max_samples: 2,
                ..CacheConfig::default()
            }),
            ..plain_options()
        };
        let slot = crate::object_slot::Slot::take_entity(
            session.engine,
            crate::object_slot::Kind::AdvancedPublisher,
        )
        .expect("an advanced publisher's place");
        // SAFETY: the slot is a place of the session's, held for the call.
        let state = unsafe {
            crate::advanced::declare_advanced_in(
                slot,
                session,
                "demo/pico/lent",
                PublisherQos::pico_default(),
                &options,
                SessionClocks {
                    clock: NodeClockHold::over(NodeHlc::default()),
                    time: SessionTime::new(),
                },
                Some(lent(
                    &mut words,
                    crate::history_storage::ZEXT_HISTORY_REFUSE_NEW,
                    &released,
                )),
            )
        }
        .expect("the declaration is accepted");
        // SAFETY: the state stands until its undeclare below.
        let (publisher, block) = unsafe { (*state).parts() };
        assert_eq!(put(block, publisher, &engine, SampleKind::Put), Ok(()));
        assert_eq!(put(block, publisher, &engine, SampleKind::Del), Ok(()));
        assert_eq!(
            put(block, publisher, &engine, SampleKind::Put),
            Err(PublishError::ExceedsCacheRoom),
            "the cache keeps what it holds"
        );
        assert_eq!(released.0.load(Ordering::SeqCst), 0, "held while declared");
        undeclared(state);
        assert_eq!(
            released.0.load(Ordering::SeqCst),
            1,
            "given back by the undeclare"
        );

        let slot = crate::object_slot::Slot::take_entity(
            session.engine,
            crate::object_slot::Kind::AdvancedPublisher,
        )
        .expect("an advanced publisher's place");
        // SAFETY: as above.
        let refused = unsafe {
            crate::advanced::declare_advanced_in(
                slot,
                session,
                "demo/pico/lent",
                PublisherQos::pico_default(),
                &plain_options(),
                SessionClocks {
                    clock: NodeClockHold::over(NodeHlc::default()),
                    time: SessionTime::new(),
                },
                Some(lent(
                    &mut words,
                    crate::history_storage::ZEXT_HISTORY_EVICT_OLDEST,
                    &released,
                )),
            )
        };
        assert_eq!(refused.err(), Some(Z_EINVAL));
        assert_eq!(
            released.0.load(Ordering::SeqCst),
            2,
            "released before the answer"
        );
        assert!(
            shared.keyexpr_declarations().is_empty(),
            "nothing was declared"
        );
    }

    /// A history clock set for the session stamps its publisher's samples, even under the
    /// `trusted-only` policy, whose node clock is not yet trusted: the program chose the clock.
    /// Turned red by a put that proposes from the node clock with a history clock set.
    #[test]
    fn a_history_clock_stamps_the_sessions_samples_under_trusted_only() {
        unsafe extern "C" fn at_ten(secs: *mut u64, nanos: *mut u32, _: *mut c_void) -> i8 {
            // SAFETY: the library hands writable places.
            unsafe {
                *secs = 10;
                *nanos = 0;
            }
            0
        }
        let hlc = node_clock(true);
        let time = SessionTime::new();
        let (_shared, engine, state) = declared_over(&hlc, &time);
        // SAFETY: the state stands until its undeclare below.
        let (publisher, block) = unsafe { (*state).parts() };
        assert_eq!(
            put(block, publisher, &engine, SampleKind::Put),
            Err(PublishError::ClockUntrusted)
        );
        // SAFETY: the read touches no context and may be called from any thread.
        time.set_history_clock(Some(unsafe {
            crate::last_timestamp::HistoryClock::new(at_ten, core::ptr::null_mut())
        }));
        assert_eq!(put(block, publisher, &engine, SampleKind::Put), Ok(()));
        assert_eq!(
            time.give(0),
            Some((10u64 << 32) + 1),
            "the sample took the history clock's time"
        );
        undeclared(state);
    }

    /// `trusted-only` refuses a sample until the host reports the clock synchronised, and takes
    /// no time from the session for it; after the report the sample goes out. Turned red by the
    /// wall clock standing in for a withheld stamp.
    #[test]
    fn a_trusted_only_session_refuses_a_sample_until_its_clock_is_trusted() {
        let hlc = node_clock(true);
        let time = SessionTime::new();
        let (_shared, engine, state) = declared_over(&hlc, &time);
        // SAFETY: the state stands until its undeclare below.
        let (publisher, block) = unsafe { (*state).parts() };
        assert_eq!(
            put(block, publisher, &engine, SampleKind::Put),
            Err(PublishError::ClockUntrusted)
        );
        assert_eq!(
            put(block, publisher, &engine, SampleKind::Del),
            Err(PublishError::ClockUntrusted)
        );
        assert_eq!(time.give(0), Some(1), "the refused samples took no time");
        assert!(hlc.report_sync_acquired());
        assert_eq!(put(block, publisher, &engine, SampleKind::Put), Ok(()));
        assert!(
            time.give(0).expect("time left") > 2,
            "the sample took a time"
        );
        undeclared(state);
    }
}
