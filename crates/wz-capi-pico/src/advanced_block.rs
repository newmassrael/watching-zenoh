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

use alloc::sync::{Arc, Weak};
use core::ffi::c_void;
use core::sync::atomic::{AtomicBool, AtomicU32, Ordering};

// The cooperative engine is its own type, so its periodic jobs are the trait's methods in scope;
// the tokio engine is a trait object, whose methods need no import.
#[cfg(not(feature = "engine-tokio"))]
use wz_capi_port::Tickers as _;
use wz_capi_port::{EntityRow, QueryHolder, QueryableSink, Tick, TickerId};
use wz_ext_pubsub::advanced_cache::{CacheBytes, CacheConfig, CacheStore, Retained, SampleBody};
use wz_ext_pubsub::advanced_publisher::{heartbeat_due, proposed_stamp, Sequencing};
use wz_node_time::node_clock::NodeHlc;
use wz_session_core::publish_options::{PublishError, PublishOptions};
use wz_session_core::query_sink::{QueryView, ReplyOut};
use wz_session_core::reliability::Reliability;
use wz_session_core::sample::{EncodingRef, SampleKind, SourceInfo, TimestampHint};

use crate::last_timestamp::SessionTime;
use crate::prelude::*;
use crate::pubsub::{PlainPublisher, PublisherQos};
use crate::query::PlainQueryable;
use crate::result::{
    ZResult, Z_ERR_GENERIC, Z_ERR_INVALID, Z_ERR_SYSTEM_OUT_OF_MEMORY, Z_ERR_TRANSPORT_TX_FAILED,
    Z_OK,
};
use crate::session::EngineHold;
use crate::write_filter::PicoSession;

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
}

/// The block beside an advanced publisher's plain publisher.
pub(crate) struct Block {
    /// The session's node clock, which proposes each sample's time.
    hlc: NodeHlc,
    /// Every time the session gives, which orders each sample's time, as a program's
    /// `z_timestamp_new` is ordered.
    time: SessionTime,
    /// The counter of sequence numbers, with the heartbeat's beacon; counted, because the
    /// heartbeat's job reaches it weakly while it may run past the retraction.
    sequenced: Option<Arc<Sequenced>>,
    /// The heartbeat's job on the session's table of periodic jobs.
    ticker: Option<TickerId>,
    cache: Option<Cache>,
    /// The `@adv` liveliness token's row.
    token: Option<EntityRow>,
}

/// The cache: its queryable's row and the samples it answers from, in the session's ring.
struct Cache {
    queryable: PlainQueryable,
    store: CacheStore,
    /// The publisher's key as a cached sample holds it, asked once at the declaration so a put
    /// makes nothing to hold the key with.
    key: Option<Retained>,
    /// Whether the cache kept a sample: a key no sample took goes with the publisher, as
    /// zenoh-pico's does, and one a sample took goes after the cache.
    key_cached: AtomicBool,
}

/// The counter a sequenced publisher numbers its samples from, and the heartbeat's beacon that
/// says the last number taken.
struct Sequenced {
    /// The number the next sample takes.
    next: AtomicU32,
    beacon: Option<Beacon>,
}

/// The publisher a heartbeat is sent on, retracted when its last holder lets it go: the block, or
/// a run of the job under way when the block was retracted.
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

impl Sequenced {
    /// The number of the next sample, taken.
    fn take(&self) -> u32 {
        // The first sample carries 0, as upstream's `fetch_add` returns the number before it.
        self.next.fetch_add(1, Ordering::Relaxed)
    }

