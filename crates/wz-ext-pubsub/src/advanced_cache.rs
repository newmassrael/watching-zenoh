// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! R311y69 — `ext-pubsub-advanced-cache` (§5.25): the publisher-side
//! sample ring + the answer a cache queryable gives to `_sn` / `_max` /
//! `_time` recovery and history selectors out of it.
//!
//! The wz mirror of zenoh-ext `advanced_cache.rs`: an advanced publisher
//! retains its last `max_samples` published samples in a FIFO ring and
//! exposes them through a queryable on `<key_expr>/@adv/pub/<zid>/...`. A
//! late-joining or gap-detecting subscriber recovers missed samples by
//! `get`-ing that queryable with an `_sn=START..END` (sequence-number
//! range) and/or `_max=N` selector; the cache replies the matching ring
//! samples (zenoh advanced_cache.rs:209-346).
//!
//! What is here is the ring and the answer, which no runtime owns. The queryable that carries
//! the answer to a peer is the host's (`AdvancedCache` of the tokio runtime on a runtime
//! session, the plane of a C session on its own key table), and so is the clock: the answer
//! reads "now" through a function the host gives it.
//!
//! ## Reply-side `source_info` (R311y75 seam + R311y76 cache emit)
//!
//! zenoh replies the cached `Sample` whole, so each reply carries the
//! original source and a subscriber re-keys it by its sequence
//! number. wz now mirrors this: each sample a cache keeps stores the full
//! [`SourceRef`] (R311y76), and `answer_from_ring` replies it via
//! [`AnswerParts::keyed_meta`](wz_session_core::query_sink::AnswerParts::keyed_meta), which threads the
//! `(zid, eid, sn)` onto the inner Put-body source_info ext (id 0x01).
//! The wire EMISSION is gated `reply-source-info` at the codec: OFF (the
//! default for `ext-pubsub-advanced-cache` alone) the recovery reply is
//! source_info-free (pico-faithful), and the
//! `ext-pubsub-advanced-recovery` composition turns it on.
//!
//! ## `_time` time-range filter (R311y98)
//!
//! zenoh's cache applies a `_time` time-range filter in both query branches
//! (zenoh-ext advanced_cache.rs:264-272, :308-316): a sample is replied only
//! if its timestamp falls in the query's `_time` range. wz mirrors this —
//! `answer_from_ring` parses the `_time` selector ([`time_range::parse`])
//! and drops out-of-range samples. The "now" the relative `now(-age)` bounds
//! resolve against is the NTP64 word the host's clock function answers at query
//! time (the same wall-clock base the publisher stamps each cached sample with),
//! so the filter lives on the ANSWERER side and works for a publisher-only node
//! serving a remote history subscriber. Every form zenoh's grammar accepts is
//! resolved (`now(±d)`, an absolute RFC3339 bound, the `[t;duration]` form; see
//! [`crate::time_range`]); a value zenoh's parser rejects is no range at all, so
//! every sample replies, as upstream does.

#[cfg(any(test, feature = "cache-heap"))]
use alloc::collections::VecDeque;
use alloc::sync::Arc;
#[cfg(feature = "owed-answers")]
use core::cell::Cell;
#[cfg(feature = "owed-answers")]
use core::num::NonZeroU32;
use wz_session_core::query_sink::AnswerParts;
#[cfg(feature = "owed-answers")]
use wz_session_core::query_sink::AnswersAfter;

use wz_session_core::publish_options::PublishError;
use wz_session_core::qos::{CongestionControl, Priority};
use wz_session_core::query_sink::{QueryRef, ReplyError, ReplyMeta, ReplyOut};
use wz_session_core::sample::{EncodingRef, QosLevel, SampleKind, SourceRef, TimestampHint};

// What a record on the heap is built with; a build with no cache on the heap names none of it.
#[cfg(any(test, feature = "cache-heap"))]
use crate::prelude::*;
#[cfg(any(test, feature = "cache-heap"))]
use crate::sync::Mutex;
use crate::time_range::{self, contains_ntp64, ntp64_to_system_time, TimeRange, WallTime};

/// What a cached sample keeps alive, dropped when the sample leaves the ring.
///
/// zenoh-pico's cached sample holds a reference to the key it was published on
/// (`vendor/zenoh-pico/src/net/sample.c` @
/// `_Z_RETURN_IF_ERR(_z_declared_keyexpr_copy(&dst->keyexpr, key));`), so a key
/// the publisher declared stays declared until its last cached sample is
/// evicted or the cache is freed, and that is observable: the peer is told the
/// key is gone only then. The ring is runtime-neutral and knows nothing of a
/// declaration, so the reference is held as an opaque owner, which a host that has something
/// to keep holds beside the cache it keeps it for.
#[derive(Clone)]
pub struct Retained {
    /// Held for its drop alone, which is why it is never read.
    _owner: Arc<dyn Send + Sync>,
}

impl Retained {
    /// Keep `owner` alive.
    pub fn new(owner: Arc<dyn Send + Sync>) -> Self {
        Self { _owner: owner }
    }
}

impl core::fmt::Debug for Retained {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str("Retained")
    }
}

/// R2596 — the QoS a cache stamps on EVERY reply it makes, overriding the
/// query's own. wz's mirror of zenoh-ext's
/// `zenoh-ext/src/advanced_cache.rs` @ `pub struct RepliesConfig {`.
///
/// An override rather than an inheritance, and that is upstream's shape in all
/// three references: zenoh-ext applies `congestion_control` / `priority` /
/// `is_express` to every cache reply through a `SampleBuilder`, and zenoh-pico
/// stores the same three on the cache and sets `z_query_reply_options_t` from
/// them per reply (`vendor/zenoh-pico/src/collections/advanced_cache.c`). A
/// cache answers out of a bounded ring on its own terms; what the querier asked
/// for governs its OTHER replies, not these.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RepliesConfig {
    /// The band cache replies ride.
    pub priority: Priority,
    /// What a congested link does with one.
    pub congestion_control: CongestionControl,
    /// Skip batching: lower latency, lower throughput.
    pub is_express: bool,
}

