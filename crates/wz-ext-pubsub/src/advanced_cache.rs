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
//! original `SourceInfo` and a subscriber re-keys it by its sequence
//! number. wz now mirrors this: each [`CachedSample`] stores the full
//! [`SourceInfo`] (R311y76), and `answer_from_ring` replies it via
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
use wz_session_core::query_sink::AnswerParts;

use wz_session_core::publish_options::PublishError;
use wz_session_core::qos::{CongestionControl, Priority};
use wz_session_core::query_sink::{QueryRef, ReplyMeta, ReplyOut};
use wz_session_core::sample::{
    EncodingHint, EncodingRef, QosLevel, SampleKind, SourceInfo, TimestampHint,
};

use crate::prelude::*;
#[cfg(any(test, feature = "cache-heap"))]
use crate::sync::{lock_or_panic, Mutex};
use crate::time_range::{self, contains_ntp64, ntp64_to_system_time, TimeRange, WallTime};

/// One sample retained in the cache ring for recovery / history replies.
/// `source_info` carries the sample's `(zid, eid, sn)`; the `_sn` range
/// filter reads `sn` from it (`None` for a timestamp / no-sequencing
/// publisher, which an `_sn` query then never matches — only time/`_max`
/// queries do), and a recovery reply re-stamps the whole identity.
#[derive(Clone, Debug)]
pub struct CachedSample {
    /// The concrete keyexpr the sample was published under (each reply
    /// carries its own key, the `reply ⊆ query` contract).
    pub keyexpr: String,
    /// Put payload bytes.
    pub payload: Vec<u8>,
    /// The sample's source identity `(zid, eid, sn)`, or `None` under
    /// timestamp / no sequencing (a publisher that stamps no `SourceInfo`).
    /// The `_sn` range filter reads `sn` from it, and a recovery reply
    /// re-stamps it ([`AnswerParts::keyed_meta`](wz_session_core::query_sink::AnswerParts::keyed_meta)) so a subscriber
    /// re-keys / reorders the retransmitted sample — zenoh caches the whole
    /// `Sample` with its `SourceInfo`, so the cached source identity ==
    /// the wire's. The SSOT for the sample's source: the publisher builds
    /// ONE `SourceInfo` for both the wire publish and this cache entry.
    pub source_info: Option<SourceInfo>,
    /// The sample's timestamp (the publisher stamps every cached put), used
    /// to order replies and stamp them back ([`AnswerParts::keyed_meta`](wz_session_core::query_sink::AnswerParts::keyed_meta)).
    pub timestamp: TimestampHint,
    /// R311y561 — whether the retained sample was a PUT or a DELETE.
    ///
    /// zenoh caches the whole `Sample`, and a `Sample` carries its kind, so a
    /// cached Del replays as a Del. Before this field wz's ring was Put-only by
    /// construction and `AdvancedPublisher::delete` therefore skipped the cache
    /// entirely — replaying a Del as a Put would RESURRECT a deleted key on a
    /// recovering subscriber, which is strictly worse than losing the
    /// retraction. With the kind stored, `answer_from_ring` dispatches the
    /// reply arm ([`AnswerParts::keyed_meta`](wz_session_core::query_sink::AnswerParts::keyed_meta) vs
    /// [`AnswerParts::keyed_del_meta`](wz_session_core::query_sink::AnswerParts::keyed_del_meta)) and deletes are retained like any
    /// other sample.
    pub kind: SampleKind,
    /// R311y562 — the sample's value ENCODING, replayed on recovery.
    ///
    /// zenoh caches the whole `Sample`, and a `Sample` carries its encoding, so
    /// a recovered sample renders exactly as the live one did. Before this
    /// field the ring retained no encoding and `answer_from_ring` passed a
    /// hard-coded `None`, so every recovered sample arrived with the peer's
    /// DEFAULT encoding regardless of what was published — a silent content-type
    /// corruption on exactly the samples a subscriber could not compare against
    /// the original, because it never received the original.
    ///
    /// `None` is the honest absence (a publish that set no encoding), which is
    /// distinct from "we forgot to keep it" only because this field exists.
    pub encoding: Option<EncodingHint>,
    /// R311y562 — the sample's ATTACHMENT side-band, replayed on recovery.
    ///
    /// Put-only, like the wire (`_z_push_body_encode` gates `has_attachment` on
    /// `_is_put`, `vendor/zenoh-pico/src/protocol/codec/message.c:263`), so a
    /// cached Del carries `None` by construction rather than by accident. The
    /// same reasoning as [`Self::encoding`]: an application that puts its
    /// routing metadata in the attachment lost all of it on every recovered
    /// sample.
    pub attachment: Option<Vec<u8>>,
    /// Whatever the sample keeps alive for as long as the ring holds it — see
    /// [`Retained`].
    pub retained: Option<Retained>,
    /// R3063 -- the sample's payload when it is a buffer of shared memory, KEPT AS THE BUFFER.
    ///
    /// zenoh caches the whole `Sample`, and a `Sample` whose payload lies in shared memory
    /// holds a reference to that buffer, so the chunk stays allocated while the ring holds the
    /// sample and a recovery reply sends the descriptor again
    /// (`zenoh-ext/src/advanced_cache.rs` @ `SampleBuilder::from(sample.clone())` replies the
    /// cached sample as it is). A copy of the bytes would be a recovered sample the
    /// real library would have delivered as shared memory arriving as bytes, and a second copy of
    /// what the buffer exists to avoid copying. When this is `Some`, [`Self::payload`] is EMPTY
    /// and the bytes are read through [`Self::bytes`].
    #[cfg(feature = "transport-shm")]
    pub shared: Option<wz_session_core::extshm::ShmSendHandle>,
}