    /// Send the beacon one run of the heartbeat's job owes: whether one was sent.
    fn beat(&self) -> bool {
        let Some(beacon) = &self.beacon else {
            return false;
        };
        let next = self.next.load(Ordering::Relaxed);
        let Some(payload) =
            heartbeat_due(beacon.sporadic, next, beacon.sent.load(Ordering::Relaxed))
        else {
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

/// One run of a heartbeat's job: the beacon its block owes, and `false`, which ends the job, once
/// the block is gone.
///
/// # Safety
/// `context` is a weak count of a [`Sequenced`] ([`Weak::into_raw`]), not yet let go of by
/// [`beacon_let_go`].
unsafe fn beacon_run(context: *mut c_void) -> bool {
    // SAFETY: the caller's; the count is lent to this run and stays the job's.
    let weak = core::mem::ManuallyDrop::new(unsafe {
        Weak::from_raw(context.cast_const().cast::<Sequenced>())
    });
    match weak.upgrade() {
        Some(sequenced) => {
            sequenced.beat();
            true
        }
        None => false,
    }
}

/// Let go of a heartbeat job's weak count, once the engine let go of the job.
///
/// # Safety
/// As [`beacon_run`], once, after the last run returned.
unsafe fn beacon_let_go(context: *mut c_void) {
    // SAFETY: the caller's.
    drop(unsafe { Weak::from_raw(context.cast_const().cast::<Sequenced>()) });
}

/// Give `options` what every publish of this ABI carries: reliable, and the destination a pico put
/// takes by default, `Locality::Remote` without `local-subscriber` (pico's own put is not
/// delivered to its own subscribers when `Z_FEATURE_LOCAL_SUBSCRIBER` is 0) and `Any` with it.
fn pico_publish(options: &mut PublishOptions<'_>) {
    options.reliability = Reliability::Reliable;
    options.allowed_destination = crate::locality::default_locality!("local-subscriber");
}

/// What a heartbeat beacon is sent with: a plain put of this ABI.
fn beacon_options() -> PublishOptions<'static> {
    let mut options = PublishOptions::default();
    pico_publish(&mut options);
    options.kind = SampleKind::Put;
    options
}

/// The ring a session's caches keep their samples in, holding the session's engine so the ring
/// stands for as long as a cache in it does.
struct SessionCacheBytes(EngineHold);

impl CacheBytes for SessionCacheBytes {
    fn with_bytes(&self, with: &mut dyn FnMut(&mut [u8])) {
        match wz_capi_port::SessionEngine::cache_bytes(&*self.0) {
            Some(ring) => ring.with_cache_bytes(with),
            // An engine that keeps no ring is never asked for one: its caches keep their samples
            // on the heap (`cache_store`).
            None => with(&mut []),
        }
    }
}

/// The store a cache of `config` keeps its samples in, made before anything is declared: in the
/// session's ring of cached samples when the session keeps one (the cooperative engine, which
/// reserved it at its open), so a put takes no memory; on the heap on an engine that keeps none.
/// `None` when the ring holds no record.
fn cache_store(engine: &EngineHold, config: CacheConfig) -> Option<CacheStore> {
    // The tokio engine's sessions keep no ring, and its build keeps a cache's heap form
    // (`cache-heap`); the cooperative engine's always keep one.
    #[cfg(feature = "engine-tokio")]
    if wz_capi_port::SessionEngine::cache_bytes(&**engine).is_none() {
        return Some(CacheStore::new(config));
    }
    #[cfg(not(feature = "engine-tokio"))]
    wz_capi_port::SessionEngine::cache_bytes(&**engine)?;
    CacheStore::in_ring(
        config,
        Box::new(SessionCacheBytes(EngineHold::clone(engine))),
    )
}

/// Declare the cache's queryable on the `@adv` key, answering out of `store`: one handler, kept in
/// its row, which needs no face's session, as a reply goes out on the query's own.
fn declare_cache_queryable(
    session: PicoSession<'_>,
    keyexpr: &str,
    store: &CacheStore,
) -> Result<PlainQueryable, ZResult> {
    let answer = store.query_handler_reading(
        wz_node_time::timestamp_source::wall_clock_ntp64,
        time_number,
    );
    let sink = QueryableSink::shared(
        move |query: &dyn QueryView, out: &mut dyn ReplyOut, _face: &dyn QueryHolder| {
            answer(query, out)
        },
    );
    // INCOMPLETE, the only honest answer a bounded ring can give.
    PlainQueryable::declare(session, keyexpr, None, false, sink).map_err(|_| Z_ERR_GENERIC)
}

impl Block {
    /// Declare an advanced publisher on `keyexpr`: its plain publisher, declared with `declared`,
    /// and the block `options` ask for, in zenoh-pico's order (the publisher, the cache's
    /// queryable, the token, the heartbeat's publisher and its job). What can be refused without a
    /// declaration is refused first: an `@adv` key no peer could take (`Z_ERR_INVALID`) and a
    /// ring with no room for a cache (`Z_ERR_SYSTEM_OUT_OF_MEMORY`). A declaration refused part way
    /// is `Z_ERR_GENERIC`, after what stood was retracted ([`Self::retract`]).
    pub(crate) fn declare(
        session: PicoSession<'_>,
        keyexpr: &str,
        declared: PublisherQos,
        options: &BlockOptions<'_>,
        hlc: NodeHlc,
        time: SessionTime,
    ) -> Result<(PlainPublisher, Self), ZResult> {
        let zid = session.engine.session_zid();
        // `@adv/pub/<zid>/<eid|uhlc>/<meta|_>`: the entity id is the publisher's, which does not
        // exist before it is declared, and is digits that cannot change whether the key parses, so
        // the check reads it with 0.
        let adv_keyexpr_for = |eid: u32| {
            wz_ext_pubsub::advanced_ke::entity_adv_ke(
                keyexpr,
                wz_ext_pubsub::advanced_ke::KE_ADV_PUB,
                zid.as_slice(),
                (options.sequencing == Sequencing::SequenceNumber).then_some(eid),
                options.metadata,
            )
        };
        wz_session_core::keyexpr_canon::check_outbound_keyexpr_pico_safe(&adv_keyexpr_for(0))
            .map_err(|_| Z_ERR_INVALID)?;
        let store = match options.cache {
            Some(config) => {
                Some(cache_store(session.engine, config).ok_or(Z_ERR_SYSTEM_OUT_OF_MEMORY)?)
            }
            None => None,
        };
        let publisher =
            PlainPublisher::declare(session, keyexpr, declared).map_err(|_| Z_ERR_GENERIC)?;
        let adv_keyexpr = adv_keyexpr_for(publisher.entity_id());
        let mut block = Self {
            hlc,
            time,
            sequenced: None,
            ticker: None,
            cache: None,
            token: None,
        };
        match block.declare_rest(session, &publisher, &adv_keyexpr, store, options) {
            Ok(()) => Ok((publisher, block)),
            Err(code) => {
                block.retract(&publisher, session.engine);
                Err(code)
            }
        }
    }

    /// What the block declares after the publisher, each part written into the block as it
    /// stands, so a refusal leaves the block holding exactly what it must retract.
    fn declare_rest(
        &mut self,
        session: PicoSession<'_>,
        publisher: &PlainPublisher,
        adv_keyexpr: &str,
        store: Option<CacheStore>,
        options: &BlockOptions<'_>,
    ) -> Result<(), ZResult> {
        if let Some(store) = store {
            let queryable = declare_cache_queryable(session, adv_keyexpr, &store)?;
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
            });
        }
        if options.detection {
            self.token = Some(
                crate::liveliness::declare_token(session, adv_keyexpr, None)
                    .map_err(|_| Z_ERR_GENERIC)?,
            );
        }
        if options.sequencing != Sequencing::SequenceNumber {
            return Ok(());
        }
        let Some((period_ms, sporadic)) = options.heartbeat else {
            self.sequenced = Some(Arc::new(Sequenced {
                next: AtomicU32::new(0),
                beacon: None,
            }));
            return Ok(());
        };
        // The heartbeat's publisher is declared with pico's defaults, not the program's options
        // (`vendor/zenoh-pico/src/api/advanced_publisher.c` @
        // `z_publisher_options_default(&heatbeat_opts);`).
        let beacon = PlainPublisher::declare(session, adv_keyexpr, PublisherQos::pico_default())
            .map_err(|_| Z_ERR_GENERIC)?;
        let sequenced = Arc::new(Sequenced {
            next: AtomicU32::new(0),
            beacon: Some(Beacon {
                engine: EngineHold::clone(session.engine),
                publisher: beacon,
                sporadic,
                sent: AtomicU32::new(0),
            }),
        });
        let context = Weak::into_raw(Arc::downgrade(&sequenced))
            .cast_mut()
            .cast::<c_void>();
        // SAFETY: the context is a weak count of a `Sequenced`, whose atomics and publisher may be
        // used from any thread, read by `beacon_run` until `beacon_let_go` lets it go once.
        let tick = unsafe { Tick::raw(beacon_run, context, Some(beacon_let_go)) };
        // An engine that runs no periodic job lets the tick go, and the publisher sends no
        // heartbeat.
        self.ticker = session.engine.start_ticker(period_ms, tick).ok();
        self.sequenced = Some(sequenced);
        Ok(())
    }

