// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! R311y69 — `ext-pubsub-advanced-publisher` (§5.25): a publisher that
//! stamps a per-sample `SourceInfo` sequence number, retains its samples
//! in a `CacheStore` for recovery, and announces its existence with
//! an `@adv` liveliness token.
//!
//! The wz mirror of zenoh-ext `advanced_publisher.rs`. On each
//! `PublisherBlock::put_with` it (1) reads-and-increments a per-publisher
//! sequence counter and stamps it onto the wire sample's `SourceInfo`
//! (`(zid, eid, sn)`), (2) stamps a timestamp, (3) pushes the
//! sample into its cache ring, and (4) publishes. A subscriber detects the
//! publisher via the liveliness token on
//! `<key_expr>/@adv/pub/<zid>/<eid|uhlc>/_` and recovers missed samples by
//! `get`-ing the cache there with an `_sn` range (the
//! `ext-pubsub-advanced-recovery` round).
//!
//! An advanced publisher is its host's plain publisher and a block of data beside it: what is
//! refused before anything is declared ([`PublisherPlan`]), and what every sample stamps and keeps
//! and what a beacon says (`PublisherBlock`), are written once, here. Each host declares the
//! entities the plan asks for on its own session, as its own plain doors declare them (the Rust
//! API's session, the zenoh-c ABI's session or node, the pico ABI's block over its arena), and
//! sends each sample through its own publisher. Nothing here spawns a task, reads a clock or holds
//! a socket.

use alloc::borrow::Cow;
#[cfg(any(test, feature = "cache-heap", feature = "transport-shm"))]
use alloc::sync::Arc;
#[cfg(feature = "ext-pubsub-sample-miss-detection")]
use core::sync::atomic::AtomicBool;
use core::sync::atomic::{AtomicU32, Ordering};
use core::time::Duration;

use wz_node_time::node_clock::{DataStamp, NodeHlcRef};
use wz_node_time::timestamp_source::wall_clock_ntp64;
use wz_session_core::locality::Locality;
use wz_session_core::publish_options::{PublishError, PublishOptions};
use wz_session_core::qos::{CongestionControl, Priority};
use wz_session_core::reliability::Reliability;
use wz_session_core::sample::{
    CarriedEncoding, EncodingHint, EncodingRef, SampleKind, SourceInfo, SourceRef, TimestampHint,
};
use wz_session_core::session_zid::SessionZid;

#[cfg(any(test, feature = "cache-heap"))]
use crate::advanced_cache::CacheStore;
use crate::advanced_cache::{CacheConfig, CacheIn, CacheRoom, SampleBody};
use crate::prelude::*;

/// How an advanced publisher tags its samples for downstream detection /
/// recovery. Mirror of zenoh-ext `Sequencing` (advanced_publisher.rs:55-59).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sequencing {
    /// No per-sample tag (a plain publisher with the `@adv` decorations).
    None,
    /// Tag the timestamp only (the `uhlc` discriminator in the `@adv` KE).
    Timestamp,
    /// Tag a per-publisher monotonic sequence number into `SourceInfo`
    /// (the recovery-capable mode; the `<eid>` discriminator in the KE).
    SequenceNumber,
}

/// Heartbeat (last-sample-miss-detection) configuration. Mirror of zenoh-ext
/// `MissDetectionConfig` (advanced_publisher.rs:66-104). `heartbeat` /
/// `sporadic_heartbeat` are mutually exclusive (the last one wins); both set the
/// `(period, sporadic)` state-publisher tuple. Always present (signature-stable);
/// the beacon-emit timer is `ext-pubsub-sample-miss-detection`-gated, so the
/// option is a documented no-op when the feature is off.
#[derive(Clone, Copy, Debug, Default)]
pub struct MissDetectionConfig {
    /// `Some((period, sporadic))` enables the heartbeat beacon: every `period`
    /// the publisher emits its last published sn. `sporadic = false` emits every
    /// period regardless; `true` emits only when the sn advanced since the last
    /// beacon (zenoh advanced_publisher.rs:385-419).
    state_publisher: Option<(Duration, bool)>,
}

impl MissDetectionConfig {
    /// Periodic heartbeat: emit the last sn every `period` (zenoh
    /// `MissDetectionConfig::heartbeat`).
    pub fn heartbeat(mut self, period: Duration) -> Self {
        self.state_publisher = Some((period, false));
        self
    }

    /// Sporadic heartbeat: emit the last sn every `period` but only when it
    /// changed since the last beacon (zenoh `sporadic_heartbeat`).
    pub fn sporadic_heartbeat(mut self, period: Duration) -> Self {
        self.state_publisher = Some((period, true));
        self
    }
}

/// R311y562 — per-put value metadata for `PublisherBlock::put_with`.
///
/// The fields upstream lets a caller set on an advanced put: the encoding, the attachment and,
/// for a host whose contract keeps it, the timestamp. zenoh's publisher stamps the put's builder
/// and lets the caller's own timestamp replace that stamp (`zenoh-ext/src/advanced_publisher.rs`
/// @ `builder = builder.timestamp(hlc.new_timestamp());`, then the builder's
/// `fn timestamp<TS: Into<Option<uhlc::Timestamp>>>(self, timestamp: TS) -> Self {`), so a host
/// hands the caller's timestamp here, a zenoh-pico program's too, whose own library writes its
/// stamp over it (the cell `ze_advanced_publisher_put 0 scene-timestamp`).
/// The source info is the publisher's on every contract.
///
/// `#[non_exhaustive]`, matching [`AdvancedPublisherOptions`]: the QoS trio
/// (priority / congestion control / express) also rides upstream's struct and
/// is a later round's wiring, which must not break a struct literal here.
///
/// Each value is the options' own or lent by its holder for as long as the put runs, as a plain
/// publish's options take them ([`PublishOptions`]): a C program's encoding and attachment are
/// read where the program keeps them, and the put copies them only into its cache's record.
#[derive(Clone, Debug, Default)]
#[non_exhaustive]
pub struct AdvancedPutOptions<'a> {
    /// The value's encoding — the inner `MsgPut` E-flag. Rides both the wire
    /// publish and the cache entry, so a recovered sample renders identically.
    pub encoding: Option<CarriedEncoding<'a>>,
    /// An opaque attachment side-band — the inner body ext id 0x03. Put-only
    /// on the wire, so there is no delete-side counterpart.
    pub attachment: Option<Cow<'a, [u8]>>,
    /// The caller's timestamp, which the sample is sent and kept with in place of the
    /// publisher's stamp; `None` for the publisher's. Lent alone: the sample takes a copy of its
    /// own as it is stamped.
    pub timestamp: Option<&'a TimestampHint>,
}

impl<'a> AdvancedPutOptions<'a> {
    /// The options of a put whose caller keeps its encoding, its attachment and its `timestamp`,
    /// where it has them, for as long as the put runs: the publisher's stamp where `timestamp` is
    /// `None`.
    pub fn lent(
        encoding: Option<EncodingRef<'a>>,
        attachment: Option<&'a [u8]>,
        timestamp: Option<&'a TimestampHint>,
    ) -> Self {
        Self {
            encoding: encoding.map(CarriedEncoding::Lent),
            attachment: attachment.map(Cow::Borrowed),
            timestamp,
        }
    }

    /// Set the value encoding, the options' own.
    pub fn with_encoding(mut self, encoding: EncodingHint) -> Self {
        self.encoding = Some(CarriedEncoding::Owned(encoding));
        self
    }