/// What a cached sample keeps alive, dropped when the sample leaves the ring.
///
/// zenoh-pico's cached sample holds a reference to the key it was published on
/// (`vendor/zenoh-pico/src/net/sample.c` @
/// `_Z_RETURN_IF_ERR(_z_declared_keyexpr_copy(&dst->keyexpr, key));`), so a key
/// the publisher declared stays declared until its last cached sample is
/// evicted or the cache is freed, and that is observable: the peer is told the
/// key is gone only then. The ring is runtime-neutral and knows nothing of a
/// declaration, so it holds the reference as an opaque owner and a host that has
/// something to keep passes it in through [`CachedSample::keeping`].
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

impl CachedSample {
    /// R311y562 — a cached sample carrying no value metadata.
    ///
    /// Exists so that adding a retained field is a change to THIS function
    /// rather than to every construction site. The two fields this round added
    /// (`encoding`, `attachment`) broke ten struct literals, all of them test
    /// fixtures that never cared about the new fields — which is the signal
    /// that spelling every field at every site was the wrong shape. Callers
    /// that DO care chain [`Self::with_encoding`] / [`Self::with_attachment`].
    pub fn new(
        keyexpr: impl Into<String>,
        payload: Vec<u8>,
        source_info: Option<SourceInfo>,
        timestamp: TimestampHint,
        kind: SampleKind,
    ) -> Self {
        Self {
            keyexpr: keyexpr.into(),
            payload,
            source_info,
            timestamp,
            kind,
            encoding: None,
            attachment: None,
            retained: None,
            #[cfg(feature = "transport-shm")]
            shared: None,
        }
    }

    /// R3063 -- keep the sample's payload as the buffer of shared memory it is (see
    /// [`Self::shared`]). The `payload` given to [`Self::new`] is then not kept: pass an empty
    /// vector there, and read the bytes through [`Self::bytes`].
    #[cfg(feature = "transport-shm")]
    pub fn with_shared(mut self, shared: Option<wz_session_core::extshm::ShmSendHandle>) -> Self {
        self.shared = shared;
        self
    }

    /// The sample's payload bytes: the buffer's when it is one, the vector's otherwise.
    pub fn bytes(&self) -> &[u8] {
        #[cfg(feature = "transport-shm")]
        if let Some(shared) = &self.shared {
            return shared.bytes();
        }
        &self.payload
    }

    /// Keep `owner` alive for as long as the ring holds this sample — see
    /// [`Retained`].
    pub fn keeping(mut self, owner: Option<Retained>) -> Self {
        self.retained = owner;
        self
    }

    /// Retain the sample's value encoding, replayed on recovery.
    pub fn with_encoding(mut self, encoding: Option<EncodingHint>) -> Self {
        self.encoding = encoding;
        self
    }