impl Default for RepliesConfig {
    /// `Data` / `Block` / not express — zenoh-ext's
    /// `impl Default for RepliesConfig`.
    ///
    /// ⚠ THE TWO C ABIs DEFAULT DIFFERENTLY, measured rather than assumed:
    /// zenoh-c's `ze_advanced_publisher_cache_options_default` answers
    /// `congestion_control = Drop` (read out of the real `libzenohc.so`), and
    /// zenoh-pico's writes `z_internal_congestion_control_default_push()`,
    /// which is Drop as well. So this default belongs to the RUST surface, and
    /// each C ABI keeps its own upstream's — a single shared default would
    /// quietly break one of the two.
    fn default() -> Self {
        Self {
            priority: Priority::DEFAULT,
            congestion_control: CongestionControl::Block,
            is_express: false,
        }
    }
}

impl RepliesConfig {
    /// The packed QoS byte this config puts on a reply.
    fn qos(&self) -> QosLevel {
        QosLevel::from_parts(self.priority, self.congestion_control, self.is_express)
    }
}

/// How many samples the cache retains, and how it answers. Mirror of zenoh-ext
/// `CacheConfig` (advanced_cache.rs:88-100); default 1 sample.
#[derive(Clone, Copy, Debug)]
pub struct CacheConfig {
    /// Ring depth: the cache keeps at most this many most-recent samples.
    pub max_samples: usize,
    /// R2596 — the QoS every reply out of this cache carries. Upstream's
    /// `CacheConfig` carries exactly these two knobs and no others.
    pub replies_config: RepliesConfig,
}

impl Default for CacheConfig {
    fn default() -> Self {
        Self {
            max_samples: 1,
            replies_config: RepliesConfig::default(),
        }
    }
}

mod memory;
pub(crate) mod records;

use core::ptr::NonNull;

pub use memory::{lent_span_bytes, CacheIn, CacheMemory, CacheMemoryAt, Overflow};
#[cfg(feature = "owed-answers")]
use records::Chain;
use records::{CacheTable, Record, RecordQueue, Reserved};
use wz_session_core::byte_run::ReplyRun;
#[cfg(feature = "owed-answers")]
use wz_session_core::query_sink::QueryRow;
use wz_session_core::reply_stage::ReplyEncoding;
use wz_session_core::sink::SampleRef;

/// A sample as a put hands it to its cache, borrowed where the put holds it: a cache in a memory
/// copies it into the block it was admitted to ([`CacheIn`]), a cache on the heap into a record
/// of its own (`CacheStore`). The stamps a put takes only once the sample is known to fit go to
/// `CacheStore::retain` beside it.
pub struct SampleBody<'a> {
    /// The key the sample was published on.
    pub keyexpr: &'a str,
    /// The payload's bytes; empty for a Del and for a buffer of shared memory.
    pub payload: &'a [u8],
    /// A Put or a Del.
    pub kind: SampleKind,
    /// The value's encoding, a Put's.
    pub encoding: Option<EncodingRef<'a>>,
    /// The attachment, a Put's.
    pub attachment: Option<&'a [u8]>,
    /// The bytes of the id its time will carry where its caller stamped it with another's than the
    /// publisher's own, which a record keeps beside it; none where the publisher stamps it.
    pub other_zid: usize,
    /// The payload when it is a buffer of shared memory, kept as the buffer, so the chunk stays
    /// allocated while the cache holds the sample and a recovery reply sends the descriptor
    /// again, as upstream's cache replies the sample it holds.
    #[cfg(feature = "transport-shm")]
    pub shared: Option<wz_session_core::extshm::ShmSendHandle>,
}

impl<'a> SampleBody<'a> {
    /// A sample of `kind` on `keyexpr` whose value is `payload` alone: no encoding, no attachment
    /// and no buffer of shared memory.
    pub const fn of(keyexpr: &'a str, payload: &'a [u8], kind: SampleKind) -> Self {
        Self {
            keyexpr,
            payload,
            kind,
            encoding: None,
            attachment: None,
            other_zid: 0,
            #[cfg(feature = "transport-shm")]
            shared: None,
        }
    }
}

/// The room a cache admitted a put's sample to ([`CacheIn::check_room`]): the block taken for it
/// in the cache's memory, which the put fills before it is sent ([`CacheIn::keep`]) or gives back
/// when it is refused its time ([`CacheIn::withdraw`]). A cache on the heap takes none.
#[derive(Debug, PartialEq, Eq)]
#[must_use = "an admitted room is kept or withdrawn, or its block stays taken"]
pub struct CacheRoom(Option<Reserved>);

impl CacheRoom {
    /// The room of a cache that takes nothing as it admits a sample.
    pub const fn unreserved() -> Self {
        Self(None)
    }
}

/// One retained sample as an answer reads it, wherever its cache keeps it: its key, the sample its
/// record keeps, and the payload's buffer of shared memory when it is one.
struct Answered<'a> {
    keyexpr: &'a str,
    sample: SampleRef<'a>,
    #[cfg(feature = "transport-shm")]
    shared: Option<&'a wz_session_core::extshm::ShmSendHandle>,
}

impl Answered<'_> {
    /// The sample the record at `at` keeps, on no key.
    ///
    /// # Safety
    /// [`Record::view`]'s, for as long as this is read.
    unsafe fn at(at: NonNull<Record>) -> Self {
        // SAFETY: the caller's.
        unsafe {
            Self {
                keyexpr: "",
                sample: Record::view(at),
                #[cfg(feature = "transport-shm")]
                shared: Record::shared(at),
            }
        }
    }
}

/// The samples a cache holds, oldest first, as an answer walks them.
trait HeldSamples {
    /// Call `each` with every sample held, oldest first.
    fn for_each_held(&self, each: &mut dyn FnMut(&Answered<'_>));
}

/// One cache's samples in its table, as an answer walks them under the table's lock, every one
/// on its publisher's key.
struct QueuedSamples<'t> {
    table: &'t CacheTable,
    queue: RecordQueue,
    keyexpr: &'t str,
}

impl HeldSamples for QueuedSamples<'_> {
    // Out of line: an answer's count and its replies walk the queue through this one body.
    #[inline(never)]
    fn for_each_held(&self, each: &mut dyn FnMut(&Answered<'_>)) {
        self.queue.each_at(self.table, &mut |record| {
            // SAFETY: a record the queue keeps, while the arena is borrowed under its lock.
            let kept = unsafe { Answered::at(record) };
            each(&Answered {
                keyexpr: self.keyexpr,
                ..kept
            });
        });
    }
}

#[cfg(feature = "owed-answers")]
impl QueuedSamples<'_> {
    /// The record of the sample kept past the `first` oldest.
    fn nth(&self, first: u32) -> Option<NonZeroU32> {
        let mut at = self.queue.first(self.table);
        for _ in 0..first {
            at = Chain::next(self.table.area(), at?);
        }
        at
    }