    /// Set the value encoding, read where its holder keeps it for as long as the put runs.
    pub fn with_encoding_ref(mut self, encoding: EncodingRef<'a>) -> Self {
        self.encoding = Some(CarriedEncoding::Lent(encoding));
        self
    }

    /// Set the attachment side-band, the options' own.
    pub fn with_attachment(mut self, attachment: impl Into<Vec<u8>>) -> Self {
        self.attachment = Some(Cow::Owned(attachment.into()));
        self
    }

    /// Set the attachment side-band, read where its holder keeps it for as long as the put runs.
    pub fn with_attachment_lent(mut self, attachment: &'a [u8]) -> Self {
        self.attachment = Some(Cow::Borrowed(attachment));
        self
    }

    /// Set the caller's timestamp, which replaces the publisher's stamp, read where its holder keeps
    /// it for as long as the put runs.
    pub fn with_timestamp(mut self, timestamp: &'a TimestampHint) -> Self {
        self.timestamp = Some(timestamp);
        self
    }
}

/// Construction options for an advanced publisher.
///
/// R311y93 (review S3) — `#[non_exhaustive]` for additive-field stability (the
/// sibling advanced-subscriber options and [`AdvancedPublisherError`] carry it
/// too): a future option field cannot break a downstream struct-literal
/// construction. External callers build from [`Default`] plus the public fields;
/// in-crate construction is unaffected.
/// R2619 — NO LONGER `Copy`: [`Self::publisher_detection_metadata`] is a
/// caller-supplied key expression and so owns a `String`. This is the same
/// trade the subscriber's options made at R311y826 for the same field on the
/// subscriber side, and it is recorded here so the two read alike. `Clone`
/// stays.
#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct AdvancedPublisherOptions {
    /// Per-sample tagging mode.
    pub sequencing: Sequencing,
    /// When `Some`, retain published samples in a cache of this depth for
    /// recovery / history (declares the `@adv` cache queryable).
    pub cache: Option<CacheConfig>,
    /// When `true`, declare the `@adv` liveliness token so subscribers can
    /// detect this publisher (zenoh `publisher_detection`).
    pub publisher_detection: bool,
    /// R311y85 — last-sample-miss-detection: when its `state_publisher` is set,
    /// start the heartbeat beacon on the host's timer. Requires `SequenceNumber`
    /// sequencing and the `ext-pubsub-sample-miss-detection` feature (a documented
    /// no-op otherwise). Where the timer runs is the host's: the tokio runtime
    /// runs it on the process's own `net` runtime, as upstream's does, so the
    /// declaring thread need not be inside a tokio runtime (R3064).
    pub sample_miss_detection: MissDetectionConfig,
    /// R2618 — the publisher-side locality predicate, upstream's
    /// `zenoh-ext/src/advanced_publisher.rs` @ `pub fn allowed_destination(mut self, destination: Locality) -> Self {`.
    pub allowed_destination: Locality,
    /// R2618 — the link-layer reliability hint, upstream's
    /// `zenoh-ext/src/advanced_publisher.rs` @ `pub fn reliability(self, reliability: Reliability) -> Self {`.
    pub reliability: Reliability,
    /// R2618 — the outer QoS priority, upstream's
    /// `zenoh-ext/src/advanced_publisher.rs` @ `fn priority(self, priority: Priority) -> Self {`.
    ///
    /// A DOCUMENTED NO-OP without the `pubsub-qos` feature, exactly as
    /// `sample_miss_detection` is without its own: the setter this folds into
    /// is gated, and `ext-pubsub-advanced-publisher` does not compose it. The
    /// field is ungated so a struct literal keeps compiling either way, which
    /// is the same shape [`AdvancedPutOptions`]'s encoding / attachment take.
    pub priority: Priority,
    /// R2618 — congestion control, upstream's
    /// `zenoh-ext/src/advanced_publisher.rs` @ `fn congestion_control(self, congestion_control: CongestionControl) -> Self {`.
    /// `pubsub-qos`-gated in effect, as [`Self::priority`] documents.
    pub congestion_control: CongestionControl,
    /// R2618 — the express (no-batching) bit, upstream's
    /// `zenoh-ext/src/advanced_publisher.rs` @ `fn express(self, is_express: bool) -> Self {`.
    /// `pubsub-qos`-gated in effect, as [`Self::priority`] documents.
    pub express: bool,
    /// R2619 — application metadata carried in the publisher's `@adv` key
    /// expression, upstream's
    /// `zenoh-ext/src/advanced_publisher.rs` @ `pub fn publisher_detection_metadata<TryIntoKeyExpr>(mut self, meta: TryIntoKeyExpr) -> Self`.
    ///
    /// `None` (default) keeps the `_` routing-workaround chunk this publisher
    /// always emitted. A value SUBSTITUTES for that chunk and may be
    /// multi-chunk, matching the subscriber side's long-standing shape.
    ///
    /// ⚠ A value makes the derived `@adv` expression depend on caller input, so
    /// it is judged at declare time: a text that is no key expression in canon
    /// form is refused as [`AdvancedPublisherError::InvalidAdvKeyexpr`] rather
    /// than put on the wire.
    pub publisher_detection_metadata: Option<String>,
    /// Gate each link that comes up after the declaration on the publisher's cache: the link
    /// takes none of the publisher's puts until the cache's queryable has returned from a query
    /// that came over it, or this many milliseconds have passed since it came up. The links that
    /// stand at the declaration are not gated. `None` (default) gates nothing, as upstream. Asks
    /// the cache ([`Self::cache`]) and an engine that keeps such a gate: refused otherwise, as
    /// [`AdvancedPublisherError::LinkGateWithoutCache`] and [`AdvancedPublisherError::LinkGate`].
    #[cfg(feature = "link-history-gate")]
    pub link_history: Option<core::num::NonZeroU32>,
}

/// R2618 — the five wire knobs an advanced publisher carries, folded onto
/// EVERY publish it makes through ONE function.
///
/// The fold is a type rather than a chain repeated at each call site because
/// there are two of them -- the Put and the Del -- and they have already drifted
/// once on exactly this axis: the Del site documents that it deliberately omits
/// the encoding / attachment chain, which is correct for those two and would be
/// wrong for these five. QoS, locality and reliability are properties of the
/// PUBLISHER, so a Del must carry them as a Put does; keeping them in one place
/// is what stops the next edit applying them to one arm only.
#[derive(Clone, Copy, Debug)]
struct WireQos {
    allowed_destination: Locality,
    reliability: Reliability,
    // The QoS trio is folded only by a build with `pubsub-qos`, which alone has its setters.
    #[cfg(feature = "pubsub-qos")]
    priority: Priority,
    #[cfg(feature = "pubsub-qos")]
    congestion_control: CongestionControl,
    #[cfg(feature = "pubsub-qos")]
    express: bool,
}

impl WireQos {
    fn from_options(options: &AdvancedPublisherOptions) -> Self {
        Self {
            allowed_destination: options.allowed_destination,
            reliability: options.reliability,
            #[cfg(feature = "pubsub-qos")]
            priority: options.priority,
            #[cfg(feature = "pubsub-qos")]
            congestion_control: options.congestion_control,
            #[cfg(feature = "pubsub-qos")]
            express: options.express,
        }
    }