    /// Publish one sample of `kind` through `publisher` on `engine`, its session: the plain
    /// publisher's `publish` with the block's stamps, and the sample kept in the cache. A cache
    /// that cannot keep it refuses it first, before it takes a time or a number, and a sample
    /// refused for want of a time takes no number, so no subscriber is told of a miss for a sample
    /// that was never sent.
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
        let kept = match &self.cache {
            Some(cache) => {
                let body =
                    SampleBody::of_bytes(publisher.keyexpr(), payload, kind, encoding, attachment);
                cache.store.check_room(&body)?;
                Some((cache, body))
            }
            None => None,
        };
        let zid = engine.session_zid();
        let time = self.time.order_data_stamp(proposed_stamp(&self.hlc)?)?;
        // A session's zid is at most sixteen bytes, which is all a timestamp refuses.
        let timestamp =
            TimestampHint::new(time, zid.as_slice()).ok_or(PublishError::ExceedsCapacity)?;
        let source_info = self.sequenced.as_ref().map(|sequenced| {
            SourceInfo::new(zid.as_slice(), publisher.entity_id(), sequenced.take())
        });
        let mut options = PublishOptions::put();
        pico_publish(&mut options);
        options.kind = kind;
        options.timestamp = Some(timestamp.clone());
        options.source_info = source_info.clone();
        if let Some(encoding) = encoding {
            options.set_encoding_ref(encoding);
        }
        options.attachment = attachment;
        match publisher.publish(engine, payload, Some(&mut options)) {
            code if code == Z_OK => {}
            // Dropped behind a held conduit: the same drop the plain put answers.
            code if code == Z_ERR_TRANSPORT_TX_FAILED => return Err(PublishError::HeldConduit),
            _ => return Err(PublishError::ExceedsCapacity),
        }
        if let Some((cache, body)) = kept {
            cache.store.retain(body, source_info, timestamp);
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
            engine.undeclare_liveliness_token(token);
        }
        // The job first, then the block's count: a run under way holds the beacon to its end and
        // retracts it then, and none starts after the job stopped.
        if let Some(ticker) = self.ticker.take() {
            engine.stop_ticker(ticker);
        }
        drop(self.sequenced.take());
        if let Some(Cache {
            queryable, store, ..
        }) = self.cache.take()
        {
            queryable.retract(engine);
            drop(store);
        }
        drop(cached_key);
    }

    /// The number the next sample takes, `None` for a publisher that numbers none.
    #[cfg(all(test, not(feature = "engine-tokio"), feature = "peer"))]
    pub(crate) fn next_number(&self) -> Option<u32> {
        self.sequenced
            .as_ref()
            .map(|sequenced| sequenced.next.load(Ordering::Relaxed))
    }

    /// Run the heartbeat's job once, as the engine runs it: whether a beacon was sent.
    #[cfg(all(test, not(feature = "engine-tokio"), feature = "peer"))]
    pub(crate) fn beat(&self) -> bool {
        self.sequenced
            .as_ref()
            .is_some_and(|sequenced| sequenced.beat())
    }

    /// Whether the heartbeat's job stands on the session's table.
    #[cfg(all(test, not(feature = "engine-tokio"), feature = "peer"))]
    pub(crate) fn has_job(&self) -> bool {
        self.ticker.is_some()
    }
}