    /// Retain the sample's attachment side-band, replayed on recovery.
    /// Put-only on the wire; a Del keeps `None`.
    pub fn with_attachment(mut self, attachment: Option<Vec<u8>>) -> Self {
        self.attachment = attachment;
        self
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

/// What the lock of a cache's heap panics with when a panic of its holder poisoned it.
#[cfg(any(test, feature = "cache-heap"))]
const HEAP_POISONED: &str = "advanced cache heap mutex poisoned";

mod lent;
pub(crate) mod ring;

pub use lent::{lent_span_bytes, LentCache, Overflow};
use ring::{RecordRing, Room, Stamps};

/// A sample as a put hands it to its cache, borrowed where the put holds it: a session's ring
/// copies it into a record of its own length ([`CacheBytes`]), a cache on the heap into a
/// [`CachedSample`]. The stamps a put takes only once the sample is known to fit go to
/// [`CacheStore::retain`] beside it.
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
    /// The payload when it is a buffer of shared memory, kept as the buffer
    /// ([`CachedSample::shared`]).
    #[cfg(feature = "transport-shm")]
    pub shared: Option<wz_session_core::extshm::ShmSendHandle>,
}

#[cfg(any(test, feature = "cache-heap"))]
impl SampleBody<'_> {
    /// A sample of its own on the heap, these parts copied.
    fn to_cached(&self, source_info: Option<SourceInfo>, timestamp: TimestampHint) -> CachedSample {
        self.keeping_shared(
            CachedSample::new(
                self.keyexpr,
                self.payload.to_vec(),
                source_info,
                timestamp,
                self.kind,
            )
            .with_encoding(self.encoding.map(EncodingRef::to_hint))
            .with_attachment(self.attachment.map(<[u8]>::to_vec)),
        )
    }

    /// `sample`, holding the buffer of shared memory this sample's payload is.
    #[cfg(feature = "transport-shm")]
    fn keeping_shared(&self, sample: CachedSample) -> CachedSample {
        sample.with_shared(self.shared.clone())
    }

    /// `sample`: a build without shared memory has no buffer to hold.
    #[cfg(not(feature = "transport-shm"))]
    fn keeping_shared(&self, sample: CachedSample) -> CachedSample {
        sample
    }
}

impl CachedSample {
    /// The sample's parts as a put hands them to a cache, read where this sample holds them.
    fn body(&self) -> SampleBody<'_> {
        SampleBody {
            keyexpr: &self.keyexpr,
            payload: &self.payload,
            kind: self.kind,
            encoding: self.encoding.as_ref().map(EncodingHint::view),
            attachment: self.attachment.as_deref(),
            #[cfg(feature = "transport-shm")]
            shared: self.shared.clone(),
        }
    }
}

/// The bytes of a session's ring of cached samples (`ADVANCED_CACHE_BYTES`), which every cache of
/// the session keeps its records in: memory the session reserved at its open, zeroed then, and
/// lent to one caller at a time under a lock of its own.
pub trait CacheBytes: Send + Sync {
    /// Call `with` with the ring's bytes, alone. `with` calls into nothing that takes the bytes
    /// again.
    fn with_bytes(&self, with: &mut dyn FnMut(&mut [u8]));
}

/// A cache's records in its session's ring: the ring, the cache's owner id there, and how many
/// records it keeps at most.
struct RingCache {
    bytes: Box<dyn CacheBytes>,
    owner: u32,
    max_samples: usize,
}

impl RingCache {
    /// Run `with` over the session's ring, which every ring cache was made over
    /// ([`CacheStore::in_ring`]).
    fn with_ring(&self, with: &mut dyn FnMut(&mut RecordRing<'_>)) {
        self.bytes.with_bytes(&mut |span| {
            if let Some(mut ring) = RecordRing::over(span) {
                with(&mut ring);
            }
        });
    }
}

impl Drop for RingCache {
    /// The cache's records go with it, so their bytes come back to the session's other caches.
    fn drop(&mut self) {
        let owner = self.owner;
        self.with_ring(&mut |ring| ring.forget(owner));
    }
}

/// One retained sample as an answer reads it, wherever its cache keeps it.
struct Held<'a> {
    keyexpr: &'a str,
    bytes: &'a [u8],
    source_info: Option<SourceInfo>,
    timestamp: Option<TimestampHint>,
    kind: SampleKind,
    encoding: Option<EncodingRef<'a>>,
    attachment: Option<&'a [u8]>,
    #[cfg(feature = "transport-shm")]
    shared: Option<&'a wz_session_core::extshm::ShmSendHandle>,
}