    /// Fold these knobs onto a publish. Each gated call sits behind the gate of
    /// the SETTER it calls, which is the discipline the encoding / attachment
    /// folds in this file already record paying for: an ungated call compiles
    /// under this crate's default features and breaks the `wz` facade's
    /// `--features ext-pubsub-advanced-publisher` build.
    fn apply<'a>(&self, opts: PublishOptions<'a>) -> PublishOptions<'a> {
        let opts = opts
            .with_locality(self.allowed_destination)
            .with_reliability(self.reliability);
        // ⚠ THE QOS FOLD IS CONDITIONAL, AND THE CONTROL IS WHY. Applied
        // unconditionally it ATTACHES a qos byte where a bare `put()` carries
        // none: measured, a default advanced publisher went from `None` to
        // `Some(5)` -- `Priority::DEFAULT` written out explicitly. In this tree
        // an ABSENT qos already MEANS the defaults ("No QoS attached -> DEFAULT
        // conduit band (byte-identical to a pre-QoS send)", the sibling pin in
        // the tokio session's tests), so writing them is not a no-op on the wire: it
        // adds an extension every default publisher would suddenly emit.
        //
        // So the byte is attached only when one of the three actually departs
        // from the wire default. That is what makes "a default config publishes
        // what it published before" true rather than merely claimed, and the
        // second arm of the witness grades exactly this.
        #[cfg(feature = "pubsub-qos")]
        let opts = if self.priority != Priority::DEFAULT
            || self.congestion_control != CongestionControl::Drop
            || self.express
        {
            opts.with_priority(self.priority)
                .with_congestion_control(self.congestion_control)
                .with_express(self.express)
        } else {
            opts
        };
        opts
    }
}

impl Default for AdvancedPublisherOptions {
    fn default() -> Self {
        Self {
            sequencing: Sequencing::SequenceNumber,
            cache: Some(CacheConfig::default()),
            publisher_detection: true,
            sample_miss_detection: MissDetectionConfig::default(),
            // R2618 — the five defaults are the PUBLISH path's own, not a
            // second opinion about them: `PublishOptions::put()` starts at
            // these values, so an `AdvancedPublisherOptions::default()`
            // publishes byte-identically to before this round.
            allowed_destination: Locality::default(),
            reliability: Reliability::default(),
            // `Priority` and `CongestionControl` implement no `Default` — they
            // carry NAMED wire defaults instead, and those names are what the
            // publish path means by "unset": `Priority::DEFAULT` is `Data`
            // (`Z_PRIORITY_DEFAULT`) and `Z_CONGESTION_CONTROL_DEFAULT` is
            // `Drop`. Spelling them rather than reaching for a derive is the
            // point: a `Default` impl on those enums would be a SECOND opinion
            // about a value the wire already fixes.
            priority: Priority::DEFAULT,
            congestion_control: CongestionControl::Drop,
            express: false,
            publisher_detection_metadata: None,
            #[cfg(feature = "link-history-gate")]
            link_history: None,
        }
    }
}

impl AdvancedPublisherOptions {
    /// Gate each link that comes up after the declaration on the publisher's cache, for at most
    /// `wait_ms` milliseconds a link ([`Self::link_history`]).
    #[cfg(feature = "link-history-gate")]
    pub fn with_link_history(mut self, wait_ms: core::num::NonZeroU32) -> Self {
        self.link_history = Some(wait_ms);
        self
    }
}

/// A refusal a host gave for one of the entities it declares, in the host's own terms.
///
/// The block does not know what a host's declarations can fail with: a runtime session's are
/// its queryable and token errors, a C session's a pico result code. The host boxes its own error
/// and the publisher reports it unchanged, so the cause is readable and nothing about it is
/// flattened to a string.
#[derive(Debug)]
pub struct PlaneError(Box<dyn core::error::Error + Send + Sync + 'static>);

impl PlaneError {
    /// Wrap a host's own error.
    pub fn new(error: impl core::error::Error + Send + Sync + 'static) -> Self {
        Self(Box::new(error))
    }

    /// The error the host gave.
    pub fn cause(&self) -> &(dyn core::error::Error + Send + Sync + 'static) {
        &*self.0
    }
}

impl core::fmt::Display for PlaneError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        self.0.fmt(f)
    }
}

impl core::error::Error for PlaneError {
    fn source(&self) -> Option<&(dyn core::error::Error + 'static)> {
        Some(&*self.0)
    }
}

/// Why declaring an advanced publisher failed.
#[derive(Debug)]
#[non_exhaustive]
pub enum AdvancedPublisherError {
    /// The cache queryable declaration was rejected.
    Cache(PlaneError),
    /// The `@adv` liveliness token declaration was rejected.
    Token(PlaneError),
    /// R2485 — [`Sequencing::Timestamp`] was asked for on a node that does not
    /// stamp, so the timestamps this publisher's downstream de-duplication
    /// keys on would not come from an HLC at all.
    ///
    /// Upstream refuses the same construction rather than degrading it:
    /// `zenoh-ext/src/advanced_publisher.rs` @ `if conf.session.hlc().is_none() {`
    /// guards a `bail!` naming the `timestamping` setting. wz models the same
    /// absence — [`NodeHlc`](wz_node_time::node_clock::NodeHlc) holds an `Option` and answers
    /// [`is_stamping`](wz_node_time::node_clock::NodeHlc::is_stamping) `false` for a
    /// role whose `timestamping.enabled` entry is off — so the state upstream
    /// refuses to build on is reachable here and gets the same answer.
    ///
    /// The alternative wz used to take was silent: `FallbackStamp` would hand
    /// out wall-clock stamps and the `@adv` keyexpr would still advertise the
    /// `uhlc` discriminator, so a subscriber de-duplicating on those timestamps
    /// was told they were HLC-quality when they were not.
    TimestampingDisabled,
    /// The derived `@adv` text is no key expression: the base or the caller's
    /// detection metadata is not one in canon form.
    ///
    /// Upstream cannot reach this state at all. Its suffix is assembled from
    /// already-validated `KeyExpr` values by `Div`
    /// (`zenoh-ext/src/advanced_publisher.rs` @ `let suffix = KE_ADV_PREFIX / KE_PUB / &id.zid().into_keyexpr();`),
    /// so the derived expression is well-formed BY CONSTRUCTION and the only
    /// construction-time failure left for it to propagate is the declaration
    /// itself. wz takes the base as `impl Into<String>`, so the invalid state is
    /// representable here and has to be refused somewhere.
    ///
    /// Judged for every configuration at once: no send judges a key, so a
    /// publisher that only beacons would put a text that is no key expression
    /// on the wire where one with a cache or a token, whose declarations make a
    /// key of the same text, is refused. A session's publish judges no key, so
    /// no caller would learn it.
    InvalidAdvKeyexpr(wz_session_core::keyexpr_canon::KeyexprRefusal),
    /// The host the publisher was declared on could not declare one of its
    /// entities, for a reason of its own — a key table out of ids, say: which
    /// entity, and the result code the host's C ABI gave for it. A runtime
    /// session never raises this.
    Plane {
        /// The entity the host could not declare: `"publisher"`, `"cache queryable"`,
        /// `"liveliness token"` or `"beacon publisher"`.
        entity: &'static str,
        /// The result code of the host's C ABI for the refusal.
        code: i8,
    },
    /// The session has handed out every `u32` entity id a publisher's
    /// `SourceInfo` can carry (`commons/zenoh-protocol/src/core/mod.rs` @
    /// `pub type EntityId = u32;`). Upstream's counter wraps onto ids a live
    /// entity may still hold; wz refuses the declaration instead.
    EntityIdsExhausted,
    /// The session keeps its caches' samples in a ring it reserved at its open
    /// (`ADVANCED_CACHE_BYTES`), and its ring holds no record: too few bytes
    /// for one. Refused before anything is declared; upstream's cache takes the
    /// heap instead.
    CacheRingUnavailable,
    /// A gate of each new link ([`AdvancedPublisherOptions::link_history`]) asked of a publisher
    /// that keeps no cache: the gate opens on the cache's answer, and there is none. Refused
    /// before anything is declared.
    #[cfg(feature = "link-history-gate")]
    LinkGateWithoutCache,
    /// The session's engine refused the gate of each new link: an engine that keeps no such gate
    /// (`Refusal::NotHonoured`), a session that is closed, or one whose table of gated publishers
    /// is full (`Refusal::TableFull`). What stood is retracted.
    #[cfg(feature = "link-history-gate")]
    LinkGate(wz_capi_port::Refusal),
}

