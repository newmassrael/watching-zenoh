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
//! The block is that: data beside a publisher ([`WriteFilter`]), declared by the plain declarations of this
//! crate, sent through the plain publisher's own `publish`, and retracted in zenoh-pico's order. The
//! session's engine is not kept here: every call is handed the one the row's place reaches.

use core::ffi::c_void;
use core::ptr::NonNull;
use core::sync::atomic::{AtomicBool, AtomicU32, Ordering};

#[cfg(feature = "advanced-lent-storage")]
use crate::lent::GiveBack;
use wz_capi_port::Tickers as _;
use wz_capi_port::{EntityRow, QueryRow, Tick, TickerId};
// How the cache reads a query's `_time`: either way, chosen per query, or in a build without zenoh's
// grammar as zenoh-pico's cache reads it.
#[cfg(feature = "advanced-lent-storage")]
use wz_ext_pubsub::advanced_cache::CacheMemory;
use wz_ext_pubsub::advanced_cache::CacheMemoryAt;
#[cfg(feature = "advanced-time-grammar")]
use wz_ext_pubsub::advanced_cache::ChosenTime as CacheTime;
#[cfg(not(feature = "advanced-time-grammar"))]
use wz_ext_pubsub::advanced_cache::PicoTimeReader as CacheTime;
#[cfg(feature = "replay-cache")]
use wz_ext_pubsub::advanced_cache::{Answer, Owes};
use wz_ext_pubsub::advanced_cache::{CacheConfig, CacheIn, Overflow};
use wz_ext_pubsub::advanced_contract::AdvancedContract;
use wz_ext_pubsub::advanced_publisher::{
    heartbeat_due, publish_sample, AdvancedPutOptions, NumberOrder, OnePut, SamplePayload,
    SampleStamps, Sequencing,
};
use wz_session_core::link_restriction::EntityLinks;
use wz_session_core::publish_options::{PublishError, PublishOptions};
use wz_session_core::query_sink::QueryRef;
use wz_session_core::reliability::Reliability;
use wz_session_core::sample::SampleKind;

use crate::advanced::AdvPubState;
#[cfg(feature = "advanced-lent-storage")]
use crate::history_storage::HistoryStorage;
use crate::pubsub::{declare_publisher_part, z_publisher_options_default, z_publisher_options_t};
use crate::query::PlainQueryable;
#[cfg(feature = "advanced-lent-storage")]
use crate::result::Z_EINVAL;
use crate::result::{
    ZResult, Z_ERR_FAILED_TO_SPAWN_TASK, Z_ERR_GENERIC, Z_ERR_SYSTEM_OUT_OF_MEMORY,
    Z_ERR_TIMESTAMP_GENERATION_FAILED, Z_OK,
};
use crate::session::EngineHold;
use crate::session_ext::NodeClockHold;
use crate::session_value::TimeHold;
use crate::write_filter::{PicoSession, WriteFilter};