#[cfg(any(test, feature = "cache-heap"))]
impl<'a> Held<'a> {
    /// `sample`, read where it lies.
    fn of(sample: &'a CachedSample) -> Self {
        Self {
            keyexpr: &sample.keyexpr,
            bytes: sample.bytes(),
            source_info: sample.source_info.clone(),
            timestamp: Some(sample.timestamp.clone()),
            kind: sample.kind,
            encoding: sample.encoding.as_ref().map(EncodingHint::view),
            attachment: sample.attachment.as_deref(),
            #[cfg(feature = "transport-shm")]
            shared: sample.shared.as_ref(),
        }
    }
}

/// The samples a cache holds, oldest first, as an answer walks them.
trait HeldSamples {
    /// Call `each` with every sample held, oldest first.
    fn for_each_held(&self, each: &mut dyn FnMut(Held<'_>));
}

#[cfg(any(test, feature = "cache-heap"))]
impl HeldSamples for VecDeque<CachedSample> {
    fn for_each_held(&self, each: &mut dyn FnMut(Held<'_>)) {
        self.iter().for_each(|sample| each(Held::of(sample)));
    }
}

/// One cache's records in its session's ring, as an answer walks them under the ring's lock.
struct OwnedRecords<'r, 'a> {
    ring: &'r RecordRing<'a>,
    owner: u32,
}

impl HeldSamples for OwnedRecords<'_, '_> {
    fn for_each_held(&self, each: &mut dyn FnMut(Held<'_>)) {
        self.ring.each_of(self.owner, each);
    }
}

/// A cache's samples on the heap, at most `max_samples` of them.
#[cfg(any(test, feature = "cache-heap"))]
struct HeapSamples {
    samples: VecDeque<CachedSample>,
    max_samples: usize,
}

/// Where a cache keeps its samples, each under one lock: as records of its session's ring, under
/// the ring's lock ([`CacheBytes`]), whose owner and bound are fixed when the cache is made; or on
/// the heap, each a [`CachedSample`] of its own, under a lock of the cache's. The heap's form is a
/// build's whose engine keeps no ring (`cache-heap`).
enum Samples {
    /// On the heap.
    #[cfg(any(test, feature = "cache-heap"))]
    Heap(Mutex<HeapSamples>),
    /// In the session's ring.
    Ring(RingCache),
    /// In bytes a program lent the cache alone.
    Lent(LentCache),
}

impl Samples {
    /// Call `with` with the samples held, under one take of their lock, so the walks of one answer
    /// (its count and its replies) read one set of samples.
    fn with_held(&self, with: &mut dyn FnMut(&dyn HeldSamples)) {
        match self {
            #[cfg(any(test, feature = "cache-heap"))]
            Self::Heap(heap) => {
                let held = lock_or_panic(heap, HEAP_POISONED);
                with(&held.samples);
            }
            Self::Ring(cache) => {
                let owner = cache.owner;
                cache.with_ring(&mut |ring| {
                    with(&OwnedRecords {
                        ring: &*ring,
                        owner,
                    })
                });
            }
            Self::Lent(cache) => cache.with_held(with),
        }
    }

    /// Keep a new sample, and hand back what the heap let go of to make room, to be dropped once
    /// the lock is let go of. A ring lets go of what its records held as it writes over them, and
    /// holds nothing that reaches the session.
    fn keep(
        &self,
        body: SampleBody<'_>,
        source_info: Option<&SourceInfo>,
        timestamp: &TimestampHint,
    ) -> Option<CachedSample> {
        match self {
            #[cfg(any(test, feature = "cache-heap"))]
            Self::Heap(heap) => {
                let mut held = lock_or_panic(heap, HEAP_POISONED);
                let HeapSamples {
                    samples,
                    max_samples,
                } = &mut *held;
                let evicted = evict_for_one(samples, *max_samples);
                samples.push_back(body.to_cached(source_info.cloned(), timestamp.clone()));
                evicted
            }
            Self::Ring(cache) => {
                let (owner, max_samples) = (cache.owner, cache.max_samples);
                let sent = Stamps::sent(source_info, timestamp);
                let mut body = Some(body);
                cache.with_ring(&mut |ring| {
                    if let Some(body) = body.take() {
                        ring.keep(owner, Room::Bounded(max_samples), body, &sent);
                    }
                });
                None
            }
            Self::Lent(cache) => {
                cache.keep(body, source_info, timestamp);
                None
            }
        }
    }

    /// How many samples the cache holds.
    fn len(&self) -> usize {
        match self {
            #[cfg(any(test, feature = "cache-heap"))]
            Self::Heap(heap) => lock_or_panic(heap, HEAP_POISONED).samples.len(),
            Self::Ring(cache) => {
                let (owner, mut live) = (cache.owner, 0);
                cache.with_ring(&mut |ring| live = ring.live(owner));
                live
            }
            Self::Lent(cache) => cache.len(),
        }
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
fn evict_for_one(samples: &mut VecDeque<CachedSample>, max_samples: usize) -> Option<CachedSample> {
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
/// session's own key table and announced per peer. The ring and its answer are
/// the same on both, so they are one type and the host brings only the
/// declaration (the cache's queryable each host declares on its own session).
///
/// The samples lie on the heap (`CacheStore::new`, in a build with `cache-heap`) or as records of
/// the session's ring ([`Self::in_ring`]), memory the session reserved at its open and shares among
/// its caches: a put into the ring takes no memory, and is refused when its record is longer than
/// the whole ring ([`Self::check_room`]).
///
/// Cloning shares the samples: the publisher feeds them and the queryable's handler reads them,
/// and both hold one of these. A cache in the ring keeps nothing under a lock of its own, so a put
/// and an answer each take the ring's lock alone, as zenoh-pico's cache takes its one mutex; the
/// publisher's key is the publisher's to hold, beside its cache.
#[derive(Clone)]
pub struct CacheStore {
    samples: Arc<Samples>,
    /// The bytes of records the session's ring holds, for a cache in one, read without the lock:
    /// what the ring has room for is fixed at its open.
    ring_bytes: Option<usize>,
    /// R2596 — copied into the answering handler beside the samples: the reply QoS
    /// is a property of the CACHE, so it is fixed at construction exactly as
    /// the depth is, not read per query.
    replies_config: RepliesConfig,
}

impl CacheStore {
    /// An empty cache of `config`'s depth on the heap, for an engine whose sessions keep no ring
    /// of cached samples (`cache-heap`).
    #[cfg(any(test, feature = "cache-heap"))]
    pub fn new(config: CacheConfig) -> Self {
        Self::over(
            Samples::Heap(Mutex::new(HeapSamples {
                samples: VecDeque::new(),
                max_samples: config.max_samples,
            })),
            None,
            config,
        )
    }

    /// An empty cache of `config`'s depth (one sample at least, as a depth of none keeps one on
    /// the heap too) in the session's ring `bytes` lends. `None` when the bytes hold no ring: too
    /// few for one record, or not laid on a record's alignment.
    pub fn in_ring(config: CacheConfig, bytes: Box<dyn CacheBytes>) -> Option<Self> {
        let mut made = None;
        bytes.with_bytes(&mut |span| {
            if let Some(mut ring) = RecordRing::over(span) {
                made = Some((ring.register(), ring.capacity()));
            }
        });
        let (owner, ring_bytes) = made?;
        Some(Self::over(
            Samples::Ring(RingCache {
                bytes,
                owner,
                max_samples: config.max_samples.max(1),
            }),
            Some(ring_bytes),
            config,
        ))
    }

    /// A store of the samples `cache` keeps in the bytes a program lent it, answering with
    /// `config`'s QoS. Its owner gives the bytes back after [`Self::let_go`], which a handler
    /// still holding a clone of the store does not delay.
    pub fn lent(config: CacheConfig, cache: LentCache) -> Self {
        Self::over(Samples::Lent(cache), None, config)
    }

    /// Let the samples of a store in lent bytes go and give the bytes back
    /// ([`LentCache::let_go`]); nothing for a store on the heap or in the session's ring, whose
    /// samples go with the last clone.
    pub fn let_go(&self) {
        if let Samples::Lent(cache) = &*self.samples {
            cache.let_go();
        }
    }

    /// A store of `samples`, answering with `config`'s QoS.
    fn over(samples: Samples, ring_bytes: Option<usize>, config: CacheConfig) -> Self {
        Self {
            samples: Arc::new(samples),
            ring_bytes,
            replies_config: config.replies_config,
        }
    }

    /// The handler a cache queryable answers with: each inbound `get` is
    /// filtered on the `_sn` range + `_max` cap parsed from its selector and
    /// replied with the matching samples, timestamp-stamped, oldest-first.
    ///
    /// `now` answers the host's wall clock as an NTP64 word, read once per query: the "now" of
    /// the `_time` age filter, from the same base the publisher stamps samples with. The ring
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
    /// take: a ring's lock is taken before the session's, which each reply takes.
    pub fn query_handler_reading(
        &self,
        now: impl Fn() -> u64 + Send + Sync + 'static,
        read: wz_session_core::time_range::FloatRead,
    ) -> impl Fn(&QueryRef<'_>, &mut dyn ReplyOut) + Send + Sync + 'static {
        self.query_handler_filtering(now, TimeGrammar(read))
    }

    /// [`Self::query_handler`], a query's `_time` range read by `filter`: zenoh's whole grammar
    /// ([`TimeGrammar`]) or zenoh-pico's reading ([`PicoTimeReader`]), as the host's session
    /// says.
    pub fn query_handler_filtering<F: TimeFilter + Send + Sync + 'static>(
        &self,
        now: impl Fn() -> u64 + Send + Sync + 'static,
        filter: F,
    ) -> impl Fn(&QueryRef<'_>, &mut dyn ReplyOut) + Send + Sync + 'static {
        let samples = Arc::clone(&self.samples);
        let replies_config = self.replies_config;
        move |view: &QueryRef<'_>, out: &mut dyn ReplyOut| {
            let now_ntp64 = now();
            samples.with_held(&mut |held| {
                answer_from_ring(held, view, &mut *out, now_ntp64, replies_config, &filter);
            });
        }
    }

    /// Whether the cache can keep `body`: always on the heap; in the session's ring, when its
    /// record is no longer than the whole ring (`ADVANCED_CACHE_BYTES`), which room the oldest
    /// records make for it. A put asks before it takes a time or a sequence number and refuses a
    /// sample the cache cannot keep, sending nothing: a sample sent and not kept would leave empty
    /// a recovering subscriber's `get` that upstream's cache answers.
    ///
    /// A store in lent bytes answers as its cache does ([`LentCache::check_room`]), and a sample
    /// it admitted is kept ([`Self::retain`]) or withdrawn ([`Self::withdraw`]) once.
    pub fn check_room(&self, body: &SampleBody<'_>) -> Result<(), PublishError> {
        if let Samples::Lent(cache) = &*self.samples {
            return cache.check_room(body);
        }
        self.fits(body)
    }

    /// Take back what [`Self::check_room`] admitted for `body`, which a put that failed after it
    /// does not keep; nothing for a store that admits by the record's length alone.
    pub fn withdraw(&self, body: &SampleBody<'_>) {
        if let Samples::Lent(cache) = &*self.samples {
            cache.withdraw(body);
        }
    }

    /// Whether `body`'s record is no longer than the session's whole ring, for a store in one.
    fn fits(&self, body: &SampleBody<'_>) -> Result<(), PublishError> {
        match self.ring_bytes {
            Some(ring_bytes)
                if !ring::record_bytes(body).is_some_and(|bytes| bytes <= ring_bytes) =>
            {
                Err(PublishError::ExceedsCacheRoom)
            }
            _ => Ok(()),
        }
    }

    /// Keep a sample a put published, with the stamps it went out with, letting the oldest go
    /// when the cache is full, or, in lent bytes that refuse a new sample, in the room
    /// [`Self::check_room`] admitted it to. A sample [`Self::check_room`] refuses is not kept.
    ///
    /// What the heap let go of is dropped AFTER the heap's lock is released: what it
    /// [retains](Retained) may re-enter the session as it goes (a key's retraction does), and this
    /// mutex is not reentrant.
    pub fn retain(
        &self,
        body: SampleBody<'_>,
        source_info: Option<&SourceInfo>,
        timestamp: &TimestampHint,
    ) {
        if self.fits(&body).is_err() {
            wz_session_core::diag_warn!(
                "AdvancedCache{{}} a sample longer than the ring is not kept"
            );
            return;
        }
        let evicted = self.samples.keep(body, source_info, timestamp);
        drop(evicted);
    }

    /// Push a sample made on the heap into the cache, letting the oldest go when it is full
    /// (zenoh advanced_cache.rs:368-377); a cache in the ring copies it into a record, as
    /// [`Self::retain`] does. What was let go of is dropped after the lock is released, as there.
    pub fn cache_sample(&self, sample: CachedSample) {
        // A store is made over a ring or over the heap once, and its samples say which.
        #[cfg(any(test, feature = "cache-heap"))]
        {
            if let Samples::Heap(heap) = &*self.samples {
                let evicted = {
                    let mut held = lock_or_panic(heap, HEAP_POISONED);
                    let HeapSamples {
                        samples,
                        max_samples,
                    } = &mut *held;
                    let evicted = evict_for_one(samples, *max_samples);
                    samples.push_back(sample);
                    evicted
                };
                drop(evicted);
                return;
            }
        }
        // A lent cache keeps only what it admitted, so its count of admitted puts holds.
        if matches!(&*self.samples, Samples::Lent(_)) && self.check_room(&sample.body()).is_err() {
            return;
        }
        self.retain(
            sample.body(),
            sample.source_info.as_ref(),
            &sample.timestamp,
        );
    }

    /// Number of samples currently retained (test / introspection seam).
    pub fn len(&self) -> usize {
        self.samples.len()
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

/// A cache's records in its session's ring, as data: the id the ring knows them by, how many it
/// keeps at most, how many bytes of records the ring holds, and the QoS its answers carry. It holds
/// no reach of the ring and no count of anything: each call is handed the ring's bytes, so the cache
/// is data of its publisher's row, which the publisher's put and its queryable's answer read alike,
/// each under the one take of the ring's lock the caller makes, as zenoh-pico's cache is read under
/// its one mutex.
#[derive(Clone, Copy, Debug)]
pub struct CacheRows {
    owner: u32,
    max_samples: usize,
    ring_bytes: usize,
    replies_config: RepliesConfig,
}

impl CacheRows {
    /// A cache of `config`'s depth (one sample at least) registered in the ring `span` holds;
    /// `None` when the bytes hold no ring: too few for one record, or not laid on a record's
    /// alignment.
    pub fn register(config: CacheConfig, span: &mut [u8]) -> Option<Self> {
        Some(Self::registered_in(config, &mut RecordRing::over(span)?))
    }

    /// A cache of `config`'s depth (one sample at least) registered in `ring`.
    fn registered_in(config: CacheConfig, ring: &mut RecordRing<'_>) -> Self {
        Self {
            owner: ring.register(),
            max_samples: config.max_samples.max(1),
            ring_bytes: ring.capacity(),
            replies_config: config.replies_config,
        }
    }

    /// Whether the cache can keep `body`: when its record is no longer than the whole ring, which
    /// room the oldest records make for it, as [`CacheStore::check_room`] answers for a store in
    /// the ring.
    pub fn check_room(&self, body: &SampleBody<'_>) -> Result<(), PublishError> {
        if ring::record_bytes(body).is_some_and(|bytes| bytes <= self.ring_bytes) {
            Ok(())
        } else {
            Err(PublishError::ExceedsCacheRoom)
        }
    }

    /// Keep a sample a put published, with the stamps it went out with, in the ring `span` holds,
    /// letting the cache's oldest go past its depth.
    pub fn keep(
        &self,
        span: &mut [u8],
        body: SampleBody<'_>,
        source_info: Option<&SourceInfo>,
        timestamp: &TimestampHint,
    ) {
        if let Some(mut ring) = RecordRing::over(span) {
            let sent = Stamps::sent(source_info, timestamp);
            self.keep_in(&mut ring, Room::Bounded(self.max_samples), body, &sent);
        }
    }

    /// Keep `body` with its stamps as a record of the cache in `ring`, with the room `room`
    /// lets it take; whether it was kept. The one keep of a cache, wherever its ring lies: the
    /// session's, or bytes a program lent it alone ([`LentCache`]).
    // Out of line: a cache in the session's ring and one in lent bytes keep through this one body.
    #[inline(never)]
    fn keep_in(
        &self,
        ring: &mut RecordRing<'_>,
        room: Room,
        body: SampleBody<'_>,
        sent: &Stamps<'_>,
    ) -> bool {
        ring.keep(self.owner, room, body, sent)
    }

    /// Answer one query out of the cache's records in the ring `span` holds, as a store's
    /// handler does ([`CacheStore::query_handler_reading`]): `now_ntp64` is the wall clock's
    /// reading the `_time` filter resolves against, and `filter` reads a `_time` selector.
    pub fn answer<F: TimeFilter>(
        &self,
        span: &mut [u8],
        view: &QueryRef<'_>,
        out: &mut dyn ReplyOut,
        now_ntp64: u64,
        filter: &F,
    ) {
        if let Some(ring) = RecordRing::over(span) {
            self.answer_in(&ring, view, out, now_ntp64, filter);
        }
    }

    /// Answer one query out of the cache's records in `ring`: the one answer of a cache, wherever
    /// its ring lies ([`Self::keep_in`]).
    // Out of line: a cache in the session's ring and one in lent bytes answer through this one
    // body, one for each `_time` reading.
    #[inline(never)]
    fn answer_in<F: TimeFilter>(
        &self,
        ring: &RecordRing<'_>,
        view: &QueryRef<'_>,
        out: &mut dyn ReplyOut,
        now_ntp64: u64,
        filter: &F,
    ) {
        let held = OwnedRecords {
            ring,
            owner: self.owner,
        };
        answer_from_ring(&held, view, out, now_ntp64, self.replies_config, filter);
    }

    /// How many samples the cache holds in the ring `span` holds.
    pub fn live(&self, span: &mut [u8]) -> usize {
        RecordRing::over(span).map_or(0, |ring| ring.live(self.owner))
    }

    /// Let the cache's records go from the ring `span` holds, so their bytes come back to the
    /// session's other caches: what the cache's publisher does as it is retracted.
    pub fn forget(&self, span: &mut [u8]) {
        if let Some(mut ring) = RecordRing::over(span) {
            ring.forget(self.owner);
        }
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
    let matches = |s: &Held<'_>| {
        sample_matches_sn(s.source_info.as_ref().map(|si| si.sn), sn_range)
            && s.timestamp.as_ref().map_or(time_range.is_none(), |ts| {
                time_range
                    .as_ref()
                    .is_none_or(|range| F::contains(range, ts.time))
            })
    };

    // `_max`: keep the newest `m` (the ring tail), still replied oldest-first. The ring is walked
    // twice, counting and then replying, so an answer keeps no list of its own.
    let mut matched = 0usize;
    ring.for_each_held(&mut |s| {
        if matches(&s) {
            matched += 1;
        }
    });
    let mut skip = max.map_or(0, |m| matched.saturating_sub(m));

    ring.for_each_held(&mut |s| {
        if !matches(&s) {
            return;
        }
        if skip > 0 {
            skip -= 1;
            return;
        }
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
        let meta = ReplyMeta::new()
            .with_timestamp(s.timestamp.as_ref())
            .with_source_info(s.source_info.as_ref())
            .with_qos(Some(replies_config.qos()));
        // R3063 -- a sample cached as a buffer of shared memory is replied AS the buffer, so a
        // recovering subscriber that can map the segment is sent the descriptor again, as
        // upstream's cache replies the sample it holds. The bytes argument is the buffer's own
        // either way, for a sink that cannot stage one.
        #[cfg(feature = "transport-shm")]
        let meta = meta.with_shared(s.shared);
        let staged = match s.kind {
            SampleKind::Put => out.send(AnswerParts::keyed_meta(
                s.keyexpr,
                s.bytes,
                meta.with_encoding(s.encoding).with_attachment(s.attachment),
            )),
            SampleKind::Del => out.send(AnswerParts::keyed_del_meta(s.keyexpr, meta)),
        };
        // A refused sample is warned about and the replay goes on to the
        // next, as upstream's does (`zenoh-ext/src/advanced_cache.rs`
        // @ `Error replying to query`).
        if let Err(e) = staged {
            wz_session_core::diag_warn!("AdvancedCache{{}} Error replying to query: {}", e);
        }
    });
}

/// The values of `_sn`, `_max` and `_time` a cache answers by, each the first occurrence of
/// its key in the raw parameter bytes a query carries (`_sn=10..20;_max=5;_anyke`), read in one
/// walk of the list as zenoh-pico's handler reads its three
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
    text.parse().ok()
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

/// A ring of cached samples over bytes of the heap for the tests, laid on a record's alignment, and
/// lent under a lock as a session's are.
#[cfg(test)]
pub(crate) mod test_ring {
    use super::*;

    /// `span` bytes, shared by every cache made over a clone.
    #[derive(Clone)]
    pub(crate) struct HeapRing(Arc<std::sync::Mutex<Vec<u64>>>);

    impl HeapRing {
        /// A ring of `span` bytes, rounded down to words.
        pub(crate) fn new(span: usize) -> Self {
            Self(Arc::new(std::sync::Mutex::new(vec![0u64; span / 8])))
        }
    }

    impl CacheBytes for HeapRing {
        fn with_bytes(&self, with: &mut dyn FnMut(&mut [u8])) {
            let mut words = self.0.lock().unwrap();
            let len = words.len() * 8;
            // SAFETY: the words are this ring's, borrowed mutably under its lock for the call, and
            // any bytes are a valid `u8`.
            let bytes =
                unsafe { core::slice::from_raw_parts_mut(words.as_mut_ptr().cast::<u8>(), len) };
            with(bytes);
        }
    }
}

#[cfg(test)]
mod tests;