/// A chunk of shared memory an advanced publisher puts: its bytes, for a peer that did not
/// negotiate shared memory, and the handle a descriptor is sent from, for one that did.
///
/// The block stamps a chunk put exactly as it stamps a bytes put (the same sequence number, the
/// same stamping, the same QoS), so what a chunk IS belongs to the runtime that maps segments and
/// the block only asks for these two things of it. A host that holds the concrete type gets it
/// back through [`Self::into_any`].
#[cfg(feature = "transport-shm")]
pub trait ShmChunk: Send + Sync + 'static {
    /// The chunk's bytes, read in place.
    fn bytes(&self) -> &[u8];

    /// The handle the sample is cached by and the descriptor is sent from: the chunk stays
    /// allocated for as long as the handle is held.
    fn send_handle(self: Arc<Self>) -> wz_session_core::extshm::ShmSendHandle;

    /// The concrete value behind the trait object, for a host that sends a descriptor.
    fn into_any(self: Arc<Self>) -> Arc<dyn core::any::Any + Send + Sync>;
}

/// An advanced publisher's options and key, checked before anything is declared.
///
/// What can be refused without a declaration is refused here, so a host declares nothing for a
/// publisher that would be refused. The host then declares, in the reference library's order
/// (`vendor/zenoh-pico/src/api/advanced_publisher.c` @
/// `z_result_t ze_declare_advanced_publisher(const z_loaned_session_t *zs, ze_owned_advanced_publisher_t *pub,`),
/// the plain publisher with [`Self::publisher_options`], the cache's queryable when [`Self::cache`]
/// asks for one, the token when [`Self::detection`] does, both on [`Self::adv_keyexpr`], and the
/// beacon's job (`PublisherBlock::beacon_tick`), each as its own session declares it. It retracts
/// them in the order of
/// `vendor/zenoh-pico/src/api/advanced_publisher.c` @
/// `z_result_t _ze_undeclare_advanced_publisher_clear(_ze_advanced_publisher_t *pub) {`: the
/// publisher, the token, the beacon's job, the cache's queryable, and last the block, whose cache
/// holds the samples.
pub struct PublisherPlan {
    keyexpr: String,
    options: AdvancedPublisherOptions,
    zid: SessionZid,
    qos: WireQos,
}

impl PublisherPlan {
    /// The plan of a publisher on `keyexpr` with `options`, for a session of `zid` that has a clock
    /// to stamp timestamps from when `stamps` says so; refused as nothing is declared.
    pub fn check(
        keyexpr: impl Into<String>,
        options: AdvancedPublisherOptions,
        zid: SessionZid,
        stamps: bool,
    ) -> Result<Self, AdvancedPublisherError> {
        // Upstream derives the sequencing from what was asked, miss detection setting sequence
        // numbers (`zenoh-ext/src/advanced_publisher.rs` @
        // `pub fn sample_miss_detection(mut self, config: MissDetectionConfig) -> Self {`); the
        // fields are public here, so the request wins at the one point every host passes through.
        #[cfg(feature = "ext-pubsub-sample-miss-detection")]
        let options = {
            let mut options = options;
            if options.sample_miss_detection.state_publisher.is_some() {
                options.sequencing = Sequencing::SequenceNumber;
            }
            options
        };
        // Upstream refuses timestamp sequencing on a node that does not stamp
        // (`zenoh-ext/src/advanced_publisher.rs` @ `if conf.session.hlc().is_none() {`): wall-clock
        // stamps under the `uhlc` discriminator would tell a subscriber they are a clock's.
        if options.sequencing == Sequencing::Timestamp && !stamps {
            return Err(AdvancedPublisherError::TimestampingDisabled);
        }
        // The gate opens on the cache's answer to the node behind the link, so a publisher with
        // no cache would hold every new link for the whole wait and then open it on nothing.
        #[cfg(feature = "link-history-gate")]
        if options.link_history.is_some() && options.cache.is_none() {
            return Err(AdvancedPublisherError::LinkGateWithoutCache);
        }
        let qos = WireQos::from_options(&options);
        let plan = Self {
            keyexpr: keyexpr.into(),
            options,
            zid,
            qos,
        };
        // The publisher's keys are made here, of the caller's texts, so their form is judged here:
        // the derived key holds the base and the metadata whole. The entity id is digits and cannot
        // change whether the key parses, so it is read at id 0 before the publisher that takes the
        // id is declared.
        wz_session_core::keyexpr_canon::validate_keyexpr(&plan.adv_keyexpr(0))
            .map_err(AdvancedPublisherError::InvalidAdvKeyexpr)?;
        Ok(plan)
    }

    /// The publisher's key.
    pub fn keyexpr(&self) -> &str {
        &self.keyexpr
    }

    /// The options the plain publisher is declared with: the publisher's wire knobs, folded as its
    /// samples carry them, so its matching reads the locality its samples go out with.
    pub fn publisher_options(&self) -> PublishOptions<'static> {
        self.qos.apply(PublishOptions::put())
    }

    /// The cache the publisher keeps its samples in, `None` for none.
    pub fn cache(&self) -> Option<CacheConfig> {
        self.options.cache
    }

    /// Whether the publisher declares its `@adv` liveliness token.
    pub fn detection(&self) -> bool {
        self.options.publisher_detection
    }

    /// The longest a link that comes up after the declaration waits for the cache before it takes
    /// the publisher's puts, `None` for no gate ([`AdvancedPublisherOptions::link_history`]).
    #[cfg(feature = "link-history-gate")]
    pub fn link_history(&self) -> Option<core::num::NonZeroU32> {
        self.options.link_history
    }

    /// The publisher's `@adv` key once its plain publisher took the entity id `eid`: the key of its
    /// cache's queryable, its token and its beacon (the shared `@adv` grammar,
    /// [`crate::advanced_ke`]).
    pub fn adv_keyexpr(&self, eid: u32) -> String {
        let eid = match self.options.sequencing {
            Sequencing::SequenceNumber => Some(eid),
            Sequencing::Timestamp | Sequencing::None => None,
        };
        crate::advanced_ke::entity_adv_ke(
            &self.keyexpr,
            crate::advanced_ke::KE_ADV_PUB,
            &self.zid,
            eid,
            self.options.publisher_detection_metadata.as_deref(),
        )
    }

    /// The block of a publisher whose plain publisher took the entity id `eid`, keeping its samples
    /// in `cache` (made from [`Self::cache`] where the host keeps caches).
    #[cfg(any(test, feature = "cache-heap"))]
    pub fn into_block(self, eid: u32, cache: Option<CacheStore>) -> PublisherBlock {
        #[cfg(feature = "ext-pubsub-sample-miss-detection")]
        let adv_keyexpr = self.adv_keyexpr(eid);
        // A period under a millisecond truncates to none, which would spin the job.
        #[cfg(feature = "ext-pubsub-sample-miss-detection")]
        let heartbeat = heartbeat_spawn_params(&self.options).map(|(period, sporadic)| {
            (
                Duration::from_millis((period.as_millis() as u64).max(1)),
                sporadic,
            )
        });
        let seqnum = match self.options.sequencing {
            Sequencing::SequenceNumber => Some(Arc::new(AtomicU32::new(0))),
            Sequencing::Timestamp | Sequencing::None => None,
        };
        PublisherBlock {
            keyexpr: self.keyexpr,
            zid: self.zid,
            eid,
            seqnum,
            qos: self.qos,
            cache,
            #[cfg(feature = "ext-pubsub-sample-miss-detection")]
            adv_keyexpr,
            #[cfg(feature = "ext-pubsub-sample-miss-detection")]
            heartbeat,
        }
    }
}