    /// Call `each` with the samples kept from the record `from` on, oldest first, each beside the
    /// record after its own, until it answers `false`.
    fn each_from(
        &self,
        from: Option<NonZeroU32>,
        each: &mut dyn FnMut(&Answered<'_>, Option<NonZeroU32>) -> bool,
    ) {
        let area = self.table.area();
        let mut at = from;
        while let Some(id) = at {
            at = Chain::next(area, id);
            // SAFETY: as `Self::for_each_held`'s.
            let kept = unsafe { Answered::at(records::at(area, id)) };
            let sample = Answered {
                keyexpr: self.keyexpr,
                ..kept
            };
            if !each(&sample, at) {
                return;
            }
        }
    }
}

/// One sample a cache on the heap keeps: the record a cache in a [`CacheMemory`] keeps, in a box of
/// its own, with its key.
#[cfg(any(test, feature = "cache-heap"))]
struct HeapRecord(alloc::boxed::Box<[core::cell::UnsafeCell<u64>]>);

#[cfg(any(test, feature = "cache-heap"))]
impl HeapRecord {
    /// The record of `body`, sent with `source_info` and `timestamp`; `None` for one past the
    /// address space.
    fn of(
        body: &SampleBody<'_>,
        source_info: Option<SourceRef<'_>>,
        timestamp: &TimestampHint,
    ) -> Option<Self> {
        let sample = records::sample_of(body.keyexpr, body, source_info, Some(timestamp));
        let bytes = Record::bytes(&sample, records::shared_in(body))?
            .next_multiple_of(wz_heap::tlsf::GRANULE);
        let words = vec![0u64; bytes / core::mem::size_of::<u64>()];
        let mut record = Self(words.into_iter().map(Into::into).collect());
        // SAFETY: the box is as long as the record, laid on its alignment (asserted below), and this
        // record's alone.
        let written = unsafe {
            Record::lay_apart(record.at_mut(), bytes);
            records::write_body(record.at_mut(), bytes, body, &sample)
        };
        written.then_some(record)
    }

    /// Where the record lies, to read it.
    fn at(&self) -> NonNull<Record> {
        NonNull::from(&*self.0).cast()
    }

    /// Where the record lies, to write it or let go of what it holds: the place comes from the
    /// box's own borrow to write, as one that comes from a borrow to read grants no write.
    fn at_mut(&mut self) -> NonNull<Record> {
        NonNull::from(&mut *self.0).cast()
    }

    /// Call `each` with the sample, read where it lies, as a record in a memory is read.
    fn held(&self, each: &mut dyn FnMut(&Answered<'_>)) {
        // SAFETY: written by [`Self::of`], and kept while this is borrowed.
        let kept = unsafe { Answered::at(self.at()) };
        each(&Answered {
            keyexpr: kept.sample.keyexpr,
            ..kept
        });
    }
}

#[cfg(any(test, feature = "cache-heap"))]
impl Drop for HeapRecord {
    fn drop(&mut self) {
        // SAFETY: written by [`Self::of`], and read no more.
        unsafe { Record::let_go(self.at_mut()) };
    }
}

#[cfg(any(test, feature = "cache-heap"))]
const _: () = assert!(core::mem::align_of::<Record>() <= core::mem::align_of::<u64>());

#[cfg(any(test, feature = "cache-heap"))]
impl HeldSamples for VecDeque<HeapRecord> {
    fn for_each_held(&self, each: &mut dyn FnMut(&Answered<'_>)) {
        self.iter().for_each(|record| record.held(each));
    }
}

/// A cache's samples on the heap, at most `max_samples` of them.
#[cfg(any(test, feature = "cache-heap"))]
struct HeapSamples {
    samples: VecDeque<HeapRecord>,
    max_samples: usize,
}

#[cfg(any(test, feature = "cache-heap"))]
impl HeapSamples {
    /// Push `sample` as the newest, and hand back what was let go of to make room for it, to be
    /// dropped once the lock is let go of.
    fn push(&mut self, sample: HeapRecord) -> Option<HeapRecord> {
        let evicted = evict_for_one(&mut self.samples, self.max_samples);
        self.samples.push_back(sample);
        evicted
    }
}

/// Make room on the heap for one more sample, evicting the oldest when the depth bound is
/// reached (zenoh advanced_cache.rs:368-377).
///
/// Uses `if` (evict at most one) rather than `while` (evict until under
/// budget): each push adds exactly one, so for any `max_samples >= 1` the
/// two are equivalent — but `while` infinite-loops on the degenerate
/// `max_samples == 0` (`0 >= 0` stays true while `pop_front()` on the empty
/// ring never reduces `len`), hanging the thread WITH the ring mutex held.
/// `if` matches zenoh and bounds a 0-depth cache at one retained sample.
#[cfg(any(test, feature = "cache-heap"))]
fn evict_for_one<T>(samples: &mut VecDeque<T>, max_samples: usize) -> Option<T> {
    if samples.len() >= max_samples {
        samples.pop_front()
    } else {
        None
    }
}

/// The retained samples and the answer a cache queryable gives out of them —
/// everything an advanced cache is except the queryable that carries the answer
/// to a peer.
///
/// Split out of the session-bound cache because the queryable is the one part of a
/// cache whose declaration depends on WHERE the publisher lives: on a runtime
/// session it is a plain queryable, and on a C session it is declared on the
/// session's own key table and announced per peer. The samples and their answer are
/// the same on both, so they are one type and the host brings only the
/// declaration (the cache's queryable each host declares on its own session).
///
/// The samples lie on the heap, each a record in a box of its own, under a lock of the store's:
/// the store of a host that keeps no memory for them (`cache-heap`). A host that keeps
/// one ([`CacheMemory`]) keeps each cache as a queue of its own there ([`CacheIn`]), and has no
/// store.
///
/// Cloning shares the samples: the publisher feeds them and the queryable's handler reads them,
/// and both hold one of these.
#[cfg(any(test, feature = "cache-heap"))]
#[derive(Clone)]
pub struct CacheStore {
    samples: Arc<Mutex<HeapSamples>>,
    /// R2596 — copied into the answering handler beside the samples: the reply QoS
    /// is a property of the CACHE, so it is fixed at construction exactly as
    /// the depth is, not read per query.
    replies_config: RepliesConfig,
}

#[cfg(any(test, feature = "cache-heap"))]
impl CacheStore {
    /// An empty cache of `config`'s depth on the heap.
    pub fn new(config: CacheConfig) -> Self {
        Self {
            samples: Arc::new(Mutex::new(HeapSamples {
                samples: VecDeque::new(),
                max_samples: config.max_samples,
            })),
            replies_config: config.replies_config,
        }
    }