/// The `@adv` key of the publisher of id `eid` on `keyexpr` of the session `engine`, its samples
/// sequenced by number and with no metadata, as its declaration writes it (`write_own_key`). For
/// a test whose closed key set must hold the key.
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
    feature = "multi-thread",
    feature = "connectivity",
    feature = "time-base"
))]
pub(crate) fn sequenced_adv_key(
    engine: &EngineHold,
    keyexpr: &str,
    eid: u32,
) -> alloc::string::String {
    let mut key = AdvKey::new();
    wz_ext_pubsub::advanced_ke::write_entity_adv_ke(
        &mut key,
        AdvancedContract::ZenohPico,
        keyexpr,
        wz_ext_pubsub::advanced_ke::KE_ADV_PUB,
        engine.session_zid().as_slice(),
        Some(eid),
        None,
    );
    key.finish().expect("a key a session stores").into()
}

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
    feature = "multi-thread",
    feature = "connectivity",
    feature = "time-base"
))]
pub(crate) unsafe fn part_sets(
    block: &Block,
    place: *mut AdvPubState,
    engine: &EngineHold,
) -> [Option<wz_session_core::link_restriction::LinkRestriction>; 3] {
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
    pub(crate) links: EntityLinks,
    /// Whether the cache reads a query's `_time` range with zenoh's whole grammar, as its
    /// session's `advanced-time-grammar` policy says ([`reads_time_grammar`]), or as
    /// zenoh-pico's cache reads it.
    pub(crate) time_grammar: bool,
    /// The wait of each link's gate on the cache's queryable (`link-history-gate`): a link that
    /// comes up after the declaration carries none of the publisher's puts until that queryable
    /// answered a query of it or this many milliseconds passed. `None`: no link is gated.
    #[cfg(feature = "link-history-gate")]
    pub(crate) link_history: Option<core::num::NonZeroU32>,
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

/// The block beside an advanced publisher's plain publisher.
pub(crate) struct Block {
    /// How the session's node clock is reached, which proposes each sample's time.
    clock: NodeClockHold,
    /// Every time the session gives, which orders each sample's time, as a program's
    /// `z_timestamp_new` is ordered: where the session's value keeps them.
    time: TimeHold,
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
    store: CacheIn,
    /// The publisher's declaration as a cached sample holds it, asked once at the declaration so a
    /// put makes nothing to hold it with: a hold placed, as the samples lie in the session's own
    /// memory (`crate::keyexpr::PlacedHold`). The answer names the samples with the text the
    /// place keeps.
    key: Option<crate::keyexpr::PlacedHold>,
    /// Whether the cache kept a sample: a key no sample took goes with the publisher, as
    /// zenoh-pico's does, and one a sample took goes after the cache.
    key_cached: AtomicBool,
    /// What gives a program's bytes back once the cache lent them reads them no more.
    #[cfg(feature = "advanced-lent-storage")]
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
    /// The session's engine, reached as everything in the place reaches it: uncounted.
    engine: crate::session::EngineUnder,
    publisher: WriteFilter,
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
        // Sent under a hold of the session taken for the send, as every send of a closure is:
        // none once the session closed or its last holder let go, and then nothing is sent.
        // SAFETY: the engine stands while the place the beacon lies in does (`Beacon::engine`).
        let Some(engine) = (unsafe { EngineHold::hold_at(beacon.engine.as_ptr()) }) else {
            return false;
        };
        let mut options = beacon_options();
        // A failed send is not the job's end: the next run sends again.
        let _ = beacon.publisher.publish(&engine, &payload, &mut options);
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
fn beacon_declared(sporadic: bool) -> z_publisher_options_t {
    let mut options = core::mem::MaybeUninit::<z_publisher_options_t>::uninit();
    // SAFETY: the default writes every field of the options.
    let mut options = unsafe {
        z_publisher_options_default(options.as_mut_ptr());
        options.assume_init()
    };
    if sporadic {
        options.congestion_control = crate::qos::Z_CONGESTION_CONTROL_BLOCK;
    }
    options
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

/// A cache as [`Block::begin`] makes it, in the memory it lies in from its declaration on, and what
/// gives the program's bytes back after it.
pub(crate) struct MadeCache {
    store: CacheIn,
    #[cfg(feature = "advanced-lent-storage")]
    back: Option<GiveBack>,
}

/// What an advanced publisher's place keeps past its object for the queryable of its cache and the
/// heartbeat's job, each of which holds a keep of the place: the cache, the memory over the
/// program's bytes it lies in where it does not lie in its session's, the counter of sequence
/// numbers and the beacon, written once at the declaration before the queryable or the job
/// stands.
#[derive(Default)]
pub(crate) struct AdvPubKept {
    cache: Option<CacheIn>,
    /// The memory over the program's bytes, which are let go of as the publisher is
    /// retracted, before the bytes are given back; a query still on its way then finds the cache
    /// empty.
    #[cfg(feature = "advanced-lent-storage")]
    pub(crate) lent: Option<CacheMemory>,
    /// The publisher's key as the cache's answer names its samples, written before the queryable
    /// stands and kept until the place goes back, since a query on its way reads it after the
    /// publisher is retracted. It holds the key's text alone: the declaration goes with the hold
    /// the block's cache keeps, in zenoh-pico's order ([`Block::retract`]).
    key: Option<crate::keyexpr::PlacedKey>,
    /// Whether the cache's answer reads a query's `_time` range with zenoh's whole grammar
    /// ([`BlockOptions::time_grammar`]).
    time_grammar: bool,
    /// The publisher's entity, which the cache's answers name where its samples say no number: their
    /// asker tells one publisher of the node from another by it. Zero of a numbered one, whose samples
    /// name it themselves.
    answers_as: u32,
    /// The number the next sample takes, which the block's puts take ([`KeptCounter`]) and the
    /// heartbeat's job reads.
    next: AtomicU32,
    /// The heartbeat's beacon, taken out by the job's let-go ([`beacon_let_go`]).
    beacon: Option<Beacon>,
    /// The node the session runs once a link has room for the rest of an answer of the cache's
    /// ([`cache_room_came`]), one for all of them, written before the queryable stands.
    #[cfg(feature = "replay-cache")]
    room: Option<wz_capi_port::AfterAnswer>,
    /// Whose turn it is to go on with those answers ([`cache_room_came`]).
    #[cfg(feature = "replay-cache")]
    turn: wz_session_core::after_answer::RoomTurn,
    /// The publisher was let go of: its cache owes nothing from here ([`Block::end_answers`]).
    #[cfg(feature = "replay-cache")]
    ended: AtomicBool,
}

// The cache and the counter are plain data, and the beacon goes with the job that reads it; the
// memory over the program's bytes holds a lock, which the place ends as it goes back, as the
// queryable that reads it may hold the place last.
impl crate::object_slot::KeptPast for AdvPubKept {
    const END: Option<unsafe fn(*mut Self)> = Some(end_kept);
}

/// End what an advanced publisher's place keeps as the place goes back: the memory over the
/// program's bytes, which were given back when the publisher was retracted, and the key its
/// answers named their samples with.
///
/// # Safety
/// `kept` is the kept part of a place going back, or of one whose publisher was refused before it
/// stood, read by nothing any more, ended once.
// Out of line: a place going back and a refused declaration end it through this one body.
#[inline(never)]
pub(crate) unsafe fn end_kept(kept: *mut AdvPubKept) {
    // SAFETY: the caller's.
    unsafe {
        #[cfg(feature = "advanced-lent-storage")]
        core::ptr::drop_in_place(core::ptr::addr_of_mut!((*kept).lent));
        core::ptr::drop_in_place(core::ptr::addr_of_mut!((*kept).key));
    }
}

/// The cache of an advanced publisher under declaration, until its block takes it: the bytes a
/// program lends it, until the cache is made over them, then the cache made. Dropped with the
/// bytes in it, it gives them back; a cache in it is let go of by [`Self::let_go`] alone.
pub(crate) struct PendingCache {
    #[cfg(feature = "advanced-lent-storage")]
    storage: Option<HistoryStorage>,
    made: Option<MadeCache>,
}

impl PendingCache {
    /// Nothing made yet, over the bytes `storage` lends if any.
    pub(crate) fn of(
        #[cfg(feature = "advanced-lent-storage")] storage: Option<HistoryStorage>,
    ) -> Self {
        Self {
            #[cfg(feature = "advanced-lent-storage")]
            storage,
            made: None,
        }
    }

    /// Let go of the cache the block has not taken, on the one way out of a refused declaration;
    /// nothing for one that made none, or whose block took it.
    pub(crate) fn let_go(&mut self) {
        if let Some(made) = self.made.take() {
            let_go_of(
                made.store,
                #[cfg(feature = "advanced-lent-storage")]
                made.back,
            );
        }
    }
}

/// A cache of `config` in the memory `engine`'s session keeps for its caches, declared there before
/// anything else is (`Z_ERR_SYSTEM_OUT_OF_MEMORY` when the session keeps none or it has no block
/// free for the cache's queue), or over the bytes `storage` lends ([`memory_over_lent`]).
///
/// # Safety
/// As [`memory_over_lent`]'s, for lent bytes.
unsafe fn cache_of(
    engine: &EngineHold,
    config: CacheConfig,
    #[cfg(feature = "advanced-lent-storage")] storage: Option<HistoryStorage>,
    #[cfg(feature = "advanced-lent-storage")] lent_at: &mut Option<CacheMemory>,
) -> Result<MadeCache, ZResult> {
    #[cfg(feature = "advanced-lent-storage")]
    if let Some(storage) = storage {
        #[cfg(feature = "session-counts")]
        let value = crate::session_value::SessionValue::of(engine)?;
        // SAFETY: the caller's.
        let (memory, overflow, back) = unsafe { memory_over_lent(storage, lent_at) }?;
        // SAFETY: the memory lies in a place of the session's, which stands no longer than its value.
        #[cfg(feature = "session-counts")]
        unsafe {
            memory.get().count_in(NonNull::from(value.history()))
        };
        return cache_in(memory, config, overflow, Some(back), Z_EINVAL);
    }
    let memory = EngineHold::as_ref(engine)
        .claim_place((), crate::session_places::PicoPlaces::cache_memory)
        .ok_or(Z_ERR_SYSTEM_OUT_OF_MEMORY)?;
    // zenoh-pico's cache lets its own oldest sample go for a new one.
    cache_in(
        memory,
        config,
        Overflow::EvictOldest,
        #[cfg(feature = "advanced-lent-storage")]
        None,
        Z_ERR_SYSTEM_OUT_OF_MEMORY,
    )
}

/// A cache of `config` declared in `memory`, refused with `full` where it has no block for the
/// cache's queue; the bytes the program lent for it go back through `back`, on a refusal at once.
// Out of line: a cache in the session's memory and one over lent bytes are declared by this one body.
#[inline(never)]
fn cache_in(
    memory: CacheMemoryAt,
    config: CacheConfig,
    overflow: Overflow,
    #[cfg(feature = "advanced-lent-storage")] back: Option<GiveBack>,
    full: ZResult,
) -> Result<MadeCache, ZResult> {
    let rows = memory.get().declare(config, overflow).ok_or(full)?;
    Ok(MadeCache {
        store: CacheIn::new(rows, memory),
        #[cfg(feature = "advanced-lent-storage")]
        back,
    })
}

/// The memory over the bytes `storage` lends (`Z_EINVAL` for bytes too few for a sample, which are
/// given back), with what the cache there does with a sample it has no room for and what gives the
/// bytes back. It is made in `lent_at`, where the place keeps it, so the cache reaches it there from
/// the first.
///
/// # Safety
/// `lent_at` lies in the place of the publisher the cache is of and holds none; the memory made
/// there stands, unmoved, while the cache is reached.
#[cfg(feature = "advanced-lent-storage")]
unsafe fn memory_over_lent(
    storage: HistoryStorage,
    lent_at: &mut Option<CacheMemory>,
) -> Result<(CacheMemoryAt, Overflow, GiveBack), ZResult> {
    let HistoryStorage {
        lent,
        overflow,
        back,
    } = storage;
    // SAFETY: the door's contract: the bytes are the library's until `back` gives them back,
    // which goes after the memory let them go (`let_go_of`).
    let memory = lent_at.insert(unsafe { CacheMemory::lent(lent.span()) }.ok_or(Z_EINVAL)?);
    // SAFETY: the caller's: the memory stays where it was made just above while it is reached.
    let memory = unsafe { CacheMemoryAt::new(NonNull::from(memory)) };
    Ok((memory, overflow, back))
}

/// Let the samples of `cache` go, so their blocks and its queue's come back to the session's other
/// caches, or, for a cache over the program's bytes, which `back` gives back, let the bytes go and
/// give them back: a query in flight then finds no sample, and an answer under way has finished.
// Out of line: a refused declaration and the publisher's retraction let a cache go through this
// one body.
#[inline(never)]
fn let_go_of(cache: CacheIn, #[cfg(feature = "advanced-lent-storage")] back: Option<GiveBack>) {
    cache.retract();
    #[cfg(feature = "advanced-lent-storage")]
    if let Some(back) = back {
        cache.let_memory_go();
        drop(back);
    }
}

/// Declare the cache's queryable on the `@adv` key, answering out of `cache`: a plain function over
/// the publisher's place, which the queryable keeps while it stands ([`answer_cache`]), so the
/// answer takes no memory and holds no count of the session. The cache is written in the place's
/// kept part first, so the first query finds it.
///
/// # Safety
/// `place` is the object of a live advanced publisher's place (`crate::advanced::AdvPubPlace`),
/// whose owner holds it.
unsafe fn declare_cache_queryable(
    session: PicoSession<'_>,
    keyexpr: &str,
    cache: CacheIn,
    sample_key: crate::keyexpr::PlacedKey,
    place: *mut AdvPubState,
    (options, eid): (&BlockOptions<'_>, u32),
) -> Result<PlainQueryable, ZResult> {
    // SAFETY: the caller's: the kept part lies in the place, written once here before anything
    // reads it; the keep taken for the queryable holds the place until `let_go_cache_answer`
    // takes it back, once, and `answer_cache` reads the place only while it is held.
    let sink = unsafe {
        let kept = crate::object_slot::kept_at::<AdvPubState, AdvPubKept>(place);
        (*kept).cache = Some(cache);
        (*kept).key = Some(sample_key);
        (*kept).time_grammar = options.time_grammar;
        if options.sequencing != Sequencing::SequenceNumber {
            (*kept).answers_as = eid;
        }
        #[cfg(feature = "replay-cache")]
        core::ptr::addr_of_mut!((*kept).room).write(Some(wz_capi_port::AfterAnswer::awaiting(
            cache_room_came,
            place.cast::<c_void>(),
            wz_capi_port::Awaited::Room,
        )));
        let _parted =
            crate::object_slot::keep_entity::<AdvPubState, AdvPubKept>(place).into_place();
        crate::callbacks::PicoQueryable::raw(
            answer_cache,
            place.cast::<c_void>(),
            Some(let_go_cache_answer),
        )
    };
    // INCOMPLETE, the only honest answer a bounded cache can give.
    PlainQueryable::declare_cache(session, keyexpr, sink, options.links)
}

/// One query of an advanced publisher's cache, answered out of the memory the cache lies in, the
/// wall clock read before its lock is taken. A publisher retracted while the query was on its way let its records go, and the answer finds none.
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
        CacheTime::Grammar(wz_ext_pubsub::advanced_cache::TimeGrammar(time_number))
    } else {
        CacheTime::Pico(wz_ext_pubsub::advanced_cache::PicoTimeReader(time_head))
    };
    #[cfg(not(feature = "advanced-time-grammar"))]
    let filter = {
        // A build without the grammar never asks for it (`reads_time_grammar`).
        debug_assert!(!grammar);
        CacheTime(time_head)
    };
    // SAFETY: the caller's.
    unsafe { answer_cache_with(place, view, row, &filter) };
}

/// Answer the query `row` names as the publisher `eid` ([`AdvPubKept::answers_as`]), and as nobody for zero.
fn answer_by(
    engine: &crate::session::Engine,
    row: QueryRow,
    query_key: &str,
    eid: u32,
    write: &mut dyn FnMut(&mut dyn wz_session_core::query_sink::ReplyOut),
) -> Result<(), wz_session_core::query_sink::ReplyError> {
    if eid == 0 {
        wz_capi_port::answer_query(engine, row, query_key, write)
    } else {
        wz_capi_port::answer_as(engine, row, query_key, eid, write)
    }
}

/// [`answer_cache`] with the cache's `_time` reading, `filter`.
///
/// # Safety
/// As [`answer_cache`]'s, for `place`.
unsafe fn answer_cache_with(
    place: *mut AdvPubState,
    view: &QueryRef<'_>,
    row: QueryRow,
    filter: &CacheTime,
) {
    // SAFETY: the caller's: the kept part is read through a shared borrow, and the engine is the
    // one the place's lender holds, which stands with the place.
    let (cache, key, by, engine) = unsafe {
        let kept = crate::object_slot::kept_at::<AdvPubState, AdvPubKept>(place);
        (
            (*kept).cache,
            (*kept).key.as_ref(),
            (*kept).answers_as,
            crate::object_slot::entity_engine(place.cast_const()),
        )
    };
    // Written before the queryable stood, so a query finds them.
    let (Some(cache), Some(key)) = (cache, key.map(crate::keyexpr::PlacedKey::literal)) else {
        return;
    };
    let now = wz_node_time::timestamp_source::wall_clock_ntp64();
    #[cfg(not(feature = "replay-cache"))]
    let _ = answer_by(engine, row, view.keyexpr, by, &mut |out| {
        cache.answer(key, view, &mut *out, now, filter);
    });
    #[cfg(feature = "replay-cache")]
    {
        use wz_capi_port::SessionApi;
        let engine: &crate::session::Engine = engine;
        // SAFETY: the caller's, as above.
        let kept = unsafe { &*crate::object_slot::kept_at::<AdvPubState, AdvPubKept>(place) };
        let mut went = Answer::Whole;
        let _ = answer_by(engine, row, view.keyexpr, by, &mut |out| {
            went = cache.answer_owing(
                &|| kept.stands(),
                key,
                view,
                &mut *out,
                (now, filter),
                // Called in the query's callback, where a keep of it is made.
                &|| SessionApi::keep_query(engine, row).ok().flatten(),
            );
        });
        // SAFETY: the caller's, and this turn's.
        unsafe { answer_later(place, engine, row, went) };
    }
}

/// See to the rest of an answer to the query `row` names, which `went` as far as its link took it: the
/// cache goes on with it in the runs the session makes once that link has room ([`cache_room_came`]). A
/// query whose room the session tells nothing of (no link brought it, or its link is gone) is sent here
/// what it takes, each sample refused passed over. An answer whose rest is not kept is given up, and its
/// requester told so.
///
/// # Safety
/// As [`answer_cache`]'s, for `place`, whose session's engine is `engine`.
#[cfg(feature = "replay-cache")]
unsafe fn answer_later(
    place: *mut AdvPubState,
    engine: &crate::session::Engine,
    row: QueryRow,
    went: Answer,
) {
    use wz_capi_port::SessionApi;
    match went {
        Answer::Whole => {}
        Answer::Owed(held) => {
            // SAFETY: the caller's: the kept part is read through a shared borrow.
            let ended = unsafe {
                let kept = &*crate::object_slot::kept_at::<AdvPubState, AdvPubKept>(place);
                !wait_for_room(place, engine, held) && kept.go_on(engine, held, false).is_some()
            };
            if ended {
                SessionApi::release_query(engine, held);
            }
        }
        Answer::Short(held) => {
            SessionApi::give_up_answer(engine, held.unwrap_or(row));
            if let Some(held) = held {
                SessionApi::release_query(engine, held);
            }
        }
    }
}

/// Have the session run [`cache_room_came`] once the link of the query `row` names has room again, or is
/// gone; `false` where it runs nothing for it.
///
/// # Safety
/// As [`answer_cache`]'s, for `place`, whose session's engine is `engine`.
#[cfg(feature = "replay-cache")]
unsafe fn wait_for_room(
    place: *mut AdvPubState,
    engine: &crate::session::Engine,
    row: QueryRow,
) -> bool {
    use wz_capi_port::AfterRefused;
    // SAFETY: the caller's: the node lies in the place, which the keep parted here holds until the run
    // made for this wait takes it back, or this does where none is made.
    unsafe {
        let kept = &*crate::object_slot::kept_at::<AdvPubState, AdvPubKept>(place);
        let Some(node) = kept.room.as_ref().map(NonNull::from) else {
            return false;
        };
        let _parted =
            crate::object_slot::keep_entity::<AdvPubState, AdvPubKept>(place).into_place();
        let waits = wz_capi_port::SessionApi::after_answer(engine, row, node);
        if waits.is_err() {
            drop(crate::object_slot::adopt_keep::<AdvPubState, AdvPubKept>(
                place,
            ));
        }
        // Refused as waited for already: another link's room came first, and this one's comes yet.
        matches!(waits, Ok(()) | Err(AfterRefused::Waits))
    }
}

/// A run the session makes once a link has room for the rest of an answer of the cache's: every answer it
/// owes goes on, as the session does not say whose link it is. One made while another is under way, from
/// inside it or on another thread, is left to that one, and what came past its rounds is handed on by an
/// ask for the room of each answer left ([`RoomTurn`](wz_session_core::after_answer::RoomTurn)).
///
/// # Safety
/// `context` is the object of an advanced publisher's place, a keep of which was parted for this run
/// ([`wait_for_room`]).
#[cfg(feature = "replay-cache")]
unsafe extern "C" fn cache_room_came(context: *mut c_void) {
    let place = context.cast::<AdvPubState>();
    // SAFETY: the caller's: the keep holds the place, its kept part and its lender for the run, whose
    // engine is the one that makes it.
    let _held = unsafe { crate::object_slot::adopt_keep::<AdvPubState, AdvPubKept>(place) };
    // SAFETY: as above.
    let (kept, engine): (_, &crate::session::Engine) = unsafe {
        (
            &*crate::object_slot::kept_at::<AdvPubState, AdvPubKept>(place),
            crate::object_slot::entity_engine(place.cast_const()),
        )
    };
    // SAFETY: as above, for both.
    let go_on = |hands| unsafe { answers_go_on(place, kept, engine, hands) };
    if kept.turn.rounds(|| go_on(false)) {
        go_on(true);
    }
}

/// Go on with every answer the cache of `kept` owes, as far as the link of each has room
/// ([`cache_room_came`]); with `hands`, those alone whose link's room the session does not tell of, the
/// others left to the runs it makes for them.
///
/// # Safety
/// `place` is an advanced publisher's, held by the caller, `kept` its kept part and `engine` its session's.
#[cfg(feature = "replay-cache")]
unsafe fn answers_go_on(
    place: *mut AdvPubState,
    kept: &AdvPubKept,
    engine: &crate::session::Engine,
    hands: bool,
) {
    use wz_capi_port::SessionApi;
    let Some(cache) = kept.cache else {
        return;
    };
    let stands = || kept.stands();
    let mut came = true;
    while let Some(row) = cache.next_ready(&stands, came) {
        came = false;
        // SAFETY: the caller's.
        if hands && unsafe { wait_for_room(place, engine, row) } {
            continue;
        }
        // The replies are made with the cache's memory held, which a run of the program's may put into.
        let mut went = None;
        // SAFETY: the caller's.
        SessionApi::answer_kept(engine, row, &mut || {
            went = unsafe { kept.go_on(engine, row, true) }
        });
        let ended = match went {
            Some(Owes::Nothing) => true,
            Some(Owes::Still) => {
                // SAFETY: the caller's.
                let waits = unsafe { wait_for_room(place, engine, row) };
                let over = !waits && cache.owes_no_more(&stands, row);
                if over {
                    SessionApi::give_up_answer(engine, row);
                }
                over
            }
            None => false,
        };
        if ended {
            SessionApi::release_query(engine, row);
        }
    }
}

#[cfg(feature = "replay-cache")]
impl AdvPubKept {
    /// Whether the publisher's cache stands, read under its memory's lock.
    fn stands(&self) -> bool {
        !self.ended.load(Ordering::Relaxed)
    }

    /// Go on with what the cache owes the query `row` names ([`CacheIn::go_on`]).
    ///
    /// # Safety
    /// The kept part is of an advanced publisher's place, whose session's engine is `engine`.
    unsafe fn go_on(
        &self,
        engine: &crate::session::Engine,
        row: QueryRow,
        stops: bool,
    ) -> Option<Owes> {
        let cache = self.cache?;
        let key = self.key.as_ref()?.literal();
        let mut owes = None;
        // A reply names the publisher's key, which the query's was found to meet as the answer began.
        let _ = answer_by(engine, row, key, self.answers_as, &mut |out| {
            // SAFETY: `answer_cache_with` alone has the cache owe, with this reading.
            owes = unsafe { cache.go_on::<CacheTime>(&|| self.stands(), key, row, out, stops) };
        });
        owes
    }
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

/// How many samples the cache of the advanced publisher at `place` keeps.
///
/// # Safety
/// `place` is the object of a live advanced publisher's place.
#[cfg(all(test, feature = "peer", feature = "link-tcp"))]
pub(crate) unsafe fn cached_samples(place: *mut AdvPubState) -> usize {
    // SAFETY: the caller's.
    let cache = unsafe { (*crate::object_slot::kept_at::<AdvPubState, AdvPubKept>(place)).cache };
    cache.map_or(0, |cache| cache.len())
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

/// What an advanced put or delete answers for a sample refused before it was sent.
///
/// A sample refused for want of a time answers `Z_ERR_TIMESTAMP_GENERATION_FAILED`, the code
/// pico's put returns when its `z_timestamp_new` fails
/// (`vendor/zenoh-pico/src/api/advanced_publisher.c` @
/// `_Z_CLEAN_RETURN_IF_ERR(z_timestamp_new(timestamp, &sess_rc), _z_session_rc_drop(&sess_rc));`):
/// a session with no time left, and the `trusted-only` policy withholding an untrusted clock's
/// stamp, which pico has no policy for and whose sample is as unmade. A sample a cache that
/// refuses what it cannot keep (`Overflow::RefuseNew`) has no room for answers `Z_ERR_SYSTEM_OUT_OF_MEMORY`, as every fixed room
/// of this ABI does when it is full: pico's cache would have copied it to the heap, and the cache
/// has no room for it.
fn unsent_code(refused: PublishError) -> ZResult {
    match refused {
        PublishError::TimestampExhausted | PublishError::ClockUntrusted => {
            Z_ERR_TIMESTAMP_GENERATION_FAILED
        }
        PublishError::ExceedsCacheRoom => Z_ERR_SYSTEM_OUT_OF_MEMORY,
        _ => Z_ERR_GENERIC,
    }
}

/// The publisher's own `@adv` key, `@adv/pub/<zid>/<eid|uhlc>/<meta|_>` under `keyexpr`, written in
/// `key` over what it held.
// Out of line: a declaration writes it twice, once to judge it and once with its publisher's id.
#[inline(never)]
fn write_own_key(
    key: &mut AdvKey,
    engine: &EngineHold,
    keyexpr: &str,
    options: &BlockOptions<'_>,
    eid: u32,
) {
    key.clear();
    wz_ext_pubsub::advanced_ke::write_entity_adv_ke(
        key,
        AdvancedContract::ZenohPico,
        keyexpr,
        wz_ext_pubsub::advanced_ke::KE_ADV_PUB,
        engine.session_zid().as_slice(),
        (options.sequencing == Sequencing::SequenceNumber).then_some(eid),
        options.metadata,
    );
}

impl Block {
    /// Begin an advanced publisher on `keyexpr`: what can be refused without a declaration is
    /// refused first (an `@adv` key no peer could take, `Z_EINVAL` where the session's outbound key
    /// gate judges keys, as it judges the publisher's own key; cache memory with no block for a cache's queue,
    /// `Z_ERR_SYSTEM_OUT_OF_MEMORY`; lent bytes that hold no record, `Z_EINVAL`), then its plain
    /// publisher is declared with `declared`, whose refusal is answered as it is, as zenoh-pico's
    /// is (`vendor/zenoh-pico/src/api/advanced_publisher.c` @
    /// `_Z_RETURN_IF_ERR(z_declare_publisher(zs, &pub->_val._publisher, keyexpr, &opt.publisher_options));`);
    /// an `@adv` key longer than a session stores is refused as a plain key of that length is.
    /// The cache [`Self::declare_rest`] declares the queryable of is made in `cache`, over the bytes
    /// it lends if any, which its caller lets go of on every refusal ([`PendingCache::let_go`]).
    /// Answers the publisher, with the `@adv` key the rest is declared on written in
    /// `adv_keyexpr`: the rest needs the publisher's place, which its queryable and its heartbeat's
    /// job hold. The memory over lent bytes is made in `lent_at`, which the place ends, on a
    /// refusal too ([`end_kept`]).
    ///
    /// # Safety
    /// `lent_at` is the kept part's of the place the publisher is declared for, holding none.
    pub(crate) unsafe fn begin(
        session: PicoSession<'_>,
        keyexpr: &str,
        declared: (
            *const z_publisher_options_t,
            Option<&crate::encoding::OwnedEncoding>,
        ),
        options: &BlockOptions<'_>,
        cache: &mut PendingCache,
        adv_keyexpr: &mut AdvKey,
        #[cfg(feature = "advanced-lent-storage")] lent_at: &mut Option<CacheMemory>,
    ) -> Result<WriteFilter, ZResult> {
        // `@adv/pub/<zid>/<eid|uhlc>/<meta|_>`, written in place: the entity id is the
        // publisher's, which does not exist before it is declared, and is digits that cannot change
        // whether the key parses, so the check reads it with the most digits an id has, and a key
        // that fits then fits with the publisher's own.
        write_own_key(adv_keyexpr, session.engine(), keyexpr, options, u32::MAX);
        // A key longer than a session stores is one no session would declare: refused as its
        // declaration would be.
        adv_keyexpr.finish().map_err(|_| {
            crate::refusal::refusal_code(
                wz_capi_port::Refusal::KeyTooLong,
                crate::refusal::Door::Keyexpr,
            )
        })?;
        // A gate names the cache's queryable, which a publisher with no cache has none of: refused
        // before the lent bytes are taken, as their own refusal is.
        #[cfg(feature = "link-history-gate")]
        if options.link_history.is_some() && options.cache.is_none() {
            return Err(Z_EINVAL);
        }
        match options.cache {
            Some(config) => {
                // SAFETY: the caller's.
                let made = unsafe {
                    cache_of(
                        session.engine(),
                        config,
                        #[cfg(feature = "advanced-lent-storage")]
                        cache.storage.take(),
                        #[cfg(feature = "advanced-lent-storage")]
                        lent_at,
                    )
                }?;
                cache.made = Some(made);
            }
            // Lent bytes and no cache to lend them to: the declaration's own refusal.
            #[cfg(feature = "advanced-lent-storage")]
            None if cache.storage.is_some() => return Err(Z_EINVAL),
            None => {}
        }
        // SAFETY: the caller's: `declared` holds the program's options and the encoding taken from
        // them.
        let publisher =
            unsafe { declare_publisher_part(session, keyexpr, declared, false, options.links) }?;
        let eid = publisher.entity_id(session.engine());
        write_own_key(adv_keyexpr, session.engine(), keyexpr, options, eid);
        Ok(publisher)
    }

    /// The block of a publisher just declared on the session of `ext`, with nothing declared
    /// beside it, stamping from the session's clocks.
    pub(crate) fn of(ext: &crate::session_ext::PicoSessionExt) -> Self {
        Self {
            clock: ext.clock.clone(),
            time: ext.time,
            next: None,
            ticker: None,
            cache: None,
            token: None,
        }
    }

    /// What the block declares after the publisher, in zenoh-pico's order (the cache's queryable,
    /// the token, the heartbeat's publisher and its job), each part written into the block as it
    /// stands, so a refusal (the refused part's own code, or `Z_ERR_FAILED_TO_SPAWN_TASK` for the
    /// heartbeat's job) leaves the block holding exactly what its owner
    /// retracts ([`Self::retract`]). `place` is the publisher's place, which the block lies in.
    ///
    /// # Safety
    /// `place` is the object of the live advanced publisher's place this block lies in, whose
    /// owner holds it.
    // The parts stand on the `@adv` key made of the publisher's own, which a closed key set
    // admitted as the publisher was declared, so none asks the set again.
    pub(crate) unsafe fn declare_rest(
        &mut self,
        session: PicoSession<'_>,
        publisher: &WriteFilter,
        adv_keyexpr: &str,
        cache: &mut PendingCache,
        options: &BlockOptions<'_>,
        place: *mut AdvPubState,
    ) -> Result<(), ZResult> {
        if let Some(store) = cache.made.as_ref().map(|made| made.store) {
            let key = publisher.key();
            // A cached sample holds the publisher's own declaration, as pico's cached sample
            // copies it; a declaration whose count has no room is held by none. The answer names
            // the samples with the key's text alone, so the declaration goes where the block's
            // hold goes.
            // SAFETY: both lie in the place and the session's memory the samples lie in, which
            // the publisher's retraction lets go of (the caller's).
            let (hold, sample_key) = unsafe {
                (
                    key.and_then(|key| crate::keyexpr::PlacedHold::of(key).ok()),
                    crate::keyexpr::PlacedKey::of(key),
                )
            };
            // SAFETY: the caller's.
            let queryable = unsafe {
                let options = (options, publisher.entity_id(session.engine()));
                declare_cache_queryable(session, adv_keyexpr, store, sample_key?, place, options)
            }?;
            // The gate names the queryable's row, which the publisher's write filter keeps it by in
            // the engine; the queryable is the block's from here, so a refusal retracts it with
            // the rest.
            #[cfg(feature = "link-history-gate")]
            let gated = options
                .link_history
                .map(|wait| (publisher.id(), queryable.row(), wait));
            self.cache = Some(Cache {
                queryable,
                store,
                key: hold,
                key_cached: AtomicBool::new(false),
                #[cfg(feature = "advanced-lent-storage")]
                back: cache.made.take().and_then(|made| made.back),
            });
            // The block holds the cache from here: a refusal past this point lets it go once, as
            // the block is retracted.
            #[cfg(not(feature = "advanced-lent-storage"))]
            {
                cache.made = None;
            }
            #[cfg(feature = "link-history-gate")]
            if let Some((filter, cache, wait)) = gated {
                wz_capi_port::SessionApi::gate_write_filter_links(
                    EngineHold::as_ref(session.engine()),
                    filter,
                    cache,
                    wait,
                )
                .map_err(|refusal| {
                    crate::refusal::refusal_code(refusal, crate::refusal::Door::WriteFilter)
                })?;
            }
        }
        if options.detection {
            self.token = Some(crate::liveliness::declare_token(
                session,
                adv_keyexpr,
                options.links,
            )?);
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
        let declared = beacon_declared(sporadic);
        // SAFETY: the options were written whole and hold no moved encoding.
        let beacon = unsafe {
            declare_publisher_part(session, adv_keyexpr, (&declared, None), true, options.links)
        }?;
        // SAFETY: the caller's: the beacon is written once, before the job that reads it stands;
        // the job's keep, parted into its context, holds the place until `beacon_let_go` takes it
        // back, once, after the last run, and the beacon's atomics and publisher may be used from
        // any thread; the beacon lies in the place, which its owner, or the engine's last holder,
        // retires before the engine goes.
        let tick = unsafe {
            (*kept).beacon = Some(Beacon {
                engine: crate::session::under(session.engine()),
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
                .engine()
                .start_ticker(period_ms, tick)
                .map_err(|_| Z_ERR_FAILED_TO_SPAWN_TASK)?,
        );
        Ok(())
    }

    /// End every answer the block's cache still owes a query of `engine`, its session, by `kept`, its
    /// place's: what is left of each is not sent, its requester is told so, and the cache owes nothing from
    /// here. Before [`Self::retract`], as the samples go with it.
    #[cfg(feature = "replay-cache")]
    pub(crate) fn end_answers(&self, kept: &AdvPubKept, engine: &crate::session::Engine) {
        use wz_capi_port::SessionApi;
        let Some(cache) = &self.cache else {
            return;
        };
        let ends = || kept.ended.store(true, Ordering::Relaxed);
        while let Some(row) = cache.store.owed_at_end(&ends) {
            SessionApi::give_up_answer(engine, row);
            SessionApi::release_query(engine, row);
        }
    }

    /// Retract `publisher` and everything the block declared on `engine`, their session, in
    /// zenoh-pico's order (`vendor/zenoh-pico/src/api/advanced_publisher.c` @
    /// `z_result_t _ze_undeclare_advanced_publisher_clear(_ze_advanced_publisher_t *pub) {`): the
    /// publisher, the key no cached sample took, the token, the heartbeat's job and its count, the
    /// cache's queryable, its samples, and last the key a cached sample took. One body for an
    /// undeclare and for a declaration refused part way.
    // Out of line: the undeclare and a refused declaration call this one body.
    #[inline(never)]
    pub(crate) fn retract(&mut self, publisher: &WriteFilter, engine: &crate::session::Engine) {
        publisher.retract(engine);
        // A key no sample took goes with the publisher.
        if let Some(cache) = &mut self.cache {
            if !*cache.key_cached.get_mut() {
                cache.key = None;
            }
        }
        if let Some(token) = self.token.take() {
            engine.undeclare_entity(token);
        }
        // The job, whose let-go retracts the beacon: at once when no run is under way, else after
        // the run, which reads only what the job's keep holds; none starts after the job stopped.
        if let Some(ticker) = self.ticker.take() {
            engine.stop_ticker(ticker);
        }
        if let Some(cache) = self.cache.take() {
            cache.queryable.retract(engine);
            let_go_of(
                cache.store,
                #[cfg(feature = "advanced-lent-storage")]
                cache.back,
            );
            drop(cache.key);
        }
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

/// Publish one sample of `kind` through the advanced publisher `pub_`: the plain write's send for
/// an advanced publisher ([`crate::pubsub::write_family`]), its block's cache and stamps handed in,
/// as zenoh-pico's advanced put is its plain put with its cache handed in
/// (`vendor/zenoh-pico/src/api/advanced_publisher.c` @
/// `return _z_publisher_put_impl(z_publisher_loan(&pub->_publisher), payload, &opt.put_options, pub->_cache);`).
/// The one put body every host's advanced publisher takes ([`publish_sample`]) stamps the sample,
/// its time ordered by the session's times, keeps it in the cache's rows and sends it through the
/// plain publisher's `publish`, so a sample whose send fails is one a subscriber can recover.
///
/// Answers what the plain publisher's door answered where the sample reached it: `Z_OK` when the
/// write filter held the sample back as well as when it went out, and a refusal by its own cause,
/// a closed session, a link that is not up, a link with no room or a message none could carry. A
/// sample refused before it was sent answers [`unsent_code`]; a null publisher `Z_ERR_NULL`, one
/// whose session closed, or went, which retired it, `Z_ERR_SESSION_CLOSED`, as zenoh-pico's put
/// answers a publisher it reaches no open session by
/// (`vendor/zenoh-pico/src/api/advanced_publisher.c` @
/// `_z_session_rc_t sess_rc = _z_session_weak_upgrade_if_open(&publisher->_zn);`).
///
/// # Safety
/// `pub_` must be null or a live loaned advanced publisher.
// Out of line: the put and the delete are one body, as zenoh-pico's are one
// `_z_publisher_put_impl`.
#[inline(never)]
pub(crate) unsafe fn send_on_advanced(
    pub_: *const crate::advanced::ze_loaned_advanced_publisher_t,
    kind: SampleKind,
    payload: &[u8],
    options: AdvancedPutOptions<'_>,
) -> ZResult {
    // The block holds its session weakly: the engine is held for the send, and a publisher whose
    // session went finds its state retired with it.
    let (state, held) = match crate::advanced::reach_block::<AdvPubState>(pub_.cast()) {
        crate::advanced::Reached::Vacant => {
            return crate::abi::vacant_code(pub_, crate::result::Z_ERR_SESSION_CLOSED)
        }
        crate::advanced::Reached::Gone => return crate::result::Z_ERR_SESSION_CLOSED,
        crate::advanced::Reached::Live(state, engine) => (state, engine),
    };
    let engine = &held;
    // SAFETY: the engine held keeps the state's place standing for the send.
    let AdvPubState { publisher, block } = unsafe { &*state };
    let zid = engine.session_zid();
    let clock = block.clock.view(EngineHold::as_ref(engine));
    let mut wire = PublishOptions::put();
    pico_publish(&mut wire);
    let mut sent = Z_OK;
    let published = publish_sample(
        &OnePut {
            keyexpr: publisher.keyexpr(),
            payload: SamplePayload::Bytes(payload),
            options,
            kind,
        },
        SampleStamps {
            zid: zid.as_slice(),
            eid: publisher.entity_id(engine),
            counter: block.next.as_ref().map(KeptCounter::get),
            order: NUMBER_ORDER,
        },
        block.cache.as_ref().map(|cache| &cache.store),
        || block.time.history_stamp(clock),
        &mut wire,
        |options| {
            // The put body kept the sample before this send.
            if let Some(cache) = &block.cache {
                cache.key_cached.store(true, Ordering::Relaxed);
            }
            sent = publisher.publish(engine, payload, options);
            // The cause is what `sent` keeps.
            if sent == Z_OK {
                Ok(payload.len())
            } else {
                Err(PublishError::TransportUnavailable)
            }
        },
    );
    if let Err(refused) = published {
        return if sent == Z_OK {
            unsent_code(refused)
        } else {
            sent
        };
    }
    Z_OK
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
/// `strtod` in the C locale ([`crate::os::CReader`]) over a NUL-terminated copy of the literal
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
    let reader = crate::process_pool::c_reader()?;
    // SAFETY: `written` holds a NUL at `len`, so the reader reads inside the array, `end` is the
    // place the reader writes where it stopped, and the locale stands while the session whose
    // cache reads the time is open (`c_reader`).
    let value = unsafe { reader.strtod(written.as_ptr().cast(), &mut end) };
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
    crate::process_pool::c_reader().map_or(0.0, |reader| {
        // SAFETY: `copy` holds a NUL at `len` or after it, so the reader reads inside the array,
        // a null end is one the reader writes nothing through, and the locale stands while the
        // session whose cache reads the time is open (`c_reader`).
        unsafe { reader.strtod(copy.as_ptr().cast(), core::ptr::null_mut()) }
    })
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
    #[cfg_attr(
        miri,
        ignore = "the test reads numbers with the C library's strtod_l, which the interpreter \
                  cannot call"
    )]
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
    #[cfg_attr(
        miri,
        ignore = "the test reads numbers with the C library's strtod_l, which the interpreter \
                  cannot call"
    )]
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
/// follows the program's locale. On Linux a host with no such locale installed makes one for the
/// test, from the sources of the `locales` package.
#[cfg(all(
    test,
    feature = "os-host",
    any(target_os = "linux", target_vendor = "apple", windows)
))]
mod time_locale_tests {
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test reads numbers with the C library's strtod_l, which the interpreter \
                  cannot call"
    )]
    fn a_time_is_read_with_a_point_whatever_locale_the_program_set() {
        let test = concat!(
            "advanced_block::time_locale_tests::",
            "a_time_is_read_with_a_point_whatever_locale_the_program_set"
        );
        crate::os::in_comma_locale(test, || {
            assert_eq!(super::time_head("1.5s"), 1.5);
            assert_eq!(super::time_head("0.25ms"), 0.25);
        });
    }

    #[cfg(feature = "advanced-time-grammar")]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test reads numbers with the C library's strtod_l, which the interpreter \
                  cannot call"
    )]
    fn a_time_literal_is_read_with_a_point_whatever_locale_the_program_set() {
        let test = concat!(
            "advanced_block::time_locale_tests::",
            "a_time_literal_is_read_with_a_point_whatever_locale_the_program_set"
        );
        crate::os::in_comma_locale(test, || {
            assert_eq!(super::time_number("2.25"), Ok(2.25));
            assert_eq!(super::time_number("1e-3"), Ok(1e-3));
        });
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
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on the host's network, a free port and its \
                  sockets, which the interpreter does not have"
    )]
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
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on the host's network, a free port and its \
                  sockets, which the interpreter does not have"
    )]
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
                Slot::<u64>::take_entity(pico.engine(), Kind::AdvancedPublisher)
            })
            .collect();
            claimed.len()
        };
        let places = free();
        // Every row of the session's table of jobs taken.
        let mut fillers = alloc::vec::Vec::new();
        // SAFETY: the job reads no context and lets nothing go.
        while let Ok(id) = pico.engine().start_ticker(60_000, unsafe {
            Tick::raw(goes_on, core::ptr::null_mut(), None)
        }) {
            fillers.push(id);
        }
        let declare = |heartbeat| {
            let slot = Slot::take_entity(pico.engine(), Kind::AdvancedPublisher)
                .expect("an advanced publisher's place");
            let options = BlockOptions {
                sequencing: Sequencing::SequenceNumber,
                cache: None,
                detection: true,
                heartbeat,
                metadata: None,
                links: EntityLinks::ANY,
                time_grammar: false,
                #[cfg(feature = "link-history-gate")]
                link_history: None,
            };
            // SAFETY: the slot is a place of the session's, which this frame holds.
            unsafe {
                crate::advanced::declare_advanced_in(
                    slot,
                    handle,
                    "demo/beat/refused",
                    (core::ptr::null(), None),
                    &options,
                    #[cfg(feature = "advanced-lent-storage")]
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
            pico.engine().stop_ticker(id);
        }
        // SAFETY: the session is live and owned here, and given up by this call.
        unsafe { z_session_drop(z_session_move(&mut session)) };
    }

    /// The door's periodic beacon beats before its publisher's first sample, as zenoh-pico's does,
    /// and its sporadic one does not. Turned red by `AdvPubKept::beat` handing zenoh's rule, whose
    /// periodic beacon waits for the first sample.
    #[cfg(feature = "peer")]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the test opens a session on the host's network, a free port and its \
                  sockets, which the interpreter does not have"
    )]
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
            let options = beacon_declared(sporadic);
            // SAFETY: the options were written whole and hold no moved encoding.
            let publisher = unsafe {
                declare_publisher_part(
                    pico,
                    "demo/beacon/@adv/pub/1/2/_",
                    (&options, None),
                    true,
                    EntityLinks::ANY,
                )
            }
            .expect("the beacon's publisher");
            let kept = AdvPubKept {
                beacon: Some(Beacon {
                    // SAFETY: the beacon goes at the end of this turn, before the session does.
                    engine: unsafe { crate::session::under(pico.engine()) },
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
    /// defaults, which drop; the rest of each is the defaults. Turned red by `beacon_declared`
    /// declaring both with the defaults, or the sporadic one blocking past its congestion control.
    #[test]
    fn a_sporadic_beacon_is_declared_blocking_and_a_periodic_one_dropping() {
        use crate::pubsub::{PicoLevels, QosLevels};
        use wz_session_core::qos::CongestionControl;
        let levels = |sporadic| {
            // SAFETY: the options were written whole and hold no moved encoding.
            unsafe { QosLevels::declared_by(&beacon_declared(sporadic)) }
                .expect("the beacon's options name every level")
        };
        let defaults = QosLevels::pico_default();
        let periodic = levels(false);
        assert_eq!(periodic, defaults);
        assert_eq!(periodic.congestion_control, CongestionControl::Drop);
        let sporadic = levels(true);
        assert_eq!(sporadic.congestion_control, CongestionControl::Block);
        assert_eq!(
            QosLevels {
                congestion_control: CongestionControl::Drop,
                ..sporadic
            },
            defaults,
            "only the congestion control differs"
        );
    }

    /// A sample refused before it was sent answers pico's code for a timestamp it could not make
    /// (-68), whichever of the two reasons, and the full room's code where its cache has no room
    /// for it (-78); any other refusal stays generic.
    #[test]
    fn a_sample_refused_before_its_send_answers_its_causes_code() {
        for untimed in [
            PublishError::TimestampExhausted,
            PublishError::ClockUntrusted,
        ] {
            assert_eq!(unsent_code(untimed), Z_ERR_TIMESTAMP_GENERATION_FAILED);
        }
        assert_eq!(
            unsent_code(PublishError::ExceedsCacheRoom),
            Z_ERR_SYSTEM_OUT_OF_MEMORY
        );
        assert_eq!(unsent_code(PublishError::ExceedsCapacity), Z_ERR_GENERIC);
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
                None::<&CacheIn>,
                || Ok(1),
                &mut PublishOptions::put(),
                |options| {
                    *number = options.source_info.as_ref().map(|source| source.sn());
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
            None::<&CacheIn>,
            || Err(PublishError::TimestampExhausted),
            &mut PublishOptions::put(),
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