/// What one put keeps of its payload: bytes, or a chunk of shared memory, which the cache keeps as
/// the chunk so a recovery reply replays it as shared memory.
pub enum SamplePayload<'a> {
    /// The payload's bytes.
    Bytes(&'a [u8]),
    /// A chunk of shared memory, kept as the chunk.
    #[cfg(feature = "transport-shm")]
    Chunk(&'a Arc<dyn ShmChunk>),
}

/// One sample an advanced publisher puts: its key, its payload, the encoding and attachment the
/// put lends, and its kind.
pub struct OnePut<'a> {
    /// The publisher's key.
    pub keyexpr: &'a str,
    /// What the cache keeps of the payload.
    pub payload: SamplePayload<'a>,
    /// The encoding and the attachment the put carries.
    pub options: AdvancedPutOptions<'a>,
    /// A Put or a Del.
    pub kind: SampleKind,
}

/// Who stamps a sample: the publisher's session's zid, its entity id, the counter of sequence
/// numbers when it numbers its samples, and when a sample takes its number.
pub struct SampleStamps<'a> {
    /// The session's zid, the timestamp's id and the source info's.
    pub zid: &'a [u8],
    /// The publisher's entity id.
    pub eid: u32,
    /// The number the next sample takes; `None` for a publisher that numbers none.
    pub counter: Option<&'a AtomicU32>,
    /// Whether the number is taken before the time or after it.
    pub order: NumberOrder,
}

/// When a numbered sample takes its number, against its time.
///
/// A door hands its value; which values an image can hand is set by the door crates it links,
/// each turning on the feature of each order it may hand (`number-after-time`,
/// `number-before-time`). The put body reads the value through [`Self::linked`], so an image
/// that links one order alone keeps that order's arm and no other, as an
/// [`AdvancedContract`](crate::advanced_contract::AdvancedContract) is read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NumberOrder {
    /// After its time: a sample refused for want of a time takes no number, so no subscriber is
    /// told of a miss for a sample that was never sent. zenoh's time is never refused, so its
    /// hosts read no difference.
    AfterTime,
    /// Before its time, as zenoh-pico's publisher takes it
    /// (`vendor/zenoh-pico/src/api/advanced_publisher.c` @
    /// `(uint32_t)_z_atomic_size_fetch_add(&_Z_RC_IN_VAL(&pub->_state)->_seqnumber, 1, _z_memory_order_relaxed);`,
    /// before its `z_timestamp_new`): a sample refused for want of a time spends a number, which
    /// a subscriber reads as a miss.
    BeforeTime,
}

/// The one order the image links, when its door crates turn on one order's feature alone;
/// `None` with both on or neither, where the put body reads the value its door handed.
const LINKED_ORDER: Option<NumberOrder> = match (
    cfg!(feature = "number-after-time"),
    cfg!(feature = "number-before-time"),
) {
    (true, false) => Some(NumberOrder::AfterTime),
    (false, true) => Some(NumberOrder::BeforeTime),
    _ => None,
};

impl Default for NumberOrder {
    /// The order the image links, after the time where it links both or neither.
    fn default() -> Self {
        match LINKED_ORDER {
            Some(only) => only,
            None => Self::AfterTime,
        }
    }
}

impl NumberOrder {
    /// The order the put body takes a number in: the one the image links where it links one
    /// alone, a constant the other order's arm folds away behind, and otherwise this value. A
    /// value no door of the image hands is unreachable, refused by a debug build.
    #[inline(always)]
    pub fn linked(self) -> Self {
        match LINKED_ORDER {
            Some(only) => {
                debug_assert!(
                    self == only,
                    "no door of this image hands this order of a number and its time"
                );
                only
            }
            None => self,
        }
    }
}

/// Where a publisher's samples are kept, as the one put body asks it: the room a sample will be
/// kept in, before it takes a time or a number, and the sample with the stamps it goes out with,
/// in that room, before it is sent. A cache on the heap is one (`CacheStore`), and a cache in a
/// memory of them another ([`CacheIn`]).
pub trait SampleKeep {
    /// Admit `body`: the room the cache will keep it in, or the refusal of a cache that cannot.
    fn check_room(&self, body: &SampleBody<'_>) -> Result<CacheRoom, PublishError>;

    /// Keep `body`, to be sent with `source_info` and `timestamp` (the stamps the put's options
    /// carried), in the room [`Self::check_room`] admitted it to.
    fn keep(
        &self,
        room: CacheRoom,
        body: &SampleBody<'_>,
        source_info: Option<SourceRef<'_>>,
        timestamp: &TimestampHint,
    );

    /// Give back the room [`Self::check_room`] admitted a sample to, for a put refused its
    /// time after it, which keeps nothing.
    fn withdraw(&self, room: CacheRoom);
}

#[cfg(any(test, feature = "cache-heap"))]
impl SampleKeep for CacheStore {
    fn check_room(&self, body: &SampleBody<'_>) -> Result<CacheRoom, PublishError> {
        CacheStore::check_room(self, body)
    }

    fn keep(
        &self,
        room: CacheRoom,
        body: &SampleBody<'_>,
        source_info: Option<SourceRef<'_>>,
        timestamp: &TimestampHint,
    ) {
        // A cache on the heap takes nothing as it admits, so its room holds nothing to fill.
        drop(room);
        self.retain_lent(body, source_info, timestamp);
    }

    fn withdraw(&self, room: CacheRoom) {
        drop(room);
    }
}

impl SampleKeep for CacheIn {
    fn check_room(&self, body: &SampleBody<'_>) -> Result<CacheRoom, PublishError> {
        CacheIn::check_room(self, body)
    }

    fn keep(
        &self,
        room: CacheRoom,
        body: &SampleBody<'_>,
        source_info: Option<SourceRef<'_>>,
        timestamp: &TimestampHint,
    ) {
        CacheIn::keep(self, room, body, source_info, timestamp);
    }