    /// The handler a cache queryable answers with: each inbound `get` is
    /// filtered on the `_sn` range + `_max` cap parsed from its selector and
    /// replied with the matching samples, timestamp-stamped, oldest-first.
    ///
    /// `now` answers the host's wall clock as an NTP64 word, read once per query: the "now" of
    /// the `_time` age filter, from the same base the publisher stamps samples with. The cache
    /// reads no clock of its own.
    ///
    /// The handler is a `Fn`, called through a shared borrow from any thread, so an engine that
    /// keeps a queryable's callback in its row calls it as it calls a C program's.
    pub fn query_handler(
        &self,
        now: impl Fn() -> u64 + Send + Sync + 'static,
    ) -> impl Fn(&QueryRef<'_>, &mut dyn ReplyOut) + Send + Sync + 'static {
        self.query_handler_reading(now, wz_session_core::time_range::core_float)
    }

    /// [`Self::query_handler`], the numbers of a `_time` selector read by `read`: a C library
    /// reads them with its platform's reader, as zenoh-pico does, and links no reader of its own.
    ///
    /// The clock is read before the samples' lock is taken, and the answer replies under that one
    /// take.
    pub fn query_handler_reading(
        &self,
        now: impl Fn() -> u64 + Send + Sync + 'static,
        read: wz_session_core::time_range::FloatRead,
    ) -> impl Fn(&QueryRef<'_>, &mut dyn ReplyOut) + Send + Sync + 'static {
        self.query_handler_filtering(now, TimeGrammar(read))
    }

    /// [`Self::query_handler`], a query's `_time` range read by `filter`: zenoh's whole grammar
    /// ([`TimeGrammar`]) or zenoh-pico's reading ([`PicoTimeReader`]), as the host's session
    /// says. One take of the samples' lock serves the walks of one answer (its count and its
    /// replies), so they read one set of samples.
    pub fn query_handler_filtering<F: TimeFilter + Send + Sync + 'static>(
        &self,
        now: impl Fn() -> u64 + Send + Sync + 'static,
        filter: F,
    ) -> impl Fn(&QueryRef<'_>, &mut dyn ReplyOut) + Send + Sync + 'static {
        let answer = self.answering(filter);
        move |view: &QueryRef<'_>, out: &mut dyn ReplyOut| answer(now(), view, out)
    }

    /// [`Self::query_handler_filtering`] handed the "now" of each query by its caller, for a host
    /// that reaches the engine whose clock tells it only as the query is answered.
    pub(crate) fn answering<F: TimeFilter + Send + Sync + 'static>(
        &self,
        filter: F,
    ) -> impl Fn(u64, &QueryRef<'_>, &mut dyn ReplyOut) + Send + Sync + 'static {
        let samples = Arc::clone(&self.samples);
        let replies_config = self.replies_config;
        move |now_ntp64: u64, view: &QueryRef<'_>, out: &mut dyn ReplyOut| {
            let held = samples.lock_called();
            answer_from_ring(
                &held.samples,
                view,
                &mut *out,
                now_ntp64,
                replies_config,
                &filter,
            );
        }
    }

    /// Whether the cache can keep `body`: a cache on the heap always can, taking nothing for it.
    /// A put asks before it takes a time or a sequence number and refuses a sample the cache
    /// cannot keep, sending nothing: a sample sent and not kept would leave empty a recovering
    /// subscriber's `get` that upstream's cache answers.
    pub fn check_room(&self, body: &SampleBody<'_>) -> Result<CacheRoom, PublishError> {
        let _ = body;
        Ok(CacheRoom::unreserved())
    }

    /// Keep a sample a put publishes, with the stamps it goes out with, letting the oldest go
    /// when the cache is full.
    ///
    /// The record is made before the heap's lock is taken, and what the heap let go of is dropped
    /// after it is released (zenoh advanced_cache.rs:368-377), so neither the copy nor a buffer of
    /// shared memory given back runs under it.
    pub fn retain(
        &self,
        body: SampleBody<'_>,
        source_info: Option<SourceRef<'_>>,
        timestamp: &TimestampHint,
    ) {
        self.retain_lent(&body, source_info, timestamp);
    }

    /// [`Self::retain`] of a sample its put lends.
    pub(crate) fn retain_lent(
        &self,
        body: &SampleBody<'_>,
        source_info: Option<SourceRef<'_>>,
        timestamp: &TimestampHint,
    ) {
        let Some(record) = HeapRecord::of(body, source_info, timestamp) else {
            return;
        };
        let evicted = self.samples.lock_called().push(record);
        drop(evicted);
    }

    /// Number of samples currently retained (test / introspection seam).
    pub fn len(&self) -> usize {
        self.samples.lock_called().samples.len()
    }

    /// True when the cache holds no samples.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

/// Whether a sample stamped `sample_time` lies in `range`, none being no filter: zenoh's grammar's
/// test of one sample, which the tests of the answer read on its own.
#[cfg(test)]
fn sample_matches_time(sample_time: u64, range: Option<TimeRange<WallTime>>) -> bool {
    range.is_none_or(|r| contains_ntp64(&r, sample_time))
}

/// How a cache reads a query's `_time` range and asks each sample's time of it: zenoh's whole
/// grammar ([`TimeGrammar`]), or zenoh-pico's reading ([`PicoTimeReader`]). A cache's answer is
/// built for one of them, so a build links the reader its cache reads with and not the other.
pub trait TimeFilter {
    /// A range read and resolved at the query's moment.
    type Range;
    /// The range `value` names at `now_ntp64`; `None` is no time filter at all: a value the reader
    /// refuses, which upstream's caches skip, or one that filters nothing.
    fn read(&self, value: &str, now_ntp64: u64) -> Option<Self::Range>;
    /// Whether a sample stamped `sample_ntp64` lies in `range`.
    fn contains(range: &Self::Range, sample_ntp64: u64) -> bool;
}

/// zenoh's `_time` grammar ([`crate::time_range`]), its numbers read by the reader it holds.
#[derive(Clone, Copy)]
pub struct TimeGrammar(pub wz_session_core::time_range::FloatRead);

impl TimeFilter for TimeGrammar {
    type Range = TimeRange<WallTime>;

    fn read(&self, value: &str, now_ntp64: u64) -> Option<Self::Range> {
        time_range::parse_with(value, self.0)
            .map(|range| time_range::resolve(range, ntp64_to_system_time(now_ntp64)))
    }

    fn contains(range: &Self::Range, sample_ntp64: u64) -> bool {
        contains_ntp64(range, sample_ntp64)
    }
}

/// zenoh-pico's reading of a `_time` selector ([`crate::pico_time_range`]), its numbers read by the
/// reader it holds, the range resolved at the query's moment in NTP64 words.
#[derive(Clone, Copy)]
pub struct PicoTimeReader(pub crate::pico_time_range::HeadRead);

impl TimeFilter for PicoTimeReader {
    /// The range resolved at the query's moment, once for all its samples.
    type Range = crate::pico_time_range::ResolvedRange;

    fn read(&self, value: &str, now_ntp64: u64) -> Option<Self::Range> {
        crate::pico_time_range::parse(value, self.0)
            .filter(crate::pico_time_range::PicoRange::filters)
            .map(|range| range.resolve_at(now_ntp64))
    }

    fn contains(range: &Self::Range, sample_ntp64: u64) -> bool {
        range.contains(sample_ntp64)
    }
}

/// Either reading, chosen for each query by the host's session: a cache's answer built for it is one
/// body for both, where one built for each reader would be two.
#[derive(Clone, Copy)]
pub enum ChosenTime {
    /// zenoh's whole grammar.
    Grammar(TimeGrammar),
    /// zenoh-pico's reading.
    Pico(PicoTimeReader),
}

/// The range a [`ChosenTime`] read, as the reader it names resolved it.
pub enum ChosenTimeRange {
    /// Read by [`ChosenTime::Grammar`].
    Grammar(<TimeGrammar as TimeFilter>::Range),
    /// Read by [`ChosenTime::Pico`].
    Pico(<PicoTimeReader as TimeFilter>::Range),
}

impl TimeFilter for ChosenTime {
    type Range = ChosenTimeRange;

    fn read(&self, value: &str, now_ntp64: u64) -> Option<Self::Range> {
        match self {
            Self::Grammar(grammar) => grammar.read(value, now_ntp64).map(ChosenTimeRange::Grammar),
            Self::Pico(pico) => pico.read(value, now_ntp64).map(ChosenTimeRange::Pico),
        }
    }

    fn contains(range: &Self::Range, sample_ntp64: u64) -> bool {
        match range {
            ChosenTimeRange::Grammar(range) => TimeGrammar::contains(range, sample_ntp64),
            ChosenTimeRange::Pico(range) => PicoTimeReader::contains(range, sample_ntp64),
        }
    }
}

/// A cache's samples in the table of a [`CacheMemory`], as data: a queue of its own there
/// (`ChunkQueue`), what it does with a sample it has no room for, and the QoS its answers carry.
/// It holds no reach of the table ([`CacheIn`] adds it): each call is handed the table, under the
/// one take of its lock the caller makes, so the cache is data of its publisher's row, which the
/// publisher's put and its queryable's answer read alike, as zenoh-pico's cache is read under its
/// one mutex. A put of another cache lets one of its samples go only where it keeps more than its share
/// of a full table.
#[derive(Clone, Copy, Debug)]
pub struct CacheRows {
    queue: RecordQueue,
    overflow: Overflow,
    replies_config: RepliesConfig,
}

impl CacheRows {
    /// A cache of `config`'s depth (one sample at least) declared in `table`, doing `overflow`
    /// with a sample it has no room for; `None` when the table has no block free for the cache's
    /// queue.
    pub(crate) fn declare(
        config: CacheConfig,
        overflow: Overflow,
        table: &mut CacheTable,
    ) -> Option<Self> {
        Some(Self {
            queue: RecordQueue::declare(table, config.max_samples)?,
            overflow,
            replies_config: config.replies_config,
        })
    }

    /// Admit `body` to the cache in `table` ([`CacheIn::check_room`], `RecordQueue::admit`). Under
    /// [`Overflow::EvictOldest`] a sample the cache has no room for even with its own samples let go
    /// of is admitted with no room, so its put goes out and [`Self::keep`] keeps nothing where there is none
    /// then either, as zenoh-pico's put goes on when its cache cannot keep the sample (`vendor/zenoh-pico/src/api/api.c` @
    /// `_Z_ERROR("Failed to add sample to advanced publisher cache: %i", res);`).
    pub(crate) fn check_room(
        &self,
        table: &mut CacheTable,
        body: &SampleBody<'_>,
    ) -> Result<CacheRoom, PublishError> {
        match self.queue.admit(table, body, self.overflow) {
            Ok(reserved) => Ok(CacheRoom(Some(reserved))),
            Err(_) if self.overflow == Overflow::EvictOldest => Ok(CacheRoom::unreserved()),
            Err(refused) => Err(refused),
        }
    }

    /// Keep a sample in the room it was admitted to in `table` ([`CacheIn::keep`]). A room that
    /// reserved nothing is taken now, and a sample with no room then is not kept, which is
    /// counted and told here: its put goes out, where one admitted may still be refused its time.
    pub(crate) fn keep(
        &self,
        table: &mut CacheTable,
        room: CacheRoom,
        body: &SampleBody<'_>,
        source_info: Option<SourceRef<'_>>,
        timestamp: &TimestampHint,
    ) {
        let reserved = match room.0 {
            Some(reserved) => reserved,
            None => match self.queue.admit(table, body, self.overflow) {
                Ok(reserved) => reserved,
                Err(_) => return records::tell_unkept(table, &self.queue, body, false),
            },
        };
        self.queue
            .keep(table, reserved, body, source_info, timestamp);
    }

    /// Give back the room [`Self::check_room`] took ([`CacheIn::withdraw`]).
    pub(crate) fn withdraw(&self, table: &mut CacheTable, room: CacheRoom) {
        if let Some(reserved) = room.0 {
            self.queue.withdraw(table, reserved);
        }
    }

    /// Answer one query out of the cache's samples in `table` ([`CacheIn::answer`]).
    pub(crate) fn answer<F: TimeFilter>(
        &self,
        table: &CacheTable,
        keyexpr: &str,
        view: &QueryRef<'_>,
        out: &mut dyn ReplyOut,
        now_ntp64: u64,
        filter: &F,
    ) {
        let held = QueuedSamples {
            table,
            queue: self.queue,
            keyexpr,
        };
        answer_from_ring(&held, view, out, now_ntp64, self.replies_config, filter);
    }

    /// [`Self::answer`], which stops at a sample the query's link has no room for, and keeps what is left
    /// then ([`CacheIn::answer_owing`]).
    #[cfg(feature = "owed-answers")]
    pub(crate) fn answer_owing<F: TimeFilter>(
        &self,
        table: &mut CacheTable,
        keyexpr: &str,
        view: &QueryRef<'_>,
        out: &mut dyn ReplyOut,
        (now_ntp64, filter): (u64, &F),
        keep: &dyn Fn() -> Option<QueryRow>,
    ) -> Answer {
        let held = self.held(table, keyexpr);
        let (asked, skip) = read_query(&held, view, now_ntp64, filter);
        let mut span = Span {
            next: 0,
            end: u32::try_from(self.queue.len(table)).unwrap_or(u32::MAX),
        };
        let config = self.replies_config;
        if !send_span(&held, &asked, &mut span, skip, out, config, true) {
            return Answer::Whole;
        }
        let row = keep();
        match row {
            Some(row) if self.queue.owe(table, row, AnswerLeft { span, asked }) => {
                Answer::Owed(row)
            }
            _ => Answer::Short(row),
        }
    }

    /// Go on with what the cache owes the query `row` names ([`CacheIn::go_on`]).
    ///
    /// # Safety
    /// [`CacheIn::go_on`]'s.
    #[cfg(feature = "owed-answers")]
    pub(crate) unsafe fn go_on<F: TimeFilter>(
        &self,
        table: &mut CacheTable,
        keyexpr: &str,
        row: QueryRow,
        out: &mut dyn ReplyOut,
        stops: bool,
    ) -> Option<Owes> {
        let id = self.queue.owed_to(table, row)?;
        // SAFETY: the caller's, that the cache owes with `F` alone; the queue owes by the block.
        let (asked, mut span) = unsafe { self.queue.left_in::<F>(table, id) };
        let held = self.held(table, keyexpr);
        let config = self.replies_config;
        if send_span(&held, asked, &mut span, 0, out, config, stops) {
            self.queue.leave_at(table, id, span);
            return Some(Owes::Still);
        }
        self.queue.owes_no_more(table, row);
        Some(Owes::Nothing)
    }

    /// The cache's samples in `table`, every one on `keyexpr`.
    #[cfg(feature = "owed-answers")]
    fn held<'t>(&self, table: &'t CacheTable, keyexpr: &'t str) -> QueuedSamples<'t> {
        QueuedSamples {
            table,
            queue: self.queue,
            keyexpr,
        }
    }

    /// The queue, by which the cache keeps what it owes.
    #[cfg(feature = "owed-answers")]
    pub(crate) fn queue(&self) -> &RecordQueue {
        &self.queue
    }

    /// How many samples the cache keeps in `table`.
    pub(crate) fn live(&self, table: &CacheTable) -> usize {
        self.queue.len(table)
    }

    /// Let the cache's samples go from `table` and give its queue back ([`CacheIn::retract`]).
    pub(crate) fn retract(self, table: &mut CacheTable) {
        self.queue.retract(table);
    }
}

/// Answer one inbound query from the ring: filter by the `_sn` range +
/// `_max` cap, reply matching samples oldest-first (each under its own
/// concrete keyexpr + timestamp).
fn answer_from_ring<R: HeldSamples + ?Sized, F: TimeFilter>(
    ring: &R,
    view: &QueryRef<'_>,
    out: &mut dyn ReplyOut,
    now_ntp64: u64,
    replies_config: RepliesConfig,
    filter: &F,
) {
    let (asked, mut skip) = read_query(ring, view, now_ntp64, filter);
    ring.for_each_held(&mut |s| {
        if !asked.holds(s) {
            return;
        }
        if skip > 0 {
            skip -= 1;
            return;
        }
        with_reply(s, replies_config, &mut |parts| {
            warn_refused(out.send(parts))
        });
    });
}

/// What the query `view` asks of the samples of `ring`, and how many of the oldest that match its `_max`
/// leaves out.
fn read_query<R: HeldSamples + ?Sized, F: TimeFilter>(
    ring: &R,
    view: &QueryRef<'_>,
    now_ntp64: u64,
    filter: &F,
) -> (Asked<F>, usize) {
    let params = cache_params(view.parameters);
    let sn_range = params.sn.map(parse_sn_range);
    // Read as upstream reads it, a `u32`: a cap past one caps no ring's samples, as no cap does.
    let max = params
        .max
        .and_then(selector_u32)
        .and_then(|cap| usize::try_from(cap).ok());
    // R311y98 — the `_time` age filter (zenoh advanced_cache.rs:264-272). A
    // history GET carries `_time=[now(-age)..]`; only samples whose timestamp
    // lies in the range are replied. Absent, or a value zenoh's own parser
    // rejects, leaves this `None` = unfiltered, which is what upstream does with
    // a range it cannot read.
    let time_range = params.time.and_then(|value| filter.read(value, now_ntp64));
    let mut asked = Asked::<F> {
        sn: sn_range,
        time: time_range,
        since: (params.since).map_or(0, |value| value.parse().unwrap_or(0)),
    };

    // `_max`: keep the newest `m` (the ring tail), still replied oldest-first. The ring is walked
    // twice, counting and then replying, so an answer keeps no list of its own.
    //
    // The first it holds of those the get names is what an answer goes on from, by its place and not its
    // time: a sample another session stamped may be older than the one before it.
    let (mut matched, mut before, mut from) = (0usize, 0usize, None);
    ring.for_each_held(&mut |s| {
        if from.is_none() && params.names(&s.sample) {
            from = Some(before);
        }
        before += 1;
        if asked.holds(s) {
            matched += 1;
        }
    });
    if let Some(before) = from {
        // What is asked for again lay within the get's bounds as it was asked for first.
        (asked.sn, asked.time, asked.since) = (None, None, 0);
        return (asked, before);
    }
    let skip = max.map_or(0, |m| matched.saturating_sub(m));
    (asked, skip)
}

/// Send the samples `asked` holds of those at `span` in `ring`, oldest first, but for the first
/// `skip`. With `stops`, one the query's link had no room for ends the walk, `span` left to begin with
/// it: whether one did, which the walk's caller goes on from or gives the answer up at
/// ([`ReplyOut::goes_on`]). Every other refusal is warned about and the walk goes on.
// Out of line: an answer begun and one gone on with are sent by this one body.
#[cfg(feature = "owed-answers")]
#[inline(never)]
fn send_span<F: TimeFilter>(
    ring: &QueuedSamples<'_>,
    asked: &Asked<F>,
    span: &mut Span,
    mut skip: usize,
    out: &mut dyn ReplyOut,
    replies_config: RepliesConfig,
    stops: bool,
) -> bool {
    let mut stopped = false;
    out.goes_on(stops);
    ring.each_from(ring.nth(span.next), &mut |s, next| {
        if span.next >= span.end {
            return false;
        }
        if asked.holds(s) {
            if skip > 0 {
                skip -= 1;
            } else {
                let after = After {
                    ring,
                    asked,
                    next,
                    left: span.end - span.next - 1,
                    replies_config,
                    went: Cell::new(0),
                };
                let mut sent = Ok(());
                with_reply(s, replies_config, &mut |parts| {
                    sent = out.send(parts.before(&after));
                });
                skip = after.went.get();
                if stops && matches!(sent, Err(ReplyError::NoRoom | ReplyError::SessionClosed)) {
                    stopped = true;
                    return false;
                }
                warn_refused(sent);
            }
        }
        span.next += 1;
        true
    });
    out.goes_on(false);
    stopped
}

/// The answers of a span after the one it is at, which leave with that one where they may
/// ([`AnswersAfter`]).
#[cfg(feature = "owed-answers")]
struct After<'r, F: TimeFilter> {
    ring: &'r QueuedSamples<'r>,
    asked: &'r Asked<F>,
    /// The record after the one the span is at, and how many are left of the span from it on.
    next: Option<NonZeroU32>,
    left: u32,
    replies_config: RepliesConfig,
    /// How many of them left with it.
    went: Cell<usize>,
}

#[cfg(feature = "owed-answers")]
impl<F: TimeFilter> AnswersAfter for After<'_, F> {
    fn each(&self, each: &mut dyn FnMut(&AnswerParts<'_>) -> bool) {
        let mut left = self.left;
        self.ring.each_from(self.next, &mut |s, _| {
            if left == 0 {
                return false;
            }
            left -= 1;
            let mut on = true;
            if self.asked.holds(s) {
                with_reply(s, self.replies_config, &mut |parts| on = each(&parts));
            }
            on
        });
    }

    fn went(&self, count: usize) {
        self.went.set(count);
    }
}

/// What a query asks of a cache's samples: the ranges of its `_sn` and its `_time`, each `None` for no
/// filter, and the earliest time it asks for, zero for every sample.
struct Asked<F: TimeFilter> {
    sn: Option<(Option<u32>, Option<u32>)>,
    time: Option<F::Range>,
    since: u64,
}

impl<F: TimeFilter> Asked<F> {
    fn holds(&self, s: &Answered<'_>) -> bool {
        held_matches::<F>(&s.sample, self.sn, self.time.as_ref(), self.since)
    }
}

/// The samples of a cache an answer has still to go through, by their places from the oldest kept: one
/// let go of moves both ends (`records::RecordQueue::owes_one_less`).
#[cfg(feature = "owed-answers")]
#[derive(Clone, Copy)]
struct Span {
    next: u32,
    end: u32,
}

/// What is left of an answer that stopped at a sample the query's link had no room for
/// ([`CacheIn::answer_owing`]): that sample and those kept after it as the query came, so one put later,
/// which the asker is sent as it is put, is not answered with too.
#[cfg(feature = "owed-answers")]
struct AnswerLeft<F: TimeFilter> {
    span: Span,
    asked: Asked<F>,
}

/// How far an answer went while its query's callback ran ([`CacheIn::answer_owing`]).
#[cfg(feature = "owed-answers")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Answer {
    /// Every sample was sent or refused for good.
    Whole,
    /// The cache owes the rest to the query this names, which its host kept ([`CacheIn::go_on`]).
    Owed(QueryRow),
    /// The rest is owed by nobody: the query was not kept, or is by this name and the cache has no room
    /// for what is left or stands no more.
    Short(Option<QueryRow>),
}

/// What a cache owes a query it went on with ([`CacheIn::go_on`]).
#[cfg(feature = "owed-answers")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Owes {
    /// The rest: its answer stopped again for want of its link's room.
    Still,
    /// Nothing more: its answer went whole, and the cache holds nothing of it.
    Nothing,
}

/// Warn about a sample `sent` refused: the replay goes on to the next, as upstream's does
/// (`zenoh-ext/src/advanced_cache.rs` @ `Error replying to query`).
fn warn_refused(sent: Result<(), ReplyError>) {
    if let Err(e) = sent {
        wz_session_core::diag_warn!("AdvancedCache{{}} Error replying to query: {}", e);
    }
}

/// Call `hand` once, with the reply of the sample `s` with the QoS of `replies_config`.
fn with_reply(
    s: &Answered<'_>,
    replies_config: RepliesConfig,
    hand: &mut dyn FnMut(AnswerParts<'_>),
) {
    // Both arms carry the sample's source_info (the inner-body ext id 0x01)
    // so a recovery subscriber re-keys / reorders it. The emission is gated
    // `reply-source-info` at the codec (default OFF = the recovery reply is
    // source_info-free, i.e. advanced-cache without the advanced-recovery
    // composition); the cache passes it unconditionally.
    //
    // R311y561 — the KIND decides the arm. zenoh replies the cached `Sample`
    // whole, so a cached DELETE comes back as a Del reply; replaying it on
    // the Put arm would resurrect the deleted key on the recovering
    // subscriber. The `_sn` / `_max` / `_time` filters above are
    // kind-agnostic on purpose: a Del occupies its sequence number exactly
    // like a Put, so excluding it from a range would re-introduce the
    // apparent gap the shared counter exists to avoid.
    //
    // R311y562 — the reply now carries the sample's ENCODING and
    // ATTACHMENT too, through the one [`ReplyMeta`] seam. Both were
    // previously dropped: the Put arm passed a literal `None` encoding and
    // no arm had an attachment slot alongside a timestamp, so a recovered
    // sample arrived stripped of both. The Del arm carries neither, and
    // that is the wire's rule rather than a leftover — see
    // `AnswerParts::keyed_del_meta`.
    // R2596 — `replies_config` OVERRIDES the query's QoS on every reply,
    // both arms, which is what upstream's `SampleBuilder` chain and pico's
    // `z_query_reply_options_t` each do. Set on the shared `meta` so the
    // Put and Del arms cannot drift.
    let sample = &s.sample;
    let timestamp = sample
        .timestamp
        .and_then(|(time, zid)| TimestampHint::new(time, zid));
    let source_info = sample.source_info.map(SourceRef::to_info);
    let meta = ReplyMeta::new()
        .with_timestamp(timestamp.as_ref())
        .with_source_info(source_info.as_ref())
        .with_qos(Some(replies_config.qos()));
    // R3063 -- a sample cached as a buffer of shared memory is replied AS the buffer, so a
    // recovering subscriber that can map the segment is sent the descriptor again, as
    // upstream's cache replies the sample it holds. The bytes argument is the buffer's own
    // either way, for a sink that cannot stage one.
    #[cfg(feature = "transport-shm")]
    let meta = meta.with_shared(s.shared);
    let parts = match sample.kind {
        SampleKind::Put => AnswerParts::keyed_meta_run(
            s.keyexpr,
            ReplyRun::of(sample.payload),
            meta.with_encoding_run(sample.encoding.map(|(packed_id, schema)| ReplyEncoding {
                packed_id,
                schema: schema.map(ReplyRun::of),
            }))
            .with_attachment(sample.attachment),
        ),
        SampleKind::Del => AnswerParts::keyed_del_meta(s.keyexpr, meta),
    };
    hand(parts);
}

/// Whether `held` lies in a query's `_sn` range and its `_time` range, each `None` for no filter, and
/// was put no earlier than `since`, zero for no bound.
// Out of line: an answer's count and its replies read each sample through this one body, and
// each closure that calls it is reached through a vtable whose shim would lay the test again.
#[inline(never)]
fn held_matches<F: TimeFilter>(
    held: &SampleRef<'_>,
    sn_range: Option<(Option<u32>, Option<u32>)>,
    time_range: Option<&F::Range>,
    since: u64,
) -> bool {
    sample_matches_sn(held.source_info.map(SourceRef::sn), sn_range)
        && (held.timestamp).map_or(time_range.is_none() && since == 0, |(time, _)| {
            time >= since && time_range.is_none_or(|range| F::contains(range, time))
        })
}

/// The values of `_sn`, `_max`, `_time` and `_since` a cache answers by, each the first occurrence of
/// its key in the raw parameter bytes a query carries (`_sn=10..20;_max=5;_anyke`), and the words of
/// its `_from`s, read in one walk of the list as zenoh-pico's handler reads its three
/// (`vendor/zenoh-pico/src/collections/advanced_cache.c` @
/// `static void _ze_advanced_cache_query_parse_parameters(`). Non-UTF-8 parameters carry none: a
/// selector this node cannot read is one whose keys it must not claim to have found.
///
/// The dialect is `wz_session_core::selector_params`'s, the one definition every wz crate reads a
/// selector by: a list split on `&` read a real zenoh subscriber's selector as one parameter and
/// dropped both filters, in the over-return direction.
fn cache_params(params: Option<&[u8]>) -> CacheParams<'_> {
    let mut found = CacheParams::default();
    let Some(list) = params.and_then(|bytes| core::str::from_utf8(bytes).ok()) else {
        return found;
    };
    for (key, value) in wz_session_core::selector_params::each_param(list) {
        let slot = match key {
            "_sn" => &mut found.sn,
            "_max" => &mut found.max,
            "_time" => &mut found.time,
            wz_session_core::selector_params::SINCE_PARAM => &mut found.since,
            wz_session_core::selector_params::FROM_PARAM => {
                let word = wz_session_core::credential_identity::lowercase_hex(value)
                    .and_then(|word| u64::try_from(word).ok());
                if let (Some(word), Some(none)) =
                    (word, found.from.iter_mut().find(|word| **word == 0))
                {
                    *none = word;
                }
                continue;
            }
            _ => continue,
        };
        if slot.is_none() {
            *slot = Some(value);
        }
    }
    found
}

/// What [`cache_params`] reads of a query's parameters.
#[derive(Default)]
struct CacheParams<'a> {
    sn: Option<&'a str>,
    max: Option<&'a str>,
    time: Option<&'a str>,
    since: Option<&'a str>,
    /// The words of the samples named
    /// ([`FROM_PARAM`](wz_session_core::selector_params::FROM_PARAM)), zero for none.
    from: [u64; wz_session_core::selector_params::FROM_MOST],
}

impl CacheParams<'_> {
    /// Whether the query names `sample`.
    fn names(&self, sample: &SampleRef<'_>) -> bool {
        let [first, ..] = self.from;
        first != 0
            && (sample.timestamp)
                .and_then(|(time, zid)| wz_session_core::selector_params::from_word(time, zid))
                .is_some_and(|word| word != 0 && self.from.contains(&word))
    }
}