/// The number of a `_time` selector, read by the C library's own reader as zenoh-pico reads it:
/// `strtod` over a NUL-terminated copy of the literal wz's grammar admitted
/// ([`decimal_text`](wz_session_core::time_range::decimal_text)), so the value is the literal
/// correctly rounded and the library links no float reader of its own. A reader that stops before
/// the copy's end reads a radix character other than `.` (the locale a program set), and the
/// literal is read again as
/// [`decimal_digits`](wz_session_core::time_range::decimal_digits) writes it, with none.
#[cfg(unix)]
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
#[cfg(unix)]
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
#[cfg(not(unix))]
use wz_session_core::time_range::core_float as time_number;

/// The C library's reader reads a `_time` number as core's does, and refuses what core refuses.
/// Turned red by a literal handed to the reader in another form than the one it reads (the
/// halfway point `1 + 2^-53` and the literals a digit either side of it, which a reading short of
/// their digits rounds the wrong way), or a grammar the platform reader admits more of.
#[cfg(all(test, unix))]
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

#[cfg(test)]
mod tests {
    use super::*;

    /// A job whose block is gone answers `false`, which ends it, and sends nothing; while the block
    /// stands it goes on. Turned red by a run that does not upgrade its weak count (a run past the
    /// block's retraction), or one that ends a job whose block stands.
    #[test]
    fn a_beacon_job_whose_publisher_is_gone_ends() {
        let sequenced = Arc::new(Sequenced {
            next: AtomicU32::new(3),
            beacon: None,
        });
        let context = Weak::into_raw(Arc::downgrade(&sequenced))
            .cast_mut()
            .cast::<c_void>();
        // SAFETY: the context is a weak count of a `Sequenced`, let go of below, once.
        assert!(unsafe { beacon_run(context) }, "the block stands");
        assert_eq!(
            sequenced.next.load(Ordering::Relaxed),
            3,
            "a run takes no number"
        );
        drop(sequenced);
        // SAFETY: as above.
        assert!(!unsafe { beacon_run(context) }, "the block is gone");
        // SAFETY: as above, after the last run.
        unsafe { beacon_let_go(context) };
    }