    fn withdraw(&self, room: CacheRoom) {
        CacheIn::withdraw(self, room);
    }
}

/// The one body of every advanced put, a chunk's put and a Del, on every host: the sample is
/// refused before it takes a time or a number when `keep` has no room for it; `time` gives its
/// time word (the node clock's proposal, as the host's session orders it), and the number is taken
/// after the time or before it as `stamps` says ([`NumberOrder`]). It goes out through `send` with
/// `opts`, the options every publish of the host carries, lent by the caller and stamped where they
/// lie, carrying the put's encoding and attachment. It is kept before it is sent, with the stamps
/// those options carry, so a recovered sample carries the identity and the time the live one did,
/// and one whose send fails is recovered by the number it took: zenoh-pico keeps the sample before
/// it writes it (`vendor/zenoh-pico/src/api/api.c` @
/// `res = _ze_advanced_cache_add(cache, &sample);`) and zenoh before it publishes it
/// (`zenoh-ext/src/advanced_publisher.rs` @
/// `cache.cache_sample(zenoh::sample::Sample::from(&self.builder));`). Options left
/// with no time are not kept, as every kept sample is stamped. The source info is the publisher's
/// and no caller's, and so is the timestamp where the put's options state none.
pub fn publish_sample<'a, K: SampleKeep + ?Sized>(
    put: &'a OnePut<'a>,
    stamps: SampleStamps<'_>,
    keep: Option<&K>,
    time: impl FnOnce() -> Result<u64, PublishError>,
    opts: &mut PublishOptions<'a>,
    send: impl FnOnce(&mut PublishOptions<'a>) -> Result<usize, PublishError>,
) -> Result<usize, PublishError> {
    let body = SampleBody {
        keyexpr: put.keyexpr,
        payload: match &put.payload {
            SamplePayload::Bytes(bytes) => bytes,
            #[cfg(feature = "transport-shm")]
            SamplePayload::Chunk(_) => &[],
        },
        kind: put.kind,
        encoding: put.options.encoding.as_ref().map(CarriedEncoding::view),
        attachment: put.options.attachment.as_deref(),
        other_zid: put
            .options
            .timestamp
            .map(TimestampHint::zid_prefix)
            .filter(|zid| *zid != stamps.zid)
            .map_or(0, <[u8]>::len),
        #[cfg(feature = "transport-shm")]
        shared: match &put.payload {
            SamplePayload::Chunk(chunk) if keep.is_some() => Some(Arc::clone(chunk).send_handle()),
            _ => None,
        },
    };
    let admitted = match keep {
        Some(keep) => Some((keep, keep.check_room(&body)?)),
        None => None,
    };
    let stamped = stamp_sample(put, stamps, time, opts);
    // The one end of an admission: a stamped sample is kept in its room, and one refused its time
    // gives the room back, so a cache that reserves room for what it admits loses none to a put
    // that sent nothing.
    if let Some((keep, room)) = admitted {
        match (&stamped, &opts.timestamp) {
            (Ok(()), Some(timestamp)) => {
                let source = opts.source_info.as_ref().map(SourceInfo::view);
                keep.keep(room, &body, source, timestamp);
            }
            _ => keep.withdraw(room),
        }
    }
    stamped?;
    send(opts)
}

/// Stamp `opts` as [`publish_sample`] says, carrying `put`'s encoding and attachment, or answer
/// the refusal of the time.
fn stamp_sample<'a>(
    put: &'a OnePut<'a>,
    stamps: SampleStamps<'_>,
    time: impl FnOnce() -> Result<u64, PublishError>,
    opts: &mut PublishOptions<'a>,
) -> Result<(), PublishError> {
    // The first sample carries 0 (zenoh advanced_publisher.rs:490-501).
    let number = || {
        stamps
            .counter
            .map(|counter| counter.fetch_add(1, Ordering::Relaxed))
    };
    let order = stamps.order.linked();
    let early = match order {
        NumberOrder::BeforeTime => number(),
        NumberOrder::AfterTime => None,
    };
    // The caller's timestamp replaces the publisher's stamp where its host handed one, and then
    // no time is asked of the clock. A session's zid is at most sixteen bytes, which is all a
    // timestamp refuses.
    let timestamp = match put.options.timestamp {
        Some(given) => given.clone(),
        None => TimestampHint::new(time()?, stamps.zid).ok_or(PublishError::ExceedsCapacity)?,
    };
    let sn = match order {
        NumberOrder::BeforeTime => early,
        NumberOrder::AfterTime => number(),
    };
    let source_info = sn.map(|sn| SourceInfo::new(stamps.zid, stamps.eid, sn));
    // Set in place and lent for the put's own lifetime, which the send's publisher may lend into
    // too: the options are written once, where the send reads them and the keep after.
    opts.kind = put.kind;
    opts.set_timestamp(timestamp);
    if let Some(si) = source_info {
        opts.set_source_info(si);
    }
    // Each fold sits behind the gate of the setter it calls; the cache keeps both whatever the
    // build sends.
    #[cfg(feature = "pubsub-encoding")]
    if let Some(enc) = &put.options.encoding {
        opts.set_encoding_ref(enc.view());
    }
    #[cfg(feature = "pubsub-attachment")]
    if let Some(att) = &put.options.attachment {
        opts.set_attachment(att);
    }
    Ok(())
}

/// What an advanced publisher adds to the plain publisher it is: the stamps every sample takes (a
/// time, and with sequence numbers the next number of one counter), the cache it is kept in, and
/// what the beacon says. It reads no session: a host hands each put the node clock it stamps from
/// and sends the sample through its own publisher with the options the block folded, so every
/// host stamps and keeps one way.
#[cfg(any(test, feature = "cache-heap"))]
pub struct PublisherBlock {
    keyexpr: String,
    zid: SessionZid,
    eid: u32,
    /// The next sequence number, shared with the beacon's job; `None` for a publisher that
    /// numbers no sample.
    seqnum: Option<Arc<AtomicU32>>,
    /// The publisher's wire knobs, applied to every Put and Del it makes.
    qos: WireQos,
    cache: Option<CacheStore>,
    #[cfg(feature = "ext-pubsub-sample-miss-detection")]
    adv_keyexpr: String,
    /// The beacon's period and arm, `None` for a publisher that sends no beacon.
    #[cfg(feature = "ext-pubsub-sample-miss-detection")]
    heartbeat: Option<(Duration, bool)>,
}