/// Parse an `_sn` range string into inclusive `(lo, hi)` bounds, mirroring
/// zenoh's `decode_range` (advanced_cache.rs:191-207): `"a..b"` →
/// `(Some(a), Some(b))`, `"a.."` → `(Some(a), None)`, `"..b"` →
/// `(None, Some(b))`, `".."` → `(None, None)`, a bare `"a"` →
/// `(Some(a), Some(a))`; an unparseable side is unbounded (`None`).
fn parse_sn_range(val: &str) -> (Option<u32>, Option<u32>) {
    const RANGE_SEPARATOR: wz_session_core::ascii_split::AsciiSep<2> =
        wz_session_core::ascii_split::AsciiSep::new(*b"..");
    match wz_session_core::ascii_split::split_once(val, RANGE_SEPARATOR) {
        Some((lo, hi)) => (selector_u32(lo), selector_u32(hi)),
        None => {
            let v = selector_u32(val);
            (v, v)
        }
    }
}

/// A selector's unsigned value in `u32`'s own grammar, the one upstream reads `_sn`'s bounds and
/// `_max` in; `None` for any other text.
// Out of line, so every value an answer reads shares this one body of the integer reader.
#[inline(never)]
fn selector_u32(text: &str) -> Option<u32> {
    wz_session_core::integer_text::read_u32(text)
}

/// Whether a ring sample's `source_sn` satisfies the parsed `_sn` range.
/// No `_sn` param, or an unbounded `..` range, matches every sample;
/// a bounded range requires a present `source_sn` inside it.
fn sample_matches_sn(sample_sn: Option<u32>, range: Option<(Option<u32>, Option<u32>)>) -> bool {
    match range {
        None | Some((None, None)) => true,
        Some((lo, hi)) => match sample_sn {
            None => false,
            Some(sn) => lo.is_none_or(|l| sn >= l) && hi.is_none_or(|h| sn <= h),
        },
    }
}

#[cfg(test)]
mod tests;