    /// The counter hands out 0, 1, 2 in order, and a block with no beacon sends none. Turned red by
    /// a first sample that takes 1, or a beacon from a block that declared none.
    #[test]
    fn the_counter_numbers_from_zero_and_no_beacon_beats_without_a_publisher() {
        let sequenced = Sequenced {
            next: AtomicU32::new(0),
            beacon: None,
        };
        assert_eq!(
            [sequenced.take(), sequenced.take(), sequenced.take()],
            [0, 1, 2]
        );
        assert!(!sequenced.beat());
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
    use wz_node_time::node_clock::TimestampingEnabled;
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

    /// Options for a publisher with no cache, no token and no numbers.
    fn plain_options() -> BlockOptions<'static> {
        BlockOptions {
            sequencing: Sequencing::None,
            cache: None,
            detection: false,
            heartbeat: None,
            metadata: None,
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
            let (publisher, mut block) = Block::declare(
                session,
                "demo/pico/retract",
                PublisherQos::pico_default(),
                &options,
                NodeHlc::default(),
                SessionTime::new(),
            )
            .expect("the declaration is accepted");
            if !cached {
                assert_eq!(
                    Arc::strong_count(&shared),
                    before,
                    "the publisher, the token and the block keep no count"
                );
            }
            assert!(
                !shared.keyexpr_declarations().is_empty(),
                "the publisher's key and its `@adv` key are declared"
            );
            block.retract(&publisher, &engine);
            drop(block);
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

    /// A block of `options` on a session with no peer, whose node clock is `hlc` and whose times
    /// are `time`. The session and its engine are returned so they outlive the publisher.
    fn declared_over(
        hlc: &NodeHlc,
        time: &SessionTime,
    ) -> (Arc<SharedSession>, EngineHold, PlainPublisher, Block) {
        let shared = shared_session();
        let engine = shared.as_engine();
        let (publisher, block) = Block::declare(
            PicoSession {
                engine: &engine,
                mode: WhatAmI::Peer,
            },
            "demo/pico/ts",
            PublisherQos::pico_default(),
            &plain_options(),
            hlc.clone(),
            time.clone(),
        )
        .expect("the declaration is accepted");
        (shared, engine, publisher, block)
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
        let time = SessionTime::new().learned_by(hlc.clone());
        let (_shared, engine, publisher, mut block) = declared_over(&hlc, &time);
        assert_eq!(put(&block, &publisher, &engine, SampleKind::Put), Ok(()));
        let next = time.give(0).expect("time left");
        assert!(
            next >> 32 > 1_700_000_000,
            "the sample's time, the node clock's over the system clock, is the last given: {}",
            next >> 32
        );
        block.retract(&publisher, &engine);
    }

    /// A session that already gave the greatest time there is refuses the sample. Turned red by a
    /// put that sends a time the session did not give.
    #[test]
    fn a_session_with_no_time_left_refuses_a_put_and_a_delete() {
        let hlc = node_clock(false);
        let time = SessionTime::new().learned_by(hlc.clone());
        assert_eq!(time.give(u64::MAX), Some(u64::MAX));
        let (_shared, engine, publisher, mut block) = declared_over(&hlc, &time);
        assert_eq!(
            put(&block, &publisher, &engine, SampleKind::Put),
            Err(PublishError::TimestampExhausted)
        );
        assert_eq!(
            put(&block, &publisher, &engine, SampleKind::Del),
            Err(PublishError::TimestampExhausted)
        );
        block.retract(&publisher, &engine);
    }

    /// `trusted-only` refuses a sample until the host reports the clock synchronised, and takes
    /// no time from the session for it; after the report the sample goes out. Turned red by the
    /// wall clock standing in for a withheld stamp.
    #[test]
    fn a_trusted_only_session_refuses_a_sample_until_its_clock_is_trusted() {
        let hlc = node_clock(true);
        let time = SessionTime::new().learned_by(hlc.clone());
        let (_shared, engine, publisher, mut block) = declared_over(&hlc, &time);
        assert_eq!(
            put(&block, &publisher, &engine, SampleKind::Put),
            Err(PublishError::ClockUntrusted)
        );
        assert_eq!(
            put(&block, &publisher, &engine, SampleKind::Del),
            Err(PublishError::ClockUntrusted)
        );
        assert_eq!(time.give(0), Some(1), "the refused samples took no time");
        assert!(hlc.report_sync_acquired());
        assert_eq!(put(&block, &publisher, &engine, SampleKind::Put), Ok(()));
        assert!(
            time.give(0).expect("time left") > 2,
            "the sample took a time"
        );
        block.retract(&publisher, &engine);
    }
}