#[cfg(any(test, feature = "cache-heap"))]
impl PublisherBlock {
    /// Stamp and keep one put of `payload`, carrying the encoding and the attachment `options`
    /// lend, and hand it to `send` with the options it goes out with: what `send` answers is
    /// what the put answers. A sample refused (no room in its cache, no time) is not sent and takes
    /// no sequence number. The source info is the publisher's and no caller's, and so is the
    /// timestamp where `options` state none.
    pub fn put_with(
        &self,
        hlc: impl ProposesStamp,
        payload: &[u8],
        options: AdvancedPutOptions<'_>,
        send: impl FnOnce(&[u8], PublishOptions<'_>) -> Result<usize, PublishError>,
    ) -> Result<usize, PublishError> {
        self.put_sample(
            hlc,
            SamplePayload::Bytes(payload),
            options,
            SampleKind::Put,
            |opts| send(payload, opts),
        )
    }

    /// [`Self::put_with`] for a payload that is a chunk of shared memory: the same stamps, and
    /// the cache keeps the chunk. `send` sends the chunk, as the descriptor where a face
    /// negotiated shared memory.
    #[cfg(feature = "transport-shm")]
    pub fn put_shm_with(
        &self,
        hlc: impl ProposesStamp,
        payload: &Arc<dyn ShmChunk>,
        options: AdvancedPutOptions<'_>,
        send: impl FnOnce(PublishOptions<'_>) -> Result<usize, PublishError>,
    ) -> Result<usize, PublishError> {
        self.put_sample(
            hlc,
            SamplePayload::Chunk(payload),
            options,
            SampleKind::Put,
            send,
        )
    }

    /// A Del on the publisher's key, through the put's one body: the same counter numbers it, the
    /// cache keeps it, and it carries no value, as a Del body carries no encoding and no
    /// attachment (`message.c:263,269-276`).
    pub fn delete(
        &self,
        hlc: impl ProposesStamp,
        send: impl FnOnce(&[u8], PublishOptions<'_>) -> Result<usize, PublishError>,
    ) -> Result<usize, PublishError> {
        self.delete_at(hlc, None, send)
    }

    /// [`Self::delete`] carrying the caller's `timestamp` in place of the publisher's stamp
    /// where it is `Some`, as [`AdvancedPutOptions::timestamp`] does for a put.
    pub fn delete_at(
        &self,
        hlc: impl ProposesStamp,
        timestamp: Option<&TimestampHint>,
        send: impl FnOnce(&[u8], PublishOptions<'_>) -> Result<usize, PublishError>,
    ) -> Result<usize, PublishError> {
        let options = AdvancedPutOptions {
            timestamp,
            ..AdvancedPutOptions::default()
        };
        self.put_sample(
            hlc,
            SamplePayload::Bytes(&[]),
            options,
            SampleKind::Del,
            |opts| send(&[], opts),
        )
    }

    /// The one body of a put, a chunk's put and a Del, on this publisher's stamps and cache
    /// ([`publish_sample`]).
    fn put_sample(
        &self,
        hlc: impl ProposesStamp,
        payload: SamplePayload<'_>,
        options: AdvancedPutOptions<'_>,
        kind: SampleKind,
        send: impl FnOnce(PublishOptions<'_>) -> Result<usize, PublishError>,
    ) -> Result<usize, PublishError> {
        publish_sample(
            &OnePut {
                keyexpr: &self.keyexpr,
                payload,
                options,
                kind,
            },
            SampleStamps {
                zid: self.zid.as_slice(),
                eid: self.eid,
                counter: self.seqnum.as_deref(),
                order: NumberOrder::AfterTime,
            },
            self.cache.as_ref(),
            || hlc.proposed_stamp(),
            &mut self.qos.apply(PublishOptions::put()),
            // A host's publish takes its options whole, and the cache keeps the stamps of the
            // options the put wrote, which the copy carries unchanged.
            |opts| send(opts.clone()),
        )
    }

    /// The publisher's entity id, the `eid` its samples' source info carries.
    pub fn eid(&self) -> u32 {
        self.eid
    }

    /// The publisher's global identity, `(zid, eid)`, upstream's
    /// `zenoh-ext/src/advanced_publisher.rs` @ `pub fn id(&self) -> EntityGlobalId {`: the pair its
    /// samples' source info carries.
    pub fn id(&self) -> (&[u8], u32) {
        (self.zid.as_slice(), self.eid)
    }

    /// The publisher's key, upstream's
    /// `zenoh-ext/src/advanced_publisher.rs` @ `pub fn key_expr(&self) -> &KeyExpr<'a> {`.
    pub fn keyexpr(&self) -> &str {
        &self.keyexpr
    }

    /// The cache the samples are kept in, if the publisher keeps one.
    pub fn cache(&self) -> Option<&CacheStore> {
        self.cache.as_ref()
    }

    /// The beacon's period and the job's tick, `None` for a publisher that sends no beacon. The
    /// tick says the last sequence number through `send` on the `@adv` key every period, or with a
    /// sporadic beacon only when the number moved, and nothing before a first sample; it reaches
    /// `beacon`, what the beacon is sent on, weakly, and answers `false` once the host let go of
    /// it, so a job that outlives the publisher is told to stop and sends nothing more. `send` answers
    /// whether every link took the beacon, and a sporadic one some link did not is sent again
    /// ([`BeaconTold`]).
    #[cfg(feature = "ext-pubsub-sample-miss-detection")]
    pub fn beacon_tick<B: Send + Sync + 'static>(
        &self,
        beacon: &Arc<B>,
        send: fn(&B, &str, &[u8], bool) -> bool,
    ) -> Option<(Duration, Arc<dyn Fn() -> bool + Send + Sync>)> {
        let (period, sporadic) = self.heartbeat?;
        let seqnum = Arc::clone(self.seqnum.as_ref()?);
        let beacon = Arc::downgrade(beacon);
        let keyexpr = self.adv_keyexpr.clone();
        let told = BeaconTold::new(sporadic);
        let tick: Arc<dyn Fn() -> bool + Send + Sync> = Arc::new(move || {
            let Some(beacon) = beacon.upgrade() else {
                return false;
            };
            let sn = seqnum.load(Ordering::Relaxed);
            if let Some(payload) = heartbeat_payload(sn).filter(|_| told.is_due(sn)) {
                told.told(sn, send(&beacon, &keyexpr, &payload, sporadic));
            }
            true
        });
        Some((period, tick))
    }

    /// Send one beacon now through `send`, handed the `@adv` key, the payload and the beacon's arm:
    /// whether one was sent (none before a first sample, nor by a publisher that numbers none). The
    /// tick's own decision, for an on-demand beacon and as the seam a test drives.
    #[cfg(feature = "ext-pubsub-sample-miss-detection")]
    pub fn emit_heartbeat_once(&self, send: impl FnOnce(&str, &[u8], bool)) -> bool {
        let sporadic = self.heartbeat.is_some_and(|(_, sporadic)| sporadic);
        match self.seqnum.as_ref() {
            Some(seqnum) => emit_heartbeat(seqnum.load(Ordering::Relaxed), |payload| {
                send(&self.adv_keyexpr, payload, sporadic)
            }),
            None => false,
        }
    }
}

/// What proposes the time of an advanced publisher's next sample: the node's clock, and where the
/// node holds none the wall clock its session reads.
pub trait ProposesStamp {
    /// The time word proposed, taken only for a sample that goes out with the publisher's stamp.
    fn proposed_stamp(self) -> Result<u64, PublishError>;
}

/// The node's clock lent as it is, on a session whose wall clock is the host's.
impl ProposesStamp for NodeHlcRef<'_> {
    fn proposed_stamp(self) -> Result<u64, PublishError> {
        proposed_stamp(self)
    }
}

/// The time word `hlc` proposes for the next sample of an advanced publisher, before its session
/// orders it: the node clock's stamp, or the wall clock where the node holds no clock (upstream's
/// `None` arm of `Session::new_timestamp`). A node whose `trusted-only` policy withholds its
/// clock's stamp refuses the sample ([`PublishError::ClockUntrusted`]): the wall clock in its place
/// would be a time the policy says the node does not stamp data with.
pub fn proposed_stamp(hlc: NodeHlcRef<'_>) -> Result<u64, PublishError> {
    Ok(clock_proposal(hlc)?.unwrap_or_else(wall_clock_ntp64))
}

/// The node clock's own proposal of [`proposed_stamp`], for a session that orders a stamp of the
/// clock otherwise than a time read elsewhere: `None` where the wall clock's time stands in.
pub fn clock_proposal(hlc: NodeHlcRef<'_>) -> Result<Option<u64>, PublishError> {
    match hlc.data_stamp() {
        DataStamp::Stamped(stamp) => Ok(Some(stamp.time)),
        DataStamp::NoClock => Ok(None),
        DataStamp::Withheld => Err(PublishError::ClockUntrusted),
    }
}

/// R311y96 (review-arbiter LOW) — the heartbeat-beacon SPAWN decision SSOT:
/// `Some((period, sporadic))` iff a `state_publisher` is configured AND sequencing
/// is `SequenceNumber` (so a seqnum counter for the beacon exists). Both the
/// fail-fast guard (`.is_some()`) and the actual timer start
/// (`.zip(seqnum).map(...)`) gate on this ONE predicate, so the precondition cannot
/// drift between the guard and the start arm (previously hand-mirrored twice).
#[cfg(all(
    feature = "ext-pubsub-sample-miss-detection",
    any(test, feature = "cache-heap")
))]
fn heartbeat_spawn_params(options: &AdvancedPublisherOptions) -> Option<(Duration, bool)> {
    match (
        options.sample_miss_detection.state_publisher,
        options.sequencing,
    ) {
        (Some(period_sporadic), Sequencing::SequenceNumber) => Some(period_sporadic),
        _ => None,
    }
}

/// R311y93 (review V1) — the sporadic-heartbeat emit gate, a pure deterministic
/// seam so the timer's decision is unit-testable (previously the
/// `!sporadic || sn > last_emitted` check was only compiled inside the background
/// task, never asserted). A non-sporadic beacon emits every tick (always `true`);
/// a sporadic beacon emits only when the put-count `sn` ADVANCED past
/// `last_emitted` (zenoh `sporadic_heartbeat`, advanced_publisher.rs:385-419).
/// The `sn == 0` "nothing published" case is filtered separately by
/// [`emit_heartbeat`].
#[cfg(feature = "ext-pubsub-sample-miss-detection")]
fn should_emit_heartbeat(sporadic: bool, sn: u32, last_emitted: u32) -> bool {
    !sporadic || sn > last_emitted
}

/// R311y85 — publish ONE heartbeat beacon: the last published sn
/// (`z_serialize::<u32>(seqnum_now - 1)`; the counter is the NEXT sn), handed to
/// `send`, which puts it on the `@adv` KE. Returns `false` (no beacon) when nothing
/// has been published yet (`seqnum_now == 0`). A publish error (e.g. a torn-down
/// link) is non-fatal — the next tick re-emits (zenoh advanced_publisher.rs:392-394).
#[cfg(all(
    feature = "ext-pubsub-sample-miss-detection",
    any(test, feature = "cache-heap")
))]
fn emit_heartbeat(seqnum_now: u32, send: impl FnOnce(&[u8])) -> bool {
    match heartbeat_payload(seqnum_now) {
        Some(payload) => {
            send(&payload);
            true
        }
        None => false,
    }
}

/// A heartbeat's payload for a counter whose next number is `next`: the last number a sample took,
/// in the four bytes `z_serialize::<u32>` writes (least significant first), so a beacon needs no
/// serializer. `None` when no sample took one.
#[cfg(feature = "ext-pubsub-sample-miss-detection")]
pub fn heartbeat_payload(next: u32) -> Option<[u8; 4]> {
    next.checked_sub(1).map(u32::to_le_bytes)
}

/// What the links of a publisher were told by its heartbeat, for whoever runs its job. A beacon counts
/// as sent once every link took it, so a sporadic one is said again until each has.
#[cfg(feature = "ext-pubsub-sample-miss-detection")]
pub struct BeaconTold {
    /// The counter's value the last beacon was made for; where that one or one after it reached not
    /// every link, the first such one's. 0 before any.
    next: AtomicU32,
    /// Whether a link did not take the beacon made for it, nor one since.
    short: AtomicBool,
    /// Whether the publisher's heartbeat is the sporadic one.
    sporadic: bool,
}

#[cfg(feature = "ext-pubsub-sample-miss-detection")]
impl BeaconTold {
    /// Of a publisher that sent none, of the `sporadic` heartbeat or the periodic one.
    pub const fn new(sporadic: bool) -> Self {
        Self {
            next: AtomicU32::new(0),
            short: AtomicBool::new(false),
            sporadic,
        }
    }

    /// Whether a run of the job sends the beacon of a counter whose next number is `next`: a sporadic
    /// one that moved, or that a link is owed still.
    pub fn is_due(&self, next: u32) -> bool {
        let moved_alone = self.sporadic && !self.short.load(Ordering::Relaxed);
        should_emit_heartbeat(moved_alone, next, self.next.load(Ordering::Relaxed))
    }

    /// The beacon made for `next` was sent, to every link it was owed where `whole`.
    pub fn told(&self, next: u32, whole: bool) {
        let was_short = self.short.load(Ordering::Relaxed);
        // The links that took an earlier number were not told this one: it is due to them still.
        if !was_short || (whole && next == self.next.load(Ordering::Relaxed)) {
            self.next.store(next, Ordering::Relaxed);
        }
        self.short.store(!whole, Ordering::Relaxed);
    }
}

/// What one run of a heartbeat's job sends for a counter whose next number is `next`, when the
/// links were told `told` of it, under `contract`'s rule: the payload, or `None` where none is due
/// ([`BeaconTold::is_due`]). Before the first sample zenoh's periodic beacon sends nothing
/// ([`heartbeat_payload`]) and zenoh-pico's sends the number before 0, `u32::MAX`
/// (`vendor/zenoh-pico/include/zenoh-pico/collections/seqnumber.h` @
/// `static inline uint32_t _z_seqnumber_prev(uint32_t current) { return (current == 0u) ? UINT32_MAX : (current - 1u); }`).
/// For a host that runs the job itself.
#[cfg(feature = "ext-pubsub-sample-miss-detection")]
pub fn heartbeat_due(
    contract: crate::advanced_contract::AdvancedContract,
    told: &BeaconTold,
    next: u32,
) -> Option<[u8; 4]> {
    if !told.is_due(next) {
        return None;
    }
    match contract.linked() {
        crate::advanced_contract::AdvancedContract::Zenoh => heartbeat_payload(next),
        crate::advanced_contract::AdvancedContract::ZenohPico => {
            Some(next.wrapping_sub(1).to_le_bytes())
        }
    }
}

/// R2558 — the beacon's publish options, and the two arms differ.
///
/// Upstream declares the SPORADIC arm's beacon publisher with
/// `zenoh-ext/src/advanced_publisher.rs` @ `.congestion_control(CongestionControl::Block)`
/// and the periodic arm's with none at all — that call occurs exactly ONCE in
/// the file, on the sporadic side — and its own doc says so:
/// `zenoh-ext/src/advanced_publisher.rs` @ `/// Each period, the last published sample's sequence number is sent with [`CongestionControl::Block`]`.
///
/// THE ASYMMETRY IS THE POINT AND IT IS NOT ARBITRARY. A sporadic beacon fires
/// only when the sequence number MOVED, so each emission is the sole carrier of
/// that advance: dropping it under congestion loses the very edge the beacon
/// exists to announce, and the next tick will not re-send it because nothing
/// moved again. A periodic beacon re-states the same number every period, so a
/// dropped one is repaired by the next tick and blocking the publisher would
/// buy latency for nothing.
///
/// Gated on `pubsub-qos`, which is the compile unit
/// `PublishOptions::with_congestion_control` lives in: a
/// build without it has no way to say Block at all. The periodic arm needs
/// nothing either way, so the ungated path is already correct for it — which is
/// why the gate costs this function no correctness, only the ability to ask.
#[cfg(feature = "ext-pubsub-sample-miss-detection")]
pub fn heartbeat_publish_options(sporadic: bool) -> PublishOptions<'static> {
    let mut opts = PublishOptions::put();
    opts.restates = true;
    #[cfg(feature = "pubsub-qos")]
    if sporadic {
        return opts.with_congestion_control(CongestionControl::Block);
    }
    let _ = sporadic;
    opts
}

#[cfg(feature = "publisher-host")]
pub mod host;

#[cfg(test)]
mod tests;
