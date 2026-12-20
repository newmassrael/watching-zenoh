// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//
//! The C session's face registry and subscription SSOT — the join between
//! pico's "one session, N peers" model and wz's "one session, one peer".
//!
//! ## Why a registry rather than a session
//!
//! pico models a session as a PEER LIST: `_z_transport_peer_unicast_slist_t
//! *_peers` (`~/zenoh-pico/include/zenoh-pico/transport/transport.h:200`). A
//! `client` session holds exactly one peer (the router it dialed); a `listen`
//! peer session accepts multiple CONCURRENT inbound peers.
//!
//! DIVERGENCE (named, not mirrored): pico caps a listener at
//! `Z_LISTEN_MAX_CONNECTION_NB` = 10 and REFUSES the 11th before its handshake
//! (`src/transport/unicast/accept.c:85-92`,
//! `include/zenoh-pico/config.h.in:213`; pinned by
//! `tests/z_test_peer_unicast.c` — 10 admitted, the 11th rejected). wz's
//! `accept_loop` enforces NO connection cap and holds unbounded faces, so a
//! program relying on the 11th `z_open` failing as back-pressure sees it
//! succeed here. The cap is an embedded static-array-sizing artifact with no
//! hosted-runtime rationale, so this is a deliberate superset, not a bug;
//! matching it would need a configurable pre-handshake cap in `accept_loop`
//! (which has no such knob today) and is deferred.
//!
//! wz models a unicast `Session` as exactly ONE peer (its engine is an
//! `SessionFsmUnicastMachine`) and holds N peers as N sessions
//! multiplexed on one accept loop ([`wz_runtime_tokio::accept_loop`]). So the
//! C handle cannot BE a wz session; it is a REGISTRY of per-face wz sessions
//! plus the C-declared subscription SSOT replayed onto each face as it comes
//! up. `connect` fills exactly one face, `listen` fills N — the same shape
//! pico's `_peers` list has for the same two roles (see the cap divergence
//! above).
//!
//! ## Why per-face sessions, not one shared observer
//!
//! Each face gets its OWN [`TokioSession`], hence its own
//! [`ApplicationLayerObserver`]. That is load-bearing, not incidental: the
//! observer's peer-declared keyexpr alias table (expr-id -> keyexpr) is a
//! PER-PEER id space. One observer shared across N faces would conflate them
//! — peer A's `id=7 -> "home/temp"` and peer B's `id=7 -> "office/light"`
//! would collide and silently mis-route every aliased sample. Per-face
//! sessions make that unrepresentable rather than merely untested, and the
//! fan-out lives here at the C layer, where the subscription SSOT already is.
//!
//! ## Declare-before-peer
//!
//! pico supports declaring subscribers before any peer connects: declarations
//! live in the session's local tables and are pushed to each peer as it joins
//! (`src/transport/unicast/accept.c:148-149`). Here that falls out of the
//! registry for free — `SharedSession::declare_subscriber_on_links` records a
//! `SubEntry` in the SSOT and declares it on whatever faces exist (possibly
//! none); [`SharedSession::face_up`] replays the whole SSOT onto each new
//! face.
//!
//! ## Locking discipline
//!
//! Every path that can invoke the C side — dispatching a sample (fires the
//! subscriber callback) or dropping a subscriber / the last closure reference
//! (fires the C `drop(context)`) — first moves what it needs OUT of the
//! registry lock and only then calls into C. A pico callback is explicitly
//! allowed to re-enter the session (`z_put` from inside a subscriber callback
//! is a supported pattern, and this crate's own round-trip test does it), so
//! holding the lock across a C call would deadlock.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex as StdMutex, MutexGuard};

use tokio::sync::Notify;

use crate::cancellation::TokenLink;
use crate::deliveries::Deliveries;
#[cfg(feature = "group")]
use crate::group::{retire_copies, FaceGroup, GroupAggregate, GroupError, GroupId};
use wz_capi_port::EngineDeliveries;
#[cfg(feature = "peer")]
use wz_runtime_tokio::accept_loop::{DialIntentSender, FaceForwarder, FaceId, HeldFace};
use wz_runtime_tokio::declaration_aggregation::DeclarationAggregation;
use wz_runtime_tokio::declare::LivelinessSample;
#[cfg(feature = "liveliness")]
use wz_runtime_tokio::declare::LivelinessSampleKind;
#[cfg(feature = "gossip")]
use wz_runtime_tokio::gossip_plane::{face_identity, GossipPlane, Outbound};
use wz_runtime_tokio::keyexpr_match::keyexpr_intersects_text;

#[cfg(feature = "peer")]
use crate::gossip::GossipPolicy;
#[cfg(feature = "group")]
use wz_runtime_tokio::group::Member;
use wz_runtime_tokio::locality::Locality;
use wz_runtime_tokio::node_clock::NodeHlc;
use wz_runtime_tokio::observer::ApplicationLayerObserver;
#[cfg(feature = "group")]
use wz_runtime_tokio::qos::Priority;
use wz_runtime_tokio::query_sink::{QueryRef, ReplyOut};
use wz_runtime_tokio::reply::ReplyHandle;
use wz_runtime_tokio::reply_sink::ReplyRef;
use wz_runtime_tokio::runtime_impl::{TokioRuntime, TokioTime};
use wz_runtime_tokio::session::OfferWatch;
#[cfg(any(
    feature = "remote-declaration-watch",
    feature = "declarations-synced-event"
))]
use wz_runtime_tokio::session::{DeclEvent, DeclListener};
use wz_runtime_tokio::session::{
    InterestForm, LocalDeliveryDrain, MatchingInterestHold, MatchingListenerAnnouncement,
    MatchingListenerRow, MatchingStatus, PublishAliasError, PublishError, PublishOptions,
    QueryAliasError, QueryOptions, RetractionKey, RetractionName, SubscribeOptions,
    SubscriberAnnouncement, SubscriberRow, TokioQueryHolder, TokioSession, WireProbe,
    WireReservation, WireRoom,
};
#[cfg(feature = "liveliness")]
use wz_runtime_tokio::session::{
    LivelinessOptions, LivelinessSubscriberAnnouncement, LivelinessSubscriberOptions,
    LivelinessSubscriberRow, LivelinessTokenAnnouncement, LivelinessTokenRow,
};
#[cfg(feature = "queryable")]
use wz_runtime_tokio::session::{QueryableAnnouncement, QueryableOptions, QueryableRow};
#[cfg(feature = "peer")]
use wz_runtime_tokio::session_glue::WhatAmI;
use wz_runtime_tokio::session_glue::{
    new_session_actions, BoxedLinkDriver, IterationEvent, LinkSendOutcome, OutboundKeyGate,
    SessionLinkActions, SessionZid,
};
use wz_runtime_tokio::sink::SampleRef;
use wz_runtime_tokio::sync::PlainMutex as WzMutex;
use wz_runtime_tokio::Reliability;
use wz_session_core::admission_retry::{AdmissionRetry, AfterPass, Offered, RetryPasses};
use wz_session_core::atomic_tx::{decide, AllOrNone, LegRoom};
use wz_session_core::bounded::Heap;
use wz_session_core::declare_form::InterestAsk;
use wz_session_core::entity_ids::NodeIds;
use wz_session_core::limits::SessionLimits;
use wz_session_core::link_restriction::{FaceLink, LinkRestriction, LinkSlot, RowLinks};
use wz_session_core::policy::{SessionPolicy, WriteFilterScope};
use wz_session_core::session_tables::{
    KeyGoes, KeyexprHandle, KeyexprHolds, KeyexprRef, RowCallbacks, SessionTables, KEY_LOAN_WORDS,
};
use wz_session_core::wire_id::{EntityId, ExprId};
#[cfg(any(
    feature = "remote-declaration-watch",
    feature = "declarations-synced-event"
))]
use {
    wz_capi_port::DeclWatchSink,
    wz_session_core::decl_watch::{
        DeclPhase, DeclPlane, DeclWatchEvent, DeclWatchId, DeclWatchKey,
    },
};

#[cfg(feature = "multicast-transport")]
mod multicast;
#[cfg(feature = "multicast-transport")]
pub use multicast::{dispatch_mcast_event, sweep_mcast_face, McastFaceParts};
mod send_deferral;
// A put one of whose links failed it: sent where another took it, and handed on.
#[cfg(test)]
mod partial_fan_tests;
// A blocking put past its deadline on a session the policy keeps: answered as expired.
#[cfg(test)]
mod tx_expiry_tests;
// A put of a chunk nobody in the node hears lets the chunk go without waiting on the local plane.
#[cfg(all(test, feature = "transport-shm", target_os = "linux"))]
mod shm_owner_release_tests;

// R311y498 — NO `use crate::pubsub` / `use crate::query` here, deliberately.
//
// This registry used to import the C closure TYPES and the `make_*_callback`
// constructors that turn them into wz callbacks, which pointed the dependency
// the wrong way: the ABI-neutral face/declaration model reached UP into one
// specific C ABI's closure shape. That is what made it impossible to put a
// second C ABI (§5.27 `api-compat-c`, the zenoh-c drop-in) over the same session
// model without either duplicating this file or generalising it.
//
// The dependency is inverted through the FACTORY aliases below: the ABI
// shim hands in something that MINTS a callback, and this file never learns what
// it closes over. A factory rather than a ready-made callback because a callback
// is needed once PER FACE — every declaration is replayed onto each new face
// (`face_up`), so a single pre-built callback could not be reused.
//
// The C drop semantics are preserved exactly, and they are the delicate part:
// the factory owns whatever the shim captured (its `Arc<CClosure>`), so the last
// factory released still runs the C `drop(context)` — which is why every release
// below stays OUTSIDE the registry lock.
//
// The vocabulary an ABI and an engine both name — the subscriber and matching
// factories, the ids, a key's wire form, the write filter's plane and its answer —
// lives in `wz-capi-port`, so a C ABI over another engine names the same types
// (docs/capi-pico-on-coop-engine.md). It is re-exported here, so every path into
// this module keeps resolving. What stays is what names this engine's sessions.
pub use wz_capi_port::{
    FanoutError, FilterId, FilterPlane, FilteredPut, KeyHold, MatchId, MatchingSink, QblId,
    StatementNotHonoured, SubId, TokenId, WireKey,
};

/// Mints one liveliness-subscriber callback per face: each face's leg keeps what it was told of
/// itself. A port's callback ([`wz_capi_port::LivelinessSink`]) becomes one by
/// `face_liveliness_sink`.
pub type LivelinessSink =
    Arc<dyn Fn() -> Box<dyn for<'a> FnMut(LivelinessSample<'a>) + Send + 'static> + Send + Sync>;

/// One leg of a get, as this registry's sessions call it: dropped at the leg's end. A leg over a
/// port's get ([`wz_capi_port::ReplyCallback`], one a get) is made by [`SharedSession::face_leg`].
pub type ReplyCallback = Box<dyn FnMut(&ReplyRef<'_>) + Send + 'static>;

/// What every leg of a get calls ([`SharedSession::face_leg`]): the get's one callback, held by
/// itself or with the get's place among the session's pending gets
/// (`crate::pending_gets::PlacedGet`).
pub trait LegCallback: Send + Sync + 'static {
    /// Hand `reply` to the get's callback.
    fn hand(&self, reply: &ReplyRef<'_>);
}

impl LegCallback for wz_capi_port::ReplyCallback {
    fn hand(&self, reply: &ReplyRef<'_>) {
        self.call(reply);
    }
}

/// The port's callback `sink` as a per-face factory, as [`face_sink`] makes a subscriber's, and
/// what tells when it is let go of. Each call is a delivery of the session of `deliveries`. Each
/// leg the factory mints, a face's or one the session tells of its own tokens through, is a leg of
/// the port's callback too, for a callback that tells its legs apart
/// ([`wz_capi_port::LivelinessSink::per_leg`]).
#[cfg(feature = "liveliness")]
pub(crate) fn face_liveliness_sink(
    sink: wz_capi_port::LivelinessSink,
    deliveries: Deliveries,
) -> (LivelinessSink, SinkRelease) {
    /// One leg: its own callback, when the port's mints one, let go of before the port's
    /// callback, so that the release is told after both.
    struct FaceLeg {
        minted: Option<Box<wz_capi_port::SharedLivelinessFn>>,
        sink: Arc<Released<wz_capi_port::LivelinessSink>>,
    }
    let (sink, release) = Released::new(sink, deliveries);
    let sink = Arc::new(sink);
    let factory: LivelinessSink = Arc::new(move || {
        let leg = FaceLeg {
            minted: sink.mint_leg(),
            sink: Arc::clone(&sink),
        };
        Box::new(move |sample: LivelinessSample<'_>| {
            deliveries.within(|| match &leg.minted {
                Some(minted) => minted(sample),
                None => leg.sink.call(sample),
            });
        })
    });
    (factory, release)
}

/// Mints one subscriber callback per face: what this registry keeps for one C subscription, since
/// each face's session registers a callback of its own. A port's callback
/// ([`wz_capi_port::SubscriberSink`]) becomes one by `face_sink`. Each is shared (`Fn + Sync`), as a
/// C closure of this ABI is: a face's session calls it from the dispatch that matched it, with no
/// deferred cell between its row and the call.
pub type SubscriberSink =
    Arc<dyn Fn() -> Box<dyn Fn(&SampleRef<'_>) + Send + Sync + 'static> + Send + Sync>;

/// The port's callback `sink` as a per-face factory: each face's callback calls the one sink
/// through a shared borrow, as a delivery of the session of `deliveries`, and the sink is let go
/// of with the last of them, after its last call; with it, what tells when that has happened
/// ([`SinkRelease`]).
pub(crate) fn face_sink(
    sink: wz_capi_port::SubscriberSink,
    deliveries: Deliveries,
) -> (SubscriberSink, SinkRelease) {
    let (sink, release) = Released::new(sink, deliveries);
    let sink = Arc::new(sink);
    let factory: SubscriberSink = Arc::new(move || {
        let sink = Arc::clone(&sink);
        Box::new(move |sample: &SampleRef<'_>| {
            deliveries.within(|| sink.call(sample));
        })
    });
    (factory, release)
}

/// A port's callback that says when it has been let go of: set after its drop has run, so a
/// [`SinkRelease`] that reads it set reads a drop that is over, not one under way.
pub(crate) struct Released<S> {
    sink: core::mem::ManuallyDrop<S>,
    state: Arc<ReleaseState>,
}

/// What a callback and what tells its release share: whether it has been let go of, and what is
/// let go of with it ([`SinkRelease::keep_until_let_go`]).
struct ReleaseState {
    done: std::sync::atomic::AtomicBool,
    /// Whether the callback's drop took what is kept, which nothing is kept past, and that.
    kept: std::sync::Mutex<(bool, Option<Arc<dyn Send + Sync>>)>,
}

impl<S> Released<S> {
    /// `sink`, and what tells when it has been let go of, waited for outside a delivery of the
    /// session of `deliveries`.
    pub(crate) fn new(sink: S, deliveries: Deliveries) -> (Self, SinkRelease) {
        let state = Arc::new(ReleaseState {
            done: std::sync::atomic::AtomicBool::new(false),
            kept: std::sync::Mutex::new((false, None)),
        });
        let release = SinkRelease {
            state: Arc::clone(&state),
            deliveries,
        };
        (
            Self {
                sink: core::mem::ManuallyDrop::new(sink),
                state,
            },
            release,
        )
    }
}

impl<S> core::ops::Deref for Released<S> {
    type Target = S;

    fn deref(&self) -> &S {
        &self.sink
    }
}

impl<S> Drop for Released<S> {
    fn drop(&mut self) {
        // SAFETY: the sink is dropped once, here, and nothing reads it after.
        unsafe { core::mem::ManuallyDrop::drop(&mut self.sink) };
        // Taken under the lock that a keep asks under, so nothing is kept past this; dropped after
        // it, and before the release reads done, so a wait reads what went with it gone too.
        let kept = {
            let mut kept = self
                .state
                .kept
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            kept.0 = true;
            kept.1.take()
        };
        drop(kept);
        self.state
            .done
            .store(true, std::sync::atomic::Ordering::Release);
    }
}

/// What tells when a subscriber's callback has been let go of, its drop run: the engine's half of
/// the port's contract that an undeclare returns after it
/// ([`wz_capi_port::SessionApi::undeclare_entity`]).
pub struct SinkRelease {
    state: Arc<ReleaseState>,
    /// The deliveries of the session the callback was declared on.
    deliveries: Deliveries,
}

impl SinkRelease {
    /// Wait until the callback has been let go of, unless this thread delivers for the session
    /// now: there the call that runs may be below on this stack, or may be waiting for this
    /// thread, and the callback is let go of as the last call ends.
    pub fn wait(self) {
        if self.deliveries.delivers_here() {
            return;
        }
        while !self.state.done.load(std::sync::atomic::Ordering::Acquire) {
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
    }

    /// Let `value` go with the callback, after its last call: `false`, keeping nothing, for a
    /// callback already let go of. One value is kept; a second replaces none and is refused.
    #[cfg(feature = "advanced")]
    pub(crate) fn keep_until_let_go(&self, value: Arc<dyn Send + Sync>) -> bool {
        let mut kept = self
            .state
            .kept
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if kept.0 || kept.1.is_some() {
            return false;
        }
        kept.1 = Some(value);
        true
    }
}

/// Mints one queryable callback per face.
///
/// Unlike its three siblings this factory receives the FACE'S OWN session, and
/// that argument is load-bearing rather than convenience. A queryable handler
/// may let its query ESCAPE the dispatch (zenoh-pico's
/// `z_query_take_from_loaned`, which is how a channel-based queryable answers
/// from the application thread), and an escaped query owes two things its
/// dispatch cannot supply: the deferred replies, and the `ResponseFinal` that
/// must NOT be emitted until the last holder drops. Both are session
/// operations, so the shim needs the face's session to build them
/// ([`wz_runtime_tokio::session::Session::hold_query`]). Handing it in
/// here — rather than letting the shim keep a registry-wide session list — is
/// what keeps the escape bound to the ONE face the query arrived on; for the
/// local plane that face is the session itself, and the held query answers
/// into its own pending GET (R2953).
///
/// The session is handed as a [`TokioQueryHolder`] rather than a `TokioSession` because a
/// group face's session is a multicast one, and a query that came over the group escapes on
/// the group (open-debt item 913).
///
/// The factory is handed the id the session declared the queryable under with each holder, so
/// every callback it mints names the queryable by the one id its declaration carries.
pub type QueryableSink = Arc<
    dyn Fn(
            &TokioQueryHolder,
            QblId,
        ) -> Box<dyn FnMut(&QueryRef<'_>, &mut dyn ReplyOut) + Send + 'static>
        + Send
        + Sync,
>;

/// The question a write filter asks every face: the key its Interest is held and counted under
/// on the face's session, and how that Interest names the key on the wire.
///
/// The key is the filter's own literal, except that the subscribers a publisher asks for are
/// asked under the first `aggregation/publishers` aggregate that includes its key, once per
/// aggregate, as upstream's publisher asks
/// (`zenoh/src/api/session.rs` @ `.aggregated_publishers`). It is the key the face session's
/// own publishers count their Interest under
/// (`wz_runtime_tokio::session::Session::publisher_interest_key`), so a filter, a matching
/// listener's watch and a matching poll on one key share one Interest and one `Final`.
struct FilterAsk {
    key: String,
    form: InterestForm,
}

impl FilterAsk {
    /// Ask `session` the question, holding its Interest until the returned hold is dropped. The
    /// Interest names the key as the face's key-wire form says, as a put on the face does.
    fn hold(
        &self,
        plane: FilterPlane,
        session: &TokioSession,
    ) -> MatchingInterestHold<TokioRuntime, TokioTime> {
        let form = interest_on_link(session, &self.key, &self.form);
        match plane {
            FilterPlane::Subscribers => session.hold_subscribers_interest(&self.key, &form),
            FilterPlane::Queryables { .. } => session.hold_queryables_interest(&self.key, &form),
        }
    }
}

/// `form`, an Interest about the key `keyexpr`, as the link of `session` names that key: by the
/// face's key-wire form, as `on_link` names the key of a put or a declaration, the declared form
/// keeping `form` as the ABI made it (`shared-key-ids`).
#[cfg(feature = "shared-key-ids")]
fn interest_on_link<'f>(
    session: &TokioSession,
    keyexpr: &str,
    form: &'f InterestForm,
) -> std::borrow::Cow<'f, InterestForm> {
    match wz_capi_port::interest_on_link(session.actions().key_wire_on_link(keyexpr), keyexpr, form)
    {
        Some(linked) => std::borrow::Cow::Owned(linked),
        None => std::borrow::Cow::Borrowed(form),
    }
}

/// A build without the shared key ids names the key of every Interest as the ABI made it.
#[cfg(not(feature = "shared-key-ids"))]
#[inline(always)]
fn interest_on_link<'f>(
    _session: &TokioSession,
    _keyexpr: &str,
    form: &'f InterestForm,
) -> std::borrow::Cow<'f, InterestForm> {
    std::borrow::Cow::Borrowed(form)
}

/// What the row of a write filter keeps for a write of its entity, read out of the registry
/// under its lock ([`SharedSession::filter_put`]).
struct FilterPut {
    /// The entity's key.
    keyexpr: Arc<str>,
    /// What the filter counts, which a write is sent by under `write-filter-scope = link`.
    plane: FilterPlane,
    /// The declaration the entity's writes name its whole key by, `0` for the literal.
    mapping_id: ExprId,
    /// The plain form the row keeps, with the declaration it names the key by.
    plain: Option<(wz_runtime_tokio::session::PlainPutParams, ExprId)>,
    /// The links the entity is limited to, which a write that states none of its own is sent on.
    links: LinkRestriction,
}

/// A C-declared write filter — the SSOT replayed onto every face that comes up,
/// as every other entry here is.
struct FilterEntry {
    id: FilterId,
    plane: FilterPlane,
    /// The LITERAL the peers' declarations are matched against, and the key a write of the
    /// filter's entity is published on: shared with each write, which reads it past the lock.
    keyexpr: Arc<str>,
    /// The declaration a write of the filter's entity names the whole key by, `0` for the literal:
    /// the entity's own, as the declaring ABI made it (`wz_capi_port::SessionApi::declare_filtered`).
    mapping_id: ExprId,
    /// How the peer is asked, or `None` to ask nothing: zenoh-pico sends no
    /// Interest at all from a peer with no router among its peers
    /// (`vendor/zenoh-pico/src/net/primitives.c` @ `_z_add_interest`), and
    /// learns only what peers volunteer.
    ask: Option<FilterAsk>,
    /// Whether the session's OWN entities count, as they do in zenoh-pico when its
    /// local subscriber or queryable switch is on and the entity's locality admits
    /// session-local traffic (`ctx->allow_local`, `vendor/zenoh-pico/src/net/filtering.c` @
    /// `_z_write_filter_ctx_add_local_match`). They are read fresh from the
    /// declarations every time ([`Inner::local_entity_matches`]), never cached.
    count_local: bool,
    /// Whether the peers' declarations count: not for an entity that sends to its own session
    /// alone (`ctx->allow_remote`, `vendor/zenoh-pico/src/net/filtering.c` @
    /// `ctx->allow_remote = _z_locality_allows_remote(locality);`).
    count_peers: bool,
    /// The last answer worked out for this filter and what it was worked out from: the
    /// set of faces and the declarations the faces' peers had made. While neither has
    /// moved the answer is the same, which is what lets a put skip the work of asking.
    #[cfg(target_has_atomic = "64")]
    cache: Option<FilterCache>,
    /// How a write of the filter's entity that brings nothing of its own goes the plain way,
    /// stated once by the entity that declared the filter ([`SharedSession::keep_write_filter_plain`]):
    /// the facts it is sent from and the declaration naming its whole key. `None` sends it the
    /// general way.
    plain: Option<(wz_runtime_tokio::session::PlainPutParams, ExprId)>,
    /// The declaration the entity's key is named by, held by the entry until the filter is
    /// undeclared ([`SharedSession::admit_entry`]): the entity keeps no hold of its key and lends
    /// it from the entry, as the filter's declaration answers it.
    held: Option<KeyexprHandle>,
    /// The words the ABI keeps of the filter's entity, a loan of its key and its facts, in a box
    /// that stays where it is while the entries move.
    words: Box<wz_capi_port::FilterWords>,
    /// The schema the filter's entity was declared with, as given
    /// ([`SharedSession::keep_write_filter_schema`]).
    schema: Option<Box<[u8]>>,
    /// The links a write of the filter's entity that states no set of its own is sent on (a
    /// publisher's set, policy `entity-link-restriction`), stated once as the entity is declared
    /// ([`SharedSession::limit_write_filter_links`]): every link until then.
    links: LinkRestriction,
}

/// A write filter's answer ([`SharedSession::write_filter_active`]) with the state of the
/// world it was computed from.
#[cfg(target_has_atomic = "64")]
#[derive(Clone, Copy)]
struct FilterCache {
    /// [`Inner::face_set_generation`] at the time.
    generation: u64,
    /// The sum of the faces' counters for the filter's plane at the time. Each only ever
    /// goes up, so for one generation of the face set a sum that is equal is a sum no
    /// counter has moved in.
    epoch_sum: u64,
    /// The answer: true when nothing matches and the put is dropped.
    inactive: bool,
}

/// The two counters of one face's session, subscribers first; `None` for a session that
/// has none, and a face set with one such face has no cached answers.
#[cfg(target_has_atomic = "64")]
type FaceEpochs = Option<(
    Arc<std::sync::atomic::AtomicU64>,
    Arc<std::sync::atomic::AtomicU64>,
)>;

/// The call one face's leg of a publish makes without waiting for room: the probing form of a
/// publish, which says whether the frame was queued or the lane had no room.
type ProbeLeg<'a> = &'a dyn Fn(&TokioSession, PublishOptions) -> Leg;

/// The call that promises one face room for every frame of a publish, the whole chain of a
/// payload that is fragmented, without waiting (`Session::reserve_wire_chain`): the first phase
/// of a publish that reaches all of its faces or none (see [`atomic_passes`]). A face an alias is
/// unknown to answers [`Reserved::Absent`] here, before it is asked for room, so that the send
/// that follows is never the one to find that out.
type ReserveLeg<'a> = &'a dyn Fn(&TokioSession, &PublishOptions) -> Reserved<WireReservation>;

/// The call that sends the chain of a publish to one face under the room [`ReserveLeg`]
/// promised it: the second phase, in which no frame asks for room.
type ReservedLeg<'a> = &'a dyn Fn(&TokioSession, PublishOptions, WireReservation) -> Leg;

/// The three calls a wire leg of a publish can make besides the waiting send, which the
/// fan-out chooses among by what the publish states: it offers the frame without waiting (an
/// admission retry), or it reserves room first and sends under it (all faces or none).
#[derive(Clone, Copy)]
struct WireLegs<'a> {
    probe: ProbeLeg<'a>,
    reserve: ReserveLeg<'a>,
    reserved: ReservedLeg<'a>,
}

/// The same three calls as a caller hands them to [`SharedSession::fan_out`], before the fan-out
/// has decided whether this build uses them. They are generic and not `dyn` so that a build that
/// does not use them never makes the `dyn` of them: turning a closure into `&dyn Fn` keeps its
/// body in the library through the vtable whether or not anything calls it.
struct WireCalls<P, Rv, Rd> {
    probe: P,
    reserve: Rv,
    reserved: Rd,
}

/// Whether this build allows a policy value under which a publish can state something about its
/// wire legs: the admission retry or the all-faces-or-none send turned on. A build whose domains
/// leave both out never reads `opts.admission_retry` or `opts.atomic_tx` as anything but their
/// defaults (every entry point that takes one from a caller refuses it first, by `admit_by` and
/// the session's snapshot, which cannot hold a value its domain leaves out), so the legs are
/// unreachable there and are left out of the binary instead of linked and never called. A build
/// that allows either links them whatever its default is, since a snapshot may select it.
const WIRE_LEGS_ALLOWED: bool = {
    use wz_session_core::policy::{MultiRouteAtomicTx, PublisherAdmissionRetry};
    use wz_session_core::policy_binding::PolicyValue;
    <PublisherAdmissionRetry as PolicyValue>::DOMAIN
        .contains_index(PublisherAdmissionRetry::On as usize)
        || <MultiRouteAtomicTx as PolicyValue>::DOMAIN
            .contains_index(MultiRouteAtomicTx::On as usize)
};

/// `WIRE_LEGS_ALLOWED`, and always in this crate's own unit tests, which state a retry or an
/// atomic send on the options directly, past the entry points.
const WIRE_LEGS_IN_BUILD: bool = cfg!(test) || WIRE_LEGS_ALLOWED;

#[cfg(test)]
mod wire_legs_tests {
    use super::WIRE_LEGS_ALLOWED;
    use wz_session_core::policy::{MultiRouteAtomicTx, PublisherAdmissionRetry, SessionPolicy};
    use wz_session_core::policy_binding::PolicyValue;

    /// The legs are linked wherever the build lets a snapshot turn either policy on, and not only
    /// where its default is on: a host build whose defaults are off still links them.
    #[test]
    fn the_wire_legs_fold_on_the_domain_and_not_on_the_default() {
        let allows = PublisherAdmissionRetry::DOMAIN.contains(PublisherAdmissionRetry::On)
            || MultiRouteAtomicTx::DOMAIN.contains(MultiRouteAtomicTx::On);
        assert_eq!(WIRE_LEGS_ALLOWED, allows);
        let mut handed = SessionPolicy::defaults();
        let retry_selectable = handed
            .select_publisher_admission_retry(PublisherAdmissionRetry::On)
            .is_ok();
        assert!(
            !retry_selectable || WIRE_LEGS_ALLOWED,
            "a snapshot may turn the retry on, so the legs are linked"
        );
        let defaults = SessionPolicy::defaults();
        let default_on = defaults.publisher_admission_retry() || defaults.multi_route_atomic_tx();
        assert!(
            !default_on || WIRE_LEGS_ALLOWED,
            "a default that is on is inside its domain"
        );
    }
}

/// What asking one face to reserve room found, with `H` the reservation it gave.
enum Reserved<H> {
    /// The face promised room, which `H` holds until it is dropped.
    Held(H),
    /// The face had no room to promise.
    NoRoom,
    /// The face takes no part in this publish: its link is down or it was never told the key.
    Absent,
    /// The leg refused the publish for a reason every leg would meet (a payload or key its codec
    /// cannot carry), found while it built the message it reserves for: the publish ends with the
    /// error, and nothing is sent. Only a group builds its message before it reserves.
    #[cfg(feature = "multicast-transport")]
    Refused,
}

impl<H> Reserved<H> {
    /// The same answer, with what `f` makes of the reservation when one is held.
    fn map<K>(self, f: impl FnOnce(H) -> K) -> Reserved<K> {
        match self {
            Reserved::Held(reservation) => Reserved::Held(f(reservation)),
            Reserved::NoRoom => Reserved::NoRoom,
            Reserved::Absent => Reserved::Absent,
            #[cfg(feature = "multicast-transport")]
            Reserved::Refused => Reserved::Refused,
        }
    }
}

impl Reserved<WireReservation> {
    /// What a session's answer to `Session::reserve_wire` means to the fan-out: a promise, no
    /// room, or a face that cannot be written to at all, which is per-face as a link that is
    /// down is, and does not stop the others.
    fn of_reserve(result: Result<WireRoom, PublishError>) -> Self {
        match result {
            Ok(WireRoom::Granted(reservation)) => Reserved::Held(reservation),
            Ok(WireRoom::NoRoom) => Reserved::NoRoom,
            // The only refusal a reservation can meet is a session that cannot send, which is
            // per-face; no frame has been built that a codec could refuse.
            Err(_) => Reserved::Absent,
        }
    }

    /// [`Self::of_reserve`] for an id the face must hold: one it was never told takes no part,
    /// as a face that cannot be written to does.
    fn of_reserve_alias(result: Result<WireRoom, PublishAliasError>) -> Self {
        match result {
            Ok(room) => Self::of_reserve(Ok(room)),
            Err(_) => Reserved::Absent,
        }
    }
}

#[cfg(feature = "multicast-transport")]
impl Reserved<wz_runtime_tokio::session::GroupReservation> {
    /// What a group's answer to `Session::reserve_on_group` means to the fan-out: a promise, no
    /// room, a group that takes no part (it has no link, or its namespace cannot carry the key),
    /// which is per group as a link that is down is, or a refusal of the message every leg would
    /// meet, which a group finds before it reserves because it builds the message first.
    fn of_group(result: Result<wz_runtime_tokio::session::GroupRoom, PublishError>) -> Self {
        use wz_runtime_tokio::session::GroupRoom;
        match result {
            Ok(GroupRoom::Granted(reservation)) => Reserved::Held(reservation),
            Ok(GroupRoom::NoRoom) => Reserved::NoRoom,
            Err(PublishError::TransportUnavailable) => Reserved::Absent,
            Err(_) => Reserved::Refused,
        }
    }
}

/// What one leg of a publish that reaches all of its links or none holds between its two phases:
/// a face's reservation, or a group's.
enum AtomicHold {
    Face(WireReservation),
    #[cfg(feature = "multicast-transport")]
    Group(wz_runtime_tokio::session::GroupReservation),
}

/// The multicast groups of a publish that reaches all of its links or none: each is a leg of its
/// two phases after the faces, promised the room of every datagram of the publish as a face is,
/// and sent to under that room.
#[cfg(feature = "multicast-transport")]
struct AtomicGroups<'a> {
    /// The groups the publish's links allow.
    groups: Vec<&'a multicast::McastLeg>,
    /// The literal the publish names its key by on a group.
    literal: std::borrow::Cow<'a, str>,
    /// The declaration a group told the session's keyexprs is sent instead of the literal.
    declared: Option<wz_runtime_tokio::session::GroupKey<'a>>,
    bytes: &'a [u8],
}

#[cfg(feature = "multicast-transport")]
impl AtomicGroups<'_> {
    fn legs(&self) -> usize {
        self.groups.len()
    }

    /// Phase one on group `group`: the room of every datagram of the publish, promised at once.
    fn reserve(
        &self,
        group: usize,
        remote: &PublishOptions,
    ) -> Reserved<wz_runtime_tokio::session::GroupReservation> {
        let group = &self.groups[group];
        let name = self
            .declared
            .filter(|_| group.declarations.declares_keyexprs());
        Reserved::of_group(
            group
                .session
                .reserve_on_group(&self.literal, name, self.bytes, remote),
        )
    }

    /// Phase two on group `group`: the publish pushed under the room phase one promised it.
    fn send(&self, group: usize, reservation: wz_runtime_tokio::session::GroupReservation) -> Leg {
        Leg::of_probe(
            self.groups[group]
                .session
                .publish_on_group_reserved(reservation)
                .map(|()| WireProbe::Queued),
        )
    }
}

/// How ONE leg of a publish fan-out ended, which is all [`SharedSession`]'s fan-out needs
/// to know about a call that is otherwise a bytes publish, an SHM publish or either of
/// them on a declared key.
enum Leg {
    /// The leg ran, and this many subscriber callbacks fired.
    Delivered(usize),
    /// The leg did not run for a reason particular to its face (the link was released or
    /// is reconnecting, or the face was never told an alias): best-effort, so the surviving
    /// faces still receive the sample, as pico's multi-peer send does.
    Skipped,
    /// The leg failed for a reason that is the same on every face, such as a payload or
    /// keyexpr the bounded codec cannot carry.
    Refused,
    /// The face had no room for the frame right now, and the leg did not wait for any: only a
    /// publish that states an admission retry makes such a leg, and it is neither a delivery
    /// nor a per-face fault (see [`admission_passes`]).
    NoRoom,
    /// Another sender held the face's conduit and its queue profile dropped the frame at once,
    /// telling the caller (`PublishError::HeldConduit`, the pico profile): the other faces are
    /// still sent the sample, and a publish no other face took is answered
    /// [`FanoutError::HeldConduit`], as zenoh-pico answers a put its held transmit lock dropped
    /// ([`LegTally`]).
    Dropped,
    /// The frame may not be dropped, the face's link took nothing within its deadline, and the
    /// `tx-expiry-keeps-session` policy kept the face's session (`PublishError::Expired`): the
    /// frame is dropped on that face, the other faces are still sent the sample, and a publish no
    /// other face took is answered [`FanoutError::Expired`], as for [`Self::Dropped`]. Read as a
    /// link that is down, the put would be answered as sent where no link took it.
    Expired,
}

/// What the wire legs of one put came to across its links: whether a link took it, and the first
/// failure of a link that did not. A put is sent where any link took it, whatever another link
/// did, as zenoh-pico's put writes each peer of its transport and answers by none of their writes
/// (`vendor/zenoh-pico/src/transport/common/tx.c` @
/// `static z_result_t _z_transport_tx_flush_buffer(_z_transport_common_t *ztc, _z_transport_peer_unicast_slist_t *peers) {`);
/// only a put no link took is answered by a failure, the first one met.
#[derive(Clone, Copy, Debug, Default)]
struct LegTally {
    took: bool,
    failed: Option<FanoutError>,
}

impl LegTally {
    /// One link's leg of the put, and the deliveries it counts: a link that is down or had no
    /// room takes no part.
    fn leg(&mut self, leg: Leg) -> usize {
        let failed = match leg {
            Leg::Delivered(n) => {
                self.took = true;
                return n;
            }
            Leg::Skipped | Leg::NoRoom => return 0,
            Leg::Refused => FanoutError::ExceedsCapacity,
            Leg::Dropped => FanoutError::HeldConduit,
            Leg::Expired => FanoutError::Expired,
        };
        self.failed.get_or_insert(failed);
        0
    }

    /// The first failure of a put no link took; `None` where a link took it or none failed.
    fn unsent(&self) -> Option<FanoutError> {
        if self.took {
            None
        } else {
            self.failed
        }
    }
}

impl Leg {
    /// A leg that offered the frame to a face without waiting, classified: a frame on the
    /// face's queue is a delivery that fired no callback of this session (the leg is the wire
    /// one), and the rest is classified as [`Self::of_publish`] does.
    fn of_probe(result: Result<WireProbe, PublishError>) -> Self {
        match result {
            Ok(WireProbe::Queued) => Leg::Delivered(0),
            Ok(WireProbe::NoRoom) => Leg::NoRoom,
            Err(PublishError::TransportUnavailable) => Leg::Skipped,
            Err(PublishError::HeldConduit) => Leg::Dropped,
            Err(PublishError::Expired) => Leg::Expired,
            Err(_) => Leg::Refused,
        }
    }

    /// [`Self::of_probe`] for a declared-key leg, whose unknown alias is per-face as in
    /// [`Self::of_alias`].
    fn of_probe_alias(result: Result<WireProbe, PublishAliasError>) -> Self {
        match result {
            Ok(WireProbe::Queued) => Leg::Delivered(0),
            Ok(WireProbe::NoRoom) => Leg::NoRoom,
            Err(PublishAliasError::UnknownMapping(_) | PublishAliasError::TransportUnavailable) => {
                Leg::Skipped
            }
            Err(PublishAliasError::HeldConduit) => Leg::Dropped,
            Err(PublishAliasError::Expired) => Leg::Expired,
            Err(_) => Leg::Refused,
        }
    }

    /// A literal-key publish's result, classified.
    fn of_publish(result: Result<usize, PublishError>) -> Self {
        match result {
            Ok(n) => Leg::Delivered(n),
            Err(PublishError::TransportUnavailable) => Leg::Skipped,
            Err(PublishError::HeldConduit) => Leg::Dropped,
            Err(PublishError::Expired) => Leg::Expired,
            Err(_) => Leg::Refused,
        }
    }

    /// A declared-key publish's result, classified: an alias this face does not know is as
    /// per-face as a link that is down (it is reachable without any bug, when a face's
    /// declare failed mid-teardown).
    fn of_alias(result: Result<usize, PublishAliasError>) -> Self {
        match result {
            Ok(n) => Leg::Delivered(n),
            Err(PublishAliasError::UnknownMapping(_) | PublishAliasError::TransportUnavailable) => {
                Leg::Skipped
            }
            Err(PublishAliasError::HeldConduit) => Leg::Dropped,
            Err(PublishAliasError::Expired) => Leg::Expired,
            Err(_) => Leg::Refused,
        }
    }
}

/// The passes of an admission retry over `faces` faces, the numbers of which the caller has
/// already chosen from the faces the publish may use. `offer(face)` offers the frame to one
/// face without waiting and says how it ended; `wait(us)` waits between passes. The total of
/// the deliveries `offer` reported is the answer, and `FanoutError::RetrySpent` where the last
/// pass left a face with no room and no face took the frame on any.
///
/// The first pass offers the frame to every face. When some face had no room, `wait` is asked
/// for the delay and the next pass offers the frame to the faces that had no room and to no
/// other: each face apart, as upstream's router sends each face its own push and judges a face's
/// congestion on its own queue (`zenoh/src/net/routing/dispatcher/pubsub.rs` @
/// `if dst_face.primitives.send_push(msg, reliability) {`), so a face that took the frame or was
/// skipped is not asked again, none gets it twice, and a face that took it does not end the
/// retry of one that had no room. A face that still had no room on the last pass is not
/// delivered to; `wait` has then been asked for the delay exactly as many times as passes
/// followed the first.
///
/// A face that refuses for a reason every face would meet ends the publish at once, as it does
/// without a retry.
fn admission_passes(
    retry: AdmissionRetry,
    faces: usize,
    mut offer: impl FnMut(usize) -> Leg,
    mut wait: impl FnMut(u32),
) -> Result<usize, FanoutError> {
    let mut pending: Vec<usize> = (0..faces).collect();
    let mut delivered = 0usize;
    let mut passes = RetryPasses::of(retry);
    loop {
        let mut no_room = Vec::new();
        for &face in &pending {
            match offer(face) {
                Leg::Delivered(n) => {
                    delivered += n;
                    passes.note(Offered::Took);
                }
                Leg::NoRoom => {
                    no_room.push(face);
                    passes.note(Offered::NoRoom);
                }
                Leg::Skipped => {}
                Leg::Refused => return Err(FanoutError::ExceedsCapacity),
                // An offer does not wait for a held conduit either: it is told there is no room
                // (`Leg::NoRoom`), so this is a drop some other leg reported.
                Leg::Dropped => return Err(FanoutError::HeldConduit),
                // Nor for room within a deadline: an offer that expired is answered as one.
                Leg::Expired => return Err(FanoutError::Expired),
            }
        }
        // The rule every engine passes by (`RetryPasses`).
        match passes.after_pass() {
            AfterPass::Again(delay_us) => wait(delay_us),
            AfterPass::Ended => return Ok(delivered),
            AfterPass::NoneTook => return Err(FanoutError::RetrySpent),
        }
        pending = no_room;
    }
}

/// The wait between two passes of a publish that tries again, on the caller's thread. The publish
/// is a synchronous call whose wait for room already blocks that thread, and the clock this
/// registry holds (`TimeSource`) can only sleep as a future.
fn pause_between_passes(delay_us: u32) {
    wz_host_sync::pause_us(delay_us);
}

/// A publish that reaches all of its `faces` faces or none, in two phases. `reserve(face)` asks
/// one face to promise room for the frame without waiting, `send(face, reservation)` sends the
/// frame under the promise, and `wait(us)` waits between passes. A multicast group is a face here
/// as any other: the caller numbers its groups after its faces. The answer is `Some(delivered)`
/// when the frame was sent (the total of what `send` reported), and `None` when it was sent to
/// no face, which is also what the caller must not follow with a delivery of its own.
///
/// Phase one asks the faces in order and stops at the first that has no room: the reservations
/// taken so far are dropped, which gives their room back, and nothing was sent, so no sequence
/// number was spent and no subscriber was told. A face that is absent (down, or never told the
/// key) takes no part and does not stop the others. When no face lacks room ([`decide`] says
/// commit) phase two sends to each face that promised room, in order, each frame under its own
/// reservation, which `send` takes and gives back when it returns.
///
/// The publish may state an admission retry: after an aborted pass the reservations are given
/// back first, then `wait` is asked for the delay and every face is asked again, up to the stated
/// number of further passes. Without one an aborted publish ends at once.
///
/// A face that refuses in phase two for a reason every face would meet ends the publish with the
/// error. It is the first face in practice, since the faces are sent the same payload, and the
/// reservations not yet used are given back as it ends. One that refuses in phase one
/// (`Reserved::Refused`, a group's) ends it there, before anything is sent, with every reservation taken
/// given back.
fn atomic_passes<H>(
    retry: Option<AdmissionRetry>,
    faces: usize,
    mut reserve: impl FnMut(usize) -> Reserved<H>,
    mut send: impl FnMut(usize, H) -> Leg,
    mut wait: impl FnMut(u32),
) -> Result<Option<usize>, FanoutError> {
    let mut passes_left = retry.map_or(0, |retry| retry.attempts.get());
    loop {
        let mut held: Vec<(usize, H)> = Vec::new();
        let mut asked: Vec<LegRoom> = Vec::with_capacity(faces);
        for face in 0..faces {
            match reserve(face) {
                Reserved::Held(reservation) => {
                    asked.push(LegRoom::Granted);
                    held.push((face, reservation));
                }
                Reserved::Absent => asked.push(LegRoom::Absent),
                Reserved::NoRoom => {
                    asked.push(LegRoom::NoRoom);
                    break;
                }
                // Dropping what is held gives its room back as the publish ends.
                #[cfg(feature = "multicast-transport")]
                Reserved::Refused => return Err(FanoutError::ExceedsCapacity),
            }
        }
        match decide(&asked) {
            AllOrNone::Commit => {
                let mut delivered = 0usize;
                for (face, reservation) in held {
                    match send(face, reservation) {
                        Leg::Delivered(n) => delivered += n,
                        Leg::Skipped | Leg::NoRoom => {}
                        Leg::Refused => return Err(FanoutError::ExceedsCapacity),
                        // A send under a reservation holds its room and waits for its conduit,
                        // so no profile drops it at a held one; answered as any such drop is.
                        Leg::Dropped => return Err(FanoutError::HeldConduit),
                        // Nor does it wait for room past a deadline; answered as any expiry is.
                        Leg::Expired => return Err(FanoutError::Expired),
                    }
                }
                return Ok(Some(delivered));
            }
            AllOrNone::Abort => {
                // Given back before the wait, so that the room is free for others meanwhile.
                drop(held);
                match retry {
                    Some(retry) if passes_left > 0 => {
                        passes_left -= 1;
                        wait(retry.delay_us);
                    }
                    _ => return Ok(None),
                }
            }
        }
    }
}

/// What a publish names its key by, as the fan-out sees it.
#[derive(Clone, Copy)]
enum PutKey<'a> {
    /// The literal. Every leg can name it, and a face whose peer said it wants nothing
    /// the key reaches is left unwritten.
    Literal(&'a str),
    /// A declared alias the caller holds no literal for: a face resolves it through its
    /// own table, a group told the session's keyexprs is sent the alias, and any other
    /// group the literal it stands for.
    // Read only by the group leg, which a build without the multicast transport has not.
    #[cfg_attr(not(feature = "multicast-transport"), allow(dead_code))]
    Alias {
        mapping_id: ExprId,
        suffix: Option<&'a str>,
    },
    /// A declared alias together with the literal it stands for, which the caller holds:
    /// every leg can name the literal, and a group told the session's keyexprs is sent the
    /// alias (open-debt item 913).
    #[cfg_attr(not(feature = "multicast-transport"), allow(dead_code))]
    Declared {
        literal: &'a str,
        mapping_id: ExprId,
        suffix: Option<&'a str>,
    },
}

impl<'a> PutKey<'a> {
    /// The literal, when the caller holds it.
    fn literal(self) -> Option<&'a str> {
        match self {
            PutKey::Literal(literal) | PutKey::Declared { literal, .. } => Some(literal),
            PutKey::Alias { .. } => None,
        }
    }
}

/// What a group leg sends of a publish's payload: its bytes, whatever form the faces are
/// sent it in, and the chunk of shared memory they lie in when they lie in one. A group that
/// is a shared-memory one is sent the chunk's descriptor; any other group reaches it as the
/// bytes read back out of the chunk, as a face that did not negotiate shared memory does.
trait LegBytes {
    /// Read by the group leg alone, which a build without the multicast transport lacks.
    #[cfg_attr(
        not(feature = "multicast-transport"),
        expect(dead_code, reason = "only a group leg sends the bytes of a payload")
    )]
    fn leg_bytes(&self) -> &[u8];

    /// The chunk of shared memory the bytes lie in, if they do. Read by the group leg alone, as
    /// [`LegBytes::leg_bytes`] is.
    #[cfg(feature = "transport-shm")]
    #[cfg_attr(
        not(feature = "multicast-transport"),
        expect(dead_code, reason = "only a group leg sends the chunk of a payload")
    )]
    fn shm_chunk(&self) -> Option<&dyn wz_shm_host::shm_buffer::ShmPublishable> {
        None
    }
}

impl LegBytes for &[u8] {
    fn leg_bytes(&self) -> &[u8] {
        self
    }
}

#[cfg(feature = "transport-shm")]
impl LegBytes for Arc<wz_shm_host::shm_buffer::IssuedBuffer> {
    fn leg_bytes(&self) -> &[u8] {
        self.bytes()
    }

    fn shm_chunk(&self) -> Option<&dyn wz_shm_host::shm_buffer::ShmPublishable> {
        Some(self)
    }
}

#[cfg(feature = "transport-shm")]
impl LegBytes for wz_session_core::extshm::ShmSendHandle {
    fn leg_bytes(&self) -> &[u8] {
        self.bytes()
    }

    fn shm_chunk(&self) -> Option<&dyn wz_shm_host::shm_buffer::ShmPublishable> {
        Some(self)
    }
}

/// The faces and the groups one fan-out sends to; see [`SharedSession`]'s `fan_targets`.
struct FanTargets {
    faces: Arc<Vec<TokioSession>>,
    /// The link slot of each of `faces`, in the same order ([`link_slot_of_face`]).
    slots: Arc<Vec<Option<LinkSlot>>>,
    /// The identity of the node each of `faces` reaches, in the same order, as its handshake gave
    /// it: what a publish addressed to one node is judged by. `None` for a face whose handshake
    /// named none yet.
    peers: Arc<Vec<Option<Vec<u8>>>>,
    #[cfg(feature = "multicast-transport")]
    groups: Arc<Vec<multicast::McastLeg>>,
}

/// Which of the session's links a get is asked on, beyond its locality: the links its set names
/// (policy `entity-link-restriction`), the one node it is addressed to (policy
/// `targeted-query`) and the links a querier's write filter sends it to (policy
/// `write-filter-scope`). The default asks every link, which is upstream's get.
#[derive(Debug, Clone, Copy, Default)]
pub struct QueryReach<'a> {
    /// The links the get may go out on.
    pub links: LinkRestriction,
    /// The identity of the one node the get is addressed to, when it is.
    pub target_peer: Option<&'a [u8]>,
    /// What the write filter of the querier asking counts, under `write-filter-scope = link`:
    /// the get is asked only of the faces and groups it is sent to ([`FilterMatch`]).
    pub matching: Option<FilterMatch<'a>>,
}

impl<'a> QueryReach<'a> {
    /// The reach `opts` states.
    pub fn of(opts: &'a QueryOptions) -> Self {
        Self {
            links: opts.links,
            target_peer: opts.target_peer.as_deref(),
            matching: None,
        }
    }
}

/// One face a get's wire leg may go to: its session, its drive loop's re-arm signal, its link
/// slot and the identity of the node it reaches, which a restricted or addressed get is judged by.
struct QueryFace {
    session: TokioSession,
    revised: Arc<Notify>,
    slot: Option<LinkSlot>,
    peer: Option<Vec<u8>>,
}

/// The faces and the groups one get's wire legs go to, each face with its re-arm signal;
/// see [`SharedSession`]'s `query_targets`.
struct QueryTargets {
    faces: Vec<QueryFace>,
    #[cfg(feature = "multicast-transport")]
    groups: Arc<Vec<multicast::McastLeg>>,
}

impl FanTargets {
    /// Whether a group is among the targets.
    #[cfg(feature = "multicast-transport")]
    fn has_groups(&self) -> bool {
        !self.groups.is_empty()
    }

    /// A build without the multicast transport has no group.
    #[cfg(not(feature = "multicast-transport"))]
    fn has_groups(&self) -> bool {
        false
    }

    /// Whether a group a write filter does not ask is among the targets: one zenoh-pico sends
    /// a put to whatever the filter says ([`crate::drive::GroupDeclarations::asks_for_filters`]).
    #[cfg(feature = "multicast-transport")]
    fn has_unasked_groups(&self) -> bool {
        self.groups
            .iter()
            .any(|group| !group.declarations.asks_for_filters())
    }

    /// A build without the multicast transport has no group.
    #[cfg(not(feature = "multicast-transport"))]
    fn has_unasked_groups(&self) -> bool {
        false
    }
}

/// What a write filter counts on its key, asked of each face and group a write of its entity may
/// go to under `write-filter-scope = link` ([`SharedSession`]'s `filter_match`). A face is sent
/// the write when its peer declared a match, a group a write filter asks
/// ([`crate::drive::GroupDeclarations::asks_for_filters`]) when one of its members did, and a
/// group whose members declare nothing to the session always, as under `session`, without its
/// sending the write to the faces as well.
#[derive(Debug, Clone, Copy)]
pub struct FilterMatch<'a> {
    plane: FilterPlane,
    keyexpr: &'a str,
}

impl<'a> FilterMatch<'a> {
    /// What a filter on `plane` counts on `keyexpr`.
    pub(crate) fn of(plane: FilterPlane, keyexpr: &'a str) -> Self {
        Self { plane, keyexpr }
    }

    /// Whether the peer behind `session` declared what the filter counts on its key: only what a
    /// peer declared counts, as for the filter's own answer.
    fn face(self, session: &TokioSession) -> bool {
        match self.plane {
            FilterPlane::Subscribers => {
                session.remote_subscribers_match(self.keyexpr, Locality::Remote)
            }
            FilterPlane::Queryables { complete_required } => {
                session.remote_queryables_match(self.keyexpr, Locality::Remote, complete_required)
            }
        }
    }

    /// Whether a member of the group `session` reaches declared what the filter counts on its key.
    #[cfg(feature = "multicast-transport")]
    fn group_declared(self, session: &wz_runtime_tokio::session::TokioMulticastSession) -> bool {
        match self.plane {
            FilterPlane::Subscribers => {
                session.remote_subscribers_match(self.keyexpr, Locality::Remote)
            }
            FilterPlane::Queryables { complete_required } => {
                session.remote_queryables_match(self.keyexpr, Locality::Remote, complete_required)
            }
        }
    }

    /// Whether a write goes to `group`: always to one a write filter does not ask, to one it asks
    /// when a member declared a match.
    #[cfg(feature = "multicast-transport")]
    fn group(self, group: &multicast::McastLeg) -> bool {
        !group.declarations.asks_for_filters() || self.group_declared(&group.session)
    }

    /// `targets` without the faces and the groups a write does not go to, each face kept with its
    /// slot. Read outside the registry's lock, as the filter's answer is.
    fn narrow(self, targets: &FanTargets) -> FanTargets {
        let mut faces = Vec::new();
        let mut slots = Vec::new();
        let mut peers = Vec::new();
        for ((session, slot), peer) in targets
            .faces
            .iter()
            .zip(targets.slots.iter())
            .zip(targets.peers.iter())
        {
            if self.face(session) {
                faces.push(session.clone());
                slots.push(*slot);
                peers.push(peer.clone());
            }
        }
        FanTargets {
            faces: Arc::new(faces),
            slots: Arc::new(slots),
            peers: Arc::new(peers),
            #[cfg(feature = "multicast-transport")]
            groups: Arc::new(
                targets
                    .groups
                    .iter()
                    .filter(|group| self.group(group))
                    .cloned()
                    .collect(),
            ),
        }
    }
}

/// One leg of a get, as [`SharedSession::fan_query`] hands it to the ABI that issues
/// it: which session the leg is issued on, and so how it may name its key and with
/// which locality it goes.
///
/// The ABI issues every leg through it and never names a transport: a leg that went
/// out on a group (open-debt item 913) is issued by the same call as one that went to a
/// face, and an ABI cannot forget the group's leg or name its key by an alias a group
/// was never told.
#[derive(Clone, Copy)]
pub enum QueryLeg<'a> {
    /// A unicast face: the wire leg to its one peer, which may name the key by an alias
    /// the face was told.
    Face(&'a TokioSession),
    /// The local plane: the session's own queryables.
    Local(&'a TokioSession),
    /// A group the session joined: the wire leg to every member with one send, which
    /// names the key by its literal, a group being told no declaration.
    #[cfg(feature = "multicast-transport")]
    Group(&'a wz_runtime_tokio::session::TokioMulticastSession),
}

impl QueryLeg<'_> {
    /// The locality the leg is issued with: [`Locality::SessionLocal`] on the plane,
    /// [`Locality::Remote`] on a wire leg. It is the leg's and not the caller's: each
    /// leg is one half of the caller's destination, and the halves are disjoint.
    pub fn locality(&self) -> Locality {
        match self {
            QueryLeg::Local(_) => Locality::SessionLocal,
            QueryLeg::Face(_) => Locality::Remote,
            #[cfg(feature = "multicast-transport")]
            QueryLeg::Group(_) => Locality::Remote,
        }
    }

    /// Issue the get on this leg, asking by the literal `keyexpr`, with `opts` at the
    /// leg's own [`locality`](Self::locality).
    pub fn query(
        &self,
        keyexpr: &str,
        opts: QueryOptions,
        on_reply: impl FnMut(&ReplyRef<'_>) + Send + 'static,
    ) -> Result<ReplyHandle, QueryAliasError> {
        let opts = opts.with_allowed_destination(self.locality());
        match self {
            QueryLeg::Face(session) | QueryLeg::Local(session) => {
                session.query(keyexpr, opts, on_reply, |_rid| {})
            }
            #[cfg(feature = "multicast-transport")]
            QueryLeg::Group(session) => session.query(keyexpr, opts, on_reply, |_rid| {}),
        }
    }

    /// [`Self::query`] asking as `wire` names the key where the leg can: a face by the
    /// declared alias, the plane and a group by the literal (the plane has no wire to
    /// name it on, and a group is told no declaration). The reply is still matched
    /// against `keyexpr`.
    pub fn query_on_wire(
        &self,
        keyexpr: &str,
        wire: &WireKey,
        opts: QueryOptions,
        on_reply: impl FnMut(&ReplyRef<'_>) + Send + 'static,
    ) -> Result<ReplyHandle, QueryAliasError> {
        // A face's link names the key as its own key-wire form says.
        let names = match self {
            QueryLeg::Face(session) => names_on_link(session, keyexpr, wire),
            _ => wire.names_in(keyexpr),
        };
        match (self, names) {
            (QueryLeg::Face(session), (mapping_id, suffix)) if mapping_id != 0 => session
                .query_aliased(
                    mapping_id,
                    suffix,
                    keyexpr,
                    opts.with_allowed_destination(self.locality()),
                    on_reply,
                    |_rid| {},
                ),
            _ => self.query(keyexpr, opts, on_reply),
        }
    }

    /// [`Self::query`] whose VALUE is a chunk of shared memory: a face that negotiated
    /// shared memory is sent its descriptor, and every other leg the bytes read back out
    /// of it, a group included (see `Session::query_shm`).
    #[cfg(all(feature = "transport-shm", feature = "query"))]
    pub fn query_shm(
        &self,
        keyexpr: &str,
        opts: QueryOptions,
        value: &wz_session_core::extshm::ShmSendHandle,
        on_reply: impl FnMut(&ReplyRef<'_>) + Send + 'static,
    ) -> Result<ReplyHandle, QueryAliasError> {
        let opts = opts.with_allowed_destination(self.locality());
        match self {
            QueryLeg::Face(session) | QueryLeg::Local(session) => {
                session.query_shm(keyexpr, opts, value, on_reply, |_rid| {})
            }
            #[cfg(feature = "multicast-transport")]
            QueryLeg::Group(session) => {
                session.query_shm(keyexpr, opts, value, on_reply, |_rid| {})
            }
        }
    }

    /// What undoes the leg issued as `rid` when its get is cancelled: its pending
    /// query, taken off the session it was issued on.
    fn canceller(&self, rid: wz_session_core::wire_id::RequestId) -> Box<dyn FnOnce() + Send> {
        match self {
            QueryLeg::Face(session) | QueryLeg::Local(session) => {
                let session = (*session).clone();
                Box::new(move || {
                    session.cancel_pending_query(rid);
                })
            }
            #[cfg(feature = "multicast-transport")]
            QueryLeg::Group(session) => {
                let session = (*session).clone();
                Box::new(move || {
                    session.cancel_pending_query(rid);
                })
            }
        }
    }
}

/// Whether a session or node under `policy` counts its own entities on `plane` for a write filter
/// and a matching verdict, as its own put and get reach them: its `local-subscriber` policy for
/// its subscribers and its `local-queryable` policy for its queryables, both off in zenoh-pico's
/// own build and on in zenoh's and zenoh-c's.
pub(crate) fn counts_own(policy: &SessionPolicy, plane: FilterPlane) -> bool {
    match plane {
        FilterPlane::Subscribers => policy.local_subscriber(),
        FilterPlane::Queryables { .. } => policy.local_queryable(),
    }
}

/// Whose declarations a write filter counts, as a matching listener on it is declared: the
/// session's `own` and the `peers`'. One that counts no peer is read as one of the session's own
/// alone, whether or not the session delivers to them.
pub(crate) fn filter_counts(own: bool, peers: bool) -> Locality {
    match (own, peers) {
        (true, true) => Locality::Any,
        (false, true) => Locality::Remote,
        (_, false) => Locality::SessionLocal,
    }
}

/// A zid as zenoh prints it, for the lines a peer writes of what it tells its faces
/// ([`wz_runtime_tokio::route_trace`]): the text a router's lines and the tests' node names use.
fn zid_text(zid: &[u8]) -> String {
    wz_runtime_tokio::zid_hex::zid_to_zenoh_hex(zid)
}

thread_local! {
    /// The node behind the face whose dispatch this thread is in, while `wz::routing` is written
    /// ([`ReceivingFrom`]): the sender a subscriber's reception line names.
    static RECEIVING_FROM: core::cell::RefCell<Option<String>> =
        const { core::cell::RefCell::new(None) };
}

/// A face's dispatch naming the node behind the face to the reception lines of the samples it
/// offers ([`reception_watch`]), until the dispatch ends. Opened only while `wz::routing` is
/// written, so a run that does not log it pays a level check a dispatch.
struct ReceivingFrom(Option<String>);

impl ReceivingFrom {
    fn enter(session: &TokioSession) -> Option<Self> {
        if !wz_runtime_tokio::route_tracing() {
            return None;
        }
        // A link's handshake always names the node (zenoh's `InitSyn` and `InitAck` carry the
        // zid); a face mid-handshake has none yet.
        let remote = session
            .actions()
            .peer_zid()
            .map_or_else(|| "?".to_owned(), |zid| zid_text(&zid));
        Some(Self::naming(remote))
    }

    /// Name `remote` as the sender until this is dropped, which names the outer one again.
    fn naming(remote: String) -> Self {
        Self(RECEIVING_FROM.with(|from| from.replace(Some(remote))))
    }
}

/// `f` handed the sender a reception line names on this thread now: the node behind the face
/// whose dispatch it is in, or `local`.
fn receiving_from<T>(f: impl FnOnce(&str) -> T) -> T {
    RECEIVING_FROM.with(|from| f(from.borrow().as_deref().unwrap_or("local")))
}

impl Drop for ReceivingFrom {
    fn drop(&mut self) {
        let outer = self.0.take();
        RECEIVING_FROM.with(|from| *from.borrow_mut() = outer);
    }
}

/// The watch of a C subscription's rows: each sample a row is offered is a `wz::routing` line
/// naming this node, the node the sample came from and its timestamp (`peer <zid> receives from
/// <zid>: key=<key> ts=<time>/<zid>`), the form the router writes its sends and boundary decisions
/// in: a subscriber that was handed one message twice (debt item 934, upstream's
/// `unique_timestamps`) is read back to the faces, and through them to the routers, that
/// delivered each copy. The sender is named by the dispatch that offers the sample, the face's
/// (`ReceivingFrom`), and not by the row, which one half reaches from every face; a sample no
/// face's dispatch offers is the session's own, from `local`. A run that does not log
/// `wz::routing` at debug pays a level check a sample.
fn reception_watch(node: [u8; 16]) -> OfferWatch {
    Arc::new(move |sample: &SampleRef<'_>| {
        if !wz_runtime_tokio::route_tracing() {
            return;
        }
        receiving_from(|from| {
            wz_runtime_tokio::route_trace(format_args!(
                "peer {} receives from {from}: key={} ts={}",
                zid_text(&node),
                sample.keyexpr,
                wz_runtime_tokio::TimestampText(sample.timestamp_hint().as_ref()),
            ));
        });
    })
}

#[cfg(test)]
mod receiving_from_tests {
    use super::*;

    /// A dispatch inside another names its own face's node while it runs and the outer one's
    /// again when it ends, and a thread in no dispatch names `local`. Red on a `ReceivingFrom`
    /// whose drop clears the name in place of restoring the outer one.
    #[test]
    fn a_nested_dispatch_names_its_own_sender_and_then_the_outer_one() {
        assert_eq!(receiving_from(str::to_owned), "local");
        let outer = ReceivingFrom::naming("aa".to_owned());
        assert_eq!(receiving_from(str::to_owned), "aa");
        let inner = ReceivingFrom::naming("bb".to_owned());
        assert_eq!(receiving_from(str::to_owned), "bb");
        drop(inner);
        assert_eq!(receiving_from(str::to_owned), "aa");
        drop(outer);
        assert_eq!(receiving_from(str::to_owned), "local");
    }
}

/// The rows of the declarations an entry names, none held yet ([`SharedSession::hold_entry`]),
/// and the one whose hold the ABI hands the entry.
struct NamedRows {
    rows: [Option<KeyexprHandle>; 2],
    handed: Option<KeyexprHandle>,
}

impl NamedRows {
    /// Each row held in the session's count of its holders, but the one whose hold the ABI hands,
    /// which the entry keeps as its own; a row no longer declared holds nothing.
    fn held(self, guard: &mut Inner) -> [Option<KeyexprHandle>; 2] {
        let Self { rows, handed } = self;
        rows.map(|row| row.filter(|&row| Some(row) == handed || guard.tables.retain_keyexpr(row)))
    }
}

/// The port's refusal of a queryable whose row the node's half refused: its table's cause, or a
/// build without the queryable plane, which is the registration's only other refusal.
#[cfg(feature = "queryable")]
fn queryable_row_refusal(
    refused: wz_runtime_tokio::session::QueryableAliasError,
) -> wz_capi_port::Refusal {
    match refused {
        wz_runtime_tokio::session::QueryableAliasError::Refused(cause) => cause.into(),
        _ => wz_capi_port::Refusal::NotBuilt,
    }
}

/// The port's refusal of a liveliness token whose row the node's half refused, as
/// [`queryable_row_refusal`] answers a queryable's.
#[cfg(feature = "liveliness")]
fn token_row_refusal(
    refused: wz_runtime_tokio::session::LivelinessAliasError,
) -> wz_capi_port::Refusal {
    match refused {
        wz_runtime_tokio::session::LivelinessAliasError::Refused(cause) => cause.into(),
        _ => wz_capi_port::Refusal::NotBuilt,
    }
}

/// The port's refusal of a liveliness subscriber whose row the node's half refused, as
/// [`queryable_row_refusal`] answers a queryable's.
#[cfg(feature = "liveliness")]
fn liveliness_subscriber_row_refusal(
    refused: wz_runtime_tokio::session::LivelinessSubscriberAliasError,
) -> wz_capi_port::Refusal {
    match refused {
        wz_runtime_tokio::session::LivelinessSubscriberAliasError::Refused(cause) => cause.into(),
        _ => wz_capi_port::Refusal::NotBuilt,
    }
}

/// What `session`'s link is told of `row`, a subscription the registry's entry holds in the
/// node's half, in `wire`'s form.
fn announce_subscriber_on(
    session: &TokioSession,
    row: &SubscriberRow<TokioRuntime>,
    keyexpr: &str,
    wire: &WireKey,
) -> Option<FaceSub> {
    let (mapping_id, suffix) = names_on_link(session, keyexpr, wire);
    let announced = session
        .announce_subscriber_row(row, mapping_id, suffix)
        .ok()?;
    Some(FaceSub {
        _announced: announced,
    })
}

/// What one link was told of a C subscription, whose row the registry's entry holds: dropped
/// after the row (`SharedSession::retract_subscriber`), so no drive loop announces the
/// subscription after its retraction.
struct FaceSub {
    _announced: SubscriberAnnouncement<TokioRuntime>,
}

/// The id and the rest the key `keyexpr` goes by on the link of `session`: the link's key-wire
/// form decides, and the declared form names it as `wire`, the ABI's, does (`shared-key-ids`).
#[cfg(feature = "shared-key-ids")]
fn names_on_link<'k>(
    session: &TokioSession,
    keyexpr: &'k str,
    wire: &'k WireKey,
) -> (ExprId, Option<&'k str>) {
    wz_capi_port::names_on_link(
        session.actions().key_wire_on_link(keyexpr),
        keyexpr,
        wire.names_in(keyexpr),
    )
}

/// A build without the shared key ids names every key on every face as the ABI made it.
#[cfg(not(feature = "shared-key-ids"))]
#[inline(always)]
fn names_on_link<'k>(
    _session: &TokioSession,
    keyexpr: &'k str,
    wire: &'k WireKey,
) -> (ExprId, Option<&'k str>) {
    wire.names_in(keyexpr)
}

/// What `session`'s link is told of `row`, a queryable the registry's entry holds, in `wire`'s
/// form, as [`announce_subscriber_on`] tells it of a subscription.
#[cfg(feature = "queryable")]
fn announce_queryable_on(
    session: &TokioSession,
    row: &QueryableRow<TokioRuntime>,
    keyexpr: &str,
    wire: &WireKey,
) -> Option<FaceQbl> {
    let (mapping_id, suffix) = names_on_link(session, keyexpr, wire);
    let announced = session
        .announce_queryable_row(row, mapping_id, suffix)
        .ok()?;
    Some(FaceQbl {
        _announced: announced,
    })
}

/// What one link was told of a C queryable, as [`FaceSub`] is of a subscription.
#[cfg(feature = "queryable")]
struct FaceQbl {
    _announced: QueryableAnnouncement,
}

/// What `session`'s link is told of `row`, a token the registry's entry holds under the id the
/// session issued it, in `wire`'s form, as [`announce_subscriber_on`] tells it of a subscription.
#[cfg(feature = "liveliness")]
fn announce_token_on(
    session: &TokioSession,
    row: &LivelinessTokenRow<TokioRuntime>,
    keyexpr: &str,
    wire: &WireKey,
) -> Option<FaceToken> {
    let (mapping_id, suffix) = names_on_link(session, keyexpr, wire);
    let announced = session.announce_token_row(row, mapping_id, suffix).ok()?;
    Some(FaceToken {
        _announced: announced,
    })
}

/// What one link was told of a C liveliness token, as [`FaceSub`] is of a subscription.
#[cfg(feature = "liveliness")]
struct FaceToken {
    _announced: LivelinessTokenAnnouncement<TokioRuntime>,
}

/// What `session`'s link is asked for `row`, a liveliness subscription the registry's entry
/// holds, in `wire`'s form: the link's `Interest` names the key as the link's key-wire form says,
/// as a token's declaration does.
#[cfg(feature = "liveliness")]
fn announce_liveliness_subscriber_on(
    session: &TokioSession,
    row: &LivelinessSubscriberRow<TokioRuntime>,
    keyexpr: &str,
    wire: &WireKey,
) -> Option<FaceLiveSub> {
    let (mapping_id, suffix) = names_on_link(session, keyexpr, wire);
    let announced = session
        .announce_liveliness_subscriber_row(row, mapping_id, suffix)
        .ok()?;
    Some(FaceLiveSub {
        _announced: announced,
    })
}

/// What one link was asked for a C liveliness subscription, as [`FaceSub`] is of a
/// subscription: dropped after the row, so the callback is killed before the link's interest is
/// ended.
#[cfg(feature = "liveliness")]
struct FaceLiveSub {
    _announced: LivelinessSubscriberAnnouncement<TokioRuntime>,
}

/// The first face id of the dial (`connect`) role: a client's one face is this
/// id, and a peer's faces are this id plus the index of their endpoint.
///
/// R3067 -- the dial role has an id space of its own, because a session may
/// both dial and listen and the two must not meet in the registry. The accept
/// loop mints its ids by counting up from 0 (`accept_loop`'s own `next_id`), so
/// the dial role sits at the top of the range, where a counter that has to
/// reach it would first have to outlive any process. Before this the two roles
/// shared the low ids and were kept apart only by a session never being both,
/// which a config stating `listen` and `connect` together now is.
pub const DIAL_FACE_ID: u64 = 1 << 62;

/// One connected peer: its wz session, plus the wz subscribers this face
/// carries keyed by the C subscription id that spawned them. Dropping the
/// entry drops the subscribers (each emitting its wire undeclare) and then
/// the session.
struct FaceEntry {
    session: TokioSession,
    subs: BTreeMap<SubId, FaceSub>,
    #[cfg(feature = "queryable")]
    qbls: BTreeMap<QblId, FaceQbl>,
    /// Per-face liveliness TOKENS. Dropping one emits that face's UndeclToken,
    /// which is how a C `z_drop` on the owned token reaches every peer.
    #[cfg(feature = "liveliness")]
    tokens: BTreeMap<TokenId, FaceToken>,
    /// Per-face liveliness SUBSCRIBERS, keyed by the C subscription id so they
    /// share `SubId` space with the ordinary ones — a C `z_owned_subscriber_t`
    /// is the same type either way, so its undeclare must find both.
    #[cfg(feature = "liveliness")]
    live_subs: BTreeMap<SubId, FaceLiveSub>,
    /// What this face asked its peer for each C matching listener, keyed by the C listener id:
    /// dropping it ends the face's interest, and the listener's row in the half goes on counting
    /// the other faces.
    matches: BTreeMap<MatchId, MatchingListenerAnnouncement<TokioRuntime>>,
    /// Per-face WRITE FILTER interests. Holding one is what keeps this peer
    /// answering the filter's question; dropping it sends that face's
    /// `Interest(Final)`. Only filters that ask carry an entry.
    filters: BTreeMap<FilterId, MatchingInterestHold<TokioRuntime, TokioTime>>,
    /// What each C declaration watch hears of this face's peer, keyed by the watch's id. Holding
    /// the listener keeps its observers on the face's session; it goes with the face, as what the
    /// peer declared goes with the link.
    #[cfg(any(
        feature = "remote-declaration-watch",
        feature = "declarations-synced-event"
    ))]
    decl_watches: BTreeMap<DeclWatchId, DeclListener>,
    /// R2932 — this session's copy of each C GROUP, same replay contract as
    /// `subs`. Each copy forwards what it hears into the C group's
    /// [`GroupAggregate`], which is what the C program reads.
    #[cfg(feature = "group")]
    groups: BTreeMap<GroupId, FaceGroup>,
    /// R311y296 — the signal that this face's drive loop should re-arm its wake
    /// because a `z_get` just registered a pending query with a nearer deadline
    /// than whatever the loop is currently parked on. Owned per face because
    /// each face has its own session, pending table, and drive wake.
    revised: Arc<Notify>,
    /// R3067 -- the remote node this face is a link to, when its handshake
    /// named one. A session keeps ONE face per remote zid, as zenoh's transport
    /// manager keeps one transport per zid: see [`SharedSession::face_up`].
    peer_zid: Option<Vec<u8>>,
    /// Whether this session dialled the link (the dial role's face) and not took it off its
    /// port. Two links to one node that went opposite ways are decided by
    /// [`wz_session_core::link_admission::judge_second_link_by`], which reads it.
    dialled: bool,
}

/// What the registry does with a face that comes up to a node.
#[derive(Debug, PartialEq, Eq)]
enum Admission {
    /// No other face links this session to the node: the face is held.
    Admit,
    /// A face that stays already does: the new link is closed.
    Refuse,
    /// The new link is the one to keep: the face `0` is closed and removed, and the new one
    /// takes its place.
    Replace(u64),
}

/// What the first half of `SharedSession::face_up` leaves for the second: the faces the gossip
/// told of the new link, and the watches the face's coming up is told to.
struct LinkAnnounced {
    /// Each with the wake that gets its drive loop to send what was staged on it. Empty for a
    /// node that does not gossip, and for the first link of a node.
    #[cfg_attr(
        not(all(feature = "gossip", feature = "liveliness-get")),
        allow(dead_code)
    )]
    told: Vec<(TokioSession, Arc<Notify>)>,
    /// The watches made when the registry took the face in.
    watched: WatchesUpTo,
}

/// The face watches a face's coming up or going is told to: those made up to the step of the
/// registry that took the face in or let it go, the step a reader of the registry sees it in.
/// [`SharedSession::watch_faces`] numbers the watches in order under the same lock, so a watch
/// made after that step found the registry already changed: it was made with the face listed
/// (and a history it asks for names the face), or after the face was gone. Told of the step all
/// the same, a listener without the history would be told a face came up that was open before
/// it was declared, and one with it a face went that it was never shown.
#[derive(Debug, Clone, Copy)]
struct WatchesUpTo(u64);

impl WatchesUpTo {
    /// Whether the watch numbered `id` was made by then.
    fn includes(self, id: u64) -> bool {
        id <= self.0
    }
}

/// Which watches a face's coming up and going is told to: those made by the step of the registry
/// that took the face in or let it go, and still made when it is told.
#[cfg(test)]
mod face_watch_tests {
    use super::*;
    use wz_runtime_tokio_test_support::establish_capability_pair_between;

    /// The kinds a watch was told, in order.
    type Told = Arc<StdMutex<Vec<FaceEventKind>>>;

    /// A watch that records the kind of each transition it is told.
    fn recording() -> (FaceEventSink, Told) {
        let told = Told::default();
        let kept = Arc::clone(&told);
        let sink = FaceEventSink::of_arc(Arc::new(
            move |kind: FaceEventKind, _face: &FaceSnapshot| {
                kept.lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner())
                    .push(kind);
            },
        ));
        (sink, told)
    }

    fn told(watch: &Told) -> Vec<FaceEventKind> {
        watch
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone()
    }

    fn registry() -> SharedSession {
        SharedSession::new(
            TokioTime::new(),
            [0x11; 16].into(),
            SessionPolicy::of_original(wz_session_core::policy::Original::ZenohC),
        )
        .expect("test host entropy")
    }

    /// A watch made once the registry lists a face, before the face's coming up is told, is not
    /// told it came up: it was made with the face open, as a listener declared then is, whose
    /// history is what names the face. It is told the face went. A link's arrival runs the two
    /// halves of the coming up on its own thread while a program declares its listener; here the
    /// test runs them, and declares between them. This test fails (the late watch is told `Up`)
    /// when the coming up is told to every watch made by the time it is told.
    #[tokio::test]
    async fn a_watch_made_once_a_face_is_listed_is_not_told_it_came_up() {
        let link = establish_capability_pair_between(0x01, 0x02, false, false, |_| {}).await;
        let shared = registry();
        let (early, told_early) = recording();
        shared.watch_faces(early);
        let announced = shared
            .face_up_announced(1, &link.resp_actions, false)
            .expect("the face is admitted");
        assert_eq!(
            shared.face_snapshots().len(),
            1,
            "the registry lists the face before its coming up is told"
        );
        let (late, told_late) = recording();
        shared.watch_faces(late);
        assert!(shared.face_up_replayed(1, announced.watched));
        assert_eq!(
            told(&told_early),
            [FaceEventKind::Up],
            "CONTROL: a watch made before the face was listed is told it came up"
        );
        assert!(
            told(&told_late).is_empty(),
            "a watch made with the face listed was told it came up: {:?}",
            told(&told_late)
        );
        shared.face_down(1);
        assert_eq!(told(&told_early), [FaceEventKind::Up, FaceEventKind::Down]);
        assert_eq!(
            told(&told_late),
            [FaceEventKind::Down],
            "a watch made with the face listed is told it went"
        );
    }

    /// A watch let go of between the two halves of a face's coming up is told nothing: the
    /// coming up is told to the watches made when the face was listed that are still made. This
    /// test fails when it is told to the watches as they were when the face was listed.
    #[tokio::test]
    async fn a_watch_let_go_of_before_a_face_is_told_is_told_nothing() {
        let link = establish_capability_pair_between(0x01, 0x02, false, false, |_| {}).await;
        let shared = registry();
        let (gone, told_gone) = recording();
        let id = shared.watch_faces(gone);
        let (kept, told_kept) = recording();
        shared.watch_faces(kept);
        let announced = shared
            .face_up_announced(1, &link.resp_actions, false)
            .expect("the face is admitted");
        assert!(shared.unwatch_faces(id));
        assert!(shared.face_up_replayed(1, announced.watched));
        assert!(told(&told_gone).is_empty(), "{:?}", told(&told_gone));
        assert_eq!(
            told(&told_kept),
            [FaceEventKind::Up],
            "CONTROL: the watch that is still made is told"
        );
    }

    /// A transition is told to the watches made by its step and to no later one: a watch made
    /// after a face was let go of never saw it, and is not told it went. This test fails when
    /// the transition is told to every watch made by the time it is told.
    #[test]
    fn a_transition_is_told_to_the_watches_made_by_its_step_only() {
        let shared = registry();
        let (before, told_before) = recording();
        shared.watch_faces(before);
        let step = shared.lock().watches_made();
        let (after, told_after) = recording();
        shared.watch_faces(after);
        let face = FaceSnapshot {
            zid: [0x01; 16],
            whatami: 1,
            is_qos: false,
            is_multicast: false,
            is_shm: false,
            links: wz_session_core::face::FaceLinks::new(),
            closed_whole: false,
        };
        shared.fire_face_event(FaceEventKind::Down, &face, step);
        assert_eq!(told(&told_before), [FaceEventKind::Down]);
        assert!(told(&told_after).is_empty(), "{:?}", told(&told_after));
    }
}

/// The decision for a link `dialled` (or not) that has completed its handshake to the node
/// `zid`, as face `id`, against the faces `held` (each its id, the node it links to and whether
/// this session dialled it). The rule is `wz_session_core::link_admission`'s, which the
/// cooperative engine's face table calls too: the first up when two links went the same way, and
/// of two that went opposite ways the one the lower zid dialled, so that both ends of a link
/// keep the same one, the zids ordered by `order`, the `link-tie-order` of the node's snapshot.
/// A face with no zid (its handshake named none) cannot be matched and is held.
fn admission_of<'a>(
    order: wz_session_core::policy::LinkTieOrder,
    local_zid: &[u8],
    held: impl Iterator<Item = (u64, Option<&'a [u8]>, bool)>,
    id: u64,
    zid: Option<&[u8]>,
    dialled: bool,
) -> Admission {
    use wz_session_core::link_admission::{judge_second_link_by, SecondLink};
    let Some(zid) = zid else {
        return Admission::Admit;
    };
    for (held_id, held_zid, held_dialled) in held {
        if held_id == id {
            continue;
        }
        let Some(held_zid) = held_zid else { continue };
        if !wz_runtime_tokio::zid_hex::same_zid(held_zid, zid) {
            continue;
        }
        return match judge_second_link_by(order, held_dialled, dialled, local_zid, zid) {
            SecondLink::Refuse => Admission::Refuse,
            SecondLink::Replace => Admission::Replace(held_id),
        };
    }
    Admission::Admit
}

/// The session's own entries of every kind, taken off the registry at the close to be let go of
/// outside its lock, in the order they were taken: each entry's held declarations go back with it.
struct TakenEntries {
    subs: Vec<SubEntry>,
    #[cfg(feature = "queryable")]
    qbls: Vec<QblEntry>,
    #[cfg(feature = "liveliness")]
    live_subs: Vec<LiveSubEntry>,
    matches: Vec<MatchEntry>,
}

impl TakenEntries {
    /// Take every entry off `inner`.
    fn of(inner: &mut Inner) -> Self {
        Self {
            subs: std::mem::take(&mut inner.subs),
            #[cfg(feature = "queryable")]
            qbls: std::mem::take(&mut inner.qbls),
            #[cfg(feature = "liveliness")]
            live_subs: std::mem::take(&mut inner.live_subs),
            matches: std::mem::take(&mut inner.matches),
        }
    }

    /// Give back what each entry held on `session`, kind by kind, then let the entries go.
    fn release(self, session: &SharedSession) {
        let Self {
            subs,
            #[cfg(feature = "queryable")]
            qbls,
            #[cfg(feature = "liveliness")]
            live_subs,
            matches,
        } = self;
        for entry in subs {
            session.release_named(entry.held);
        }
        #[cfg(feature = "queryable")]
        for entry in qbls {
            session.release_named(entry.held);
        }
        #[cfg(feature = "liveliness")]
        for entry in live_subs {
            session.release_named(entry.held);
        }
        drop(matches);
    }
}

/// What one face holds of the session's entries, taken off it at the close and dropped outside the
/// registry's lock, each kind in the order it is declared here.
struct TakenCopies {
    _subs: BTreeMap<SubId, FaceSub>,
    #[cfg(feature = "queryable")]
    _qbls: BTreeMap<QblId, FaceQbl>,
    #[cfg(feature = "liveliness")]
    _live_subs: BTreeMap<SubId, FaceLiveSub>,
    _matches: BTreeMap<MatchId, MatchingListenerAnnouncement<TokioRuntime>>,
}

impl TakenCopies {
    /// Take `face`'s copies of every entry.
    fn of(face: &mut FaceEntry) -> Self {
        Self {
            _subs: std::mem::take(&mut face.subs),
            #[cfg(feature = "queryable")]
            _qbls: std::mem::take(&mut face.qbls),
            #[cfg(feature = "liveliness")]
            _live_subs: std::mem::take(&mut face.live_subs),
            _matches: std::mem::take(&mut face.matches),
        }
    }
}

impl FaceEntry {
    /// R2932 — retire this face's group copies: their members leave the union the way a
    /// dead link's do, since nothing will carry a Leave over it. Outside the registry lock,
    /// because it delivers. A build without the group plane has no copies to retire.
    fn retire_groups(&mut self) {
        #[cfg(feature = "group")]
        retire_copies(std::mem::take(&mut self.groups).into_values());
    }

    /// Undeclare this face's declaration-watch listeners, so a watch's sink is let go of when the
    /// face goes and not when the last holder of its session does. Outside the registry lock,
    /// because an undeclare takes the session's observer and the last reference to a sink runs
    /// the program's `drop(context)`. A build without the watch has none.
    fn retire_watches(&mut self) {
        #[cfg(any(
            feature = "remote-declaration-watch",
            feature = "declarations-synced-event"
        ))]
        for listener in std::mem::take(&mut self.decl_watches).into_values() {
            listener.undeclare();
        }
    }
}

/// A C-declared subscription — the SSOT replayed onto every face that comes
/// up. `closure` is shared (an `Arc`) across every face's callback, so the C
/// `drop(context)` fires exactly once, when the last face's subscriber and
/// this entry are both gone.
struct SubEntry {
    id: SubId,
    keyexpr: String,
    /// R311y554 — the C caller's `allowed_origin`, kept in the SSOT because a
    /// face that joins later must replay the subscription with the SAME filter
    /// the C program asked for. A per-face default here would make the
    /// declaration mean one thing on the face that was up at declare time and
    /// another on every face after it.
    allowed_origin: Locality,
    /// The links the subscription is declared to (policy `entity-link-restriction`), kept in
    /// the SSOT for the same reason as `allowed_origin`: a face that comes up later is replayed
    /// the subscription only if its slot is named.
    links: LinkRestriction,
    /// How the peer is told the key — see [`WireKey`].
    wire: WireKey,
    /// The rows of the declarations it holds ([`SharedSession::admit_entry`]), named by handle so
    /// that a declaration retracted whatever held it, whose id a later one takes, is not let go of
    /// in its place.
    held: [Option<KeyexprHandle>; 2],
    /// The key the retraction names beside the id, when the declaring ABI's
    /// reference library names one — see
    /// [`SubscribeOptions::with_retraction_naming`]. Kept for the same reason
    /// as `wire`: a face that joins later replays the subscription and must
    /// retract it the way the first face does. Read where a group is told of it, as its sink is:
    /// a face is told of the subscription's row, which holds the rest.
    #[cfg(feature = "multicast-transport")]
    retraction: Option<RetractionKey>,
    /// What a group's own subscriber delivers through, minted for each group it joins.
    #[cfg(feature = "multicast-transport")]
    sink: SubscriberSink,
    /// The subscription's row in the plane's half, which the plane's link is told of
    /// (`announce_subscriber_on`); `None` when the plane refused it.
    row: Option<SubscriberRow<TokioRuntime>>,
    /// The words the ABI keeps beside the entity
    /// ([`KeyLoan`](wz_session_core::session_tables::KeyLoan)): in a box of their own, so they stay
    /// where they are when the entries move, and go with the entry.
    loan: Box<wz_session_core::session_tables::KeyLoan>,
}

// The witness that a build without `queryable` keeps no table of the session's queryables: there
// `QblEntry` names the stand-in below alone. Were the registry's entry built beside it, the two glob
// imports would both name it and the build would stop here as ambiguous.
#[cfg(not(feature = "queryable"))]
mod no_queryable_table {
    mod stand_in {
        pub(super) struct QblEntry;
    }
    use super::*;
    use stand_in::*;

    const _: fn(&SharedSession) -> QblEntry = |_| QblEntry;

    /// A write filter or a matching listener that counts the session's own entities counts no
    /// queryable of its own in a build that has none. Turned red by an arm that answers otherwise.
    #[test]
    fn a_build_without_queryables_counts_none_of_its_own() {
        let inner = Inner::default();
        for complete_required in [false, true] {
            assert!(!inner.local_entity_matches(
                FilterPlane::Queryables { complete_required },
                "demo/q",
                true
            ));
        }
    }
}

/// A C-declared queryable — the responder-side SSOT, replayed onto every face
/// exactly as [`SubEntry`] is. pico does the same for the responder plane:
/// a new peer is sent the session's current queryable declarations
/// (`_z_interest_send_decl_queryable`,
/// `~/zenoh-pico/src/session/interest.c`), so a queryable declared before any
/// peer connected still answers that peer's queries.
#[cfg(feature = "queryable")]
struct QblEntry {
    id: QblId,
    keyexpr: String,
    complete: bool,
    /// R311y554 — the C caller's `allowed_origin`; kept for the same reason
    /// [`SubEntry::allowed_origin`] is.
    allowed_origin: Locality,
    /// The links the queryable is declared to; see [`SubEntry::links`].
    links: LinkRestriction,
    /// How the peer is told the key — see [`WireKey`].
    wire: WireKey,
    /// The rows of the declarations it holds ([`SharedSession::admit_entry`]), named by handle so
    /// that a declaration retracted whatever held it, whose id a later one takes, is not let go of
    /// in its place.
    held: [Option<KeyexprHandle>; 2],
    /// The key the retraction names beside the id — see
    /// [`SubEntry::retraction`].
    #[cfg(feature = "multicast-transport")]
    retraction: Option<RetractionKey>,
    /// What a group's own queryable answers through, minted for each group it joins.
    #[cfg(feature = "multicast-transport")]
    sink: QueryableSink,
    /// The queryable's row in the plane's half; see [`SubEntry::row`].
    row: Option<QueryableRow<TokioRuntime>>,
    /// See [`SubEntry::loan`].
    loan: Box<wz_session_core::session_tables::KeyLoan>,
}

/// The callbacks the session's one table set holds for this engine (`docs/c-abi-l3-tables.md`,
/// section 7): none yet. The table set holds the session's key expression declarations and numbers
/// its entities; the entities themselves are still the lists of [`Inner`] and each face's own.
enum CoreRows {}

impl RowCallbacks for CoreRows {
    type Subscriber = ();
    type Queryable = ();
    type LivelinessSubscriber = ();
    type Matching = ();
    type Reply = ();
    type Latch = wz_session_core::row_callback::NoCalls;
    type QueryablePresence = wz_session_core::session_tables::Present;
    type LivelinessPresence = wz_session_core::session_tables::Present;
    type FilterPresence = wz_session_core::session_tables::Present;
    type GetPresence = wz_session_core::session_tables::Present;
    type Told<K> = wz_session_core::session_tables::told::Untold<K>;
    type GetLegs = wz_session_core::get_legs::OwedLegs<0, 0>;
    type Published<Row> = wz_session_core::session_tables::Unpublished;
}

/// The declarations an entry the registry records names, each once: the one its key is named by,
/// at the row the ABI found it at ([`WireKey::declared`]), and the one of the entity's own key when
/// that is another, the one the ABI states at its row ([`WireKey::own_declared`]) or else the
/// one its retraction names; the id `0` for none.
fn declarations_named(wire: &WireKey, retraction: Option<RetractionKey>) -> [KeyexprRef; 2] {
    let own = match wire.own_declared() {
        KeyexprRef { id: 0, .. } => KeyexprRef::by_id(retraction.map_or(0, |key| key.mapping_id)),
        stated => stated,
    };
    [
        wire.declared(),
        if own.id == wire.mapping_id {
            KeyexprRef::default()
        } else {
            own
        },
    ]
}

/// The declaration whose hold the ABI hands the entry with `wire` ([`WireKey::handing_own`]),
/// which the entry keeps as its own; the id `0` for none.
fn declaration_handed(wire: &WireKey) -> KeyexprRef {
    if wire.hands_own() {
        wire.own_declared()
    } else {
        KeyexprRef::default()
    }
}

/// Lend `key`, the text an entry of the registry keeps, in the entry's `loan`, with the
/// declaration the entry holds that the key begins with: that of the entity's own key, or else
/// the one its key is named by, as `declarations_named` puts the own one second when it is
/// another.
///
/// # Safety
/// As [`KeyLoan::lend`](wz_session_core::session_tables::KeyLoan::lend): `loan` is the entry's,
/// lent to no one yet, and `key` is the entry's heap text, which stays where it is while the
/// entry stands.
unsafe fn lend_entry_key(
    tables: &SessionTables<CoreRows, Heap>,
    loan: &wz_session_core::session_tables::KeyLoan,
    key: &str,
    held: [Option<KeyexprHandle>; 2],
) {
    // A declaration on a set names the key only on the links of its set, so the program, which
    // may name the key on any link, is lent the text alone; and a key the declaration does not
    // begin cannot be named by it.
    let lent = held[1]
        .or(held[0])
        .and_then(|handle| Some((handle, tables.keyexpr(handle)?)))
        .filter(|(_, row)| !row.links().restriction().is_restricted())
        .filter(|(_, row)| key.as_bytes().starts_with(row.key().as_bytes()))
        .map(|(handle, row)| (handle, row.head().count()));
    // SAFETY: the caller's for the loan and the text; the growable table keeps its rows in chunks
    // that are only ever added (`Chunked`), so a row stays where it was put while it stands, and
    // the entry holds the declaration until the entity is retracted.
    unsafe { loan.lend(key, lent) }
}

// The witness that a build without `liveliness` keeps no table of the session's tokens or of its
// liveliness subscriptions: there `TokenEntry` and `LiveSubEntry` name the stand-ins below alone.
// Were the registry's entries built beside them, the glob imports would both name each and the
// build would stop here as ambiguous.
#[cfg(not(feature = "liveliness"))]
mod no_liveliness_tables {
    mod stand_in {
        pub(super) struct TokenEntry;
        pub(super) struct LiveSubEntry;
    }
    use super::*;
    use stand_in::*;

    const _: fn(&SharedSession) -> (TokenEntry, LiveSubEntry) = |_| (TokenEntry, LiveSubEntry);

    #[cfg(test)]
    mod tests {
        use super::*;

        /// In a build without the liveliness plane an id names a subscriber, a queryable or
        /// nothing: the port's undeclare retracts the subscriber its id names and lets an id no
        /// list holds be. Turned red by a retraction that misses the subscriber, or retracts one by
        /// another's id.
        #[test]
        fn an_undeclare_finds_its_subscriber_where_no_liveliness_list_is_kept() {
            let shared = SharedSession::new(
                TokioTime::new(),
                SessionZid::from([0x11; 16]),
                SessionPolicy::of_original(wz_session_core::policy::Original::ZenohC),
            )
            .expect("test host entropy");
            let no_op: SubscriberSink = Arc::new(|| Box::new(|_sample: &SampleRef<'_>| {}));
            let id = shared
                .port_subscriber("wz/no-live/sub".to_owned(), Locality::Any, no_op)
                .expect("an id is free");
            shared.port_retract(id + 1);
            assert_eq!(
                shared.lock().subs.len(),
                1,
                "an id no list holds retracts nothing"
            );
            shared.port_retract(id);
            assert!(
                shared.lock().subs.is_empty(),
                "its own id retracts the subscriber"
            );
        }
    }
}

/// A C-declared liveliness TOKEN — the fourth SSOT. Replayed onto every face
/// exactly as the others are, which is what makes a token declared before any
/// peer connected visible to that peer when it arrives. Upstream's
/// `z_liveliness.c` declares and then sleeps, so that is the common case, not
/// the corner one.
#[cfg(feature = "liveliness")]
struct TokenEntry {
    id: TokenId,
    keyexpr: String,
    /// The links the token is declared to; see [`SubEntry::links`].
    links: LinkRestriction,
    /// How the peer is told the key — see [`WireKey`].
    wire: WireKey,
    /// The rows of the declarations it holds ([`SharedSession::admit_entry`]), named by handle so
    /// that a declaration retracted whatever held it, whose id a later one takes, is not let go of
    /// in its place.
    held: [Option<KeyexprHandle>; 2],
    /// The token's row in the plane's half, which keeps the declaring ABI's retraction shape for
    /// every link it is announced on; see [`SubEntry::row`].
    row: Option<LivelinessTokenRow<TokioRuntime>>,
}

/// One leg of a liveliness subscription: what a [`LivelinessSink`] mints.
#[cfg(feature = "liveliness")]
type LivelinessLeg = Box<dyn for<'a> FnMut(LivelinessSample<'a>) + Send + 'static>;

/// Tell the liveliness subscriptions behind `legs` that the token `token_id` on `keyexpr` is
/// `kind`: a put when it comes alive, a delete when it is retracted. Called with no lock held.
#[cfg(feature = "liveliness")]
fn tell_liveliness(
    legs: Vec<LivelinessLeg>,
    kind: LivelinessSampleKind,
    keyexpr: &str,
    token_id: TokenId,
) {
    for mut leg in legs {
        // A sample holds a token id as it reads a peer's, 64 bits wide.
        leg(LivelinessSample {
            kind,
            keyexpr,
            token_id: u64::from(token_id),
        });
    }
}

/// A C-declared liveliness SUBSCRIPTION — the fifth SSOT. Shares `SubId` space
/// with the ordinary subscriptions because both are handed back to C as a
/// `z_owned_subscriber_t`; `retract_subscriber` therefore looks in both maps.
#[cfg(feature = "liveliness")]
struct LiveSubEntry {
    id: SubId,
    keyexpr: String,
    /// Whether it asked for the tokens already held: what a group it joins later replays to it.
    #[cfg(feature = "multicast-transport")]
    history: bool,
    /// The links the subscription is declared to; see [`SubEntry::links`].
    links: LinkRestriction,
    /// How the peer is told the key — see [`WireKey`].
    wire: WireKey,
    /// The rows of the declarations it holds ([`SharedSession::admit_entry`]), named by handle so
    /// that a declaration retracted whatever held it, whose id a later one takes, is not let go of
    /// in its place.
    held: [Option<KeyexprHandle>; 2],
    sink: LivelinessSink,
    /// The subscription's row in the plane's half; see [`SubEntry::row`].
    row: Option<LivelinessSubscriberRow<TokioRuntime>>,
    /// See [`SubEntry::loan`].
    loan: Box<wz_session_core::session_tables::KeyLoan>,
}

/// R2932 — a C-joined GROUP, the eighth SSOT. The aggregate carries the group
/// id and the local member, so a replay joins the same group as the same
/// member; `priority` is the one join knob the aggregate does not need.
#[cfg(feature = "group")]
struct GroupEntry {
    id: GroupId,
    agg: Arc<GroupAggregate>,
    priority: Priority,
}

/// A C-declared matching listener — the SIXTH SSOT. Its row is in the node's half, registered
/// once through the local plane, and the watch there counts every face's peer and the session's
/// own entities as the listener's locality says; a face only asks its peer for the declarations
/// the watch counts.
///
/// The C closure is the row's callback. The row's cell makes its calls one at a time and in the
/// order the watch's verdicts were staged, on whichever thread drains the half's queue (the drive
/// of a face, or the thread whose declaration moved the verdict): two threads never call one C
/// context at once, and C observes the flips in the order the watch computed them, which is what
/// a closure of zenoh-pico's single-threaded contract needs. An undeclare retires the row; see
/// [`SharedSession::undeclare_matching_listener`] for when it waits.
struct MatchEntry {
    id: MatchId,
    /// Whether the peers' declarations count: a listener of the session's own entities alone
    /// (a locality of `SessionLocal`) asks no face, now or when one comes up.
    count_remote: bool,
    /// The listener's row in the plane's half; `None` where the half refused the watch.
    row: Option<MatchingListenerRow<TokioRuntime>>,
    /// The write filter it is a callback of, which retires it with itself
    /// ([`SharedSession::undeclare_write_filter`]); `None` for a listener on a key of its own.
    filter: Option<FilterId>,
}

/// A C declaration watch: what kind of the peers' declarations it hears, and the one sink every
/// face's listener hands its events to. The registry's copy, installed on each face that comes
/// up; the face holds the listener ([`FaceEntry::decl_watches`]).
#[cfg(any(
    feature = "remote-declaration-watch",
    feature = "declarations-synced-event"
))]
struct DeclWatchEntry {
    id: DeclWatchId,
    plane: DeclPlane,
    /// The key a declaration must intersect to be told, `None` for every key; shared by the
    /// watch's listener on each face as its sink is.
    key: Option<Arc<str>>,
    /// Shared by the watch's listener on each face, so it is let go of with the last of them.
    sink: Arc<Released<DeclWatchSink>>,
    /// What tells when the sink has been let go of, which the watch's undeclaration waits for.
    release: SinkRelease,
}

/// Whether this build hears the peers' declarations of `plane`: the runtime's registry of that
/// kind is in the build exactly when the feature named here is, which forwards it.
#[cfg(any(
    feature = "remote-declaration-watch",
    feature = "declarations-synced-event"
))]
const fn hears_declarations_of(plane: DeclPlane) -> bool {
    match plane {
        // `declare-subscriber` is in the runtime's feature list of every build of this crate.
        DeclPlane::Subscribers => true,
        DeclPlane::Queryables => cfg!(any(feature = "query", feature = "queryable")),
        DeclPlane::Tokens => cfg!(feature = "liveliness"),
    }
}

/// Whether the runtime names the key of each retraction of `plane` it tells, which a keyed watch
/// needs to be told the retraction of each declaration it was told: the peer's subscribers and
/// queryables are kept in tables that do, and its tokens in none.
#[cfg(any(
    feature = "remote-declaration-watch",
    feature = "declarations-synced-event"
))]
const fn keys_retractions_of(plane: DeclPlane) -> bool {
    match plane {
        DeclPlane::Subscribers | DeclPlane::Queryables => true,
        DeclPlane::Tokens => false,
    }
}

/// Install on `session` the listener that hands every declaration event of `plane` its peer sends
/// to `sink`, of a declaration on a key that intersects `key` when one is given. The listener only registers the observers that stage an event; the event is handed
/// over when the face's drive drains what it staged ([`SharedSession::dispatch`]), outside every
/// lock of the registry and of the session, so the install may be made under the registry's lock.
/// `None` when the runtime's registry of `plane` is not in the build, which
/// [`hears_declarations_of`] has already refused.
#[cfg(any(
    feature = "remote-declaration-watch",
    feature = "declarations-synced-event"
))]
fn install_decl_watch(
    session: &TokioSession,
    plane: DeclPlane,
    key: Option<&Arc<str>>,
    sink: &Arc<Released<DeclWatchSink>>,
) -> Option<DeclListener> {
    let sink = Arc::clone(sink);
    let key = key.map(Arc::clone);
    let callback = move |event: DeclEvent| {
        let Some(event) = port_decl_event(&event) else {
            return;
        };
        // A retraction is judged by the key its declaration was made on, so a keyed watch is
        // told the retraction of each declaration it was told; a sync names no key and reaches
        // every watch.
        let watched = DeclWatchKey {
            keyexpr: key.as_deref(),
        };
        if watched.tells(&event) {
            sink.call(event);
        }
    };
    // A subscriber or a queryable the peer declared before the watch was installed (a watch
    // declared after the link came up, or a link whose declarations arrived before its face took
    // the watch) is told first, from the face's table, ahead of every live event. The runtime
    // keeps no table of the tokens a peer holds, so a token watch hears what comes after.
    let listener = match plane {
        DeclPlane::Subscribers => session.declare_remote_subscriber_listener_from_held(callback),
        DeclPlane::Queryables => session.declare_remote_queryable_listener_from_held(callback),
        DeclPlane::Tokens => session.declare_remote_token_listener(callback),
    };
    listener.ok()
}

/// The runtime's event in the port's words, borrowed from it for the sink's call. `None` for a
/// kind of event the runtime adds after this was written, which no watch has asked for.
#[cfg(any(
    feature = "remote-declaration-watch",
    feature = "declarations-synced-event"
))]
fn port_decl_event(event: &DeclEvent) -> Option<DeclWatchEvent<'_>> {
    match event {
        DeclEvent::Declared {
            id,
            keyexpr,
            peer,
            initial,
            ..
        } => Some(DeclWatchEvent::Declared {
            id: *id,
            keyexpr: keyexpr.as_str(),
            peer: peer.as_deref(),
            phase: if *initial {
                DeclPhase::Initial
            } else {
                DeclPhase::Live
            },
        }),
        DeclEvent::Undeclared {
            id, keyexpr, peer, ..
        } => Some(DeclWatchEvent::Undeclared {
            id: *id,
            keyexpr: keyexpr.as_str(),
            peer: peer.as_deref(),
        }),
        DeclEvent::Synced { peer, .. } => Some(DeclWatchEvent::Synced {
            peer: peer.as_deref(),
        }),
        _ => None,
    }
}

/// How long a new link's declarations wait for the faces told of it to answer. A face that is
/// slower is let go of, and the replay goes ahead as it did before the barrier.
#[cfg(all(feature = "gossip", feature = "liveliness-get"))]
const LINK_BARRIER_TIMEOUT_MS: u32 = 1000;

/// Register in the node's half, through the local plane `plane_session`, the row of a C matching
/// listener of what `plane` counts on `keyexpr`: a publisher's for the subscribers, a querier's
/// for the queryables, counting what `locality` admits (the peers' declarations, the session's
/// own entities, or both). With `upstream_rule` the session's own entities count whatever origin
/// each accepts and a peer's queryable only when its key includes the querier's, as zenoh's Rust
/// session counts them; without it, zenoh-pico's rule. A registration that already matches calls
/// `callback` with `true` before it returns, so it is made with no lock of the registry held.
fn register_listener_row(
    plane: FilterPlane,
    plane_session: &TokioSession,
    keyexpr: &str,
    locality: Locality,
    upstream_rule: bool,
    callback: impl FnMut(MatchingStatus) + Send + 'static,
) -> Option<MatchingListenerRow<TokioRuntime>> {
    match plane {
        FilterPlane::Subscribers => plane_session
            .declare_publisher(
                keyexpr.to_owned(),
                PublishOptions::put().with_locality(locality),
            )
            .register_matching_row_counting(upstream_rule, callback)
            .ok(),
        FilterPlane::Queryables { complete_required } => plane_session
            .declare_querier(
                keyexpr.to_owned(),
                querier_watching(complete_required)
                    .with_allowed_destination(locality)
                    .with_remote_inclusion(upstream_rule),
            )
            .register_matching_row_counting(upstream_rule, callback)
            .ok(),
    }
}

/// The options of the querier a queryable watch is made through: one whose target is
/// `ALL_COMPLETE` when only a complete queryable counts, as zenoh's querier asks
/// (`zenoh/src/api/querier.rs` @ `self.target == QueryTarget::AllComplete,`), for the runtime's
/// querier counts complete queryables for that target alone.
fn querier_watching(complete_required: bool) -> QueryOptions {
    if complete_required {
        QueryOptions::default().with_target(wz_session_core::query_mode::QueryTarget::AllComplete)
    } else {
        QueryOptions::default()
    }
}

/// The link driver under the [face-independent local plane](SharedSession::local).
///
/// The plane is a real unicast [`TokioSession`] because the query / queryable
/// surface is unicast-typestate-only, and a unicast session is built from a
/// [`SessionLinkActions`] bundle, which is built from a link driver. Nothing
/// drives this one's FSM and nobody reads what it writes, so every method is
/// the honest no-op: the plane's whole job is the LOOPBACK half of `publish` /
/// `query`, which never reaches the wire.
///
/// The bytes handed to `send_blocking` are the declares the plane emits for its
/// own registrations (a `Declare(DeclSubscriber)` per local subscriber, and the
/// matching undeclares). Discarding them is correct rather than lossy: the WIRE
/// announcement of a C declaration is the FACES' job — every face replays the
/// whole SSOT in [`SharedSession::face_up`] — and announcing the same
/// subscription twice from one session is what would be wrong.
struct InertLinkDriver;

impl BoxedLinkDriver for InertLinkDriver {
    fn send_blocking(&self, _bytes: &[u8], _reliability: Reliability) -> LinkSendOutcome {
        LinkSendOutcome::Sent
    }
    fn open_blocking(&self) {}
    fn close(&self, _: wz_session_core::link::CloseWait) {}
}

/// The snapshot of a face and of its links, and the event a watcher is told, are the session's
/// own model (`wz_session_core::face`): what a transport and a link of the C plane report is read
/// off a session's actions the same way whichever engine holds the session.
pub use wz_session_core::face::{
    FaceEventKind, FaceEventSink, FaceSnapshot, GroupLink, LinkSnapshot,
};

/// Snapshot one face's session, or `None` when its INIT has not populated the identity slots
/// yet: the half-open case [`SharedSession::peer_identities`] skips.
fn snapshot_of(session: &TokioSession) -> Option<FaceSnapshot> {
    FaceSnapshot::of_actions(session.actions())
}

/// The transports a session holds, its faces and the member tables of its groups, published
/// outside the registry lock for a reader that may already hold another lock.
///
/// An admin GET of the session's own key is answered inside the dispatch of the session's
/// local plane, with the plane's dispatch lock held, and a declaration takes the registry lock
/// before it reaches the plane. A reader that took the registry lock there would take the two
/// in the order a declaration takes them reversed. This cell is rewritten under the registry
/// lock, and whoever holds it takes no other lock, so it orders after both.
#[derive(Default)]
pub struct TransportsCell {
    held: StdMutex<Transports>,
}

/// What [`TransportsCell::read`] hands out: the faces, and the member table of each group.
#[derive(Clone, Default)]
pub struct Transports {
    /// The session of each unicast face.
    pub faces: Arc<Vec<TokioSession>>,
    /// The member table of each group the session joined.
    #[cfg(feature = "multicast-transport")]
    pub groups: Arc<Vec<wz_runtime_tokio::multicast_glue::McastGroupMembership>>,
}

impl TransportsCell {
    /// The transports as they stand.
    pub fn read(&self) -> Transports {
        self.held
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone()
    }

    fn set_faces(&self, faces: Arc<Vec<TokioSession>>) {
        self.held
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .faces = faces;
    }

    #[cfg(feature = "multicast-transport")]
    fn set_groups(&self, groups: Arc<Vec<wz_runtime_tokio::multicast_glue::McastGroupMembership>>) {
        self.held
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .groups = groups;
    }
}

/// A hold of the registry's lock and this thread's mark of it, let go of together.
///
/// The fields are dropped in the order they are declared, so the lock is released before either
/// mark goes. What the thread sent its faces and groups while it held the lock was queued on each
/// (`send_deferral`) and is written when `_sends` goes, last: no send waits for room under the
/// registry's lock.
struct InnerGuard<'a> {
    guard: MutexGuard<'a, Inner>,
    // Read by a debug build only; let go of after the lock.
    _held: wz_platform::sync::SessionHeld,
    // Let go of after the lock: its drop writes the sends this thread queued under it.
    _sends: send_deferral::RegistryHold,
}

impl core::ops::Deref for InnerGuard<'_> {
    type Target = Inner;

    fn deref(&self) -> &Inner {
        &self.guard
    }
}

impl core::ops::DerefMut for InnerGuard<'_> {
    fn deref_mut(&mut self) -> &mut Inner {
        &mut self.guard
    }
}

// The faces keep their tables on the growable policy, whose rows stay where they were put while a
// key is lent by its address: a graph that unified the selector refusing that policy is refused
// here by name, when the crate is checked, before any table of it is made.
const _: () = assert!(
    !wz_session_core::slot_map::HEAP_TABLES_REFUSED,
    "the faces' tables are of the growable policy: `wz-session-core/heap-tables-refused` is off"
);

#[derive(Default)]
struct Inner {
    /// What tells when each C subscription's callback, a liveliness one's too, has been let go of,
    /// by id: what its undeclare waits on ([`SharedSession::keep_sink_release`]).
    sink_releases: Vec<(SubId, SinkRelease)>,
    faces: BTreeMap<u64, FaceEntry>,
    /// The sessions of `faces`, as one shared list that a sender takes a reference to instead
    /// of collecting a new one per message ([`SharedSession::face_set`]). Rebuilt by
    /// [`Self::refresh_face_set`] at each of the three places `faces` changes, under the lock
    /// that changes it, so a reader sees the faces as of a whole step and never a half one.
    face_set: Arc<Vec<TokioSession>>,
    /// The link slot of each session of [`Self::face_set`], in the same order, rebuilt with it:
    /// what a restricted entity's fan-out checks without taking the face table apart.
    face_slots: Arc<Vec<Option<LinkSlot>>>,
    /// The identity of the node each session of [`Self::face_set`] reaches, in the same order,
    /// rebuilt with it: what a publish addressed to one node is judged by.
    face_peers: Arc<Vec<Option<Vec<u8>>>>,
    /// The two counters ([`TokioSession::remote_declaration_epochs`]) of each session of
    /// [`Self::face_set`], in the same order, and the number of times that set has been
    /// rebuilt. Together they say whether anything a write filter's answer depends on has
    /// changed since it was last worked out ([`SharedSession::write_filter_active`]).
    #[cfg(target_has_atomic = "64")]
    face_epochs: Arc<Vec<FaceEpochs>>,
    /// How many times [`Self::face_set`], or the set of groups, has been rebuilt.
    face_set_generation: u64,
    /// `resource-snapshot` — what the receive paths of the faces that have gone had counted when
    /// they went ([`SharedSession::face_down`] retires a face in the step that removes it), so the
    /// node's reading never falls when a link does.
    #[cfg(feature = "resource-snapshot")]
    receive_ledger: wz_session_core::resource_snapshot::BuildReceiveLedger,
    /// R2259 (open-debt item 593) — the face-lifecycle observers the C
    /// link/transport event planes register, keyed by the id
    /// [`SharedSession::watch_faces`] hands back.
    ///
    /// A `Vec` of `(id, sink)` rather than a map because the population is a
    /// handful of listeners iterated on every face transition and looked up only
    /// when one is undeclared: iteration order IS the delivery order, and a
    /// `BTreeMap` would silently make that "by id" rather than "by declaration",
    /// which is not a promise upstream makes but is one a test would come to
    /// depend on.
    face_watchers: Vec<(u64, FaceEventSink)>,
    /// The allocator behind [`SharedSession::watch_faces`]. Its own space, for
    /// the reason the entity ids (`tables`) have one: an id shared with another plane
    /// makes two unrelated undeclares able to collide.
    next_face_watcher_id: u64,
    /// Whether the program's batch window is open (`zp_batch_start` until `zp_batch_stop`): a
    /// face admitted while it is opens its own window before it carries anything, since
    /// zenoh-pico's window is its transport's and every peer that transport takes later sends
    /// through it (`vendor/zenoh-pico/include/zenoh-pico/transport/transport.h` @
    /// `uint8_t _batch_state;`).
    batching: bool,
    /// The locators the session's listeners actually got, without the loopback ones: where a
    /// neighbour can dial this node. Set as listeners bind, whether or not the session gossips
    /// ([`SharedSession::set_listen_locators`]).
    listen_locators: Vec<String>,
    /// The locators of the multicast groups the session joined, by group face: a group named with
    /// port 0 is given its port by the system when it is bound, and the locator holds that port.
    /// Apart from [`Self::listen_locators`] because a listener's `set_listen_locators` replaces
    /// that list, and because no neighbour dials a group.
    group_locators: BTreeMap<u64, String>,
    /// The local plane's own handles for the SSOT declarations, keyed by the
    /// same C-level ids the per-face maps use.
    ///
    /// Held here rather than beside the plane itself so the whole
    /// declare / undeclare discipline — mutate under the registry lock, drop the
    /// released handles OUTSIDE it — is the one discipline the faces already
    /// follow. A `Subscriber` / `Queryable` handle owns an `Arc<CClosure>`, so
    /// releasing the last one runs the C `drop(context)`.
    /// R2580 — the local plane AS A FACE, which is the repair for a defect
    /// this field's two predecessors (`local_subs`, `local_qbls`) WERE.
    ///
    /// MEASURED: `FaceEntry` carries eight declaration slots and the plane used
    /// to carry two, so six planes — liveliness tokens, liveliness subscribers,
    /// matching listeners, advanced publishers, advanced subscribers — had
    /// nowhere to put a local handle and every one of them simply skipped the
    /// plane. That is eleven wrong call sites from ONE modelling decision, not
    /// eleven oversights: a declaration site had to REMEMBER the plane, and
    /// most did not. Giving the plane a face's shape means it has every slot by
    /// construction and there is nothing left to forget.
    ///
    /// It is NOT a member of `faces`, and that is the other half of the repair:
    /// the wire-subject readers (`face_snapshots`, `peer_identities`, the three
    /// `batch_*` fans) keep walking `faces` and need no exclusion clause. The
    /// narrow meaning stays the default exactly where it is the correct one,
    /// instead of becoming a list that rots.
    ///
    /// `Option` only because `Inner` derives `Default` and a `TokioSession` has
    /// no default; [`SharedSession::new`] populates it immediately and nothing
    /// clears it. The `None` never reaches a caller — every declaration goes
    /// through [`Inner::declaration_targets`], which is the one place that
    /// unwraps it.
    local_face: Option<FaceEntry>,
    /// Open-debt item 913 — the groups the session joined, each ONE face to every
    /// member of its group, keyed by the id the drive role gave it. Not members of
    /// `faces`: a group carries the session's subscribers and queryables and is
    /// reached by a publish and a get, and nothing else a unicast face holds (see
    /// the `multicast` module).
    #[cfg(feature = "multicast-transport")]
    mcast_faces: BTreeMap<u64, multicast::McastFaceEntry>,
    /// The group faces as one shared list for the senders, rebuilt with
    /// `mcast_faces` under the lock that changes it, as `face_set` is.
    #[cfg(feature = "multicast-transport")]
    mcast_set: Arc<Vec<multicast::McastLeg>>,
    /// The two counters of each group a write filter asks, as [`Self::face_epochs`] holds the
    /// faces': what the group's members declared moves a filter's answer as a peer's does.
    #[cfg(all(feature = "multicast-transport", target_has_atomic = "64"))]
    mcast_epochs: Arc<Vec<FaceEpochs>>,
    /// The faces and the groups, published outside this lock ([`TransportsCell`]) and rewritten
    /// with them under it.
    transports: Arc<TransportsCell>,
    subs: Vec<SubEntry>,
    /// The session's one table set (`docs/c-abi-l3-tables.md`): its key expression declarations,
    /// replayed onto every face that comes up.
    ///
    /// A key expression's mapping id is allocated ONCE per declaration and reused on every face,
    /// which is pico's model rather than a shortcut: `_z_get_resource_id` is a session-global
    /// counter and the same id is announced to every peer. It is safe because a keyexpr mapping
    /// table is DIRECTIONAL — each peer holds our ids in its own inbound table, so two peers cannot
    /// collide, and a peer's own outbound ids live in a different table entirely. A declaration is
    /// held once by [`SharedSession::declare_keyexpr`] and once more by each
    /// [`SharedSession::acquire_keyexpr`] that finds it, and retracted when
    /// [`SharedSession::release_keyexpr`] lets go of the last hold, which is zenoh-pico's resource
    /// table (`_refcount` in `vendor/zenoh-pico/src/session/resource.c`).
    ///
    tables: SessionTables<CoreRows, Heap>,
    /// The node's one id space ([`NodeIds`]): the `eid` of every entity the session declares, the
    /// one the C ABIs' `z_*_id` accessors report, and every token, interest and entity id the
    /// link of a face or of the plane takes, each bundle handed it as it is made
    /// (`SessionLinkActions::share_node_ids`): a row of the half the faces share and what each
    /// link is asked or told of it are named alike on every link, and no id one link hands out is
    /// handed out by another.
    ///
    /// Open-debt item 913 — ONE counter for every kind, from 1, and the registry's own keys
    /// (`SubId`, `QblId`, `TokenId`) are drawn from it. Both upstreams number every entity of a
    /// session from one counter: zenoh-pico's `_z_get_entity_id` serves publishers,
    /// subscribers, queryables, queriers and tokens alike
    /// (`vendor/zenoh-pico/src/session/utils.c` @ `zn->_entity_id = 1;`), and zenoh's runtime from
    /// `next_id: AtomicU32::new(1)` (`zenoh/src/net/runtime/mod.rs` @
    /// `next_id: AtomicU32::new(1), // 0 is reserved for routing core`). It used to be a
    /// separate space from per-kind counters that started at 0, on the reasoning that an id
    /// depending on how many entities of another kind came first was a coupling to avoid; it is
    /// the upstreams' rule, and a pico peer reads it off the wire: the id pico declares a
    /// subscriber with on a group is this one (MEASURED: `decl_subscriber(1, ..)` for the
    /// first entity of a session).
    ///
    /// The ids are `u32`, upstream's `EntityId`, and the space refuses once spent rather than
    /// wrap as both upstream counters do ([`Inner::take_entity_id`]).
    node_ids: Arc<NodeIds>,
    #[cfg(feature = "queryable")]
    qbls: Vec<QblEntry>,
    #[cfg(feature = "liveliness")]
    tokens: Vec<TokenEntry>,
    #[cfg(feature = "liveliness")]
    live_subs: Vec<LiveSubEntry>,
    matches: Vec<MatchEntry>,
    next_match_id: MatchId,
    /// The C declaration watches, installed on every face that comes up as a matching listener
    /// is, and the id the last one was given (the first is 1).
    #[cfg(any(
        feature = "remote-declaration-watch",
        feature = "declarations-synced-event"
    ))]
    decl_watches: Vec<DeclWatchEntry>,
    #[cfg(any(
        feature = "remote-declaration-watch",
        feature = "declarations-synced-event"
    ))]
    last_decl_watch_id: DeclWatchId,
    filters: Vec<FilterEntry>,
    next_filter_id: FilterId,
    #[cfg(feature = "group")]
    groups: Vec<GroupEntry>,
    #[cfg(feature = "group")]
    next_group_id: GroupId,
}

impl Inner {
    /// The face watches made up to now: those a face this step takes in or lets go is told to.
    fn watches_made(&self) -> WatchesUpTo {
        WatchesUpTo(self.next_face_watcher_id)
    }

    /// The next session-scope entity id ([`Inner::node_ids`]), or `None` once every `u32` one
    /// has been handed out: a declaration is retracted by its id, and an id handed out twice would
    /// retract a live one.
    fn take_entity_id(&self) -> Option<EntityId> {
        self.node_ids.take()
    }

    /// Rebuild [`Self::face_set`] from `faces`. Call it right after `faces` changes, with the
    /// lock still held.
    fn refresh_face_set(&mut self) {
        self.face_set = Arc::new(
            self.faces
                .values()
                .map(|face| face.session.clone())
                .collect(),
        );
        self.transports.set_faces(self.face_set.clone());
        self.face_slots = Arc::new(self.faces.keys().map(|id| link_slot_of_face(*id)).collect());
        self.face_peers = Arc::new(
            self.faces
                .values()
                .map(|face| face.peer_zid.clone())
                .collect(),
        );
        #[cfg(target_has_atomic = "64")]
        {
            self.face_epochs = Arc::new(
                self.faces
                    .values()
                    .map(|face| face.session.remote_declaration_epochs())
                    .collect(),
            );
        }
        self.face_set_generation = self.face_set_generation.wrapping_add(1);
    }

    /// The faces and the groups a fan-out sends to, as of this step of the registry.
    fn fan_targets(&self) -> FanTargets {
        FanTargets {
            faces: self.face_set.clone(),
            slots: self.face_slots.clone(),
            peers: self.face_peers.clone(),
            #[cfg(feature = "multicast-transport")]
            groups: self.mcast_set.clone(),
        }
    }

    /// What a write filter's answer on `plane` depends on, as a number to compare: how many
    /// times the face set has been rebuilt, and the sum of the faces' counters for that
    /// plane. Two equal tokens are the same world (see [`FilterCache`]); `None` when some
    /// face has no counters, and then nothing is kept.
    #[cfg(target_has_atomic = "64")]
    fn filter_token(&self, plane: FilterPlane) -> Option<(u64, u64)> {
        use std::sync::atomic::Ordering::Acquire;
        let mut sum = 0u64;
        #[cfg(feature = "multicast-transport")]
        let groups = self.mcast_epochs.iter();
        #[cfg(not(feature = "multicast-transport"))]
        let groups = core::iter::empty();
        for epochs in self.face_epochs.iter().chain(groups) {
            let (subscribers, queryables) = epochs.as_ref()?;
            let counter = match plane {
                FilterPlane::Subscribers => subscribers,
                FilterPlane::Queryables { .. } => queryables,
            };
            sum = sum.wrapping_add(counter.load(Acquire));
        }
        Some((self.face_set_generation, sum))
    }

    /// Whether this session itself holds an entity a write filter or a matching listener
    /// on `plane` and `keyexpr` sees when it counts the session's own entities: a
    /// subscriber, or a queryable, whose `allowed_origin` admits session-local traffic and
    /// whose key meets `keyexpr` — complete and including it, for a querier whose target
    /// requires completeness. zenoh-pico's local half of the write filter
    /// (`vendor/zenoh-pico/src/net/filtering.c` @ `_z_write_filter_session_register`).
    ///
    /// With `any_origin` the origin an entity accepts is not read and every entity counts, as
    /// upstream's matching status counts them: `Session::matching_status_local` walks the
    /// session's subscribers and queryables whatever origin each was declared for.
    fn local_entity_matches(&self, plane: FilterPlane, keyexpr: &str, any_origin: bool) -> bool {
        // A queryable's key is held as the program declared it, which may not be in canon form,
        // so its inclusion is read on its form.
        #[cfg(feature = "queryable")]
        use wz_session_core::keyexpr_canon::keyexpr_includes_as_canon as keyexpr_includes;
        match plane {
            FilterPlane::Subscribers => self.subs.iter().any(|sub| {
                (any_origin || sub.allowed_origin.allows_local())
                    && keyexpr_intersects_text(keyexpr, &sub.keyexpr)
            }),
            #[cfg(feature = "queryable")]
            FilterPlane::Queryables { complete_required } => self.qbls.iter().any(|qbl| {
                (any_origin || qbl.allowed_origin.allows_local())
                    && if complete_required {
                        qbl.complete && keyexpr_includes(&qbl.keyexpr, keyexpr)
                    } else {
                        keyexpr_intersects_text(keyexpr, &qbl.keyexpr)
                    }
            }),
            // A build without queryables holds none of its own to count.
            #[cfg(not(feature = "queryable"))]
            FilterPlane::Queryables { .. } => false,
        }
    }

    /// R2580 — EVERY SESSION A DECLARATION REACHES: the live faces, and the
    /// local plane. The one answer to that question, so no declaration site
    /// decides it for itself.
    ///
    /// The eleven sites this replaces each wrote `faces.values_mut()` and six
    /// of them were wrong, because the plane held no slot for what they were
    /// declaring. Now the plane is a `FaceEntry` with all eight slots and this
    /// is the iterator they walk, so being correct costs a site nothing and
    /// being wrong is no longer expressible.
    ///
    /// ⚠ NOT the iterator for a question about the WIRE. `face_snapshots`,
    /// `peer_identities` and the three `batch_*` fans keep `self.faces`: a
    /// local plane is not a transport, has no peer identity, and has no batch
    /// window. Those five are correct as they stand and this method is not for
    /// them.
    fn declaration_targets(&mut self) -> impl Iterator<Item = &mut FaceEntry> {
        self.faces.values_mut().chain(self.local_face.iter_mut())
    }

    /// [`Self::declaration_targets`] for an entity limited to some links: the faces whose slot
    /// the restriction names, and the local plane, which is not a link and is always reached.
    fn declaration_targets_on(
        &mut self,
        links: LinkRestriction,
    ) -> impl Iterator<Item = &mut FaceEntry> {
        self.faces
            .iter_mut()
            .filter(move |(id, _)| links.allows(link_slot_of_face(**id)))
            .map(|(_, face)| face)
            .chain(self.local_face.iter_mut())
    }
}

/// Why a node's local plane was not made ([`SharedSession::new`]): the plane's open is refused
/// and the node with it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlaneRefused {
    /// The host had no entropy for the plane's cookie signing key.
    EntropyUnavailable,
    /// The runtime made no action bundle for the plane.
    NotMade(wz_runtime_tokio::session_glue::SessionNotMade),
}

impl From<wz_runtime_tokio::session_glue::EntropyUnavailable> for PlaneRefused {
    fn from(_: wz_runtime_tokio::session_glue::EntropyUnavailable) -> Self {
        Self::EntropyUnavailable
    }
}

impl From<wz_runtime_tokio::session_glue::SessionNotMade> for PlaneRefused {
    fn from(refused: wz_runtime_tokio::session_glue::SessionNotMade) -> Self {
        Self::NotMade(refused)
    }
}

/// The registry behind a `z_owned_session_t`, shared between the C thread
/// (which declares and publishes) and the drive thread (which brings faces up
/// and dispatches inbound samples).
pub struct SharedSession {
    inner: StdMutex<Inner>,
    /// The mark of this session's deliveries, entered around every callback it mints, which its
    /// undeclarations read so as not to wait inside one ([`wz_capi_port::EngineDeliveries`]).
    deliveries: Deliveries,
    clock: TokioTime,
    /// This session's zid — see [`SharedSession::zid`].
    zid: [u8; 16],
    /// The same zid as its handshake carries it — see [`SharedSession::session_zid`].
    session_zid: SessionZid,
    /// The policies the node runs under — see [`SharedSession::session_policy`].
    session_policy: SessionPolicy,
    /// The session limits the node runs under — see [`SharedSession::session_limits`].
    session_limits: SessionLimits,
    /// The node's links to each remote node, from the handshake that names it until the link is
    /// gone: the node's say on a second link to a node it holds, asked while the link is still
    /// being established ([`CApiForwarder::link_admission`]). A node that listens and dials runs
    /// its loops over this one registry, and only a table the loops share sees the link another of
    /// them is bringing up: two nodes that dial each other at once end with one link, and neither
    /// application is told of a declaration twice. [`SharedSession::face_up`] states the rule that
    /// still decides a link that came up while no rival was known.
    #[cfg(feature = "peer")]
    links: Arc<wz_runtime_tokio::link_registry::LinkRegistry>,
    /// R311y557 — THE FACE-INDEPENDENT LOCAL PLANE.
    ///
    /// One session-scope [`TokioSession`] over an [`InertLinkDriver`], which
    /// registers every C declaration's one row in the node's half (`half`) and
    /// serves the LOOPBACK half of `publish` / `query` alone. The faces carry the wire half and nothing
    /// else: every fan-out below hands each face [`Locality::Remote`] and the
    /// plane [`Locality::SessionLocal`], so the two halves are disjoint by
    /// construction rather than by a first-face convention.
    ///
    /// ## What it closes
    ///
    /// Before it, in-process delivery was a property of the FIRST FACE, so a
    /// session with no peer delivered nothing to its own subscriber — a
    /// divergence from zenoh-c, whose subscriber table is session-scope, and one
    /// reachable as an ordinary race rather than only as a configuration: a
    /// `z_open(listen=..)` publishes before its first peer connects, and a
    /// client's `z_put` can beat its own dial. `publish_all_delivers_locally_with_no_face`
    /// is the measurement; it asserted the OPPOSITE until this landed.
    ///
    /// ## Why it also removes a hazard the first-face rule carried
    ///
    /// The fan split had to reason about WHICH face takes the single local leg
    /// (`publish_aliased_all` needed a face owning the mapping; `issue_get`
    /// needed a `continue` arm for a local-only get whose leg was already
    /// placed). With a dedicated plane the local leg has exactly one home and
    /// none of those arms exists, so a C subscription cannot be delivered to
    /// twice by two faces however the face set moves under it.
    ///
    /// ## Who drains it
    ///
    /// The plane's drain is the calling ABI's choice ([`SessionResources::local_delivery`]).
    ///
    /// zenoh-pico's is [`LocalDeliveryDrain::DriveTask`] like every face session:
    /// a callback runs only from the executor, so the plane is drained from the
    /// drive role's own `select!` arm ([`Self::drive_local_plane`]), which is the
    /// SAME task the faces dispatch on. A `tokio::spawn`ed drain would have
    /// satisfied "not the C thread" and still broken that, because the
    /// per-session runtime has two workers.
    ///
    /// zenoh-c's is [`LocalDeliveryDrain::Caller`] (R3069): a delivery the node
    /// makes to itself runs inside the call that causes it, on the calling thread,
    /// as the real library runs it. The drive arm still drains whatever a path
    /// that stages without draining left behind (a declaration's matching flip).
    local: TokioSession,
    /// The local plane's re-arm signal — the twin of [`FaceEntry::revised`].
    ///
    /// Staging a fire does not make a drive loop iterate (R311y555 measured the
    /// cost of assuming it does: every in-process delivery rode the ~3333 ms
    /// keepalive tick). Every path that stages onto the plane notifies this, and
    /// [`Self::drive_local_plane`] is what waits on it.
    local_wake: Arc<Notify>,
    /// R3064 -- THE NODE'S CLOCK, built once from the session's `timestamping` config and installed
    /// on the local plane and on every face session this registry makes, so they share one.
    ///
    /// ONE per node is the contract and not a convenience: [`NodeHlc`] documents that two clocks
    /// with the same `uhlc::ID` are worse than none, and a C session is several `TokioSession`s
    /// (the plane and a session per face) over ONE zid. Before this field each of them built its
    /// own from its own handshake facts and the shipped defaults, so a config that enabled
    /// timestamping reached none of them: the key was read by the config reader and ignored by
    /// the node.
    node_hlc: NodeHlc,
    /// The node's one id space, the registry's own (`Inner::node_ids`), held here as well so a
    /// face's bundle is handed it before the registry is locked for the face.
    node_ids: Arc<NodeIds>,
    /// The node's one application half and its deferred queue: the plane and every face are
    /// opened over it, so a declaration of the program is one row whichever link hears it.
    half: wz_runtime_tokio::observer::SharedHalf,
    /// R3065 -- the shared-memory reader this node was opened over, installed on the plane and on
    /// every face session for the same reason the clock is one: a descriptor arrives on whichever
    /// session the peer's face is, and each must read it through the node's own clients.
    shm_clients: OpenShmClients,
    /// The key ids every node of the deployment shares and each face's key-wire form; see
    /// [`SessionResources::key_ids`].
    #[cfg(feature = "shared-key-ids")]
    key_ids: KeyIdPlan,
    /// R3073 -- whether a face this node reaches as a peer is ended with the initial interest's
    /// `DeclareFinal`; see [`SessionResources::initial_interest`].
    initial_interest: bool,
    /// See [`SessionResources::reply_keys`].
    reply_keys: wz_session_core::reply_acceptance::ReplyKeyDialect,
    /// See [`SessionResources::liveliness_to_self`].
    #[cfg(feature = "liveliness")]
    liveliness_to_self: bool,
    /// R3074 -- the gossip plane, for a node that gossips: what introduces the nodes that
    /// each hold a face to this one. See [`SessionResources::gossip`].
    #[cfg(feature = "gossip")]
    gossip: Option<Arc<GossipPlane>>,
    /// The authentication the node's config asks for, installed on every session the node opens
    /// before its first wire byte. See [`SessionResources::auth`].
    auth: Option<crate::node_auth::NodeAuth>,
    /// The prefix the node's keys carry on the wire, installed on every session the node opens
    /// before its first wire byte. See [`SessionResources::namespace`].
    #[cfg(feature = "routing-namespace")]
    namespace: Option<wz_session_core::namespace::Namespace>,
    /// The policy the node's config states for its traffic, installed on every face. When it is
    /// not inert the send and receive lanes that step around a per-message verdict are off for
    /// this node's sessions. See [`SessionResources::policy`].
    policy: crate::node_policy::NodePolicy,
    /// The aggregates the node declares under, given to the plane and to every face session.
    /// See [`SessionResources::aggregation`].
    aggregation: DeclarationAggregation,
    /// The session's closed latch: set once by `SessionState::close` and never cleared. It lives
    /// HERE, and the drive loop races against this same `Arc`, so that an entity that outlives
    /// the session handle (a publisher, a querier, a query being answered) asks the one fact the
    /// drive thread and the C thread already agree on instead of a second flag kept beside it.
    /// It is what pico's `Z_FEATURE_SESSION_CHECK` reads through `_z_session_weak_upgrade_if_open`
    /// (`vendor/zenoh-pico/src/api/api.c`, the publisher put and delete, the querier get, the
    /// query replies and the batch calls).
    closed: Arc<std::sync::atomic::AtomicBool>,
    /// The faces as the session's watchers through its port were last told them, and the one
    /// teller of their changes, which a history of them is read from
    /// ([`wz_capi_port::face_record`]).
    pub(crate) face_record: Arc<wz_capi_port::face_record::FaceRecord>,
    /// The queries a program keeps past their handlers on this node's faces
    /// ([`wz_capi_port::SessionApi::keep_query`]), each under the row its keep answers. The
    /// faces' holders hold it weakly, so a keep the program never releases goes with the session.
    #[cfg(feature = "queryable")]
    pub(crate) kept_queries:
        Arc<wz_session_core::held_slab::HeldSlab<crate::engine_port::FaceKept>>,
    /// The gets the session asked for itself that still hold their callback, which its close ends and joins
    /// ([`SharedSession::end_live_gets`]).
    pub(crate) live_gets: Arc<crate::live_gets::LiveGets>,
    /// The queries the session holds pending, at most as many as its ABI states
    /// (`OpenStance::pending_gets`).
    #[cfg(feature = "query")]
    pub(crate) pending_queries: Arc<crate::pending_gets::PendingGets>,
    /// The liveliness snapshots the session holds pending, likewise.
    #[cfg(feature = "liveliness-get")]
    pub(crate) pending_liveliness_gets: Arc<crate::pending_gets::PendingGets>,
    /// The periodic jobs a C ABI started on the session ([`wz_capi_port::Tickers::start_ticker`]), each a
    /// task of the `net` runtime that ends when its entry leaves the table. Dropped with the
    /// session, so a job outlives neither it nor its `stop_ticker`. Only the advanced plane
    /// starts one, so a build without it carries neither the table nor the task.
    #[cfg(feature = "advanced")]
    tickers: StdMutex<
        BTreeMap<
            u64,
            (
                wz_runtime_tokio::periodic::PeriodicTask,
                Arc<crate::held_job::HeldJob>,
            ),
        >,
    >,
    /// The id the next periodic job takes. A space of its own and not the entity ids': a job is
    /// no declaration, so it neither spends an id a peer would read nor is refused when they are
    /// spent.
    #[cfg(feature = "advanced")]
    next_ticker_id: std::sync::atomic::AtomicU64,
}

/// R3065 -- the shared-memory reader a session is opened over: a client storage of the node's,
/// or `None` for the reader of the process (its global storage, which holds the default client
/// set), which every session had before the C ABI could be given one. Without the SHM feature
/// there is no reader to configure and the type is a unit struct that carries nothing.
#[cfg(feature = "transport-shm")]
pub type OpenShmClients = Option<ShmReader>;

/// How a session reads a shared-memory descriptor it was sent, when its host chose.
///
/// The reader is the process's one (`wz_shm_host::shm_reader`): `zenoh-shm`'s, over a
/// client storage, which maps a chunk through the client of its protocol and hands the
/// application a view of the page that is the buffer itself. A host may still make the resolver
/// of each session itself, when what it hands its sessions is not the storage the session
/// advertises.
#[cfg(feature = "transport-shm")]
#[derive(Clone)]
pub enum ShmReader {
    /// The reader is the process's, over this storage of clients.
    Clients(Arc<wz_shm_host::shm_reader::ShmClientStorage>),
    /// The reader is the host's: this makes one for each session. The protocols the session
    /// offers are the default (POSIX alone), so a resolver of this kind reads POSIX chunks.
    Host(
        Arc<dyn Fn() -> Box<dyn wz_session_core::extshm::ShmResolver + Send + Sync> + Send + Sync>,
    ),
}
/// See the SHM-feature definition above.
#[cfg(not(feature = "transport-shm"))]
#[derive(Clone, Copy, Debug)]
pub struct OpenShmClients;

/// The reader a session has when it was not given one: the default (POSIX alone). One name for
/// both builds, because the type is an `Option` in one and a unit struct in the other and neither
/// spells "none" the same way.
#[cfg(feature = "transport-shm")]
pub const fn no_shm_clients() -> OpenShmClients {
    None
}

/// See the SHM-feature definition above.
#[cfg(not(feature = "transport-shm"))]
pub const fn no_shm_clients() -> OpenShmClients {
    OpenShmClients
}

/// R3065 -- what a node gives every session of its registry: ONE clock and ONE shared-memory
/// reader, so the plane and the faces are a single node however many of them there are.
#[derive(Clone)]
pub struct SessionResources {
    /// The node clock; see [`SharedSession`]'s field.
    pub node_hlc: NodeHlc,
    /// The shared-memory reader's clients; see [`OpenShmClients`].
    pub shm_clients: OpenShmClients,
    /// R3069 -- who runs the callbacks of a delivery the node makes to ITSELF: a put or a get
    /// whose subscribers and queryables are in the same session. The calling ABI chooses,
    /// because the two ABIs promise their C programs different things: zenoh-pico runs a
    /// callback only from its executor ([`LocalDeliveryDrain::DriveTask`]), and zenoh-c runs it
    /// inside the call that caused it ([`LocalDeliveryDrain::Caller`]). It governs the local
    /// plane; a face session's loopback is always `Locality::Remote`, so it has none.
    pub local_delivery: LocalDeliveryDrain,
    /// Whether the liveliness tokens of the node are told to its own liveliness subscribers and
    /// answer its own liveliness gets. Upstream zenoh's session does both. zenoh-pico's does
    /// neither: its history walks the tokens of its peers alone (`vendor/zenoh-pico/src/net/
    /// liveliness.c` @ `_z_keyexpr_intmap_iterator_make(&zn->_remote_tokens)`), so its ABI says
    /// `false`. The tokens are delivered inside the call that declares or retracts one, on the
    /// calling thread, which is the drain the ABI that says `true` has chosen.
    pub liveliness_to_self: bool,
    /// R3073 -- whether the node ends the declarations it replays to a new face with the
    /// `DeclareFinal` of the INITIAL interest (id 0), which is what a zenoh peer's open waits for
    /// before it returns: without it that open runs out `scouting/delay` (500 ms, against about
    /// ten when the other end is a zenoh peer) and says so in its log ("Scouting delay elapsed
    /// before start conditions are met"). The calling ABI chooses, as it does for the drain:
    /// zenoh-c's peer hat sends it to a peer it meets as a north-bound peer
    /// (`wz_session_core::extbound::sends_initial_interest_final`); zenoh-pico's session ends
    /// its push to every peer link it adds as a peer, accepted or opened, the same way, and
    /// sends none in client mode, which that rule already does not either. R3093 -- the pico ABI
    /// says `true` as well; it said `false` on the belief that pico sends only to an accepted
    /// peer, and a zenoh peer that dialled its listener waited out `scouting/delay`.
    pub initial_interest: bool,
    /// How the node's sessions read which reply keys a query accepts, on its gets, its
    /// liveliness snapshots and its queryables' replies alike: the dialect of the API it is opened
    /// through, which the ABI states and no configuration moves.
    pub reply_keys: wz_session_core::reply_acceptance::ReplyKeyDialect,
    /// What the node's local plane holds a key it declares to, as every face of the node does
    /// (`OpenStance::key_gate`, which the calling ABI states).
    pub key_gate: OutboundKeyGate,
    /// R3074 -- whether the node gossips: it tells a face it meets which nodes it knows and
    /// where they are, and dials the nodes it is told of. zenoh's peer does by default, its
    /// config's gossip switch being on, and it is what makes two peers that each reached a third
    /// reach each other when no scouting finds them. `None` for a node that does not, which is
    /// zenoh-pico's ABI (its peers are introduced by scouting alone) and any role that is a
    /// client. A build without the `peer` feature has no such field.
    #[cfg(feature = "peer")]
    pub gossip: Option<GossipSetup>,
    /// The authentication the node's config asks for (`transport/auth/usrpwd/dictionary_file`):
    /// a listener that holds one admits only the peers that hold a user of it. `None` is a node
    /// that authenticates nobody, which every node was until the config's key reached a session.
    pub auth: Option<crate::node_auth::NodeAuth>,
    /// The traffic policy the node's config states (`access_control`, `low_pass_filter`,
    /// `downsampling`). Inert for a node that states none, which is every node until the keys
    /// reached a session.
    pub policy: crate::node_policy::NodePolicy,
    /// The `namespace` the node's config states: every key a session of the node publishes
    /// leaves prefixed with it and every key it receives is relative to it. `None` is a node
    /// whose keys are the wire's, which every node was until the key reached a session.
    /// Its keys are drawn once of the node's source, which each session's ingress hashes the ids
    /// its peer chooses under.
    #[cfg(feature = "routing-namespace")]
    pub namespace: Option<wz_session_core::namespace::Namespace>,
    /// The aggregates of `aggregation/subscribers` and `aggregation/publishers`: every session
    /// of the node declares a subscriber, and asks for a publisher's subscribers, under the first
    /// aggregate that includes its key, once per aggregate and per face, as upstream's session
    /// declares once per aggregate to each face of its runtime
    /// (`zenoh/src/api/session.rs` @ `.aggregated_subscribers`). Each face session keeps its own
    /// count of the entities under an aggregate, so a face that comes up later is declared the
    /// aggregate by the first entity replayed to it. None is a node that declares each entity
    /// as its own key, which every node was until the keys reached a session.
    pub aggregation: DeclarationAggregation,
    /// The policies the node runs under, as its open resolved them: the plane is made under them,
    /// every face session is handed them, and the node's admission of a second link orders zids
    /// by their `link-tie-order`.
    pub session_policy: SessionPolicy,
    /// The session limits the node runs under, as its open resolved them: the observer of the
    /// plane, where the program declares, is held to them. A face's and a group's observers
    /// mirror what the plane admitted and are not held again.
    pub session_limits: SessionLimits,
    /// The key ids every node of the deployment shares and the key-wire form of each face, which
    /// every face session is handed for its link (`shared-key-ids`).
    #[cfg(feature = "shared-key-ids")]
    pub key_ids: KeyIdPlan,
    /// The most gets of each kind the node holds pending at once, as the calling ABI states them
    /// (`OpenStance::pending_gets`): a get past it is refused before it is asked.
    pub pending_gets: crate::pending_gets::PendingGetBounds,
}

/// The key ids a node holds and the key-wire form of each of its faces (`shared-key-ids`): the
/// dictionary, the session's form, the forms stated for the endpoints it dials and listens on,
/// and those endpoints in the order the faces are numbered by.
#[cfg(feature = "shared-key-ids")]
#[derive(Clone, Debug)]
pub struct KeyIdPlan {
    ids: Option<wz_session_core::shared_key_ids::SharedKeyIds>,
    forms: wz_session_core::shared_key_ids::LinkKeyForms,
    connect: Vec<String>,
    listen: Vec<String>,
}

#[cfg(feature = "shared-key-ids")]
impl KeyIdPlan {
    /// The plan of a session opened under `policy`, whose limits are `limits`, and which dials
    /// `connect` and listens on `listen`, from what its open was handed: refused as the forms of
    /// `at_open` are under `policy` (`KeyIdsAtOpen::forms_under`), and when its dictionary has
    /// more entries than the session's `MAX_SHARED_KEY_IDS` admits.
    pub fn new(
        at_open: &wz_session_core::shared_key_ids::KeyIdsAtOpen,
        policy: &SessionPolicy,
        limits: &SessionLimits,
        connect: &[String],
        listen: &[String],
    ) -> Result<Self, wz_session_core::shared_key_ids::KeyIdsRefused> {
        let forms = at_open.forms_under(policy)?;
        // This engine's faces leave the key expressions out of a liveliness Interest only where
        // every peer names keys short by the dictionary.
        if !policy
            .liveliness_interest_keyexprs()
            .admitted(forms.every_link_shared())
        {
            return Err(wz_session_core::shared_key_ids::KeyIdsRefused::KeyexprsOmittedUnshared);
        }
        // This engine tells every face each declaration as it is made.
        if forms.declares_on_use() {
            return Err(wz_session_core::shared_key_ids::KeyIdsRefused::OnUseNotCarried);
        }
        at_open.check_limits(limits)?;
        Ok(Self {
            ids: at_open.ids.clone(),
            forms,
            connect: connect.to_vec(),
            listen: listen.to_vec(),
        })
    }

    /// No dictionary, every face at `session`.
    pub fn none(session: wz_session_core::policy::KeyWireForm) -> Self {
        Self {
            ids: None,
            forms: wz_session_core::shared_key_ids::LinkKeyForms::session_only(session),
            connect: Vec::new(),
            listen: Vec::new(),
        }
    }

    /// The endpoint face `id` was dialled to or taken on, as the config names it: a dialled face
    /// is [`DIAL_FACE_ID`] plus the index of its endpoint, and an accepted one is numbered in its
    /// listener's range ([`LISTENER_FACE_STRIDE`]). `None` for a face the numbering does not
    /// place, which takes the session's form.
    fn endpoint_of(&self, id: u64) -> Option<&str> {
        let endpoint = if id >= DIAL_FACE_ID {
            self.connect.get(usize::try_from(id - DIAL_FACE_ID).ok()?)
        } else {
            self.listen
                .get(usize::try_from(id / LISTENER_FACE_STRIDE).ok()?)
        };
        endpoint.map(String::as_str)
    }

    /// What the link of face `id` knows of the key ids: the dictionary, its own form, and how
    /// many queries it remembers the key form of, the session's `LINK_NOTED_REQUESTS` in
    /// `limits`.
    fn link_keys(
        &self,
        id: u64,
        limits: &SessionLimits,
    ) -> wz_session_core::shared_key_ids::LinkKeys {
        wz_session_core::shared_key_ids::LinkKeys::new(
            self.ids.clone(),
            self.forms.form_of(self.endpoint_of(id)),
            limits.link_noted_requests(),
        )
    }

    /// Whether a face may name a key otherwise than the ABI hands it over.
    fn names_keys_by_link(&self) -> bool {
        self.ids.is_some() || self.forms.departs_from_declared()
    }

    /// The dictionary, when the node holds one.
    fn ids(&self) -> Option<&wz_session_core::shared_key_ids::KeyIds> {
        self.ids.as_deref()
    }
}

/// What a node that gossips is given: the role it gossips as, how it gossips (whom it tells, whom
/// it dials), and where the nodes it learns of are posted to be dialled. The drive role drains
/// the other end of the channel, since dialling is its work and not the registry's.
#[cfg(feature = "peer")]
#[derive(Clone)]
pub struct GossipSetup {
    pub whatami: WhatAmI,
    pub policy: GossipPolicy,
    pub dials: DialIntentSender,
}

impl SessionResources {
    /// No clock, the default reader and the executor's thread for a local delivery, no
    /// initial interest and no gossip, and zenoh's dialect of reply keys and of the outbound key
    /// gate: what a node was before it could be given any of them, under the policies
    /// `session_policy` and the build's session limits.
    pub fn under(session_policy: SessionPolicy) -> Self {
        Self {
            node_hlc: NodeHlc::disabled(),
            shm_clients: no_shm_clients(),
            local_delivery: LocalDeliveryDrain::DriveTask,
            liveliness_to_self: false,
            initial_interest: false,
            reply_keys: wz_session_core::reply_acceptance::ReplyKeyDialect::Zenoh,
            key_gate: OutboundKeyGate::Canon,
            #[cfg(feature = "peer")]
            gossip: None,
            auth: None,
            policy: crate::node_policy::NodePolicy::default(),
            #[cfg(feature = "routing-namespace")]
            namespace: None,
            aggregation: DeclarationAggregation::none(),
            session_policy,
            session_limits: SessionLimits::defaults(),
            #[cfg(feature = "shared-key-ids")]
            key_ids: KeyIdPlan::none(session_policy.key_wire_form()),
            pending_gets: crate::pending_gets::PendingGetBounds::UNBOUNDED,
        }
    }
}

/// Give `session` the node's shared-memory reader when it has one of its own; without one the
/// session keeps the reader of the process every session is built with.
#[cfg(feature = "transport-shm")]
fn install_shm_reader(session: &TokioSession, clients: &OpenShmClients) {
    if let Some(resolver) = shm_resolver_of(clients) {
        session.set_shm_resolver(resolver);
    }
}

/// The reader a node was opened over, made anew for one session to hold; `None` for a node
/// that keeps the default POSIX reader every session is built with.
#[cfg(feature = "transport-shm")]
fn shm_resolver_of(
    clients: &OpenShmClients,
) -> Option<Box<dyn wz_session_core::extshm::ShmResolver + Send + Sync>> {
    match clients {
        Some(ShmReader::Clients(storage)) => Some(Box::new(
            wz_shm_host::shm_reader::ShmReaderResolver::new(Arc::clone(storage)),
        )),
        Some(ShmReader::Host(make)) => Some(make()),
        None => None,
    }
}

/// Without the SHM feature there is no reader to install.
#[cfg(not(feature = "transport-shm"))]
fn install_shm_reader(_session: &TokioSession, _clients: &OpenShmClients) {}

/// The reader a router node's own session reads a descriptor with: the one it was opened over,
/// as each session of a registry reads with its own ([`install_shm_reader`]), and the reader of
/// the process a session is built with when it was opened over none. A node holds no session of
/// its own to keep a default in, so the default is named here.
#[cfg(all(feature = "transport-shm", feature = "router-node"))]
pub(crate) fn node_shm_resolver(
    clients: &OpenShmClients,
) -> Box<dyn wz_session_core::extshm::ShmResolver + Send + Sync> {
    shm_resolver_of(clients)
        .unwrap_or_else(|| Box::new(wz_shm_host::shm_reader::ShmReaderResolver::global()))
}

impl SharedSession {
    /// `zid` is this session's own 16-byte identity — the same one the faces put
    /// on the wire. The local plane takes it so its loopback samples carry the
    /// identity the session actually has, which is what the subscriber
    /// registry's self-echo guard reads.
    /// This session's own zid, right-zero-padded to the wire's 16 bytes
    /// (R311y559).
    ///
    /// The `(zid, eid)` global id every `z_*_id` accessor reports needs the zid
    /// half, and the handles that answer those accessors hold only the shared
    /// registry — not the `SessionState` where the zid was minted. Recorded
    /// here rather than threaded through each handle so the two readers cannot
    /// disagree: `SessionState::zid` and this are the SAME bytes, both taken
    /// from the one choice `open_blocking` makes — a fresh sixteen bytes, or a
    /// configured id zero-padded to sixteen (`drive::ConfiguredZid`).
    pub fn zid(&self) -> [u8; 16] {
        self.zid
    }

    /// [`Self::zid`] as the handshake carries it: one to sixteen bytes, not zero.
    pub fn session_zid(&self) -> SessionZid {
        self.session_zid
    }

    /// The policies the node runs under, as its creator resolved them: what an entry point of an
    /// ABI admits a statement by, and what the node's own machines read, never the build.
    pub fn session_policy(&self) -> &SessionPolicy {
        &self.session_policy
    }

    /// Whether the session's own entities on `plane` count for a write filter and a matching
    /// verdict ([`counts_own`]).
    fn counts_own(&self, plane: FilterPlane) -> bool {
        counts_own(&self.session_policy, plane)
    }

    /// The session limits the node runs under, as its creator resolved them: what the observer
    /// of its plane is held to, never the build.
    pub fn session_limits(&self) -> &SessionLimits {
        &self.session_limits
    }

    /// R311y820 — FALLIBLE, because the params builder it shares with both
    /// drive roles now draws the cookie signing key from OS entropy. The local
    /// plane never handshakes, so this key never reaches a wire cookie — but it
    /// takes the same path anyway rather than keeping a literal here with an
    /// "it is inert" note, because that note is exactly the shape that let the
    /// literal survive at four sites until R311y820 counted them.
    ///
    /// The node runs under `session_policy`, the snapshot its creator resolved.
    pub fn new(
        clock: TokioTime,
        zid: SessionZid,
        session_policy: SessionPolicy,
    ) -> Result<Self, PlaneRefused> {
        Self::new_with_resources(clock, zid, SessionResources::under(session_policy))
    }

    /// [`Self::new`] for a node that holds the clock `node_hlc` (R3064): the plane and every face
    /// session made later carry a clone of it. `new` is the node that holds none, which is what
    /// every session was until the C ABI read its `timestamping` config.
    pub fn new_with_node_clock(
        clock: TokioTime,
        zid: SessionZid,
        node_hlc: NodeHlc,
        session_policy: SessionPolicy,
    ) -> Result<Self, PlaneRefused> {
        Self::new_with_resources(
            clock,
            zid,
            SessionResources {
                node_hlc,
                ..SessionResources::under(session_policy)
            },
        )
    }

    /// [`Self::new`] for a node with the `resources` it was opened over (R3065): the plane and
    /// every face session made later are given the clock and the shared-memory reader in them, so
    /// the node is ONE node, however many sessions it grows.
    pub fn new_with_resources(
        clock: TokioTime,
        zid: SessionZid,
        resources: SessionResources,
    ) -> Result<Self, PlaneRefused> {
        let SessionResources {
            node_hlc,
            shm_clients,
            local_delivery,
            #[cfg(feature = "liveliness")]
            liveliness_to_self,
            // A build without the liveliness plane has no token of its own to tell.
            #[cfg(not(feature = "liveliness"))]
                liveliness_to_self: _,
            initial_interest,
            reply_keys,
            key_gate,
            #[cfg(feature = "peer")]
            gossip,
            auth,
            policy,
            #[cfg(feature = "routing-namespace")]
            namespace,
            aggregation,
            session_policy,
            session_limits,
            #[cfg(feature = "shared-key-ids")]
            key_ids,
            #[cfg(any(feature = "query", feature = "liveliness-get"))]
            pending_gets,
            // A build that asks no get holds none pending.
            #[cfg(not(any(feature = "query", feature = "liveliness-get")))]
                pending_gets: _,
        } = resources;
        // Built over the node's own wire zid, before `zid` is moved into the plane's params.
        // A zid the graph cannot hold (empty or all zero) leaves the node not gossiping rather
        // than failing the open: the session's own zid is random and never is one.
        #[cfg(feature = "gossip")]
        let gossip = gossip
            .and_then(|setup| {
                GossipPlane::with_policy(&zid, setup.whatami, setup.policy, setup.dials)
            })
            .map(Arc::new);
        // Without the feature a setup cannot be made (its policy has no value), so there is
        // nothing to build and nothing to keep.
        #[cfg(all(feature = "peer", not(feature = "gossip")))]
        let _: Option<GossipSetup> = gossip;
        let driver: Arc<dyn BoxedLinkDriver + Send + Sync> = Arc::new(InertLinkDriver);
        // `WhatAmI::Peer`: the plane never handshakes, so the role is inert on
        // the wire, and Peer is what a session that both publishes and answers
        // queries is. The params otherwise come from the one builder both drive
        // roles use, so the plane cannot drift from them.
        let zid_bytes = zid.to_padded();
        // The plane's driver is inert and queues nothing onto a link, so no
        // transmit model reaches it; zenoh's queue is passed as the neutral
        // value rather than the calling ABI's. The policies are the node's.
        let params = crate::drive::init_params(
            wz_runtime_tokio::session_glue::WhatAmI::Peer,
            zid,
            crate::drive::LinkConf {
                tx: crate::drive::LinkTx {
                    queue: wz_runtime_tokio::session_glue::TxQueueConf::of_snapshot(
                        &session_policy,
                        &session_limits,
                    ),
                    batch_size: crate::drive::DEFAULT_BATCH_SIZE,
                    lease_ms: crate::drive::DEFAULT_LEASE_MS,
                    keep_alive: wz_runtime_tokio::session_glue::KeepAliveConf::default(),
                    sn_resolution: session_policy.sn_resolution(),
                },
                rx: wz_runtime_tokio::session_glue::LinkRxConf::default(),
                accept: wz_runtime_tokio::accept_bounds::AcceptBounds::default(),
                policy: session_policy,
                limits: session_limits,
                key_gate,
            },
        )?;
        let actions = new_session_actions(driver, params, clock)?;
        // Nothing establishes the plane, whose link no handshake runs over: its sends (the
        // declarations of its own registrations) are let through from the start.
        actions.open_without_handshake();
        // The plane numbers what it declares and asks from the node's space, as every face does.
        let node_ids = Arc::new(NodeIds::new());
        actions.share_node_ids(node_ids.clone());
        // The node's one application half, held to the node's limits where it is made; the plane
        // registers what the program declares in it and drains its one queue.
        // It numbers its subscribers and queryables from that space too, so every id the node hands
        // the program is one it holds once.
        let half =
            wz_runtime_tokio::observer::shared_half_limited(&session_limits, node_ids.clone());
        let observer = Arc::new(WzMutex::new(ApplicationLayerObserver::sharing(
            half.lock(),
            &session_limits,
        )));
        // R2932 — the plane's wake is handed to the plane itself, so a loopback
        // publish this file does not make (a group's keep-alive beacon, on its
        // own task) still wakes `drive_local_plane`. The explicit notifies after
        // this file's own publishes stay: they are the same permit, and
        // `notify_one` stores at most one.
        let local_wake = Arc::new(Notify::new());
        let local = TokioSession::new(actions, observer, Arc::new(clock))
            .over_shared_half(&half)
            .with_node_clock(node_hlc.clone())
            .with_local_delivery_drain(local_delivery)
            .with_reply_keys(reply_keys)
            .with_local_stage_wake(Arc::clone(&local_wake));
        // What any face's link declares is registered in the one half, whose spans the node opens
        // once; a face over it opens none.
        half.open_routing_spans(&local.zid());
        // R3065 -- a node opened over a client storage reads what its OWN peers send through it,
        // the plane included (a local get answered by a peer's queryable is read here).
        install_shm_reader(&local, &shm_clients);
        // The plane's link is inert, so what it declares under an aggregate reaches nobody; it is
        // given the aggregates all the same, so that every session of the node is one participant
        // that declares alike.
        local.set_declaration_aggregation(aggregation.clone());
        // R2580 — the plane's face-shaped entry. Its `session` is a CLONE of
        // the field above rather than a move: the two name one session, and the
        // field stays where it is because `local_session` / `drive_local_plane`
        // reach it OUTSIDE the registry lock, which is a locking discipline this
        // repair had no business changing.
        // Struct-update rather than `default()` then assign: clippy's
        // `field_reassign_with_default` refuses the latter, and gate 6 is where
        // it surfaced — `cargo check` and `cargo test` both passed, because
        // neither runs clippy.
        let inner = Inner {
            local_face: Some(FaceEntry {
                session: local.clone(),
                subs: BTreeMap::new(),
                #[cfg(feature = "queryable")]
                qbls: BTreeMap::new(),
                #[cfg(feature = "liveliness")]
                tokens: BTreeMap::new(),
                #[cfg(feature = "liveliness")]
                live_subs: BTreeMap::new(),
                matches: BTreeMap::new(),
                // The plane asks nobody: a write filter counts what PEERS
                // declare, and the plane's link is inert.
                filters: BTreeMap::new(),
                // A declaration watch hears peers, and the plane is no link to one.
                #[cfg(any(
                    feature = "remote-declaration-watch",
                    feature = "declarations-synced-event"
                ))]
                decl_watches: BTreeMap::new(),
                #[cfg(feature = "group")]
                groups: BTreeMap::new(),
                // The plane's re-arm signal is `local_wake`, held beside the
                // session for the same outside-the-lock reason; this one is
                // never notified.
                revised: Arc::new(Notify::new()),
                // The plane is no link to anyone.
                peer_zid: None,
                dialled: false,
            }),
            node_ids: node_ids.clone(),
            ..Default::default()
        };
        Ok(Self {
            zid: zid_bytes,
            session_zid: zid,
            session_policy,
            session_limits,
            #[cfg(feature = "peer")]
            links: Arc::new(wz_runtime_tokio::link_registry::LinkRegistry::with_order(
                &zid_bytes,
                session_policy.link_tie_order(),
                wz_session_core::link_admission::admitted_links(&session_limits),
            )),
            inner: StdMutex::new(inner),
            deliveries: Deliveries::new(),
            clock,
            local,
            local_wake,
            node_hlc,
            node_ids,
            half,
            shm_clients,
            #[cfg(feature = "shared-key-ids")]
            key_ids,
            #[cfg(feature = "liveliness")]
            liveliness_to_self,
            initial_interest,
            reply_keys,
            #[cfg(feature = "gossip")]
            gossip,
            auth,
            #[cfg(feature = "routing-namespace")]
            namespace,
            policy,
            aggregation,
            closed: Arc::new(std::sync::atomic::AtomicBool::new(false)),
            face_record: Arc::new(wz_capi_port::face_record::FaceRecord::new()),
            #[cfg(feature = "queryable")]
            kept_queries: Arc::new(wz_session_core::held_slab::HeldSlab::new()),
            live_gets: Arc::default(),
            #[cfg(feature = "query")]
            pending_queries: crate::pending_gets::PendingGets::new(pending_gets.queries),
            #[cfg(feature = "liveliness-get")]
            pending_liveliness_gets: crate::pending_gets::PendingGets::new(
                pending_gets.liveliness_gets,
            ),
            #[cfg(feature = "advanced")]
            tickers: StdMutex::new(BTreeMap::new()),
            #[cfg(feature = "advanced")]
            next_ticker_id: std::sync::atomic::AtomicU64::new(1),
        })
    }

    /// The closed latch the drive loop stops on (see the `closed` field): the drive takes this
    /// `Arc` rather than making its own, so the two can never disagree.
    pub fn closed_latch(&self) -> Arc<std::sync::atomic::AtomicBool> {
        self.closed.clone()
    }

    /// Whether the session this node belongs to has been closed (pico's session check).
    pub fn is_closed(&self) -> bool {
        self.closed.load(std::sync::atomic::Ordering::SeqCst)
    }

    /// The authentication the node holds, for the sessions it dials and accepts.
    pub fn node_auth(&self) -> Option<&crate::node_auth::NodeAuth> {
        self.auth.as_ref()
    }

    /// The namespace the node's keys are prefixed with, for the sessions it dials and accepts.
    #[cfg(feature = "routing-namespace")]
    pub fn node_namespace(&self) -> Option<&wz_session_core::namespace::Namespace> {
        self.namespace.as_ref()
    }

    /// Whether a face of this node may name a key otherwise than the ABI hands it over: the node
    /// holds key ids every node of the deployment shares, or a key-wire form other than
    /// `declared` is the session's or an endpoint's (`shared-key-ids`).
    #[cfg(feature = "shared-key-ids")]
    pub fn names_keys_by_link(&self) -> bool {
        self.key_ids.names_keys_by_link()
    }

    /// Whether this node states a traffic policy. Read on the data path, so it is a pointer test.
    pub fn has_policy(&self) -> bool {
        !self.policy.is_inert()
    }

    /// The node's INGRESS answer for one record face `id`'s receive read, by its facts: handed,
    /// handed with the QoS a rule gives it, or handed nowhere, before any subscriber, queryable or
    /// reply sink sees it. The receive's one walk asks it of every record of a frame and of a
    /// fragment chain that completes alike, and only of a node that states a policy
    /// ([`Self::has_policy`]). A face the registry no longer holds has its record handed.
    pub fn admit_record(
        &self,
        id: u64,
        facts: &wz_session_core::judged::JudgedFacts<'_>,
    ) -> wz_session_core::driver_loop::Admission {
        // Cloned out of the lock first: the verdict resolves the message's key through the face's
        // own alias table, under the observer lock, and the registry's must not be held across it.
        let session = self.lock().faces.get(&id).map(|face| face.session.clone());
        match session {
            Some(session) => self.admit_on(&session, facts),
            None => wz_session_core::driver_loop::Admission::Deliver,
        }
    }

    /// The node's INGRESS answer for one record the receive of the face whose session the caller
    /// holds read, by its facts: handed, handed with the QoS a rule gives it, or handed nowhere.
    /// Asked only of a node that states a policy (`FaceHandle::judges`).
    fn admit_on(
        &self,
        session: &TokioSession,
        facts: &wz_session_core::judged::JudgedFacts<'_>,
    ) -> wz_session_core::driver_loop::Admission {
        #[cfg(feature = "interceptors")]
        {
            session.admit_ingress_facts(facts)
        }
        #[cfg(not(feature = "interceptors"))]
        {
            let _ = (session, facts);
            wz_session_core::driver_loop::Admission::Deliver
        }
    }

    /// The next timestamp off this node's clock, or `None` when the node holds none (its role does
    /// not stamp, or the build has no clock): upstream's `runtime.hlc()` followed by
    /// `new_timestamp`, for a caller that reads the clock for itself. No stamping policy applies
    /// to it, as none applies to upstream's clock; the publications this node stamps take theirs
    /// from [`NodeHlc::stamp`]. Strictly increasing from one call to the next.
    pub fn node_timestamp(&self) -> Option<wz_session_core::sample::TimestampHint> {
        self.node_hlc.clock_stamp()
    }

    /// This node's clock itself, for a host that lends it as upstream's runtime lends its
    /// `Option<Arc<HLC>>`: the one every session and face of the node stamps with, never a copy.
    pub fn node_hlc(&self) -> &NodeHlc {
        &self.node_hlc
    }

    /// Record where this node's listeners can be reached: the locators they actually got, without
    /// the loopback ones, as upstream's `get_locators_noloopback` lists them. Replaces the list,
    /// so a caller that adds a listener passes all of them.
    pub fn set_listen_locators(&self, locators: Vec<String>) {
        self.lock().listen_locators = locators;
    }

    /// The locators [`Self::set_listen_locators`] was given: none for a node that listens on
    /// nothing, or whose listeners have not bound yet.
    pub fn listen_locators(&self) -> Vec<String> {
        let guard = self.lock();
        let mut locators = guard.listen_locators.clone();
        locators.extend(guard.group_locators.values().cloned());
        locators
    }

    /// Record the locator group face `id` is bound to, which lists beside the listeners'.
    /// Ended with the face ([`Self::mcast_face_down`]).
    #[cfg(feature = "multicast-transport")]
    pub fn set_group_locator(&self, id: u64, locator: String) {
        self.lock().group_locators.insert(id, locator);
    }

    /// Where this node can be reached, for the entries gossip sends about it: the locators of
    /// its listener, as a neighbour would dial them. Called once the listener is bound and
    /// before the first face comes up, so the first list a neighbour is sent carries them. A
    /// node that does not gossip ignores it.
    pub fn set_gossip_locators(&self, locators: Vec<String>) {
        #[cfg(feature = "gossip")]
        if let Some(gossip) = &self.gossip {
            gossip.set_self_locators(locators);
        }
        #[cfg(not(feature = "gossip"))]
        let _ = locators;
    }

    /// The graph of each region this node's admin space answers a `linkstate` query for, as text,
    /// by the region's name: a node that gossips holds one, its `north` region. A node that does
    /// not gossip holds none.
    pub fn linkstate_regions(&self) -> Vec<(String, String)> {
        #[cfg(feature = "gossip")]
        if let Some(gossip) = &self.gossip {
            return vec![("north".to_owned(), gossip.graph_text())];
        }
        Vec::new()
    }

    /// Send what the gossip plane answered, each message on the face it names. `new_face` is
    /// the face a caller holds the registry lock for and has not inserted yet, with its actions;
    /// every other face is looked up in `faces`.
    #[cfg(feature = "gossip")]
    fn send_gossip(
        faces: &BTreeMap<u64, FaceEntry>,
        new_face: Option<(u64, &Arc<SessionLinkActions>)>,
        outbound: Vec<Outbound>,
    ) {
        for out in outbound {
            let actions = match new_face {
                Some((id, actions)) if id == out.face => Some(actions),
                _ => faces.get(&out.face).map(|face| face.session.actions()),
            };
            // Best-effort per face, as every replay in `face_up`: a face that is ending drops
            // it, and the next list it would have carried supersedes it.
            if let Some(actions) = actions {
                let _ = actions.send_network_message(out.into_message(), true, false);
            }
        }
    }

    /// The registry's decision about the link `id` (see [`Self::face_up`]), taken under its
    /// lock, which is returned held: `None` when the face is refused. A held link that the new
    /// one replaces is closed and removed first, outside the lock, and the decision read again.
    fn admit_under_lock(
        &self,
        id: u64,
        peer_zid: Option<&[u8]>,
        dialled: bool,
    ) -> Option<InnerGuard<'_>> {
        // Decided under the lock that inserts the face, so two faces that come up
        // together cannot both pass: the one that takes the lock second sees the
        // first.
        let mut guard = self.lock();
        loop {
            let verdict = admission_of(
                self.session_policy.link_tie_order(),
                &self.zid,
                guard
                    .faces
                    .iter()
                    .map(|(held, face)| (*held, face.peer_zid.as_deref(), face.dialled)),
                id,
                peer_zid,
                dialled,
            );
            match verdict {
                Admission::Admit => return Some(guard),
                Admission::Refuse => return None,
                Admission::Replace(held_id) => {
                    // The held link is the one to close: it is told why, the way zenoh tells a
                    // link refused for the node it already holds, and its face leaves the
                    // registry, with the events and the replay state that go with it, before
                    // this one is admitted. Both happen OUTSIDE the lock, which a close and a
                    // face's departure take again. The decision is read again after, because the
                    // registry may have changed while the lock was open.
                    let held = guard
                        .faces
                        .get(&held_id)
                        .map(|face| face.session.actions().clone());
                    drop(guard);
                    if let Some(held) = held {
                        held.send_close_with_reason(
                            wz_session_core::close_reason::CloseReason::MaxLinks,
                        );
                    }
                    self.face_down(held_id);
                    guard = self.lock();
                }
            }
        }
    }

    /// Wait until each of `told` has answered a question asked on its link after the
    /// announcement of a new link: the barrier of [`Self::face_up_after_links_told`].
    ///
    /// The question is a liveliness get for a key nobody holds
    /// ([`wz_session_core::wz_root::LINK_BARRIER_KEY`]), which every node, `zenohd` included,
    /// answers with its final alone; the final comes after the announcement because
    /// the link is a FIFO. A face that does not answer within [`LINK_BARRIER_TIMEOUT_MS`] is
    /// not waited for, and neither is one that ends while it is asked: the replay goes ahead as
    /// it did before the barrier.
    #[cfg(all(feature = "gossip", feature = "liveliness-get"))]
    async fn await_links_told(told: Vec<(TokioSession, Arc<Notify>)>) {
        if told.is_empty() {
            return;
        }
        let (done, mut answers) = tokio::sync::mpsc::unbounded_channel::<()>();
        let opts = crate::runtime::session::LivelinessGetOptions::default()
            .with_timeout_ms(LINK_BARRIER_TIMEOUT_MS);
        let mut asked = Vec::new();
        for (session, revised) in told {
            let answered = done.clone();
            let got = session.liveliness_get(
                wz_session_core::wz_root::LINK_BARRIER_KEY,
                opts,
                |_view: &ReplyRef<'_>| {},
                move |_id| {
                    let _ = answered.send(());
                },
            );
            if let Ok(interest_id) = got {
                asked.push((session, interest_id));
                // The face's drive loop arms the deadline just registered.
                revised.notify_one();
            }
        }
        drop(done);
        let mut waiting = asked.len();
        // On the faces' clock, which is the session's and the one the gets' deadlines are of.
        let Some(clock) = asked.first().map(|(session, _)| **session.clock()) else {
            return;
        };
        let _ = wz_runtime_tokio::runtime_impl::timeout_on(
            &clock,
            LINK_BARRIER_TIMEOUT_MS.into(),
            async {
                while waiting > 0 && answers.recv().await.is_some() {
                    waiting -= 1;
                }
            },
        )
        .await;
        for (session, interest_id) in asked {
            session.cancel_pending_liveliness_get(interest_id);
        }
    }

    /// The local plane's session. A get's and a publish's local legs are issued on
    /// it inside this file ([`Self::fan_query`], the publish fan-out); the ABIs
    /// reach it for what else is session-scope (a held query, the clock).
    pub fn local_session(&self) -> &TokioSession {
        &self.local
    }

    /// A leg this registry calls over the port's one `callback` of a get, each call a delivery of
    /// this session: the leg holds a count of the callback, which the registry counts its legs
    /// by, as each face asks its own query; the get's callback goes with the last count.
    pub fn face_leg<C: LegCallback>(&self, callback: &Arc<C>) -> ReplyCallback {
        let deliveries = self.deliveries;
        let callback = Arc::clone(callback);
        Box::new(move |reply: &ReplyRef<'_>| deliveries.within(|| callback.hand(reply)))
    }

    /// The mark of this session's deliveries, which each callback it mints enters.
    pub(crate) fn deliveries(&self) -> Deliveries {
        self.deliveries
    }

    /// End every get the session asked for itself that still stands, a get a query the program
    /// keeps holds open among them, so its end is handed out now and once, then return once no
    /// call or end of one runs on another thread past the close, as the cooperative engine's close
    /// ends its gets and joins their calls; the join at once inside a callback of this session,
    /// where the call waited for could be the caller's own.
    pub(crate) fn end_live_gets(&self) {
        #[cfg(any(feature = "query", feature = "liveliness-get"))]
        self.live_gets.end_all();
        if !wz_capi_port::EngineDeliveries::delivers_here(&self.deliveries) {
            self.live_gets.join();
        }
    }

    /// Wake the local plane's drain. Call after staging anything on it.
    pub fn wake_local_plane(&self) {
        self.local_wake.notify_one();
    }

    /// Run the local plane's staged fires, returning how many ran.
    ///
    /// Public because it is both the drive loop's step and the only way a test
    /// without a drive thread can observe a delivery: `publish` returns the
    /// number of subscribers MATCHED, which is a different claim from the
    /// callback having run (R311y555's lesson, one level down).
    pub fn drain_local_plane(&self) -> usize {
        self.local.drain_deferred_fires()
    }

    /// The drive roles' `select!` arm for the local plane: drain, then sleep on
    /// the wake. Never returns.
    ///
    /// Draining BEFORE the first await is deliberate — a `z_put` that lands
    /// between `z_open` returning and this arm being first polled has already
    /// staged, and its `notify_one` permit is stored either way, so neither
    /// order can lose a delivery; draining first makes the very first poll
    /// deliver instead of waiting for a second event.
    ///
    /// ## Queries that wait on the local plane
    ///
    /// A get whose leg is the local plane waits on it for as long as the queryable holds the
    /// query it was handed, and a queryable may hold one past the call that delivered it (the
    /// Rust API's does). Such a get ends at its deadline like any other, with the timeout reply
    /// and then its final, and the faces are not there to say when: this arm sweeps the plane's
    /// own pending table and sleeps until the earliest deadline in it, as a face's drive does for
    /// its own. A plane with no get pending has no deadline, and sleeps on the wake alone.
    pub async fn drive_local_plane(&self) {
        loop {
            self.drain_local_plane();
            #[cfg(feature = "query")]
            {
                if self.local.sweep_expired_queries_staged() > 0 {
                    self.drain_local_plane();
                }
                if let Some(due) = self.local.next_reply_deadline_ms() {
                    use wz_runtime_core::TimeSource as _;
                    let clock = self.local.clock();
                    let wait = due.saturating_sub(clock.now_monotonic_ms());
                    // The wake or the deadline, whichever comes first, on the clock the deadline
                    // is of; a wake that is not the deadline sweeps nothing and sleeps again.
                    let _ = wz_runtime_tokio::runtime_impl::timeout_on(
                        &**clock,
                        wait,
                        self.local_wake.notified(),
                    )
                    .await;
                    continue;
                }
            }
            self.local_wake.notified().await;
        }
    }

    /// The entity id of an entry the registry records from here on, and each declaration it names
    /// ([`declarations_named`]) held in the session's one count of a declaration's holders, as
    /// zenoh-pico counts its resource's `_refcount`: the key the entry was declared on holds none
    /// of its own. One no longer declared takes none, and the one whose hold the ABI hands
    /// (`handed`, [`declaration_handed`]) takes none either: the entry keeps that hold as its own.
    /// Refused, taking nothing and leaving a handed hold with the ABI, when a declaration it would
    /// take a hold of has as many holders as its count holds (`KeyHoldsFull`, as zenoh-pico refuses
    /// the copy of the key its entity keeps), and when every entity id was handed out
    /// (`NoEntityId`). The rows held, for the entry to keep.
    ///
    /// A caller answers a refusal with `?`: the lock it holds is a local of its body and goes
    /// first, and the key and sink it was handed, its parameters, go after it, so what they keep
    /// may re-enter the session as it drops.
    fn admit_entry(
        guard: &mut Inner,
        named: [KeyexprRef; 2],
        handed: KeyexprRef,
    ) -> Result<(EntityId, [Option<KeyexprHandle>; 2]), wz_capi_port::Refusal> {
        let rows = Self::rows_named(guard, named, handed)?;
        let id = guard
            .take_entity_id()
            .ok_or(wz_capi_port::Refusal::NoEntityId)?;
        Ok((id, rows.held(guard)))
    }

    /// [`Self::admit_entry`] of an entry whose id is the one its row in the node's half is given
    /// where it is registered (a subscriber's, a queryable's, which the half numbers from the
    /// node's count): the declarations it names held and refused as `admit_entry` holds and
    /// refuses them, and no id taken here. The rows held, for the entry to keep, or to let go of
    /// ([`Self::release_named`]) when its row is refused.
    fn hold_entry(
        guard: &mut Inner,
        named: [KeyexprRef; 2],
        handed: KeyexprRef,
    ) -> Result<[Option<KeyexprHandle>; 2], wz_capi_port::Refusal> {
        Ok(Self::rows_named(guard, named, handed)?.held(guard))
    }

    /// The rows of the declarations an entry names, none of them held yet: refused as
    /// `KeyHoldsFull` when one it would take a hold of has as many holders as its count holds.
    fn rows_named(
        guard: &Inner,
        named: [KeyexprRef; 2],
        handed: KeyexprRef,
    ) -> Result<NamedRows, wz_capi_port::Refusal> {
        let rows = named.map(|declared| guard.tables.keyexpr_at(declared));
        let handed = guard.tables.keyexpr_at(handed);
        // Every count is read before any is taken, so a refusal has no hold to give back.
        if rows
            .into_iter()
            .flatten()
            .filter(|&row| Some(row) != handed)
            .any(|row| {
                guard
                    .tables
                    .keyexpr(row)
                    .is_some_and(|row| row.holds() == KeyexprHolds::MAX)
            })
        {
            return Err(wz_capi_port::Refusal::KeyHoldsFull);
        }
        Ok(NamedRows { rows, handed })
    }

    /// Let go of what an entry taken out of the registry held ([`Self::admit_entry`]), after its
    /// own retraction went, by the rows it held: a row retracted whatever held it is gone, and a
    /// declaration that took its id since is another row, which this does not touch. With no lock
    /// held on the way in, since the last hold of a declaration retracts it, which takes the lock.
    fn release_named(&self, held: [Option<KeyexprHandle>; 2]) {
        for handle in held.into_iter().flatten() {
            self.release_keyexpr(handle);
        }
    }

    /// The registry lock, poison-tolerant. A C callback that panics is caught
    /// at the FFI boundary (`crate::ffi`), so poisoning should not happen; if
    /// it somehow does, the registry is still structurally sound (a panic
    /// cannot leave a `BTreeMap` torn), and refusing to serve the session
    /// afterwards would be a worse failure than continuing.
    ///
    /// The thread marks the hold before it takes it, as the cooperative engine marks its own
    /// (`wz_platform::sync::SessionHeld`): a take on the thread that holds the lock already (a
    /// drop made under it that reaches the session again) fails a debug build there instead of
    /// waiting on itself.
    ///
    /// It counts the hold for the faces' and the groups' sends too (`send_deferral::RegistryHold`):
    /// a send made under the lock is queued on its face or group, and the thread writes it once it
    /// has let go of the lock.
    fn lock(&self) -> InnerGuard<'_> {
        let sends = send_deferral::RegistryHold::enter();
        let held = wz_platform::sync::SessionHeld::enter(core::ptr::from_ref(&self.inner).cast());
        InnerGuard {
            guard: self
                .inner
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner()),
            _held: held,
            _sends: sends,
        }
    }

    /// A face reached Established: build its session and replay the whole
    /// declaration SSOT — subscriptions AND queryables — onto it (pico's
    /// push-declarations-to-the-new-peer, `accept.c:148-149`).
    ///
    /// R3067 -- `false` when the face is NOT admitted: the node it links to is
    /// already held by another face, and nothing is declared to it. A session
    /// that both dials and listens meets the same peer twice whenever the two
    /// dial each other, and two faces to one node would deliver every sample
    /// twice (measured: 30 duplicates over a six-second window between two wz
    /// peers that each listen on and connect to the other, where the real
    /// library keeps one transport and delivers each sample once). Zenoh's
    /// transport manager keeps one transport per zid and adds a further link to
    /// it only while `max_links` allows, which is 1
    /// (`io/zenoh-transport/src/unicast/manager.rs` @
    /// `init_existing_transport_unicast`); the face that came second is the
    /// refused link, and the caller closes it.
    ///
    /// `dialled` says whether this session dialled the link (the dial role) or took it off its
    /// port. Two links to one node that went the same way keep the first up, as above. Two that
    /// went opposite ways are two nodes that dialled each other at the same moment, which "the
    /// first up" decides differently at the two ends (each keeps the link that completed first on
    /// its side, and each closes the one the other kept): the rule then reads the two zids,
    /// which both ends read alike, and keeps the link the lower zid dialled
    /// ([`wz_session_core::link_admission`]). When that is the NEW link, the held face is closed
    /// (`MaxLinks`, the reason zenoh gives) and removed, and the new one takes its place.
    ///
    /// This is the form for a caller that cannot wait (the accept loop's `admit` is not async).
    /// A caller that can wait uses [`Self::face_up_after_links_told`], which holds the replay
    /// back until the faces told of the new link have processed the announcement.
    pub fn face_up(&self, id: u64, actions: &Arc<SessionLinkActions>, dialled: bool) -> bool {
        match self.face_up_announced(id, actions, dialled) {
            Some(announced) => self.face_up_replayed(id, announced.watched),
            None => false,
        }
    }

    /// [`Self::face_up`] for a caller that can wait: the declarations this node replays over
    /// the new link are not sent until the faces told of the link have PROCESSED what they were
    /// told (the barrier `await_links_told` states).
    ///
    /// Two gateways of a region that hold different sets of a peer's links for the time one
    /// tells the other both read themselves the primary, and a sample is carried twice. The peer
    /// is the one that creates that time: its declaration over the new link reaches the second
    /// gateway while its announcement of the link, sent over the link it already had, is still on
    /// its way to the first (measured on upstream's regions test, scenario 7: held back by a
    /// fixed 100 ms the scenario fails 0 of 600 runs, against about 1.4 percent without). Nothing
    /// in the protocol orders two links, and upstream has the same window; a link is a FIFO,
    /// though, so a request sent after the announcement on the same link is answered only after
    /// the announcement was handled, and the answer is the barrier.
    ///
    /// The wait is an `await`, not a blocked thread: the answers are read by the other faces'
    /// drives, which under `FaceDrive::Serial` are tasks of this very thread. The registry is
    /// unlocked for it, because those drives take the lock. The face is held by the registry
    /// meanwhile and owed nothing yet: what the other faces say of it (gossip) must find it, and
    /// measured without that, the sends to a face the registry did not hold were dropped and
    /// the scenario failed 10 percent of runs.
    pub async fn face_up_after_links_told(
        &self,
        id: u64,
        actions: &Arc<SessionLinkActions>,
        dialled: bool,
    ) -> bool {
        let Some(announced) = self.face_up_announced(id, actions, dialled) else {
            return false;
        };
        let watched = announced.watched;
        #[cfg(all(feature = "gossip", feature = "liveliness-get"))]
        Self::await_links_told(announced.told).await;
        self.face_up_replayed(id, watched)
    }

    /// The first half of [`Self::face_up`]: the admission, and the gossip that tells the other
    /// faces of the new link and the new face of every node this one knows. The registry holds
    /// the face when this returns, with nothing declared on it, and is not locked.
    fn face_up_announced(
        &self,
        id: u64,
        actions: &Arc<SessionLinkActions>,
        dialled: bool,
    ) -> Option<LinkAnnounced> {
        // The face is opened over the node's half, which holds what the program declared and
        // keeps the limits the node was made with; the tables of the face's own (what its peer
        // declares, what it asks) are held to the build's.
        let observer = Arc::new(WzMutex::new(ApplicationLayerObserver::sharing(
            self.half.lock(),
            &SessionLimits::defaults(),
        )));
        // Before the face's session exists, so nothing it declares or asks is numbered by the
        // link's own counters.
        actions.share_node_ids(self.node_ids.clone());
        // R311y554 — THE hand-off that makes `allowed_destination` honourable.
        //
        // A FACE session's drain is `DriveTask` for both ABIs, and it is a
        // face's own premise: what arrives from this peer, and what a C thread
        // stages on this face (a get's wire leg, a declaration's replay), runs on
        // the drive task, where the face's reply sweep and its deadline wake
        // live. (A face's loopback is `Locality::Remote`, so it has no
        // same-session delivery of its own; that goes through the local plane,
        // whose drain the calling ABI chooses, [`SessionResources::local_delivery`].)
        //
        // R311y554 — this is the hand-off that made `allowed_destination`
        // honourable. Before it a local delivery was REFUSED (`Locality::Remote`
        // pinned in `put_options` / `queryable_options`), because
        // `Session::publish` drains the fires it stages on whatever thread called
        // it, which then ran a callback on the C thread while the drive thread
        // ran the same C context for another face. `DriveTask` moves the drain
        // instead of forbidding the delivery: the C thread stages and returns,
        // [`Self::next_reply_deadline_ms`] reports the face due NOW, its
        // `deadline_revised` wake gets the loop back, and [`Self::dispatch`]
        // drains. zenoh-pico still wants that for the plane; zenoh-c, whose
        // callbacks run on the calling thread, does not (R3069).
        let session = TokioSession::new(actions.clone(), observer, Arc::new(self.clock))
            .over_shared_half(&self.half)
            .with_node_clock(self.node_hlc.clone())
            .with_local_delivery_drain(LocalDeliveryDrain::DriveTask)
            .with_reply_keys(self.reply_keys);
        // The link the face's peer is heard through and told to, which each row's links are
        // judged against: the slot the restrictions of this node name the face by.
        session.set_face_link(FaceLink::of(link_slot_of_face(id)));
        // The key ids every node shares and the form stated for the endpoint of this face, before
        // the face carries anything: what its peer names by an id of the dictionary is read, and
        // what is sent over it names its keys in that form.
        #[cfg(feature = "shared-key-ids")]
        session.install_link_keys(self.key_ids.link_keys(id, &self.session_limits));
        // The node's traffic policy is installed on the face's session, both flows, before the
        // face carries anything: every record its receive reads is judged by it.
        #[cfg(feature = "interceptors")]
        self.policy.install_on(&session);
        // R3065 -- the face reads what its peer sends through the node's own clients.
        install_shm_reader(&session, &self.shm_clients);
        // Before the replay below declares anything on the face: the entities it replays are
        // declared to the peer under the node's aggregates, one declaration per aggregate.
        session.set_declaration_aggregation(self.aggregation.clone());
        // Before the registry sends the face anything under its lock (the gossip below, the replay
        // and every declaration after): such a send is queued on the face in the order the
        // registry decides it, and written once the lock is let go (`send_deferral`).
        send_deferral::defer_under_the_registry(actions);

        let peer_zid = actions.peer_zid();
        let mut guard = self.admit_under_lock(id, peer_zid.as_deref(), dialled)?;
        wz_runtime_tokio::route_trace(format_args!(
            "peer {} admits face {id}: remote {} dialled={dialled}",
            zid_text(&self.zid),
            peer_zid.as_deref().map_or_else(|| "?".into(), zid_text),
        ));
        // The faces that are told of the new link, which the barrier of
        // [`Self::face_up_after_links_told`] asks.
        #[cfg_attr(
            not(all(feature = "gossip", feature = "liveliness-get")),
            allow(unused_mut)
        )]
        let mut told: Vec<(TokioSession, Arc<Notify>)> = Vec::new();
        // R3074 -- gossip: the new face is told every node this one knows and where each can be
        // reached, and the faces that hear of a new link are told this one is up. Sent from
        // here, with the face's identity read off its handshake (this runs past a completed
        // one), so a face that was refused above is never announced. The plane takes its own
        // lock for the decision and returns, so what is sent here is decided under this lock only,
        // and queued on each face it goes to, ahead of the replay (`send_deferral`).
        //
        // BEFORE the first declaration the face is owed, and that order is the point. A
        // router that learns this node's subscriber before it learns this node's links reads the
        // node as linked to no gateway, and the inter-region filter
        // (`zenoh/src/net/routing/dispatcher/tables.rs` @ `impl InterRegionFilter<'_> {`) reads
        // that as "no gateway to choose among, forward": every gateway of the region then
        // carries what only the primary should, and the subscriber is handed a sample twice.
        // Measured on upstream's regions test, scenario 7: in the failing runs the routers
        // judged a sample toward a peer with an empty set of that peer's gateways, before the
        // list that names them was ingested, because this send came after the replays below.
        // Upstream sends the topology when the link is created (`Gossip::add_link`) and the
        // declarations after it, so a link's first message is its topology and the link is
        // FIFO: whoever learns a declaration of this node has already learned its links.
        #[cfg(feature = "gossip")]
        if let Some(gossip) = &self.gossip {
            let outbound = gossip.face_up(id, &face_identity(actions));
            #[cfg(feature = "liveliness-get")]
            {
                let mut ids: Vec<u64> = outbound
                    .iter()
                    .map(|out| out.face)
                    .filter(|face| *face != id)
                    .collect();
                ids.sort_unstable();
                ids.dedup();
                told = ids
                    .iter()
                    .filter_map(|face| guard.faces.get(face))
                    .map(|face| (face.session.clone(), face.revised.clone()))
                    .collect();
            }
            Self::send_gossip(&guard.faces, Some((id, actions)), outbound);
        }
        // The face is held by the registry from here, owed nothing yet: what the other faces
        // say of it, from now until the replay, must find it (a gossip message for a face the
        // registry does not hold is dropped), and it is the lock that decided its admission
        // that inserts it. What it is owed is replayed by [`Self::face_up_replayed`].
        // A window the program holds open is the face's too, before its replay is sent.
        if guard.batching {
            let _ = actions.batch_start();
        }
        let replaced = guard.faces.insert(
            id,
            FaceEntry {
                session,
                subs: BTreeMap::new(),
                #[cfg(feature = "queryable")]
                qbls: BTreeMap::new(),
                #[cfg(feature = "liveliness")]
                tokens: BTreeMap::new(),
                #[cfg(feature = "liveliness")]
                live_subs: BTreeMap::new(),
                matches: BTreeMap::new(),
                filters: BTreeMap::new(),
                #[cfg(any(
                    feature = "remote-declaration-watch",
                    feature = "declarations-synced-event"
                ))]
                decl_watches: BTreeMap::new(),
                #[cfg(feature = "group")]
                groups: BTreeMap::new(),
                revised: Arc::new(Notify::new()),
                peer_zid,
                dialled,
            },
        );
        guard.refresh_face_set();
        // In the step that makes the face seen: a watch made from here on finds it listed.
        let watched = guard.watches_made();
        drop(guard);
        // Outside the lock: the teardown of a replaced entry drops its subscribers and
        // queryables and may release the last `Arc<CClosure>`, running the C `drop(context)`
        // under the registry lock. A fresh face id makes this `None` in practice; the
        // discipline is uniform rather than conditional on that. R2932 -- its group copies
        // are copies of a session that is gone, so their members leave the union the way
        // `face_down`'s do.
        if let Some(mut old) = replaced {
            old.retire_watches();
            old.retire_groups();
        }
        Some(LinkAnnounced { told, watched })
    }

    /// The second half of [`Self::face_up`]: the declarations the face is owed are replayed
    /// onto it. `false` when the face is not held any more: it was taken down while the
    /// registry was unlocked, by the admission of a link to the same node that is kept in its
    /// place.
    ///
    /// What a declaration made in the meantime put on the face is not declared again: the
    /// registry declares to every face it holds, this one included.
    ///
    /// The face's coming up is told last, to the watches of `watched` that are still made: a
    /// watch made since the first half found the face listed already.
    fn face_up_replayed(&self, id: u64, watched: WatchesUpTo) -> bool {
        let mut guard = self.lock();
        let Some(held) = guard.faces.get(&id) else {
            return false;
        };
        let session = held.session.clone();
        // Keyexpr aliases replay FIRST, before the subscriber and queryable
        // declares below. Ordering is load-bearing on the reliable channel: a
        // peer resolves an aliased id through the mapping table it built from
        // our DeclareKeyExpr, so any declaration or Push that could reference
        // the alias must not reach it earlier. Cheap to guarantee here, and
        // impossible to notice if it were wrong until a race showed up.
        let slot = link_slot_of_face(id);
        for (_, entry) in guard.tables.keyexprs().iter() {
            // A declaration on a set is not replayed onto a link it does not name.
            if !entry.links().restriction().allows(slot) {
                continue;
            }
            // Best-effort per face, exactly as the sub/qbl replays below: a
            // face mid-teardown drops its declare and the SSOT entry survives
            // for the next face.
            let _ = session
                .actions()
                .send_declare_keyexpr(entry.id(), entry.key());
        }
        // The face reaches the entries' rows through the node's half, so it is told of each and
        // registers none.
        let mut subs = BTreeMap::new();
        for entry in &guard.subs {
            // A subscription limited to some links is not replayed onto a link it does not name.
            if held.subs.contains_key(&entry.id) || !entry.links.allows(link_slot_of_face(id)) {
                continue;
            }
            let Some(row) = &entry.row else { continue };
            if let Some(sub) = announce_subscriber_on(&session, row, &entry.keyexpr, &entry.wire) {
                subs.insert(entry.id, sub);
            }
        }
        wz_runtime_tokio::route_trace(format_args!(
            "peer {} replays onto face {id} (remote {}): {} subscriber(s) of the {} it holds, {} already on the face",
            zid_text(&self.zid),
            held.peer_zid.as_deref().map_or_else(|| "?".into(), zid_text),
            subs.len(),
            guard.subs.len(),
            held.subs.len(),
        ));
        #[cfg(feature = "queryable")]
        let mut qbls = BTreeMap::new();
        #[cfg(feature = "queryable")]
        for entry in &guard.qbls {
            if held.qbls.contains_key(&entry.id) || !entry.links.allows(link_slot_of_face(id)) {
                continue;
            }
            let Some(row) = &entry.row else { continue };
            if let Some(qbl) = announce_queryable_on(&session, row, &entry.keyexpr, &entry.wire) {
                qbls.insert(entry.id, qbl);
            }
        }
        // Drop any replaced entry OUTSIDE the lock: `insert` returns the
        // previous `FaceEntry` for this id, whose teardown drops subscribers /
        // queryables and may release the last `Arc<CClosure>` — running the C
        // `drop(context)` under the registry lock. A fresh face id makes this
        // `None` in practice; the discipline is uniform rather than
        // conditional on that.
        // Liveliness replay: tokens first, then the liveliness subscriptions.
        // A token this session already holds must be ANNOUNCED to the new peer
        // (pico pushes its declarations at accept time), and a liveliness
        // subscription must be re-declared so the new peer's tokens reach the
        // one C callback.
        #[cfg(feature = "liveliness")]
        let mut tokens = BTreeMap::new();
        #[cfg(feature = "liveliness")]
        for entry in &guard.tokens {
            if held.tokens.contains_key(&entry.id) || !entry.links.allows(link_slot_of_face(id)) {
                continue;
            }
            let Some(row) = &entry.row else { continue };
            if let Some(tok) = announce_token_on(&session, row, &entry.keyexpr, &entry.wire) {
                tokens.insert(entry.id, tok);
            }
        }
        #[cfg(feature = "liveliness")]
        let mut live_subs = BTreeMap::new();
        #[cfg(feature = "liveliness")]
        for entry in &guard.live_subs {
            if held.live_subs.contains_key(&entry.id) || !entry.links.allows(link_slot_of_face(id))
            {
                continue;
            }
            let Some(row) = &entry.row else { continue };
            if let Some(sub) =
                announce_liveliness_subscriber_on(&session, row, &entry.keyexpr, &entry.wire)
            {
                live_subs.insert(entry.id, sub);
            }
        }
        // The declaration watches. Both callers bring a face up before its drive dispatches what
        // the peer sent, so a watch installed here hears the peer's first declaration and the
        // end of its initial ones.
        #[cfg(any(
            feature = "remote-declaration-watch",
            feature = "declarations-synced-event"
        ))]
        let mut decl_watches = BTreeMap::new();
        #[cfg(any(
            feature = "remote-declaration-watch",
            feature = "declarations-synced-event"
        ))]
        for entry in &guard.decl_watches {
            if held.decl_watches.contains_key(&entry.id) {
                continue;
            }
            if let Some(listener) =
                install_decl_watch(&session, entry.plane, entry.key.as_ref(), &entry.sink)
            {
                decl_watches.insert(entry.id, listener);
            }
        }
        // Matching-listener replay: the new peer is asked for the declarations each listener's
        // row counts. Asking registers nothing and calls no callback, so it is made under the
        // lock; what the peer answers reaches the row through this face's dispatch.
        let mut matches = BTreeMap::new();
        for entry in guard.matches.iter().filter(|entry| entry.count_remote) {
            if held.matches.contains_key(&entry.id) {
                continue;
            }
            let Some(row) = &entry.row else { continue };
            if let Ok(announced) = session.announce_matching_row(row) {
                matches.insert(entry.id, announced);
            }
        }
        // R2962 — write filters: ask the new peer the question each one holds.
        // A hold has no callback, so taking it under the lock cannot re-enter
        // (unlike the matching listeners above, which is why THOSE are
        // installed where they are). Filters that ask nothing keep no hold.
        let mut filters = BTreeMap::new();
        for entry in &guard.filters {
            if held.filters.contains_key(&entry.id) {
                continue;
            }
            if let Some(ask) = &entry.ask {
                filters.insert(entry.id, ask.hold(entry.plane, &session));
            }
        }
        // R3073 -- the LAST line of the replay: a peer this node meets as a north-bound peer is
        // told that what it has been sent is everything this node held, which is the message its
        // open waits for. Per face, under the lock the replays above ran under, so it cannot
        // precede a declaration this face is owed from the registry.
        if self.initial_interest {
            let _ = session.send_initial_interest_final();
        }
        // R2932 — the groups, so a member joined before this peer connected
        // announces itself to it. Best-effort per face like every replay above:
        // the join's only fallible checks (canon, wildcards) already passed on
        // the local plane when the C program joined.
        #[cfg(feature = "group")]
        let mut groups = BTreeMap::new();
        #[cfg(feature = "group")]
        for entry in &guard.groups {
            if held.groups.contains_key(&entry.id) {
                continue;
            }
            if let Ok(copy) =
                FaceGroup::join(&session, &entry.agg, Locality::Remote, entry.priority)
            {
                groups.insert(entry.id, copy);
            }
        }
        // R2259 (item 593) — taken BEFORE the entry moves into the map, and
        // fired after the lock drops. The face is Established by the time
        // `face_up` runs (both callers reach it past a completed handshake), so
        // the identity slots this reads are already populated.
        let snapshot = snapshot_of(&session);
        if let Some(face) = guard.faces.get_mut(&id) {
            face.subs.extend(subs);
            #[cfg(feature = "queryable")]
            face.qbls.extend(qbls);
            #[cfg(feature = "liveliness")]
            face.tokens.extend(tokens);
            #[cfg(feature = "liveliness")]
            face.live_subs.extend(live_subs);
            face.matches.extend(matches);
            face.filters.extend(filters);
            #[cfg(any(
                feature = "remote-declaration-watch",
                feature = "declarations-synced-event"
            ))]
            face.decl_watches.extend(decl_watches);
            #[cfg(feature = "group")]
            face.groups.extend(groups);
        }
        drop(guard);
        // Outside the lock, for the reason `fire_face_event` states: a C
        // listener may re-enter this registry.
        if let Some(snapshot) = snapshot {
            self.fire_face_event(FaceEventKind::Up, &snapshot, watched);
        }
        true
    }

    /// The node's registry of links as the admission its links' handshakes ask
    /// ([`wz_session_core::link_admission::LinkAdmission`]), for both roles: the accept loop
    /// installs it on the links it takes off its port, and the dial role on the links it
    /// dials, so that the registry sees a link from the moment its handshake names the node.
    /// `None` for a build that holds no peer links.
    pub fn link_admission(
        &self,
    ) -> Option<Arc<dyn wz_session_core::link_admission::LinkAdmission>> {
        #[cfg(feature = "peer")]
        {
            Some(Arc::clone(&self.links) as Arc<dyn wz_session_core::link_admission::LinkAdmission>)
        }
        #[cfg(not(feature = "peer"))]
        {
            None
        }
    }

    /// Whether some face already links this session to the node `zid`.
    ///
    /// The accept loop asks it before it admits an inbound link, so a node that
    /// is already held by a face the DIAL role made is not given a second one
    /// ([`Self::face_up`] states the rule).
    pub fn holds_peer(&self, zid: &[u8]) -> bool {
        // By the id and not its spelling: a caller holds the id from the routing graph
        // (trimmed) and a face holds the bytes its peer sent.
        self.lock().faces.values().any(|face| {
            face.peer_zid
                .as_deref()
                .is_some_and(|held| wz_runtime_tokio::zid_hex::same_zid(held, zid))
        })
    }

    /// Whether a link the node `zid` dialled to this session's port is refused, because a face
    /// that stays already links the session to it. The accept loop asks it before it admits the
    /// link, which is [`Self::holds_peer`] for a link that is not the one to keep: a face the
    /// dial role made yields to an inbound link the lower zid dialled (the rule is
    /// [`Self::face_up`]'s), and that link is then admitted and replaces it.
    pub fn refuses_inbound_from(&self, zid: &[u8]) -> bool {
        let guard = self.lock();
        // No face has id `u64::MAX`, so every held face is a candidate.
        admission_of(
            self.session_policy.link_tie_order(),
            &self.zid,
            guard
                .faces
                .iter()
                .map(|(held, face)| (*held, face.peer_zid.as_deref(), face.dialled)),
            u64::MAX,
            Some(zid),
            false,
        ) == Admission::Refuse
    }

    /// A face left the live set (peer Close / link loss).
    ///
    /// R311y522 — before the entry is dropped, every remote liveliness token
    /// that face announced is delivered to the C application as a `Delete`.
    /// This is the ACCEPT-side half of the R311y521 flush, and pico draws no
    /// dial/accept distinction: it fires
    /// `_z_liveliness_subscription_undeclare_all` from unicast transport
    /// FAILURE generally (`src/transport/unicast/lease.c:74-78`).
    ///
    /// Without it, dropping the entry silently discarded the whole per-face
    /// observer — registry cleaned, application never told. A C program that
    /// declared `z_liveliness_declare_subscriber` therefore kept believing a
    /// token was alive after the peer that announced it was gone, and no
    /// `UndeclToken` can rescue that: the link that would carry one is exactly
    /// what died.
    ///
    /// ## The drain is not optional, and it is the whole reason this was hard
    ///
    /// `flush_liveliness_on_link_loss` does NOT run the C callback. The
    /// registry's slot holds a DEFERRED-FIRE staging sink (R311lg): it copies
    /// each matched sample onto the session's fire queue so the callback runs
    /// after the observer lock drops, which is what lets a C callback re-enter
    /// the session without self-deadlocking. The drive loop normally drains
    /// that queue — but this runs AFTER the drive loop has returned, so
    /// nothing else ever will. Flushing without draining stages Deletes that
    /// no one delivers, which measures as "1 slot fired" and reaches the
    /// application as silence.
    ///
    /// The flush retracts the tokens of this face's peer and no other: a peer's
    /// tokens are kept in the face's own peer tables, apart from the
    /// application half that holds the liveliness subscribers, so pico's
    /// single-session "flush everything" transcribes per face without
    /// attribution, and stays per face when the faces share one application
    /// half (`slot_observer`'s `a_link_loss_retracts_the_tokens_of_its_own_face_alone`).
    pub fn face_down(&self, id: u64) {
        // R3074 -- the node at the far end leaves the gossip graph with its face, so a node that
        // returns is told of as a new one. Upstream's gossip tells nobody that a link went.
        #[cfg(feature = "gossip")]
        if let Some(gossip) = &self.gossip {
            gossip.face_down(id);
        }
        // Drop OUTSIDE the lock: dropping the entry drops its subscribers,
        // and the last one may release the final `Arc<CClosure>` and run the
        // C `drop(context)`.
        let (removed, watched) = {
            let mut guard = self.lock();
            let removed = guard.faces.remove(&id);
            // In the same step as the removal, so a reader (which holds this lock) sees the
            // face's count in one place and never in two or in none.
            #[cfg(feature = "resource-snapshot")]
            if let Some(entry) = &removed {
                guard
                    .receive_ledger
                    .retire(&entry.session.actions().message_reading());
            }
            guard.refresh_face_set();
            // In the step that removes the face: a watch made from here on never saw it.
            (removed, guard.watches_made())
        };
        // R2259 (item 593) — the DEPARTED face's identity, taken while the
        // entry is still alive. There is no other moment: `face_down` is handed
        // an id, and once the entry drops nothing can say which peer it was.
        if let Some(snapshot) = removed.as_ref().and_then(|e| snapshot_of(&e.session)) {
            self.fire_face_event(FaceEventKind::Down, &snapshot, watched);
        }
        // The link's place in the node's admission is free the moment its face is: the node that
        // comes back is not refused for the link that left, however long the session's last holder
        // keeps the entry.
        #[cfg(feature = "peer")]
        if let Some(entry) = &removed {
            entry.session.actions().release_link_admission();
        }
        if let Some(entry) = &removed {
            // Both steps run BEFORE the drop: the sinks that must receive the
            // Deletes are owned by the entry being dropped. What the face's peer declared goes in
            // the same step as its tokens: the faces share the node's half, so a matching watch a
            // subscriber or queryable of this peer alone held flips to `false` now, and one another
            // face's peer still holds keeps its verdict.
            let observer = entry.session.observer();
            let staged = match observer.lock() {
                Ok(mut o) => o.flush_on_link_loss(),
                // A panicking C callback poisons the mutex; recover rather
                // than skip the flush, matching this file's other `lock()`.
                Err(poisoned) => poisoned.into_inner().flush_on_link_loss(),
            };
            if staged > 0 {
                // Runs the C callbacks, with the observer lock released.
                entry.session.drain_deferred_fires();
            }
            // The queries pending on the face end with it: the final that would have ended them
            // cannot come over a link that is gone, and the get that asked waits for them.
            entry.session.end_pending_queries();
        }
        // R2932 — the group plane, as the flush above: nothing will carry a
        // Leave over a dead link, so the members only this face could see
        // leave the union here. Outside the registry lock, because it delivers.
        if let Some(mut entry) = removed {
            entry.retire_watches();
            entry.retire_groups();
            drop(entry);
        }
    }

    /// Drop EVERY face — what `z_close` runs once its drive thread has joined.
    ///
    /// # Why `z_close` must do this, and why it is not merely tidy
    ///
    /// This is pico's `_z_session_close` → `_z_flush_pending_queries`
    /// (`~/zenoh-pico/src/session/utils.c:194`, `src/session/query.c:276-283`):
    /// closing a session ENDS every in-flight get, running each pending query's
    /// drop handler.
    ///
    /// Without it a `z_get` outstanding at `z_close` would never complete. The
    /// accept loop's shutdown path breaks out and drops its own per-face
    /// `OpenedSession`s, but it never calls `deregister` — that runs only when a
    /// face's own drive finishes (`accept_loop.rs`, the `Step::Driven` arm). So
    /// the registry's `FaceEntry`s — each holding its OWN `TokioSession`, hence
    /// its own `ReplyRegistry` and every pending entry's `Arc` clone — would
    /// outlive the drive thread with nothing left to sweep them. The C
    /// `drop(context)`, which IS the get's completion signal, would fire only at
    /// `z_session_drop`, and never at all for a program that keeps the handle
    /// (`z_close` does not free it). A `z_get` issued AFTER `z_close` would be
    /// worse: it would find the orphaned faces, register a deadlined entry, and
    /// hang forever — where pico completes it at once (a closed session has an
    /// empty peer set).
    ///
    /// It also removes a role asymmetry that made identical C code behave
    /// differently: the DIAL role already drops its face explicitly after its
    /// drive returns (`session::drive_dial`), so only `listen` leaked.
    ///
    /// Running the C `drop(context)` on the calling (C) thread is sound here and
    /// is pico's own behaviour: by the time this runs the drive thread has been
    /// joined, so no `call` can be in flight to race it — and the `Arc` refcount
    /// serialises it regardless (see the `unsafe impl Sync for CReplyClosure`).
    pub fn clear_faces(&self) {
        // Take OUTSIDE the lock, drop OUTSIDE the lock — the standing
        // discipline: dropping a face runs the C `drop(context)` for any
        // closure it held the last reference to.
        let faces = {
            let mut guard = self.lock();
            let faces = std::mem::take(&mut guard.faces);
            guard.refresh_face_set();
            faces
        };
        // Open-debt item 913 — and the groups: a get pending on one ends with its
        // session, as a unicast face's does.
        #[cfg(feature = "multicast-transport")]
        {
            let groups = {
                let mut guard = self.lock();
                let groups = std::mem::take(&mut guard.mcast_faces);
                guard.refresh_mcast_set();
                groups
            };
            drop(groups);
        }
        // R2932 — a closed session sees no peer, so a C group's union loses
        // every member it heard over the wire, as `face_down` would take them.
        for mut entry in faces.into_values() {
            entry.retire_watches();
            entry.retire_groups();
            drop(entry);
        }
    }

    /// Let go of every declaration that holds a C closure: the registry's entries and the copy
    /// each face and the local plane keeps. A closed session replays them to no face, and this is
    /// what runs the closures' `drop(context)` at the close, as zenoh-pico's close does, and not
    /// at the session's drop.
    ///
    /// Like [`Self::clear_faces`] it is called with the driver thread joined, so no callback is in
    /// flight on a dispatch thread; what is taken is dropped outside the lock, the standing
    /// discipline for a drop that runs C.
    pub fn clear_declarations(&self) {
        // The declaration watches: the registry's sinks and each face's listener, which hold the
        // C closure of each watch between them.
        #[cfg(any(
            feature = "remote-declaration-watch",
            feature = "declarations-synced-event"
        ))]
        {
            let (entries, listeners) = {
                let mut guard = self.lock();
                let listeners: Vec<DeclListener> = guard
                    .faces
                    .values_mut()
                    .flat_map(|face| std::mem::take(&mut face.decl_watches).into_values())
                    .collect();
                (std::mem::take(&mut guard.decl_watches), listeners)
            };
            // Outside the lock: an undeclare takes the face session's observer, and the last
            // reference to a sink runs the program's `drop(context)`.
            for listener in listeners {
                listener.undeclare();
            }
            drop(entries);
        }
        let (entries, copies) = {
            let mut guard = self.lock();
            let entries = TakenEntries::of(&mut guard);
            let copies: Vec<_> = guard.declaration_targets().map(TakenCopies::of).collect();
            (entries, copies)
        };
        // What each entry held goes back with the entry, outside the lock.
        entries.release(self);
        drop(copies);
    }

    /// One inbound iteration event for `id` — dispatched into that face's own
    /// session (and so its own observer, keeping the peer's keyexpr alias id
    /// space private to it); at the face's deadline wake its expired `z_get`s
    /// are swept too.
    ///
    /// # The sweep must live HERE, and only here
    ///
    /// This is the `on_event` path — the drive thread — for BOTH roles (the
    /// dial role's own drive closure and, via [`CApiForwarder::forward`], every
    /// accepted face). That is the one thread on which a C closure may be
    /// invoked, and sweeping a timed-out `z_get` FIRES the C reply closure's
    /// `on_final`. Calling [`TokioSession::sweep_expired_queries`] from the C
    /// application thread instead — e.g. straight out of `z_get` — would run
    /// that closure's `drop`/final concurrently with a drive-thread `call` on
    /// another face: two C callbacks at once on one context, which is exactly
    /// the unsound-`Sync` bug R311y288 fixed on the publish plane.
    ///
    /// The hazard is real rather than theoretical, and it is NOT contained by
    /// the `Locality::Remote` pin that protects the queryable plane: unlike
    /// [`TokioSession::query`], whose in-process fan and drain are both gated on
    /// `allows_local`, `sweep_expired_queries`' `drain_deferred_fires` is
    /// UNGATED (`session/mod.rs`) — it takes the whole per-session deferred
    /// queue and runs it on the CALLING thread whatever the locality. So the
    /// only thing keeping it sound is the caller, and the caller is this
    /// function.
    ///
    /// Cadence comes from the wake this face arms via
    /// [`CApiForwarder::next_extra_deadline_ms`] /
    /// [`Self::next_reply_deadline_ms`], so an expiring `z_get` wakes the drive
    /// loop and lands here on time rather than on the ~3333 ms keepalive
    /// cadence. The sweeps run at that wake and only there: every wake that
    /// finds a deadline due reports its lease check (`IterationEvent::Lease`),
    /// and a frame that arrives in between cannot have expired a get. So when a
    /// sweep is due is one fact, the face's earliest deadline, held by the wake,
    /// and a received frame pays neither the sweeps nor a second drain.
    pub fn dispatch(&self, id: u64, event: IterationEvent<'_, '_>) {
        // Clone the session out of the lock first: the dispatch fires the C
        // subscriber callback, which may re-enter this session (`z_put` from
        // inside a callback is a supported pico pattern), so holding the lock
        // across it would deadlock. The sweep below fires the C reply
        // closure's final and is re-entrant the same way, so it too runs with
        // the lock released.
        let session = self.lock().faces.get(&id).map(|face| face.session.clone());
        if let Some(session) = session {
            self.dispatch_on(&session, id, event);
        }
    }

    /// [`Self::dispatch`] to face `id`'s own session, which the caller holds: looked up by the
    /// id, or held by the face's drive ([`FaceHandle`]).
    fn dispatch_on(&self, session: &TokioSession, id: u64, event: IterationEvent<'_, '_>) {
        // R3074 -- a topology list that arrived on this face is gossip's, and what it
        // answers (a node to be told of, a list to pass on) is sent on the faces it names.
        // The plane decides under its own lock and returns, so this holds no lock across a
        // send; the registry's is taken for the lookup of each target alone.
        // A topology list lent where its frame lies is made its owned message for the plane,
        // which reads owned lists.
        #[cfg(feature = "gossip")]
        if let (Some(gossip), IterationEvent::InPlace(record)) = (&self.gossip, &event) {
            let lent = record.oam().and_then(|_| record.to_message());
            let messages = lent.as_slice();
            if !messages.is_empty() {
                let outbound = gossip.inbound(id, messages);
                if !outbound.is_empty() {
                    let faces = self.lock();
                    Self::send_gossip(&faces.faces, None, outbound);
                }
            }
        }
        // A query by an id of the shared dictionary is kept, so its replies mirror its key
        // form (`shared-key-ids`).
        #[cfg(all(feature = "shared-key-ids", feature = "queryable"))]
        session.actions().note_requests(&event);
        // Read before the event is handed on: of the events a face's drive reports, only a
        // wake is due the sweeps below: the lease check of the drive loop's wake, or the
        // application wake a pumped face's step raises at its earliest get's deadline. A frame
        // cannot have expired a get.
        let deadline_wake = matches!(event, IterationEvent::Lease(_) | IterationEvent::AppWake);
        let receiving = ReceivingFrom::enter(session);
        session.dispatch_iteration_event(event);
        drop(receiving);
        if deadline_wake {
            // The sweeps only STAGE what they expire; the one drain after them runs it.
            #[cfg(feature = "query")]
            session.sweep_expired_queries_staged();
            // R311y533 — the LIVELINESS-GET table has the same deadline
            // contract and, until this line, no enforcer under the C ABI.
            // `z_liveliness_get` arms a 10 s default (pico's own rule for
            // `timeout_ms == 0`), but the only host that ever swept the table
            // was `wz-ap-demo`'s sweep ticker. Measured: upstream's
            // `z_get_liveliness.c` on wz blocked in `z_recv` forever whenever
            // the peer's snapshot did not terminate, because the C reply
            // closure's `drop` — the thing that closes the channel — runs only
            // when the pending entry's sink is dropped.
            //
            // Same thread and the same soundness argument as the query sweep
            // directly above: firing a snapshot's synthetic timeout reply and
            // its final invokes C callbacks, and this is the one thread on
            // which that is allowed.
            #[cfg(feature = "liveliness-get")]
            session.sweep_expired_liveliness_gets_staged();
            // What the sweeps staged. What a C thread staged on THIS face session (R311y554,
            // the drive-task half of the local-delivery hand-off: a get's wire leg, a
            // declaration's replay, staged under `LocalDeliveryDrain::DriveTask`, set in
            // `face_up`) is run by the drain that ends every dispatch, in every feature
            // subset; this one is for the sweeps alone.
            session.drain_deferred_fires();
        }
        // The face's id names it to gossip alone.
        #[cfg(not(feature = "gossip"))]
        let _ = id;
    }

    /// When face `id`'s earliest pending `z_get` is due, or `None` if it has
    /// none — the wake [`Self::dispatch`]'s sweep rides on.
    ///
    /// Per-face because each face has its OWN session (and so its own pending
    /// table): a `z_get` fans one wz `query` per face, and each face's drive
    /// loop arms only its own deadline. A face with no pending get arms
    /// nothing, so an idle session's cadence is unchanged.
    pub fn next_reply_deadline_ms(&self, id: u64) -> Option<u64> {
        let session = self.lock().faces.get(&id).map(|face| face.session.clone());
        session.and_then(|session| self.next_reply_deadline_on(&session))
    }

    /// [`Self::next_reply_deadline_ms`] of the face whose own session the caller holds: looked
    /// up by its id, or held by the face's drive ([`FaceHandle`]).
    fn next_reply_deadline_on(&self, session: &TokioSession) -> Option<u64> {
        // R311y533 — the EARLIER of the two pending tables that carry
        // deadlines. Sweeping on every event (above) bounds a snapshot's
        // overrun to the next inbound message or keepalive tick; arming the
        // wake is what makes it expire ON its deadline instead, and on a
        // face with no other traffic it is the only thing that gets the
        // drive loop back at all.
        // R311y554 — a staged-but-undrained local fire makes this face due
        // NOW. Without it the hand-off would still be correct but slow: the
        // fires would wait for the next inbound message or the ~3333 ms
        // keepalive tick, so an in-process `z_put` into an otherwise idle
        // session would deliver seconds late. Reported as "now" on this
        // session's own monotonic scale, so the `min` below and the
        // driver's `saturating_sub` both read it as a zero-length sleep.
        //
        // It cannot hot-spin: `dispatch` drains before the loop re-reads
        // this, so the second read finds the queue empty.
        if session.has_pending_fires() {
            use wz_runtime_core::TimeSource as _;
            return Some(self.clock.now_monotonic_ms());
        }
        #[cfg(feature = "query")]
        let reply = session.next_reply_deadline_ms();
        // No get, no pending reply to expire.
        #[cfg(not(feature = "query"))]
        let reply: Option<u64> = None;
        #[cfg(feature = "liveliness-get")]
        let reply = match (reply, session.next_liveliness_get_deadline_ms()) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (only, None) | (None, only) => only,
        };
        reply
    }

    /// Publish to every connected peer (pico `z_put` / `z_publisher_put`
    /// semantics: the write goes to the session's whole peer set).
    ///
    /// Best-effort per face, matching pico's multi-peer send, which discards
    /// each peer's send result and returns OK even if some/all peer sends fail
    /// (`~/zenoh-pico/src/transport/common/tx.c:92-95,139-150` — contrast the
    /// single-peer path's `_Z_RETURN_IF_ERR`). Concretely a face mid-teardown
    /// yields `PublishError::TransportUnavailable` (the F2 gate — per-face and
    /// transient); swallowing it and continuing means a healthy peer ordered
    /// after it in the map still receives the sample. Only a DETERMINISTIC,
    /// face-independent error — the payload/keyexpr overflowing the bounded
    /// codec (`ExceedsCapacity`), which would fail identically on every face —
    /// is surfaced. Zero faces is `Ok(0)`: a put with no peer connected simply
    /// has no recipient (pico's empty peer list → OK).
    ///
    /// # The local leg runs ONCE, and that is the whole of the "fan split"
    ///
    /// R311y554 — `opts.allowed_destination` now reaches this function meaning
    /// what the C caller said, so the two legs have to be separated. wz holds N
    /// faces where pico holds one transport, and a C subscription is declared
    /// on EVERY face's session — so handing the caller's locality unchanged to
    /// each face would deliver one in-process put to the same C callback N
    /// times. The wire leg is per-face by nature; the local leg is a property
    /// of the session, so it is issued exactly once, on the first face, with
    /// [`Locality::SessionLocal`] (which suppresses that face's wire leg — it
    /// already sent in the loop above).
    ///
    /// R311y557 — the local leg no longer belongs to a FACE. It runs on the
    /// session-scope local plane (`Self::local`), so it runs identically at zero
    /// faces and at N, and the "first face takes it" convention (with the
    /// zenoh-c divergence it carried at zero faces) is gone.
    pub fn publish_all(
        &self,
        keyexpr: &str,
        payload: &[u8],
        opts: &PublishOptions,
    ) -> Result<usize, FanoutError> {
        self.publish_literal(None, keyexpr, payload, opts)
    }

    /// [`Self::publish_all`] to the faces and groups `matching` leaves, or to every one for
    /// `None` ([`Self::fan_out`]).
    fn publish_literal(
        &self,
        matching: Option<FilterMatch<'_>>,
        keyexpr: &str,
        payload: &[u8],
        opts: &PublishOptions,
    ) -> Result<usize, FanoutError> {
        self.fan_out(
            matching,
            opts,
            PutKey::Literal(keyexpr),
            payload,
            |session, leg| Leg::of_publish(session.publish(keyexpr, payload, leg)),
            WireCalls {
                probe: |session: &TokioSession, leg: PublishOptions| {
                    Leg::of_probe(session.publish_probe(keyexpr, payload, leg))
                },
                reserve: |session: &TokioSession, leg: &PublishOptions| {
                    Reserved::of_reserve(session.reserve_wire_chain(keyexpr, payload, leg))
                },
                reserved: |session: &TokioSession,
                           leg: PublishOptions,
                           reservation: WireReservation| {
                    Leg::of_probe(
                        session
                            .publish_reserved(keyexpr, payload, leg, reservation)
                            .map(|()| WireProbe::Queued),
                    )
                },
            },
        )
    }

    /// [`Self::publish_all`] for a payload that lives in SHARED MEMORY: each face that
    /// negotiated it is sent the chunk's descriptor and each face that did not is sent the
    /// bytes read back out of the chunk, which is `Session::publish_shm`'s contract per
    /// face. The local leg runs once, and hands a subscriber of this session the chunk
    /// itself rather than a copy of its bytes.
    ///
    /// The fan-out, the one local leg and the error classification are the private
    /// fan-out's, shared with the byte publish, so the two cannot disagree about any of
    /// them; what differs is the call each leg makes.
    #[cfg(feature = "transport-shm")]
    pub fn publish_shm_all(
        &self,
        keyexpr: &str,
        payload: Arc<wz_shm_host::shm_buffer::IssuedBuffer>,
        opts: &PublishOptions,
    ) -> Result<usize, FanoutError> {
        let key = PutKey::Literal(keyexpr);
        let narrowed = self.without_an_unheard_shm_local_leg(key, opts);
        self.fan_out_with(
            None,
            narrowed.as_ref().unwrap_or(opts),
            key,
            payload,
            |session, leg, payload| Leg::of_publish(session.publish_shm(keyexpr, payload, leg)),
            None,
            |session, leg, payload| {
                Leg::Delivered(session.deliver_shm_local_owned(keyexpr, payload, leg))
            },
        )
    }

    /// The options a publish of a chunk of shared memory the caller gives up is fanned out with
    /// when they are not `opts`: `opts` narrowed to the remote legs, when they reach both and no
    /// subscriber of this node hears the key.
    ///
    /// The owner's reference must be gone by the time a remote receiver reads the descriptor: the
    /// receiver may write the chunk only when the chunk's header counts its reference alone
    /// (`commons/zenoh-shm/src/api/buffer/zshmmut.rs` @
    /// `match value.inner.is_unique() && value.inner.is_valid() {`), and the sender's
    /// serialization adds that reference to the owner's
    /// (`commons/zenoh-codec/src/core/zbuf.rs` @ `unsafe { shmb.inc_ref_count() };`). Upstream
    /// gathers a put's local callbacks before it sends
    /// (`zenoh/src/api/session.rs` @
    /// `state.subscriber_callbacks(true, SubscriberKind::Subscriber, &wire_expr, false);`), so a
    /// put nobody here hears lets go of its buffer as soon as the transport took the frame. Asked
    /// in the local leg, after the remote legs, the question waits on the plane's observer, which
    /// a drive holds while it dispatches, with the frame already on its way and the owner still
    /// counted. Asked here, it waits only while nothing of the publish has left.
    #[cfg(feature = "transport-shm")]
    fn without_an_unheard_shm_local_leg<'o>(
        &self,
        key: PutKey<'_>,
        opts: &PublishOptions<'o>,
    ) -> Option<PublishOptions<'o>> {
        let destination = opts.allowed_destination;
        if !destination.allows_local() || !destination.allows_remote() {
            return None;
        }
        let heard = match key {
            PutKey::Literal(literal) | PutKey::Declared { literal, .. } => {
                self.local.shm_loopback_heard(literal, opts)
            }
            // An alias the plane does not know is delivered to nobody here either.
            PutKey::Alias { mapping_id, suffix } => self
                .local
                .actions()
                .resolve_outbound_mapping(mapping_id)
                .is_some_and(|mut literal| {
                    if let Some(suffix) = suffix {
                        literal.push_str(suffix);
                    }
                    self.local.shm_loopback_heard(&literal, opts)
                }),
        };
        (!heard).then(|| opts.clone().with_locality(Locality::Remote))
    }

    /// The fan-out every publish shares: the wire leg to each face, then the local leg
    /// once, with `send` making the one call a leg is.
    ///
    /// ## The classification is the part that must not drift
    ///
    /// A face that fails TRANSIENTLY (link released, reconnecting, an alias it was never
    /// told) is skipped and the surviving faces still receive the sample, because pico's
    /// multi-peer send discards each peer's result; a DETERMINISTIC failure, one that would
    /// fail identically on every face, is surfaced. [`Leg`] carries that decision out of
    /// the call, and the two constructors name which errors are which.
    ///
    /// ## The local leg is issued ONCE, with the plane's own session
    ///
    /// R311y555 -- WAKE THE DRAIN. Staging a fire does not make a drive loop iterate;
    /// without the notification the delivery rides the next inbound message or the keepalive
    /// tick, MEASURED at 3.334 s.
    ///
    /// ## `wire` holds the legs of a publish that states something about its faces
    ///
    /// `wire.probe` is the same call as `send` but offering the frame to the face without
    /// waiting for room, so that its answer can say `Leg::NoRoom`; it is read only when
    /// `opts.admission_retry` is set. `wire.reserve` and `wire.reserved` are the two phases of a
    /// publish that reaches all of its faces or none, read only when `opts.atomic_tx` is set.
    /// They are for the wire legs only: the local leg is `send`'s whatever the options say.
    ///
    /// ## `matching` leaves out the faces and groups no peer wants it on
    ///
    /// `Some` for a write of an entity whose write filter decides per link
    /// (`write-filter-scope = link`, [`FilterMatch`]); `None` sends to every face and group the
    /// options allow.
    fn fan_out<F, P, Rv, Rd>(
        &self,
        matching: Option<FilterMatch<'_>>,
        opts: &PublishOptions,
        key: PutKey<'_>,
        payload: &[u8],
        send: F,
        wire: WireCalls<P, Rv, Rd>,
    ) -> Result<usize, FanoutError>
    where
        F: Fn(&TokioSession, PublishOptions) -> Leg,
        P: Fn(&TokioSession, PublishOptions) -> Leg,
        Rv: Fn(&TokioSession, &PublishOptions) -> Reserved<WireReservation>,
        Rd: Fn(&TokioSession, PublishOptions, WireReservation) -> Leg,
    {
        // The `dyn` is made only where the build can use it (see [`WIRE_LEGS_IN_BUILD`]).
        let legs = if WIRE_LEGS_IN_BUILD {
            Some(WireLegs {
                probe: &wire.probe,
                reserve: &wire.reserve,
                reserved: &wire.reserved,
            })
        } else {
            None
        };
        self.fan_out_with(
            matching,
            opts,
            key,
            payload,
            |session, leg, _| send(session, leg),
            legs,
            |session, leg, _| send(session, leg),
        )
    }

    /// [`Self::fan_out`] for a publish whose payload the caller GIVES UP: `payload` is lent to
    /// each wire leg and handed over to the local leg, which runs last. R3069 -- a local
    /// subscriber's callback now runs inside the put, and what it is handed must be the
    /// buffer the put moved, not a second reference beside the put's own (see
    /// [`wz_runtime_tokio::session::Session::deliver_shm_local_owned`]).
    ///
    /// `wire` holds the wire legs that offer the frame without the wait for room, for a publish
    /// that states an admission retry (see [`admission_passes`]), and that reserve room and send
    /// under it, for one that reaches all of its faces or none (see [`atomic_passes`]); they hold
    /// the payload themselves, which is why they take none. `None` for a publish that has no such
    /// legs (shared memory), which then sends as `remote_leg` does whatever its options say.
    ///
    /// A publish that reaches all of its faces or none takes its multicast groups into the same
    /// two phases as its faces: every group is promised the room of every datagram of the publish
    /// along with the faces, and the groups and the session's own subscribers are delivered to only
    /// when every face and every group promised room. When one had none the publish ends here with
    /// nothing delivered anywhere (`Ok(0)`, which is also how a publish that no subscriber matched
    /// ends).
    ///
    /// `matching` leaves out the faces and groups [`FilterMatch`] does not send the write to,
    /// before any leg is read: the retry, the two phases and the group legs see only the rest.
    // The legs and the faces they go to are one call's, so they travel together.
    #[allow(clippy::too_many_arguments)]
    fn fan_out_with<P, R, L>(
        &self,
        matching: Option<FilterMatch<'_>>,
        opts: &PublishOptions,
        key: PutKey<'_>,
        payload: P,
        remote_leg: R,
        wire: Option<WireLegs<'_>>,
        local_leg: L,
    ) -> Result<usize, FanoutError>
    where
        P: LegBytes,
        R: Fn(&TokioSession, PublishOptions, &P) -> Leg,
        L: FnOnce(&TokioSession, PublishOptions, P) -> Leg,
    {
        // This engine sends a publish addressed to one node on that node's face alone and tells
        // its caller nothing of a face apart: a fallback to the node's groups and a report of the
        // sends are refused by name, before anything is sent.
        StatementNotHonoured::of_fallback_or_report(opts)?;
        // ONE timestamp for the publish, minted here before any leg reads `opts`: every leg
        // (each face's session and the local plane) would otherwise take the next one off the
        // node's clock for itself, and a subscriber over the wire and one in this session would
        // be handed two different times for one put. zenoh resolves it once, at the head of
        // `resolve_put` (`timestamp.or_else(|| self.runtime.new_timestamp())`), and hands the
        // same value to the wire and to the session-local delivery. A caller's own wins.
        // Measured: a publication cache stores the local copy and a querying subscriber hears
        // the wire one, and with two times they were two samples, so the value was delivered
        // twice (`z_int_pub_cache_query_sub_test` under load).
        // The node stamps its own publication here, so the stamping policy is applied here.
        let stamped;
        let opts = match opts.timestamp {
            None => match self.node_hlc.stamp() {
                Some(timestamp) => {
                    stamped = opts.clone().with_timestamp(timestamp);
                    &stamped
                }
                None => opts,
            },
            Some(_) => opts,
        };
        let targets = match matching {
            Some(matching) => matching.narrow(&self.fan_targets()),
            None => self.fan_targets(),
        };
        let mut delivered = 0usize;
        // Whether no face had room on any pass of the publish's retry, and no group took it
        // either.
        let mut spent = false;
        // What the links of a publish sent on each of them once came to.
        let mut legs = LegTally::default();
        // A publish addressed to one node goes to that node's face alone: to no group and to no
        // subscriber of this session, neither being that node's link.
        let node = opts.target_peer();
        if opts.allowed_destination.allows_remote() {
            let remote = opts.clone().with_locality(Locality::Remote);
            let literal = key.literal();
            // The faces the publish is written to: a publisher limited to some links is not
            // written to the others, a publish addressed to one node is written to that node's
            // face alone, and a peer that has said it wants nothing this key reaches is not
            // written to either (see `Session::peer_wants_no_put_on`); a put with no literal key
            // in hand, an alias alone, is written to every face as before.
            let wanted =
                |session: &TokioSession, slot: &Option<LinkSlot>, peer: &Option<Vec<u8>>| {
                    opts.links.allows(*slot)
                        && node.is_none_or(|target| {
                            peer.as_deref().is_some_and(|zid| {
                                wz_session_core::peer_target::names_node(target, zid)
                            })
                        })
                        && !literal.is_some_and(|key| session.peer_wants_no_put_on(key))
                };
            let selected = || {
                targets
                    .faces
                    .iter()
                    .zip(targets.slots.iter())
                    .zip(targets.peers.iter())
                    .filter(|&((session, slot), peer)| wanted(session, slot, peer))
                    .map(|((session, _), _)| session)
                    .collect::<Vec<_>>()
            };
            match (opts.atomic_tx, opts.admission_retry, wire) {
                (true, retry, Some(wire)) => {
                    let selected = selected();
                    let faces = selected.len();
                    // The groups are legs of the same two phases, numbered after the faces; a
                    // publish limited to some links has the legs of the groups its set names.
                    #[cfg(feature = "multicast-transport")]
                    let groups = if WIRE_LEGS_IN_BUILD && node.is_none() {
                        self.atomic_groups(&targets, key, payload.leg_bytes(), opts.links)
                    } else {
                        None
                    };
                    #[cfg(feature = "multicast-transport")]
                    let group_legs = groups.as_ref().map_or(0, AtomicGroups::legs);
                    #[cfg(not(feature = "multicast-transport"))]
                    let group_legs = 0;
                    match atomic_passes(
                        retry,
                        faces + group_legs,
                        |leg| {
                            if leg < faces {
                                return (wire.reserve)(selected[leg], &remote)
                                    .map(AtomicHold::Face);
                            }
                            #[cfg(feature = "multicast-transport")]
                            if let Some(groups) = groups.as_ref() {
                                return groups.reserve(leg - faces, &remote).map(AtomicHold::Group);
                            }
                            Reserved::Absent
                        },
                        |leg, hold| match hold {
                            AtomicHold::Face(reservation) => {
                                (wire.reserved)(selected[leg], remote.clone(), reservation)
                            }
                            #[cfg(feature = "multicast-transport")]
                            AtomicHold::Group(reservation) => {
                                groups.as_ref().map_or(Leg::Skipped, |groups| {
                                    groups.send(leg - faces, reservation)
                                })
                            }
                        },
                        pause_between_passes,
                    )? {
                        Some(sent) => delivered += sent,
                        // Nothing was sent to any face or group, so nothing is delivered to a
                        // subscriber of this session either.
                        None if retry.is_some() => return Err(FanoutError::RetrySpent),
                        None => return Ok(0),
                    }
                }
                (false, Some(retry), Some(wire)) => {
                    let selected = selected();
                    match admission_passes(
                        retry,
                        selected.len(),
                        |face| (wire.probe)(selected[face], remote.clone()),
                        pause_between_passes,
                    ) {
                        Err(FanoutError::RetrySpent) => spent = true,
                        sent => delivered += sent?,
                    }
                }
                // A publish with no such legs (one from shared memory, or a build whose policies
                // leave them out) cannot reserve or retry: it is refused by name, before anything
                // is sent, rather than sent as if it had stated nothing.
                (true, _, None) => {
                    return Err(FanoutError::NotHonoured(StatementNotHonoured::AtomicTx));
                }
                (false, Some(_), None) => {
                    return Err(FanoutError::NotHonoured(
                        StatementNotHonoured::AdmissionRetry,
                    ));
                }
                _ => {
                    for ((session, slot), peer) in targets
                        .faces
                        .iter()
                        .zip(targets.slots.iter())
                        .zip(targets.peers.iter())
                    {
                        if !wanted(session, slot, peer) {
                            continue;
                        }
                        delivered += legs.leg(remote_leg(session, remote.clone(), &payload));
                    }
                }
            }
            // A limited publisher reaches the groups its set names; a group is no node's own
            // link, so a publish addressed to one skips them. A publish that reaches all of its
            // links or none was sent to its groups in its own second phase.
            if !opts.atomic_tx && node.is_none() {
                let mut took = false;
                delivered +=
                    self.group_fan(&targets, &remote, key, &payload, opts.links, &mut took)?;
                spent &= !took;
                legs.took |= took;
            }
        }
        // A put no link took, a link having failed it: under `send-without-link = refuse` its
        // failure is told and nothing is handed to this session's subscribers, as zenoh-pico's put
        // delivers locally only once its remote send succeeded
        // (`vendor/zenoh-pico/src/net/primitives.c` @
        // `if (ret == _Z_RES_OK && _z_locality_allows_local(allowed_destination)) {`); under
        // `accept` it is handed to them, as zenoh's put is
        // (`zenoh/src/api/session.rs` @ `let has_local_callbacks = !callbacks.is_empty();`), and
        // the failure told only where none of them heard it.
        let unsent = legs.unsent();
        if let Some(failed) = unsent {
            if self.refuses_unlinked() {
                return Err(failed);
            }
        }
        let mut heard_here = 0usize;
        if opts.allowed_destination.allows_local() && node.is_none() {
            let local = opts.clone().with_locality(Locality::SessionLocal);
            match local_leg(&self.local, local, payload) {
                Leg::Delivered(n) => {
                    delivered += n;
                    heard_here += n;
                    // Only a delivery stages anything for the drain to run; a
                    // publish no subscriber of this session matched woke the
                    // drive loop for nothing, once per message.
                    if n > 0 {
                        self.local_wake.notify_one();
                    }
                }
                // The plane's link is inert, so the skipped arm is unreachable through
                // it; kept because the local leg's error handling must not be more
                // brittle than the wire leg's if the plane ever changes. The local leg is no
                // probe, so it has no room to lack, and no conduit another sender holds.
                Leg::Skipped | Leg::NoRoom => {}
                Leg::Refused => return Err(FanoutError::ExceedsCapacity),
                Leg::Dropped => return Err(FanoutError::HeldConduit),
                Leg::Expired => return Err(FanoutError::Expired),
            }
        }
        if let Some(failed) = unsent.filter(|_| heard_here == 0) {
            return Err(failed);
        }
        // Told unsent only where no subscriber of this session took it either: a caller told so
        // sends again.
        if spent && delivered == 0 {
            return Err(FanoutError::RetrySpent);
        }
        Ok(delivered)
    }

    /// Whether the node answers a put no link took by the failure of its link
    /// (`send-without-link = refuse`), which no node of a build whose domain holds only
    /// `accept` does.
    fn refuses_unlinked(&self) -> bool {
        wz_session_core::policy::SendWithoutLink::MAY_REFUSE_UNLINKED
            && self.session_policy.send_without_link().refuses_unlinked()
    }

    /// The faces and the groups a fan-out sends to, read in ONE step of the registry, so a
    /// face and a group that come or go together are both in it or both out.
    fn fan_targets(&self) -> FanTargets {
        self.lock().fan_targets()
    }

    /// What a group leg names a publish's key by: the literal, with an alias resolved to it
    /// through the local plane, which holds every declaration this session made
    /// ([`Self::declare_keyexpr`]), and the declaration a group told the session's keyexprs is
    /// sent instead. `None` for an alias the plane does not know, which no face was told of
    /// either.
    #[cfg(feature = "multicast-transport")]
    fn group_naming<'k>(
        &self,
        key: PutKey<'k>,
    ) -> Option<(
        std::borrow::Cow<'k, str>,
        Option<wz_runtime_tokio::session::GroupKey<'k>>,
    )> {
        let literal = match key {
            PutKey::Literal(literal) | PutKey::Declared { literal, .. } => {
                std::borrow::Cow::Borrowed(literal)
            }
            PutKey::Alias { mapping_id, suffix } => {
                let mut literal = self.local.actions().resolve_outbound_mapping(mapping_id)?;
                if let Some(suffix) = suffix {
                    literal.push_str(suffix);
                }
                std::borrow::Cow::Owned(literal)
            }
        };
        let declared = match key {
            PutKey::Alias { mapping_id, suffix }
            | PutKey::Declared {
                mapping_id, suffix, ..
            } => Some(wz_runtime_tokio::session::GroupKey { mapping_id, suffix }),
            PutKey::Literal(_) => None,
        };
        Some((literal, declared))
    }

    /// The groups of a publish that reaches all of its links or none, as legs of its two phases:
    /// `None` when there is no group, or when the key is an alias no group can be sent
    /// ([`Self::group_naming`]), as [`Self::group_fan`] sends such a publish to no group.
    #[cfg(feature = "multicast-transport")]
    fn atomic_groups<'a>(
        &self,
        targets: &'a FanTargets,
        key: PutKey<'a>,
        bytes: &'a [u8],
        links: LinkRestriction,
    ) -> Option<AtomicGroups<'a>> {
        let groups: Vec<&multicast::McastLeg> = targets
            .groups
            .iter()
            .filter(|group| links.allows(group.slot))
            .collect();
        if groups.is_empty() {
            return None;
        }
        let (literal, declared) = self.group_naming(key)?;
        Some(AtomicGroups {
            groups,
            literal,
            declared,
            bytes,
        })
    }

    /// The group legs of a publish (open-debt item 913): ONE send per group reaches every
    /// member. A group told the session's keyexprs
    /// ([`crate::drive::GroupDeclarations::declares_keyexprs`]) is sent an alias as the alias,
    /// as zenoh-pico names a put's key with its multicast declarations on; any other group
    /// is told no declaration, so the key goes by its literal, and an alias is resolved to
    /// it through the local plane, which holds every declaration this session made
    /// ([`Self::declare_keyexpr`]); an alias the plane does not know is one no face was told
    /// of either, and is skipped here as it is there. Best-effort per group, as per face: a
    /// group whose link is down is skipped, and only an error every leg would meet is
    /// surfaced. `took` is set where a group was sent the publish.
    #[cfg(feature = "multicast-transport")]
    fn group_fan(
        &self,
        targets: &FanTargets,
        remote: &PublishOptions,
        key: PutKey<'_>,
        payload: &dyn LegBytes,
        links: LinkRestriction,
        took: &mut bool,
    ) -> Result<usize, FanoutError> {
        if targets.groups.is_empty() {
            return Ok(0);
        }
        let Some((literal, declared)) = self.group_naming(key) else {
            return Ok(0);
        };
        let mut delivered = 0usize;
        for group in targets
            .groups
            .iter()
            .filter(|group| links.allows(group.slot))
        {
            let name = declared.filter(|_| group.declarations.declares_keyexprs());
            // A chunk of shared memory goes to a group that is a shared-memory one as its
            // descriptor, the one send that reaches every member; any other group, and a
            // payload in no chunk, is sent the bytes.
            #[cfg(feature = "transport-shm")]
            if let (true, Some(chunk)) = (group.shm, payload.shm_chunk()) {
                // The wire leg fires no subscriber of this session: the count is the bytes
                // leg's, which is zero for a send that carries no loopback.
                let sent = group
                    .session
                    .publish_shm_on_group(&literal, name, chunk, remote.clone())
                    .map(|()| 0);
                match Leg::of_publish(sent) {
                    Leg::Delivered(n) => {
                        delivered += n;
                        *took = true;
                    }
                    Leg::Skipped | Leg::NoRoom => {}
                    Leg::Refused => return Err(FanoutError::ExceedsCapacity),
                    Leg::Dropped => return Err(FanoutError::HeldConduit),
                    Leg::Expired => return Err(FanoutError::Expired),
                }
                continue;
            }
            let bytes = payload.leg_bytes();
            let sent = match name {
                Some(name) => {
                    group
                        .session
                        .publish_named_on_group(&literal, name, bytes, remote.clone())
                }
                None => group.session.publish(&literal, bytes, remote.clone()),
            };
            // A group's publish answers every push of its own as sent (see the session's
            // multicast send arm), so a drop at a held conduit is a unicast face's alone.
            match Leg::of_publish(sent) {
                Leg::Delivered(n) => {
                    delivered += n;
                    *took = true;
                }
                Leg::Skipped | Leg::NoRoom => {}
                Leg::Refused => return Err(FanoutError::ExceedsCapacity),
                Leg::Dropped => return Err(FanoutError::HeldConduit),
                Leg::Expired => return Err(FanoutError::Expired),
            }
        }
        Ok(delivered)
    }

    /// A build without the multicast transport has no group to reach.
    #[cfg(not(feature = "multicast-transport"))]
    fn group_fan(
        &self,
        _targets: &FanTargets,
        _remote: &PublishOptions,
        _key: PutKey<'_>,
        _payload: &dyn LegBytes,
        _links: LinkRestriction,
        _took: &mut bool,
    ) -> Result<usize, FanoutError> {
        Ok(0)
    }

    /// Whether some peer of this session negotiated shared memory and reads the default (POSIX)
    /// protocol, or some group of it is a shared-memory one: whether a payload put into shared
    /// memory would be sent to anyone as a descriptor. A host that promotes large payloads into
    /// shared memory asks first, so that it copies nothing for a session none of whose peers
    /// could read it.
    #[cfg(feature = "transport-shm")]
    pub fn has_shm_peer(&self) -> bool {
        let targets = self.fan_targets();
        #[cfg(feature = "multicast-transport")]
        if targets.groups.iter().any(|group| group.shm) {
            return true;
        }
        targets
            .faces
            .iter()
            .any(|session| session.actions().shm_admits(0))
    }

    /// [`Self::publish_on_wire_all`] for a payload that is a buffer of shared memory some owner
    /// of a segment holds, which is how a program that supplies its own provider publishes: each
    /// face that negotiated shared memory is sent the buffer's descriptor, each that did not the
    /// bytes read back out of it, and a subscriber of this session is handed the buffer.
    ///
    /// `payload` is given up as [`Self::publish_shm_all`]'s is: lent to each wire leg and handed
    /// over to the local leg, so a subscriber here holds the buffer alone when nothing else does,
    /// and a put nobody here hears lets it go once its frames are on the links.
    #[cfg(feature = "transport-shm")]
    pub fn publish_shm_handle_on_wire_all(
        &self,
        keyexpr: &str,
        wire: &WireKey,
        payload: wz_session_core::extshm::ShmSendHandle,
        opts: &PublishOptions,
    ) -> Result<usize, FanoutError> {
        let (mapping_id, suffix) = wire.names_in(keyexpr);
        let key = if mapping_id == 0 {
            PutKey::Literal(keyexpr)
        } else {
            PutKey::Declared {
                literal: keyexpr,
                mapping_id,
                suffix,
            }
        };
        let narrowed = self.without_an_unheard_shm_local_leg(key, opts);
        let opts = narrowed.as_ref().unwrap_or(opts);
        // The key's whole text is in hand, so the local leg needs no declaration resolved.
        if mapping_id == 0 {
            self.fan_out_with(
                None,
                opts,
                key,
                payload,
                |session, leg, payload| Leg::of_publish(session.publish_shm(keyexpr, payload, leg)),
                None,
                |session, leg, payload| {
                    Leg::Delivered(session.deliver_shm_local_handle(keyexpr, payload, leg))
                },
            )
        } else {
            self.fan_out_with(
                None,
                opts,
                key,
                payload,
                // A face whose link lacks the declaration is sent the key whole, as the bytes are
                // (`Self::publish_declared_to`).
                |session, leg, payload| {
                    Leg::of_publish(
                        session.publish_shm_aliased(mapping_id, suffix, keyexpr, payload, leg),
                    )
                },
                None,
                |session, leg, payload| {
                    Leg::Delivered(session.deliver_shm_local_handle(keyexpr, payload, leg))
                },
            )
        }
    }

    /// Fan a publish on `keyexpr` over every face, naming it on the wire as
    /// `wire` says — [`Self::publish_all`] for a literal, otherwise
    /// [`Self::publish_aliased_all`] on the alias.
    pub fn publish_on_wire_all(
        &self,
        keyexpr: &str,
        wire: &WireKey,
        payload: &[u8],
        opts: &PublishOptions,
    ) -> Result<usize, FanoutError> {
        self.publish_on_wire_to(None, keyexpr, wire, payload, opts)
    }

    /// [`Self::publish_on_wire_all`] to the faces and groups `matching` leaves, or to every one
    /// for `None` ([`Self::fan_out`]).
    fn publish_on_wire_to(
        &self,
        matching: Option<FilterMatch<'_>>,
        keyexpr: &str,
        wire: &WireKey,
        payload: &[u8],
        opts: &PublishOptions,
    ) -> Result<usize, FanoutError> {
        // A face that names its keys its own way (`shared-key-ids`) is sent the key as its link's
        // form says; a node with no such face takes the fan-outs below unchanged.
        #[cfg(feature = "shared-key-ids")]
        if self.key_ids.names_keys_by_link() {
            return self.publish_by_link(matching, keyexpr, wire, payload, opts);
        }
        match wire.names_in(keyexpr) {
            (0, _) => self.publish_literal(matching, keyexpr, payload, opts),
            (mapping_id, suffix) => {
                self.publish_declared_to(matching, keyexpr, mapping_id, suffix, payload, opts)
            }
        }
    }

    /// [`Self::publish_on_wire_all`] where each face names the key as its link's key-wire form
    /// says: the literal, an id of the dictionary every node shares (with the rest of the key), or
    /// `wire` as the ABI made it. The local leg and the error classification are the fan-out's,
    /// as for the two publishes it chooses between otherwise.
    #[cfg(feature = "shared-key-ids")]
    fn publish_by_link(
        &self,
        matching: Option<FilterMatch<'_>>,
        keyexpr: &str,
        wire: &WireKey,
        payload: &[u8],
        opts: &PublishOptions,
    ) -> Result<usize, FanoutError> {
        let key = match wire.names_in(keyexpr) {
            (0, _) => PutKey::Literal(keyexpr),
            (mapping_id, suffix) => PutKey::Declared {
                literal: keyexpr,
                mapping_id,
                suffix,
            },
        };
        self.fan_out(
            matching,
            opts,
            key,
            payload,
            // A declaration the link does not hold names the key whole there, as on a node
            // without the ids (`Session::publish_aliased`).
            |session, leg| match names_on_link(session, keyexpr, wire) {
                (0, _) => Leg::of_publish(session.publish(keyexpr, payload, leg)),
                (mapping_id, suffix) => Leg::of_alias(
                    session
                        .publish_aliased(mapping_id, suffix, keyexpr, payload, leg)
                        .map_err(PublishAliasError::from),
                ),
            },
            WireCalls {
                probe: |session: &TokioSession, leg: PublishOptions| match names_on_link(
                    session, keyexpr, wire,
                ) {
                    (0, _) => Leg::of_probe(session.publish_probe(keyexpr, payload, leg)),
                    (mapping_id, suffix) => Leg::of_probe(
                        session.publish_aliased_probe(mapping_id, suffix, keyexpr, payload, leg),
                    ),
                },
                reserve: |session: &TokioSession, leg: &PublishOptions| match names_on_link(
                    session, keyexpr, wire,
                ) {
                    (0, _) => {
                        Reserved::of_reserve(session.reserve_wire_chain(keyexpr, payload, leg))
                    }
                    (mapping_id, suffix) => Reserved::of_reserve(
                        session
                            .reserve_wire_chain_aliased(mapping_id, suffix, keyexpr, payload, leg),
                    ),
                },
                reserved: |session: &TokioSession,
                           leg: PublishOptions,
                           reservation: WireReservation| {
                    match names_on_link(session, keyexpr, wire) {
                        (0, _) => Leg::of_probe(
                            session
                                .publish_reserved(keyexpr, payload, leg, reservation)
                                .map(|()| WireProbe::Queued),
                        ),
                        (mapping_id, suffix) => Leg::of_probe(
                            session
                                .publish_aliased_reserved(
                                    mapping_id,
                                    suffix,
                                    keyexpr,
                                    payload,
                                    leg,
                                    reservation,
                                )
                                .map(|()| WireProbe::Queued),
                        ),
                    }
                },
            },
        )
    }

    /// Fan an ALIASED publish over every face (pico `_z_write` on a
    /// `_z_declared_keyexpr_t` whose declaration is live).
    ///
    /// Each face resolves the literal from its OWN outbound mapping table via
    /// `publish_aliased_auto`, which is why the id can be session-global while
    /// the resolution stays per-face: the table was populated by that face's
    /// own `send_declare_keyexpr`, either at declare time or on replay.
    ///
    /// `UnknownMapping` on a face is treated as the per-face transient
    /// [`Self::publish_all`] treats `TransportUnavailable`. It is reachable
    /// without any bug: a face whose declare failed mid-teardown never got the
    /// table entry, and skipping it lets the healthy peers still receive the
    /// sample. Every other error is deterministic and face-independent, so it
    /// is surfaced.
    ///
    /// R2959 — `suffix` is what follows the declared prefix, `None` when the
    /// declaration covers the whole key. zenoh-pico declares a PREFIX for some
    /// entities and publishes on `id + remainder`
    /// (`_z_declared_keyexpr_alias_to_wire`,
    /// `vendor/zenoh-pico/src/session/keyexpr.c`), so an alias is not always
    /// the whole key.
    pub fn publish_aliased_all(
        &self,
        mapping_id: ExprId,
        suffix: Option<&str>,
        payload: &[u8],
        opts: &PublishOptions,
    ) -> Result<usize, FanoutError> {
        // R311y554 / R311y557 — the same one-local-leg split as
        // [`Self::publish_all`]; see that function for why N faces must not each
        // deliver the sample to the one C callback. The aliased local leg needs
        // no "first face that OWNS the mapping" search any more: the local plane
        // took `send_declare_keyexpr` in [`Self::declare_keyexpr`] alongside
        // every face, so it always resolves an alias the caller could legally
        // publish on, and it resolves it whether or not any face does.
        // An id the local plane does not know is an id no face was told about either
        // (`declare_keyexpr` announces to both, and `undeclare_keyexpr` retracts from
        // both), so an unknown mapping is the caller publishing on an alias it never
        // declared, and is skipped on every leg (see [`Leg::of_alias`]).
        self.fan_out(
            None,
            opts,
            PutKey::Alias { mapping_id, suffix },
            payload,
            |session, leg| {
                Leg::of_alias(session.publish_aliased_auto(mapping_id, suffix, payload, leg))
            },
            WireCalls {
                probe: |session: &TokioSession, leg: PublishOptions| {
                    Leg::of_probe_alias(
                        session.publish_aliased_auto_probe(mapping_id, suffix, payload, leg),
                    )
                },
                // An id the face was never told is not a face that lacks room: it takes no part,
                // and is found out here and not by the send that follows.
                reserve: |session: &TokioSession, leg: &PublishOptions| {
                    Reserved::of_reserve_alias(
                        session.reserve_wire_chain_aliased_auto(mapping_id, suffix, payload, leg),
                    )
                },
                reserved: |session: &TokioSession,
                           leg: PublishOptions,
                           reservation: WireReservation| {
                    Leg::of_probe_alias(
                        session
                            .publish_aliased_auto_reserved(
                                mapping_id,
                                suffix,
                                payload,
                                leg,
                                reservation,
                            )
                            .map(|()| WireProbe::Queued),
                    )
                },
            },
        )
    }

    /// [`Self::publish_aliased_all`] for a caller that holds the literal the alias stands for:
    /// a publisher declared over a key keeps it, and handing it over spares every face the
    /// lookup that finds it again (a lock on the face's outbound table and a copy of the
    /// string, once per face and once more for the local leg, per message).
    ///
    /// The faces are the ones the key was announced on: [`Self::face_up`] replays every
    /// declaration before a face is visible to a sender, so a face in the registry holds the
    /// mapping. One that does not (its declare failed mid-teardown) is still sent the put, and a
    /// plain put names the key there as its link does, whole without the declaration, as zenoh
    /// names a put on each face by the best declaration that face holds and by the whole key
    /// without one (`zenoh/src/net/routing/dispatcher/resource.rs` @
    /// `.unwrap_or_else(|| [&self.expr, suffix].concat().into())`).
    pub fn publish_declared_all(
        &self,
        keyexpr: &str,
        mapping_id: ExprId,
        payload: &[u8],
        opts: &PublishOptions,
    ) -> Result<usize, FanoutError> {
        self.publish_declared_to(None, keyexpr, mapping_id, None, payload, opts)
    }

    /// [`Self::publish_declared_all`] to the faces and groups `matching` leaves, or to every one
    /// for `None` ([`Self::fan_out`]), naming the key as declaration `mapping_id` and the rest of
    /// it, `suffix`: what the port's publish on a wire key of a declaration sends.
    fn publish_declared_to(
        &self,
        matching: Option<FilterMatch<'_>>,
        keyexpr: &str,
        mapping_id: ExprId,
        suffix: Option<&str>,
        payload: &[u8],
        opts: &PublishOptions,
    ) -> Result<usize, FanoutError> {
        let key = PutKey::Declared {
            literal: keyexpr,
            mapping_id,
            suffix,
        };
        self.fan_out(
            matching,
            opts,
            key,
            payload,
            |session, leg| {
                Leg::of_alias(
                    session
                        .publish_aliased(mapping_id, suffix, keyexpr, payload, leg)
                        .map_err(PublishAliasError::from),
                )
            },
            WireCalls {
                probe: |session: &TokioSession, leg: PublishOptions| {
                    Leg::of_probe(
                        session.publish_aliased_probe(mapping_id, suffix, keyexpr, payload, leg),
                    )
                },
                reserve: |session: &TokioSession, leg: &PublishOptions| {
                    Reserved::of_reserve(
                        session
                            .reserve_wire_chain_aliased(mapping_id, suffix, keyexpr, payload, leg),
                    )
                },
                reserved: |session: &TokioSession,
                           leg: PublishOptions,
                           reservation: WireReservation| {
                    Leg::of_probe(
                        session
                            .publish_aliased_reserved(
                                mapping_id,
                                suffix,
                                keyexpr,
                                payload,
                                leg,
                                reservation,
                            )
                            .map(|()| WireProbe::Queued),
                    )
                },
            },
        )
    }

    /// Record a C keyexpr declaration in the SSOT and announce it on every live
    /// face, returning the allocated mapping id (never 0).
    ///
    /// Same declare-before-peer semantics as `Self::declare_subscriber_on_links`: with
    /// no face yet, nothing goes on the wire and the entry is still recorded,
    /// so every FUTURE face replays it in [`Self::face_up`].
    ///
    /// Each call is a declaration of its own, under an id of its own, even for a
    /// key the session declared already. Returns `None` when the id space is
    /// exhausted. The space is the WIRE's `ExprId`, as zenoh's
    /// `DeclareKeyExpr.id` and pico's `uint16_t _id` are: an id is handed out
    /// again only once its declaration is retracted, never while a peer may still
    /// hold it as an alias of another key. A retracted id is free on the wire: a
    /// peer drops its alias when it reads the `UndeclareKeyExpr`
    /// (`vendor/zenoh-pico/src/session/rx.c` @
    /// `_z_unregister_resource(zn, decl->_decl._body._undecl_kexpr._id, peer);`), and pico's own
    /// counter wraps its `u16` without asking which ids are live
    /// (`vendor/zenoh-pico/src/session/resource.c` @
    /// `uint16_t _z_get_resource_id(_z_session_t *zn) { return zn->_resource_id++; }`), where
    /// this skips every id still declared.
    pub fn declare_keyexpr(&self, keyexpr: String) -> Option<ExprId> {
        let mut guard = self.lock();
        let declared = guard
            .tables
            .declare_keyexpr_where(&keyexpr, true, |id| self.mapping_id_free(id))
            .ok()?;
        self.announce_keyexpr_locked(&guard, declared.id, &keyexpr, true, LinkRestriction::Any);
        Some(declared.id)
    }

    /// Whether a key expression id of this session's may be handed out: an id of the shared
    /// dictionary names its key in this node's space too, so no declaration takes one.
    #[cfg(feature = "shared-key-ids")]
    fn mapping_id_free(&self, id: ExprId) -> bool {
        !matches!(self.key_ids.ids(), Some(ids) if ids.reserves(id))
    }

    /// Without the shared dictionary every id is the session's to hand out.
    #[cfg(not(feature = "shared-key-ids"))]
    fn mapping_id_free(&self, _id: ExprId) -> bool {
        true
    }

    /// Tell every live face `links` admits, the local plane and, for a declaration on no set, every
    /// group the declaration of `keyexpr` under `id`: a declaration when it is `new`, the same one
    /// again when it is held once more. A group is named by no slot, so it is told no declaration
    /// on a set, as it is told no entity on one.
    fn announce_keyexpr_locked(
        &self,
        guard: &Inner,
        id: ExprId,
        keyexpr: &str,
        new: bool,
        links: LinkRestriction,
    ) {
        for (_, face) in guard
            .faces
            .iter()
            .filter(|(face, _)| links.allows(link_slot_of_face(**face)))
        {
            let actions = face.session.actions();
            let _ = if new {
                actions.send_declare_keyexpr(id, keyexpr)
            } else {
                actions.resend_declare_keyexpr(id, keyexpr)
            };
        }
        // R311y557 — the LOCAL PLANE takes the same alias. Its declare goes to
        // the inert driver, so nothing extra reaches any peer; what it populates
        // is the plane's own OUTBOUND mapping table, which is what
        // [`Self::publish_aliased_all`]'s local leg resolves against. Without
        // it an aliased put would deliver on the wire and to nobody in-process.
        let local = self.local.actions();
        let _ = if new {
            local.send_declare_keyexpr(id, keyexpr)
        } else {
            local.resend_declare_keyexpr(id, keyexpr)
        };
        // Open-debt item 913 — and every group told the session's keyexprs.
        #[cfg(feature = "multicast-transport")]
        if !links.is_restricted() {
            Self::announce_keyexpr_on_groups(guard, id, keyexpr);
        }
    }

    /// Declare a keyexpr the way zenoh-pico's resource table does: a key the
    /// session already holds is answered with the SAME id and one more holder,
    /// and the declaration is announced again all the same.
    ///
    /// pico looks the key up before it allocates
    /// (`vendor/zenoh-pico/src/session/resource.c` @
    /// `// declaration of already declared resource`) and then sends the
    /// declaration whether or not the key was new
    /// (`vendor/zenoh-pico/src/net/primitives.c` @
    /// `z_result_t _z_declare_resource(_z_session_t *zn, const _z_string_t *key, uint16_t *out_id) {`).
    /// Every entity that declares a key — a publisher, a subscriber's prefix, a
    /// token, and the components an advanced publisher or subscriber is made of —
    /// goes through it, so the ids and the messages depend on it.
    ///
    /// [`Self::declare_keyexpr`] is what the other ABI uses: each call there is
    /// its own declaration with its own id.
    ///
    /// The hold, which names the declaration's id and the row it was taken in; `None` when the id
    /// space is exhausted, as for [`Self::declare_keyexpr`].
    pub fn acquire_keyexpr(&self, keyexpr: String) -> Option<KeyHold> {
        self.acquire_keyexpr_on(keyexpr, LinkRestriction::Any)
    }

    /// [`Self::acquire_keyexpr`] told to the faces `links` admits alone: a declaration of its own,
    /// apart from one of the same key on other links or on none
    /// ([`SessionTables::declare_keyexpr_on`]), so its id reaches no peer outside the set, and a
    /// face that comes up later is told it only if its slot is named ([`Self::face_up`]).
    /// Admit a local declaration of an entity of `kind` on `keyexpr` by the session's key gate
    /// (`SessionTables::admit_declared`), before anything of it is declared or told.
    pub fn admit_declared(
        &self,
        keyexpr: &str,
        kind: wz_session_core::key_gate::EntityKind,
    ) -> Result<(), wz_session_core::key_gate::Refusal> {
        self.lock().tables.admit_declared(keyexpr, kind)
    }

    pub fn acquire_keyexpr_on(&self, keyexpr: String, links: LinkRestriction) -> Option<KeyHold> {
        let mut guard = self.lock();
        let declared = guard
            .tables
            .declare_keyexpr_on(&keyexpr, RowLinks::of(links), false, |id| {
                self.mapping_id_free(id)
            })
            .ok()?;
        self.announce_keyexpr_locked(&guard, declared.id, &keyexpr, declared.new, links);
        // SAFETY: the hold just taken keeps the row standing, and the growable table keeps its rows
        // in chunks that are only ever added (`Chunked`), so a row stays where it was put.
        Some(unsafe { KeyHold::taken(declared.handle, declared.count()) })
    }

    /// Let go of one holder of the declaration in row `row` ([`Self::acquire_keyexpr`]),
    /// retracting the key when it was the last. Nothing goes on the wire while another holder
    /// remains: pico sends its undeclaration only when the count reaches zero
    /// (`vendor/zenoh-pico/src/session/resource.c` @
    /// `_z_resource_slist_value(res_ptr)->_refcount--;`). By the row and not the id: a declaration
    /// retracted whatever held it ([`Self::undeclare_keyexpr`]) leaves its id to a later one once
    /// the ids wrap, and its row, whose generation moved on, names nothing.
    ///
    /// The count and the retraction are one step under one lock: releasing the
    /// lock between them would let an [`Self::acquire_keyexpr`] find the entry at
    /// zero, take a holder, and then have its key retracted from under it.
    pub fn release_keyexpr(&self, row: KeyexprHandle) {
        let mut guard = self.lock();
        // The links it was told to are read while the row stands: the last hold removes it.
        let links = keyexpr_links(&guard.tables, row);
        let gone = guard.tables.let_go_of_keyexpr(row, KeyGoes::WithRow);
        if let Some(gone) = gone.filter(|gone| gone.told) {
            self.retract_keyexpr_locked(&mut guard, gone.id, links);
        }
    }

    /// The declaration in row `row` when it declares the first bytes of `key`: its id and how
    /// many bytes of `key` it covers ([`SessionTables::declared_prefix`]).
    pub fn declared_prefix(&self, row: KeyexprHandle, key: &str) -> Option<(ExprId, usize)> {
        self.lock().tables.declared_prefix(row, key)
    }

    /// The keyexpr declarations this session currently holds, `(id, keyexpr)`
    /// — the SSOT every new face is replayed from. In the order of their rows: a
    /// row a retracted declaration left is taken by the next one, so this is the
    /// order they were declared in only while none was retracted. A replay does not
    /// depend on it: each declaration names its key whole, so the declarations of
    /// key expressions may reach a peer in any order, as long as all of them come
    /// before the entities that name them ([`Self::face_up`]).
    pub fn keyexpr_declarations(&self) -> Vec<(ExprId, String)> {
        self.lock()
            .tables
            .keyexprs()
            .iter()
            .map(|(_, entry)| (entry.id(), entry.key().to_owned()))
            .collect()
    }

    /// Retract a C keyexpr declaration: drop the SSOT entry so no future face
    /// replays it, and emit the wire undeclare on every live face.
    ///
    /// No cross-lock drop dance is needed here, unlike the subscriber and
    /// queryable twins: a key expression's row owns its key and no `Arc<CClosure>`,
    /// so releasing it cannot run C code.
    pub fn undeclare_keyexpr(&self, mapping_id: ExprId) {
        let mut guard = self.lock();
        let links = guard
            .tables
            .keyexpr_by_id(mapping_id)
            .map_or(LinkRestriction::Any, |row| {
                keyexpr_links(&guard.tables, row)
            });
        self.retract_keyexpr_locked(&mut guard, mapping_id, links);
    }

    /// Mint key expression ids from `next` on, past the last to 1 as every mint goes on: for a
    /// test that reaches the wrap of the id space without spending it.
    pub fn expr_ids_from(&self, next: ExprId) {
        self.lock().tables.expr_ids_from(next);
    }

    /// The retraction itself, for a caller that already holds the registry lock
    /// — [`Self::undeclare_keyexpr`] and [`Self::release_keyexpr`], which must
    /// not let it go between deciding and doing. Told to the faces of `links`, the set the
    /// declaration was told to, alone, and to the groups only for one on no set.
    fn retract_keyexpr_locked(
        &self,
        guard: &mut Inner,
        mapping_id: ExprId,
        links: LinkRestriction,
    ) {
        if let Some(handle) = guard.tables.keyexpr_by_id(mapping_id) {
            let _ = guard.tables.retract_keyexpr(handle);
        }
        for (_, face) in guard
            .faces
            .iter()
            .filter(|(face, _)| links.allows(link_slot_of_face(**face)))
        {
            let _ = face.session.actions().send_undeclare_kexpr(mapping_id);
        }
        // R311y557 — retract from the local plane too, so a subsequent aliased
        // put on a retracted id answers `UnknownMapping` on BOTH legs rather
        // than continuing to deliver in-process.
        let _ = self.local.actions().send_undeclare_kexpr(mapping_id);
        #[cfg(feature = "multicast-transport")]
        if !links.is_restricted() {
            Self::retract_keyexpr_on_groups(guard, mapping_id);
        }
    }

    /// Record a C liveliness TOKEN in the SSOT and declare it on every live face, announced as
    /// `wire` and retracted the way `options` says (the declaring ABI's two choices), returning
    /// its id. Every ABI's token is declared here, through the port
    /// ([`wz_capi_port::SessionApi::declare_entity_on_link_set`]) or by the Rust API's engine,
    /// which holds the registry itself.
    ///
    /// Declare-before-peer, like every other declaration here: with no face
    /// yet nothing goes on the wire and the entry is still recorded, so each
    /// future face announces it in [`Self::face_up`]. That is the ordinary case
    /// for upstream's `z_liveliness.c`, which declares and then sleeps.
    ///
    /// Refused (`NoEntityId`) when the session has handed out every `u32` entity id, which is
    /// surfaced rather than wrapped, for the same reason [`Self::declare_keyexpr`] refuses: a
    /// reused id would retract a live token belonging to someone else.
    ///
    /// Limited to the links of `links` (policy `entity-link-restriction`): it is announced to
    /// the nodes behind those links only, a link that comes up later is told of it only if its
    /// slot is named, and so is a multicast group, by its group slot. The session's own
    /// liveliness subscribers are not behind a link and hear it whatever the restriction says.
    #[cfg(feature = "liveliness")]
    pub(crate) fn declare_liveliness_token_on_links(
        &self,
        keyexpr: String,
        wire: WireKey,
        options: LivelinessOptions,
        links: LinkRestriction,
    ) -> Result<TokenId, wz_capi_port::Refusal> {
        let mut guard = self.lock();
        let (id, held) = Self::admit_entry(
            &mut guard,
            declarations_named(&wire, None),
            declaration_handed(&wire),
        )?;

        // R2580 — the local plane is in this walk. MEASURED against
        // `libzenohc.so` before the repair: a token declared here and a
        // liveliness subscriber on the SAME session saw nothing (`after=0`
        // against upstream's `1`), while across a real face both saw it. The
        // machinery was never broken; the declaration just never reached the
        // plane, because the plane had no `tokens` slot to reach.
        // The entry's row, registered once under the id the session issued, as a subscription's
        // is: the half answers a token interest from any face with that id.
        let row = match guard.local_face.as_ref().map(|plane| {
            plane.session.register_token_row(
                id,
                keyexpr.as_str(),
                options.with_links(RowLinks::of(links)),
            )
        }) {
            // The row is the declaration: every face reaches it in the node's half and holds none
            // of its own, so a declaration the half has no room for is refused by its cause, and
            // not kept where nothing delivers to it or announces it.
            Some(Err(refused)) => {
                drop(guard);
                self.release_named(held);
                return Err(token_row_refusal(refused));
            }
            row => row.and_then(Result::ok),
        };
        if let Some(row) = &row {
            for face in guard.declaration_targets_on(links) {
                if let Some(tok) = announce_token_on(&face.session, row, &keyexpr, &wire) {
                    face.tokens.insert(id, tok);
                }
            }
        }
        // Open-debt item 913 — and every group the session joined is told of it, as its ABI
        // says.
        #[cfg(feature = "multicast-transport")]
        Self::announce_token_on_groups(&guard, id, &keyexpr, &wire, links);
        // The session's own liveliness subscribers, told of the token once the registry is
        // unlocked: what they run may re-enter the session.
        let legs = self.own_liveliness_legs(&guard, &keyexpr);
        // Its retraction names the key it was declared on, the declaration its key names.
        guard.tokens.push(TokenEntry {
            held,
            id,
            keyexpr: keyexpr.clone(),
            links,
            wire,
            row,
        });
        drop(guard);
        tell_liveliness(legs, LivelinessSampleKind::Put, &keyexpr, id);
        Ok(id)
    }

    /// Retract a C liveliness token: drop the SSOT entry so no future face
    /// announces it, and drop every face's wz token — each emitting that face's
    /// UndeclToken, which is what tells subscribers the resource is gone.
    #[cfg(feature = "liveliness")]
    fn undeclare_liveliness_token(&self, id: TokenId) {
        let mut dropped = Vec::new();
        let mut dropped_entry = None;
        let mut told = None;
        {
            let mut guard = self.lock();
            // R2959 — moved OUT, like every other plane's entry: its `WireKey`
            // may keep a keyexpr declaration alive, and releasing the last one
            // retracts it through this registry.
            if let Some(pos) = guard.tokens.iter().position(|e| e.id == id) {
                let keyexpr = guard.tokens[pos].keyexpr.clone();
                told = Some((self.own_liveliness_legs(&guard, &keyexpr), keyexpr));
                // Open-debt item 913 — retracted from every group told of it, by the key the
                // entry holds.
                #[cfg(feature = "multicast-transport")]
                Self::retract_token_on_groups(
                    &guard,
                    id,
                    &guard.tokens[pos].keyexpr,
                    &guard.tokens[pos].wire,
                    guard.tokens[pos].links,
                );
                dropped_entry = Some(guard.tokens.remove(pos));
            }
            // R2580 — including the plane's, or a C `z_drop` on the token would
            // leave the in-process copy alive and the DELETE sample unsent.
            for face in guard.declaration_targets() {
                if let Some(tok) = face.tokens.remove(&id) {
                    dropped.push(tok);
                }
            }
        }
        // Drop OUTSIDE the lock. A token teardown emits on the wire and can
        // re-enter the session, which the non-reentrant registry mutex would
        // deadlock on — the same discipline every other teardown here follows.
        // The per-face tokens go first, so their retractions reach the wire
        // before the entry's keyexpr declaration can be released. The entry's row before any
        // link's announcement.
        drop(dropped_entry.as_mut().and_then(|entry| entry.row.take()));
        drop(dropped);
        if let Some(entry) = dropped_entry {
            self.release_named(entry.held);
        }
        // And the session's own liveliness subscribers, last: the token is gone from the wire
        // when they hear of it.
        if let Some((legs, keyexpr)) = told {
            tell_liveliness(legs, LivelinessSampleKind::Delete, &keyexpr, id);
        }
    }

    /// Record a C liveliness SUBSCRIPTION in the SSOT and declare it on every live face, its
    /// interest announced as `wire`, returning its id. Every ABI's liveliness subscriber is
    /// declared here, through the port
    /// ([`wz_capi_port::SessionApi::declare_entity_on_link_set`]) or by the Rust API's engine,
    /// which holds the registry itself.
    ///
    /// Shares [`SubId`] space with `Self::declare_subscriber_on_links` on purpose: C
    /// gets back a `z_owned_subscriber_t` either way, so one id space is what
    /// lets [`Self::undeclare_entity`] serve both without the caller
    /// having to remember which kind it holds.
    ///
    /// Refused (`NoEntityId`) when the session has handed out every `u32` entity id: nothing is
    /// declared, as `Self::declare_subscriber_on_links` refuses.
    ///
    /// Limited to the links of `links` (policy `entity-link-restriction`): its interest is
    /// declared to the nodes behind those links only, so it hears no token of a node behind
    /// another, a link that comes up later is declared to only if its slot is named, and it does
    /// not listen on a multicast group. The tokens of the session itself are heard whatever the
    /// restriction says: they are not behind a link.
    #[cfg(feature = "liveliness")]
    pub(crate) fn declare_liveliness_subscriber_on_links(
        &self,
        keyexpr: String,
        wire: WireKey,
        options: LivelinessSubscriberOptions,
        links: LinkRestriction,
        sink: LivelinessSink,
    ) -> Result<wz_capi_port::Declared<SubId>, wz_capi_port::Refusal> {
        let mut guard = self.lock();
        let (id, held) = Self::admit_entry(
            &mut guard,
            declarations_named(&wire, None),
            declaration_handed(&wire),
        )?;

        // R2580 — the plane included, which is the receiving half of the same
        // measurement: without it this subscriber cannot hear a token its own
        // session declared, however many peers it has or has not.
        // The entry's row, registered once under the id the session issued, as a subscription's
        // is; each link the restriction names is asked for the tokens it holds.
        let row = match guard.local_face.as_ref().map(|plane| {
            plane.session.register_liveliness_subscriber_row(
                id,
                keyexpr.as_str(),
                options.clone().with_links(RowLinks::of(links)),
                sink(),
            )
        }) {
            // The row is the declaration: every face reaches it in the node's half and holds none
            // of its own, so a declaration the half has no room for is refused by its cause, and
            // not kept where nothing delivers to it or announces it.
            Some(Err(refused)) => {
                drop(guard);
                self.release_named(held);
                return Err(liveliness_subscriber_row_refusal(refused));
            }
            row => row.and_then(Result::ok),
        };
        if let Some(row) = &row {
            for face in guard.declaration_targets_on(links) {
                if let Some(sub) =
                    announce_liveliness_subscriber_on(&face.session, row, &keyexpr, &wire)
                {
                    face.live_subs.insert(id, sub);
                }
            }
        }
        // The groups hear the tokens of their members, which no face of a unicast peer carries.
        #[cfg(all(feature = "multicast-transport", feature = "liveliness"))]
        let replayed_on_groups = Self::listen_on_groups(
            &mut guard,
            id,
            &keyexpr,
            options.history,
            &wire,
            &sink,
            links,
        );
        // A history lists the tokens the session itself holds as it lists those of its peers.
        let history: Vec<(TokenId, String)> = if options.history && self.liveliness_to_self {
            guard
                .tokens
                .iter()
                .filter(|token| keyexpr_intersects_text(&keyexpr, &token.keyexpr))
                .map(|token| (token.id, token.keyexpr.clone()))
                .collect()
        } else {
            Vec::new()
        };
        let leg = (!history.is_empty()).then(|| sink());
        let loan = Box::new(wz_session_core::session_tables::KeyLoan::zero());
        // SAFETY: the loan is the entry's, lent to no one yet; the text is the entry's heap buffer,
        // which stays where it is when the entries move and goes with the entry.
        unsafe { lend_entry_key(&guard.tables, &loan, &keyexpr, held) };
        guard.live_subs.push(LiveSubEntry {
            held,
            id,
            keyexpr,
            #[cfg(feature = "multicast-transport")]
            history: options.history,
            links,
            wire,
            sink,
            row,
            loan,
        });
        drop(guard);
        // What the groups already held is told to the subscription now, on this thread and
        // outside the lock, as the session's own tokens are below.
        #[cfg(all(feature = "multicast-transport", feature = "liveliness"))]
        for session in &replayed_on_groups {
            session.drain_deferred_fires();
        }
        if let Some(mut leg) = leg {
            for (token_id, key) in &history {
                leg(LivelinessSample {
                    kind: LivelinessSampleKind::Put,
                    keyexpr: key,
                    token_id: u64::from(*token_id),
                });
            }
        }
        Ok(wz_capi_port::Declared { id })
    }

    /// The legs of the liveliness subscriptions that the token on `keyexpr` is told to, one per
    /// subscription whose key meets it, when the node tells its own subscribers of its own tokens
    /// ([`SessionResources::liveliness_to_self`]); none otherwise. Minted under the registry's
    /// lock, run after it is let go.
    #[cfg(feature = "liveliness")]
    fn own_liveliness_legs(&self, guard: &Inner, keyexpr: &str) -> Vec<LivelinessLeg> {
        if !self.liveliness_to_self {
            return Vec::new();
        }
        guard
            .live_subs
            .iter()
            .filter(|sub| keyexpr_intersects_text(&sub.keyexpr, keyexpr))
            .map(|sub| (sub.sink)())
            .collect()
    }

    /// Answer a liveliness get with the liveliness tokens of the session itself that meet
    /// `keyexpr`, one reply each, as the leg of the get that no peer is behind: upstream's get
    /// finds the tokens of its own session as well as those of its peers, and zenoh-pico's finds
    /// those of its peers alone ([`SessionResources::liveliness_to_self`]). Returns how many were
    /// found. The replies are made here, one after the other, and not staged.
    #[cfg(feature = "liveliness")]
    pub fn answer_liveliness_get_locally(
        &self,
        keyexpr: &str,
        mut reply: impl FnMut(&ReplyRef<'_>),
    ) -> usize {
        if !self.liveliness_to_self {
            return 0;
        }
        let found: Vec<String> = self
            .lock()
            .tokens
            .iter()
            .filter(|token| keyexpr_intersects_text(keyexpr, &token.keyexpr))
            .map(|token| token.keyexpr.clone())
            .collect();
        for key in &found {
            reply(&wz_session_core::reply_sink::ReplyRef::new(
                0,
                key,
                wz_runtime_tokio::reply_sink::ReplyKind::Put,
                &[],
            ));
        }
        found.len()
    }

    /// Ask a liveliness get on `keyexpr`, limited to the links of `links` (policy
    /// `entity-link-restriction`): one leg for the tokens of this session itself, which is
    /// behind no link and is always asked, and one for each face whose slot the restriction
    /// names. Each face's Interest names the key as that face's link names it in `wire`'s form,
    /// by a declaration where the key was declared, as a query's leg does. A multicast group is
    /// not asked, as the liveliness get has never been asked on one. `leg` mints the callback of each leg, whose drop is that leg's end, and
    /// `fan`, when the get can be cancelled, is told of each leg as it is issued. Each face's leg
    /// ends at the timeout of `opts` and is told so as `opts` says. The number of legs that
    /// were issued on a face.
    ///
    /// With [`LinkRestriction::Any`] this is the walk the snapshot get has always made: the
    /// same faces, in the same order.
    #[cfg(feature = "liveliness-get")]
    pub fn liveliness_get_on_links(
        &self,
        keyexpr: &str,
        wire: &WireKey,
        opts: crate::runtime::session::LivelinessGetOptions,
        links: LinkRestriction,
        fan: Option<&crate::cancellation::TokenLink>,
        leg: &mut dyn FnMut() -> ReplyCallback,
    ) -> usize {
        let mut issued = 0;
        // The leg no face is behind: the tokens of this session itself, which upstream's get
        // finds beside those of its peers. It answers at once, and its end is the leg being
        // dropped when this call returns.
        let mut own = leg();
        self.answer_liveliness_get_locally(keyexpr, |view| own(view));
        drop(own);
        for QueryFace {
            session,
            revised,
            slot,
            ..
        } in self.query_targets().faces
        {
            // A get limited to some links is not asked on the others.
            if !links.allows(slot) {
                continue;
            }
            let mut reply = leg();
            let on_reply = move |view: &wz_session_core::reply_sink::ReplyRef<'_>| reply(view);
            // Completion is the pending entry's sink being DROPPED, which covers a real final,
            // a timeout sweep and a face death alike, so the final needs no body.
            let got = match names_on_link(&session, keyexpr, wire) {
                (mapping_id, suffix) if mapping_id != 0 => session.liveliness_get_aliased(
                    mapping_id,
                    suffix,
                    keyexpr,
                    opts,
                    on_reply,
                    |_id| {},
                ),
                _ => session.liveliness_get(keyexpr, opts, on_reply, |_id| {}),
            };
            // The interest id this face registered under, recorded so a later cancel can
            // unregister it. `record` answers `false` when the token cancelled while the fan was
            // running; it has already undone THIS registration, so only the issuing stops.
            let cancelled_mid_fan = match (fan, &got) {
                (Some(fan), Ok(interest_id)) => {
                    let undo = session.clone();
                    let interest_id = *interest_id;
                    !crate::fan_undo::record(
                        fan,
                        Box::new(move || {
                            undo.cancel_pending_liveliness_get(interest_id);
                        }),
                    )
                }
                _ => false,
            };
            issued += usize::from(got.is_ok());
            drop(got);
            if cancelled_mid_fan {
                break;
            }
            // Wake this face's drive loop so it re-arms on the deadline just registered;
            // without it a silent session sweeps the snapshot only at the next keepalive wake.
            revised.notify_one();
        }
        issued
    }

    /// A snapshot of every connected face's session, taken OUT of the registry
    /// lock — what a fan-out operation iterates.
    ///
    /// Returning a snapshot rather than lending the guard is the crate's
    /// standing locking discipline made reusable: every fan (`publish_all`,
    /// `z_get`) may invoke C code, and a pico callback is allowed to re-enter
    /// the session, so walking `guard.faces` while calling into a face would
    /// deadlock the non-reentrant mutex.
    pub fn face_sessions(&self) -> Vec<TokioSession> {
        self.lock()
            .faces
            .values()
            .map(|face| face.session.clone())
            .collect()
    }

    /// [`Self::face_sessions`], with the batch window's state set to `open` first under the
    /// same lock: a face is then either in the list or admitted after the window's state
    /// changed, and so takes it (`face_up_announced`).
    fn face_sessions_batching(&self, open: Option<bool>) -> Vec<TokioSession> {
        let mut guard = self.lock();
        if let Some(open) = open {
            guard.batching = open;
        }
        guard
            .faces
            .values()
            .map(|face| face.session.clone())
            .collect()
    }

    /// The cell this session publishes its faces and groups into ([`TransportsCell`]), for a
    /// reader that must not take the registry lock: one taken once, outside any dispatch, and
    /// read when it is asked.
    pub fn transports_cell(&self) -> Arc<TransportsCell> {
        Arc::clone(&self.lock().transports)
    }

    /// `resource-snapshot` — what the receive paths of the unicast faces have counted, those that
    /// are up and those that have gone (`Inner::receive_ledger`), as one reading that only
    /// grows. Taken under the registry lock, which is what keeps a face that goes down in the
    /// middle from being counted twice or not at all; the readings themselves are atomic loads.
    /// The groups the session has joined are in it too, each as the one meter of its face, which
    /// counts the transport messages every member of the group delivered.
    #[cfg(feature = "resource-snapshot")]
    pub fn message_reading(&self) -> wz_session_core::resource_snapshot::BuildMessageReading {
        let guard = self.lock();
        let live = guard
            .faces
            .values()
            .map(|face| face.session.actions().message_reading());
        #[cfg(feature = "multicast-transport")]
        let live = live.chain(
            guard
                .mcast_faces
                .values()
                .map(|face| face.messages.reading()),
        );
        guard.receive_ledger.total(live)
    }

    /// R2579 — every session a DECLARATION made through this registry reaches:
    /// the faces AND the face-independent local plane. The read-side twin of
    /// what `Self::declare_subscriber_on_links` and `Self::declare_queryable_on_links` write,
    /// which both end with `self.local.declare_*`.
    ///
    /// ⚠ The plane is named in prose rather than linked: the field is PRIVATE,
    /// and a `[…](Self::local)` link is one `cargo doc --all-features` counts as
    /// broken. That cost this round a push — the C1bz budget for this crate went
    /// 7 -> 8 and gate 4 refused it. `publish_all` a few methods up carries the
    /// same link and is one of the seven already budgeted; do not copy it.
    ///
    /// ## Why this is not [`Self::face_sessions`], measured rather than argued
    ///
    /// The two are not interchangeable and neither is a superset worth
    /// collapsing to. Of the readers built on `face_sessions`, five are RIGHT to
    /// exclude the local plane because their subject is the WIRE:
    /// `face_snapshots` and `peer_identities` answer about transports, and a
    /// local plane is not one; `batch_start_all` / `batch_flush_all` /
    /// `batch_stop_all` drive a batching window that exists per link. The
    /// matching polls are the ones that are not about the wire — upstream
    /// computes a matching verdict over the WHOLE session, session-local
    /// entities included (`zenoh/src/api/session.rs` @ `.any(|q| q.complete`).
    ///
    /// Built on `face_sessions`, they had a hole with a precise shape, and the
    /// shape is why it survived: `declare_queryable` registers on every face
    /// session as WELL as on the plane, so any face carries a copy and the poll
    /// answers correctly THROUGH it. The plane is load-bearing only when the
    /// face set is EMPTY — and that is exactly the configuration no fixture
    /// had, because an interop fixture connects something by definition.
    ///
    /// MEASURED at R2579 with one C program compiled once and linked twice,
    /// against `libzenohc.so` and against this ABI: with a peer, both report
    /// `false` then `true` across a session-local `z_declare_queryable`; with
    /// NO peer, upstream still reports `true` and this ABI reported `false`.
    ///
    /// Same snapshot-out-of-the-lock discipline as `face_sessions`, and for the
    /// same reason: a consulted session takes its own observer mutex.
    pub fn matching_planes(&self) -> Vec<TokioSession> {
        let mut planes = self.face_sessions();
        planes.push(self.local.clone());
        planes
    }

    /// R2259 (open-debt item 593) — every ESTABLISHED face as the C
    /// link/transport planes see it: the input to `z_info_transports` and
    /// `z_info_links`.
    ///
    /// Built on the same `face_sessions` walk and the same "skip a face whose
    /// INIT has not populated the slots" rule as
    /// [`peer_identities`](Self::peer_identities), because it answers the same
    /// question one level richer — a half-open face is not a transport, and
    /// reporting one with a zero id would put a peer on the C side that no peer
    /// is.
    pub fn face_snapshots(&self) -> Vec<FaceSnapshot> {
        self.face_sessions()
            .iter()
            .filter_map(snapshot_of)
            .collect()
    }

    /// The row at cursor `at` of the links of the unicast faces, in the order
    /// [`Self::face_snapshots`] lists them (a half-open face is none), read off the one face's
    /// session where it keeps them, its ends named in `names`: `Ok` with the face's session and
    /// the row, `Err` with what is left of `at` past the last of them. The faces are the shared
    /// list a sender reads ([`Self::face_set`]), so no face is copied to read one row.
    pub fn unicast_link_at(
        &self,
        at: usize,
        names: &mut wz_session_core::face::EndNames,
    ) -> Result<(TokioSession, wz_session_core::face::FaceLinkRow), usize> {
        let mut at = at;
        for session in self.face_set().iter() {
            match wz_session_core::face::FaceLinkRow::at_of_actions(session.actions(), at, names) {
                Some(Ok(row)) => return Ok((session.clone(), row)),
                // A face with no link `at` holds fewer: the cursor moves on by them.
                Some(Err(links)) => at -= links,
                None => {}
            }
        }
        Err(at)
    }

    /// R2259 (open-debt item 593) — register a face-lifecycle observer, and get
    /// back the id that undeclares it.
    ///
    /// `sink` runs on the DRIVE task, inside `face_up` / `face_down`, which is
    /// the same role every other C callback on this ABI is invoked from — the
    /// `unsafe impl Sync` premise behind a C closure here is that the C
    /// application thread never invokes it, and that premise is what makes this
    /// the right seam rather than a poll from the C side.
    pub fn watch_faces(&self, sink: FaceEventSink) -> u64 {
        let mut guard = self.lock();
        guard.next_face_watcher_id += 1;
        let id = guard.next_face_watcher_id;
        guard.face_watchers.push((id, sink));
        id
    }

    /// R2259 — drop a face-lifecycle observer. `true` when one was registered
    /// under `id`, so an undeclare of an already-undeclared listener is
    /// distinguishable from one that was never declared.
    pub fn unwatch_faces(&self, id: u64) -> bool {
        let mut guard = self.lock();
        let before = guard.face_watchers.len();
        guard.face_watchers.retain(|(held, _)| *held != id);
        guard.face_watchers.len() != before
    }

    /// R2259 — deliver one face transition to every registered observer.
    ///
    /// The sinks are CLONED OUT of the lock before any runs. A sink reaches C
    /// code, and C code is free to re-enter this registry — declaring a
    /// subscriber, or undeclaring the very listener being invoked — so holding
    /// the lock across the call would deadlock on exactly the paths a C program
    /// is most likely to take. That is the same discipline `face_down` states
    /// for dropping a `FaceEntry` outside the lock.
    ///
    /// Told only to the watches of `watched`, those made when the registry took the face in or
    /// let it go ([`WatchesUpTo`]), that are still made: one let go of since is told nothing.
    fn fire_face_event(&self, kind: FaceEventKind, snapshot: &FaceSnapshot, watched: WatchesUpTo) {
        let sinks: Vec<FaceEventSink> = self
            .lock()
            .face_watchers
            .iter()
            .filter(|(id, _)| watched.includes(*id))
            .map(|(_, sink)| sink.clone())
            .collect();
        for sink in sinks {
            sink.tell(kind, snapshot);
        }
    }

    /// This registry's monotonic clock reading, in milliseconds.
    ///
    /// R311y529 — exposed for `z_timestamp_new`, which needs a time source and
    /// must use the SAME one the session drives on: two clocks would let a
    /// stamped sample carry a time the session's own scheduling disagrees with.
    pub fn now_monotonic_ms(&self) -> u64 {
        use wz_runtime_core::TimeSource;
        self.clock.now_monotonic_ms()
    }

    /// Every connected peer's `(zid, whatami)`, as the INIT exchange recorded
    /// them — the input to pico's `z_info_peers_zid` / `z_info_routers_zid`.
    ///
    /// A face whose INIT has not populated the slots yet is SKIPPED rather than
    /// reported with a zero id: pico enumerates established transports, and a
    /// half-open face is not one. `whatami` is the raw 2-bit wire form
    /// (0 Router, 1 Peer, 2 Client) so the split between the two `z_info_*`
    /// exports is made at the ABI boundary, where pico makes it, rather than
    /// here.
    pub fn peer_identities(&self) -> Vec<(Vec<u8>, u8)> {
        self.face_sessions()
            .into_iter()
            .filter_map(|session| {
                let actions = session.actions();
                Some((actions.peer_zid()?, actions.peer_whatami_wire()?))
            })
            .collect()
    }

    /// Whether any connected peer is a ROUTER — zenoh-pico's
    /// `_z_session_has_router_peer`, the condition under which a peer-mode
    /// session sends Interests at all. R2962.
    ///
    /// Read off the same INIT record as [`Self::peer_identities`], so a
    /// half-open face is not counted, and `0` is the wire form of a router.
    pub fn has_router_peer(&self) -> bool {
        const WIRE_ROUTER: u8 = 0;
        self.peer_identities()
            .into_iter()
            .any(|(_, whatami)| whatami == WIRE_ROUTER)
    }

    /// Open a TX batching window on every face (pico `zp_batch_start`).
    ///
    /// pico has ONE transport, so its batch control is a single call; wz holds N
    /// faces, so the window is opened on each, and on each face admitted until the window
    /// stops (`Inner::batching`). Returns the number of faces that
    /// accepted it — a session with no peer batches nothing and reports 0. Whether
    /// that is an error is the C ABI's to say, from `has_transport`: a listening
    /// peer with no peer yet has a transport and answers `Z_OK`, a client whose
    /// link is gone has none and answers `_Z_ERR_TRANSPORT_NOT_AVAILABLE`.
    ///
    /// The groups the session joined batch too: a group's window holds what this session sends
    /// on the group, as pico's batch holds what it sends on its multicast transport, and each
    /// group that opened one is counted as a face is.
    pub fn batch_start_all(&self) -> usize {
        let faces = self
            .face_sessions_batching(Some(true))
            .into_iter()
            .filter(|session| session.batch_start().is_ok())
            .count();
        #[cfg(feature = "multicast-transport")]
        let groups = self.groups_answering(|group| group.batch_start().is_ok());
        #[cfg(not(feature = "multicast-transport"))]
        let groups = 0;
        faces + groups
    }

    /// Flush every face's and every group's open batch window (pico `zp_batch_flush`).
    pub fn batch_flush_all(&self) -> usize {
        let faces = self
            .face_sessions_batching(None)
            .into_iter()
            .filter(|session| session.batch_flush().is_ok())
            .count();
        #[cfg(feature = "multicast-transport")]
        let groups = self.groups_answering(|group| group.batch_flush().is_ok());
        #[cfg(not(feature = "multicast-transport"))]
        let groups = 0;
        faces + groups
    }

    /// Close every face's and every group's batch window, draining what it holds (pico
    /// `zp_batch_stop`); a face admitted after it opens none.
    pub fn batch_stop_all(&self) -> usize {
        let faces = self
            .face_sessions_batching(Some(false))
            .into_iter()
            .filter(|session| session.batch_stop().is_ok())
            .count();
        #[cfg(feature = "multicast-transport")]
        let groups = self.groups_answering(|group| group.batch_stop().is_ok());
        #[cfg(not(feature = "multicast-transport"))]
        let groups = 0;
        faces + groups
    }

    /// The sessions of the live faces, as one shared list: a reference to what the registry
    /// keeps, not a list collected and cloned from it, which is what a sender that only needs
    /// the sessions takes for every message. A list taken here is the faces as of one step of
    /// the registry; a face that comes or goes after is not in it.
    pub fn face_set(&self) -> Arc<Vec<TokioSession>> {
        self.lock().face_set.clone()
    }

    /// A Put on a key the caller declared, from options that stay the same for its stream
    /// ([`PublishOptions::plain_put_params`]), sent to every face with none of the per-message
    /// set-up of [`Self::publish_declared_all`]: no clone of the options, no list of faces
    /// built, no metadata bundle, no loopback leg.
    ///
    /// `None` when the put is not plain HERE, and nothing has been sent: this node's own
    /// subscriber wants it (the loopback leg then has work that only the general publish
    /// does), a face stamps what it sends (so the put would carry a timestamp), or a face's lane
    /// is closed (a policy that judges it, a namespace that rewrites its key). The caller then
    /// takes [`Self::publish_declared_all`], which does all of it. `Some` is what that call would
    /// have answered.
    pub fn put_plain_declared(
        &self,
        keyexpr: &str,
        mapping_id: ExprId,
        payload: &[u8],
        params: &wz_runtime_tokio::session::PlainPutParams,
    ) -> Option<Result<usize, FanoutError>> {
        if params.destination.allows_local() && self.local.has_local_delivery_for(keyexpr) {
            return None;
        }
        let targets = self.fan_targets();
        self.put_plain_to(&targets, keyexpr, mapping_id, payload, params)
    }

    /// [`Self::put_plain_declared`] for a publisher that has a write filter
    /// ([`Self::declare_write_filter`]): the filter's answer and the faces are read in ONE
    /// step of the registry rather than two, when the filter's kept answer is still the
    /// current one, which is every put but the first after a declaration changed.
    ///
    /// [`FilteredPut::Suppressed`] is the filter saying nothing matches, with nothing sent;
    /// [`FilteredPut::Sent`] is what [`Self::put_plain_declared`] answered `Some`;
    /// [`FilteredPut::NotPlain`] is its `None`, and nothing has been sent.
    ///
    /// A DEBUG build always asks the filter the long way round
    /// ([`Self::write_filter_active`] checks its kept answer against the registries'), so
    /// every test that runs with real faces still tests the counters.
    ///
    /// A session that holds a group (open-debt item 913) answers [`FilteredPut::NotPlain`]
    /// unless the filter holds the put back ([`Self::write_filter_holds_back`]): the lane
    /// writes unicast faces only, so the general publish that follows reaches the group.
    /// zenoh-pico writes to a multicast transport whatever its write filter says unless its
    /// multicast declarations are on (`vendor/zenoh-pico/src/api/api.c` @
    /// `session->_tp._type == _Z_TRANSPORT_MULTICAST_TYPE ||`), when the group's answer holds
    /// the put back as a peer's does.
    pub fn put_plain_filtered(
        &self,
        filter: FilterId,
        payload: &[u8],
        params: &wz_runtime_tokio::session::PlainPutParams,
    ) -> FilteredPut {
        self.put_filtered_plain(filter, payload, Some(*params))
    }

    /// State how a write of the entity holding write filter `filter` that brings nothing of its
    /// own goes the plain way: kept in the filter's row, read by [`Self::put_kept_plain`].
    pub fn keep_write_filter_plain(
        &self,
        filter: FilterId,
        plain: Option<(wz_runtime_tokio::session::PlainPutParams, ExprId)>,
    ) {
        if let Some(entry) = self.lock().filters.iter_mut().find(|e| e.id == filter) {
            entry.plain = plain;
        }
    }

    /// [`Self::put_plain_filtered`] for a write that brings nothing of its own, sent the plain way
    /// the filter's row keeps, read in the same step of the registry as the filter's kept answer;
    /// [`FilteredPut::NotPlain`], nothing sent, when the row keeps none.
    pub fn put_kept_plain(&self, filter: FilterId, payload: &[u8]) -> FilteredPut {
        self.put_filtered_plain(filter, payload, None)
    }

    /// What the row of write filter `filter` keeps for a write of its entity: its key, the
    /// declaration its writes name the whole key by (`0` for the literal), and the plain form it
    /// keeps; `None` for a filter the registry holds no more.
    fn filter_put(&self, filter: FilterId) -> Option<FilterPut> {
        let guard = self.lock();
        let entry = guard.filters.iter().find(|e| e.id == filter)?;
        Some(FilterPut {
            keyexpr: Arc::clone(&entry.keyexpr),
            plane: entry.plane,
            mapping_id: entry.mapping_id,
            plain: entry.plain,
            links: entry.links,
        })
    }

    /// A write of the entity holding write filter `filter`, sent the general way with `opts`:
    /// nothing when the filter holds it back ([`Self::write_filter_holds_back`]) or is one the
    /// registry holds no more, whose entity is gone; else published on the key the filter's row
    /// keeps, named on the wire as the row names it, to the faces and groups the session's
    /// `write-filter-scope` sends it to (`Self::filter_match`).
    pub fn publish_through_filter(
        &self,
        filter: FilterId,
        payload: &[u8],
        opts: &PublishOptions,
    ) -> FilteredPut {
        if self.write_filter_holds_back(filter) {
            return FilteredPut::Suppressed;
        }
        let Some(FilterPut {
            keyexpr,
            plane,
            mapping_id,
            links,
            ..
        }) = self.filter_put(filter)
        else {
            return FilteredPut::Suppressed;
        };
        let wire = if mapping_id == 0 {
            WireKey::literal()
        } else {
            WireKey::aliased_tail(mapping_id, 0)
        };
        // A write that states no set of its own goes by the set its entity is limited to.
        let limited;
        let opts = if !opts.links.is_restricted() && links.is_restricted() {
            limited = opts.clone().with_links(links);
            &limited
        } else {
            opts
        };
        FilteredPut::Sent(self.publish_on_wire_to(
            self.filter_match(plane, &keyexpr),
            &keyexpr,
            &wire,
            payload,
            opts,
        ))
    }

    /// What a write of the entity whose write filter counts `plane` on `keyexpr` is sent by under
    /// the session's `write-filter-scope`: `Some` under `link`, which sends it only to the faces
    /// and groups [`FilterMatch`] keeps; `None` under `session` and `off`, which send it to every
    /// face and group its options allow.
    pub(crate) fn filter_match<'k>(
        &self,
        plane: FilterPlane,
        keyexpr: &'k str,
    ) -> Option<FilterMatch<'k>> {
        (self.session_policy.write_filter_scope() == WriteFilterScope::Link)
            .then_some(FilterMatch { plane, keyexpr })
    }

    /// What write filter `filter` counts and on which key, when the session's
    /// `write-filter-scope` is `link` and the registry holds the filter: what a get of the querier
    /// holding it is asked by ([`QueryReach::matching`]). `None` under `session` and `off`,
    /// and for a filter gone, whose get then goes to every link, as a write of a filter gone does.
    #[cfg(feature = "query")]
    pub(crate) fn filter_reach(&self, filter: FilterId) -> Option<(FilterPlane, Arc<str>)> {
        if self.session_policy.write_filter_scope() != WriteFilterScope::Link {
            return None;
        }
        let guard = self.lock();
        let entry = guard.filters.iter().find(|e| e.id == filter)?;
        Some((entry.plane, Arc::clone(&entry.keyexpr)))
    }

    /// The body of [`Self::put_plain_filtered`] and [`Self::put_kept_plain`]: the plain form
    /// given (named by the declaration the row keeps), or the one the row keeps, on the key the row
    /// keeps.
    fn put_filtered_plain(
        &self,
        filter: FilterId,
        payload: &[u8],
        given: Option<wz_runtime_tokio::session::PlainPutParams>,
    ) -> FilteredPut {
        let scope = self.session_policy.write_filter_scope();
        // The kept answer is the filter's for the whole session, which is all `session` asks.
        #[cfg(all(target_has_atomic = "64", not(debug_assertions)))]
        if scope == WriteFilterScope::Session {
            let kept = {
                let guard = self.lock();
                let targets = guard.fan_targets();
                // A session with a group takes the long way below, which asks the filter
                // outside this lock.
                if targets.has_groups() {
                    None
                } else {
                    guard
                        .filters
                        .iter()
                        .find(|e| e.id == filter)
                        // A filter that counts the session's own entities has no kept answer
                        // for them; it is asked the long way, which reads them. One whose entity
                        // is limited to a set is not plain, as the long way answers.
                        .filter(|entry| !entry.count_local && !entry.links.is_restricted())
                        .and_then(|entry| {
                            let plain = given
                                .map(|params| (params, entry.mapping_id))
                                .or(entry.plain);
                            let token = guard.filter_token(entry.plane)?;
                            let kept = entry.cache?;
                            ((kept.generation, kept.epoch_sum) == token).then_some((
                                kept.inactive,
                                targets,
                                plain,
                                Arc::clone(&entry.keyexpr),
                            ))
                        })
                }
            };
            if let Some((inactive, targets, plain, keyexpr)) = kept {
                if inactive {
                    return FilteredPut::Suppressed;
                }
                let Some((params, mapping_id)) = plain else {
                    return FilteredPut::NotPlain;
                };
                return self
                    .put_plain_after_filter(&targets, &keyexpr, mapping_id, payload, &params);
            }
        }
        // A filter the registry holds no more has no entity to write for.
        let Some(FilterPut {
            keyexpr,
            plane,
            mapping_id: declared,
            plain: kept,
            links,
        }) = self.filter_put(filter)
        else {
            return FilteredPut::Suppressed;
        };
        // The plain lane writes every face, so a write of an entity limited to a set is not plain:
        // the general publish that follows sends it on the set alone (`publish_through_filter`).
        if links.is_restricted() {
            return FilteredPut::NotPlain;
        }
        // Under `link` the faces and groups the write does not go to are left out first; a group
        // whose members declare nothing stays, and takes the write to the general publish.
        let targets = match self.filter_match(plane, &keyexpr) {
            Some(matching) => matching.narrow(&self.fan_targets()),
            None => self.fan_targets(),
        };
        // Under `off` the filter holds nothing back.
        let holds = scope != WriteFilterScope::Off;
        if targets.has_groups() {
            if holds && !targets.has_unasked_groups() && self.write_filter_active(filter) {
                return FilteredPut::Suppressed;
            }
            return FilteredPut::NotPlain;
        }
        if holds && self.write_filter_active(filter) {
            return FilteredPut::Suppressed;
        }
        let Some((params, mapping_id)) = given.map(|params| (params, declared)).or(kept) else {
            return FilteredPut::NotPlain;
        };
        self.put_plain_after_filter(&targets, &keyexpr, mapping_id, payload, &params)
    }

    /// The part of [`Self::put_plain_declared`] that follows the filter, on faces already read.
    fn put_plain_after_filter(
        &self,
        targets: &FanTargets,
        keyexpr: &str,
        mapping_id: ExprId,
        payload: &[u8],
        params: &wz_runtime_tokio::session::PlainPutParams,
    ) -> FilteredPut {
        if params.destination.allows_local() && self.local.has_local_delivery_for(keyexpr) {
            return FilteredPut::NotPlain;
        }
        match self.put_plain_to(targets, keyexpr, mapping_id, payload, params) {
            Some(sent) => FilteredPut::Sent(sent),
            None => FilteredPut::NotPlain,
        }
    }

    /// The wire legs of [`Self::put_plain_declared`], on faces already read: `None` when one
    /// of them stamps what it sends, or when the session holds a group (open-debt item 913),
    /// which only the general publish reaches.
    fn put_plain_to(
        &self,
        targets: &FanTargets,
        keyexpr: &str,
        mapping_id: ExprId,
        payload: &[u8],
        params: &wz_runtime_tokio::session::PlainPutParams,
    ) -> Option<Result<usize, FanoutError>> {
        if targets.has_groups() {
            return None;
        }
        let sessions = &targets.faces;
        // A node that states a traffic policy sends through the general publish: this lane writes
        // the frame without building the message a verdict reads, so the policy's egress half
        // (an ACL deny, a size cap, a rate) would never be asked. Every caller of the lane goes
        // through here, which is why the test is here and not in each of them. (The session
        // refuses the lane too, for a caller that did not ask: `Session::publish_plain_declared`.)
        if self.has_policy() {
            return None;
        }
        if params.destination.allows_remote() {
            // Asked of every face before any is sent to, so that a put is sent plain to all of
            // them or to none: a face that stamps what it publishes, or whose lane is closed (a
            // policy of its own, a namespace that rewrites the key), takes the general publish
            // for the whole fan-out.
            if sessions
                .iter()
                .any(|session| session.stamps_publishes() || !session.plain_put_lane_open())
            {
                return None;
            }
            // Each face's send is a leg as the general fan-out's is: a put a face took is sent,
            // whatever another face did, and one no face took is answered by the first failure.
            // Nothing of this session hears a plain put, so it is told under either value of
            // `send-without-link`.
            let mut legs = LegTally::default();
            for session in sessions.iter() {
                if session.peer_wants_no_put_on(keyexpr) {
                    continue;
                }
                let sent = session.publish_plain_declared(keyexpr, mapping_id, payload, params);
                legs.leg(Leg::of_publish(sent.map(|()| 0)));
            }
            if let Some(failed) = legs.unsent() {
                return Some(Err(failed));
            }
        }
        // The loopback leg ran for nobody (nothing here wants the put), as the general
        // publish's would have found.
        Some(Ok(0))
    }

    /// A snapshot of every connected face's session PAIRED with its re-arm
    /// signal — what [`Self::fan_query`] iterates.
    ///
    /// Paired rather than looked up per face afterwards because the two must
    /// come from the same snapshot: a face that leaves the registry between the
    /// two reads would otherwise have its query issued and its wake never
    /// notified.
    pub fn face_sessions_with_wake(&self) -> Vec<(TokioSession, Arc<Notify>)> {
        Self::faces_with_wake(&self.lock())
    }

    /// The fan-out every get shares, the query half of the publish fan-out: the wire leg
    /// to each face, then to each group the session joined whose ABI asks gets on it
    /// ([`crate::drive::GroupDeclarations::asks_queries`]), then the local leg ONCE on
    /// the local plane (`Self::local`), each only where `destination` admits it.
    ///
    /// A C session's queryable is declared on every face AND on the plane, so an `Any`
    /// get handed to each face would run its one handler once per face, and at zero
    /// faces there would be no local leg at all. Both ABIs issued their gets through
    /// their own copy of this loop, and the pico copy had exactly that defect (open-debt
    /// item 914): it is one function so the two cannot disagree again.
    ///
    /// `issue` makes the one call a leg is, through the [`QueryLeg`] it is handed, and
    /// answers the leg's request id when it issued one. Each issued leg is recorded
    /// against `fan`; a token cancelled mid-fan stops the loop at that leg (its own undo
    /// has then already run) and no later leg is issued. Each face's drive loop, and each
    /// group's sweep, is woken after its leg, issued or not, so it re-arms on the deadline
    /// just registered: without it a silent session sweeps the get only at its next wake.
    /// The plane's drain is woken after the local leg, for what a local queryable's
    /// handler stages on it; the loopback replies and the final are finalised inside
    /// `Session::query`.
    pub fn fan_query(
        &self,
        destination: Locality,
        reach: QueryReach<'_>,
        fan: Option<&TokenLink>,
        mut issue: impl FnMut(QueryLeg<'_>) -> Option<wz_session_core::wire_id::RequestId>,
    ) {
        let links = reach.links;
        let target = reach.target_peer;
        let matching = reach.matching;
        // `false` when the token cancelled while the fan was running.
        let mut issue_recorded = |leg: QueryLeg<'_>| -> bool {
            match (issue(leg), fan) {
                (Some(rid), Some(fan)) => crate::fan_undo::record(fan, leg.canceller(rid)),
                _ => true,
            }
        };
        if destination.allows_remote() {
            let targets = self.query_targets();
            for QueryFace {
                session,
                revised,
                slot,
                peer,
            } in targets.faces
            {
                // A query limited to some links is not asked on the others.
                if !links.allows(slot) {
                    continue;
                }
                // A query addressed to a node is asked on that node's link only. A node that
                // has no link leaves no leg, and the query is not widened to the others.
                if target.is_some_and(|zid| peer.as_deref() != Some(zid)) {
                    continue;
                }
                // A querier's get under `write-filter-scope = link` is asked only of a face whose
                // peer declared a queryable its filter counts.
                if matching.is_some_and(|matching| !matching.face(&session)) {
                    continue;
                }
                if !issue_recorded(QueryLeg::Face(&session)) {
                    return;
                }
                revised.notify_one();
            }
            // A group is asked by a query whose links name its slot. It is no one node's link,
            // so an addressed query skips it, and so does every query on a group the calling
            // ABI's upstream asks none on.
            #[cfg(feature = "multicast-transport")]
            for group in targets.groups.iter().filter(|group| {
                links.allows(group.slot)
                    && target.is_none()
                    && group.declarations.asks_queries()
                    && matching.is_none_or(|matching| matching.group(group))
            }) {
                if !issue_recorded(QueryLeg::Group(&group.session)) {
                    return;
                }
                group.revised.notify_one();
            }
        }
        // The session's own plane is not the node a query is addressed to.
        if destination.allows_local() && target.is_none() {
            // The local leg is cancellable like a face's; nothing follows it, so a cancel
            // that raced it has nothing further to stop.
            let _ = issue_recorded(QueryLeg::Local(&self.local));
            self.local_wake.notify_one();
        }
    }

    /// The faces and the groups a get's wire legs go to, read in ONE step of the registry:
    /// a face or a group that leaves between two reads would otherwise have its leg issued
    /// and its wake never notified.
    fn query_targets(&self) -> QueryTargets {
        let guard = self.lock();
        QueryTargets {
            faces: guard
                .faces
                .iter()
                .map(|(id, face)| QueryFace {
                    session: face.session.clone(),
                    revised: face.revised.clone(),
                    slot: link_slot_of_face(*id),
                    peer: face.peer_zid.clone(),
                })
                .collect(),
            #[cfg(feature = "multicast-transport")]
            groups: guard.mcast_set.clone(),
        }
    }

    /// Every face's session with its re-arm signal, from the registry as `guard` holds it.
    fn faces_with_wake(guard: &Inner) -> Vec<(TokioSession, Arc<Notify>)> {
        guard
            .faces
            .values()
            .map(|face| (face.session.clone(), face.revised.clone()))
            .collect()
    }

    /// Face `id`'s drive-loop re-arm signal (see `FaceEntry::revised`).
    pub fn deadline_revised(&self, id: u64) -> Option<Arc<Notify>> {
        self.lock().faces.get(&id).map(|face| face.revised.clone())
    }

    /// Face `id` as its drive holds it, from the moment it is registered until the drive ends
    /// ([`FaceHandle`]); `None` for a face the registry does not hold.
    pub fn face_handle(self: &Arc<Self>, id: u64) -> Option<FaceHandle> {
        let session = self
            .lock()
            .faces
            .get(&id)
            .map(|face| face.session.clone())?;
        Some(FaceHandle {
            shared: Arc::clone(self),
            session,
            id,
        })
    }

    /// Allocate the next session-scope ENTITY id (R311y559).
    ///
    /// The `eid` half of the `(zid, eid)` global id `z_publisher_id` /
    /// `z_querier_id` and their advanced siblings report. Allocated at DECLARE
    /// and held by the handle, never re-derived per call: upstream's id is
    /// stable for a handle's whole life, and a counter read per accessor would
    /// hand back a different answer each time it was asked.
    ///
    /// `None` once the session has handed out every `u32` entity id, which
    /// refuses the declaration that asked.
    pub fn next_entity_id(&self) -> Option<EntityId> {
        self.lock().take_entity_id()
    }

    /// The session's own clock in whole milliseconds, monotonic: the one its periodic jobs run on.
    pub fn now_ms(&self) -> u64 {
        use wz_runtime_core::TimeSource as _;
        self.clock.now_monotonic_ms()
    }

    /// How this session walks a side subscription's deliveries through the column its route names.
    #[cfg(feature = "advanced")]
    pub(crate) fn router(&self) -> crate::column::Router {
        /// The session at `engine`'s clock.
        ///
        /// # Safety
        /// `engine` is a session that stands.
        unsafe fn now_of(engine: *const ()) -> u64 {
            // SAFETY: the caller's.
            unsafe { &*engine.cast::<SharedSession>() }.now_ms()
        }
        // SAFETY: the session's clock is read from any thread, and a row's callback is called only
        // while the session that holds the row stands.
        unsafe { crate::column::Router::new(core::ptr::from_ref(self).cast(), now_of) }
    }

    /// Run `tick` every `period_ms` in a task of the `net` runtime, on the session's clock, until
    /// it answers `false` or [`Self::stop_ticker`] is called with the id returned.
    #[cfg(feature = "advanced")]
    pub fn start_ticker(&self, period_ms: u64, tick: wz_capi_port::Tick) -> u64 {
        let id = self
            .next_ticker_id
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        // The task runs the job through its hold, which the stop waits on, and holds nothing of
        // the job itself.
        let held = crate::held_job::HeldJob::of(tick);
        let runs = Arc::clone(&held);
        let task = wz_runtime_tokio::periodic::spawn_periodic_ms(
            Arc::clone(self.local.clock()),
            period_ms,
            Arc::new(move || runs.run()),
        );
        self.tickers
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .insert(id, (task, held));
        id
    }

    /// End the periodic job `id`, outside the table's lock: once a run in flight has ended and the
    /// job has been let go of, unless this thread is inside that run or a delivery of the session
    /// ([`wz_capi_port::Tickers::stop_ticker`]); then its task is aborted.
    #[cfg(feature = "advanced")]
    pub fn stop_ticker(&self, id: u64) {
        let job = self
            .tickers
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .remove(&id);
        if let Some((task, held)) = job {
            held.stop(self.deliveries.delivers_here());
            drop(task);
        }
    }

    /// Record a C subscription in the SSOT and declare it on every live face of `links`, announced
    /// to every peer as `wire` and retracted naming `retraction` when the declaring ABI's
    /// reference library does (`None` retracts by id alone): the registry's half of the port's
    /// one declaration of a subscriber ([`wz_capi_port::SessionApi::declare_entity_on_wire`]).
    ///
    /// The SSOT entry is the LOCAL registration and is recorded whenever the
    /// node's half takes its row, mirroring pico: `_z_register_subscriber` records the
    /// subscription in the session tables first and its wire announce to peers
    /// is best-effort after (`~/zenoh-pico/src/net/primitives.c:209-248`). So a
    /// per-face wire declare that fails (a face mid-teardown) is ignored exactly
    /// as [`Self::face_up`] ignores a failed replay, and the SSOT entry persists
    /// so every FUTURE face still gets it. With no face yet (a listener before
    /// its first peer) this declares nothing on the wire and still records the
    /// entry — pico's declare-before-peer.
    ///
    /// A subscriber limited to the links of `links`
    /// (policy `entity-link-restriction`) is declared to the nodes behind those links
    /// only, so it hears nothing that arrives over the others, and a link that comes up later
    /// is declared to only if its slot is named. The local plane is not a link and always
    /// holds it. A multicast group is joined when the set names its group slot, as a link is.
    /// The id it is declared under is its row's, which the node's half numbers from the node's
    /// count: the one id the program is handed, every link is told and the subscription is
    /// undeclared by.
    ///
    /// Refused, recording and sending nothing, by its cause: a declaration its key names with no
    /// room for one more holder (`Self::hold_entry`); or by the node's half, whose subscriber table
    /// has no room for its row (the session's `MAX_SUBSCRIPTIONS`) or no id left to number it by.
    /// Every `_on_links` declaration of this registry answers so.
    pub(crate) fn declare_subscriber_on_links(
        &self,
        keyexpr: String,
        wire: WireKey,
        allowed_origin: Locality,
        links: LinkRestriction,
        retraction: Option<RetractionKey>,
        sink: SubscriberSink,
    ) -> Result<wz_capi_port::Declared<SubId>, wz_capi_port::Refusal> {
        // Opened before the lock, so an early return runs what was staged after the lock is gone.
        let staging = self.local.registration_staging();
        let mut guard = self.lock();
        let held = Self::hold_entry(
            &mut guard,
            declarations_named(&wire, retraction),
            declaration_handed(&wire),
        )?;
        wz_runtime_tokio::route_trace(format_args!(
            "peer {} declares subscriber key={keyexpr} to faces {:?}",
            zid_text(&self.zid),
            guard
                .faces
                .keys()
                .copied()
                .filter(|face| links.allows(link_slot_of_face(*face)))
                .collect::<Vec<_>>(),
        ));

        // R311y557 — the LOCAL PLANE is in this walk, which is what makes an
        // in-process put reach this subscriber whether or not a peer exists.
        // Its `allowed_origin` is the caller's own, so a `Remote`-only
        // subscriber still refuses its own session's put — the filter is
        // applied by the registry, not by which registry holds it.
        //
        // R2580 — and it is in the walk rather than in a second block after it.
        // The second block is what the other six planes did not have.
        let options = SubscribeOptions::default()
            .with_allowed_origin(allowed_origin)
            .with_retraction_naming(retraction.map(|key| RetractionName::of(key, &keyexpr)))
            .with_links(RowLinks::of(links));
        // The entry's row, registered once in the node's half through the plane: every face is
        // opened over that half, so the row hears each link its restriction admits. Each link the
        // restriction names is then told of it, the plane's as a face's; a link that refuses the
        // announcement goes untold and the row stays, for the links that took it.
        let registered = match guard.local_face.as_ref() {
            Some(plane) => plane
                .session
                .register_subscriber_row_watched(
                    &keyexpr,
                    options,
                    sink(),
                    reception_watch(self.zid),
                )
                .map_err(wz_capi_port::Refusal::from),
            // The plane is there from the session's making to its end (`Inner::local_face`).
            None => Err(wz_capi_port::Refusal::Closed),
        };
        // The row is the declaration: every face reaches it in the node's half and holds none of
        // its own, so a declaration the half has no room for is refused by its cause, and not kept
        // where nothing delivers to it or announces it.
        let row = match registered {
            Ok(row) => row,
            Err(refused) => {
                drop(guard);
                self.release_named(held);
                return Err(refused);
            }
        };
        let id = row.id().entity_id();
        for face in guard.declaration_targets_on(links) {
            if let Some(sub) = announce_subscriber_on(&face.session, &row, &keyexpr, &wire) {
                face.subs.insert(id, sub);
            }
        }
        let entry = SubEntry {
            held,
            id,
            keyexpr,
            allowed_origin,
            links,
            wire,
            #[cfg(feature = "multicast-transport")]
            retraction,
            #[cfg(feature = "multicast-transport")]
            sink,
            row: Some(row),
            loan: Box::new(wz_session_core::session_tables::KeyLoan::zero()),
        };
        // Open-debt item 913 — and on every group the session joined that its links allow, by
        // the literal.
        #[cfg(feature = "multicast-transport")]
        Self::subscribe_on_groups(&mut guard, &entry);
        // SAFETY: the loan is the entry's, lent to no one yet; the text is the entry's heap buffer,
        // which stays where it is when the entries move and goes with the entry.
        unsafe { lend_entry_key(&guard.tables, &entry.loan, &entry.keyexpr, entry.held) };
        guard.subs.push(entry);
        drop(guard);
        // The row re-judged the half's matching watches as it was registered: the listeners
        // that count the session's own subscribers hear it on this thread.
        self.local.drain_registration_fires(staging);
        Ok(wz_capi_port::Declared { id })
    }

    /// Record a C matching listener in the SSOT and install it on every live
    /// face, delivering the CURRENT session verdict if it is already `true`.
    ///
    /// ## One verdict for the node
    ///
    /// A C program holds ONE `z_owned_matching_listener_t` and asks one
    /// question: does anybody out there subscribe to what I publish. The faces
    /// share the node's half, and the listener's one watch there matches while
    /// any face's peer declares what it watches: peer B undeclaring its
    /// subscriber while peer A is still subscribed tells C nothing, as pico's one
    /// write-filter context does (`src/net/filtering.c`), and the verdict moves
    /// only when the union does.
    ///
    /// ## Registration happens OUTSIDE the registry lock
    ///
    /// A registration that already matches delivers its `true` before it
    /// returns (pico's fire-before-insert), so registering under the lock would
    /// run a C callback while holding the mutex every `z_declare_*` needs, and
    /// that callback is entitled to declare. The row is registered first, and
    /// the entry is filed and the faces asked in one short critical section.
    pub fn declare_matching_listener(&self, keyexpr: String, sink: MatchingSink) -> MatchId {
        self.declare_plane_matching_listener(FilterPlane::Subscribers, keyexpr, sink, false)
    }

    /// The matching listener of everything else: it counts what a write filter on `plane`
    /// counts — the subscribers, or the queryables (only complete ones when `plane` requires
    /// it) — and, with `count_local`, the session's own too: zenoh-pico's matching status
    /// with its local switch on, for an entity whose locality admits session-local traffic.
    /// pico's matching listener is its entity's write filter's callback
    /// (`vendor/zenoh-pico/src/net/filtering.c` @ `_z_write_filter_ctx_update_state`), so it
    /// counts what that filter counts. A face that comes up later is asked for what the
    /// listener's row counts.
    ///
    /// A listener that counts the session's own entities is given their verdict as it is
    /// registered, and again by every local declaration that moves it, on the declaring thread.
    pub fn declare_plane_matching_listener(
        &self,
        plane: FilterPlane,
        keyexpr: String,
        sink: MatchingSink,
        count_local: bool,
    ) -> MatchId {
        // What the peers declare always counts for this form of the call, and the session's own
        // entities when `count_local` says so, by the origin each accepts.
        self.declare_matching_listener_counting(
            plane,
            keyexpr,
            sink,
            if count_local && self.counts_own(plane) {
                Locality::Any
            } else {
                Locality::Remote
            },
            false,
            None,
        )
    }

    /// The matching listener of write filter `filter`: what it counts, on its key and with its
    /// count of the session's own, as the filter was declared, and retired with the filter, as
    /// zenoh-pico's listener is a callback of its entity's filter
    /// (`vendor/zenoh-pico/src/net/filtering.c` @ `_z_write_filter_ctx_add_callback`).
    /// [`wz_capi_port::Refusal::Closed`] when no filter is `filter`, `sink` let go of.
    pub fn declare_filter_matching_listener(
        &self,
        filter: FilterId,
        sink: MatchingSink,
    ) -> Result<MatchId, wz_capi_port::Refusal> {
        let (plane, keyexpr, counted) = self
            .write_filter_facts(filter)
            .ok_or(wz_capi_port::Refusal::Closed)?;
        Ok(self.declare_matching_listener_counting(
            plane,
            keyexpr,
            sink,
            counted,
            false,
            Some(filter),
        ))
    }

    /// The matching listener of an entity whose `locality` says whose declarations count:
    /// the peers' (`Remote`), the session's own (`SessionLocal`) or both (`Any`), which is what
    /// upstream's matching status asks of an entity by the destination it was declared with.
    /// A listener of the session's own entities alone installs no watch on any face.
    pub fn declare_matching_listener_in(
        &self,
        plane: FilterPlane,
        keyexpr: String,
        sink: MatchingSink,
        locality: Locality,
    ) -> MatchId {
        self.declare_matching_listener_counting(plane, keyexpr, sink, locality, true, None)
    }

    /// The listener of [`Self::declare_matching_listener_in`] and of
    /// [`Self::declare_plane_matching_listener`], which differ in whether the session's own
    /// entities count whatever origin each accepts and a peer's queryable only by inclusion
    /// (`upstream_rule`, zenoh's Rust session) or by the origin and by intersection (zenoh-pico's).
    fn declare_matching_listener_counting(
        &self,
        plane: FilterPlane,
        keyexpr: String,
        sink: MatchingSink,
        locality: Locality,
        upstream_rule: bool,
        filter: Option<FilterId>,
    ) -> MatchId {
        let deliveries = self.deliveries;
        let callback =
            move |status: MatchingStatus| deliveries.within(|| sink.call(status.matching));
        // No lock is held: a registration that already matches calls the C closure before it
        // returns, and the closure may declare.
        let row = register_listener_row(
            plane,
            &self.local,
            &keyexpr,
            locality,
            upstream_rule,
            callback,
        );
        let count_remote = locality.allows_remote();
        // Each face asked casts its peer's vote from what that peer declared already, which may
        // flip the listener: the fire is staged while the lock is held and run on this thread once
        // it is let go of, so the listener has heard the verdict when the call returns.
        let staging = self.local.registration_staging();
        let mut guard = self.lock();
        let id = guard.next_match_id;
        guard.next_match_id = guard.next_match_id.wrapping_add(1);
        if let (true, Some(row)) = (count_remote, &row) {
            // Asking a peer calls no callback, so it is made under the lock; a face that comes up
            // later is asked by its replay.
            for face in guard.faces.values_mut() {
                if let Ok(announced) = face.session.announce_matching_row(row) {
                    face.matches.insert(id, announced);
                }
            }
        }
        guard.matches.push(MatchEntry {
            id,
            count_remote,
            row,
            filter,
        });
        drop(guard);
        self.local.drain_registration_fires(staging);
        id
    }

    /// The QUERIER-side twin of [`Self::declare_matching_listener`]: watch for
    /// remote QUERYABLES rather than remote subscribers.
    ///
    /// R311y528 — the publisher half shipped at R311y527 and this one did not,
    /// which left `z_querier_get_matching_status` and the two
    /// `z_querier_declare_*_matching_listener` forms unexported while all 19
    /// publisher-side names were present. That asymmetry is the exact shape the
    /// matching module's own header warns about, and it went unnoticed because
    /// the ranking was by PROGRAMS BLOCKED and no upstream example calls the
    /// querier form.
    ///
    /// Everything else (the one watch over every face, the registration outside
    /// the lock, the calls one at a time) is shared with the publisher path by
    /// construction: the only difference is which declaration the row is made
    /// through.
    ///
    /// `complete_required` is a querier whose target is `ALL_COMPLETE`: only a complete
    /// queryable matches it, as zenoh's querier asks
    /// (`zenoh/src/api/querier.rs` @ `self.target == QueryTarget::AllComplete,`).
    pub fn declare_querier_matching_listener(
        &self,
        keyexpr: String,
        sink: MatchingSink,
        complete_required: bool,
    ) -> MatchId {
        self.declare_plane_matching_listener(
            FilterPlane::Queryables { complete_required },
            keyexpr,
            sink,
            false,
        )
    }

    /// The SESSION's matching verdict for a QUERIER's `keyexpr` (pico
    /// `z_querier_get_matching_status`): `true` when any connected peer has a
    /// matching QUERYABLE, or this session itself declared one — a complete one
    /// when `complete_required`, as [`Self::declare_querier_matching_listener`]
    /// counts. The publisher twin is [`Self::has_matching`].
    ///
    /// R2579 — over [`Self::matching_planes`], not `face_sessions`: the doc on
    /// that method carries the measurement, and the clause this sentence used to
    /// open with ("ANY connected peer") was the defect written down.
    pub fn has_matching_queryable(&self, keyexpr: &str, complete_required: bool) -> bool {
        self.matching_planes().into_iter().any(|session| {
            session
                .declare_querier(keyexpr.to_owned(), querier_watching(complete_required))
                .get_matching_status()
                .matching
        })
    }

    /// The SESSION's matching verdict for `keyexpr` (pico
    /// `z_publisher_get_matching_status`): `true` when any connected peer has a
    /// matching subscriber, or this session itself declared one.
    ///
    /// The OR is the same aggregation [`Self::declare_matching_listener`]
    /// delivers, computed fresh here rather than read off a listener's cached
    /// state — so the poll answers correctly for a publisher that never declared
    /// a listener at all, and cannot disagree with one that did.
    ///
    /// ⚠ R2579 — it CAN still disagree with one, and in one direction only:
    /// this poll now reads [`Self::matching_planes`] while
    /// `declare_plane_matching_listener` still installs per FACE, so a
    /// session-local subscriber with no peer connected is seen by the poll and
    /// not by the listener. Closing that is the same repair applied to the
    /// watch, and it needs a measurement this round did not take: whether the
    /// runtime's own `matching_watches` re-evaluates on a session-LOCAL
    /// declaration at all, since its documented re-evaluation arms are the
    /// REMOTE `DeclSubscriber` / `UndeclSubscriber` ones.
    ///
    /// Sessions are snapshotted out of the lock before being consulted, the
    /// same discipline as every other fan-out here: `get_matching_status` takes
    /// the face's observer mutex, and taking it under the registry lock would
    /// invert the two locks' order against the drive thread.
    pub fn has_matching(&self, keyexpr: &str) -> bool {
        self.matching_planes().into_iter().any(|session| {
            session
                .declare_publisher(keyexpr.to_owned(), PublishOptions::put())
                .get_matching_status()
                .matching
        })
    }

    /// Whether anything `plane` counts matches `keyexpr`, from the declarations `locality` admits:
    /// the session's own (`SessionLocal`), the peers' (`Remote`), or either (`Any`). The one-shot
    /// twin of [`Self::declare_matching_listener_in`], read fresh from the registries and so
    /// never at odds with what a listener of the same locality last said.
    ///
    /// The sessions are snapshotted out of the lock before they are consulted, as everywhere here.
    pub fn matching_verdict(&self, plane: FilterPlane, keyexpr: &str, locality: Locality) -> bool {
        if locality.allows_local()
            && self.counts_own(plane)
            && self.lock().local_entity_matches(plane, keyexpr, true)
        {
            return true;
        }
        if !locality.allows_remote() {
            return false;
        }
        self.face_sessions().iter().any(|session| match plane {
            FilterPlane::Subscribers => session.remote_subscribers_match(keyexpr, Locality::Remote),
            FilterPlane::Queryables { complete_required } => session.remote_queryables_match_by(
                keyexpr,
                Locality::Remote,
                complete_required,
                true,
            ),
        })
    }

    /// The question a write filter on `keyexpr` asks every face, `ask` being how its caller
    /// names the key, kept as a form of the filter's own: a publisher's under the `aggregation/publishers` aggregate that includes
    /// the key, else as asked. See [`FilterAsk`].
    fn filter_ask(&self, plane: FilterPlane, keyexpr: &str, ask: InterestAsk<'_>) -> FilterAsk {
        let aggregate = match plane {
            FilterPlane::Subscribers => self.aggregation.publisher_aggregate(keyexpr),
            FilterPlane::Queryables { .. } => None,
        };
        match aggregate {
            Some(aggregate) => FilterAsk {
                key: aggregate.to_owned(),
                form: InterestForm {
                    mapping_id: 0,
                    suffix: Some(aggregate.to_owned()),
                    aggregate: false,
                },
            },
            None => FilterAsk {
                key: keyexpr.to_owned(),
                form: ask.to_form(),
            },
        }
    }

    /// Declare a WRITE FILTER — zenoh-pico's `_z_write_filter_create`, which a
    /// publisher or querier does once, at declare.
    ///
    /// `ask` is how every peer is asked what the filter counts, or `None` to ask
    /// none of them (a pico peer with no router among its peers asks nobody); the
    /// entry is replayed onto every
    /// face that comes up later, as each other declaration here is. The filter
    /// reads what peers DECLARE, so it needs no callback: [`Self::write_filter_active`]
    /// answers from the registries, and keeps the answer only together with the
    /// counters that say whether those registries have changed since, which is
    /// why it cannot drift from what the peers said.
    ///
    /// The local plane is not asked. The session's own entities count when
    /// `destination`, where the filter's entity sends, admits them, which is zenoh-pico's local
    /// subscriber or queryable switch with an entity whose locality admits session-local
    /// traffic; its default build counts none (`Z_FEATURE_LOCAL_SUBSCRIBER` is 0). They are
    /// read off the declarations when the filter is asked, never cached. The peers' count unless
    /// the entity sends to its own session alone
    /// ([`wz_capi_port::SessionApi::declare_write_filter`]).
    ///
    /// Open-debt item 913 — the filter's Interest takes the session's next entity id, asked
    /// or not, as zenoh-pico's `_z_add_interest` takes it before it decides whether to send
    /// (`vendor/zenoh-pico/src/net/primitives.c` @ `intr._id = _z_get_entity_id(zn);`), and
    /// every group a filter asks ([`crate::drive::GroupDeclarations::asks_for_filters`]) is
    /// asked by that id for its members' declarations on `wire`, the key as the peers were
    /// told it. A group that comes up later is not asked: zenoh-pico opens its one transport
    /// before any entity, so it has no such moment. With no entity id left the filter is
    /// refused (`NoEntityId`) and nothing is asked; so it is (`KeyHoldsFull`) when the count of
    /// the declaration `wire` names, which the entry holds until the filter is undeclared, has no
    /// room.
    ///
    /// The subscribers a publisher's filter asks for are asked under the
    /// `aggregation/publishers` aggregate that includes its key, when one does, the key the
    /// face session's own publishers count their Interest under.
    pub fn declare_write_filter(
        &self,
        plane: FilterPlane,
        keyexpr: String,
        wire: &WireKey,
        ask: Option<InterestAsk<'_>>,
        destination: Locality,
    ) -> Result<wz_capi_port::Declared<FilterId>, wz_capi_port::Refusal> {
        let mut guard = self.lock();
        // The Interest's id is taken first, so a filter refused for want of an id leaves no filter
        // id spent either; with it the entry's hold of the declaration its key is named by, a
        // count with no room refusing the filter, or the hold the caller hands of it, which the
        // entry keeps as its own.
        let (interest_id, [held, _]) = Self::admit_entry(
            &mut guard,
            [wire.declared(), KeyexprRef::default()],
            declaration_handed(wire),
        )?;
        // The next id no entry holds, `0` passed over: the 32 bits of a `FilterId` come round only
        // after as many filters, and the entries held are fewer than the ids.
        let id = loop {
            guard.next_filter_id = guard.next_filter_id.wrapping_add(1);
            let id = guard.next_filter_id;
            if id != 0 && !guard.filters.iter().any(|entry| entry.id == id) {
                break id;
            }
        };
        // Under `write-filter-scope = off` no face and no group is asked: the deployment's peers
        // declare nothing, and its writes are not held back for an answer.
        let asks = self.session_policy.write_filter_scope() != WriteFilterScope::Off;
        #[cfg(feature = "multicast-transport")]
        if asks {
            Self::ask_filter_on_groups(
                &mut guard,
                id,
                u64::from(interest_id),
                plane,
                &keyexpr,
                wire,
            );
        }
        #[cfg(not(feature = "multicast-transport"))]
        let _ = interest_id;
        let ask = ask
            .filter(|_| asks)
            .map(|form| self.filter_ask(plane, &keyexpr, form));
        if let Some(ask) = &ask {
            for face in guard.faces.values_mut() {
                let hold = ask.hold(plane, &face.session);
                face.filters.insert(id, hold);
            }
        }
        // The text is the entry's heap buffer, which stays where it is when the entries move and
        // goes with the entry.
        let keyexpr: Arc<str> = Arc::from(keyexpr);
        let words = Box::new(wz_capi_port::FilterWords::new());
        // SAFETY: the loan is the entry's, lent to no one yet; the text is the entry's heap buffer.
        unsafe { lend_entry_key(&guard.tables, words.key_loan(), &keyexpr, [held, None]) };
        guard.filters.push(FilterEntry {
            id,
            plane,
            keyexpr,
            mapping_id: wire.mapping_id,
            ask,
            count_local: destination.allows_local() && self.counts_own(plane),
            count_peers: destination.allows_remote(),
            #[cfg(target_has_atomic = "64")]
            cache: None,
            plain: None,
            held,
            words,
            schema: None,
            links: LinkRestriction::Any,
        });
        Ok(wz_capi_port::Declared { id })
    }

    /// Limit every write of the entity holding write filter `id` that states no set of its own to
    /// `links` (a publisher's set): stated once, as the entity is declared. Whether the registry
    /// holds the filter; one it does not keeps nothing.
    pub fn limit_write_filter_links(&self, id: FilterId, links: LinkRestriction) -> bool {
        match self.lock().filters.iter_mut().find(|e| e.id == id) {
            Some(entry) => {
                entry.links = links;
                true
            }
            None => false,
        }
    }

    /// Keep `schema`, the schema of the encoding the entity holding write filter `id` was
    /// declared with, in the filter's entry, as given: stated once, as the entity is declared.
    pub fn keep_write_filter_schema(&self, id: FilterId, schema: Option<&[u8]>) {
        if let Some(entry) = self.lock().filters.iter_mut().find(|e| e.id == id) {
            entry.schema = schema.map(Box::from);
        }
    }

    /// The words the ABI keeps beside the entity holding write filter `id`
    /// ([`wz_capi_port::FilterWords`]), read where the entry's box keeps them: the loan of the
    /// entity's key, then its facts. `None` when no filter is `id`.
    fn filter_words<T>(
        &self,
        id: FilterId,
        read: impl FnOnce(&wz_capi_port::FilterWords) -> T,
    ) -> Option<T> {
        let guard = self.lock();
        guard
            .filters
            .iter()
            .find(|e| e.id == id)
            .map(|entry| read(&entry.words))
    }

    /// The words of the loan of the key of the entity holding write filter `id`, where the
    /// entry's box keeps them; `None` when no filter is `id`.
    pub(crate) fn filter_key_loan(
        &self,
        id: FilterId,
    ) -> Option<core::ptr::NonNull<[usize; KEY_LOAN_WORDS]>> {
        self.filter_words(id, wz_capi_port::FilterWords::loan)
    }

    /// The words of the facts the ABI keeps of the entity holding write filter `id`, where the
    /// entry's box keeps them; `None` when no filter is `id`.
    pub(crate) fn filter_facts(
        &self,
        id: FilterId,
    ) -> Option<core::ptr::NonNull<[u32; wz_session_core::session_tables::FILTER_FACTS_WORDS]>>
    {
        self.filter_words(id, wz_capi_port::FilterWords::facts)
    }

    /// The schema the entity holding write filter `id` was declared with, where the entry's box
    /// keeps it; `None` for none, and when no filter is `id`.
    pub(crate) fn filter_schema(&self, id: FilterId) -> Option<wz_capi_port::BytesView> {
        let guard = self.lock();
        let entry = guard.filters.iter().find(|e| e.id == id)?;
        entry.schema.as_deref().map(wz_capi_port::BytesView::of)
    }

    /// What write filter `id` counts, the literal it is matched on and whose declarations count
    /// (`filter_counts`), as it was declared; `None` when no filter is `id`.
    pub fn write_filter_facts(&self, id: FilterId) -> Option<(FilterPlane, String, Locality)> {
        let guard = self.lock();
        let entry = guard.filters.iter().find(|e| e.id == id)?;
        let counted = filter_counts(entry.count_local, entry.count_peers);
        Some((entry.plane, entry.keyexpr.to_string(), counted))
    }

    /// Retract a write filter: drop the SSOT entry so no future face asks, and
    /// release every face's Interest (each emitting its `Interest(Final)` once
    /// no other holder of that key remains).
    ///
    /// Released OUTSIDE the registry lock, as every teardown here is: a hold's
    /// drop reaches the face's session and its link.
    pub fn undeclare_write_filter(&self, id: FilterId) {
        // Its listeners go first, each as its own undeclaration lets it go, its closure let go of
        // or waited for outside the lock, as zenoh-pico's filter takes its callbacks with it.
        let listeners: Vec<MatchId> = self
            .lock()
            .matches
            .iter()
            .filter(|entry| entry.filter == Some(id))
            .map(|entry| entry.id)
            .collect();
        for listener in listeners {
            self.undeclare_matching_listener(listener);
        }
        let mut dropped = Vec::new();
        let mut held = None;
        {
            let mut guard = self.lock();
            if let Some(pos) = guard.filters.iter().position(|e| e.id == id) {
                held = guard.filters.remove(pos).held;
            }
            for face in guard.faces.values_mut() {
                if let Some(hold) = face.filters.remove(&id) {
                    dropped.push(hold);
                }
            }
            #[cfg(feature = "multicast-transport")]
            Self::end_filter_on_groups(&mut guard, id);
        }
        drop(dropped);
        // After the Interest's holds, as zenoh-pico clears the filter before the key.
        self.release_named([held, None]);
    }

    /// Whether write filter `id` keeps a put, a delete or a get from being sent: it says
    /// nothing matches ([`Self::write_filter_active`]) and the session holds no group the
    /// filter does not ask.
    ///
    /// Open-debt item 913 — zenoh-pico sends on a multicast transport whatever its filter
    /// says unless its `Z_FEATURE_MULTICAST_DECLARATIONS` is on
    /// (`vendor/zenoh-pico/src/api/api.c` @
    /// `session->_tp._type == _Z_TRANSPORT_MULTICAST_TYPE ||`): without it a multicast
    /// session sends its group no Interest, so the filter has no answer to wait for there,
    /// and with it the group's answer is counted as a peer's
    /// ([`crate::drive::GroupDeclarations::asks_for_filters`]). The filter's own answer,
    /// which a matching status reports, is unchanged.
    ///
    /// Under `write-filter-scope = off` nothing is held back: the deployment's peers declare
    /// nothing, so the filter's answer would hold every write back for good.
    pub fn write_filter_holds_back(&self, id: FilterId) -> bool {
        self.session_policy.write_filter_scope() != WriteFilterScope::Off
            && !self.fan_targets().has_unasked_groups()
            && self.write_filter_active(id)
    }

    /// What write filter `id` answers link by link (`wz_capi_port::SessionApi::write_filter_links`): each
    /// face, by its slot, whose peer declared what the filter counts, and to which a write of its
    /// entity goes now, as `fan_out_with` sends it: to none while the filter holds the write back
    /// ([`Self::write_filter_holds_back`]), else to the faces its set names, under
    /// `write-filter-scope = link` those whose peer declared a match, and never to a peer that
    /// said it wants nothing on the key. A group is a link no slot names here: it is reached by a
    /// write that states no set alone, and a group the filters do not ask, whose members declare
    /// nothing, has no member that declared a match. `None` for a filter the session does not
    /// hold.
    pub fn write_filter_links(&self, id: FilterId) -> Option<wz_capi_port::FilterLinks> {
        let (plane, keyexpr, links) = {
            let guard = self.lock();
            let entry = guard.filters.iter().find(|e| e.id == id)?;
            (entry.plane, Arc::clone(&entry.keyexpr), entry.links)
        };
        let goes = !self.write_filter_holds_back(id);
        let by_link = self.session_policy.write_filter_scope() == WriteFilterScope::Link;
        let asked = FilterMatch::of(plane, &keyexpr);
        let targets = self.fan_targets();
        let mut answer = wz_capi_port::FilterLinks::default();
        for (session, slot) in targets.faces.iter().zip(targets.slots.iter()) {
            let declared = asked.face(session);
            let routed = goes
                && links.allows(*slot)
                && (declared || !by_link)
                && !session.peer_wants_no_put_on(&keyexpr);
            answer.note(*slot, declared, routed);
        }
        #[cfg(feature = "multicast-transport")]
        for group in targets.groups.iter() {
            let declared =
                group.declarations.asks_for_filters() && asked.group_declared(&group.session);
            let routed = goes && !links.is_restricted() && (!by_link || asked.group(group));
            answer.note(None, declared, routed);
        }
        Some(answer)
    }

    /// Whether the filter says NOTHING matches — zenoh-pico's
    /// `_z_write_filter_active`, and the reason a put, delete or get is not
    /// sent, unless the session holds a group ([`Self::write_filter_holds_back`]).
    /// `true` until a peer has declared something the filter counts, which
    /// is the state a filter is CREATED in (`ctx->state = WRITE_FILTER_ACTIVE`),
    /// so a publisher with no peer yet suppresses, as upstream's does.
    ///
    /// An unknown id answers `false`: not filtered. A handle that outlived its
    /// filter should send rather than drop silently.
    ///
    /// The registries are read OUTSIDE the registry lock: a face's observer
    /// mutex is taken to answer, and holding this one across it would invert
    /// their order against the drive thread.
    ///
    /// The answer is kept with what it was worked out from: the set of faces and the
    /// counters their sessions move after every change to what a peer has declared
    /// ([`TokioSession::remote_declaration_epochs`]). The counters are read BEFORE the
    /// answer is worked out and a change moves its counter AFTER the table changes, so a
    /// kept answer whose counters have not moved is still the answer, and a put that finds
    /// it costs a lock and a few loads instead of the registries' walk. A stale pairing
    /// can only err towards working the answer out again.
    ///
    /// A DEBUG build checks every kept answer it uses against the answer worked out the
    /// long way, unless a change landed while it was checking: every test that runs with
    /// real faces is then a test of the counters.
    pub fn write_filter_active(&self, id: FilterId) -> bool {
        #[cfg(target_has_atomic = "64")]
        let mut seen: Option<(u64, u64)> = None;
        #[cfg(all(target_has_atomic = "64", debug_assertions))]
        let mut kept_answer: Option<bool> = None;
        let (plane, keyexpr, sessions) = {
            let guard = self.lock();
            let Some(entry) = guard.filters.iter().find(|e| e.id == id) else {
                return false;
            };
            // The session's own entity is a match whatever the peers say, and it is
            // read here rather than kept: no peer's counter moves when it comes or goes.
            if entry.count_local && guard.local_entity_matches(entry.plane, &entry.keyexpr, false) {
                return false;
            }
            // An entity that sends to its own session alone has a target in no peer.
            if !entry.count_peers {
                return true;
            }
            #[cfg(target_has_atomic = "64")]
            if let Some(token) = guard.filter_token(entry.plane) {
                if let Some(kept) = entry.cache {
                    if (kept.generation, kept.epoch_sum) == token {
                        #[cfg(not(debug_assertions))]
                        return kept.inactive;
                        #[cfg(debug_assertions)]
                        {
                            kept_answer = Some(kept.inactive);
                        }
                    }
                }
                seen = Some(token);
            }
            (entry.plane, entry.keyexpr.clone(), guard.fan_targets())
        };
        // `Remote`: only what a peer declared counts. See `declare_write_filter`.
        let asked = FilterMatch::of(plane, &keyexpr);
        let matching = sessions.faces.iter().any(|session| asked.face(session));
        // Open-debt item 913 — and what the members of each group the filter asks declared.
        #[cfg(feature = "multicast-transport")]
        let matching = matching
            || sessions
                .groups
                .iter()
                .filter(|group| group.declarations.asks_for_filters())
                .any(|group| asked.group_declared(&group.session));
        #[cfg(target_has_atomic = "64")]
        if let Some((generation, epoch_sum)) = seen {
            let mut guard = self.lock();
            #[cfg(debug_assertions)]
            if let Some(kept) = kept_answer {
                // Nothing moved while the long way was walked: then the kept answer and
                // the answer worked out are the answer of the same world.
                if guard
                    .filters
                    .iter()
                    .find(|e| e.id == id)
                    .map(|e| e.plane)
                    .and_then(|p| guard.filter_token(p))
                    == Some((generation, epoch_sum))
                {
                    assert_eq!(
                        kept, !matching,
                        "write filter {id}: the kept answer disagrees with the registries' \
                         at counters ({generation}, {epoch_sum})"
                    );
                }
                return kept;
            }
            if let Some(entry) = guard.filters.iter_mut().find(|e| e.id == id) {
                entry.cache = Some(FilterCache {
                    generation,
                    epoch_sum,
                    inactive: !matching,
                });
            }
        }
        !matching
    }

    /// Drop a C matching listener: take its row out of the half, and drop what every face asked
    /// its peer for it.
    ///
    /// Retiring the row kills its cell, so a verdict staged and not yet run is not delivered, and
    /// lets go of the C closure at once when no call of it is running. A call running on another
    /// thread keeps the closure until it returns, and this waits for that, so the C context is
    /// freed before the undeclare returns, as pico frees it in its undeclare. A thread that
    /// delivers for this session does not wait: the running call may be its own frame, or one
    /// that waits for it; the closure is let go of as that call returns.
    pub fn undeclare_matching_listener(&self, id: MatchId) {
        self.retract_matching_listener(id, true);
    }

    /// [`Self::undeclare_matching_listener`], answering whether a listener `id` stood; with
    /// `wait` false it returns at once, a call running on another thread keeping the closure until
    /// it returns, as an entity's undeclaration that does not wait
    /// ([`wz_capi_port::SessionApi::undeclare_entity_detached`]).
    pub(crate) fn retract_matching_listener(&self, id: MatchId, wait: bool) -> bool {
        let mut removed = Vec::new();
        let mut entry = None;
        {
            let mut guard = self.lock();
            if let Some(pos) = guard.matches.iter().position(|e| e.id == id) {
                entry = Some(guard.matches.remove(pos));
            }
            for face in guard.faces.values_mut() {
                if let Some(announced) = face.matches.remove(&id) {
                    removed.push(announced);
                }
            }
        }
        let stood = entry.is_some();
        // OUTSIDE the lock: the row's drop takes the half, and its closure's drop may re-enter
        // the session. The row before the faces' interests, as a face's hold drops its row first.
        let release = entry
            .and_then(|entry| entry.row)
            .map(MatchingListenerRow::retire);
        drop(removed);
        if let Some(release) = release.filter(|_| wait && !self.deliveries.delivers_here()) {
            release.wait();
        }
        stood
    }

    /// Start a C declaration watch of `plane`, narrowed to `key`: a listener on every face the
    /// registry holds now, and on every face that comes up later ([`Self::face_up`]), each handing
    /// what its peer declares to `sink`. Refused when this build hears no declaration of `plane`
    /// ([`wz_capi_port::Refusal::NotBuilt`]), for a keyed watch of tokens, whose retractions the
    /// runtime cannot key (`NotBuilt`), or when the session is closed
    /// ([`wz_capi_port::Refusal::Closed`]); nothing is kept then, and `sink` is dropped outside
    /// the lock.
    #[cfg(any(
        feature = "remote-declaration-watch",
        feature = "declarations-synced-event"
    ))]
    pub(crate) fn declare_decl_watch(
        &self,
        plane: DeclPlane,
        key: DeclWatchKey<'_>,
        sink: DeclWatchSink,
    ) -> Result<DeclWatchId, wz_capi_port::Refusal> {
        if !hears_declarations_of(plane) || (key.keyexpr.is_some() && !keys_retractions_of(plane)) {
            return Err(wz_capi_port::Refusal::NotBuilt);
        }
        let key: Option<Arc<str>> = key.keyexpr.map(Arc::from);
        let mut guard = self.lock();
        // Read under the lock, so a close that has already let go of every declaration
        // (`clear_declarations`) is not given one to hold.
        if self.is_closed() {
            drop(guard);
            return Err(wz_capi_port::Refusal::Closed);
        }
        guard.last_decl_watch_id = guard.last_decl_watch_id.wrapping_add(1);
        let id = guard.last_decl_watch_id;
        let (sink, release) = Released::new(sink, self.deliveries());
        let sink = Arc::new(sink);
        for face in guard.faces.values_mut() {
            if let Some(listener) = install_decl_watch(&face.session, plane, key.as_ref(), &sink) {
                face.decl_watches.insert(id, listener);
                // What the face's peer holds is staged, not told: the drive loop is woken to tell
                // it now (the face reports itself due while fires wait), rather than at the next
                // inbound message or keepalive tick.
                face.revised.notify_one();
            }
        }
        guard.decl_watches.push(DeclWatchEntry {
            id,
            plane,
            key,
            sink,
            release,
        });
        Ok(id)
    }

    /// Stop the C declaration watch `id`: no face that comes up is given it, and each face's
    /// listener is undeclared, so no event staged and not yet handed over reaches the sink. The
    /// sink is let go of outside the lock, and this returns once its last call ended and its drop
    /// ran, unless this thread delivers for the session now ([`SinkRelease::wait`]), as
    /// zenoh-pico's undeclaration waits for its closure's dropper; with `wait` false it returns at
    /// once, as an entity's undeclaration that does not wait
    /// ([`wz_capi_port::SessionApi::undeclare_entity_detached`]). `false` when no watch was
    /// declared under `id`.
    #[cfg(any(
        feature = "remote-declaration-watch",
        feature = "declarations-synced-event"
    ))]
    pub(crate) fn undeclare_decl_watch(&self, id: DeclWatchId, wait: bool) -> bool {
        let (entry, listeners) = {
            let mut guard = self.lock();
            let at = guard.decl_watches.iter().position(|entry| entry.id == id);
            let entry = at.map(|at| guard.decl_watches.remove(at));
            let listeners: Vec<DeclListener> = guard
                .faces
                .values_mut()
                .filter_map(|face| face.decl_watches.remove(&id))
                .collect();
            (entry, listeners)
        };
        // Outside the lock: an undeclare takes the face session's observer.
        for listener in listeners {
            listener.undeclare();
        }
        let found = entry.is_some();
        if let Some(DeclWatchEntry { sink, release, .. }) = entry {
            drop(sink);
            if wait {
                release.wait();
            }
        }
        found
    }

    /// Drop a C subscription: remove it from the SSOT so no future face
    /// replays it, and drop every face's wz subscriber for it (each emitting
    /// its wire undeclare). What tells when its callback has been let go of is
    /// handed back, for an undeclaration that waits for it
    /// ([`Self::undeclare_entity`]) to wait on.
    fn retract_subscriber(&self, id: SubId) -> Option<SinkRelease> {
        let staging = self.local.registration_staging();
        let mut released = None;
        let mut dropped = Vec::new();
        let mut dropped_entry = None;
        #[cfg(feature = "liveliness")]
        let mut dropped_live = Vec::new();
        #[cfg(feature = "liveliness")]
        let mut dropped_live_entry = None;
        #[cfg(feature = "multicast-transport")]
        let dropped_groups;
        #[cfg(all(feature = "multicast-transport", feature = "liveliness"))]
        let dropped_group_live;
        {
            let mut guard = self.lock();
            if let Some(at) = guard.sink_releases.iter().position(|(held, _)| *held == id) {
                released = Some(guard.sink_releases.swap_remove(at).1);
            }
            // Open-debt item 913 — the group faces' copies, into the same out-of-lock
            // drop as the unicast faces'.
            #[cfg(feature = "multicast-transport")]
            {
                dropped_groups = Self::unsubscribe_on_groups(&mut guard, id);
            }
            #[cfg(all(feature = "multicast-transport", feature = "liveliness"))]
            {
                dropped_group_live = Self::unlisten_on_groups(&mut guard, id);
            }
            // Remove the SSOT entry into a binding rather than `retain`-dropping
            // it in place: with no live face (a listener that never had a peer,
            // or one whose per-face declares all failed) the entry holds the
            // LAST `Arc<CClosure>`, so dropping it here would run the C
            // `drop(context)` under the lock.
            if let Some(pos) = guard.subs.iter().position(|entry| entry.id == id) {
                dropped_entry = Some(guard.subs.remove(pos));
            }
            // R311y557 — the local plane's copy comes out in the same walk and
            // into the same out-of-lock drop list: with no face at all the plane
            // holds the last `Arc<CClosure>` and dropping it here would run the
            // C `drop(context)` under the registry lock — precisely the case the
            // SSOT entry above was already careful about.
            for face in guard.declaration_targets() {
                if let Some(sub) = face.subs.remove(&id) {
                    dropped.push(sub);
                }
            }
            // The LIVELINESS subscriptions share this id space (see
            // `declare_liveliness_subscriber_on_links`), so an id belongs to exactly one
            // of the two maps and both must be searched — a `z_owned_subscriber_t`
            // does not record which kind it came from, and it should not have to.
            #[cfg(feature = "liveliness")]
            if let Some(pos) = guard.live_subs.iter().position(|entry| entry.id == id) {
                let entry = guard.live_subs.remove(pos);
                dropped_live_entry = Some(entry);
            }
            // R2580 — the plane's liveliness subscriber comes out here too, the
            // twin of the ordinary-subscriber walk above.
            #[cfg(feature = "liveliness")]
            for face in guard.declaration_targets() {
                if let Some(sub) = face.live_subs.remove(&id) {
                    dropped_live.push(sub);
                }
            }
        }
        // Drop OUTSIDE the lock: releasing the last `Arc<CClosure>` — whether
        // the final per-face subscriber or the SSOT entry — runs the C
        // `drop(context)`, which must not run under the registry lock (a drop
        // that re-enters the session would deadlock the non-reentrant mutex).
        // The entry's row before any link's announcement, as a face's hold drops its own row first.
        drop(dropped_entry.as_mut().and_then(|entry| entry.row.take()));
        drop(dropped);
        #[cfg(feature = "multicast-transport")]
        drop(dropped_groups);
        #[cfg(all(feature = "multicast-transport", feature = "liveliness"))]
        drop(dropped_group_live);
        if let Some(entry) = dropped_entry {
            self.release_named(entry.held);
        }
        // The entry's row before any link's interest, as a face's hold drops its own row first.
        #[cfg(feature = "liveliness")]
        {
            drop(
                dropped_live_entry
                    .as_mut()
                    .and_then(|entry| entry.row.take()),
            );
            drop(dropped_live);
            if let Some(entry) = dropped_live_entry {
                self.release_named(entry.held);
            }
        }
        // The row's going re-judged the half's matching watches; the listeners hear it here.
        self.local.drain_registration_fires(staging);
        released
    }

    /// The set of links the entity `id` names was declared on, as its entry keeps it:
    /// [`LinkRestriction::Any`] for one declared on none; `None` for an id no list holds.
    pub(crate) fn entity_link_set(&self, id: EntityId) -> Option<LinkRestriction> {
        let guard = self.lock();
        if let Some(entry) = guard.subs.iter().find(|entry| entry.id == id) {
            return Some(entry.links);
        }
        #[cfg(feature = "liveliness")]
        if let Some(entry) = guard.live_subs.iter().find(|entry| entry.id == id) {
            return Some(entry.links);
        }
        #[cfg(feature = "liveliness")]
        if let Some(entry) = guard.tokens.iter().find(|entry| entry.id == id) {
            return Some(entry.links);
        }
        #[cfg(feature = "queryable")]
        if let Some(entry) = guard.qbls.iter().find(|entry| entry.id == id) {
            return Some(entry.links);
        }
        None
    }

    /// Where liveliness token `id` stands with the peers of the links it may use: a face that is up
    /// and that its set admits told its peer of it when it holds the token's announcement (the
    /// token's declaration, or the face's replay as it came up), and owes it otherwise, which this
    /// registry does not send again; a group, which no slot names, was told it when its
    /// declarations announce a token and the token states no set. `None` for an id no list holds.
    #[cfg(feature = "liveliness")]
    pub(crate) fn token_state(&self, id: TokenId) -> Option<wz_capi_port::TokenState> {
        let guard = self.lock();
        let entry = guard.tokens.iter().find(|entry| entry.id == id)?;
        let mut state = wz_capi_port::TokenState::default();
        for (face, held) in &guard.faces {
            let slot = link_slot_of_face(*face);
            if !entry.links.allows(slot) {
                continue;
            }
            if held.tokens.contains_key(&id) {
                state.note_told(slot);
            } else {
                state.owed = true;
            }
        }
        #[cfg(feature = "multicast-transport")]
        if !entry.links.is_restricted() && Self::token_told_to_a_group(&guard, id) {
            state.note_told(None);
        }
        Some(state)
    }

    /// The set of links every write of the entity holding write filter `id` is limited to
    /// ([`Self::limit_write_filter_links`]); `None` for a filter the registry does not hold.
    pub fn write_filter_link_set(&self, id: FilterId) -> Option<LinkRestriction> {
        self.lock()
            .filters
            .iter()
            .find(|entry| entry.id == id)
            .map(|entry| entry.links)
    }

    /// The words the ABI keeps beside the entity `id` names ([`KeyLoan`](wz_session_core::session_tables::KeyLoan)), where they lie in its
    /// entry's box: a subscriber's, a liveliness subscriber's or a queryable's, which a door lends
    /// the key of; `None` for a token, whose key no door lends, and an id no list holds.
    pub(crate) fn entity_key_loan(
        &self,
        id: EntityId,
    ) -> Option<core::ptr::NonNull<[usize; KEY_LOAN_WORDS]>> {
        let guard = self.lock();
        if let Some(entry) = guard.subs.iter().find(|entry| entry.id == id) {
            return Some(entry.loan.words());
        }
        #[cfg(feature = "liveliness")]
        if let Some(entry) = guard.live_subs.iter().find(|entry| entry.id == id) {
            return Some(entry.loan.words());
        }
        #[cfg(feature = "queryable")]
        if let Some(entry) = guard.qbls.iter().find(|entry| entry.id == id) {
            return Some(entry.loan.words());
        }
        None
    }

    /// Retract the entity `id` names, of whichever kind, and return once its callback has been let
    /// go of, unless this thread delivers for this session: the port's contract
    /// ([`wz_capi_port::SessionApi::undeclare_entity`]). An id no list holds does nothing.
    /// Whether a list held it.
    pub fn undeclare_entity(&self, id: EntityId) -> bool {
        let Some(retracted) = self.retract_entity(id) else {
            return false;
        };
        if let Some(released) = retracted {
            released.wait();
        }
        true
    }

    /// [`Self::undeclare_entity`], returning at once: a call of the callback in flight runs to
    /// its end, and the callback is let go of as it ends
    /// ([`wz_capi_port::SessionApi::undeclare_entity_detached`]).
    pub(crate) fn undeclare_entity_detached(&self, id: EntityId) {
        // Nothing waits on it: the callback goes with the last call that holds it.
        let _released = self.retract_entity(id);
    }

    /// Retract the entity `id` names, of whichever kind: the registry hands every kind its id
    /// from one count (`Inner::take_entity_id`), so the id names one entity, whose kind is
    /// read off the list that holds it, and its kind's own retraction retracts it. What tells
    /// when a subscriber's callback has been let go of is handed back; the other kinds' are let
    /// go of as they are retracted. `None` for an id no list holds.
    fn retract_entity(&self, id: EntityId) -> Option<Option<SinkRelease>> {
        enum Kind {
            Subscriber,
            #[cfg(feature = "queryable")]
            Queryable,
            #[cfg(feature = "liveliness")]
            Token,
        }
        // One id names one entity, so at most one of the lists holds it.
        let kind = {
            let guard = self.lock();
            let mut kind = None;
            if guard.subs.iter().any(|entry| entry.id == id) {
                kind = Some(Kind::Subscriber);
            }
            #[cfg(feature = "liveliness")]
            if guard.live_subs.iter().any(|entry| entry.id == id) {
                kind = Some(Kind::Subscriber);
            }
            #[cfg(feature = "queryable")]
            if guard.qbls.iter().any(|entry| entry.id == id) {
                kind = Some(Kind::Queryable);
            }
            #[cfg(feature = "liveliness")]
            if guard.tokens.iter().any(|entry| entry.id == id) {
                kind = Some(Kind::Token);
            }
            kind
        };
        // Its own retraction takes the lock again: none is held across it.
        Some(match kind? {
            Kind::Subscriber => self.retract_subscriber(id),
            #[cfg(feature = "queryable")]
            Kind::Queryable => {
                self.undeclare_queryable(id);
                None
            }
            #[cfg(feature = "liveliness")]
            Kind::Token => {
                self.undeclare_liveliness_token(id);
                None
            }
        })
    }

    /// Keep what tells when subscriber `id`'s callback has been let go of, for its undeclare to
    /// wait on ([`Self::undeclare_entity`]).
    pub(crate) fn keep_sink_release(&self, id: SubId, release: SinkRelease) {
        self.lock().sink_releases.push((id, release));
    }

    /// Let `value` go with subscriber `id`'s callback, after its last call
    /// ([`SinkRelease::keep_until_let_go`]): `false`, keeping nothing, for an id no subscriber
    /// stands under.
    #[cfg(feature = "advanced")]
    pub(crate) fn keep_until_let_go(&self, id: SubId, value: Arc<dyn Send + Sync>) -> bool {
        let guard = self.lock();
        guard
            .sink_releases
            .iter()
            .find(|(held, _)| *held == id)
            .is_some_and(|(_, release)| release.keep_until_let_go(value))
    }
}

impl SharedSession {
    /// R2932 — join the zenoh-ext GROUP `gid` as `member`: record it in the
    /// SSOT and join it on the local plane and on every live face. Returns
    /// the C-level id and the [`GroupAggregate`] the C program reads.
    ///
    /// The PLANE joins first and its result is the verdict. Its join makes
    /// every check a join can fail (canonical ids, no wildcards) and nothing a
    /// per-face join adds can fail differently, so a refusal there is the
    /// refusal the C program gets and nothing is recorded. The faces are then
    /// best-effort, like every other per-face declaration: a face mid-teardown
    /// is skipped, and `face_up` covers every face that arrives later.
    #[cfg(feature = "group")]
    pub fn join_group(
        &self,
        gid: String,
        member: Member,
        priority: Priority,
    ) -> Result<(GroupId, Arc<GroupAggregate>), GroupError> {
        let agg = Arc::new(GroupAggregate::new(gid, member));
        let mut guard = self.lock();
        // `local_face` is `Some` for the session's whole life (see the field);
        // the `Option` is only `Inner: Default`'s.
        let plane_copy = guard
            .local_face
            .as_ref()
            .map(|plane| FaceGroup::join(&plane.session, &agg, Locality::SessionLocal, priority))
            .transpose()?;
        let id = guard.next_group_id;
        guard.next_group_id = guard.next_group_id.wrapping_add(1);
        for face in guard.faces.values_mut() {
            if let Ok(copy) = FaceGroup::join(&face.session, &agg, Locality::Remote, priority) {
                face.groups.insert(id, copy);
            }
        }
        if let (Some(plane), Some(copy)) = (guard.local_face.as_mut(), plane_copy) {
            plane.groups.insert(id, copy);
        }
        guard.groups.push(GroupEntry {
            id,
            agg: Arc::clone(&agg),
            priority,
        });
        drop(guard);
        // The plane copy announced itself with a loopback publish; the plane's
        // stage wake already fired for it, and this is the same permit.
        self.wake_local_plane();
        Ok((id, agg))
    }

    /// R2932 — leave a C group: drop the SSOT entry so no future face replays
    /// it, and drop every session's copy.
    ///
    /// The C sink is retired FIRST, so the teardown cannot deliver into a
    /// group the C program has already released, and so its `drop(context)`
    /// runs before this returns — unless this is called from inside that
    /// group's own callback, where the sink falls with the aggregate instead
    /// (see `GroupAggregate::retire`).
    #[cfg(feature = "group")]
    pub fn leave_group(&self, id: GroupId) {
        let mut copies = Vec::new();
        let agg = {
            let mut guard = self.lock();
            let agg = guard
                .groups
                .iter()
                .position(|entry| entry.id == id)
                .map(|pos| guard.groups.remove(pos).agg);
            for face in guard.declaration_targets() {
                if let Some(copy) = face.groups.remove(&id) {
                    copies.push(copy);
                }
            }
            agg
        };
        let sink = agg.as_ref().and_then(|agg| agg.retire());
        // Outside the lock: dropping a copy undeclares its subscriber and
        // queryable on that session.
        drop(copies);
        drop(sink);
    }

    /// Record a C queryable in the SSOT and declare it on every live face of `links` (policy
    /// `entity-link-restriction`; see `Self::declare_subscriber_on_links`), announced to every
    /// peer as `wire` and retracted naming `retraction` when the declaring ABI's reference
    /// library does (`None` retracts by id alone): the registry's half of the port's one
    /// declaration of a queryable ([`wz_capi_port::SessionApi::declare_entity_on_wire`]), with
    /// the same declare-before-peer semantics as a subscriber's (no face yet → the entry is still
    /// recorded and every future face replays it), and declared under its row's id as a
    /// subscriber is: its handler is made with that id, so what it names its queryable by is the
    /// id the program holds and every link is told.
    ///
    /// Per-face rid independence makes cross-face request-id collision
    /// unrepresentable rather than merely unlikely: each face's wz session
    /// allocates its own request ids (`alloc_next_request_id` is per
    /// `SessionLinkActions`), so two peers querying concurrently cannot
    /// correlate onto one another's reply chain.
    #[cfg(feature = "queryable")]
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn declare_queryable_on_links(
        &self,
        keyexpr: String,
        wire: WireKey,
        complete: bool,
        allowed_origin: Locality,
        links: LinkRestriction,
        retraction: Option<RetractionKey>,
        sink: QueryableSink,
    ) -> Result<wz_capi_port::Declared<QblId>, wz_capi_port::Refusal> {
        // Opened before the lock, as a subscriber's is.
        let staging = self.local.registration_staging();
        let mut guard = self.lock();
        let held = Self::hold_entry(
            &mut guard,
            declarations_named(&wire, retraction),
            declaration_handed(&wire),
        )?;

        // R311y557 — the LOCAL PLANE is in this walk, which is what an
        // in-process `z_get` reaches. The sink factory receives each target's
        // OWN session for the reason it always did: an escaped query owes its
        // deferred replies and its `ResponseFinal` to the session the query
        // arrived on, and for a local query that session is the plane's.
        let options = || {
            queryable_options(complete, allowed_origin)
                .with_retraction_naming(retraction.map(|key| RetractionName::of(key, &keyexpr)))
        };
        // The entry's row, registered once as a subscription's is. Its handler is minted over the
        // plane's session, and a query a face delivers is answered on that face's link and held
        // there when it escapes (the session it arrives on, `TokioQueryHolder::arrived`).
        let registered = match guard.local_face.as_ref() {
            Some(plane) => plane
                .session
                .register_queryable_row(
                    keyexpr.as_str(),
                    options().with_links(RowLinks::of(links)),
                    |row_id| {
                        sink(
                            &TokioQueryHolder::Unicast(plane.session.clone()),
                            row_id.entity_id(),
                        )
                    },
                )
                .map_err(queryable_row_refusal),
            // The plane is there from the session's making to its end (`Inner::local_face`).
            None => Err(wz_capi_port::Refusal::Closed),
        };
        // The row is the declaration: every face reaches it in the node's half and holds none of
        // its own, so a declaration the half has no room for is refused by its cause, and not kept
        // where nothing delivers to it or announces it.
        let row = match registered {
            Ok(row) => row,
            Err(refused) => {
                drop(guard);
                self.release_named(held);
                return Err(refused);
            }
        };
        let id = row.id().entity_id();
        for face in guard.declaration_targets_on(links) {
            if let Some(qbl) = announce_queryable_on(&face.session, &row, &keyexpr, &wire) {
                face.qbls.insert(id, qbl);
            }
        }
        let entry = QblEntry {
            held,
            id,
            keyexpr,
            complete,
            allowed_origin,
            links,
            wire,
            #[cfg(feature = "multicast-transport")]
            retraction,
            #[cfg(feature = "multicast-transport")]
            sink,
            row: Some(row),
            loan: Box::new(wz_session_core::session_tables::KeyLoan::zero()),
        };
        // Open-debt item 913 — and on every group the session joined: a member's query
        // reaches it, and its replies leave on the group.
        #[cfg(all(feature = "multicast-transport", feature = "queryable"))]
        Self::answer_on_groups(&mut guard, &entry);
        // SAFETY: the loan is the entry's, lent to no one yet; the text is the entry's heap buffer,
        // which stays where it is when the entries move and goes with the entry.
        unsafe { lend_entry_key(&guard.tables, &entry.loan, &entry.keyexpr, entry.held) };
        guard.qbls.push(entry);
        drop(guard);
        // The row re-judged the half's matching watches as it was registered: the listeners
        // that count the session's own queryables hear it on this thread.
        self.local.drain_registration_fires(staging);
        Ok(wz_capi_port::Declared { id })
    }

    /// Drop a C queryable: remove it from the SSOT so no future face replays
    /// it, and drop every face's wz queryable for it (each emitting its wire
    /// `Declare(UndeclQueryable)`). Mirror of `Self::retract_subscriber`,
    /// including the drop-outside-the-lock discipline.
    #[cfg(feature = "queryable")]
    fn undeclare_queryable(&self, id: QblId) {
        let staging = self.local.registration_staging();
        let mut dropped = Vec::new();
        let mut dropped_entry = None;
        #[cfg(all(feature = "multicast-transport", feature = "queryable"))]
        let dropped_groups;
        {
            let mut guard = self.lock();
            // Open-debt item 913 — the group faces' copies, dropped with the rest.
            #[cfg(all(feature = "multicast-transport", feature = "queryable"))]
            {
                dropped_groups = Self::unanswer_on_groups(&mut guard, id);
            }
            if let Some(pos) = guard.qbls.iter().position(|entry| entry.id == id) {
                dropped_entry = Some(guard.qbls.remove(pos));
            }
            // R311y557 — the local plane's copy comes out in the same walk and
            // into the same out-of-lock drop list (see `retract_subscriber`
            // for why the plane's handle can be the last one alive).
            for face in guard.declaration_targets() {
                if let Some(qbl) = face.qbls.remove(&id) {
                    dropped.push(qbl);
                }
            }
        }
        // Drop OUTSIDE the lock — see `retract_subscriber`: the last
        // `Arc<CQueryClosure>` release runs the C `drop(context)`. The entry's row before any
        // link's announcement.
        drop(dropped_entry.as_mut().and_then(|entry| entry.row.take()));
        drop(dropped);
        #[cfg(all(feature = "multicast-transport", feature = "queryable"))]
        drop(dropped_groups);
        if let Some(entry) = dropped_entry {
            self.release_named(entry.held);
        }
        // The row's going re-judged the half's matching watches; the listeners hear it here.
        self.local.drain_registration_fires(staging);
    }
}

/// The wz queryable options one C `z_queryable_options_t` maps to.
///
/// R311y554 — `allowed_origin` is now the CALLER's, where it used to be pinned
/// `Locality::Remote`. The pin rested on two arguments and exactly one of them
/// was about this function:
///
/// **The soundness argument, which was real and is now discharged elsewhere.**
/// `Locality::Any::allows_local()` is TRUE (`wz-session-core/src/locality.rs`),
/// the `unsafe impl Sync for CQueryClosure` rests on the C application thread
/// never invoking the queryable handler, and `Session::query` ran its in-process
/// fan AND its drain on whatever thread called it. So an `Any` queryable made
/// that `unsafe impl` false the moment a C-thread `z_get` landed. What fixes it
/// is not a locality pin but [`LocalDeliveryDrain::DriveTask`], adopted by every
/// session this crate builds ([`SharedSession::face_up`]): the C thread stages,
/// the drive task drains, and there is still exactly one thread that ever calls
/// into C. (R3069: for zenoh-c's ABI that is no longer the goal -- the real
/// library runs the handler on the calling thread, and its open chooses
/// [`LocalDeliveryDrain::Caller`] for the plane -- but the hazard named here is
/// what zenoh-pico's choice still answers.) Worth stating plainly, because the pin was ALSO the only thing
/// containing the same hazard on the `z_get` side — a default-locality get made
/// `Session::query` drain the whole per-session queue on the C thread whether or
/// not any local queryable matched, and no locality pin on THIS function could
/// have stopped that.
///
/// **The fidelity argument, which was always about the pico ABI, not this one.**
/// zenoh-pico's `Z_FEATURE_LOCAL_QUERYABLE` defaults to 0
/// (`vendor/zenoh-pico/CMakeLists.txt:353`), which is why its
/// `z_queryable_options_t` has no `allowed_origin` field in a default build.
/// zenoh-c has no such switch: its struct always carries the field
/// (`zenoh_commons.h:450-459`) and zenoh always serves local queries. So the two
/// ABIs want DIFFERENT defaults, which is exactly why the value is now a
/// parameter: `wz-capi-c` passes what the C caller wrote, `wz-capi-pico` passes
/// `Locality::Remote` and documents it against the CMake default.
#[cfg(feature = "queryable")]
fn queryable_options(complete: bool, allowed_origin: Locality) -> QueryableOptions {
    QueryableOptions::new()
        .with_complete(complete)
        .with_allowed_origin(allowed_origin)
}

/// One face of the session as its drive holds it: the face's own session, resolved once when
/// the drive starts ([`SharedSession::face_handle`]), so each event and each wake of the drive
/// reaches it with no lock of the registry, no lookup by the face's id and no count taken on the
/// session. A drive lets it go when it ends, before the face goes down, so the registry's entry
/// stays the session's last holder, which is what lets the face's writer end with it.
pub struct FaceHandle {
    shared: Arc<SharedSession>,
    session: TokioSession,
    id: u64,
}

impl FaceHandle {
    /// [`SharedSession::dispatch`] to this face.
    pub fn dispatch(&self, event: IterationEvent<'_, '_>) {
        self.shared.dispatch_on(&self.session, self.id, event);
    }

    /// [`SharedSession::next_reply_deadline_ms`] of this face.
    pub fn next_reply_deadline_ms(&self) -> Option<u64> {
        self.shared.next_reply_deadline_on(&self.session)
    }

    /// Whether the node judges the records this face's receive reads: it states a policy
    /// ([`wz_session_core::driver_loop::EventSink::judges`]).
    pub fn judges(&self) -> bool {
        self.shared.has_policy()
    }

    /// The node's ingress answer for one record this face's receive read, lent or owned, by its
    /// facts: the admission of the one receive walk
    /// ([`wz_session_core::driver_loop::EventSink::admit`]).
    pub fn admit(
        &self,
        facts: &wz_session_core::judged::JudgedFacts<'_>,
    ) -> wz_session_core::driver_loop::Admission {
        self.shared.admit_on(&self.session, facts)
    }
}

#[cfg(feature = "peer")]
impl HeldFace for FaceHandle {
    fn forward(&self, event: IterationEvent<'_, '_>) {
        self.dispatch(event);
    }

    fn judges_records(&self) -> bool {
        self.judges()
    }

    fn admit_record(
        &self,
        facts: &wz_session_core::judged::JudgedFacts<'_>,
    ) -> wz_session_core::driver_loop::Admission {
        self.admit(facts)
    }

    fn next_extra_deadline_ms(&self) -> Option<u64> {
        self.next_reply_deadline_ms()
    }
}

/// The [`FaceForwarder`] the accept loop threads its held faces through. The
/// stock forwarders route BETWEEN faces (a router); this one instead lands
/// each face in the C session's registry and dispatches its inbound events
/// into that face's own session, which is what fires the C subscriber
/// callback. It holds `Arc<SharedSession>` (so it is `Send`, unlike the
/// `Rc`/`RefCell` routing forwarders) because the same registry is reachable
/// from the C thread.
#[cfg(feature = "peer")]
pub struct CApiForwarder {
    shared: Arc<SharedSession>,
    /// R3076 -- added to every face id this forwarder is handed, so the faces of the session's
    /// several listeners stay apart in the registry: each accept loop numbers the faces it
    /// accepts from zero. `0` for the one listener a session had until then.
    base: u64,
}

/// R3076 -- how far apart the face ids of two listeners of one session are. An accept loop's own
/// ids are small and it counts them upward; `1 << 40` of room is more faces than a listener will
/// ever accept, and 2^22 listeners fit below [`DIAL_FACE_ID`].
const LISTENER_FACE_STRIDE: u64 = 1 << 40;

/// The link slot of the face `id` (policy `entity-link-restriction`): the slot of connect row
/// `n` for the face that dialled the endpoint in that row (`DIAL_FACE_ID + n`), and the slot of
/// listener row `n` (its place in the listen list as stated) for a face that listener accepted,
/// so the faces one listener accepts share a slot and a restriction that names it names all of
/// them, the ones that come up later included. `None` for a face the numbering cannot place: a
/// row past the build's rows of its kind, and a scouted peer's, numbered past every connect row.
fn link_slot_of_face(id: u64) -> Option<LinkSlot> {
    match id.checked_sub(DIAL_FACE_ID) {
        Some(row) => usize::try_from(row).ok().and_then(LinkSlot::dial),
        None => usize::try_from(id / LISTENER_FACE_STRIDE)
            .ok()
            .and_then(LinkSlot::listener),
    }
}

/// The slot the faces of listener row `row` share, for the tests that name a face by its slot.
#[cfg(test)]
fn listener_slot(row: usize) -> u8 {
    LinkSlot::listener(row)
        .expect("a listen row of the build")
        .get()
}

/// The set of links the key expression declaration in row `row` was told to
/// ([`SharedSession::acquire_keyexpr_on`]): every link for one that stands no more.
fn keyexpr_links(tables: &SessionTables<CoreRows, Heap>, row: KeyexprHandle) -> LinkRestriction {
    tables
        .keyexpr(row)
        .map_or(LinkRestriction::Any, |found| found.links().restriction())
}

#[cfg(feature = "peer")]
impl CApiForwarder {
    /// The forwarder of the session's FIRST (and, for most sessions, only) listener.
    pub fn new(shared: Arc<SharedSession>) -> Self {
        Self::listening(shared, 0)
    }

    /// The forwarder of the session's listener number `index`, in the order they were bound: its
    /// faces are numbered in a range of their own.
    pub fn listening(shared: Arc<SharedSession>, index: u64) -> Self {
        Self {
            shared,
            base: index * LISTENER_FACE_STRIDE,
        }
    }
}

#[cfg(feature = "peer")]
impl FaceForwarder for CApiForwarder {
    fn register(&self, id: FaceId, actions: &Arc<SessionLinkActions>) {
        let _ = self.admit(id, actions);
    }

    /// The registry's decision about the link, made under its own lock. The loop asked
    /// `holds_peer` before it got here, but a node that listens and dials runs more than one
    /// loop into the one registry, and a link another task of the node brought up in the
    /// meantime is not in its view: a node that dials the peers it scouts while it listens meets
    /// the same peer on a dialled link and on an accepted one at the same moment. The registry
    /// keeps one of the two ([`SharedSession::face_up`] states the rule, which both ends of the
    /// link read alike), and the face it refuses is the one to close, with the reason zenoh
    /// gives a link refused for the node it already holds
    /// (`io/zenoh-transport/src/unicast/manager.rs` @ `init_existing_transport_unicast`). The
    /// loop is told, and holds nothing of the face: a face the loop held and the registry did
    /// not would route nothing, and the queries made over it would go unanswered.
    fn admit(&self, id: FaceId, actions: &Arc<SessionLinkActions>) -> bool {
        let admitted = self.shared.face_up(id.0 + self.base, actions, false);
        if !admitted {
            actions.send_close_with_reason(wz_session_core::close_reason::CloseReason::MaxLinks);
        }
        admitted
    }

    /// One face per remote node, across BOTH roles: see [`SharedSession::face_up`].
    fn dedups_faces_by_zid(&self) -> bool {
        true
    }

    /// The node's registry of links, asked by each link's handshake: a second link to a node the
    /// node holds, or prefers another link to, is closed with `MaxLinks` before either end
    /// has declared anything over it. [`Self::admit`] states what the registry still decides
    /// after the link is up, which is the link that came up while no rival was known.
    fn link_admission(&self) -> Option<Arc<dyn wz_session_core::link_admission::LinkAdmission>> {
        self.shared.link_admission()
    }

    /// What the node's config asks of the peers its listener accepts.
    #[cfg(any(feature = "access-extauth-usrpwd", feature = "access-extauth-pubkey"))]
    fn session_auth(&self) -> Option<wz_runtime_tokio::accept_loop::SessionAuth> {
        self.shared
            .node_auth()
            .map(crate::node_auth::NodeAuth::session_auth)
    }

    /// The prefix the node's keys carry on the wire, for the sessions its listener accepts.
    #[cfg(feature = "routing-namespace")]
    fn session_namespace(&self) -> Option<wz_session_core::namespace::Namespace> {
        self.shared.node_namespace().cloned()
    }

    /// A node a face that stays already links this session to: the dial role's, unless the
    /// inbound link is the one to keep ([`SharedSession::face_up`] states the rule).
    fn holds_peer(&self, zid: &[u8]) -> bool {
        self.shared.refuses_inbound_from(zid)
    }

    fn deregister(&self, id: FaceId) {
        self.shared.face_down(id.0 + self.base);
    }

    fn forward(&self, id: FaceId, event: IterationEvent<'_, '_>) {
        self.shared.dispatch(id.0 + self.base, event);
    }

    /// Whether the node judges this face's records: it states a policy.
    fn judges_records(&self, _id: FaceId) -> bool {
        self.shared.has_policy()
    }

    /// This face's ingress answer: the node's policy asked of each record before the subscribers
    /// see it. See [`SharedSession::admit_record`].
    fn admit_record(
        &self,
        id: FaceId,
        facts: &wz_session_core::judged::JudgedFacts<'_>,
    ) -> wz_session_core::driver_loop::Admission {
        self.shared.admit_record(id.0 + self.base, facts)
    }

    /// Arm this face's drive loop on its earliest pending `z_get` deadline, so
    /// [`SharedSession::dispatch`]'s sweep runs when a get is actually due.
    ///
    /// Without this the accepted faces would sweep only on the keepalive wake
    /// (~3333 ms for this crate's 10 s lease), because a query timing out is by
    /// definition traffic-free — so nothing else would wake the loop and a
    /// `timeout_ms = 100` get would report its final 33x late.
    fn next_extra_deadline_ms(&self, id: FaceId) -> Option<u64> {
        self.shared.next_reply_deadline_ms(id.0 + self.base)
    }

    /// Let a C-thread `z_get` wake this face's drive loop so it re-arms on the
    /// new pending query's deadline. Without it the deadline above would only
    /// be re-read at the loop's next wake — the keepalive one, ~3333 ms away —
    /// and every get issued into an idle session would be that late.
    fn deadline_revised(&self, id: FaceId) -> Option<Arc<tokio::sync::Notify>> {
        self.shared.deadline_revised(id.0 + self.base)
    }

    /// The face's own session, held by its drive: each event and each wake reaches it with no
    /// lookup in the registry ([`FaceHandle`]).
    fn held_face(&self, id: FaceId) -> Option<Arc<dyn HeldFace>> {
        let face = self.shared.face_handle(id.0 + self.base)?;
        Some(Arc::new(face))
    }
}

/// The registry's tests declare their subscribers and liveliness entities through the port, as
/// every C ABI does.
#[cfg(test)]
impl SharedSession {
    /// A subscriber on `keyexpr` declared through the port, whose one callback is the one `sink`
    /// mints; `None` when the port refuses it.
    pub(crate) fn port_subscriber(
        &self,
        keyexpr: String,
        allowed_origin: Locality,
        sink: SubscriberSink,
    ) -> Option<SubId> {
        self.port_subscriber_on_links(
            keyexpr,
            WireKey::literal(),
            allowed_origin,
            LinkRestriction::Any,
            None,
            sink,
        )
        .ok()
        .map(|declared| declared.id)
    }

    /// [`Self::port_subscriber`] announced as `wire`, limited to the links of `links` and
    /// retracted naming `retraction`, refused by the port's cause.
    pub(crate) fn port_subscriber_on_links(
        &self,
        keyexpr: String,
        wire: WireKey,
        allowed_origin: Locality,
        links: LinkRestriction,
        retraction: Option<RetractionKey>,
        sink: SubscriberSink,
    ) -> Result<wz_capi_port::Declared<SubId>, wz_capi_port::Refusal> {
        let callback = sink();
        let declared = wz_capi_port::SessionApi::declare_entity_on_link_set(
            self,
            &keyexpr,
            wire,
            links,
            retraction,
            wz_capi_port::EntityOrder::subscriber(
                allowed_origin,
                wz_capi_port::SubscriberSink::shared(move |sample: &SampleRef<'_>| {
                    callback(sample)
                }),
            ),
        )?;
        Ok(wz_capi_port::Declared {
            id: declared
                .id
                .as_id()
                .expect("the registry names its entities by their ids"),
        })
    }

    /// Retract the entity `id` through the port, of whichever kind.
    pub(crate) fn port_retract(&self, id: EntityId) {
        wz_capi_port::SessionApi::undeclare_entity(self, wz_capi_port::EntityRow::by_id(id));
    }

    /// A liveliness token on `keyexpr` declared through the port, limited to the links of
    /// `links`, refused by the port's cause.
    #[cfg(feature = "liveliness")]
    pub(crate) fn port_token(
        &self,
        keyexpr: &str,
        links: LinkRestriction,
    ) -> Result<TokenId, wz_capi_port::Refusal> {
        wz_capi_port::SessionApi::declare_entity_on_link_set(
            self,
            keyexpr,
            WireKey::literal(),
            links,
            None,
            wz_capi_port::EntityOrder::token(),
        )
        .map(|declared| {
            declared
                .id
                .as_id()
                .expect("the registry names its entities by their ids")
        })
    }

    /// A liveliness subscriber on `keyexpr` declared through the port, limited to the links of
    /// `links`: `call` is told of each token that comes and goes, and first of those alive
    /// when `history` asks for them. Refused by the port's cause.
    #[cfg(feature = "liveliness")]
    pub(crate) fn port_liveliness_subscriber(
        &self,
        keyexpr: &str,
        history: bool,
        links: LinkRestriction,
        call: impl for<'a> Fn(LivelinessSample<'a>) + Send + Sync + 'static,
    ) -> Result<SubId, wz_capi_port::Refusal> {
        wz_capi_port::SessionApi::declare_entity_on_link_set(
            self,
            keyexpr,
            WireKey::literal(),
            links,
            None,
            wz_capi_port::EntityOrder::liveliness_subscriber(
                history,
                wz_capi_port::LivelinessSink::shared(call),
            ),
        )
        .map(|declared| {
            declared
                .id
                .as_id()
                .expect("the registry names its entities by their ids")
        })
    }
}

#[cfg(test)]
mod matching_aggregate_tests {
    use super::*;

    /// A dummy session identity for the registry unit tests — the shape
    /// `open_blocking` mints, without the entropy call.
    fn test_zid() -> SessionZid {
        [0x11; 16].into()
    }

    /// R2962 — a write filter is created in the state ACTIVE, which reads as
    /// "nothing matches": zenoh-pico's `ctx->state = WRITE_FILTER_ACTIVE`, and
    /// the reason a publisher with no peer yet sends nothing. An id that has
    /// outlived its filter answers the OTHER way, so a stale handle sends
    /// rather than dropping silently.
    ///
    /// Face-free by construction: what a peer's declaration does to the state
    /// needs a face and is the differential's business
    /// (`pico_keyexpr_declaration_twice_and_diff`), which opens a filter with a
    /// real router's answer.
    #[test]
    fn a_write_filter_starts_active_and_a_retracted_one_does_not_suppress() {
        let shared = SharedSession::new(
            TokioTime::new(),
            test_zid(),
            SessionPolicy::of_original(wz_session_core::policy::Original::ZenohC),
        )
        .expect("test host entropy");
        let publisher = shared
            .declare_write_filter(
                FilterPlane::Subscribers,
                "wz/wf/pub".to_owned(),
                &WireKey::literal(),
                None,
                Locality::Remote,
            )
            .expect("a session with ids left declares")
            .id;
        let querier = shared
            .declare_write_filter(
                FilterPlane::Queryables {
                    complete_required: true,
                },
                "wz/wf/qry".to_owned(),
                &WireKey::literal(),
                None,
                Locality::Remote,
            )
            .expect("a session with ids left declares")
            .id;
        assert_ne!(publisher, querier, "each filter is its own entry");
        assert!(shared.write_filter_active(publisher));
        assert!(shared.write_filter_active(querier));

        shared.undeclare_write_filter(publisher);
        assert!(
            !shared.write_filter_active(publisher),
            "a handle that outlived its filter must send"
        );
        assert!(
            shared.write_filter_active(querier),
            "and retracting one leaves the other's state alone"
        );
        assert!(!shared.has_router_peer(), "no face, so no router peer");
    }

    /// A write filter's undeclaration retires the matching listeners declared on it, each closure
    /// let go of by the time it returns, as zenoh-pico's filter takes its callbacks with it. The
    /// CONTROL is a listener of another filter, which stands. Turned red by a filter whose listeners
    /// outlive it, or one that takes another filter's.
    #[test]
    fn a_write_filters_undeclaration_retires_its_matching_listeners() {
        let shared = SharedSession::new(
            TokioTime::new(),
            test_zid(),
            SessionPolicy::of_original(wz_session_core::policy::Original::ZenohC),
        )
        .expect("test host entropy");
        let filter = |key: &str| {
            shared
                .declare_write_filter(
                    FilterPlane::Subscribers,
                    key.to_owned(),
                    &WireKey::literal(),
                    None,
                    Locality::Remote,
                )
                .expect("a session with ids left declares")
                .id
        };
        let (first, other) = (filter("wz/ret/1"), filter("wz/ret/2"));
        let (first_token, other_token) = (Arc::new(()), Arc::new(()));
        let first_alive = Arc::downgrade(&first_token);
        let other_alive = Arc::downgrade(&other_token);
        let on_first = shared
            .declare_filter_matching_listener(
                first,
                MatchingSink::shared(move |_matching: bool| {
                    let _ = &first_token;
                }),
            )
            .expect("the filter stands");
        shared
            .declare_filter_matching_listener(
                other,
                MatchingSink::shared(move |_matching: bool| {
                    let _ = &other_token;
                }),
            )
            .expect("the filter stands");
        shared.undeclare_write_filter(first);
        assert!(
            first_alive.upgrade().is_none(),
            "the filter's listener went with it"
        );
        assert!(
            other_alive.upgrade().is_some(),
            "CONTROL: another filter's listener stands"
        );
        assert!(
            !shared
                .lock()
                .matches
                .iter()
                .any(|entry| entry.id == on_first),
            "its entry is gone"
        );
        shared.undeclare_write_filter(other);
        assert!(other_alive.upgrade().is_none());
    }

    /// Through the engine port a write filter's entry keeps its entity's schema as given, a
    /// non-UTF-8 one included, and the ABI's words in a box of the entry's: its key loan, lent as
    /// the entry is made and apart from another filter's, and its facts, zero when declared; none of
    /// them is answered once the filter is undeclared. The CONTROL is a filter declared with no
    /// schema. Turned red by a schema kept as other bytes or not kept (`schema`), a loan not lent
    /// (`lent`) or shared between filters (`loan`), or words answered past the filter (`gone`).
    #[test]
    fn the_port_keeps_a_filters_schema_and_words_in_its_entry() {
        use wz_session_core::session_tables::FILTER_FACTS_WORDS;

        let shared = SharedSession::new(
            TokioTime::new(),
            test_zid(),
            SessionPolicy::of_original(wz_session_core::policy::Original::ZenohC),
        )
        .expect("test host entropy");
        let schema = [0xff_u8, 0x00, 0xc3, 0x28];
        let declare = |key: &str, schema: Option<&[u8]>| {
            wz_capi_port::SessionApi::declare_write_filter(
                &shared,
                FilterPlane::Subscribers,
                key,
                &WireKey::literal(),
                None,
                Locality::Remote,
                schema,
            )
            .expect("an open session with ids left declares")
            .id
        };
        let filter = declare("wz/wf/schema", Some(&schema));
        let plain = declare("wz/wf/plain", None);
        // SAFETY: the filter stands while its schema is read.
        let kept = wz_capi_port::SessionApi::filter_schema(&shared, filter)
            .map(|view| unsafe { view.bytes() }.to_vec());
        assert_eq!(kept.as_deref(), Some(&schema[..]), "schema");
        assert!(
            wz_capi_port::SessionApi::filter_schema(&shared, plain).is_none(),
            "CONTROL"
        );
        let loan =
            wz_capi_port::SessionApi::filter_key_loan(&shared, filter).expect("the filter's words");
        let facts =
            wz_capi_port::SessionApi::filter_facts(&shared, filter).expect("the filter's facts");
        // SAFETY: the words lie in the entry's box, which stands, and nothing else reads them.
        unsafe {
            assert_eq!(
                lent_declaration(loan),
                ("wz/wf/schema", 0),
                "lent, with no declaration"
            );
            assert_eq!((*loan.as_ptr())[3], 0, "the owner's word left to the ABI");
            assert_eq!(
                *facts.as_ptr(),
                [0; FILTER_FACTS_WORDS],
                "zero when declared"
            );
        }
        assert_ne!(
            wz_capi_port::SessionApi::filter_key_loan(&shared, plain),
            Some(loan),
            "loan"
        );
        wz_capi_port::SessionApi::undeclare_write_filter(&shared, filter);
        assert_eq!(
            wz_capi_port::SessionApi::filter_key_loan(&shared, filter),
            None,
            "gone"
        );
        assert_eq!(
            wz_capi_port::SessionApi::filter_facts(&shared, filter),
            None,
            "gone"
        );
        assert!(
            wz_capi_port::SessionApi::filter_schema(&shared, filter).is_none(),
            "gone"
        );
    }

    /// Through the engine port a write filter is refused by its cause: for want of an entity id,
    /// and on a closed session, which the registry alone would still number a filter on.
    #[test]
    fn the_port_refuses_a_write_filter_by_its_cause() {
        use wz_capi_port::Refusal;

        let shared = SharedSession::new(
            TokioTime::new(),
            test_zid(),
            SessionPolicy::of_original(wz_session_core::policy::Original::ZenohC),
        )
        .expect("test host entropy");
        let declare = |shared: &SharedSession| {
            wz_capi_port::SessionApi::declare_write_filter(
                shared,
                FilterPlane::Subscribers,
                "wz/wf/port",
                &WireKey::literal(),
                None,
                Locality::Remote,
                None,
            )
        };
        assert!(
            declare(&shared).is_ok(),
            "CONTROL: an open session with ids left declares"
        );
        shared.lock().node_ids.hand_out_from(None);
        assert_eq!(declare(&shared), Err(Refusal::NoEntityId));
        shared
            .closed_latch()
            .store(true, std::sync::atomic::Ordering::SeqCst);
        assert_eq!(declare(&shared), Err(Refusal::Closed));
    }

    /// Through the engine port a declaration is refused by its cause: for want of an entity id,
    /// and on a closed session, where the registry alone would still make it.
    #[test]
    #[cfg_attr(
        miri,
        ignore = "debt: a key's hold keeps its declaration's count as an integer address (session_tables.rs:1687, 4027) and reads the facts past it (1442); the decl lane restores this test"
    )]
    fn the_port_refuses_a_declaration_by_its_cause() {
        use wz_capi_port::Refusal;

        let shared = SharedSession::new(
            TokioTime::new(),
            test_zid(),
            SessionPolicy::of_original(wz_session_core::policy::Original::ZenohC),
        )
        .expect("test host entropy");
        let declare = |shared: &SharedSession| {
            wz_capi_port::SessionApi::declare_entity_on_wire(
                shared,
                "wz/decl/port",
                WireKey::literal(),
                None,
                wz_capi_port::EntityOrder::subscriber(
                    wz_session_core::locality::Locality::Any,
                    wz_capi_port::SubscriberSink::shared(|_sample: &SampleRef<'_>| {}),
                ),
            )
        };
        assert!(
            declare(&shared).is_ok(),
            "CONTROL: an open session with ids left declares"
        );
        shared.lock().node_ids.hand_out_from(None);
        assert_eq!(declare(&shared), Err(Refusal::NoEntityId));
        shared
            .closed_latch()
            .store(true, std::sync::atomic::Ordering::SeqCst);
        assert_eq!(declare(&shared), Err(Refusal::Closed));
        assert_eq!(
            wz_capi_port::SessionApi::acquire_keyexpr(&shared, "wz/decl/key"),
            Err(Refusal::Closed)
        );
        assert_eq!(
            wz_capi_port::SessionApi::watch_faces(
                &shared,
                FaceEventSink::of_arc(Arc::new(|_: FaceEventKind, _: &FaceSnapshot| {}))
            ),
            Err(Refusal::Closed),
            "a closed session refuses to watch its faces"
        );
        #[cfg(feature = "multicast-transport")]
        assert_eq!(
            wz_capi_port::SessionApi::send_join_on_groups(&shared),
            Err(Refusal::Closed)
        );
    }

    /// What the loan at `words` lends, read where [`KeyLoan::lend`](wz_session_core::session_tables::KeyLoan::lend)
    /// writes it: the text and the address of the count of the declaration it is lent with (`0`
    /// for none), where its row keeps how many bytes of the key it covers.
    fn lent_declaration(
        words: core::ptr::NonNull<[usize; KEY_LOAN_WORDS]>,
    ) -> (&'static str, usize) {
        // SAFETY: every caller reads a standing entry's loan, before the entry goes.
        unsafe {
            let text = wz_session_core::session_tables::KeyLoan::lent_text(words);
            let read = *words.as_ptr();
            (text, read[2])
        }
    }

    /// The address of the count of the declaration in `row` of `shared`'s tables, `0` for none.
    fn count_at(shared: &SharedSession, row: KeyexprHandle) -> usize {
        shared
            .lock()
            .tables
            .keyexpr(row)
            .map_or(0, |row| core::ptr::from_ref(row.head().count()) as usize)
    }

    /// A write filter's entry keeps its key and holds the declaration the key is named by, which the
    /// entity's key is lent with, from the filter's declaration until its undeclaration, when the
    /// hold goes back. Turned red by an entry that takes no hold, lends another text or no
    /// declaration, or keeps its hold or its key past the undeclaration.
    #[test]
    #[cfg_attr(
        miri,
        ignore = "debt: a key's hold keeps its declaration's count as an integer address (session_tables.rs:1687, 4027) and reads the facts past it (1442); the decl lane restores this test"
    )]
    fn a_write_filter_lends_its_key_with_the_declaration_it_holds() {
        let shared = SharedSession::new(
            TokioTime::new(),
            test_zid(),
            SessionPolicy::of_original(wz_session_core::policy::Original::ZenohC),
        )
        .expect("test host entropy");
        let key = "wz/wf/lent";
        let hold = shared
            .acquire_keyexpr(key.to_owned())
            .expect("a session with room declares");
        let row = hold.row().expect("a hold names its row");
        let holds =
            |shared: &SharedSession| shared.lock().tables.keyexpr(row).map(|row| row.holds());
        let wz_capi_port::Declared { id: filter } = shared
            .declare_write_filter(
                FilterPlane::Subscribers,
                key.to_owned(),
                // SAFETY: the hold was taken of `shared`, which stands for the read.
                &WireKey::aliased_tail(unsafe { hold.mapping_id() }, 0).at_row(Some(row)),
                None,
                Locality::Remote,
            )
            .expect("a session with ids left declares");
        assert_eq!(holds(&shared), Some(2), "the program's and the entry's");
        let loan = shared.filter_key_loan(filter).expect("the entry's words");
        assert_eq!(lent_declaration(loan), (key, count_at(&shared, row)));
        shared.undeclare_write_filter(filter);
        assert_eq!(holds(&shared), Some(1), "the entry gave its hold back");
        hold.release(&shared);
    }

    /// A queryable's entry keeps its key and holds the declaration the key is named by, which the
    /// queryable's key is lent with, from its declaration until it is retracted, when the hold goes
    /// back. Turned red by an entry that takes no hold, lends another text or no declaration, or
    /// lends its key past the retraction.
    #[cfg(feature = "queryable")]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "debt: a key's hold keeps its declaration's count as an integer address (session_tables.rs:1687, 4027) and reads the facts past it (1442); the decl lane restores this test"
    )]
    fn a_queryable_lends_its_key_with_the_declaration_it_holds() {
        let shared = SharedSession::new(
            TokioTime::new(),
            test_zid(),
            SessionPolicy::of_original(wz_session_core::policy::Original::ZenohC),
        )
        .expect("test host entropy");
        let key = "wz/qbl/lent";
        let hold = shared
            .acquire_keyexpr(key.to_owned())
            .expect("a session with room declares");
        let row = hold.row().expect("a hold names its row");
        let holds =
            |shared: &SharedSession| shared.lock().tables.keyexpr(row).map(|row| row.holds());
        let wz_capi_port::Declared { id: entity } =
            wz_capi_port::SessionApi::declare_entity_on_wire(
                &shared,
                key,
                // SAFETY: the hold was taken of `shared`, which stands for the read.
                WireKey::aliased_tail(unsafe { hold.mapping_id() }, 0).at_row(Some(row)),
                None,
                wz_capi_port::EntityOrder::queryable(
                    Locality::Any,
                    false,
                    false,
                    wz_capi_port::QueryableSink::shared(|_, _, _queryable| {}),
                ),
            )
            .expect("a session with ids left declares");
        let id = entity
            .as_id()
            .expect("the registry names its entities by their ids");
        assert_eq!(holds(&shared), Some(2), "the program's and the entry's");
        let kept = |shared: &SharedSession| shared.lock().qbls.iter().any(|entry| entry.id == id);
        assert!(kept(&shared), "CONTROL: the entry stands");
        let loan = shared.entity_key_loan(id).expect("the entry's words");
        assert_eq!(lent_declaration(loan), (key, count_at(&shared, row)));
        wz_capi_port::SessionApi::undeclare_entity(&shared, entity);
        assert!(!kept(&shared), "gone with its entry");
        assert_eq!(holds(&shared), Some(1), "the entry gave its hold back");
        hold.release(&shared);
    }

    /// A declaration whose key names a declaration with as many holders as its count holds is
    /// refused by that cause, through the engine port and through the registry's own door alike,
    /// and takes nothing: no entry, no entity id, no hold. A declaration that went refuses
    /// nothing. Turned red by an `admit_entry` that records the entry when the count is full
    /// (holding nothing, or past the count).
    #[test]
    #[cfg_attr(
        miri,
        ignore = "debt: a key's hold keeps its declaration's count as an integer address (session_tables.rs:1687, 4027) and reads the facts past it (1442); the decl lane restores this test"
    )]
    fn a_declaration_whose_key_declaration_is_full_is_refused() {
        use wz_capi_port::Refusal;

        let shared = SharedSession::new(
            TokioTime::new(),
            test_zid(),
            SessionPolicy::of_original(wz_session_core::policy::Original::ZenohC),
        )
        .expect("test host entropy");
        let mut holds = Vec::new();
        while let Some(hold) = shared.acquire_keyexpr("wz/full".to_owned()) {
            holds.push(hold);
        }
        assert_eq!(
            holds.len(),
            usize::from(KeyexprHolds::MAX),
            "CONTROL: the count holds its bound"
        );
        // SAFETY: the hold was taken of `shared`, which stands for the read.
        let id = unsafe { holds[0].mapping_id() };
        let row = holds[0].row().expect("a hold names its row");
        let declare = |shared: &SharedSession| {
            wz_capi_port::SessionApi::declare_entity_on_wire(
                shared,
                "wz/full/x",
                WireKey::aliased_tail(id, "/x".len()),
                None,
                wz_capi_port::EntityOrder::subscriber(
                    Locality::Any,
                    wz_capi_port::SubscriberSink::shared(|_sample: &SampleRef<'_>| {}),
                ),
            )
        };
        let next = shared.lock().node_ids.next();
        assert_eq!(declare(&shared), Err(Refusal::KeyHoldsFull));
        // The registry's door, the declaration named by the retraction alone.
        let sink: SubscriberSink = Arc::new(|| Box::new(|_sample: &SampleRef<'_>| {}));
        assert_eq!(
            shared.port_subscriber_on_links(
                "wz/full/x".to_owned(),
                WireKey::literal(),
                Locality::Any,
                LinkRestriction::Any,
                Some(RetractionKey::declared(id, "/x")),
                sink,
            ),
            Err(Refusal::KeyHoldsFull)
        );
        assert_eq!(
            shared.lock().node_ids.next(),
            next,
            "no entity id was taken"
        );
        assert_eq!(
            shared.lock().tables.keyexpr(row).map(|row| row.holds()),
            Some(KeyexprHolds::MAX),
            "no hold was taken"
        );
        // CONTROL: a holder lets go, and the declaration takes the room it left.
        holds.pop().expect("a hold").release(&shared);
        let sub = declare(&shared)
            .expect("a count with room takes the entry")
            .id;
        assert_eq!(
            shared.lock().tables.keyexpr(row).map(|row| row.holds()),
            Some(KeyexprHolds::MAX)
        );
        wz_capi_port::SessionApi::undeclare_entity(&shared, sub);
        for hold in holds {
            hold.release(&shared);
        }
        assert!(
            shared.keyexpr_declarations().is_empty(),
            "every hold went back"
        );
        // A declaration that went is held by nothing and refuses nothing.
        assert!(declare(&shared).is_ok());
    }

    /// Through the engine port a get asked of a closed session is refused as closed, where one
    /// asked of an open session with no face reaches nobody; each lets go of its callback in the
    /// call.
    #[cfg(feature = "query")]
    #[test]
    fn the_port_refuses_a_get_on_a_closed_session() {
        use wz_capi_port::Refusal;
        use wz_session_core::query_options::QueryOptions;

        let shared = SharedSession::new(
            TokioTime::new(),
            test_zid(),
            SessionPolicy::of_original(wz_session_core::policy::Original::ZenohC),
        )
        .expect("test host entropy");
        /// Counts the callback's drop.
        struct Dropped(Arc<AtomicUsize>);
        impl Drop for Dropped {
            fn drop(&mut self) {
                self.0.fetch_add(1, Ordering::SeqCst);
            }
        }
        let dropped = Arc::new(AtomicUsize::new(0));
        let ask = |shared: &SharedSession| {
            let gone = Dropped(Arc::clone(&dropped));
            wz_capi_port::SessionApi::issue_get(
                shared,
                &wz_capi_port::GetOrder::plain(
                    "wz/get/port",
                    &WireKey::literal(),
                    wz_capi_port::GetOf::Query(
                        &QueryOptions::get()
                            .with_allowed_destination(wz_session_core::locality::Locality::Remote)
                            .ask(),
                    ),
                ),
                None,
                wz_capi_port::ReplyCallback::shared(
                    move |_view: &wz_session_core::reply_sink::ReplyRef<'_>| {
                        let _ = &gone;
                    },
                ),
            )
        };
        assert_eq!(ask(&shared), Ok(0), "CONTROL: an open session with no face");
        assert_eq!(dropped.load(Ordering::SeqCst), 1, "a get over at once");
        shared
            .closed_latch()
            .store(true, std::sync::atomic::Ordering::SeqCst);
        assert_eq!(ask(&shared), Err(Refusal::Closed));
        assert_eq!(dropped.load(Ordering::SeqCst), 2, "a refused get");
    }

    /// Through the engine port a query whose order states a set of links is refused by that
    /// statement, as a query states its links in its options, and lets go of its callback in the
    /// call. The CONTROL states none, asked of an open session with no face, which reaches nobody.
    /// Turned red by an issue that asks a query of every link where its order states a set.
    #[cfg(feature = "query")]
    #[test]
    fn the_port_refuses_a_querys_set_of_links() {
        use wz_capi_port::{GetOf, GetOrder, Refusal, StatementNotHonoured};
        use wz_session_core::query_options::QueryOptions;

        let shared = SharedSession::new(
            TokioTime::new(),
            test_zid(),
            SessionPolicy::of_original(wz_session_core::policy::Original::ZenohC),
        )
        .expect("test host entropy");
        /// Counts the callback's drop.
        struct Dropped(Arc<AtomicUsize>);
        impl Drop for Dropped {
            fn drop(&mut self) {
                self.0.fetch_add(1, Ordering::SeqCst);
            }
        }
        let dropped = Arc::new(AtomicUsize::new(0));
        let ask = |order: &GetOrder<'_>| {
            let gone = Dropped(Arc::clone(&dropped));
            wz_capi_port::SessionApi::issue_get(
                &shared,
                order,
                None,
                wz_capi_port::ReplyCallback::shared(
                    move |_view: &wz_session_core::reply_sink::ReplyRef<'_>| {
                        let _ = &gone;
                    },
                ),
            )
        };
        let opts = QueryOptions::get()
            .with_allowed_destination(wz_session_core::locality::Locality::Remote);
        let query = opts.ask();
        let wire = WireKey::literal();
        let on_every = GetOrder::plain("wz/get/a", &wire, GetOf::Query(&query));
        assert_eq!(ask(&on_every), Ok(0), "CONTROL: a query of every link");
        assert_eq!(dropped.load(Ordering::SeqCst), 1, "a get over at once");
        let on_set = GetOrder {
            links: LinkRestriction::only([1]).expect("one slot"),
            ..on_every
        };
        assert_eq!(
            ask(&on_set),
            Err(Refusal::NotHonoured(StatementNotHonoured::Links))
        );
        assert_eq!(dropped.load(Ordering::SeqCst), 2, "a query on a set");
    }

    /// The session numbers every declaration from one `u32` space, upstream's `EntityId`: it
    /// hands out `u32::MAX`, and from then on refuses every declaration that needs an id, with
    /// nothing recorded, where upstream's counter would wrap onto an id a live one holds.
    #[test]
    fn a_session_hands_out_its_last_entity_id_and_then_refuses() {
        let shared = SharedSession::new(
            TokioTime::new(),
            test_zid(),
            SessionPolicy::of_original(wz_session_core::policy::Original::ZenohC),
        )
        .expect("test host entropy");
        shared.lock().node_ids.hand_out_from(Some(u32::MAX));
        let no_op: SubscriberSink = Arc::new(|| Box::new(|_sample: &SampleRef<'_>| {}));

        let last = shared
            .port_subscriber("wz/ids/last".to_owned(), Locality::Any, no_op.clone())
            .expect("the last id is free");
        assert_eq!(last, u32::MAX);

        assert_eq!(
            shared.port_subscriber("wz/ids/past".to_owned(), Locality::Any, no_op),
            None
        );
        #[cfg(feature = "queryable")]
        assert!(
            wz_capi_port::SessionApi::declare_entity_on_wire(
                &shared,
                "wz/ids/past",
                WireKey::literal(),
                None,
                wz_capi_port::EntityOrder::queryable(
                    Locality::Any,
                    false,
                    false,
                    wz_capi_port::QueryableSink::shared(|_, _, _queryable| {}),
                ),
            )
            .is_err(),
            "a queryable past the last id is refused"
        );
        #[cfg(feature = "liveliness")]
        assert!(
            shared
                .port_token("wz/ids/past", LinkRestriction::Any)
                .is_err(),
            "a token past the last id is refused"
        );
        #[cfg(feature = "liveliness")]
        assert!(
            shared
                .port_liveliness_subscriber("wz/ids/past", false, LinkRestriction::Any, |_| {})
                .is_err(),
            "a liveliness subscriber past the last id is refused"
        );
        assert_eq!(
            shared.declare_write_filter(
                FilterPlane::Subscribers,
                "wz/ids/past".to_owned(),
                &WireKey::literal(),
                None,
                Locality::Remote,
            ),
            Err(wz_capi_port::Refusal::NoEntityId)
        );
        assert_eq!(shared.next_entity_id(), None);

        let guard = shared.lock();
        assert_eq!(guard.subs.len(), 1, "only the last id's subscriber is held");
        #[cfg(feature = "queryable")]
        assert!(guard.qbls.is_empty());
        #[cfg(feature = "liveliness")]
        assert!(guard.tokens.is_empty() && guard.live_subs.is_empty());
        assert!(guard.filters.is_empty());
        assert_eq!(guard.node_ids.next(), None, "a spent space stays spent");
    }

    /// A C subscriber and a C queryable are declared under the ids their rows in the node's half
    /// are given, numbered from the node's one space, and the queryable's handler is made with
    /// that id: the id the program holds is the one every link is told and the entity is
    /// undeclared by. Red when a declaration hands the program an id of the registry's own apart
    /// from its row's (`admit_entry` in `declare_subscriber_on_links`), or the node's half
    /// numbers from a count of its own (`shared_half_limited` given no `node_ids`).
    #[cfg(feature = "queryable")]
    #[test]
    fn a_c_subscriber_and_queryable_hold_the_ids_their_rows_are_declared_under() {
        use std::sync::atomic::{AtomicU32, Ordering};

        let shared = SharedSession::new(
            TokioTime::new(),
            test_zid(),
            SessionPolicy::of_original(wz_session_core::policy::Original::ZenohC),
        )
        .expect("test host entropy");
        shared.lock().node_ids.hand_out_from(Some(40));
        let no_op: SubscriberSink = Arc::new(|| Box::new(|_sample: &SampleRef<'_>| {}));
        let sub = shared
            .port_subscriber("wz/rows/s".to_owned(), Locality::Any, no_op)
            .expect("the id space has room");
        let handed = Arc::new(AtomicU32::new(0));
        let seen = Arc::clone(&handed);
        let sink: QueryableSink = Arc::new(move |_holder, id| {
            seen.store(id, Ordering::SeqCst);
            Box::new(|_query: &QueryRef<'_>, _out: &mut dyn ReplyOut| {})
        });
        let qbl = shared
            .declare_queryable_on_links(
                "wz/rows/q".to_owned(),
                WireKey::literal(),
                false,
                Locality::Any,
                LinkRestriction::Any,
                None,
                sink,
            )
            .expect("the id space has room")
            .id;
        assert_eq!(
            (sub, qbl),
            (40, 41),
            "both are numbered from the node's space"
        );
        assert_eq!(
            handed.load(Ordering::SeqCst),
            qbl,
            "the handler names the declared id"
        );
        assert_eq!(shared.next_entity_id(), Some(42));

        let guard = shared.lock();
        let sub_row = guard.subs[0].row.as_ref().map(|row| row.id().entity_id());
        let qbl_row = guard.qbls[0].row.as_ref().map(|row| row.id().entity_id());
        assert_eq!(
            sub_row,
            Some(sub),
            "the subscriber's row is declared under its id"
        );
        assert_eq!(
            qbl_row,
            Some(qbl),
            "the queryable's row is declared under its id"
        );
    }

    /// A node with no id left refuses a C queryable by want of one, its handler never made and
    /// nothing recorded, and the hold its retraction's declaration took given back. Red on a
    /// refusal that keeps that hold, or on a handler made before the half has an id for its row.
    #[cfg(feature = "queryable")]
    #[test]
    #[cfg_attr(
        miri,
        ignore = "debt: a key's hold keeps its declaration's count as an integer address (session_tables.rs:1687, 4027) and reads the facts past it (1442); the decl lane restores this test"
    )]
    fn a_c_queryable_with_no_id_left_is_refused_and_makes_no_handler() {
        use std::sync::atomic::{AtomicBool, Ordering};

        let shared = SharedSession::new(
            TokioTime::new(),
            test_zid(),
            SessionPolicy::of_original(wz_session_core::policy::Original::ZenohC),
        )
        .expect("test host entropy");
        let hold = shared
            .acquire_keyexpr("wz/spent".to_owned())
            .expect("a fresh session declares a key");
        let row = hold.row().expect("a hold names its row");
        let holds = shared.lock().tables.keyexpr(row).map(|row| row.holds());
        shared.lock().node_ids.hand_out_from(None);
        let made = Arc::new(AtomicBool::new(false));
        let seen = Arc::clone(&made);
        let sink: QueryableSink = Arc::new(move |_holder, _id| {
            seen.store(true, Ordering::SeqCst);
            Box::new(|_query: &QueryRef<'_>, _out: &mut dyn ReplyOut| {})
        });
        assert_eq!(
            shared
                .declare_queryable_on_links(
                    "wz/spent/q".to_owned(),
                    WireKey::literal(),
                    false,
                    Locality::Any,
                    LinkRestriction::Any,
                    // SAFETY: the hold was taken of `shared`, which stands for the read.
                    Some(RetractionKey::declared(unsafe { hold.mapping_id() }, "/q")),
                    sink,
                )
                .map(|declared| declared.id),
            Err(wz_capi_port::Refusal::NoEntityId)
        );
        assert!(!made.load(Ordering::SeqCst), "no handler was made");
        let guard = shared.lock();
        assert!(guard.qbls.is_empty(), "nothing is recorded");
        assert_eq!(
            guard.tables.keyexpr(row).map(|row| row.holds()),
            holds,
            "the key's hold is given back"
        );
    }

    /// zenoh-pico with its local subscriber switch on: a write filter and a matching
    /// listener that count the session's own entities see a subscriber whose locality
    /// admits session-local traffic, and stop seeing it when it is retracted; one whose
    /// locality is remote-only, and a filter that does not count local entities, see
    /// nothing. The matching listener hears both flips, inside the declare and the
    /// undeclare, as pico's write filter calls its listeners there.
    #[test]
    fn the_sessions_own_subscriber_counts_where_the_filter_counts_local_entities() {
        let shared = SharedSession::new(
            TokioTime::new(),
            test_zid(),
            SessionPolicy::of_original(wz_session_core::policy::Original::ZenohC),
        )
        .expect("test host entropy");
        let counting = shared
            .declare_write_filter(
                FilterPlane::Subscribers,
                "wz/local/**".to_owned(),
                &WireKey::literal(),
                None,
                Locality::Any,
            )
            .expect("a session with ids left declares")
            .id;
        let remote_only = shared
            .declare_write_filter(
                FilterPlane::Subscribers,
                "wz/local/**".to_owned(),
                &WireKey::literal(),
                None,
                Locality::Remote,
            )
            .expect("a session with ids left declares")
            .id;
        let heard = Arc::new(StdMutex::new(Vec::new()));
        let log = heard.clone();
        let sink: MatchingSink =
            MatchingSink::shared(move |matching| log.lock().unwrap().push(matching));
        shared.declare_plane_matching_listener(
            FilterPlane::Subscribers,
            "wz/local/a".to_owned(),
            sink,
            true,
        );
        let no_op: SubscriberSink = Arc::new(|| Box::new(|_sample: &SampleRef<'_>| {}));

        // A remote-only subscriber is no session-local match.
        let remote_sub = shared
            .port_subscriber("wz/local/a".to_owned(), Locality::Remote, no_op.clone())
            .expect("a session with ids left declares");
        assert!(shared.write_filter_active(counting));
        assert!(heard.lock().unwrap().is_empty());

        let local_sub = shared
            .port_subscriber("wz/local/a".to_owned(), Locality::Any, no_op)
            .expect("a session with ids left declares");
        assert!(
            !shared.write_filter_active(counting),
            "the session's own subscriber opens a filter that counts it"
        );
        assert!(
            shared.write_filter_active(remote_only),
            "and not one that does not"
        );
        assert_eq!(*heard.lock().unwrap(), vec![true]);

        shared.port_retract(local_sub);
        assert!(shared.write_filter_active(counting));
        assert_eq!(*heard.lock().unwrap(), vec![true, false]);
        shared.port_retract(remote_sub);
    }

    /// A session whose `local-subscriber` policy is off, zenoh-pico's own value, counts none of
    /// its own subscribers, as its put reaches none of them: a write filter and a matching
    /// listener asked to count them see nothing, and nor does the session's verdict of its own
    /// entities. Red on `SharedSession::counts_own` not being read where a filter or a listener
    /// is declared, or by `matching_verdict`.
    #[test]
    fn a_session_that_delivers_to_none_of_its_own_counts_none_of_them() {
        use wz_session_core::policy::Original;
        let policy = SessionPolicy::of_original(Original::ZenohPico);
        assert!(!policy.local_subscriber());
        let shared =
            SharedSession::new(TokioTime::new(), test_zid(), policy).expect("test host entropy");
        let counting = shared
            .declare_write_filter(
                FilterPlane::Subscribers,
                "wz/local/**".to_owned(),
                &WireKey::literal(),
                None,
                Locality::Any,
            )
            .expect("a session with ids left declares")
            .id;
        let heard = Arc::new(StdMutex::new(Vec::new()));
        let log = heard.clone();
        let sink: MatchingSink =
            MatchingSink::shared(move |matching| log.lock().unwrap().push(matching));
        shared.declare_plane_matching_listener(
            FilterPlane::Subscribers,
            "wz/local/a".to_owned(),
            sink,
            true,
        );
        let no_op: SubscriberSink = Arc::new(|| Box::new(|_sample: &SampleRef<'_>| {}));
        let local_sub = shared
            .port_subscriber("wz/local/a".to_owned(), Locality::Any, no_op)
            .expect("a session with ids left declares");
        assert!(
            shared.write_filter_active(counting),
            "the session's own subscriber opens no filter of a session that counts none"
        );
        assert!(heard.lock().unwrap().is_empty());
        assert!(!shared.matching_verdict(
            FilterPlane::Subscribers,
            "wz/local/a",
            Locality::SessionLocal
        ));
        shared.port_retract(local_sub);
    }

    /// The port's periodic job on this engine: a task of the `net` runtime that runs every period
    /// until it is stopped, and `stop_ticker` ends it for good. The count after the stop, and
    /// again a few periods later, is what says it ended and did not merely pause.
    #[cfg(feature = "advanced")]
    #[test]
    fn a_periodic_job_runs_until_it_is_stopped() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        use wz_capi_port::Tickers;

        let shared = SharedSession::new(
            TokioTime::new(),
            test_zid(),
            SessionPolicy::of_original(wz_session_core::policy::Original::ZenohC),
        )
        .expect("test host entropy");
        let runs = Arc::new(AtomicUsize::new(0));
        let count = runs.clone();
        let id = Tickers::start_ticker(
            &shared,
            10,
            wz_capi_port::Tick::shared(move || {
                count.fetch_add(1, Ordering::SeqCst);
                true
            }),
        )
        .expect("this engine runs periodic jobs");

        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while runs.load(Ordering::SeqCst) < 3 {
            assert!(std::time::Instant::now() < deadline, "no third run in 5 s");
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        Tickers::stop_ticker(&shared, id);
        Tickers::stop_ticker(&shared, id);
        std::thread::sleep(std::time::Duration::from_millis(30));
        let after = runs.load(Ordering::SeqCst);
        std::thread::sleep(std::time::Duration::from_millis(80));
        assert_eq!(
            runs.load(Ordering::SeqCst),
            after,
            "eight periods after the stop it had run no more"
        );
    }

    /// R311y557 — the CLOSING measurement for what R311y554 pinned as a named
    /// divergence, and the test that entry said would have to change.
    ///
    /// It asserted `delivered == 0` with the reasoning that the subscriber
    /// registries live on the per-face sessions, so a session with no peer had
    /// none holding the subscription. zenoh-c WOULD deliver here (its subscriber
    /// table is session-scope), so that was a real divergence, and it was
    /// reachable as an ordinary race rather than only as a configuration.
    ///
    /// Both halves are asserted, because they are separately omittable and only
    /// one of them was ever the hard part (R311y555, one level up): `publish`
    /// returns how many subscribers MATCHED, and the callback running is a
    /// different claim that only the drain establishes.
    #[test]
    fn publish_all_delivers_locally_with_no_face() {
        let shared = SharedSession::new(
            TokioTime::new(),
            test_zid(),
            SessionPolicy::of_original(wz_session_core::policy::Original::ZenohC),
        )
        .expect("test host entropy");
        let seen = Arc::new(StdMutex::new(Vec::<Vec<u8>>::new()));
        let sink_log = seen.clone();
        let sink: SubscriberSink = Arc::new(move || {
            let log = sink_log.clone();
            Box::new(move |sample: &SampleRef<'_>| {
                log.lock()
                    .expect("test mutex")
                    .push(sample.payload.to_vec());
            })
        });
        shared.port_subscriber("wz/no/face".to_owned(), Locality::Any, sink);

        let delivered = shared
            .publish_all(
                "wz/no/face",
                b"x",
                &PublishOptions::put().with_locality(Locality::Any),
            )
            .expect("a faceless publish is not an error");
        assert_eq!(
            delivered, 1,
            "the local plane holds the subscription independently of any face, \
             so an Any put with no peer connected still matches it"
        );
        assert_eq!(
            shared.drain_local_plane(),
            1,
            "the matched fire is STAGED by the publish and RUN by the drain — \
             the two are separately omittable and a match count alone would not \
             prove the callback ran"
        );
        assert_eq!(
            seen.lock().expect("test mutex").as_slice(),
            &[b"x".to_vec()],
            "the C subscriber callback received the payload exactly once"
        );
    }

    /// A get's legs at zero faces: one local leg, on the plane, exactly when its
    /// destination admits session-local traffic, and never a remote one. The pico
    /// ABI's own copy of this loop issued every leg on a face, so a session with no
    /// peer never reached its own queryable (open-debt item 914).
    #[test]
    fn a_faceless_get_issues_one_local_leg_where_its_destination_admits_one() {
        let shared = SharedSession::new(
            TokioTime::new(),
            test_zid(),
            SessionPolicy::of_original(wz_session_core::policy::Original::ZenohC),
        )
        .expect("test host entropy");
        for (destination, expected) in [
            (Locality::Any, vec![Locality::SessionLocal]),
            (Locality::SessionLocal, vec![Locality::SessionLocal]),
            (Locality::Remote, vec![]),
        ] {
            let mut legs = Vec::new();
            shared.fan_query(destination, QueryReach::default(), None, |leg| {
                legs.push(leg.locality());
                None
            });
            assert_eq!(legs, expected, "legs of a {destination:?} get with no face");
        }
    }

    /// R311y557 — a REMOTE-only subscriber still refuses its own session's put,
    /// with the local plane holding the subscription.
    ///
    /// The plane is not a bypass of `allowed_origin`: the filter is applied by
    /// the subscriber registry, and the plane registers with the caller's own
    /// value. Without this the plane would have SILENTLY widened every
    /// `Remote`-origin C subscriber, and the fan's own exactly-once leg could
    /// not tell the difference (it declares `Any`).
    #[test]
    fn a_remote_origin_subscriber_is_not_widened_by_the_local_plane() {
        let shared = SharedSession::new(
            TokioTime::new(),
            test_zid(),
            SessionPolicy::of_original(wz_session_core::policy::Original::ZenohC),
        )
        .expect("test host entropy");
        let hits = Arc::new(StdMutex::new(0usize));
        let sink_hits = hits.clone();
        let sink: SubscriberSink = Arc::new(move || {
            let hits = sink_hits.clone();
            Box::new(move |_sample: &SampleRef<'_>| {
                *hits.lock().expect("test mutex") += 1;
            })
        });
        shared.port_subscriber("wz/remote/only".to_owned(), Locality::Remote, sink);

        let delivered = shared
            .publish_all(
                "wz/remote/only",
                b"x",
                &PublishOptions::put().with_locality(Locality::Any),
            )
            .expect("a faceless publish is not an error");
        assert_eq!(
            delivered, 0,
            "a Remote-origin subscriber matches no local put"
        );
        assert_eq!(shared.drain_local_plane(), 0, "and stages nothing to run");
        assert_eq!(*hits.lock().expect("test mutex"), 0);
    }

    /// R311y557 — the ALIASED local leg, which shipped at R311y554 with no
    /// driver at all (the debt ledger's "cheapest real gap on this list").
    ///
    /// It is the aliased twin of `publish_all_delivers_locally_with_no_face`,
    /// and it is what proves the plane took `send_declare_keyexpr` in
    /// [`SharedSession::declare_keyexpr`]: without that the plane cannot resolve
    /// the id, `publish_aliased_auto` answers `UnknownMapping`, and an aliased
    /// put delivers on the wire and to nobody in-process.
    #[test]
    fn publish_aliased_all_delivers_locally_with_no_face() {
        let shared = SharedSession::new(
            TokioTime::new(),
            test_zid(),
            SessionPolicy::of_original(wz_session_core::policy::Original::ZenohC),
        )
        .expect("test host entropy");
        let seen = Arc::new(StdMutex::new(Vec::<Vec<u8>>::new()));
        let sink_log = seen.clone();
        let sink: SubscriberSink = Arc::new(move || {
            let log = sink_log.clone();
            Box::new(move |sample: &SampleRef<'_>| {
                log.lock()
                    .expect("test mutex")
                    .push(sample.payload.to_vec());
            })
        });
        shared.port_subscriber("wz/alias/target".to_owned(), Locality::Any, sink);
        let mapping = shared
            .declare_keyexpr("wz/alias/target".to_owned())
            .expect("the first alias id is not exhausted");

        let delivered = shared
            .publish_aliased_all(
                mapping,
                None,
                b"aliased",
                &PublishOptions::put().with_locality(Locality::Any),
            )
            .expect("a faceless aliased publish is not an error");
        assert_eq!(delivered, 1, "the plane resolved the alias and matched");
        assert_eq!(shared.drain_local_plane(), 1);
        assert_eq!(
            seen.lock().expect("test mutex").as_slice(),
            &[b"aliased".to_vec()]
        );
    }

    /// The plain-put parameters of `options` in a build that sends plain puts, and `None` in one
    /// that does not, after asserting that this is what the build says of itself
    /// (`SENDS_PLAIN_PUTS`: a build with no Push codec has no plain lane). A test of the lane has
    /// nothing to run in the second kind of
    /// build, and what it holds there is this assertion: the build answers that it has none.
    fn plain_params(
        options: &PublishOptions,
    ) -> Option<wz_session_core::publish_options::PlainPutParams> {
        let params = options.plain_put_params();
        assert_eq!(
            params.is_some(),
            wz_session_core::publish_options::SENDS_PLAIN_PUTS,
            "the build's answer for a plain Put is the build's one answer"
        );
        params
    }

    /// The plain lane of a declared key answers for a put that nothing in this node wants (it
    /// is sent to the faces, here none, and delivers to nobody), and STEPS ASIDE for one that
    /// this node's own subscriber wants, sending nothing, so that the general publish keeps
    /// the loopback leg that only it carries out. A put whose destination leaves the node out
    /// is plain whatever subscribes here.
    #[test]
    fn a_plain_put_on_a_declared_key_steps_aside_for_a_local_subscriber() {
        let shared = SharedSession::new(
            TokioTime::new(),
            test_zid(),
            SessionPolicy::of_original(wz_session_core::policy::Original::ZenohC),
        )
        .expect("test host entropy");
        let mapping = shared
            .declare_keyexpr("wz/plain/target".to_owned())
            .expect("the first alias id is not exhausted");
        if !wz_session_core::publish_options::SENDS_PLAIN_PUTS {
            // No plain lane in this build: what the test holds here is that the build says so.
            assert!(plain_params(&PublishOptions::put()).is_none());
            return;
        }
        let params =
            plain_params(&PublishOptions::put()).expect("a build with the lane sends plain puts");

        // Nobody here wants it: the lane answers, and the answer is the general publish's.
        assert!(
            matches!(
                shared.put_plain_declared("wz/plain/target", mapping, b"x", &params),
                Some(Ok(0))
            ),
            "no subscriber, no face: sent to nobody"
        );
        // A door that holds the session as the port's engine is answered the same.
        assert!(
            matches!(
                shared
                    .engine_ref()
                    .put_plain_declared("wz/plain/target", mapping, b"x", &params),
                Some(Ok(0))
            ),
            "the port's plain lane is the registry's"
        );

        let seen = Arc::new(StdMutex::new(Vec::<Vec<u8>>::new()));
        let sink_log = seen.clone();
        let sink: SubscriberSink = Arc::new(move || {
            let log = sink_log.clone();
            Box::new(move |sample: &SampleRef<'_>| {
                log.lock()
                    .expect("test mutex")
                    .push(sample.payload.to_vec());
            })
        });
        shared.port_subscriber("wz/plain/target".to_owned(), Locality::Any, sink);

        // A subscriber of this node wants it: the lane steps aside and delivers nothing...
        assert!(
            shared
                .put_plain_declared("wz/plain/target", mapping, b"y", &params)
                .is_none(),
            "a local subscriber wants it: the general publish owns the loopback leg"
        );
        assert!(
            shared
                .engine_ref()
                .put_plain_declared("wz/plain/target", mapping, b"y", &params)
                .is_none(),
            "the port steps aside for the same subscriber"
        );
        assert_eq!(
            shared.drain_local_plane(),
            0,
            "stepping aside staged nothing"
        );
        // ...and the general publish, which the caller then takes, delivers it.
        let delivered = shared
            .publish_declared_all(
                "wz/plain/target",
                mapping,
                b"y",
                &PublishOptions::put().with_locality(Locality::Any),
            )
            .expect("a faceless declared publish is not an error");
        assert_eq!(delivered, 1);
        assert_eq!(shared.drain_local_plane(), 1);
        assert_eq!(
            seen.lock().expect("test mutex").as_slice(),
            &[b"y".to_vec()]
        );

        // A destination that leaves this node out is plain whatever subscribes here.
        let remote_only = plain_params(&PublishOptions::put().with_locality(Locality::Remote))
            .expect("a build that sends a plain put sends this one");
        assert!(matches!(
            shared.put_plain_declared("wz/plain/target", mapping, b"z", &remote_only),
            Some(Ok(0))
        ));
        assert_eq!(shared.drain_local_plane(), 0);
    }

    /// The plain lane is the node's to give up, and only the node that states a traffic policy
    /// gives it up. In a build that CAN enforce a policy a node without one still takes the lane
    /// (the same destination that answers `Some` above), and a node with one is answered `None`
    /// for the identical put, so the general publish judges it. Both halves are asserted on one
    /// put: a build that dropped the lane for everyone would fail the first, and one that kept
    /// it for everyone would fail the second.
    #[cfg(feature = "interceptors")]
    #[test]
    fn only_a_node_that_states_a_policy_gives_up_the_plain_lane() {
        use wz_runtime_tokio::zenoh_config::ZenohNodeConfig;

        let put = |policy: crate::node_policy::NodePolicy| {
            let shared = SharedSession::new_with_resources(
                TokioTime::new(),
                test_zid(),
                SessionResources {
                    policy,
                    ..SessionResources::under(SessionPolicy::of_original(
                        wz_session_core::policy::Original::ZenohC,
                    ))
                },
            )
            .expect("test host entropy");
            let mapping = shared
                .declare_keyexpr("wz/plain/target".to_owned())
                .expect("the first alias id is not exhausted");
            let params = plain_params(&PublishOptions::put())
                .expect("a build that can enforce still sends plain puts");
            shared.put_plain_declared("wz/plain/target", mapping, b"x", &params)
        };
        if !wz_session_core::publish_options::SENDS_PLAIN_PUTS {
            // No plain lane in this build, for the node with a policy and the node without one.
            assert!(PublishOptions::put().plain_put_params().is_none());
            return;
        }
        let stated = ZenohNodeConfig::from_json5(
            r#"{ low_pass_filter: [ { messages: ["put"], key_exprs: ["wz/**"], size_limit: 4 } ] }"#,
        )
        .expect("a document a real zenohd starts on")
        .config;

        assert!(
            matches!(put(crate::node_policy::NodePolicy::default()), Some(Ok(0))),
            "a node with no policy keeps the lane"
        );
        assert!(
            put(crate::node_policy::NodePolicy::from_statement(
                &wz_open_plan::policy_statement::PolicyStatement::from_node_config(&stated)
                    .expect("compiles")
            ))
            .is_none(),
            "a node with a policy sends through the general publish, which judges the put"
        );
    }

    /// A bare write reads the plain form its filter's row keeps: held back while the filter says
    /// nothing matches, kept form or none, and held back too once the row is gone, as a filter the
    /// registry holds no more has no entity to write for.
    #[test]
    fn a_bare_put_reads_the_plain_form_its_filter_keeps() {
        let shared = SharedSession::new(
            TokioTime::new(),
            test_zid(),
            SessionPolicy::of_original(wz_session_core::policy::Original::ZenohC),
        )
        .expect("test host entropy");
        let mapping = shared
            .declare_keyexpr("wz/plain/kept".to_owned())
            .expect("the first alias id is not exhausted");
        let options = PublishOptions::put().with_locality(Locality::Remote);
        if !wz_session_core::publish_options::SENDS_PLAIN_PUTS {
            // No plain lane in this build: what the test holds here is that the build says so.
            assert!(plain_params(&options).is_none());
            return;
        }
        let params = plain_params(&options).expect("a build with the lane sends plain puts");
        let filter = shared
            .declare_write_filter(
                FilterPlane::Subscribers,
                "wz/plain/kept".to_owned(),
                &WireKey::literal(),
                None,
                Locality::Remote,
            )
            .expect("a session with ids left declares")
            .id;
        assert_eq!(shared.put_kept_plain(filter, b"x"), FilteredPut::Suppressed);
        shared.keep_write_filter_plain(filter, Some((params, mapping)));
        assert_eq!(shared.put_kept_plain(filter, b"x"), FilteredPut::Suppressed);
        shared.undeclare_write_filter(filter);
        assert_eq!(shared.put_kept_plain(filter, b"x"), FilteredPut::Suppressed);
    }

    /// Through the engine port a write filter's entry keeps the set its entity is limited to (a
    /// publisher's, `zext_declare_publisher`'s links in the pico ABI), and a bare write of that
    /// entity is not plain, as the plain lane writes every face: the general publish that follows
    /// sends it on the set (`publish_through_filter`). No set is never refused and limits nothing;
    /// a filter gone keeps nothing and is refused. The CONTROL is the filter limited to no set,
    /// whose bare write is held back as before, nothing matching it. Turned red by an entry that
    /// keeps no set (`limit_write_filter_links`) or a plain lane that writes a limited entity
    /// (`put_filtered_plain`).
    #[test]
    fn the_port_keeps_a_publishers_set_in_its_filters_entry() {
        let shared = SharedSession::new(
            TokioTime::new(),
            test_zid(),
            SessionPolicy::of_original(wz_session_core::policy::Original::ZenohC),
        )
        .expect("test host entropy");
        let declare = |key: &str| {
            wz_capi_port::SessionApi::declare_write_filter(
                &shared,
                FilterPlane::Subscribers,
                key,
                &WireKey::literal(),
                None,
                Locality::Remote,
                None,
            )
            .expect("an open session with ids left declares")
            .id
        };
        let limited = declare("wz/wf/limited");
        let every = declare("wz/wf/every");
        let one = LinkRestriction::only([0]).expect("one slot");
        assert_eq!(
            wz_capi_port::SessionApi::limit_write_filter_links(&shared, limited, one),
            Ok(())
        );
        assert_eq!(
            wz_capi_port::SessionApi::limit_write_filter_links(
                &shared,
                every,
                LinkRestriction::Any
            ),
            Ok(()),
            "no set is never refused"
        );
        assert_eq!(shared.filter_put(limited).map(|put| put.links), Some(one));
        assert_eq!(
            shared.filter_put(every).map(|put| put.links),
            Some(LinkRestriction::Any)
        );
        assert_eq!(
            shared.put_kept_plain(limited, b"x"),
            FilteredPut::NotPlain,
            "a limited entity's write takes the general publish"
        );
        assert_eq!(
            shared.put_kept_plain(every, b"x"),
            FilteredPut::Suppressed,
            "CONTROL"
        );
        wz_capi_port::SessionApi::undeclare_write_filter(&shared, limited);
        assert_eq!(
            wz_capi_port::SessionApi::limit_write_filter_links(&shared, limited, one),
            Err(wz_capi_port::Refusal::Closed),
            "a filter gone keeps nothing"
        );
    }

    /// The plain lane behind a write filter answers as the filter and the lane answer one
    /// after the other: a filter nothing matches suppresses the put (every time, the first
    /// from the registries and the later ones from the kept answer), a put through a filter the
    /// registry holds no more is suppressed too, its entity gone, and a put through a filter that
    /// counts the session's own entities, which this node's own subscriber matches, steps aside.
    #[test]
    fn a_plain_put_behind_a_write_filter_answers_as_the_filter_and_the_lane_do() {
        let shared = SharedSession::new(
            TokioTime::new(),
            test_zid(),
            SessionPolicy::of_original(wz_session_core::policy::Original::ZenohC),
        )
        .expect("test host entropy");
        let mapping = shared
            .declare_keyexpr("wz/plain/filtered".to_owned())
            .expect("the first alias id is not exhausted");
        let options = PublishOptions::put().with_locality(Locality::Remote);
        if !wz_session_core::publish_options::SENDS_PLAIN_PUTS {
            // No plain lane in this build: what the test holds here is that the build says so.
            assert!(plain_params(&options).is_none());
            return;
        }
        let params = plain_params(&options).expect("a build with the lane sends plain puts");
        let filter = shared
            .declare_write_filter(
                FilterPlane::Subscribers,
                "wz/plain/filtered".to_owned(),
                &WireKey::literal(),
                None,
                Locality::Remote,
            )
            .expect("a session with ids left declares")
            .id;

        // No face has said it matches: suppressed, and the same on every later put.
        for _ in 0..3 {
            assert_eq!(
                shared.put_plain_filtered(filter, b"x", &params),
                FilteredPut::Suppressed
            );
        }
        assert!(shared.write_filter_active(filter));

        // A filter the registry does not hold names no entity: nothing is sent.
        assert_eq!(
            shared.put_plain_filtered(filter.wrapping_add(1000), b"x", &params),
            FilteredPut::Suppressed
        );

        // A filter that is gone is a filter that is not held.
        shared.undeclare_write_filter(filter);
        assert_eq!(
            shared.put_plain_filtered(filter, b"x", &params),
            FilteredPut::Suppressed
        );

        // A put this node's own subscriber wants steps aside, sending nothing: its filter counts
        // the session's own entities, so the subscriber is a match.
        let sink: SubscriberSink = Arc::new(|| Box::new(move |_sample: &SampleRef<'_>| {}));
        shared.port_subscriber("wz/plain/filtered".to_owned(), Locality::Any, sink);
        let local_filter = shared
            .declare_write_filter(
                FilterPlane::Subscribers,
                "wz/plain/filtered".to_owned(),
                &WireKey::aliased_tail(mapping, 0),
                None,
                Locality::Any,
            )
            .expect("a session with ids left declares")
            .id;
        let local = plain_params(&PublishOptions::put().with_locality(Locality::Any))
            .expect("a build that sends a plain put sends this one");
        assert_eq!(
            shared.put_plain_filtered(local_filter, b"x", &local),
            FilteredPut::NotPlain
        );
        assert_eq!(
            shared.drain_local_plane(),
            0,
            "stepping aside staged nothing"
        );
    }

    /// R311y557 — an UNDECLARED alias stops delivering in-process.
    ///
    /// The negative arm that makes the test above a claim about the mapping
    /// rather than about the keyexpr: with the plane's retraction omitted this
    /// still delivers, because the plane's outbound table would keep the entry
    /// the faces had dropped.
    #[test]
    fn an_undeclared_alias_no_longer_delivers_locally() {
        let shared = SharedSession::new(
            TokioTime::new(),
            test_zid(),
            SessionPolicy::of_original(wz_session_core::policy::Original::ZenohC),
        )
        .expect("test host entropy");
        let hits = Arc::new(StdMutex::new(0usize));
        let sink_hits = hits.clone();
        let sink: SubscriberSink = Arc::new(move || {
            let hits = sink_hits.clone();
            Box::new(move |_sample: &SampleRef<'_>| {
                *hits.lock().expect("test mutex") += 1;
            })
        });
        shared.port_subscriber("wz/alias/gone".to_owned(), Locality::Any, sink);
        let mapping = shared
            .declare_keyexpr("wz/alias/gone".to_owned())
            .expect("the first alias id is not exhausted");
        shared.undeclare_keyexpr(mapping);

        let delivered = shared
            .publish_aliased_all(
                mapping,
                None,
                b"aliased",
                &PublishOptions::put().with_locality(Locality::Any),
            )
            .expect("publishing on a retracted alias is not a fanout error");
        assert_eq!(delivered, 0, "the retracted id resolves on neither leg");
        assert_eq!(shared.drain_local_plane(), 0);
        assert_eq!(*hits.lock().expect("test mutex"), 0);
    }

    /// A key acquired twice is ONE declaration with two holders, and it stays
    /// declared until the second holder lets go.
    ///
    /// Read off the local plane's alias table, because that is where a
    /// retraction shows: while the key is held the alias resolves and an aliased
    /// put reaches the subscriber, and once the LAST holder has released it the
    /// same put reaches nobody. The first release is the arm that matters — a
    /// count that retracted on it would leave the second holder naming an id the
    /// peer no longer has.
    #[test]
    #[cfg_attr(
        miri,
        ignore = "debt: a key's hold keeps its declaration's count as an integer address (session_tables.rs:1687, 4027) and reads the facts past it (1442); the decl lane restores this test"
    )]
    fn a_key_acquired_twice_is_retracted_by_its_last_holder() {
        let shared = SharedSession::new(
            TokioTime::new(),
            test_zid(),
            SessionPolicy::of_original(wz_session_core::policy::Original::ZenohC),
        )
        .expect("test host entropy");
        let hits = Arc::new(StdMutex::new(0usize));
        let sink_hits = hits.clone();
        let sink: SubscriberSink = Arc::new(move || {
            let hits = sink_hits.clone();
            Box::new(move |_sample: &SampleRef<'_>| {
                *hits.lock().expect("test mutex") += 1;
            })
        });
        shared.port_subscriber("wz/res/shared".to_owned(), Locality::Any, sink);
        let first = shared
            .acquire_keyexpr("wz/res/shared".to_owned())
            .expect("the first id is not exhausted");
        let second = shared
            .acquire_keyexpr("wz/res/shared".to_owned())
            .expect("a held key answers with its id");
        assert_eq!(
            first, second,
            "the same key is the same id, in the same row"
        );
        assert_eq!(
            shared.keyexpr_declarations().len(),
            1,
            "and one declaration, not two"
        );

        // SAFETY: the hold was taken of `shared`, which stands for the read.
        let id = unsafe { first.mapping_id() };
        let put = |shared: &SharedSession| {
            let delivered = shared
                .publish_aliased_all(
                    id,
                    None,
                    b"x",
                    &PublishOptions::put().with_locality(Locality::Any),
                )
                .expect("an aliased publish is not a fanout error");
            (delivered, shared.drain_local_plane())
        };

        first.release(&shared);
        assert_eq!(
            put(&shared),
            (1, 1),
            "one holder is left, so the alias still resolves"
        );
        assert_eq!(shared.keyexpr_declarations().len(), 1);

        second.release(&shared);
        assert_eq!(
            put(&shared),
            (0, 0),
            "the last holder has let go, so the alias resolves on neither leg"
        );
        assert!(shared.keyexpr_declarations().is_empty());
        assert_eq!(*hits.lock().expect("test mutex"), 1);
    }

    /// An entry lets go of the declarations it held by their rows, not by their ids: a declaration
    /// retracted whatever held it, whose id a later declaration takes again once the ids wrap, is
    /// not the one the entry's going lets go of. The ids are minted from the last, so they wrap at
    /// the next declaration and the id comes again within as many as it is from 1. Turned red by
    /// an entry that lets go by the id (`release_named` through `release_keyexpr`), which
    /// retracts the new declaration.
    #[test]
    #[cfg_attr(
        miri,
        ignore = "debt: a key's hold keeps its declaration's count as an integer address (session_tables.rs:1687, 4027) and reads the facts past it (1442); the decl lane restores this test"
    )]
    fn an_entrys_going_spares_a_declaration_that_took_a_retracted_id_again() {
        let shared = SharedSession::new(
            TokioTime::new(),
            test_zid(),
            SessionPolicy::of_original(wz_session_core::policy::Original::ZenohC),
        )
        .expect("test host entropy");
        let sink: SubscriberSink = Arc::new(|| Box::new(|_sample: &SampleRef<'_>| {}));
        let old = shared
            .acquire_keyexpr("wz/held/old".to_owned())
            .expect("the first id is not exhausted");
        // SAFETY: the hold was taken of `shared`, which stands for the read.
        let old = unsafe { old.mapping_id() };
        let sub = shared
            .port_subscriber_on_links(
                "wz/held/old/x".to_owned(),
                WireKey::aliased_tail(old, "/x".len()),
                Locality::Any,
                LinkRestriction::Any,
                None,
                sink,
            )
            .expect("declared")
            .id;
        // Retracted whatever holds it, as the program's undeclaration of its key does.
        shared.undeclare_keyexpr(old);
        // The last id, then 1 onward: declarations made and let go of come to the retracted id
        // again.
        shared.expr_ids_from(ExprId::MAX);
        let again = (0..=old)
            .find_map(|_| {
                let hold = shared
                    .acquire_keyexpr("wz/held/new".to_owned())
                    .expect("an id is free");
                // SAFETY: the hold was taken of `shared`, which stands for the read.
                if unsafe { hold.mapping_id() } == old {
                    return Some(hold);
                }
                hold.release(&shared);
                None
            })
            .expect("the retracted id is minted again");
        shared.port_retract(sub);
        assert_eq!(
            shared.keyexpr_declarations(),
            vec![(old, "wz/held/new".to_owned())],
            "the new declaration stands after the old holder went"
        );
        again.release(&shared);
        assert!(shared.keyexpr_declarations().is_empty());
    }

    /// `declare_keyexpr` is not `acquire_keyexpr`: each call is its own
    /// declaration with its own id, which is what the other ABI relies on and
    /// what this change must leave alone.
    #[test]
    fn declare_keyexpr_still_gives_every_call_its_own_id() {
        let shared = SharedSession::new(
            TokioTime::new(),
            test_zid(),
            SessionPolicy::of_original(wz_session_core::policy::Original::ZenohC),
        )
        .expect("test host entropy");
        let first = shared
            .declare_keyexpr("wz/res/own".to_owned())
            .expect("the first id is not exhausted");
        let second = shared
            .declare_keyexpr("wz/res/own".to_owned())
            .expect("the second id is not exhausted");
        assert_ne!(first, second);
        assert_eq!(shared.keyexpr_declarations().len(), 2);
    }

    /// R311y557 — `z_delete`'s local leg end to end through the registry, which
    /// the debt ledger recorded as unit-tested-only on the option struct and
    /// never driven through a delivery.
    ///
    /// The kind is what is asserted, not just the arrival: a Del that arrived as
    /// a Put would satisfy an arrival-only assertion and mean the opposite thing
    /// to the C subscriber.
    #[test]
    fn a_delete_reaches_the_local_plane_as_a_del() {
        let shared = SharedSession::new(
            TokioTime::new(),
            test_zid(),
            SessionPolicy::of_original(wz_session_core::policy::Original::ZenohC),
        )
        .expect("test host entropy");
        let kinds = Arc::new(StdMutex::new(Vec::<bool>::new()));
        let sink_kinds = kinds.clone();
        let sink: SubscriberSink = Arc::new(move || {
            let kinds = sink_kinds.clone();
            Box::new(move |sample: &SampleRef<'_>| {
                kinds
                    .lock()
                    .expect("test mutex")
                    .push(sample.kind == wz_runtime_tokio::sample::SampleKind::Del);
            })
        });
        shared.port_subscriber("wz/del/local".to_owned(), Locality::Any, sink);

        let delivered = shared
            .publish_all(
                "wz/del/local",
                &[],
                &PublishOptions::del().with_locality(Locality::Any),
            )
            .expect("a faceless delete is not an error");
        assert_eq!(delivered, 1);
        assert_eq!(shared.drain_local_plane(), 1);
        assert_eq!(
            kinds.lock().expect("test mutex").as_slice(),
            &[true],
            "the local leg carries the Del kind, not a Put with an empty payload"
        );
    }

    use std::sync::atomic::{AtomicUsize, Ordering};

    /// A sink whose `Drop` is observable — the C `drop(context)` stand-in.
    struct DropProbe(Arc<AtomicUsize>);

    impl Drop for DropProbe {
        fn drop(&mut self) {
            self.0.fetch_add(1, Ordering::SeqCst);
        }
    }

    /// A node whose plane registers the matching rows of the tests below.
    fn matching_node() -> Arc<SharedSession> {
        Arc::new(
            SharedSession::new(
                TokioTime::new(),
                test_zid(),
                SessionPolicy::of_original(wz_session_core::policy::Original::ZenohC),
            )
            .expect("test host entropy"),
        )
    }

    /// A subscriber sink that keeps nothing.
    fn quiet_subscriber() -> SubscriberSink {
        Arc::new(|| Box::new(|_sample: &SampleRef<'_>| {}))
    }

    /// A listener of the session's own subscribers on `keyexpr`, telling `observed` each verdict.
    fn local_listener(
        shared: &SharedSession,
        keyexpr: &str,
        observed: &Arc<StdMutex<Vec<bool>>>,
    ) -> MatchId {
        let log = Arc::clone(observed);
        shared.declare_matching_listener_in(
            FilterPlane::Subscribers,
            keyexpr.to_owned(),
            MatchingSink::shared(move |now| log.lock().unwrap().push(now)),
            Locality::SessionLocal,
        )
    }

    /// A listener whose closure owns `probe` and parks inside each call until `release` is told,
    /// telling `entered` first: a call provably in flight.
    fn parked_listener(
        shared: &SharedSession,
        keyexpr: &str,
        probe: DropProbe,
    ) -> (
        MatchId,
        std::sync::mpsc::Receiver<()>,
        std::sync::mpsc::Sender<()>,
    ) {
        let (entered_tx, entered_rx) = std::sync::mpsc::channel::<()>();
        let (release_tx, release_rx) = std::sync::mpsc::channel::<()>();
        let release_rx = StdMutex::new(release_rx);
        let id = shared.declare_matching_listener_in(
            FilterPlane::Subscribers,
            keyexpr.to_owned(),
            MatchingSink::shared(move |_now| {
                let _ = &probe;
                entered_tx.send(()).expect("the test thread is waiting");
                release_rx
                    .lock()
                    .unwrap()
                    .recv()
                    .expect("the test thread releases the call");
            }),
            Locality::SessionLocal,
        );
        (id, entered_rx, release_tx)
    }

    /// R311y528 — two threads moving one listener's verdict never call its C closure at once,
    /// and C observes the flips in the order the watch computed them: strictly alternating, and
    /// ending on the verdict the declarations leave. Red on a delivery that calls the closure
    /// outside the row's cell (two drainers inside it at once), or on a verdict staged without
    /// its place in the cell's order (two equal verdicts in a row, or a last one that is not the
    /// declarations').
    #[test]
    fn two_threads_moving_one_listener_call_it_one_at_a_time_and_in_order() {
        let shared = matching_node();
        let inflight = Arc::new(AtomicUsize::new(0));
        let overlaps = Arc::new(AtomicUsize::new(0));
        let observed = Arc::new(StdMutex::new(Vec::new()));
        let sink = {
            let (inflight, overlaps, log) = (inflight.clone(), overlaps.clone(), observed.clone());
            MatchingSink::shared(move |now| {
                if inflight.fetch_add(1, Ordering::SeqCst) != 0 {
                    overlaps.fetch_add(1, Ordering::SeqCst);
                }
                log.lock().unwrap().push(now);
                std::thread::yield_now();
                inflight.fetch_sub(1, Ordering::SeqCst);
            })
        };
        shared.declare_matching_listener_in(
            FilterPlane::Subscribers,
            "wz/m/race".to_owned(),
            sink,
            Locality::SessionLocal,
        );
        let movers: Vec<_> = (0..2)
            .map(|_| {
                let shared = Arc::clone(&shared);
                std::thread::spawn(move || {
                    for _ in 0..100 {
                        let id = shared
                            .port_subscriber(
                                "wz/m/race".to_owned(),
                                Locality::Any,
                                quiet_subscriber(),
                            )
                            .expect("a session with ids left declares");
                        shared.port_retract(id);
                    }
                })
            })
            .collect();
        for mover in movers {
            mover.join().expect("the mover runs to its end");
        }
        shared.drain_local_plane();
        assert_eq!(
            overlaps.load(Ordering::SeqCst),
            0,
            "two threads were inside the C closure at once"
        );
        let observed = observed.lock().unwrap();
        assert!(
            observed.windows(2).all(|pair| pair[0] != pair[1]),
            "a verdict was delivered out of its order: {observed:?}"
        );
        assert_eq!(observed.first(), Some(&true));
        assert_eq!(
            observed.last(),
            Some(&false),
            "the declarations leave no subscriber"
        );
    }

    /// The verdict is one for the node: a second subscriber is not a second `true`, one going
    /// while another stays is silent, only the last going delivers `false`, and undeclaring one
    /// already gone moves nothing. Red on a listener that hands C each judgement of its watch,
    /// which would deliver `[true, true, false, false]`.
    #[test]
    fn the_verdict_moves_only_with_the_union() {
        let shared = matching_node();
        let observed = Arc::new(StdMutex::new(Vec::new()));
        local_listener(&shared, "wz/m/union", &observed);
        let declare = || {
            shared
                .port_subscriber("wz/m/union".to_owned(), Locality::Any, quiet_subscriber())
                .expect("a session with ids left declares")
        };
        let (first, second) = (declare(), declare());
        shared.port_retract(first);
        assert_eq!(
            *observed.lock().unwrap(),
            vec![true],
            "the second still matches"
        );
        shared.port_retract(second);
        shared.port_retract(second);
        assert_eq!(*observed.lock().unwrap(), vec![true, false]);
    }

    /// R311y535 — undeclaring a listener frees its C context at the call, and a verdict that
    /// moves afterwards is not delivered. Red on an undeclare that leaves the row in the entry
    /// (the context falls with whatever holds the row last), or on a row whose cell is not killed.
    #[test]
    fn undeclaring_a_listener_frees_its_context_at_the_call_and_silences_it() {
        let shared = matching_node();
        let dropped = Arc::new(AtomicUsize::new(0));
        let observed = Arc::new(StdMutex::new(Vec::new()));
        let id = {
            let probe = DropProbe(dropped.clone());
            let log = observed.clone();
            shared.declare_matching_listener_in(
                FilterPlane::Subscribers,
                "wz/m/free".to_owned(),
                MatchingSink::shared(move |now| {
                    let _ = &probe;
                    log.lock().unwrap().push(now);
                }),
                Locality::SessionLocal,
            )
        };
        let subscriber = shared
            .port_subscriber("wz/m/free".to_owned(), Locality::Any, quiet_subscriber())
            .expect("a session with ids left declares");
        assert_eq!(*observed.lock().unwrap(), vec![true]);
        assert_eq!(dropped.load(Ordering::SeqCst), 0, "not freed while live");
        shared.undeclare_matching_listener(id);
        assert_eq!(
            dropped.load(Ordering::SeqCst),
            1,
            "the context is freed by the undeclare"
        );
        shared.port_retract(subscriber);
        assert_eq!(
            *observed.lock().unwrap(),
            vec![true],
            "an undeclared listener is told nothing"
        );
        shared.undeclare_matching_listener(id);
        assert_eq!(dropped.load(Ordering::SeqCst), 1, "nothing is freed twice");
    }

    /// R311y535 — an undeclare WAITS for a call in flight on another thread, so it never frees a
    /// context another thread is executing in. Deterministic: the closure parks inside its call
    /// until the test releases it. Red on an undeclare that does not wait on the row's release.
    #[test]
    fn an_undeclare_waits_for_a_call_in_flight() {
        let shared = matching_node();
        let dropped = Arc::new(AtomicUsize::new(0));
        let (id, entered, release) =
            parked_listener(&shared, "wz/m/wait", DropProbe(dropped.clone()));
        let mover = {
            let shared = Arc::clone(&shared);
            std::thread::spawn(move || {
                shared
                    .port_subscriber("wz/m/wait".to_owned(), Locality::Any, quiet_subscriber())
                    .expect("a session with ids left declares")
            })
        };
        entered.recv().expect("the call is entered");
        let retired = Arc::new(AtomicUsize::new(0));
        let retirer = {
            let (shared, retired) = (Arc::clone(&shared), retired.clone());
            std::thread::spawn(move || {
                shared.undeclare_matching_listener(id);
                retired.store(1, Ordering::SeqCst);
            })
        };
        // Proving it is still blocked: a slow machine only makes the claim stronger.
        std::thread::sleep(std::time::Duration::from_millis(200));
        assert_eq!(
            retired.load(Ordering::SeqCst),
            0,
            "the undeclare returned while a call was inside the C closure"
        );
        release.send(()).expect("the call is parked");
        mover.join().expect("the declaration completes");
        retirer.join().expect("the undeclare completes");
        assert_eq!(retired.load(Ordering::SeqCst), 1);
        assert_eq!(
            dropped.load(Ordering::SeqCst),
            1,
            "the context is freed by the time the undeclare returns"
        );
    }

    /// R311y535 — a listener undeclared from inside its own call does not deadlock, and its
    /// context is freed as the call returns. Red on an undeclare that waits whatever thread it
    /// runs on (this test then hangs), or on a cell that keeps the closure past its last call.
    #[test]
    fn an_undeclare_from_inside_the_call_does_not_deadlock() {
        let shared = matching_node();
        let dropped = Arc::new(AtomicUsize::new(0));
        let reentered = Arc::new(AtomicUsize::new(0));
        let me: Arc<std::sync::OnceLock<(std::sync::Weak<SharedSession>, MatchId)>> =
            Arc::new(std::sync::OnceLock::new());
        let id = {
            let (probe, reentered, me) =
                (DropProbe(dropped.clone()), reentered.clone(), me.clone());
            shared.declare_matching_listener_in(
                FilterPlane::Subscribers,
                "wz/m/inside".to_owned(),
                MatchingSink::shared(move |_now| {
                    let _ = &probe;
                    let (weak, id) = me.get().expect("the id is known before the first call");
                    if let Some(shared) = weak.upgrade() {
                        shared.undeclare_matching_listener(*id);
                        reentered.fetch_add(1, Ordering::SeqCst);
                    }
                }),
                Locality::SessionLocal,
            )
        };
        assert!(me.set((Arc::downgrade(&shared), id)).is_ok());
        shared
            .port_subscriber("wz/m/inside".to_owned(), Locality::Any, quiet_subscriber())
            .expect("a session with ids left declares");
        assert_eq!(
            reentered.load(Ordering::SeqCst),
            1,
            "the call ran to its end"
        );
        assert_eq!(
            dropped.load(Ordering::SeqCst),
            1,
            "the context is freed as the call returns"
        );
    }

    /// An undeclare made inside a delivery of the listener's session frees at once the context
    /// of a listener no call holds, and does not wait for a call another thread is making: that
    /// context is freed as the call returns. Red on an undeclare that waits inside a delivery,
    /// which hangs here, or on one that leaves an idle listener's closure in its cell.
    #[test]
    fn an_undeclare_inside_a_delivery_frees_what_no_call_holds_and_waits_for_none() {
        let shared = matching_node();
        let free_dropped = Arc::new(AtomicUsize::new(0));
        let free = {
            let probe = DropProbe(free_dropped.clone());
            shared.declare_matching_listener_in(
                FilterPlane::Subscribers,
                "wz/m/idle".to_owned(),
                MatchingSink::shared(move |_now| {
                    let _ = &probe;
                }),
                Locality::SessionLocal,
            )
        };
        let held_dropped = Arc::new(AtomicUsize::new(0));
        let (held, entered, release) =
            parked_listener(&shared, "wz/m/held", DropProbe(held_dropped.clone()));
        let mover = {
            let shared = Arc::clone(&shared);
            std::thread::spawn(move || {
                shared
                    .port_subscriber("wz/m/held".to_owned(), Locality::Any, quiet_subscriber())
                    .expect("a session with ids left declares")
            })
        };
        entered.recv().expect("the call is entered");
        shared.deliveries().within(|| {
            shared.undeclare_matching_listener(free);
            shared.undeclare_matching_listener(held);
        });
        assert_eq!(
            free_dropped.load(Ordering::SeqCst),
            1,
            "a listener no call holds is freed at once"
        );
        assert_eq!(
            held_dropped.load(Ordering::SeqCst),
            0,
            "the call in flight still holds its context"
        );
        release.send(()).expect("the call is parked");
        mover.join().expect("the declaration completes");
        assert_eq!(
            held_dropped.load(Ordering::SeqCst),
            1,
            "freed as the call returned"
        );
    }

    /// Whether a session tells its own liveliness subscribers of its own tokens is its ABI's
    /// choice ([`SessionResources::liveliness_to_self`]): zenoh's does, with the put when a
    /// token is declared, the delete when it is retracted, and the replay a history asks for;
    /// zenoh-pico's tells of its peers' tokens alone. The get is answered the same way.
    #[cfg(feature = "liveliness")]
    #[test]
    fn a_session_tells_its_own_liveliness_subscribers_of_its_own_tokens_when_its_abi_says_so() {
        let heard = |to_self: bool| {
            let shared = SharedSession::new_with_resources(
                TokioTime::new(),
                test_zid(),
                SessionResources {
                    liveliness_to_self: to_self,
                    ..SessionResources::under(SessionPolicy::of_original(
                        wz_session_core::policy::Original::ZenohC,
                    ))
                },
            )
            .expect("test host entropy");
            let told = Arc::new(StdMutex::new(Vec::new()));
            let sink = |told: &Arc<StdMutex<Vec<String>>>| {
                let told = told.clone();
                move |sample: LivelinessSample<'_>| {
                    told.lock()
                        .unwrap()
                        .push(format!("{} {:?}", sample.keyexpr, sample.kind));
                }
            };
            shared
                .port_liveliness_subscriber("wz/live/**", false, LinkRestriction::Any, sink(&told))
                .expect("declares");
            let token = shared
                .port_token("wz/live/a", LinkRestriction::Any)
                .expect("declares");
            let _apart = shared
                .port_token("wz/other", LinkRestriction::Any)
                .expect("declares");
            let replayed = Arc::new(StdMutex::new(Vec::new()));
            shared
                .port_liveliness_subscriber(
                    "wz/live/*",
                    true,
                    LinkRestriction::Any,
                    sink(&replayed),
                )
                .expect("declares");
            let mut found = Vec::new();
            let answered = shared.answer_liveliness_get_locally("wz/live/*", |view| {
                found.push(view.keyexpr.to_owned());
            });
            assert_eq!(answered, found.len());
            shared.port_retract(token);
            let told = told.lock().unwrap().clone();
            let replayed = replayed.lock().unwrap().clone();
            (told, replayed, found)
        };

        let (told, replayed, found) = heard(true);
        assert_eq!(told, ["wz/live/a Put", "wz/live/a Delete"]);
        assert_eq!(
            replayed,
            ["wz/live/a Put", "wz/live/a Delete"],
            "the history lists the token, and the retraction follows"
        );
        assert_eq!(found, ["wz/live/a"]);

        let (told, replayed, found) = heard(false);
        assert!(
            told.is_empty(),
            "zenoh-pico tells of its peers' tokens alone"
        );
        assert!(replayed.is_empty());
        assert!(found.is_empty());
    }

    /// A port callback minted per leg is told of the session's own token through a leg the
    /// registry minted for it, not through the one the callback was made with. Turned red by a
    /// registry whose legs call the port's callback through its first leg.
    #[cfg(feature = "liveliness")]
    #[test]
    fn a_callback_minted_per_leg_is_told_through_the_legs_the_registry_mints() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        let shared = SharedSession::new_with_resources(
            TokioTime::new(),
            test_zid(),
            SessionResources {
                liveliness_to_self: true,
                ..SessionResources::under(SessionPolicy::of_original(
                    wz_session_core::policy::Original::ZenohC,
                ))
            },
        )
        .expect("test host entropy");
        let told = Arc::new(StdMutex::new(Vec::new()));
        let sink = {
            let minted = AtomicUsize::new(0);
            let told = Arc::clone(&told);
            wz_capi_port::LivelinessSink::per_leg(
                move || -> Box<wz_capi_port::SharedLivelinessFn> {
                    let leg = minted.fetch_add(1, Ordering::SeqCst);
                    let told = Arc::clone(&told);
                    Box::new(move |sample: LivelinessSample<'_>| {
                        told.lock()
                            .unwrap()
                            .push((leg, format!("{} {:?}", sample.keyexpr, sample.kind)));
                    })
                },
            )
        };
        wz_capi_port::SessionApi::declare_entity_on_link_set(
            &shared,
            "wz/legs/**",
            WireKey::literal(),
            LinkRestriction::Any,
            None,
            wz_capi_port::EntityOrder::liveliness_subscriber(false, sink),
        )
        .expect("declares");
        let token = shared
            .port_token("wz/legs/a", LinkRestriction::Any)
            .expect("declares");
        shared.port_retract(token);
        let told = told.lock().unwrap().clone();
        assert_eq!(
            told.iter()
                .map(|(_, change)| change.as_str())
                .collect::<Vec<_>>(),
            ["wz/legs/a Put", "wz/legs/a Delete"]
        );
        assert!(
            told.iter().all(|(leg, _)| *leg != 0),
            "told through the legs the registry minted, not the first: {told:?}"
        );
    }
}

/// The registry's decision for a face that comes up to a node it may already hold
/// ([`admission_of`], which [`SharedSession::face_up`] and
/// [`SharedSession::refuses_inbound_from`] both read). The rule itself is
/// `wz_session_core::link_admission`'s and is held there; these hold that this registry hands it
/// the right facts: which face is held, in which direction, and the node's zid however spelled.
#[cfg(test)]
mod admission_tests {
    use super::*;

    const LOW: [u8; 1] = [0x10];
    const HIGH: [u8; 1] = [0xa0];
    const NODE: [u8; 1] = [0x42];

    /// The decision for face `1` to `NODE`, against `held`: `(id, zid, dialled)` rows.
    fn decide(
        local: &[u8],
        held: &[(u64, Option<&[u8]>, bool)],
        zid: Option<&[u8]>,
        dialled: bool,
    ) -> Admission {
        admission_of(
            SessionPolicy::defaults().link_tie_order(),
            local,
            held.iter().copied(),
            1,
            zid,
            dialled,
        )
    }

    /// The zids are ranked by the number each is, not by its first byte: of two links that crossed,
    /// the one the lower number dialled is kept.
    #[test]
    fn the_link_kept_is_the_one_the_lower_number_dialled() {
        use wz_session_core::policy::LinkTieOrder;
        const A: [u8; 2] = [0x01, 0xff];
        const B: [u8; 2] = [0x02, 0x00];
        // The link `local` dialled, as it comes up beside the one `node` dialled.
        let own_dial = |local: &[u8], node: &[u8]| {
            admission_of(
                LinkTieOrder::ZidNumber,
                local,
                [(2u64, Some(node), false)].into_iter(),
                1,
                Some(node),
                true,
            )
        };
        // The first byte is the least significant, so B is the lower.
        assert_eq!(own_dial(&A, &B), Admission::Refuse);
        assert_eq!(own_dial(&B, &A), Admission::Replace(2));
    }

    /// A registry holds the snapshot it is made under, not the build's.
    #[test]
    fn a_registry_holds_the_snapshot_it_is_made_under() {
        use wz_session_core::policy::CrossingLinks;
        let mut handed = SessionPolicy::of_original(wz_session_core::policy::Original::ZenohC);
        let other = match handed.crossing_links() {
            CrossingLinks::TieByZid => CrossingLinks::KeepEach,
            CrossingLinks::KeepEach => CrossingLinks::TieByZid,
        };
        if handed.select_crossing_links(other).is_err() {
            // The build allows one value: there is no other snapshot to hand.
            return;
        }
        let shared = SharedSession::new(TokioTime::new(), [0x11; 16].into(), handed)
            .expect("test host entropy");
        assert_eq!(*shared.session_policy(), handed);
        assert_eq!(shared.session_policy().crossing_links(), other);
    }

    #[test]
    fn a_face_to_a_node_no_face_holds_is_admitted() {
        assert_eq!(decide(&LOW, &[], Some(&NODE), true), Admission::Admit);
        assert_eq!(
            decide(&LOW, &[(2, Some(&[0x77]), true)], Some(&NODE), true),
            Admission::Admit,
            "a face to another node is no reason to refuse this one"
        );
    }

    #[test]
    fn a_face_that_names_no_node_cannot_be_matched_and_is_held() {
        assert_eq!(
            decide(&LOW, &[(2, Some(&NODE), true)], None, true),
            Admission::Admit
        );
        assert_eq!(
            decide(&LOW, &[(2, None, true)], Some(&NODE), true),
            Admission::Admit,
            "a held face with no zid is not a face to this node"
        );
    }

    #[test]
    fn a_second_link_that_went_the_same_way_is_refused_whatever_the_zids() {
        for dialled in [true, false] {
            for local in [&LOW, &HIGH] {
                assert_eq!(
                    decide(local, &[(2, Some(&NODE), dialled)], Some(&NODE), dialled),
                    Admission::Refuse,
                    "the first up stays (dialled: {dialled})"
                );
            }
        }
    }

    #[test]
    fn of_two_links_that_went_opposite_ways_the_one_the_lower_zid_dialled_is_kept() {
        // This session's zid is the lower one: the link IT dialled wins.
        assert_eq!(
            decide(&LOW, &[(2, Some(&HIGH), false)], Some(&HIGH), true),
            Admission::Replace(2),
            "the new link was dialled by the lower zid, which is this session"
        );
        assert_eq!(
            decide(&LOW, &[(2, Some(&HIGH), true)], Some(&HIGH), false),
            Admission::Refuse,
            "the held link was dialled by the lower zid, so it stays"
        );
        // The node's zid is the lower one: the link IT dialled wins.
        assert_eq!(
            decide(&HIGH, &[(2, Some(&LOW), true)], Some(&LOW), false),
            Admission::Replace(2),
            "the new link was dialled by the lower zid, which is the node"
        );
        assert_eq!(
            decide(&HIGH, &[(2, Some(&LOW), false)], Some(&LOW), true),
            Admission::Refuse,
            "the held link was dialled by the lower zid, so it stays"
        );
    }

    #[test]
    fn the_node_is_matched_by_the_id_and_not_by_its_spelling() {
        // The wire form trims a zid's trailing zero bytes and a handshake keeps the bytes it
        // was given: `[0x42]` and `[0x42, 0x00]` are one node.
        assert_eq!(
            decide(&LOW, &[(2, Some(&[0x42, 0x00]), true)], Some(&[0x42]), true),
            Admission::Refuse
        );
    }

    #[test]
    fn the_face_being_decided_is_not_its_own_rival() {
        // A face id the registry already holds is the face being brought up again: it is not
        // a second link to its own node.
        assert_eq!(
            decide(&LOW, &[(1, Some(&NODE), true)], Some(&NODE), true),
            Admission::Admit
        );
    }
}

/// The order of what a face is sent when it comes up: its topology, then what it is owed.
#[cfg(all(test, feature = "gossip"))]
mod face_up_order_tests {
    use super::*;
    use wz_runtime_tokio_test_support::establish_capability_pair;
    use wz_session_core::inbound::InboundFrame;
    use wz_session_core::network_message::{parse_frame_payload, NetworkMessage};

    /// What a node is first told over a new link is where the node is linked to, and only then
    /// what it declared.
    ///
    /// The router at the far end judges every sample it routes toward this node against the
    /// gateways this node links to (`zenoh/src/net/routing/dispatcher/tables.rs` @
    /// `impl InterRegionFilter<'_> {`), and it learns this node's links from the topology
    /// message. A subscriber declared first leaves a window in which the router routes toward a
    /// node it believes is linked to nobody, reads that as "no gateway to choose among" and
    /// forwards from every gateway of its region: the subscriber is handed a sample once per
    /// gateway. The link is FIFO, so one message before the other is the whole of the fix. This
    /// test fails (the declaration is first) when the send is moved back behind the replays.
    #[tokio::test]
    async fn a_new_face_is_sent_its_topology_before_any_declaration() {
        let pair = establish_capability_pair(false, false, |_| {}).await;
        let (dials, _intents) = tokio::sync::mpsc::unbounded_channel();
        let shared = SharedSession::new_with_resources(
            TokioTime::new(),
            [0x11; 16].into(),
            SessionResources {
                gossip: Some(GossipSetup {
                    whatami: WhatAmI::Peer,
                    policy: GossipPolicy::shipped(WhatAmI::Peer),
                    dials,
                }),
                ..SessionResources::under(SessionPolicy::of_original(
                    wz_session_core::policy::Original::ZenohC,
                ))
            },
        )
        .expect("test host entropy");
        // Declared BEFORE the face exists, so the face is owed it when it comes up.
        let sink: SubscriberSink = Arc::new(|| Box::new(|_sample: &SampleRef<'_>| {}));
        shared.port_subscriber("wz/order/test".to_owned(), Locality::Any, sink);

        let before = pair.resp_driver.snapshot().sends.len();
        assert!(shared.face_up(1, &pair.resp_actions, false));

        let mut kinds = Vec::new();
        for (bytes, _) in pair.resp_driver.snapshot().sends.iter().skip(before) {
            let Ok(InboundFrame::Frame { payload, .. }) = pair.init_actions.handle_inbound(bytes)
            else {
                continue;
            };
            for message in parse_frame_payload(&payload).expect("the frame decodes") {
                kinds.push(match message {
                    NetworkMessage::Oam(_) => "topology",
                    NetworkMessage::Declare(_) => "declaration",
                    _ => "other",
                });
            }
        }
        let topology = kinds.iter().position(|k| *k == "topology");
        let declaration = kinds.iter().position(|k| *k == "declaration");
        assert!(
            topology.is_some() && declaration.is_some(),
            "the face is sent both a topology message and the declaration it is owed: {kinds:?}"
        );
        assert!(
            topology < declaration,
            "the topology comes first: {kinds:?}"
        );
    }

    /// The kinds of the messages a link was sent after its `before`-th send, in order.
    #[cfg(feature = "liveliness-get")]
    fn kinds_sent_since(
        pair: &wz_runtime_tokio_test_support::EstablishedPair,
        before: usize,
    ) -> Vec<&'static str> {
        let mut kinds = Vec::new();
        for (bytes, _) in pair.resp_driver.snapshot().sends.iter().skip(before) {
            let Ok(InboundFrame::Frame { payload, .. }) = pair.init_actions.handle_inbound(bytes)
            else {
                continue;
            };
            for message in parse_frame_payload(&payload).expect("the frame decodes") {
                kinds.push(match message {
                    NetworkMessage::Oam(_) => "topology",
                    NetworkMessage::Declare(_) => "declaration",
                    NetworkMessage::Interest(_) => "interest",
                    _ => "other",
                });
            }
        }
        kinds
    }

    /// A node that already has a link, and gets a second one to another node, does not replay
    /// its declarations over the second until the first link has answered a question asked
    /// after the announcement of the second.
    ///
    /// The first link is FIFO, so its answer says its far end has handled the announcement; a
    /// gateway told of a peer's second link only after the peer's declarations reached the other
    /// gateway reads itself the primary beside it, and a sample is carried twice (regions
    /// scenario 7, about 1.4 percent of runs). Here nobody answers on the first link, so the
    /// declaration is held for the whole of the barrier's bound, and then goes ahead: a link
    /// that does not answer is not waited for forever. The topology goes at once, as the test
    /// above states, and the first link is asked. This test fails (the declaration is sent
    /// with the topology) when the replay is not behind the barrier.
    #[cfg(feature = "liveliness-get")]
    #[tokio::test(start_paused = true)]
    async fn a_second_link_is_declared_to_only_after_the_first_answers_or_the_bound() {
        use wz_runtime_tokio_test_support::establish_capability_pair_between;
        let first = establish_capability_pair_between(0x01, 0x02, false, false, |_| {}).await;
        let second = establish_capability_pair_between(0x03, 0x04, false, false, |_| {}).await;
        let (dials, _intents) = tokio::sync::mpsc::unbounded_channel();
        let shared = SharedSession::new_with_resources(
            TokioTime::new(),
            [0x11; 16].into(),
            SessionResources {
                gossip: Some(GossipSetup {
                    whatami: WhatAmI::Peer,
                    // Multihop, so that a link already held hears of a new one: a single-hop
                    // peer tells only its gateways, and these far ends are peers.
                    policy: GossipPolicy {
                        multihop: true,
                        ..GossipPolicy::shipped(WhatAmI::Peer)
                    },
                    dials,
                }),
                ..SessionResources::under(SessionPolicy::of_original(
                    wz_session_core::policy::Original::ZenohC,
                ))
            },
        )
        .expect("test host entropy");
        let sink: SubscriberSink = Arc::new(|| Box::new(|_sample: &SampleRef<'_>| {}));
        shared.port_subscriber("wz/order/test".to_owned(), Locality::Any, sink);

        // The first link has nobody to tell, so it is up at once.
        assert!(shared.face_up(1, &first.resp_actions, false));
        let first_before = first.resp_driver.snapshot().sends.len();
        let second_before = second.resp_driver.snapshot().sends.len();

        let up = shared.face_up_after_links_told(2, &second.resp_actions, false);
        tokio::pin!(up);
        // Half of the bound: the face is not up, it was sent its topology and not what it is
        // owed, and the first link was told of the new one and asked.
        let half = std::time::Duration::from_millis(u64::from(LINK_BARRIER_TIMEOUT_MS) / 2);
        let held_back = tokio::time::timeout(half, &mut up).await.is_err();
        let held = kinds_sent_since(&second, second_before);
        let asked = kinds_sent_since(&first, first_before);
        assert!(
            held_back,
            "the second link is held while the first has not answered: the second was sent \
             {held:?}, the first {asked:?}"
        );
        assert!(
            held.contains(&"topology") && !held.contains(&"declaration"),
            "held: the topology, and no declaration yet: {held:?}"
        );
        assert!(
            asked.contains(&"topology") && asked.contains(&"interest"),
            "the first link is told of the second and asked after it: {asked:?}"
        );

        // The bound: a link that does not answer is let go.
        assert!(up.await, "the face is admitted once the bound has passed");
        let released = kinds_sent_since(&second, second_before);
        let topology = released.iter().position(|k| *k == "topology");
        let declaration = released.iter().position(|k| *k == "declaration");
        assert!(
            topology.is_some() && declaration.is_some() && topology < declaration,
            "released: the topology and then the declaration: {released:?}"
        );
    }

    /// The network messages a link was sent after its `before`-th send, as `(declarations,
    /// pushes)`.
    fn declares_and_pushes_since(
        pair: &wz_runtime_tokio_test_support::EstablishedPair,
        before: usize,
    ) -> (usize, usize) {
        let (mut declares, mut pushes) = (0, 0);
        for (bytes, _) in pair.resp_driver.snapshot().sends.iter().skip(before) {
            let Ok(InboundFrame::Frame { payload, .. }) = pair.init_actions.handle_inbound(bytes)
            else {
                continue;
            };
            for message in parse_frame_payload(&payload).expect("the frame decodes") {
                match message {
                    NetworkMessage::Declare(_) => declares += 1,
                    NetworkMessage::Push(_) => pushes += 1,
                    _ => {}
                }
            }
        }
        (declares, pushes)
    }

    /// The ids of the key expressions a link was declared, and of those it was told went, after
    /// its `before`-th send, each in the order sent.
    fn keyexprs_since(
        pair: &wz_runtime_tokio_test_support::EstablishedPair,
        before: usize,
    ) -> (Vec<u64>, Vec<u64>) {
        use wz_codecs::declare::DeclareOwnedVariant;
        let (mut declared, mut retracted) = (Vec::new(), Vec::new());
        for (bytes, _) in pair.resp_driver.snapshot().sends.iter().skip(before) {
            let Ok(InboundFrame::Frame { payload, .. }) = pair.init_actions.handle_inbound(bytes)
            else {
                continue;
            };
            for message in parse_frame_payload(&payload).expect("the frame decodes") {
                if let NetworkMessage::Declare(declare) = message {
                    match &declare.body {
                        DeclareOwnedVariant::CodecZenohDeclKexpr(key) => declared.push(key.id),
                        DeclareOwnedVariant::CodecZenohUndeclKexpr(key) => retracted.push(key.id),
                        _ => {}
                    }
                }
            }
        }
        (declared, retracted)
    }

    /// A key declared on a set is written to the links of its set alone: as it is declared, in
    /// the replay to a link that comes up later, and in its retraction; the same key on every
    /// link is a declaration apart, under its own id, written to both. The CONTROL is the key on
    /// every link. Turned red by an announcement, a replay or a retraction that reads no set
    /// (`announce_keyexpr_locked`, `face_up_replayed`, `retract_keyexpr_locked`), or a set taken
    /// for every link by the key alone (`declare_keyexpr_on`).
    #[tokio::test]
    #[cfg_attr(
        miri,
        ignore = "debt: a key's hold keeps its declaration's count as an integer address (session_tables.rs:1687, 4027) and reads the facts past it (1442); the decl lane restores this test"
    )]
    async fn a_key_on_a_set_is_written_to_the_links_of_its_set_alone() {
        use wz_runtime_tokio_test_support::establish_capability_pair_between;
        let near = establish_capability_pair_between(0x01, 0x02, false, false, |_| {}).await;
        let far = establish_capability_pair_between(0x03, 0x04, false, false, |_| {}).await;
        let shared = SharedSession::new(
            TokioTime::new(),
            [0x11; 16].into(),
            SessionPolicy::of_original(wz_session_core::policy::Original::ZenohC),
        )
        .expect("test host entropy");
        assert!(
            shared.face_up(1, &near.resp_actions, false),
            "listener 0's slot"
        );
        let near_before = near.resp_driver.snapshot().sends.len();
        let only_far = LinkRestriction::only([listener_slot(1)]).expect("one slot");
        let on_set = shared
            .acquire_keyexpr_on("wz/link/key".to_owned(), only_far)
            .expect("the id space has room");
        let every = shared
            .acquire_keyexpr("wz/link/key".to_owned())
            .expect("the id space has room");
        // SAFETY: the hold was taken of `shared`, which stands for the read.
        let (set_id, every_id) = unsafe {
            (
                u64::from(on_set.mapping_id()),
                u64::from(every.mapping_id()),
            )
        };
        assert_ne!(set_id, every_id, "the key on a set is a declaration apart");
        assert_eq!(
            keyexprs_since(&near, near_before).0,
            vec![every_id],
            "the link of listener 0's slot is told the key on every link alone"
        );
        let far_before = far.resp_driver.snapshot().sends.len();
        assert!(
            shared.face_up(LISTENER_FACE_STRIDE + 1, &far.resp_actions, false),
            "listener 1's slot"
        );
        let mut replayed = keyexprs_since(&far, far_before).0;
        replayed.sort_unstable();
        let mut both = vec![set_id, every_id];
        both.sort_unstable();
        assert_eq!(
            replayed, both,
            "the link of listener 1's slot is replayed both"
        );

        let (near_before, far_before) = (
            near.resp_driver.snapshot().sends.len(),
            far.resp_driver.snapshot().sends.len(),
        );
        on_set.release(&shared);
        every.release(&shared);
        assert_eq!(keyexprs_since(&near, near_before).1, vec![every_id]);
        let mut retracted = keyexprs_since(&far, far_before).1;
        retracted.sort_unstable();
        assert_eq!(
            retracted, both,
            "the link of listener 1's slot is told both went"
        );
    }

    /// The faces of each listener share the slot of its row, and the face that dialled a connect
    /// row is that row's slot, each its own. Turned red by one slot for every dialled face, or by
    /// a numbering of the engine's own.
    #[test]
    fn a_link_slot_is_the_listeners_row_or_the_connect_rows() {
        use wz_session_core::caps::{MAX_ADMIN_LOCATORS, MAX_STATIC_CONNECT};
        let slot = |id| link_slot_of_face(id);
        assert_eq!(slot(DIAL_FACE_ID), LinkSlot::dial(0));
        if MAX_STATIC_CONNECT > 1 {
            assert_eq!(
                slot(DIAL_FACE_ID + 1),
                LinkSlot::dial(1),
                "the second connect row"
            );
            assert_ne!(slot(DIAL_FACE_ID + 1), slot(DIAL_FACE_ID));
        }
        assert_eq!(
            slot(DIAL_FACE_ID + MAX_STATIC_CONNECT as u64),
            None,
            "past the connect rows, where the scouted peers' faces lie"
        );
        assert_eq!(
            slot(0),
            LinkSlot::listener(0),
            "the first listener's first face"
        );
        assert_eq!(
            slot(7),
            LinkSlot::listener(0),
            "any face of the first listener"
        );
        assert_eq!(slot(LISTENER_FACE_STRIDE + 3), LinkSlot::listener(1));
        assert_eq!(
            slot(MAX_ADMIN_LOCATORS as u64 * LISTENER_FACE_STRIDE),
            None,
            "past the listen rows"
        );
    }

    /// A publish limited to the links of one slot is written to that link and to no other,
    /// and an unrestricted publish is written to both: the same two links, the same key, only
    /// the restriction differs.
    #[tokio::test]
    async fn a_publish_limited_to_one_link_is_written_to_that_link_only() {
        use wz_runtime_tokio_test_support::establish_capability_pair_between;
        let near = establish_capability_pair_between(0x01, 0x02, false, false, |_| {}).await;
        let far = establish_capability_pair_between(0x03, 0x04, false, false, |_| {}).await;
        let shared = SharedSession::new(
            TokioTime::new(),
            [0x11; 16].into(),
            SessionPolicy::of_original(wz_session_core::policy::Original::ZenohC),
        )
        .expect("test host entropy");
        assert!(
            shared.face_up(1, &near.resp_actions, false),
            "listener 0: listener 0's slot"
        );
        assert!(
            shared.face_up(LISTENER_FACE_STRIDE + 1, &far.resp_actions, false),
            "listener 1: listener 1's slot"
        );

        let near_before = near.resp_driver.snapshot().sends.len();
        let far_before = far.resp_driver.snapshot().sends.len();
        shared
            .publish_all("wz/link/put", b"x", &PublishOptions::put())
            .expect("an unrestricted put");
        assert_eq!(
            (
                declares_and_pushes_since(&near, near_before).1,
                declares_and_pushes_since(&far, far_before).1
            ),
            (1, 1),
            "no restriction: both links are written to"
        );

        let near_before = near.resp_driver.snapshot().sends.len();
        let far_before = far.resp_driver.snapshot().sends.len();
        let only_far = LinkRestriction::only([listener_slot(1)]).expect("one slot");
        shared
            .publish_all(
                "wz/link/put",
                b"x",
                &PublishOptions::put().with_links(only_far),
            )
            .expect("a put limited to listener 1's slot");
        assert_eq!(
            (
                declares_and_pushes_since(&near, near_before).1,
                declares_and_pushes_since(&far, far_before).1
            ),
            (0, 1),
            "limited to listener 1's slot: only the second link is written to"
        );
    }

    /// Of the faces that dialled two rows of one connect list, a publish limited to the second
    /// row's slot is written to the second face alone; the CONTROL is the unrestricted publish,
    /// written to both. Turned red by one slot for every dialled face (`link_slot_of_face`).
    #[tokio::test]
    async fn a_publish_on_one_connect_rows_slot_is_written_to_that_rows_face_only() {
        use wz_runtime_tokio_test_support::establish_capability_pair_between;
        let first = establish_capability_pair_between(0x01, 0x02, false, false, |_| {}).await;
        let second = establish_capability_pair_between(0x03, 0x04, false, false, |_| {}).await;
        let shared = SharedSession::new(
            TokioTime::new(),
            [0x11; 16].into(),
            SessionPolicy::of_original(wz_session_core::policy::Original::ZenohC),
        )
        .expect("test host entropy");
        assert!(
            shared.face_up(DIAL_FACE_ID, &first.resp_actions, false),
            "connect row 0"
        );
        assert!(
            shared.face_up(DIAL_FACE_ID + 1, &second.resp_actions, false),
            "connect row 1"
        );

        let first_before = first.resp_driver.snapshot().sends.len();
        let second_before = second.resp_driver.snapshot().sends.len();
        shared
            .publish_all("wz/link/rows", b"x", &PublishOptions::put())
            .expect("an unrestricted put");
        assert_eq!(
            (
                declares_and_pushes_since(&first, first_before).1,
                declares_and_pushes_since(&second, second_before).1
            ),
            (1, 1),
            "CONTROL: no restriction, both rows' links are written to"
        );

        let first_before = first.resp_driver.snapshot().sends.len();
        let second_before = second.resp_driver.snapshot().sends.len();
        let row_1 = LinkSlot::dial(1).expect("a second connect row").get();
        shared
            .publish_all(
                "wz/link/rows",
                b"x",
                &PublishOptions::put()
                    .with_links(LinkRestriction::only([row_1]).expect("one slot")),
            )
            .expect("a put limited to connect row 1's slot");
        assert_eq!(
            (
                declares_and_pushes_since(&first, first_before).1,
                declares_and_pushes_since(&second, second_before).1
            ),
            (0, 1),
            "limited to connect row 1's slot: only the endpoint it picked is written to"
        );
    }

    /// A publish addressed to one node is written to the face whose handshake named that node and
    /// to no other, and one addressed to a node no face reaches is written nowhere: the same two
    /// links and the same key as an unaddressed put, only the node differs. The CONTROL is the
    /// unaddressed put, written to both.
    #[tokio::test]
    async fn a_publish_addressed_to_one_node_is_written_to_its_face_only() {
        use wz_runtime_tokio_test_support::establish_capability_pair_between;
        use wz_session_core::session_zid::SessionZid;
        let near = establish_capability_pair_between(0x01, 0x02, false, false, |_| {}).await;
        let far = establish_capability_pair_between(0x03, 0x04, false, false, |_| {}).await;
        let shared = SharedSession::new(
            TokioTime::new(),
            [0x11; 16].into(),
            SessionPolicy::of_original(wz_session_core::policy::Original::ZenohC),
        )
        .expect("test host entropy");
        assert!(
            shared.face_up(1, &near.resp_actions, false),
            "listener 0's slot"
        );
        assert!(
            shared.face_up(LISTENER_FACE_STRIDE + 1, &far.resp_actions, false),
            "listener 1's slot"
        );
        let node_of = |pair: &wz_runtime_tokio_test_support::EstablishedPair| {
            let zid = pair
                .resp_actions
                .peer_zid()
                .expect("the handshake named its peer");
            SessionZid::new(&zid).expect("a node's identity")
        };
        let pushes = |options: &PublishOptions<'_>| {
            let near_before = near.resp_driver.snapshot().sends.len();
            let far_before = far.resp_driver.snapshot().sends.len();
            shared
                .publish_all("wz/node/put", b"x", options)
                .expect("the put is taken");
            (
                declares_and_pushes_since(&near, near_before).1,
                declares_and_pushes_since(&far, far_before).1,
            )
        };
        assert_eq!(
            pushes(&PublishOptions::put()),
            (1, 1),
            "CONTROL: no node, both links"
        );
        assert_eq!(
            pushes(&PublishOptions::put().with_target_peer(node_of(&far))),
            (0, 1),
            "addressed to the far node"
        );
        assert_eq!(
            pushes(&PublishOptions::put().with_target_peer(node_of(&near))),
            (1, 0),
            "addressed to the near node"
        );
        let nobody = SessionZid::new(&[0xee; 16]).expect("a node's identity");
        assert_eq!(
            pushes(&PublishOptions::put().with_target_peer(nobody)),
            (0, 0),
            "addressed to a node no face reaches"
        );
    }

    /// A publish that states a retry offers the frame to each face that has room, once: the
    /// first pass queues it everywhere, so no later pass runs and nothing is written twice. The
    /// same holds on a declared key, aliased or not, with the links a publish is limited to still
    /// honoured, and an alias no face was told is skipped without a wait.
    #[tokio::test]
    async fn a_publish_that_states_a_retry_is_written_once_to_each_face_with_room() {
        use wz_runtime_tokio_test_support::establish_capability_pair_between;
        let near = establish_capability_pair_between(0x01, 0x02, false, false, |_| {}).await;
        let far = establish_capability_pair_between(0x03, 0x04, false, false, |_| {}).await;
        let shared = SharedSession::new(
            TokioTime::new(),
            [0x11; 16].into(),
            SessionPolicy::of_original(wz_session_core::policy::Original::ZenohC),
        )
        .expect("test host entropy");
        assert!(
            shared.face_up(1, &near.resp_actions, false),
            "listener 0's slot"
        );
        assert!(
            shared.face_up(LISTENER_FACE_STRIDE + 1, &far.resp_actions, false),
            "listener 1's slot"
        );
        // A long delay: a pass that waited would make this test slow, and none should.
        let retry = AdmissionRetry::new(3, 5_000_000).expect("a further pass");
        let stated = PublishOptions::put().with_admission_retry(retry);
        let pushes = |near_before: usize, far_before: usize| {
            (
                declares_and_pushes_since(&near, near_before).1,
                declares_and_pushes_since(&far, far_before).1,
            )
        };
        let started = std::time::Instant::now();

        let (near_before, far_before) = (
            near.resp_driver.snapshot().sends.len(),
            far.resp_driver.snapshot().sends.len(),
        );
        assert_eq!(
            shared
                .publish_all("wz/retry/put", b"x", &stated)
                .expect("a put that states a retry"),
            0,
            "the wire legs fire no callback of this session"
        );
        assert_eq!(
            pushes(near_before, far_before),
            (1, 1),
            "one frame per face"
        );

        let (near_before, far_before) = (
            near.resp_driver.snapshot().sends.len(),
            far.resp_driver.snapshot().sends.len(),
        );
        let only_far = LinkRestriction::only([listener_slot(1)]).expect("one slot");
        shared
            .publish_all("wz/retry/put", b"x", &stated.clone().with_links(only_far))
            .expect("a put that states a retry, limited to listener 1's slot");
        assert_eq!(
            pushes(near_before, far_before),
            (0, 1),
            "the links a publish is limited to are honoured when it retries"
        );

        let id = shared
            .declare_keyexpr("wz/retry/alias".to_owned())
            .expect("an id is free");
        let (near_before, far_before) = (
            near.resp_driver.snapshot().sends.len(),
            far.resp_driver.snapshot().sends.len(),
        );
        shared
            .publish_declared_all("wz/retry/alias", id, b"x", &stated)
            .expect("a declared put that states a retry");
        shared
            .publish_aliased_all(id, None, b"x", &stated)
            .expect("an aliased put that states a retry");
        assert_eq!(
            pushes(near_before, far_before),
            (2, 2),
            "each of the two puts is one frame per face"
        );

        // An alias nobody declared is skipped on every face, which is not a lack of room.
        let (near_before, far_before) = (
            near.resp_driver.snapshot().sends.len(),
            far.resp_driver.snapshot().sends.len(),
        );
        assert_eq!(
            shared.publish_aliased_all(id + 1000, None, b"x", &stated),
            Ok(0)
        );
        assert_eq!(pushes(near_before, far_before), (0, 0));
        assert!(
            started.elapsed() < std::time::Duration::from_millis(2_500),
            "no pass waited, since every face took the frame or was skipped"
        );
    }

    /// What a probe's answer means to the fan-out: a frame on the queue is a delivery that fired
    /// no callback, no room is its own outcome and is neither a delivery nor a fault, and the
    /// rest is classified as the waiting legs are.
    #[test]
    fn a_probe_is_classified_as_a_delivery_a_lack_of_room_a_skip_or_a_refusal() {
        assert!(matches!(
            Leg::of_probe(Ok(WireProbe::Queued)),
            Leg::Delivered(0)
        ));
        assert!(matches!(Leg::of_probe(Ok(WireProbe::NoRoom)), Leg::NoRoom));
        assert!(matches!(
            Leg::of_probe(Err(PublishError::TransportUnavailable)),
            Leg::Skipped
        ));
        assert!(matches!(
            Leg::of_probe(Err(PublishError::ExceedsCapacity)),
            Leg::Refused
        ));
        assert!(matches!(
            Leg::of_probe_alias(Ok(WireProbe::Queued)),
            Leg::Delivered(0)
        ));
        assert!(matches!(
            Leg::of_probe_alias(Ok(WireProbe::NoRoom)),
            Leg::NoRoom
        ));
        assert!(matches!(
            Leg::of_probe_alias(Err(PublishAliasError::UnknownMapping(9))),
            Leg::Skipped
        ));
        assert!(matches!(
            Leg::of_probe_alias(Err(PublishAliasError::TransportUnavailable)),
            Leg::Skipped
        ));
        assert!(matches!(
            Leg::of_probe_alias(Err(PublishAliasError::ExceedsCapacity)),
            Leg::Refused
        ));
    }

    /// A face whose conduit another sender held, and whose queue profile dropped the frame at
    /// once and said so, is a drop of its own on every kind of leg: neither a skip, which the
    /// caller is not told of, nor a refusal, which says the message could never be sent.
    #[test]
    fn a_drop_at_a_held_conduit_is_classified_as_a_drop() {
        assert!(matches!(
            Leg::of_publish(Err(PublishError::HeldConduit)),
            Leg::Dropped
        ));
        assert!(matches!(
            Leg::of_alias(Err(PublishAliasError::HeldConduit)),
            Leg::Dropped
        ));
        assert!(matches!(
            Leg::of_probe(Err(PublishError::HeldConduit)),
            Leg::Dropped
        ));
        assert!(matches!(
            Leg::of_probe_alias(Err(PublishAliasError::HeldConduit)),
            Leg::Dropped
        ));
    }

    /// A face whose link took nothing within a blocking frame's deadline, on a session the policy
    /// kept, is an expiry on every kind of leg: neither a skip, which would answer the put as sent,
    /// nor a refusal, which says the message could never be sent. Turned red by an expiry folded
    /// into a link that is down.
    #[test]
    fn an_expiry_on_a_kept_session_is_classified_as_an_expiry() {
        assert!(matches!(
            Leg::of_publish(Err(PublishError::Expired)),
            Leg::Expired
        ));
        assert!(matches!(
            Leg::of_alias(Err(PublishAliasError::Expired)),
            Leg::Expired
        ));
        assert!(matches!(
            Leg::of_probe(Err(PublishError::Expired)),
            Leg::Expired
        ));
        assert!(matches!(
            Leg::of_probe_alias(Err(PublishAliasError::Expired)),
            Leg::Expired
        ));
    }

    /// What `admission_passes` asked of the faces and of the clock, and what it answered.
    struct PassRun {
        answer: Result<usize, FanoutError>,
        /// The faces offered the frame, in order.
        offers: Vec<usize>,
        /// The delays waited, in order.
        waits: Vec<u32>,
    }

    /// Runs the passes of `retry` over `faces` faces, where `ending(face, nth)` is how face
    /// `face` ends its `nth` offer (from 0).
    fn run_passes(
        retry: AdmissionRetry,
        faces: usize,
        mut ending: impl FnMut(usize, usize) -> Leg,
    ) -> PassRun {
        let mut offers = Vec::new();
        let mut waits = Vec::new();
        let mut asked = vec![0usize; faces];
        let answer = admission_passes(
            retry,
            faces,
            |face| {
                offers.push(face);
                let nth = asked[face];
                asked[face] += 1;
                ending(face, nth)
            },
            |delay_us| waits.push(delay_us),
        );
        PassRun {
            answer,
            offers,
            waits,
        }
    }

    /// A face that took the frame on the first pass is not offered it again, and the faces that
    /// had no room are each offered it on every further pass. Turned red by a face that took the
    /// frame ending the retry of the others (`RetryPasses::after_pass`), or by a further pass
    /// that offers the frame to that face again.
    #[test]
    fn a_face_that_took_the_frame_is_not_offered_it_again_while_the_others_are_retried() {
        let retry = AdmissionRetry::new(3, 40).expect("a further pass");
        let run = run_passes(retry, 3, |face, _| match face {
            1 => Leg::Delivered(2),
            _ => Leg::NoRoom,
        });
        assert_eq!(run.answer, Ok(2));
        assert_eq!(
            run.offers,
            vec![0, 1, 2, 0, 2, 0, 2, 0, 2],
            "the face that took the frame is offered it once, the others on every pass"
        );
        assert_eq!(
            run.waits,
            vec![40, 40, 40],
            "a delay before each further pass"
        );
    }

    /// Each face that had no room is offered the frame again until it takes it, and no other is:
    /// a face that took it on a later pass leaves the passes, and a face that never has room is
    /// offered it on each. Turned red by a face that took the frame ending the retry of another
    /// (`RetryPasses::after_pass`), or by a skipped face asked again.
    #[test]
    fn each_face_with_no_room_is_offered_the_frame_again_until_it_takes_it() {
        let retry = AdmissionRetry::new(3, 40).expect("a further pass");
        // Face 0 is down, face 1 has room from its second offer, face 2 never has.
        let run = run_passes(retry, 3, |face, nth| match (face, nth) {
            (0, _) => Leg::Skipped,
            (1, 0) => Leg::NoRoom,
            (1, _) => Leg::Delivered(1),
            _ => Leg::NoRoom,
        });
        assert_eq!(run.answer, Ok(1));
        assert_eq!(
            run.offers,
            vec![0, 1, 2, 1, 2, 2, 2],
            "the second pass asks the two that had no room, the later ones the one still without"
        );
        assert_eq!(
            run.waits,
            vec![40, 40, 40],
            "a delay before each further pass"
        );
    }

    #[test]
    fn a_publish_that_never_finds_room_waits_the_delay_once_per_further_pass_and_delivers_nothing()
    {
        let retry = AdmissionRetry::new(3, 7).expect("a further pass");
        let run = run_passes(retry, 2, |_, _| Leg::NoRoom);
        assert_eq!(
            run.answer,
            Err(FanoutError::RetrySpent),
            "the publish ends told that no face took it"
        );
        assert_eq!(
            run.offers,
            vec![0, 1, 0, 1, 0, 1, 0, 1],
            "the first pass and three further ones"
        );
        assert_eq!(
            run.waits,
            vec![7, 7, 7],
            "the delay is asked for exactly the attempts"
        );
    }

    #[test]
    fn a_publish_whose_faces_are_all_skipped_or_absent_is_not_retried() {
        let retry = AdmissionRetry::new(2, 9).expect("a further pass");
        let skipped = run_passes(retry, 2, |_, _| Leg::Skipped);
        assert_eq!(skipped.answer, Ok(0));
        assert_eq!(skipped.offers, vec![0, 1]);
        assert!(skipped.waits.is_empty(), "a skip is not a lack of room");

        let none = run_passes(retry, 0, |_, _| Leg::NoRoom);
        assert_eq!(none.answer, Ok(0));
        assert!(none.offers.is_empty());
        assert!(none.waits.is_empty(), "no face, nothing to wait for");
    }

    #[test]
    fn a_refusal_every_face_would_meet_ends_the_publish_at_once_whatever_the_pass() {
        let retry = AdmissionRetry::new(2, 9).expect("a further pass");
        let first = run_passes(retry, 3, |face, _| match face {
            1 => Leg::Refused,
            _ => Leg::NoRoom,
        });
        assert_eq!(first.answer, Err(FanoutError::ExceedsCapacity));
        assert_eq!(
            first.offers,
            vec![0, 1],
            "the face after the refusal is not asked"
        );
        assert!(first.waits.is_empty());

        let later = run_passes(
            retry,
            1,
            |_, nth| {
                if nth == 0 {
                    Leg::NoRoom
                } else {
                    Leg::Refused
                }
            },
        );
        assert_eq!(later.answer, Err(FanoutError::ExceedsCapacity));
        assert_eq!(later.offers, vec![0, 0]);
        assert_eq!(
            later.waits,
            vec![9],
            "the refusal came after one wait and no more"
        );
    }

    /// A lane of faces that can promise `free` frames each, and counts the promises held: the
    /// room the two phases of an atomic publish take and give back.
    struct Lanes {
        free: std::cell::RefCell<Vec<usize>>,
    }

    /// One promise of a face's lane, given back when it drops.
    struct Promise<'a> {
        lanes: &'a Lanes,
        face: usize,
    }

    impl Drop for Promise<'_> {
        fn drop(&mut self) {
            self.lanes.free.borrow_mut()[self.face] += 1;
        }
    }

    impl Lanes {
        fn new(free: &[usize]) -> Self {
            Self {
                free: std::cell::RefCell::new(free.to_vec()),
            }
        }

        fn free(&self, face: usize) -> usize {
            self.free.borrow()[face]
        }

        /// Promise `face` one frame, or say it has no room.
        fn reserve(&self, face: usize) -> Reserved<Promise<'_>> {
            let mut free = self.free.borrow_mut();
            if free[face] == 0 {
                return Reserved::NoRoom;
            }
            free[face] -= 1;
            Reserved::Held(Promise { lanes: self, face })
        }
    }

    /// What `atomic_passes` asked of the faces and of the clock, and what it answered.
    struct AtomicRun {
        answer: Result<Option<usize>, FanoutError>,
        /// `(face, reserved)`: `true` for a reservation asked, `false` for a frame sent.
        events: Vec<(usize, bool)>,
        /// The delays waited, in order.
        waits: Vec<u32>,
    }

    /// Runs `atomic_passes` over `lanes`, where `absent(face)` says the face takes no part and
    /// `after(face)` is how its send ends. A send gives its reservation back, as a send does.
    fn run_atomic(
        retry: Option<AdmissionRetry>,
        lanes: &Lanes,
        absent: impl Fn(usize) -> bool,
        after: impl Fn(usize) -> Leg,
    ) -> AtomicRun {
        let events = std::cell::RefCell::new(Vec::new());
        let mut waits = Vec::new();
        let faces = lanes.free.borrow().len();
        let answer = atomic_passes(
            retry,
            faces,
            |face| {
                events.borrow_mut().push((face, true));
                if absent(face) {
                    Reserved::Absent
                } else {
                    lanes.reserve(face)
                }
            },
            |face, reservation| {
                events.borrow_mut().push((face, false));
                drop(reservation);
                after(face)
            },
            |delay_us| waits.push(delay_us),
        );
        AtomicRun {
            answer,
            events: events.into_inner(),
            waits,
        }
    }

    /// Every face has room: each is asked before any is sent to, then each is sent its frame
    /// under its own promise, which the send gives back, so the lanes end as they began.
    #[test]
    fn an_atomic_publish_whose_faces_all_have_room_reserves_every_face_and_then_sends_to_each() {
        let lanes = Lanes::new(&[1, 1, 1]);
        let run = run_atomic(None, &lanes, |_| false, |_| Leg::Delivered(0));
        assert_eq!(run.answer, Ok(Some(0)));
        assert_eq!(
            run.events,
            vec![
                (0, true),
                (1, true),
                (2, true),
                (0, false),
                (1, false),
                (2, false)
            ],
            "all three are asked first, and only then is any frame sent"
        );
        assert!(run.waits.is_empty());
        for face in 0..3 {
            assert_eq!(
                lanes.free(face),
                1,
                "face {face}: the promise was given back"
            );
        }
    }

    /// One face has no room: nothing is sent to any face (no sequence number is spent), the faces
    /// after it are not even asked, every promise taken is given back, and the same publish
    /// finds room as soon as the lane has some.
    #[test]
    fn an_atomic_publish_with_one_face_full_sends_to_none_and_gives_every_promise_back() {
        let lanes = Lanes::new(&[1, 0, 1]);
        let run = run_atomic(None, &lanes, |_| false, |_| Leg::Delivered(0));
        assert_eq!(
            run.answer,
            Ok(None),
            "nothing was sent, so nothing is delivered"
        );
        assert_eq!(
            run.events,
            vec![(0, true), (1, true)],
            "the first face was asked and held, the second had no room, the third was not asked, \
             and no frame was sent"
        );
        assert!(run.waits.is_empty(), "no retry was stated");
        assert_eq!(lanes.free(0), 1, "the promise face 0 gave was released");
        assert_eq!(lanes.free(2), 1, "and the face never asked kept its room");

        // The room the aborted publish gave back is room a later publish gets.
        lanes.free.borrow_mut()[1] = 1;
        let later = run_atomic(None, &lanes, |_| false, |_| Leg::Delivered(0));
        assert_eq!(later.answer, Ok(Some(0)));
        assert_eq!(
            later.events,
            vec![
                (0, true),
                (1, true),
                (2, true),
                (0, false),
                (1, false),
                (2, false)
            ]
        );
    }

    /// A leg that refuses the publish while it reserves (a group, which builds its message before
    /// it asks for room) ends the publish with the refusal every leg would meet: nothing is sent
    /// to any leg, the legs after it are not asked, and every promise taken is given back. Turned
    /// red by a first phase that reads the refusal as a leg taking no part, which commits and
    /// sends to the others.
    #[test]
    fn an_atomic_publish_with_a_leg_refused_while_it_reserves_sends_to_none() {
        let lanes = Lanes::new(&[1, 1, 1]);
        let asked = std::cell::RefCell::new(Vec::new());
        let sent = std::cell::Cell::new(0usize);
        let answer = atomic_passes(
            None,
            3,
            |leg| {
                asked.borrow_mut().push(leg);
                if leg == 1 {
                    Reserved::Refused
                } else {
                    lanes.reserve(leg)
                }
            },
            |_, reservation| {
                drop(reservation);
                sent.set(sent.get() + 1);
                Leg::Delivered(0)
            },
            |_| {},
        );
        assert_eq!(answer, Err(FanoutError::ExceedsCapacity));
        assert_eq!(
            asked.into_inner(),
            vec![0, 1],
            "the leg after the refusal was not asked"
        );
        assert_eq!(sent.get(), 0, "nothing was sent");
        for leg in 0..3 {
            assert_eq!(lanes.free(leg), 1, "leg {leg}: nothing stays promised");
        }
    }

    /// A promise that is held cannot be taken by another sender: while the publish holds face 0's
    /// only frame of room, a second ask of that lane finds none, and it is the same lane the send
    /// then uses.
    #[test]
    fn a_concurrent_sender_cannot_take_room_an_atomic_publish_holds() {
        let lanes = Lanes::new(&[1, 1]);
        let mut thief_asked = false;
        let answer = atomic_passes(
            None,
            2,
            |face| {
                if face == 1 {
                    // Between the publish's two asks, another sender comes for face 0's room.
                    thief_asked = true;
                    assert!(
                        matches!(lanes.reserve(0), Reserved::NoRoom),
                        "face 0's room is promised, so another sender is refused it"
                    );
                }
                lanes.reserve(face)
            },
            |_, reservation| {
                drop(reservation);
                Leg::Delivered(0)
            },
            |_| {},
        );
        assert_eq!(answer, Ok(Some(0)));
        assert!(thief_asked, "the other sender did try");
        assert_eq!(
            lanes.free(0),
            1,
            "and the room is the lane's again once sent"
        );
    }

    /// Every promise of a committed publish is held until its own face is sent, so while an
    /// earlier face is sent, a later face's promise still counts against its lane. Two faces that
    /// write to one queue therefore find, at the earlier send, the queue holding both promises,
    /// which is why each promise covers its face's whole chain and no frame of a chain asks for
    /// room again. The order is pinned here so that a change to it is seen.
    #[test]
    fn a_later_faces_promise_is_held_while_an_earlier_face_is_sent() {
        /// One promise of the queue both faces write to, given back when it drops.
        struct SharedPromise<'a>(&'a std::cell::Cell<usize>);

        impl Drop for SharedPromise<'_> {
            fn drop(&mut self) {
                self.0.set(self.0.get() + 1);
            }
        }

        // The one queue of faces 0 and 1, with room for two frames.
        let queue = std::cell::Cell::new(2usize);
        let mut free_at_send = Vec::new();
        let answer = atomic_passes(
            None,
            2,
            |_face| {
                if queue.get() == 0 {
                    return Reserved::NoRoom;
                }
                queue.set(queue.get() - 1);
                Reserved::Held(SharedPromise(&queue))
            },
            |face, reservation| {
                free_at_send.push((face, queue.get()));
                drop(reservation);
                Leg::Delivered(0)
            },
            |_| {},
        );
        assert_eq!(answer, Ok(Some(0)));
        assert_eq!(
            free_at_send,
            vec![(0, 0), (1, 1)],
            "face 0 is sent while face 1's promise is held, so its queue has no room left \
             beyond its own promise; face 1 is sent once face 0's promise was given back"
        );
        assert_eq!(queue.get(), 2, "every promise is given back once sent");

        // With room for one frame only, the publish needs two and is refused before any is sent.
        let queue = std::cell::Cell::new(1usize);
        let mut sent = 0usize;
        let answer = atomic_passes(
            None,
            2,
            |_face| {
                if queue.get() == 0 {
                    return Reserved::NoRoom;
                }
                queue.set(queue.get() - 1);
                Reserved::Held(SharedPromise(&queue))
            },
            |_, reservation| {
                sent += 1;
                drop(reservation);
                Leg::Delivered(0)
            },
            |_| {},
        );
        assert_eq!(answer, Ok(None), "the shared queue has room for one of two");
        assert_eq!(sent, 0, "nothing is sent");
        assert_eq!(queue.get(), 1, "and the promise taken is given back");
    }

    /// A publish whose payload is a chain of `k` frames reserves the room of all `k` on every
    /// face before it sends anything (`Session::reserve_wire_chain`), so faces that write to one
    /// queue are counted together: two faces need `2k` frames of it. With `2k` the publish is
    /// sent to both; with `2k - 1` it is refused before any frame is sent; a single face whose
    /// chain is longer than its queue is refused up front as well. Every promise ends given back.
    #[test]
    fn an_atomic_chain_reserves_every_frame_of_every_face_before_it_sends() {
        /// The promise of `frames` frames of one queue, given back when it drops.
        struct Frames<'a> {
            queue: &'a std::cell::Cell<usize>,
            frames: usize,
        }

        impl Drop for Frames<'_> {
            fn drop(&mut self) {
                self.queue.set(self.queue.get() + self.frames);
            }
        }

        // `(answer, faces sent to, room left in the queue)` for `faces` faces that write to one
        // queue of `room` frames, each sending a chain of `k`.
        let run = |room: usize, faces: usize, k: usize| {
            let queue = std::cell::Cell::new(room);
            let mut sent = 0usize;
            let answer = atomic_passes(
                None,
                faces,
                |_face| {
                    if queue.get() < k {
                        return Reserved::NoRoom;
                    }
                    queue.set(queue.get() - k);
                    Reserved::Held(Frames {
                        queue: &queue,
                        frames: k,
                    })
                },
                |_, reservation| {
                    sent += 1;
                    drop(reservation);
                    Leg::Delivered(0)
                },
                |_| {},
            );
            (answer, sent, queue.get())
        };

        let k = 3;
        assert_eq!(
            run(2 * k, 2, k),
            (Ok(Some(0)), 2, 2 * k),
            "room for both chains: both faces are sent theirs"
        );
        assert_eq!(
            run(2 * k - 1, 2, k),
            (Ok(None), 0, 2 * k - 1),
            "one frame short: no face is sent anything"
        );
        assert_eq!(
            run(k - 1, 1, k),
            (Ok(None), 0, k - 1),
            "a chain longer than its queue is refused before it is begun"
        );
    }

    /// A publish that states the all-or-none form or a retry, handed to the fan-out with no legs
    /// that reserve or probe (a publish from shared memory), is refused by name and sends
    /// nothing, not even to the session itself; one that states neither is sent.
    #[test]
    fn a_publish_with_no_reserving_legs_refuses_what_it_cannot_honour() {
        let shared = SharedSession::new_with_resources(
            TokioTime::new(),
            SessionZid::from([0x11; 16]),
            SessionResources::under(SessionPolicy::of_original(
                wz_session_core::policy::Original::ZenohC,
            )),
        )
        .expect("test host entropy");
        let sent = std::cell::Cell::new(0usize);
        let publish = |opts: PublishOptions| {
            shared.fan_out_with(
                None,
                &opts,
                PutKey::Literal("wz/stated"),
                &b"v"[..],
                |_: &TokioSession, _: PublishOptions, _: &&[u8]| {
                    sent.set(sent.get() + 1);
                    Leg::Delivered(0)
                },
                None,
                |_: &TokioSession, _: PublishOptions, _: &[u8]| {
                    sent.set(sent.get() + 1);
                    Leg::Delivered(0)
                },
            )
        };
        assert_eq!(
            publish(PublishOptions::put().with_atomic_tx()),
            Err(FanoutError::NotHonoured(StatementNotHonoured::AtomicTx))
        );
        let retry = AdmissionRetry::new(2, 7).expect("a further pass");
        assert_eq!(
            publish(PublishOptions::put().with_admission_retry(retry)),
            Err(FanoutError::NotHonoured(
                StatementNotHonoured::AdmissionRetry
            ))
        );
        assert_eq!(sent.get(), 0, "a refused publish sent nothing");
        assert!(publish(PublishOptions::put()).is_ok());
        assert_eq!(
            sent.get(),
            1,
            "one that states nothing reaches the session itself"
        );
    }

    /// A publish addressed to one node that falls back to its groups, or that asks for a report of
    /// its sends, is refused by name and sends nothing, not even to the session itself: this engine
    /// sends a write to one node on its face alone and reports no face apart. Turned red by a
    /// fan-out that sends such a publish as if it stated neither.
    #[test]
    fn a_publish_this_engine_cannot_fall_back_or_report_is_refused_by_name() {
        use wz_session_core::link_report::{LinkOutcome, LinkReport};
        #[derive(Debug)]
        struct Nothing;
        impl LinkReport for Nothing {
            fn note(
                &self,
                _: Option<LinkSlot>,
                _: Option<&SessionZid>,
                _: LinkOutcome,
            ) -> Option<usize> {
                None
            }
            fn settle(&self, _: usize, _: LinkOutcome) {}
        }
        let shared = SharedSession::new_with_resources(
            TokioTime::new(),
            SessionZid::from([0x11; 16]),
            SessionResources::under(SessionPolicy::of_original(
                wz_session_core::policy::Original::ZenohC,
            )),
        )
        .expect("test host entropy");
        let sent = std::cell::Cell::new(0usize);
        let publish = |opts: PublishOptions| {
            shared.fan_out_with(
                None,
                &opts,
                PutKey::Literal("wz/stated"),
                &b"v"[..],
                |_: &TokioSession, _: PublishOptions, _: &&[u8]| {
                    sent.set(sent.get() + 1);
                    Leg::Delivered(0)
                },
                None,
                |_: &TokioSession, _: PublishOptions, _: &[u8]| {
                    sent.set(sent.get() + 1);
                    Leg::Delivered(0)
                },
            )
        };
        let node = SessionZid::from([0x22; 16]);
        assert_eq!(
            publish(
                PublishOptions::put()
                    .with_target_peer(node)
                    .with_node_fallback(wz_session_core::peer_target::NodeFallback::Groups)
            ),
            Err(FanoutError::NotHonoured(StatementNotHonoured::TargetPeer))
        );
        let report = Nothing;
        assert_eq!(
            publish(PublishOptions::put().with_link_report(&report)),
            Err(FanoutError::NotHonoured(StatementNotHonoured::LinkReport))
        );
        assert_eq!(sent.get(), 0, "a refused publish sent nothing");
        assert!(publish(PublishOptions::put()).is_ok(), "CONTROL");
        assert_eq!(sent.get(), 1, "one that states neither is sent");
    }

    /// A face that is down, or was never told the key, takes no part: the others are still
    /// reserved and sent to, and it is neither asked for room nor sent anything.
    #[test]
    fn an_absent_face_does_not_stop_an_atomic_publish() {
        let lanes = Lanes::new(&[0, 1, 1]);
        let run = run_atomic(None, &lanes, |face| face == 0, |_| Leg::Delivered(0));
        assert_eq!(run.answer, Ok(Some(0)));
        assert_eq!(
            run.events,
            vec![(0, true), (1, true), (2, true), (1, false), (2, false)],
            "face 0 answered absent, so it holds nothing to send under"
        );
        let all_absent = run_atomic(None, &Lanes::new(&[0, 0]), |_| true, |_| Leg::Skipped);
        assert_eq!(
            all_absent.answer,
            Ok(Some(0)),
            "nothing to be partial over commits"
        );
        let no_face = run_atomic(None, &Lanes::new(&[]), |_| false, |_| Leg::Skipped);
        assert_eq!(no_face.answer, Ok(Some(0)));
        assert!(no_face.events.is_empty());
    }

    /// A publish that also states an admission retry reserves again after an aborted pass, once
    /// the promises of the aborted pass are given back, waits the delay between passes only, and
    /// ends having sent nothing when the last pass finds no room either.
    #[test]
    fn an_atomic_publish_that_states_a_retry_reserves_again_after_an_abort() {
        let retry = AdmissionRetry::new(2, 7).expect("a further pass");

        // Room appears for the second pass.
        let lanes = Lanes::new(&[1, 0]);
        let mut passes = 0;
        let mut waits = Vec::new();
        let answer = atomic_passes(
            Some(retry),
            2,
            |face| {
                // Room appears on face 1 while the second pass is under way: `passes` counts
                // the passes begun, and the first face of a pass begins it.
                if face == 1 && passes == 2 {
                    lanes.free.borrow_mut()[1] = 1;
                }
                if face == 0 {
                    passes += 1;
                }
                lanes.reserve(face)
            },
            |_, reservation| {
                drop(reservation);
                Leg::Delivered(0)
            },
            |delay_us| waits.push(delay_us),
        );
        assert_eq!(answer, Ok(Some(0)), "the second pass found room on both");
        assert_eq!(waits, vec![7], "one delay, before the one further pass");

        // No room on any pass.
        let full = Lanes::new(&[1, 0]);
        let run = run_atomic(Some(retry), &full, |_| false, |_| Leg::Delivered(0));
        assert_eq!(run.answer, Ok(None));
        assert_eq!(
            run.waits,
            vec![7, 7],
            "the delay is asked for exactly the attempts"
        );
        assert!(
            run.events.iter().all(|&(_, reserved)| reserved),
            "no frame was sent on any pass"
        );
        assert_eq!(full.free(0), 1, "and nothing is left promised");
    }

    /// The promises of an aborted pass are given back before the wait that follows it, so that
    /// the room is free to others while the publish waits.
    #[test]
    fn an_aborted_pass_gives_its_room_back_before_it_waits() {
        let lanes = Lanes::new(&[1, 0]);
        let retry = AdmissionRetry::new(1, 3).expect("a further pass");
        let mut free_while_waiting = None;
        let answer = atomic_passes(
            Some(retry),
            2,
            |face| lanes.reserve(face),
            |_, reservation| {
                drop(reservation);
                Leg::Delivered(0)
            },
            |_| free_while_waiting = Some(lanes.free(0)),
        );
        assert_eq!(answer, Ok(None));
        assert_eq!(
            free_while_waiting,
            Some(1),
            "face 0's promise was already back"
        );
    }

    /// A refusal every face would meet, in the second phase, ends the publish with the error and
    /// gives back the promises that were not yet sent under.
    #[test]
    fn a_refusal_in_the_second_phase_ends_an_atomic_publish_and_releases_what_is_left() {
        let lanes = Lanes::new(&[1, 1, 1]);
        let run = run_atomic(
            None,
            &lanes,
            |_| false,
            |face| {
                if face == 0 {
                    Leg::Refused
                } else {
                    Leg::Delivered(0)
                }
            },
        );
        assert_eq!(run.answer, Err(FanoutError::ExceedsCapacity));
        assert_eq!(
            run.events
                .iter()
                .filter(|&&(_, reserved)| !reserved)
                .count(),
            1,
            "the face after the refusal is not sent to"
        );
        for face in 0..3 {
            assert_eq!(lanes.free(face), 1, "face {face}: nothing stays promised");
        }
    }

    /// What a reservation's refusals mean to the fan-out: no room is its own outcome, and a
    /// session that cannot send takes no part. (A promise is held, which the real-face test of
    /// the atomic publish below goes through.)
    #[test]
    fn a_reservation_without_a_promise_is_classified_as_no_room_or_absent() {
        assert!(matches!(
            Reserved::of_reserve(Ok(WireRoom::NoRoom)),
            Reserved::NoRoom
        ));
        assert!(matches!(
            Reserved::of_reserve(Err(PublishError::TransportUnavailable)),
            Reserved::Absent
        ));
        assert!(matches!(
            Reserved::of_reserve(Err(PublishError::ExceedsCapacity)),
            Reserved::Absent
        ));
    }

    /// What a group's answer to a reservation means to the fan-out: no room is its own outcome,
    /// a group with no link takes no part, and a message its codec refuses, which a group finds
    /// before it asks for room, ends the publish as it would on every leg.
    #[cfg(feature = "multicast-transport")]
    #[test]
    fn a_group_reservation_without_a_promise_is_classified() {
        use wz_runtime_tokio::session::GroupRoom;
        assert!(matches!(
            Reserved::of_group(Ok(GroupRoom::NoRoom)),
            Reserved::NoRoom
        ));
        assert!(matches!(
            Reserved::of_group(Err(PublishError::TransportUnavailable)),
            Reserved::Absent
        ));
        assert!(matches!(
            Reserved::of_group(Err(PublishError::ExceedsCapacity)),
            Reserved::Refused
        ));
    }

    /// A publish that states the atomic form is written once to each face, as a publish that
    /// states nothing is: every face has room, so the second phase sends the frame under each
    /// reservation. The same holds on a declared key, aliased or not, with the links a publish is
    /// limited to still honoured, and an alias no face was told is skipped.
    #[tokio::test]
    async fn an_atomic_publish_is_written_once_to_each_face_with_room() {
        use wz_runtime_tokio_test_support::establish_capability_pair_between;
        let near = establish_capability_pair_between(0x01, 0x02, false, false, |_| {}).await;
        let far = establish_capability_pair_between(0x03, 0x04, false, false, |_| {}).await;
        let shared = SharedSession::new(
            TokioTime::new(),
            [0x11; 16].into(),
            SessionPolicy::of_original(wz_session_core::policy::Original::ZenohC),
        )
        .expect("test host entropy");
        assert!(
            shared.face_up(1, &near.resp_actions, false),
            "listener 0's slot"
        );
        assert!(
            shared.face_up(LISTENER_FACE_STRIDE + 1, &far.resp_actions, false),
            "listener 1's slot"
        );
        let stated = PublishOptions::put().with_atomic_tx();
        let pushes = |near_before: usize, far_before: usize| {
            (
                declares_and_pushes_since(&near, near_before).1,
                declares_and_pushes_since(&far, far_before).1,
            )
        };
        let marks = || {
            (
                near.resp_driver.snapshot().sends.len(),
                far.resp_driver.snapshot().sends.len(),
            )
        };

        let (near_before, far_before) = marks();
        assert_eq!(
            shared
                .publish_all("wz/atomic/put", b"x", &stated)
                .expect("an atomic put"),
            0,
            "the wire legs fire no callback of this session"
        );
        assert_eq!(
            pushes(near_before, far_before),
            (1, 1),
            "one frame per face"
        );

        let (near_before, far_before) = marks();
        let only_far = LinkRestriction::only([listener_slot(1)]).expect("one slot");
        shared
            .publish_all("wz/atomic/put", b"x", &stated.clone().with_links(only_far))
            .expect("an atomic put limited to listener 1's slot");
        assert_eq!(
            pushes(near_before, far_before),
            (0, 1),
            "the links a publish is limited to are honoured"
        );

        let id = shared
            .declare_keyexpr("wz/atomic/alias".to_owned())
            .expect("an id is free");
        let (near_before, far_before) = marks();
        shared
            .publish_declared_all("wz/atomic/alias", id, b"x", &stated)
            .expect("a declared atomic put");
        shared
            .publish_aliased_all(id, None, b"x", &stated)
            .expect("an aliased atomic put");
        assert_eq!(
            pushes(near_before, far_before),
            (2, 2),
            "each of the two puts is one frame per face"
        );

        // An alias nobody declared is skipped on every face: no face takes part, so the publish
        // commits over nothing and writes nothing.
        let (near_before, far_before) = marks();
        assert_eq!(
            shared.publish_aliased_all(id + 1000, None, b"x", &stated),
            Ok(0)
        );
        assert_eq!(pushes(near_before, far_before), (0, 0));
    }

    /// A subscription limited to one slot is declared to the node behind that link and not to
    /// the other, a face that comes up later is replayed it only if its slot is named, and an
    /// unrestricted subscription is declared to both.
    #[tokio::test]
    async fn a_subscription_limited_to_one_link_is_declared_there_and_replayed_only_there() {
        use wz_runtime_tokio_test_support::establish_capability_pair_between;
        let near = establish_capability_pair_between(0x01, 0x02, false, false, |_| {}).await;
        let far = establish_capability_pair_between(0x03, 0x04, false, false, |_| {}).await;
        let late_near = establish_capability_pair_between(0x05, 0x06, false, false, |_| {}).await;
        let late_far = establish_capability_pair_between(0x07, 0x08, false, false, |_| {}).await;
        let shared = SharedSession::new(
            TokioTime::new(),
            [0x11; 16].into(),
            SessionPolicy::of_original(wz_session_core::policy::Original::ZenohC),
        )
        .expect("test host entropy");
        let sink: SubscriberSink = Arc::new(|| Box::new(|_sample: &SampleRef<'_>| {}));

        assert!(
            shared.face_up(1, &near.resp_actions, false),
            "listener 0's slot"
        );
        assert!(
            shared.face_up(LISTENER_FACE_STRIDE + 1, &far.resp_actions, false),
            "listener 1's slot"
        );
        let near_before = near.resp_driver.snapshot().sends.len();
        let far_before = far.resp_driver.snapshot().sends.len();
        shared
            .port_subscriber_on_links(
                "wz/link/sub".to_owned(),
                WireKey::literal(),
                Locality::Any,
                LinkRestriction::only([listener_slot(1)]).expect("one slot"),
                None,
                sink.clone(),
            )
            .expect("declares");
        assert_eq!(
            (
                declares_and_pushes_since(&near, near_before).0,
                declares_and_pushes_since(&far, far_before).0
            ),
            (0, 1),
            "limited to listener 1's slot: declared to the second link only"
        );

        // A face of listener 0 (listener 0's slot) and one of listener 1 (listener 1's slot) come up afterwards.
        let late_near_before = late_near.resp_driver.snapshot().sends.len();
        let late_far_before = late_far.resp_driver.snapshot().sends.len();
        assert!(shared.face_up(2, &late_near.resp_actions, false));
        assert!(shared.face_up(LISTENER_FACE_STRIDE + 2, &late_far.resp_actions, false));
        assert_eq!(
            (
                declares_and_pushes_since(&late_near, late_near_before).0,
                declares_and_pushes_since(&late_far, late_far_before).0
            ),
            (0, 1),
            "the replay onto a face that comes up later honours the same slots"
        );
    }

    /// A liveliness token limited to one slot is announced to the node behind that link and not
    /// to the other, a face that comes up later is told of it only if its slot is named, an
    /// unrestricted token is announced to both, and the session's own liveliness subscribers
    /// hear a limited token as they hear any other, since the session is behind no link.
    #[cfg(feature = "liveliness")]
    #[tokio::test]
    async fn a_token_limited_to_one_link_is_announced_there_and_replayed_only_there() {
        use wz_runtime_tokio_test_support::establish_capability_pair_between;
        let near = establish_capability_pair_between(0x01, 0x02, false, false, |_| {}).await;
        let far = establish_capability_pair_between(0x03, 0x04, false, false, |_| {}).await;
        let late_near = establish_capability_pair_between(0x05, 0x06, false, false, |_| {}).await;
        let late_far = establish_capability_pair_between(0x07, 0x08, false, false, |_| {}).await;
        let shared = SharedSession::new_with_resources(
            TokioTime::new(),
            [0x11; 16].into(),
            SessionResources {
                liveliness_to_self: true,
                ..SessionResources::under(SessionPolicy::of_original(
                    wz_session_core::policy::Original::ZenohC,
                ))
            },
        )
        .expect("test host entropy");
        let heard = Arc::new(StdMutex::new(Vec::new()));
        {
            let heard = heard.clone();
            shared
                .port_liveliness_subscriber(
                    "wz/link/**",
                    false,
                    LinkRestriction::Any,
                    move |sample: LivelinessSample<'_>| {
                        heard.lock().unwrap().push(sample.keyexpr.to_owned());
                    },
                )
                .expect("declares");
        }

        assert!(
            shared.face_up(1, &near.resp_actions, false),
            "listener 0's slot"
        );
        assert!(
            shared.face_up(LISTENER_FACE_STRIDE + 1, &far.resp_actions, false),
            "listener 1's slot"
        );
        let near_before = near.resp_driver.snapshot().sends.len();
        let far_before = far.resp_driver.snapshot().sends.len();
        let limited = shared
            .port_token(
                "wz/link/token",
                LinkRestriction::only([listener_slot(1)]).expect("one slot"),
            )
            .expect("declares");
        assert_eq!(
            (
                declares_and_pushes_since(&near, near_before).0,
                declares_and_pushes_since(&far, far_before).0
            ),
            (0, 1),
            "limited to listener 1's slot: announced to the second link only"
        );
        assert_eq!(
            heard.lock().unwrap().as_slice(),
            ["wz/link/token"],
            "the session's own subscriber hears it whatever the restriction says"
        );

        // A face of listener 0 (listener 0's slot) and one of listener 1 (listener 1's slot) come up afterwards.
        let late_near_before = late_near.resp_driver.snapshot().sends.len();
        let late_far_before = late_far.resp_driver.snapshot().sends.len();
        assert!(shared.face_up(2, &late_near.resp_actions, false));
        assert!(shared.face_up(LISTENER_FACE_STRIDE + 2, &late_far.resp_actions, false));
        assert_eq!(
            (
                declares_and_pushes_since(&late_near, late_near_before).0,
                declares_and_pushes_since(&late_far, late_far_before).0
            ),
            (0, 1),
            "the replay onto a face that comes up later honours the same slots"
        );

        // Retracted, it is withdrawn from the link that was told and from no other.
        let near_before = near.resp_driver.snapshot().sends.len();
        let far_before = far.resp_driver.snapshot().sends.len();
        shared.port_retract(limited);
        assert_eq!(
            (
                declares_and_pushes_since(&near, near_before).0,
                declares_and_pushes_since(&far, far_before).0
            ),
            (0, 1),
            "the retraction reaches the link that held the token alone"
        );

        // An unrestricted token is announced to both links.
        let near_before = near.resp_driver.snapshot().sends.len();
        let far_before = far.resp_driver.snapshot().sends.len();
        shared
            .port_token("wz/link/open", LinkRestriction::Any)
            .expect("declares");
        assert_eq!(
            (
                declares_and_pushes_since(&near, near_before).0,
                declares_and_pushes_since(&far, far_before).0
            ),
            (1, 1),
            "no restriction: announced to both"
        );
    }

    /// A liveliness subscription limited to one slot asks the node behind that link and not the
    /// other, a face that comes up later is asked only if its slot is named, and an
    /// unrestricted subscription asks both.
    #[cfg(feature = "liveliness")]
    #[tokio::test]
    async fn a_liveliness_subscription_limited_to_one_link_asks_there_and_replays_only_there() {
        use wz_runtime_tokio_test_support::establish_capability_pair_between;
        let near = establish_capability_pair_between(0x01, 0x02, false, false, |_| {}).await;
        let far = establish_capability_pair_between(0x03, 0x04, false, false, |_| {}).await;
        let late_near = establish_capability_pair_between(0x05, 0x06, false, false, |_| {}).await;
        let late_far = establish_capability_pair_between(0x07, 0x08, false, false, |_| {}).await;
        let shared = SharedSession::new(
            TokioTime::new(),
            [0x11; 16].into(),
            SessionPolicy::of_original(wz_session_core::policy::Original::ZenohC),
        )
        .expect("test host entropy");
        let sent = |pair: &wz_runtime_tokio_test_support::EstablishedPair| {
            pair.resp_driver.snapshot().sends.len()
        };

        assert!(
            shared.face_up(1, &near.resp_actions, false),
            "listener 0's slot"
        );
        assert!(
            shared.face_up(LISTENER_FACE_STRIDE + 1, &far.resp_actions, false),
            "listener 1's slot"
        );
        let (near_before, far_before) = (sent(&near), sent(&far));
        shared
            .port_liveliness_subscriber(
                "wz/link/live",
                false,
                LinkRestriction::only([listener_slot(1)]).expect("one slot"),
                |_| {},
            )
            .expect("declares");
        assert_eq!(
            (sent(&near) - near_before, sent(&far) > far_before),
            (0, true),
            "limited to listener 1's slot: the interest goes to the second link only"
        );

        // A face of listener 0 (listener 0's slot) and one of listener 1 (listener 1's slot) come up afterwards.
        let (late_near_before, late_far_before) = (sent(&late_near), sent(&late_far));
        assert!(shared.face_up(2, &late_near.resp_actions, false));
        assert!(shared.face_up(LISTENER_FACE_STRIDE + 2, &late_far.resp_actions, false));
        let late_near_new = sent(&late_near) - late_near_before;
        let late_far_new = sent(&late_far) - late_far_before;
        assert!(
            late_far_new > late_near_new,
            "the replay onto a face that comes up later honours the same slots \
             (listener 0's slot got {late_near_new} frame(s), listener 1's slot got {late_far_new})"
        );

        // The same subscription without a restriction asks the first link too.
        let near_before = sent(&near);
        shared
            .port_liveliness_subscriber("wz/link/open", false, LinkRestriction::Any, |_| {})
            .expect("declares");
        assert!(
            sent(&near) > near_before,
            "no restriction: the first link is asked as well"
        );
    }

    /// A query limited to one slot is issued on that link and on no other, plus the local
    /// leg when its destination admits one; an unrestricted query is issued on every link.
    #[tokio::test]
    async fn a_query_limited_to_one_link_is_issued_there_only() {
        use wz_runtime_tokio_test_support::establish_capability_pair_between;
        let near = establish_capability_pair_between(0x01, 0x02, false, false, |_| {}).await;
        let far = establish_capability_pair_between(0x03, 0x04, false, false, |_| {}).await;
        let shared = SharedSession::new(
            TokioTime::new(),
            [0x11; 16].into(),
            SessionPolicy::of_original(wz_session_core::policy::Original::ZenohC),
        )
        .expect("test host entropy");
        assert!(shared.face_up(1, &near.resp_actions, false));
        assert!(shared.face_up(LISTENER_FACE_STRIDE + 1, &far.resp_actions, false));

        let legs = |links: LinkRestriction| {
            let mut faces = 0;
            let reach = QueryReach {
                links,
                target_peer: None,
                matching: None,
            };
            shared.fan_query(Locality::Remote, reach, None, |leg| {
                if matches!(leg, QueryLeg::Face(_)) {
                    faces += 1;
                }
                None
            });
            faces
        };
        assert_eq!(legs(LinkRestriction::Any), 2, "no restriction: both links");
        assert_eq!(
            legs(LinkRestriction::only([listener_slot(0)]).expect("one slot")),
            1,
            "limited to listener 0's slot: one link"
        );
        assert_eq!(
            legs(LinkRestriction::only([listener_slot(0), listener_slot(1)]).expect("two slots")),
            2,
            "limited to both slots: both links"
        );
        assert_eq!(
            legs(LinkRestriction::only([5]).expect("one slot")),
            0,
            "limited to a slot no link has: none"
        );
    }

    /// A liveliness get limited to some links is asked on those links only, and the tokens of
    /// the session itself, which is behind no link, answer it whatever the restriction says; a
    /// get that states nothing is asked on every link as it always was.
    #[cfg(feature = "liveliness-get")]
    #[tokio::test]
    async fn a_liveliness_get_limited_to_one_link_is_asked_there_only() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        use wz_runtime_tokio_test_support::establish_capability_pair_between;
        let near = establish_capability_pair_between(0x01, 0x02, false, false, |_| {}).await;
        let far = establish_capability_pair_between(0x03, 0x04, false, false, |_| {}).await;
        // The session answers its own liveliness gets, as upstream's does; zenoh-pico's
        // does not, which is the default.
        let shared = SharedSession::new_with_resources(
            TokioTime::new(),
            [0x11; 16].into(),
            SessionResources {
                liveliness_to_self: true,
                ..SessionResources::under(SessionPolicy::of_original(
                    wz_session_core::policy::Original::ZenohC,
                ))
            },
        )
        .expect("test host entropy");
        assert!(
            shared.face_up(1, &near.resp_actions, false),
            "listener 0's slot"
        );
        assert!(
            shared.face_up(LISTENER_FACE_STRIDE + 1, &far.resp_actions, false),
            "listener 1's slot"
        );
        shared
            .port_token("wz/link/live", LinkRestriction::Any)
            .expect("a token");

        // `(legs issued on a face, replies of the session's own tokens)`.
        let asked = |links: LinkRestriction| {
            let own = Arc::new(AtomicUsize::new(0));
            let counted = own.clone();
            let mut mint = move || -> ReplyCallback {
                let counted = counted.clone();
                Box::new(move |_view: &ReplyRef<'_>| {
                    counted.fetch_add(1, Ordering::SeqCst);
                })
            };
            let faces = shared.liveliness_get_on_links(
                "wz/link/live",
                &WireKey::literal(),
                crate::runtime::session::LivelinessGetOptions::default()
                    .with_timeout_ms(1000)
                    .with_deadline_told(wz_session_core::reply_sink::DeadlineTold::Reply),
                links,
                None,
                &mut mint,
            );
            (faces, own.load(Ordering::SeqCst))
        };
        assert_eq!(
            asked(LinkRestriction::Any),
            (2, 1),
            "no restriction: both links, and the session's own token"
        );
        assert_eq!(
            asked(LinkRestriction::only([listener_slot(0)]).expect("one slot")),
            (1, 1),
            "limited to listener 0's slot: one link, and the session's own token"
        );
        assert_eq!(
            asked(LinkRestriction::only([listener_slot(0), listener_slot(1)]).expect("two slots")),
            (2, 1),
            "limited to both slots: both links"
        );
        assert_eq!(
            asked(LinkRestriction::only([5]).expect("one slot")),
            (0, 1),
            "limited to a slot no link has: no link, and the session's own token still answers"
        );
    }

    /// The keys of the Interests a link was sent after its `before`-th send, each as the wire
    /// names it: the id of a declaration, 0 for none, and the text after it.
    #[cfg(feature = "liveliness-get")]
    fn interest_keys_sent_since(
        pair: &wz_runtime_tokio_test_support::EstablishedPair,
        before: usize,
    ) -> Vec<(wz_session_core::wire_id::ExprId, Option<String>)> {
        let mut keys = Vec::new();
        for (bytes, _) in pair.resp_driver.snapshot().sends.iter().skip(before) {
            let Ok(InboundFrame::Frame { payload, .. }) = pair.init_actions.handle_inbound(bytes)
            else {
                continue;
            };
            for message in parse_frame_payload(&payload).expect("the frame decodes") {
                let NetworkMessage::Interest(interest) = message else {
                    continue;
                };
                let body = wz_session_core::interest_build::interest_body(&interest.header_c_or_f);
                if let Some(key) = body.and_then(|body| body.keyexpr.as_option()) {
                    let (id, rest) = wz_session_core::wireexpr_resolve::id_and_suffix(&key.body);
                    keys.push((id, rest.map(str::to_owned)));
                }
            }
        }
        keys
    }

    /// A liveliness get asked by a declaration of the session's names its key on a face's link
    /// by that declaration and the rest of the key, as zenoh-pico's get names a declared key; one
    /// asked by the literal names it whole. Turned red by a face leg that sends the literal for a
    /// declared key, as the leg did before it read the ask's wire form.
    #[cfg(feature = "liveliness-get")]
    #[tokio::test]
    #[cfg_attr(
        miri,
        ignore = "debt: a key's hold keeps its declaration's count as an integer address (session_tables.rs:1687, 4027) and reads the facts past it (1442); the decl lane restores this test"
    )]
    async fn a_liveliness_gets_face_leg_names_its_key_as_the_ask_does() {
        use wz_runtime_tokio_test_support::establish_capability_pair_between;
        let pair = establish_capability_pair_between(0x05, 0x06, false, false, |_| {}).await;
        let shared = SharedSession::new(
            TokioTime::new(),
            [0x11; 16].into(),
            SessionPolicy::of_original(wz_session_core::policy::Original::ZenohC),
        )
        .expect("test host entropy");
        assert!(
            shared.face_up(1, &pair.resp_actions, false),
            "listener 0's slot"
        );
        let hold = shared
            .acquire_keyexpr("wz/alias".to_owned())
            .expect("a session with room declares");
        // SAFETY: the hold was taken of `shared`, which stands for the read.
        let mapping = unsafe { hold.mapping_id() };
        let ask = |wire: &WireKey| {
            let before = pair.resp_driver.snapshot().sends.len();
            let mut mint = || -> ReplyCallback { Box::new(|_view: &ReplyRef<'_>| {}) };
            let legs = shared.liveliness_get_on_links(
                "wz/alias/x",
                wire,
                crate::runtime::session::LivelinessGetOptions::default()
                    .with_timeout_ms(1000)
                    .with_deadline_told(wz_session_core::reply_sink::DeadlineTold::Reply),
                LinkRestriction::Any,
                None,
                &mut mint,
            );
            assert_eq!(legs, 1, "the get is asked on the one face");
            interest_keys_sent_since(&pair, before)
        };
        assert_eq!(
            ask(&WireKey::aliased_tail(mapping, "/x".len())),
            [(mapping, Some("/x".to_owned()))],
            "by the declaration and the rest of the key"
        );
        assert_eq!(
            ask(&WireKey::literal()),
            [(0, Some("wz/alias/x".to_owned()))],
            "CONTROL: a literal ask names the key whole"
        );
        hold.release(&shared);
    }

    /// Through the port, the registry decides a set of links by honouring it: the liveliness get
    /// and the subscriber that state one are taken and limited, never refused, which is the
    /// answer an engine that numbers its links gives where the others refuse by name.
    #[cfg(feature = "liveliness-get")]
    #[tokio::test]
    async fn the_registry_as_the_ports_engine_honours_a_set_of_links() {
        use wz_runtime_tokio_test_support::establish_capability_pair_between;
        let near = establish_capability_pair_between(0x01, 0x02, false, false, |_| {}).await;
        let far = establish_capability_pair_between(0x03, 0x04, false, false, |_| {}).await;
        let shared = SharedSession::new_with_resources(
            TokioTime::new(),
            SessionZid::from([0x11; 16]),
            SessionResources::under(SessionPolicy::of_original(
                wz_session_core::policy::Original::ZenohC,
            )),
        )
        .expect("test host entropy");
        assert!(
            shared.face_up(1, &near.resp_actions, false),
            "listener 0's slot"
        );
        assert!(
            shared.face_up(LISTENER_FACE_STRIDE + 1, &far.resp_actions, false),
            "listener 1's slot"
        );
        let engine = shared.engine_ref();

        let asked = |links: LinkRestriction| {
            let callback = wz_capi_port::ReplyCallback::shared(|_view: &ReplyRef<'_>| {});
            wz_capi_port::SessionApi::issue_get(
                engine,
                &wz_capi_port::GetOrder {
                    links,
                    ..wz_capi_port::GetOrder::plain(
                        "wz/link/live",
                        &WireKey::literal(),
                        wz_capi_port::GetOf::Tokens {
                            timeout_ms: 1000,
                            told: wz_session_core::reply_sink::DeadlineTold::Reply,
                        },
                    )
                },
                None,
                callback,
            )
        };
        assert_eq!(
            asked(LinkRestriction::only([listener_slot(0)]).expect("one slot")),
            Ok(1),
            "a set is honoured: the one link it names is asked"
        );
        assert_eq!(
            asked(LinkRestriction::Any),
            Ok(2),
            "no set: every link is asked"
        );

        let sink = wz_capi_port::SubscriberSink::shared(|_sample: &SampleRef<'_>| {});
        let limited = wz_capi_port::SessionApi::declare_entity_on_link_set(
            engine,
            "wz/link/sub",
            WireKey::literal(),
            LinkRestriction::only([listener_slot(1)]).expect("one slot"),
            None,
            wz_capi_port::EntityOrder::subscriber(Locality::Any, sink),
        );
        assert!(
            limited.is_ok(),
            "a subscriber limited to a link is declared, not refused: {limited:?}"
        );
    }

    /// A query addressed to a node goes out on that node's link only, with no local leg and
    /// no widening: the named node's link gets one leg, an unknown node gets none, and the
    /// same query with no target asks both links and the plane.
    #[tokio::test]
    async fn a_query_addressed_to_a_node_is_issued_on_its_link_only() {
        use wz_runtime_tokio_test_support::establish_capability_pair_between;
        let near = establish_capability_pair_between(0x01, 0x02, false, false, |_| {}).await;
        let far = establish_capability_pair_between(0x03, 0x04, false, false, |_| {}).await;
        let shared = SharedSession::new(
            TokioTime::new(),
            [0x11; 16].into(),
            SessionPolicy::of_original(wz_session_core::policy::Original::ZenohC),
        )
        .expect("test host entropy");
        assert!(shared.face_up(1, &near.resp_actions, false));
        assert!(shared.face_up(LISTENER_FACE_STRIDE + 1, &far.resp_actions, false));
        let near_zid = near
            .resp_actions
            .peer_zid()
            .expect("a handshake names the peer");
        let far_zid = far
            .resp_actions
            .peer_zid()
            .expect("a handshake names the peer");
        assert_ne!(near_zid, far_zid, "the two links reach two nodes");

        // `(face legs, local legs)` of a get with destination `Any`, which admits both.
        let legs = |target: Option<&[u8]>| {
            let (mut faces, mut locals) = (0, 0);
            let reach = QueryReach {
                links: LinkRestriction::Any,
                target_peer: target,
                matching: None,
            };
            shared.fan_query(Locality::Any, reach, None, |leg| {
                match leg {
                    QueryLeg::Face(_) => faces += 1,
                    QueryLeg::Local(_) => locals += 1,
                    #[allow(unreachable_patterns)]
                    _ => {}
                }
                None
            });
            (faces, locals)
        };
        assert_eq!(legs(None), (2, 1), "no target: both links and the plane");
        assert_eq!(
            legs(Some(&near_zid)),
            (1, 0),
            "addressed to the first node: its link only, no local leg"
        );
        assert_eq!(legs(Some(&far_zid)), (1, 0), "addressed to the second node");
        assert_eq!(
            legs(Some(&[0xEE; 16])),
            (0, 0),
            "a node with no link is not asked and the query is not widened"
        );

        // The target and a link set both apply: the node's link must be in the set.
        let mut faces = 0;
        let reach = QueryReach {
            links: LinkRestriction::only([listener_slot(1)]).expect("one slot"),
            target_peer: Some(&near_zid),
            matching: None,
        };
        shared.fan_query(Locality::Remote, reach, None, |leg| {
            if matches!(leg, QueryLeg::Face(_)) {
                faces += 1;
            }
            None
        });
        assert_eq!(
            faces, 0,
            "the first node's link is listener 0's slot, outside the set"
        );
    }
}

/// A put on a declared key, sent through the port, to a face whose link does not hold the
/// declaration: zenoh names a put on each face by the best declaration that face holds, and by
/// the whole key without one (`zenoh/src/net/routing/dispatcher/resource.rs` @
/// `.unwrap_or_else(|| [&self.expr, suffix].concat().into())`).
#[cfg(test)]
mod declared_key_put_tests {
    use super::*;
    use wz_runtime_tokio_test_support::{establish_capability_pair_between, EstablishedPair};
    use wz_session_core::inbound::InboundFrame;
    use wz_session_core::network_message::{parse_frame_payload, NetworkMessage};

    /// The key every put of these tests is on; no dictionary holds it.
    const KEY: &str = "wz/declared/put";

    /// The declaration each push a link was sent after its `before`-th send names its key by, `0`
    /// for a key named whole.
    fn pushed_key_ids_since(pair: &EstablishedPair, before: usize) -> Vec<ExprId> {
        use wz_codecs::wireexpr::WireexprOwnedVariant;
        let mut ids = Vec::new();
        for (bytes, _) in pair.resp_driver.snapshot().sends.iter().skip(before) {
            let Ok(InboundFrame::Frame { payload, .. }) = pair.init_actions.handle_inbound(bytes)
            else {
                continue;
            };
            for message in parse_frame_payload(&payload).expect("the frame decodes") {
                if let NetworkMessage::Push(push) = message {
                    ids.push(match &push.keyexpr.body {
                        WireexprOwnedVariant::WireexprLocal(wire) => wire.id,
                        WireexprOwnedVariant::WireexprNonlocal(wire) => wire.id,
                    });
                }
            }
        }
        ids
    }

    /// What the two links of a node were sent by a put through the port on the wire key of
    /// `KEY`'s declaration, `opts` stated: see [`ids_after_a_declared_send`].
    async fn ids_after_a_declared_put(
        resources: SessionResources,
        near_face: u64,
        far_face: u64,
        opts: &PublishOptions<'_>,
    ) -> (ExprId, Vec<ExprId>, Vec<ExprId>) {
        ids_after_a_declared_send(resources, near_face, far_face, |engine, id| {
            engine
                .publish_on_wire_all(KEY, &wz_capi_port::WireKey::aliased_whole(id), b"x", opts)
                .expect("the put is taken");
        })
        .await
    }

    /// What the two links of a node were sent by `send`, given the port and the id of `KEY`'s
    /// declaration: `near`, face `near_face`, let the declaration go, as a link whose declare
    /// failed never held it, and `far`, face `far_face`, holds it.
    async fn ids_after_a_declared_send(
        resources: SessionResources,
        near_face: u64,
        far_face: u64,
        send: impl FnOnce(&wz_capi_port::PortEngine, ExprId),
    ) -> (ExprId, Vec<ExprId>, Vec<ExprId>) {
        let near = establish_capability_pair_between(0x01, 0x02, false, false, |_| {}).await;
        let far = establish_capability_pair_between(0x03, 0x04, false, false, |_| {}).await;
        let shared =
            SharedSession::new_with_resources(TokioTime::new(), [0x11; 16].into(), resources)
                .expect("test host entropy");
        assert!(shared.face_up(near_face, &near.resp_actions, false), "near");
        assert!(shared.face_up(far_face, &far.resp_actions, false), "far");
        let id = shared
            .declare_keyexpr(KEY.to_owned())
            .expect("an id is free");
        let _ = near.resp_actions.send_undeclare_kexpr(id);
        let (near_before, far_before) = (
            near.resp_driver.snapshot().sends.len(),
            far.resp_driver.snapshot().sends.len(),
        );
        send(shared.engine_ref(), id);
        (
            id,
            pushed_key_ids_since(&near, near_before),
            pushed_key_ids_since(&far, far_before),
        )
    }

    /// The resources of a node of the build's policy for zenoh-c.
    fn zenoh_c() -> SessionResources {
        SessionResources::under(SessionPolicy::of_original(
            wz_session_core::policy::Original::ZenohC,
        ))
    }

    /// A plain put: the face whose link lacks the declaration is sent the key whole, the other
    /// the declaration's id. Turned red by a fan-out that skips the face whose link lacks the id.
    #[tokio::test]
    async fn a_declared_put_names_the_key_whole_to_a_face_whose_link_lacks_the_declaration() {
        let (id, near, far) = ids_after_a_declared_put(
            zenoh_c(),
            1,
            LISTENER_FACE_STRIDE + 1,
            &PublishOptions::put(),
        )
        .await;
        assert_eq!(
            near,
            [0],
            "named whole where the link lacks the declaration"
        );
        assert_eq!(
            far,
            [id],
            "named by the declaration where the link holds it"
        );
    }

    /// A put with an attachment, which is no plain put and is built whole: named as the plain put
    /// is on each link. Turned red by a Push built from the caller's id without asking the link
    /// (`Session::publish_aliased` off the plain lane).
    #[tokio::test]
    async fn a_declared_put_with_an_attachment_names_the_key_whole_where_the_link_lacks_it() {
        let mut opts = PublishOptions::put();
        opts.attachment = Some(b"meta");
        let (id, near, far) =
            ids_after_a_declared_put(zenoh_c(), 1, LISTENER_FACE_STRIDE + 1, &opts).await;
        assert_eq!(
            near,
            [0],
            "named whole where the link lacks the declaration"
        );
        assert_eq!(
            far,
            [id],
            "named by the declaration where the link holds it"
        );
    }

    /// A Del, which is never the plain lane: named as a put is on each link. Turned red as the
    /// put with an attachment is.
    #[tokio::test]
    async fn a_declared_del_names_the_key_whole_to_a_face_whose_link_lacks_the_declaration() {
        let (id, near, far) = ids_after_a_declared_put(
            zenoh_c(),
            1,
            LISTENER_FACE_STRIDE + 1,
            &PublishOptions::del(),
        )
        .await;
        assert_eq!(
            near,
            [0],
            "named whole where the link lacks the declaration"
        );
        assert_eq!(
            far,
            [id],
            "named by the declaration where the link holds it"
        );
    }

    /// A put of a buffer of shared memory through the port, which a face that negotiated none is
    /// sent as its bytes: named as the plain put is on each link. Turned red by a fan-out that
    /// asks the face for the declaration it lacks and skips it
    /// (`Session::publish_shm_aliased_auto` in `SharedSession::publish_shm_handle_on_wire_all`).
    #[cfg(all(feature = "transport-shm", target_os = "linux"))]
    #[tokio::test]
    #[cfg_attr(
        miri,
        ignore = "the interpreter runs the put of a POSIX shared-memory segment past an hour: 1500 s on one core gave no progress report and held 5.3 GB, read as one large operation, not a wait loop"
    )]
    async fn a_declared_shm_put_names_the_key_whole_to_a_face_whose_link_lacks_the_declaration() {
        use wz_shm_host::shm_buffer::IssuedBuffer;
        let (id, near, far) =
            ids_after_a_declared_send(zenoh_c(), 1, LISTENER_FACE_STRIDE + 1, |engine, id| {
                let mut chunk = IssuedBuffer::alloc(1).expect("a POSIX segment");
                chunk.write(b"x");
                engine
                    .publish_shm_on_wire_all(
                        KEY,
                        &wz_capi_port::WireKey::aliased_whole(id),
                        IssuedBuffer::into_send_handle(Arc::new(chunk)),
                        &PublishOptions::put(),
                    )
                    .expect("the put is taken");
            })
            .await;
        assert_eq!(
            near,
            [0],
            "named whole where the link lacks the declaration"
        );
        assert_eq!(
            far,
            [id],
            "named by the declaration where the link holds it"
        );
    }

    /// A node of fixed key ids, whose first listener names keys in the `shared` form, and whose
    /// second takes the session's `declared` form: the face of the second whose link lacks the
    /// declaration is sent a plain put and a Del by the whole key, as on a node without the ids,
    /// and the face of the first the key whole, which no dictionary names. Turned red by a
    /// fan-out by link form that skips the face whose link lacks the id
    /// (`SharedSession::publish_by_link`).
    #[cfg(feature = "shared-key-ids")]
    #[tokio::test]
    async fn a_node_of_key_ids_names_a_declared_key_whole_where_the_link_lacks_it() {
        use wz_session_core::policy::KeyWireForm;
        use wz_session_core::shared_key_ids::{KeyIds, KeyIdsAtOpen};
        const SHARED_AT: &str = "tcp/127.0.0.1:7447";
        const DECLARED_AT: &str = "tcp/127.0.0.1:7448";
        let resources = || {
            let at_open = KeyIdsAtOpen {
                ids: Some(Arc::new(
                    KeyIds::new([(1, "wz/other")]).expect("a valid dictionary"),
                )),
                links: vec![(SHARED_AT.to_owned(), KeyWireForm::Shared)],
            };
            let mut resources = zenoh_c();
            resources.key_ids = KeyIdPlan::new(
                &at_open,
                &resources.session_policy,
                &resources.session_limits,
                &[],
                &[SHARED_AT.to_owned(), DECLARED_AT.to_owned()],
            )
            .expect("the plan is admitted");
            resources
        };
        for opts in [PublishOptions::put(), PublishOptions::del()] {
            let (_, near, far) =
                ids_after_a_declared_put(resources(), LISTENER_FACE_STRIDE + 1, 1, &opts).await;
            assert_eq!(
                near,
                [0],
                "named whole where the declared link lacks the declaration"
            );
            assert_eq!(
                far,
                [0],
                "named whole on the shared link, which no dictionary entry covers"
            );
        }
    }
}

/// `aggregation/subscribers` on the registry of faces: what each face is declared.
#[cfg(test)]
mod aggregation_tests {
    use super::*;
    use wz_runtime_tokio_test_support::{establish_capability_pair_between, EstablishedPair};
    use wz_session_core::inbound::InboundFrame;
    use wz_session_core::network_message::{parse_frame_payload, NetworkMessage};

    /// The declarations a link was sent after its `before`-th send: how many, and the bytes of
    /// the frames that carried them, which the keys they name are read from.
    fn declarations_since(pair: &EstablishedPair, before: usize) -> (usize, Vec<u8>) {
        let (mut declarations, mut carried) = (0, Vec::new());
        for (bytes, _) in pair.resp_driver.snapshot().sends.iter().skip(before) {
            let Ok(InboundFrame::Frame { payload, .. }) = pair.init_actions.handle_inbound(bytes)
            else {
                continue;
            };
            let here = parse_frame_payload(&payload)
                .expect("the frame decodes")
                .iter()
                .filter(|message| matches!(message, NetworkMessage::Declare(_)))
                .count();
            if here > 0 {
                declarations += here;
                carried.extend_from_slice(&payload);
            }
        }
        (declarations, carried)
    }

    fn names(carried: &[u8], key: &str) -> bool {
        carried
            .windows(key.len())
            .any(|window| window == key.as_bytes())
    }

    fn no_op() -> SubscriberSink {
        Arc::new(|| Box::new(|_sample: &SampleRef<'_>| {}))
    }

    /// Two subscribers under one aggregate are ONE declaration of the aggregate on each face,
    /// the face that was up when they were declared and the face that came up afterwards and was
    /// replayed them, while a key no aggregate includes is declared itself. The declaration is
    /// retracted with the last subscriber under it and not before. The CONTROL is the same two
    /// subscribers on a node that states no aggregate: two declarations, each of its own key.
    #[tokio::test]
    async fn each_face_is_declared_an_aggregate_once_for_the_subscribers_it_includes() {
        let control_link =
            establish_capability_pair_between(0x01, 0x02, false, false, |_| {}).await;
        let control = SharedSession::new(
            TokioTime::new(),
            [0x10; 16].into(),
            SessionPolicy::of_original(wz_session_core::policy::Original::ZenohC),
        )
        .expect("test host entropy");
        assert!(control.face_up(1, &control_link.resp_actions, false));
        let before = control_link.resp_driver.snapshot().sends.len();
        control.port_subscriber("wz/agg/a".to_owned(), Locality::Any, no_op());
        control.port_subscriber("wz/agg/b".to_owned(), Locality::Any, no_op());
        let (declared, carried) = declarations_since(&control_link, before);
        assert_eq!(declared, 2, "CONTROL: one declaration per subscriber");
        assert!(names(&carried, "wz/agg/a") && names(&carried, "wz/agg/b"));
        assert!(!names(&carried, "wz/agg/**"));

        let aggregation = DeclarationAggregation::new(vec!["wz/agg/**".to_owned()], Vec::new())
            .expect("a key expression, in a build with the inclusion test");
        let near = establish_capability_pair_between(0x03, 0x04, false, false, |_| {}).await;
        let late = establish_capability_pair_between(0x05, 0x06, false, false, |_| {}).await;
        let shared = SharedSession::new_with_resources(
            TokioTime::new(),
            [0x11; 16].into(),
            SessionResources {
                aggregation: aggregation.clone(),
                ..SessionResources::under(SessionPolicy::of_original(
                    wz_session_core::policy::Original::ZenohC,
                ))
            },
        )
        .expect("test host entropy");
        assert_eq!(
            shared.local_session().declaration_aggregation(),
            aggregation,
            "the plane is given the aggregates the faces are"
        );

        assert!(shared.face_up(1, &near.resp_actions, false));
        let before = near.resp_driver.snapshot().sends.len();
        let first = shared
            .port_subscriber("wz/agg/a".to_owned(), Locality::Any, no_op())
            .expect("a session with ids left declares");
        let second = shared
            .port_subscriber("wz/agg/b".to_owned(), Locality::Any, no_op())
            .expect("a session with ids left declares");
        let (declared, carried) = declarations_since(&near, before);
        assert_eq!(declared, 1, "one declaration for both subscribers");
        assert!(names(&carried, "wz/agg/**"), "it names the aggregate");
        assert!(!names(&carried, "wz/agg/a") && !names(&carried, "wz/agg/b"));

        let before = near.resp_driver.snapshot().sends.len();
        shared.port_subscriber("wz/other".to_owned(), Locality::Any, no_op());
        let (declared, carried) = declarations_since(&near, before);
        assert_eq!(declared, 1);
        assert!(
            names(&carried, "wz/other"),
            "a key no aggregate includes is itself"
        );

        let late_before = late.resp_driver.snapshot().sends.len();
        assert!(shared.face_up(2, &late.resp_actions, false));
        let (declared, carried) = declarations_since(&late, late_before);
        assert_eq!(
            declared, 2,
            "the replay declares the aggregate once and the key outside it once"
        );
        assert!(names(&carried, "wz/agg/**") && names(&carried, "wz/other"));
        assert!(!names(&carried, "wz/agg/a") && !names(&carried, "wz/agg/b"));

        let near_before = near.resp_driver.snapshot().sends.len();
        let late_before = late.resp_driver.snapshot().sends.len();
        shared.port_retract(first);
        assert_eq!(
            (
                declarations_since(&near, near_before).0,
                declarations_since(&late, late_before).0
            ),
            (0, 0),
            "the aggregate stands while a subscriber under it does"
        );
        let near_before = near.resp_driver.snapshot().sends.len();
        let late_before = late.resp_driver.snapshot().sends.len();
        shared.port_retract(second);
        assert_eq!(
            (
                declarations_since(&near, near_before).0,
                declarations_since(&late, late_before).0
            ),
            (1, 1),
            "the last subscriber under the aggregate retracts it on every face"
        );
    }
}

/// The program's batch window is the session's: a face that comes up while it is open takes it.
#[cfg(test)]
mod batch_window_tests {
    use super::*;
    use wz_runtime_tokio_test_support::{establish_capability_pair_between, EstablishedPair};

    fn session() -> SharedSession {
        let shared = SharedSession::new_with_resources(
            TokioTime::new(),
            [0x11; 16].into(),
            SessionResources::under(SessionPolicy::of_original(
                wz_session_core::policy::Original::ZenohC,
            )),
        )
        .expect("test host entropy");
        // Declared before any face exists, so each face is owed its declaration as it comes up.
        let sink: SubscriberSink = Arc::new(|| Box::new(|_sample: &SampleRef<'_>| {}));
        shared
            .port_subscriber("wz/window/owed".to_owned(), Locality::Any, sink)
            .expect("a session with ids left declares");
        shared
    }

    fn sends(pair: &EstablishedPair) -> usize {
        pair.resp_driver.snapshot().sends.len()
    }

    /// A face that comes up while the window is open holds what it is owed until the window is
    /// flushed, as zenoh-pico's window holds what its transport sends to a peer it takes later.
    /// CONTROL: `a_face_that_comes_up_after_the_window_stopped_sends_at_once`. Turned red by a
    /// face admitted with no window (`face_up_announced`) or a start that records none
    /// (`face_sessions_batching`).
    #[tokio::test]
    async fn a_face_that_comes_up_while_the_window_is_open_takes_it() {
        let late = establish_capability_pair_between(0x05, 0x06, false, false, |_| {}).await;
        let shared = session();
        assert_eq!(
            shared.batch_start_all(),
            0,
            "no face is up to open a window on"
        );
        let before = sends(&late);
        assert!(shared.face_up(1, &late.resp_actions, false));
        assert_eq!(sends(&late), before, "the replay lies in the face's window");
        assert_eq!(
            shared.batch_flush_all(),
            1,
            "the late face's window is flushed"
        );
        assert!(sends(&late) > before, "the flush writes the replay");
        assert_eq!(shared.batch_stop_all(), 1);
    }

    /// A window stopped before a face comes up is not the face's: what it is owed is written as
    /// it comes up. The CONTROL of `a_face_that_comes_up_while_the_window_is_open_takes_it`;
    /// turned red by a stop that leaves the window recorded open.
    #[tokio::test]
    async fn a_face_that_comes_up_after_the_window_stopped_sends_at_once() {
        let late = establish_capability_pair_between(0x05, 0x06, false, false, |_| {}).await;
        let shared = session();
        assert_eq!(shared.batch_start_all(), 0);
        assert_eq!(shared.batch_stop_all(), 0);
        let before = sends(&late);
        assert!(shared.face_up(1, &late.resp_actions, false));
        assert!(
            sends(&late) > before,
            "the replay is written as the face comes up"
        );
    }
}

#[cfg(test)]
mod sink_release_tests {
    use super::*;
    use std::sync::atomic::{AtomicBool, Ordering};
    use wz_session_core::reliability::Reliability;
    use wz_session_core::sample_kind::SampleKind;
    use wz_session_core::sink::SampleRef;

    /// Sets its flag when dropped: what a C closure's `drop(context)` stands for.
    struct Dropped(Arc<AtomicBool>);

    impl Drop for Dropped {
        fn drop(&mut self) {
            self.0.store(true, Ordering::SeqCst);
        }
    }

    /// A port callback that does nothing and sets `flag` when it is let go of.
    fn sink_dropping(flag: &Arc<AtomicBool>) -> wz_capi_port::SubscriberSink {
        let dropped = Dropped(Arc::clone(flag));
        wz_capi_port::SubscriberSink::shared(move |_sample: &SampleRef<'_>| {
            let _ = &dropped;
        })
    }

    /// A wait for a callback's release returns only once the last holder of it has let go and
    /// its drop has run, though that holder is another thread's. Turned red by a release told
    /// before the drop runs, or a wait that does not wait.
    #[test]
    fn a_release_is_waited_for_until_the_last_holder_lets_the_callback_go() {
        let flag = Arc::new(AtomicBool::new(false));
        let (factory, release) = face_sink(sink_dropping(&flag), Deliveries::new());
        let minted = factory();
        drop(factory);
        let holder = std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(50));
            drop(minted);
        });
        release.wait();
        assert!(
            flag.load(Ordering::SeqCst),
            "the wait returned before the callback's drop ran"
        );
        holder.join().expect("the holder's thread");
    }

    /// A wait made from inside a subscriber callback of the session returns at once, the callback
    /// still held, which is let go of as its last holder goes. Turned red by a callback that does
    /// not enter its session's delivery, or a wait that waits there (which never returns).
    #[test]
    fn a_release_waited_for_inside_a_subscriber_callback_returns_at_once() {
        let flag = Arc::new(AtomicBool::new(false));
        let slot: Arc<StdMutex<Option<SinkRelease>>> = Arc::default();
        let returned = Arc::new(AtomicBool::new(false));
        let (factory, release) = {
            let dropped = Dropped(Arc::clone(&flag));
            let slot = Arc::clone(&slot);
            let returned = Arc::clone(&returned);
            face_sink(
                wz_capi_port::SubscriberSink::shared(move |_sample: &SampleRef<'_>| {
                    let _ = &dropped;
                    let taken = slot.lock().unwrap_or_else(|held| held.into_inner()).take();
                    if let Some(release) = taken {
                        release.wait();
                        returned.store(true, Ordering::SeqCst);
                    }
                }),
                Deliveries::new(),
            )
        };
        *slot.lock().unwrap_or_else(|held| held.into_inner()) = Some(release);
        let minted = factory();
        let sample = SampleRef::new("wz/release", b"", SampleKind::Put, Reliability::Reliable);
        minted(&sample);
        assert!(
            returned.load(Ordering::SeqCst),
            "the wait inside the callback returned"
        );
        assert!(!flag.load(Ordering::SeqCst), "the callback is still held");
        drop(minted);
        drop(factory);
        assert!(flag.load(Ordering::SeqCst), "let go with its last holder");
    }

    /// The port's undeclare of a subscriber returns with its callback let go of. Turned red by a
    /// declaration that keeps no release, or an undeclare that returns while the callback is held.
    #[test]
    fn the_ports_undeclare_returns_with_the_callback_let_go_of() {
        let shared = SharedSession::new(
            TokioTime::new(),
            [0x12; 16].into(),
            SessionPolicy::of_original(wz_session_core::policy::Original::ZenohC),
        )
        .expect("test host entropy");
        let flag = Arc::new(AtomicBool::new(false));
        let id = wz_capi_port::SessionApi::declare_entity_on_wire(
            &shared,
            "wz/release/port",
            WireKey::literal(),
            None,
            wz_capi_port::EntityOrder::subscriber(
                wz_session_core::locality::Locality::Any,
                sink_dropping(&flag),
            ),
        )
        .expect("an open session declares")
        .id;
        assert!(!flag.load(Ordering::SeqCst), "held while declared");
        wz_capi_port::SessionApi::undeclare_entity(&shared, id);
        assert!(
            flag.load(Ordering::SeqCst),
            "let go of when the undeclare returns"
        );
        assert!(
            shared.lock().sink_releases.is_empty(),
            "the undeclare took its release"
        );
    }

    /// The port's undeclare that does not wait retracts the subscriber as the waiting one does:
    /// the entry and its release are taken, and with no call in flight the callback is let go of
    /// as it returns. Turned red by a detached undeclare that retracts nothing, or that leaves the
    /// release behind for a later undeclare to wait on.
    #[test]
    fn the_ports_detached_undeclare_retracts_the_subscriber() {
        let shared = SharedSession::new(
            TokioTime::new(),
            [0x13; 16].into(),
            SessionPolicy::of_original(wz_session_core::policy::Original::ZenohC),
        )
        .expect("test host entropy");
        let flag = Arc::new(AtomicBool::new(false));
        let id = wz_capi_port::SessionApi::declare_entity_on_wire(
            &shared,
            "wz/release/detached",
            WireKey::literal(),
            None,
            wz_capi_port::EntityOrder::subscriber(
                wz_session_core::locality::Locality::Any,
                sink_dropping(&flag),
            ),
        )
        .expect("an open session declares")
        .id;
        assert!(!flag.load(Ordering::SeqCst), "CONTROL: held while declared");
        wz_capi_port::SessionApi::undeclare_entity_detached(&shared, id);
        assert!(flag.load(Ordering::SeqCst), "no call held it: let go of");
        let guard = shared.lock();
        assert!(guard.subs.is_empty(), "the entry is taken");
        assert!(guard.sink_releases.is_empty(), "and its release with it");
    }

    /// The port's one undeclaration retracts the entity of whichever kind its row names: the
    /// registry hands every kind its id from one count, so the id is in one list alone and that
    /// kind's own undeclaration runs, the others left standing; a row retracted already takes
    /// nothing. Turned red by an undeclaration that reads the subscribers' list alone, or that
    /// retracts by the id from a list of another kind.
    #[test]
    fn the_ports_one_undeclare_takes_the_entity_of_the_kind_its_id_names() {
        use wz_capi_port::EntityOrder;

        let shared = session(0x14);
        let flag = Arc::new(AtomicBool::new(false));
        let subscriber = wz_capi_port::SessionApi::declare_entity_on_wire(
            &*shared,
            "wz/one/sub",
            WireKey::literal(),
            None,
            EntityOrder::subscriber(Locality::Any, sink_dropping(&flag)),
        )
        .expect("an open session declares")
        .id;
        #[cfg(feature = "liveliness")]
        {
            let token = wz_capi_port::SessionApi::declare_entity_on_wire(
                &*shared,
                "wz/one/token",
                WireKey::literal(),
                None,
                EntityOrder::token(),
            )
            .expect("an open session declares")
            .id;
            assert_eq!(shared.lock().tokens.len(), 1, "CONTROL: the token stands");
            wz_capi_port::SessionApi::undeclare_entity(&*shared, token);
            assert!(
                shared.lock().tokens.is_empty(),
                "the token's row takes the token"
            );
            assert!(
                !flag.load(Ordering::SeqCst),
                "and leaves the subscriber standing"
            );
            wz_capi_port::SessionApi::undeclare_entity(&*shared, token);
        }
        #[cfg(feature = "queryable")]
        {
            let queryable = wz_capi_port::SessionApi::declare_entity_on_wire(
                &*shared,
                "wz/one/qbl",
                WireKey::literal(),
                None,
                EntityOrder::queryable(
                    Locality::Any,
                    false,
                    false,
                    wz_capi_port::QueryableSink::shared(|_, _, _queryable| {}),
                ),
            )
            .expect("an open session declares")
            .id;
            assert_eq!(shared.lock().qbls.len(), 1, "CONTROL: the queryable stands");
            wz_capi_port::SessionApi::undeclare_entity(&*shared, queryable);
            assert!(
                shared.lock().qbls.is_empty(),
                "the queryable's row takes the queryable"
            );
            assert!(
                !flag.load(Ordering::SeqCst),
                "and leaves the subscriber standing"
            );
        }
        assert_eq!(shared.lock().subs.len(), 1, "the subscriber stands");
        wz_capi_port::SessionApi::undeclare_entity(&*shared, subscriber);
        assert!(flag.load(Ordering::SeqCst), "the subscriber's row takes it");
        assert!(shared.lock().subs.is_empty(), "its entry went with it");
    }

    /// A session of its own, with no face.
    fn session(zid: u8) -> Arc<SharedSession> {
        Arc::new(
            SharedSession::new(
                TokioTime::new(),
                [zid; 16].into(),
                SessionPolicy::of_original(wz_session_core::policy::Original::ZenohC),
            )
            .expect("test host entropy"),
        )
    }

    /// Wait for `flag`, five seconds at most.
    fn wait_for(flag: &AtomicBool, what: &str) {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while !flag.load(Ordering::SeqCst) {
            assert!(
                std::time::Instant::now() < deadline,
                "timed out waiting for {what}"
            );
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
    }

    /// A subscriber of `shared` on `key` whose callback sets `entered` and holds its call until
    /// `go` is set, five seconds at most, so a wait that should not happen ends rather than
    /// hangs; `dropped` is set when the callback is let go of.
    fn subscribe_holding(
        shared: &SharedSession,
        key: &str,
        entered: &Arc<AtomicBool>,
        go: &Arc<AtomicBool>,
        dropped: &Arc<AtomicBool>,
    ) -> wz_capi_port::EntityRow {
        let held = Dropped(Arc::clone(dropped));
        let (entered, go) = (Arc::clone(entered), Arc::clone(go));
        wz_capi_port::SessionApi::declare_entity_on_wire(
            shared,
            key,
            WireKey::literal(),
            None,
            wz_capi_port::EntityOrder::subscriber(
                Locality::Any,
                wz_capi_port::SubscriberSink::shared(move |_sample: &SampleRef<'_>| {
                    let _ = &held;
                    entered.store(true, Ordering::SeqCst);
                    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
                    while !go.load(Ordering::SeqCst) && std::time::Instant::now() < deadline {
                        std::thread::sleep(std::time::Duration::from_millis(1));
                    }
                }),
            ),
        )
        .expect("an open session declares")
        .id
    }

    /// Put on `key` of `shared` and run the delivery on a thread of its own.
    fn deliver_elsewhere(
        shared: &Arc<SharedSession>,
        key: &'static str,
    ) -> std::thread::JoinHandle<()> {
        let shared = Arc::clone(shared);
        std::thread::spawn(move || {
            shared
                .publish_all(
                    key,
                    b"x",
                    &PublishOptions::put().with_locality(Locality::Any),
                )
                .expect("a faceless publish is not an error");
            shared.drain_local_plane();
        })
    }

    /// An undeclare made inside a queryable callback of the session returns at once while the
    /// subscriber's call runs on another thread, the callback still held: the thread delivers for
    /// the session, as inside any of its callbacks. Turned red by a queryable callback that does not
    /// enter its session's delivery, which makes the undeclare wait for the held call (five
    /// seconds) and return with the callback let go of.
    #[cfg(all(feature = "query", feature = "queryable"))]
    #[test]
    fn an_undeclare_inside_a_queryable_callback_of_the_session_returns_at_once() {
        let shared = session(0x12);
        let (entered, go, dropped) = (
            Arc::new(AtomicBool::new(false)),
            Arc::new(AtomicBool::new(false)),
            Arc::new(AtomicBool::new(false)),
        );
        let id = subscribe_holding(&shared, "wz/inside/sub", &entered, &go, &dropped);
        let delivering = deliver_elsewhere(&shared, "wz/inside/sub");
        wait_for(&entered, "the subscriber's call");

        let undeclared: Arc<StdMutex<Option<(std::time::Duration, bool)>>> = Arc::default();
        let (weak, into, seen_dropped) = (
            Arc::downgrade(&shared),
            Arc::clone(&undeclared),
            Arc::clone(&dropped),
        );
        wz_capi_port::SessionApi::declare_entity_on_wire(
            &*shared,
            "wz/inside/qbl",
            WireKey::literal(),
            None,
            wz_capi_port::EntityOrder::queryable(
                Locality::Any,
                false,
                false,
                wz_capi_port::QueryableSink::shared(move |_, _, _queryable| {
                    if let Some(engine) = weak.upgrade() {
                        let start = std::time::Instant::now();
                        wz_capi_port::SessionApi::undeclare_entity(&*engine, id);
                        let at_return = seen_dropped.load(Ordering::SeqCst);
                        *into.lock().unwrap_or_else(|held| held.into_inner()) =
                            Some((start.elapsed(), at_return));
                    }
                }),
            ),
        )
        .expect("an open session declares");
        let opts = wz_session_core::query_options::QueryOptions::get()
            .with_allowed_destination(Locality::SessionLocal);
        wz_capi_port::SessionApi::issue_get(
            &*shared,
            &wz_capi_port::GetOrder::plain(
                "wz/inside/qbl",
                &WireKey::literal(),
                wz_capi_port::GetOf::Query(&opts.ask()),
            ),
            None,
            wz_capi_port::ReplyCallback::shared(|_| {}),
        )
        .expect("an open session asks");
        shared.drain_local_plane();
        let seen = undeclared
            .lock()
            .unwrap_or_else(|held| held.into_inner())
            .take();
        go.store(true, Ordering::SeqCst);
        delivering.join().expect("the delivering thread");

        let (took, dropped_at_return) = seen.expect("the queryable was called on this thread");
        assert!(
            took < std::time::Duration::from_secs(2),
            "the undeclare waited {took:?} inside the session's own callback"
        );
        assert!(
            !dropped_at_return,
            "the callback was still held by its call when the undeclare returned"
        );
        wait_for(&dropped, "the callback let go of once its call ended");
    }

    /// An undeclare made inside a callback of another session waits for the subscriber's call on
    /// another thread to end, and returns with the callback let go of: a thread delivering for one
    /// session is no delivery of another. Turned red by one delivery mark for every session, or
    /// an undeclare that skips its wait inside any callback.
    #[test]
    fn an_undeclare_inside_another_sessions_callback_waits_for_the_call() {
        let (one, other) = (session(0x12), session(0x13));
        let (entered, go, dropped) = (
            Arc::new(AtomicBool::new(false)),
            Arc::new(AtomicBool::new(false)),
            Arc::new(AtomicBool::new(false)),
        );
        let id = subscribe_holding(&one, "wz/across/sub", &entered, &go, &dropped);
        let delivering = deliver_elsewhere(&one, "wz/across/sub");
        wait_for(&entered, "the subscriber's call");

        let undeclared: Arc<StdMutex<Option<(bool, bool)>>> = Arc::default();
        let (weak, into, seen_go, seen_dropped) = (
            Arc::downgrade(&one),
            Arc::clone(&undeclared),
            Arc::clone(&go),
            Arc::clone(&dropped),
        );
        wz_capi_port::SessionApi::declare_entity_on_wire(
            &*other,
            "wz/across/other",
            WireKey::literal(),
            None,
            wz_capi_port::EntityOrder::subscriber(
                Locality::Any,
                wz_capi_port::SubscriberSink::shared(move |_sample: &SampleRef<'_>| {
                    if let Some(engine) = weak.upgrade() {
                        wz_capi_port::SessionApi::undeclare_entity(&*engine, id);
                        let at_return = (
                            seen_go.load(Ordering::SeqCst),
                            seen_dropped.load(Ordering::SeqCst),
                        );
                        *into.lock().unwrap_or_else(|held| held.into_inner()) = Some(at_return);
                    }
                }),
            ),
        )
        .expect("an open session declares");
        let releasing = {
            let go = Arc::clone(&go);
            std::thread::spawn(move || {
                std::thread::sleep(std::time::Duration::from_millis(200));
                go.store(true, Ordering::SeqCst);
            })
        };
        other
            .publish_all(
                "wz/across/other",
                b"x",
                &PublishOptions::put().with_locality(Locality::Any),
            )
            .expect("a faceless publish is not an error");
        other.drain_local_plane();
        releasing.join().expect("the releasing thread");
        delivering.join().expect("the delivering thread");

        let (released, dropped_at_return) = undeclared
            .lock()
            .unwrap_or_else(|held| held.into_inner())
            .take()
            .expect("the other session's callback ran on this thread");
        assert!(
            released,
            "the undeclare returned before the call it retracts was released"
        );
        assert!(
            dropped_at_return,
            "the callback was let go of when the undeclare returned"
        );
    }
}

/// No send a face or a group waits for room for is made under the registry's lock
/// (`send_deferral`).
#[cfg(test)]
mod send_deferral_tests {
    use super::*;
    use std::sync::Condvar;
    use wz_runtime_tokio_test_support::{
        establish_capability_pair_between, establish_pair_through, EstablishedPair,
        LifecycleRecordingDriver,
    };
    use wz_session_core::inbound::InboundFrame;
    use wz_session_core::link::{LinkRoom, RoomAnswer, RoomWait};
    use wz_session_core::network_message::{parse_frame_payload, NetworkMessage};
    // Named here, not through `super`: the module's own import of it is the multicast group's.
    use wz_session_core::qos::Priority;

    /// A link with no room for a message that may not be dropped until the test opens it. A
    /// sender that asks for room while the link is shut waits, and is counted as waiting, until
    /// the link opens: no clock decides anything. Every frame goes to the recorder it wraps.
    struct ShutLink {
        recorder: Arc<LifecycleRecordingDriver>,
        state: StdMutex<Shut>,
        changed: Condvar,
    }

    #[derive(Default)]
    struct Shut {
        shut: bool,
        waiting: usize,
    }

    impl ShutLink {
        fn over(recorder: Arc<LifecycleRecordingDriver>) -> Arc<Self> {
            Arc::new(Self {
                recorder,
                state: StdMutex::new(Shut::default()),
                changed: Condvar::new(),
            })
        }

        fn state(&self) -> std::sync::MutexGuard<'_, Shut> {
            self.state
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
        }

        fn shut(&self) {
            self.state().shut = true;
        }

        fn open(&self) {
            self.state().shut = false;
            self.changed.notify_all();
        }

        /// Return once a sender waits for room on this link.
        fn await_a_waiting_sender(&self) {
            let mut state = self.state();
            while state.waiting == 0 {
                state = self
                    .changed
                    .wait(state)
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
            }
        }
    }

    impl BoxedLinkDriver for ShutLink {
        fn send_blocking(&self, bytes: &[u8], reliability: Reliability) -> LinkSendOutcome {
            self.recorder.send_blocking(bytes, reliability)
        }
        fn wait_for_room(&self, _priority: Priority, wait: RoomWait) -> RoomAnswer {
            if let RoomWait::Block { .. } = wait {
                let mut state = self.state();
                if state.shut {
                    state.waiting += 1;
                    self.changed.notify_all();
                    while state.shut {
                        state = self
                            .changed
                            .wait(state)
                            .unwrap_or_else(|poisoned| poisoned.into_inner());
                    }
                    state.waiting -= 1;
                }
            }
            RoomAnswer::at_once(LinkRoom::Free)
        }
        fn open_blocking(&self) {}
        fn close(&self, _: wz_session_core::link::CloseWait) {}
    }

    /// Opens the link when dropped, so a failed assertion does not leave the sender waiting.
    struct OpenOnDrop(Arc<ShutLink>);

    impl Drop for OpenOnDrop {
        fn drop(&mut self) {
            self.0.open();
        }
    }

    /// How many declarations the link of `pair` was sent after its `before`-th send.
    fn declarations_since(pair: &EstablishedPair, before: usize) -> usize {
        let mut declarations = 0;
        for (bytes, _) in pair.resp_driver.snapshot().sends.iter().skip(before) {
            let Ok(InboundFrame::Frame { payload, .. }) = pair.init_actions.handle_inbound(bytes)
            else {
                continue;
            };
            declarations += parse_frame_payload(&payload)
                .expect("the frame decodes")
                .iter()
                .filter(|message| matches!(message, NetworkMessage::Declare(_)))
                .count();
        }
        declarations
    }

    /// While a declaration waits for room on one face, nothing waits for it that reads the
    /// registry: the registry's lock is free, the other face's drive reads the registry (its
    /// deadline and its wake, as the drive loop does between two events), and a get chooses its
    /// faces. Once the link has room the declaration goes out, on both faces.
    ///
    /// The face's link refuses room until the test opens it, and the test reads the registry only
    /// once the declaring thread waits on that link, so the order of the two threads is fixed
    /// and no clock is read. Before the send was deferred, the declaring thread waited for the
    /// room with the registry's lock held, and the lock was found taken.
    #[tokio::test]
    async fn a_face_with_no_room_holds_up_no_reader_of_the_registry() {
        let mut shut = None;
        let full = establish_pair_through(
            0x01,
            0x02,
            |recorder| -> Arc<dyn BoxedLinkDriver + Send + Sync> {
                let link = ShutLink::over(recorder);
                shut = Some(Arc::clone(&link));
                link
            },
        )
        .await;
        let shut = shut.expect("the link was made");
        let free = establish_capability_pair_between(0x03, 0x04, false, false, |_| {}).await;
        let shared = Arc::new(
            SharedSession::new(
                TokioTime::new(),
                [0x11; 16].into(),
                SessionPolicy::of_original(wz_session_core::policy::Original::ZenohC),
            )
            .expect("test host entropy"),
        );
        let full_face = 1;
        let free_face = LISTENER_FACE_STRIDE + 1;
        assert!(shared.face_up(full_face, &full.resp_actions, false));
        assert!(shared.face_up(free_face, &free.resp_actions, false));
        let full_before = full.resp_driver.snapshot().sends.len();
        let free_before = free.resp_driver.snapshot().sends.len();

        shut.shut();
        let opener = OpenOnDrop(Arc::clone(&shut));
        let declarer = {
            let shared = Arc::clone(&shared);
            let runtime = tokio::runtime::Handle::current();
            std::thread::spawn(move || {
                let _runtime = runtime.enter();
                let sink: SubscriberSink = Arc::new(|| Box::new(|_sample: &SampleRef<'_>| {}));
                shared.port_subscriber("wz/full/sub".to_owned(), Locality::Any, sink)
            })
        };
        shut.await_a_waiting_sender();

        assert!(
            shared.inner.try_lock().is_ok(),
            "the registry's lock is free while a declaration waits for room"
        );
        let _ = shared.next_reply_deadline_ms(free_face);
        assert!(
            shared.deadline_revised(free_face).is_some(),
            "the other face's drive reads the registry"
        );
        assert_eq!(
            shared.query_targets().faces.len(),
            2,
            "a get chooses its faces"
        );
        assert_eq!(
            declarations_since(&full, full_before),
            0,
            "the face with no room was sent nothing yet"
        );

        drop(opener);
        let declared = declarer.join().expect("the declaring thread ends");
        assert!(declared.is_some(), "the subscriber is declared");
        assert_eq!(
            (
                declarations_since(&full, full_before),
                declarations_since(&free, free_before)
            ),
            (1, 1),
            "once there is room, each face is sent the declaration"
        );
    }

    /// The parameters of a group whose announcements wait for room as long as a test holds its
    /// lane full: an hour, which no run reaches, in place of the milliseconds of a real group.
    #[cfg(feature = "multicast-transport")]
    fn patient_group() -> wz_session_core::multicast_params::MulticastParams {
        use wz_session_core::session_init_params::TxQueueConf;
        const AN_HOUR_US: u64 = 3_600_000_000;
        wz_session_core::multicast_params::MulticastParams {
            whatami: wz_session_core::WhatAmI::Peer,
            zid: [0x21; 16].into(),
            lease_ms: 10_000,
            join_interval_ms: 100,
            seq_num_res: 0x02,
            req_id_res: 0x02,
            batch_size: 2_048,
            is_qos: false,
            compression: false,
            tx_queue: TxQueueConf {
                wait_before_drop_us: AN_HOUR_US,
                wait_before_close_us: AN_HOUR_US,
                ..TxQueueConf::of_snapshot(
                    &SessionPolicy::of_original(wz_session_core::policy::Original::ZenohC),
                    &SessionLimits::BUILD,
                )
            },
            link_rx: Default::default(),
            max_sessions: None,
            policy: SessionPolicy::of_original(wz_session_core::policy::Original::ZenohC),
            limits: SessionLimits::BUILD,
        }
    }

    /// How many declarations the group's tap holds.
    #[cfg(feature = "multicast-transport")]
    fn declarations_on(tap: &mut wz_runtime_tokio::multicast_glue::MulticastTxTap) -> usize {
        let mut declarations = 0;
        while let Some(datagram) = tap.try_next() {
            let Ok(InboundFrame::Frame { payload, .. }) =
                wz_session_core::inbound::parse_inbound(&datagram)
            else {
                continue;
            };
            declarations += parse_frame_payload(&payload)
                .expect("the frame decodes")
                .iter()
                .filter(|message| matches!(message, NetworkMessage::Declare(_)))
                .count();
        }
        declarations
    }

    /// While an announcement waits for room on a group, nothing waits for it that reads the
    /// registry: the registry's lock is free, a face's drive reads the registry (its deadline and
    /// its wake), and a get chooses its faces and its groups. Once the group has room the
    /// announcement goes out, and the face is told too.
    ///
    /// The group's lane is held full until the test lets it go, and the test reads the registry
    /// only once the declaring thread waits for that lane, so the order of the two threads is
    /// fixed and no clock is read. Before the group's pushes were deferred, the declaring thread
    /// waited for the room with the registry's lock held, and the lock was found taken.
    #[cfg(feature = "multicast-transport")]
    #[tokio::test]
    async fn a_group_with_no_room_holds_up_no_reader_of_the_registry() {
        use wz_runtime_tokio::multicast_glue::{McastGroupMembership, MulticastTxTap};
        let free = establish_capability_pair_between(0x03, 0x04, false, false, |_| {}).await;
        let shared = Arc::new(
            SharedSession::new(
                TokioTime::new(),
                [0x11; 16].into(),
                SessionPolicy::of_original(wz_session_core::policy::Original::ZenohC),
            )
            .expect("test host entropy"),
        );
        let free_face = LISTENER_FACE_STRIDE + 1;
        assert!(shared.face_up(free_face, &free.resp_actions, false));
        let (producer, mut tap) = MulticastTxTap::attach(&patient_group());
        let membership = McastGroupMembership::new();
        let group = shared.new_mcast_face_session(producer.clone(), &membership, false);
        let revised = Arc::new(Notify::new());
        #[cfg(feature = "resource-snapshot")]
        let messages = Arc::new(wz_session_core::interval_meter::BuildIntervalMeter::new());
        shared.mcast_face_up(
            LISTENER_FACE_STRIDE + 2,
            McastFaceParts {
                session: &group,
                revised: &revised,
                membership: &membership,
                producer: &producer,
                endpoint: "udp/224.0.0.224:7447",
                is_shm: false,
                // Each subscriber declared while the group is up is announced on it.
                declarations: crate::drive::GroupDeclarations::Subscribers,
                slot: wz_session_core::link_restriction::LinkSlot::group(0),
                #[cfg(feature = "resource-snapshot")]
                messages: &messages,
            },
        );
        assert_eq!(
            declarations_on(&mut tap),
            0,
            "the group came up told of nothing"
        );
        let free_before = free.resp_driver.snapshot().sends.len();

        let full = tap.hold_full(Priority::DEFAULT);
        let declarer = {
            let shared = Arc::clone(&shared);
            let runtime = tokio::runtime::Handle::current();
            std::thread::spawn(move || {
                let _runtime = runtime.enter();
                let sink: SubscriberSink = Arc::new(|| Box::new(|_sample: &SampleRef<'_>| {}));
                shared.port_subscriber("wz/group/sub".to_owned(), Locality::Any, sink)
            })
        };
        tap.await_a_waiting_push();

        assert!(
            shared.inner.try_lock().is_ok(),
            "the registry's lock is free while an announcement waits for room on a group"
        );
        let _ = shared.next_reply_deadline_ms(free_face);
        assert!(
            shared.deadline_revised(free_face).is_some(),
            "a face's drive reads the registry"
        );
        let targets = shared.query_targets();
        assert_eq!(
            (targets.faces.len(), targets.groups.len()),
            (1, 1),
            "a get chooses its faces and its groups"
        );
        assert_eq!(
            declarations_on(&mut tap),
            0,
            "the group was sent nothing yet"
        );

        drop(full);
        let declared = declarer.join().expect("the declaring thread ends");
        assert!(declared.is_some(), "the subscriber is declared");
        assert_eq!(
            (
                declarations_on(&mut tap),
                declarations_since(&free, free_before)
            ),
            (1, 1),
            "once the group has room, the group and the face are each told of the subscriber"
        );
    }

    /// The parameters of a group of batch `batch_size` whose lane holds sixteen batches and
    /// whose puts wait a millisecond for room at most: a put that asked a lane held full is a
    /// congestion drop at once, and does not wait the test out.
    #[cfg(feature = "multicast-transport")]
    pub(super) fn prompt_group(
        batch_size: u16,
    ) -> wz_session_core::multicast_params::MulticastParams {
        let patient = patient_group();
        wz_session_core::multicast_params::MulticastParams {
            batch_size,
            tx_queue: wz_session_core::session_init_params::TxQueueConf {
                sizes: [16; Priority::NUM],
                wait_before_drop_us: 1_000,
                wait_before_close_us: 1_000,
                ..patient.tx_queue
            },
            ..patient
        }
    }

    /// How many Puts the face was sent since `before`.
    #[cfg(feature = "multicast-transport")]
    pub(super) fn pushes_since(pair: &EstablishedPair, before: usize) -> usize {
        let mut pushes = 0;
        for (bytes, _) in pair.resp_driver.snapshot().sends.iter().skip(before) {
            let Ok(InboundFrame::Frame { payload, .. }) = pair.init_actions.handle_inbound(bytes)
            else {
                continue;
            };
            pushes += parse_frame_payload(&payload)
                .expect("the frame decodes")
                .iter()
                .filter(|message| matches!(message, NetworkMessage::Push(_)))
                .count();
        }
        pushes
    }

    /// The Puts the group's tap holds, a fragment chain joined and counted once it is whole,
    /// and how many datagrams carried them.
    #[cfg(feature = "multicast-transport")]
    pub(super) fn pushes_on(
        tap: &mut wz_runtime_tokio::multicast_glue::MulticastTxTap,
    ) -> (usize, usize) {
        let (mut pushes, mut datagrams) = (0, 0);
        let mut chain = Vec::new();
        let count = |messages: &[NetworkMessage]| {
            messages
                .iter()
                .filter(|message| matches!(message, NetworkMessage::Push(_)))
                .count()
        };
        while let Some(datagram) = tap.try_next() {
            datagrams += 1;
            match wz_session_core::inbound::parse_inbound(&datagram) {
                Ok(InboundFrame::Frame { payload, .. }) => {
                    pushes += count(&parse_frame_payload(&payload).expect("the frame decodes"));
                }
                Ok(InboundFrame::Fragment { payload, more, .. }) => {
                    chain.extend_from_slice(&payload);
                    if !more {
                        let joined =
                            wz_session_core::network_message::parse_reassembled_payload_best_effort(
                                &chain,
                            );
                        pushes += count(&joined.messages);
                        chain.clear();
                    }
                }
                _ => {}
            }
        }
        assert!(
            chain.is_empty(),
            "no chain was left without its last fragment"
        );
        (pushes, datagrams)
    }

    /// A session with one face and one group over a tap of `params`, the group told nothing, and
    /// what keeps the group up.
    #[cfg(feature = "multicast-transport")]
    pub(super) struct FaceAndGroup {
        pub(super) shared: SharedSession,
        pub(super) face: EstablishedPair,
        pub(super) tap: wz_runtime_tokio::multicast_glue::MulticastTxTap,
        _group: wz_runtime_tokio::session::TokioMulticastSession,
        _membership: wz_runtime_tokio::multicast_glue::McastGroupMembership,
        _revised: Arc<Notify>,
        #[cfg(feature = "resource-snapshot")]
        _messages: Arc<wz_session_core::interval_meter::BuildIntervalMeter>,
    }

    #[cfg(feature = "multicast-transport")]
    async fn face_and_group(
        params: &wz_session_core::multicast_params::MulticastParams,
    ) -> FaceAndGroup {
        face_and_group_under(
            params,
            SessionPolicy::of_original(wz_session_core::policy::Original::ZenohC),
            crate::drive::GroupDeclarations::None,
        )
        .await
    }

    /// [`face_and_group`] of a node under `policy`, whose group is told and asked as
    /// `declarations` says.
    #[cfg(feature = "multicast-transport")]
    pub(super) async fn face_and_group_under(
        params: &wz_session_core::multicast_params::MulticastParams,
        policy: SessionPolicy,
        declarations: crate::drive::GroupDeclarations,
    ) -> FaceAndGroup {
        use wz_runtime_tokio::multicast_glue::{McastGroupMembership, MulticastTxTap};
        let face = establish_capability_pair_between(0x05, 0x06, false, false, |_| {}).await;
        let shared = SharedSession::new(TokioTime::new(), [0x11; 16].into(), policy)
            .expect("test host entropy");
        assert!(shared.face_up(LISTENER_FACE_STRIDE + 1, &face.resp_actions, false));
        let (producer, tap) = MulticastTxTap::attach(params);
        let membership = McastGroupMembership::new();
        let group = shared.new_mcast_face_session(producer.clone(), &membership, false);
        let revised = Arc::new(Notify::new());
        #[cfg(feature = "resource-snapshot")]
        let messages = Arc::new(wz_session_core::interval_meter::BuildIntervalMeter::new());
        shared.mcast_face_up(
            LISTENER_FACE_STRIDE + 2,
            McastFaceParts {
                session: &group,
                revised: &revised,
                membership: &membership,
                producer: &producer,
                endpoint: "udp/224.0.0.224:7447",
                is_shm: false,
                declarations,
                slot: wz_session_core::link_restriction::LinkSlot::group(0),
                #[cfg(feature = "resource-snapshot")]
                messages: &messages,
            },
        );
        FaceAndGroup {
            shared,
            face,
            tap,
            _group: group,
            _membership: membership,
            _revised: revised,
            #[cfg(feature = "resource-snapshot")]
            _messages: messages,
        }
    }

    /// A publish that reaches all of its links or none, on a group whose lane is held full, is
    /// sent to no face and to no group: the group is asked for room in the same first phase as
    /// the face, and its lack of room ends the publish before anything is sent. Once the lane is
    /// let go the same publish reaches both. Turned red by a first phase that asks only the faces,
    /// which sends the face its frame and then offers the group one it has no room for.
    #[cfg(feature = "multicast-transport")]
    #[tokio::test]
    async fn an_atomic_publish_that_cannot_reserve_on_a_group_sends_to_no_face_and_no_group() {
        let mut up = face_and_group(&prompt_group(2_048)).await;
        let stated = PublishOptions::put().with_atomic_tx();
        assert_eq!(
            pushes_on(&mut up.tap),
            (0, 0),
            "the group came up told of nothing"
        );

        let full = up.tap.hold_full(Priority::DEFAULT);
        let before = up.face.resp_driver.snapshot().sends.len();
        assert_eq!(
            up.shared.publish_all("wz/atomic/group", b"x", &stated),
            Ok(0)
        );
        assert_eq!(
            pushes_since(&up.face, before),
            0,
            "the face was sent nothing"
        );
        drop(full);
        assert_eq!(pushes_on(&mut up.tap).0, 0, "and the group nothing");

        let before = up.face.resp_driver.snapshot().sends.len();
        assert_eq!(
            up.shared.publish_all("wz/atomic/group", b"x", &stated),
            Ok(0)
        );
        assert_eq!(
            pushes_since(&up.face, before),
            1,
            "with room, the face is sent it"
        );
        assert_eq!(pushes_on(&mut up.tap).0, 1, "and the group is sent it");
    }

    /// A publish that reaches all of its links or none, whose payload is a fragment chain on the
    /// group, reserves the room of the whole chain on the group along with the face's, and sends
    /// each of them the whole publish: the face its frame, the group every fragment of the chain,
    /// which joins into the one Put. A publish limited to the face's link reaches no group, as a
    /// limited publish never does. Turned red by a group reservation of one datagram for a chain,
    /// whose later fragments then ask a lane the publish holds no room on.
    #[cfg(feature = "multicast-transport")]
    #[tokio::test]
    async fn an_atomic_publish_that_reserves_everywhere_sends_the_whole_chain_to_each() {
        let mut up = face_and_group(&prompt_group(128)).await;
        let stated = PublishOptions::put().with_atomic_tx();
        let payload = vec![0x5a_u8; 400];
        assert_eq!(pushes_on(&mut up.tap), (0, 0));

        let before = up.face.resp_driver.snapshot().sends.len();
        assert_eq!(
            up.shared.publish_all("wz/atomic/chain", &payload, &stated),
            Ok(0)
        );
        assert_eq!(
            pushes_since(&up.face, before),
            1,
            "the face is sent the Put"
        );
        let (pushes, datagrams) = pushes_on(&mut up.tap);
        assert!(
            datagrams >= 2,
            "400 bytes at a batch of 128 is a chain: {datagrams}"
        );
        assert_eq!(
            pushes, 1,
            "every fragment reached the group, and they join into the Put"
        );

        let only_face = LinkRestriction::only([listener_slot(1)]).expect("one slot");
        let before = up.face.resp_driver.snapshot().sends.len();
        up.shared
            .publish_all(
                "wz/atomic/chain",
                &payload,
                &stated.clone().with_links(only_face),
            )
            .expect("an atomic put limited to the face's link");
        assert_eq!(pushes_since(&up.face, before), 1);
        assert_eq!(
            pushes_on(&mut up.tap),
            (0, 0),
            "a publish limited to the face's link reaches no group"
        );
    }

    /// A publish limited to the group's slot is sent to the group and not to the face, one limited
    /// to the face's slot to the face and not to the group, and one of both slots to both: a group
    /// is a link of the session's set like a face. Red when the fan-out skips every group for a
    /// limited publish, or when it reads no group's slot.
    #[cfg(feature = "multicast-transport")]
    #[tokio::test]
    async fn a_limited_publish_reaches_the_group_its_set_names() {
        let mut up = face_and_group(&prompt_group(2_048)).await;
        let group_slot = wz_session_core::link_restriction::LinkSlot::group(0)
            .expect("a group slot")
            .get();
        assert_eq!(
            pushes_on(&mut up.tap),
            (0, 0),
            "the group came up told of nothing"
        );
        let limited = |slots: &[u8]| {
            PublishOptions::put()
                .with_links(LinkRestriction::only(slots.iter().copied()).expect("a set"))
        };
        for (slots, to_face, to_group) in [
            (&[group_slot][..], 0, 1),
            (&[listener_slot(1)][..], 1, 0),
            (&[listener_slot(1), group_slot][..], 1, 1),
        ] {
            let before = up.face.resp_driver.snapshot().sends.len();
            up.shared
                .publish_all("wz/limited/group", b"x", &limited(slots))
                .expect("a limited put");
            assert_eq!(pushes_since(&up.face, before), to_face, "face, {slots:?}");
            assert_eq!(pushes_on(&mut up.tap).0, to_group, "group, {slots:?}");
        }
    }

    /// The entities of a session, of each kind, as the group face holds or is told them.
    #[cfg(all(
        feature = "multicast-transport",
        feature = "queryable",
        feature = "liveliness"
    ))]
    fn held_on_group(shared: &SharedSession) -> (usize, usize, usize) {
        let guard = shared.lock();
        guard
            .mcast_faces
            .values()
            .fold((0, 0, 0), |(subs, qbls, live), face| {
                (
                    subs + face.subs.len(),
                    qbls + face.qbls.len(),
                    live + face.live_subs.len(),
                )
            })
    }

    /// The order of an entity of kind `kind`: a subscriber, a queryable, a liveliness token or a
    /// liveliness subscriber, each with a callback that does nothing.
    #[cfg(all(
        feature = "multicast-transport",
        feature = "queryable",
        feature = "liveliness"
    ))]
    fn order_of(kind: usize) -> wz_capi_port::EntityOrder {
        use wz_capi_port::{EntityOrder, LivelinessSink, QueryableSink, SubscriberSink};
        match kind {
            0 => EntityOrder::subscriber(
                Locality::Any,
                SubscriberSink::shared(|_sample: &SampleRef<'_>| {}),
            ),
            1 => EntityOrder::queryable(
                Locality::Any,
                false,
                false,
                QueryableSink::shared(|_, _, _queryable| {}),
            ),
            2 => EntityOrder::token(),
            _ => EntityOrder::liveliness_subscriber(
                false,
                LivelinessSink::shared(|_sample: LivelinessSample<'_>| {}),
            ),
        }
    }

    /// An entity of each kind limited to some links is put on the group (held by the group's
    /// face, or announced on it for a token) when its set names the group's slot, and not when
    /// its set names the face's alone. Red when one of the declaring paths skips every group for
    /// a limited entity, or reads no group's slot.
    #[cfg(all(
        feature = "multicast-transport",
        feature = "queryable",
        feature = "liveliness"
    ))]
    #[tokio::test]
    async fn a_limited_entity_of_each_kind_is_put_on_the_group_its_set_names() {
        use wz_capi_port::SessionApi;
        let mut up = face_and_group_under(
            &prompt_group(2_048),
            wz_session_core::policy::SessionPolicy::of_original(
                wz_session_core::policy::Original::ZenohC,
            ),
            crate::drive::GroupDeclarations::Entities,
        )
        .await;
        let group = wz_session_core::link_restriction::LinkSlot::group(0)
            .expect("a group slot")
            .get();
        let face_only = LinkRestriction::only([listener_slot(1)]).expect("one slot");
        let with_group = LinkRestriction::only([listener_slot(1), group]).expect("two slots");
        for kind in 0..4usize {
            for (links, on_group) in [(face_only, false), (with_group, true)] {
                let _ = declarations_on(&mut up.tap);
                let before = held_on_group(&up.shared);
                up.shared
                    .declare_entity_on_link_set(
                        &format!("wz/kinds/{kind}/{on_group}"),
                        WireKey::literal(),
                        links,
                        None,
                        order_of(kind),
                    )
                    .expect("declared");
                let after = held_on_group(&up.shared);
                let held = match kind {
                    0 => after.0 - before.0,
                    1 => after.1 - before.1,
                    2 => declarations_on(&mut up.tap),
                    _ => after.2 - before.2,
                };
                assert_eq!(
                    held,
                    usize::from(on_group),
                    "kind {kind}, on the group: {on_group}"
                );
            }
        }
    }

    /// A group that comes up is given the entities whose set names its slot, and every entity
    /// that states no set, and not one limited to the face's link. Red when the replay of a group
    /// coming up keeps every limited entity off it, or puts each on it.
    #[cfg(all(
        feature = "multicast-transport",
        feature = "queryable",
        feature = "liveliness"
    ))]
    #[tokio::test]
    async fn a_group_that_comes_up_is_given_the_entities_its_slot_is_named_by() {
        use wz_capi_port::SessionApi;
        use wz_runtime_tokio::multicast_glue::{McastGroupMembership, MulticastTxTap};
        let face = establish_capability_pair_between(0x05, 0x06, false, false, |_| {}).await;
        let shared = SharedSession::new(
            TokioTime::new(),
            [0x11; 16].into(),
            SessionPolicy::defaults(),
        )
        .expect("test host entropy");
        assert!(shared.face_up(LISTENER_FACE_STRIDE + 1, &face.resp_actions, false));
        let group = wz_session_core::link_restriction::LinkSlot::group(0)
            .expect("a group slot")
            .get();
        let sets = [
            LinkRestriction::Any,
            LinkRestriction::only([listener_slot(1)]).expect("one slot"),
            LinkRestriction::only([group]).expect("one slot"),
        ];
        for kind in [0usize, 1, 3] {
            for (at, links) in sets.iter().enumerate() {
                shared
                    .declare_entity_on_link_set(
                        &format!("wz/replay/{kind}/{at}"),
                        WireKey::literal(),
                        *links,
                        None,
                        order_of(kind),
                    )
                    .expect("declared");
            }
        }
        assert_eq!(held_on_group(&shared), (0, 0, 0), "no group yet");
        let params = prompt_group(2_048);
        let (producer, _tap) = MulticastTxTap::attach(&params);
        let membership = McastGroupMembership::new();
        let session = shared.new_mcast_face_session(producer.clone(), &membership, false);
        let revised = Arc::new(Notify::new());
        #[cfg(feature = "resource-snapshot")]
        let messages = Arc::new(wz_session_core::interval_meter::BuildIntervalMeter::new());
        shared.mcast_face_up(
            LISTENER_FACE_STRIDE + 2,
            McastFaceParts {
                session: &session,
                revised: &revised,
                membership: &membership,
                producer: &producer,
                endpoint: "udp/224.0.0.224:7447",
                is_shm: false,
                declarations: crate::drive::GroupDeclarations::None,
                slot: wz_session_core::link_restriction::LinkSlot::group(0),
                #[cfg(feature = "resource-snapshot")]
                messages: &messages,
            },
        );
        assert_eq!(
            held_on_group(&shared),
            (2, 2, 2),
            "of each kind, the one with no set and the one naming the group"
        );
    }

    /// A get limited to some links is asked on the group when its set names the group's slot, and
    /// not when it names the face's alone. Red when the fan of a get skips every group for a
    /// limited get, or reads no group's slot.
    #[cfg(feature = "multicast-transport")]
    #[tokio::test]
    async fn a_limited_get_is_asked_on_the_group_its_set_names() {
        let up = face_and_group_under(
            &prompt_group(2_048),
            wz_session_core::policy::SessionPolicy::of_original(
                wz_session_core::policy::Original::ZenohC,
            ),
            crate::drive::GroupDeclarations::Entities,
        )
        .await;
        let group = wz_session_core::link_restriction::LinkSlot::group(0)
            .expect("a group slot")
            .get();
        let legs = |links: LinkRestriction| {
            let (mut faces, mut groups) = (0, 0);
            let reach = QueryReach {
                links,
                target_peer: None,
                matching: None,
            };
            up.shared.fan_query(Locality::Remote, reach, None, |leg| {
                match leg {
                    QueryLeg::Face(_) => faces += 1,
                    QueryLeg::Group(_) => groups += 1,
                    _ => {}
                }
                None
            });
            (faces, groups)
        };
        assert_eq!(legs(LinkRestriction::Any), (1, 1), "no set: both");
        assert_eq!(
            legs(LinkRestriction::only([listener_slot(1)]).expect("one slot")),
            (1, 0),
            "the face's slot alone"
        );
        assert_eq!(
            legs(LinkRestriction::only([group]).expect("one slot")),
            (0, 1),
            "the group's slot alone"
        );
    }
}

/// The ids a face holds C liveliness entities under.
#[cfg(all(test, feature = "liveliness"))]
mod token_id_tests {
    use super::*;
    use wz_runtime_tokio_test_support::establish_capability_pair_between;

    /// A face holds each token under the id the session issued it, the id the C ABI was handed,
    /// whether the token was declared before the face came up (its replay) or after (the walk
    /// over the faces). The session's first id goes to a subscriber, so a face that numbered its
    /// tokens on its own would hold the first under `1`. Red when the walk or the plane registers
    /// the entry's row (`register_token_row`) under an id other than the one the session issued.
    #[tokio::test]
    async fn a_face_holds_a_token_under_the_id_the_session_issued() {
        let pair = establish_capability_pair_between(0x07, 0x08, false, false, |_| {}).await;
        let shared = SharedSession::new(
            TokioTime::new(),
            [0x11; 16].into(),
            SessionPolicy::of_original(wz_session_core::policy::Original::ZenohC),
        )
        .expect("test host entropy");
        let sink: SubscriberSink = Arc::new(|| Box::new(|_sample: &SampleRef<'_>| {}));
        shared
            .port_subscriber("wz/token/first".to_owned(), Locality::Any, sink)
            .expect("the id space has room");
        let replayed = shared
            .port_token("wz/token/replayed", LinkRestriction::Any)
            .expect("the id space has room");
        assert!(shared.face_up(LISTENER_FACE_STRIDE + 1, &pair.resp_actions, false));
        let walked = shared
            .port_token("wz/token/walked", LinkRestriction::Any)
            .expect("the id space has room");
        assert!(
            replayed != 1 && walked != 1,
            "the subscriber took the session's first id"
        );
        let session = shared
            .face_sessions()
            .pop()
            .expect("the face has a session");
        let held = |id: TokenId| {
            session.observer().guard().read_app(|app_half| {
                app_half
                    .local_tokens
                    .keyexpr_for(u64::from(id))
                    .map(str::to_owned)
            })
        };
        assert_eq!(held(replayed).as_deref(), Some("wz/token/replayed"));
        assert_eq!(held(walked).as_deref(), Some("wz/token/walked"));
        assert_eq!(
            held(1),
            None,
            "no token is held under an id of the face's own"
        );
    }

    /// A face opened by the session states the link slot its restrictions name it by to its
    /// peer's tables, so a row is reached through the face, and told to it, as its links admit:
    /// a face the second listener accepted is listener 1's slot. Red when `face_up_announced` does not call
    /// `session.set_face_link(..)` (the face reads as unnamed).
    #[tokio::test]
    async fn a_face_states_its_link_slot_to_its_peers_tables() {
        let pair = establish_capability_pair_between(0x07, 0x08, false, false, |_| {}).await;
        let shared = SharedSession::new(
            TokioTime::new(),
            [0x11; 16].into(),
            SessionPolicy::of_original(wz_session_core::policy::Original::ZenohC),
        )
        .expect("test host entropy");
        let id = LISTENER_FACE_STRIDE + 1;
        assert!(shared.face_up(id, &pair.resp_actions, false));
        let session = shared
            .face_sessions()
            .pop()
            .expect("the face has a session");
        let slot = link_slot_of_face(id);
        assert_eq!(slot, LinkSlot::listener(1));
        let (heard, asked) = session
            .observer()
            .guard()
            .read_parts(|_, face| (face.subscribers.face_link(), face.queries.face_link()));
        assert_eq!(heard, FaceLink::of(slot));
        assert_eq!(asked, FaceLink::of(slot));
        assert_ne!(heard, FaceLink::UNNAMED);
    }

    /// A face's link and the plane take their interest, token and entity ids from the node's one
    /// space, the one the registry numbers the C entities by, so no id one link hands out is
    /// handed out by another. Red when `face_up_announced` makes the face's session without
    /// `actions.share_node_ids(..)`, or `new_with_resources` hands the plane's bundle no ids.
    #[tokio::test]
    async fn a_face_and_the_plane_number_from_the_node_space() {
        let pair = establish_capability_pair_between(0x0b, 0x0c, false, false, |_| {}).await;
        let shared = SharedSession::new(
            TokioTime::new(),
            [0x11; 16].into(),
            SessionPolicy::of_original(wz_session_core::policy::Original::ZenohC),
        )
        .expect("test host entropy");
        assert!(shared.face_up(LISTENER_FACE_STRIDE + 1, &pair.resp_actions, false));
        let first = shared.next_entity_id().expect("the id space has room");
        assert_eq!(
            pair.resp_actions.alloc_next_interest_id(),
            first.checked_add(1),
            "the face's link asks under the node's next id"
        );
        assert_eq!(
            shared.local_session().actions().alloc_next_token_id(),
            first.checked_add(2),
            "the plane's link declares under the node's next id"
        );
        assert_eq!(shared.next_entity_id(), first.checked_add(3));
    }

    /// A face holds a C liveliness subscription under the id the session issued it, whether the
    /// subscription was declared before the face came up (its replay) or after (the walk), and
    /// not under an interest id of the face's own. Red when the entry's row
    /// (`register_liveliness_subscriber_row`) is registered under an id other than the issued one.
    #[tokio::test]
    async fn a_face_holds_a_liveliness_subscription_under_the_id_the_session_issued() {
        let pair = establish_capability_pair_between(0x09, 0x0a, false, false, |_| {}).await;
        let shared = SharedSession::new(
            TokioTime::new(),
            [0x11; 16].into(),
            SessionPolicy::of_original(wz_session_core::policy::Original::ZenohC),
        )
        .expect("test host entropy");
        let replayed = shared
            .port_liveliness_subscriber("wz/live/replayed/**", false, LinkRestriction::Any, |_| {})
            .expect("the id space has room");
        assert!(shared.face_up(LISTENER_FACE_STRIDE + 1, &pair.resp_actions, false));
        let walked = shared
            .port_liveliness_subscriber("wz/live/walked/**", false, LinkRestriction::Any, |_| {})
            .expect("the id space has room");
        let session = shared
            .face_sessions()
            .pop()
            .expect("the face has a session");
        let pattern = |id: SubId| {
            session.observer().guard().read_app(|app_half| {
                app_half
                    .liveliness_subscribers
                    .keyexpr(u64::from(id))
                    .map(str::to_owned)
            })
        };
        assert_eq!(pattern(replayed).as_deref(), Some("wz/live/replayed/**"));
        assert_eq!(pattern(walked).as_deref(), Some("wz/live/walked/**"));
    }
}

/// The node's application half.
#[cfg(test)]
mod plane_half_tests {
    use super::*;

    /// The plane is opened over the node's one application half, so what the program declares is
    /// registered there and the plane's fires are staged on the half's queue. Red when
    /// `new_with_resources` makes the plane's session without `.over_shared_half(&half)`.
    #[tokio::test]
    async fn the_plane_is_opened_over_the_nodes_application_half() {
        let shared = SharedSession::new(
            TokioTime::new(),
            [0x11; 16].into(),
            SessionPolicy::of_original(wz_session_core::policy::Original::ZenohC),
        )
        .expect("test host entropy");
        assert!(shared.local_session().shares_application_half());
    }

    /// A C subscription is one row of the plane's half, the registry entry's, and its
    /// undeclaration takes it out. Red when a face or the plane registers a row of its own beside
    /// the entry's (two rows), or when `retract_subscriber` leaves the entry's row in.
    #[tokio::test]
    async fn a_subscription_is_one_row_of_the_planes_half() {
        let shared = SharedSession::new(
            TokioTime::new(),
            [0x11; 16].into(),
            SessionPolicy::of_original(wz_session_core::policy::Original::ZenohC),
        )
        .expect("test host entropy");
        let rows = || {
            shared
                .local_session()
                .observer()
                .guard()
                .read_app(|app_half| app_half.subscribers.len())
        };
        let before = rows();
        let sink: SubscriberSink = Arc::new(|| Box::new(|_sample: &SampleRef<'_>| {}));
        let id = shared
            .port_subscriber("wz/plane/row".to_owned(), Locality::Any, sink)
            .expect("the id space has room");
        assert_eq!(rows(), before + 1, "one row for the one subscription");
        shared.port_retract(id);
        assert_eq!(rows(), before, "the undeclaration took the entry's row out");
    }

    /// A face is opened over the node's half: a subscription declared before the face came up
    /// and one declared after are each one row there, the entry's, which the face reaches. Red
    /// when `face_up_announced` opens the face over a half of its own
    /// (`ApplicationLayerObserver::new()` in place of `sharing(self.half.lock(), ..)`), where the
    /// face would reach no row, or when a face registers a row beside the entry's.
    #[tokio::test]
    async fn a_face_reaches_the_entries_rows_in_the_nodes_half() {
        let pair = wz_runtime_tokio_test_support::establish_capability_pair_between(
            0x0d,
            0x0e,
            false,
            false,
            |_| {},
        )
        .await;
        let shared = SharedSession::new(
            TokioTime::new(),
            [0x11; 16].into(),
            SessionPolicy::of_original(wz_session_core::policy::Original::ZenohC),
        )
        .expect("test host entropy");
        let rows = |session: &TokioSession| {
            session
                .observer()
                .guard()
                .read_app(|app_half| app_half.subscribers.len())
        };
        let before = rows(shared.local_session());
        let sink: SubscriberSink = Arc::new(|| Box::new(|_sample: &SampleRef<'_>| {}));
        shared
            .port_subscriber(
                "wz/flip/replayed".to_owned(),
                Locality::Any,
                Arc::clone(&sink),
            )
            .expect("the id space has room");
        assert!(shared.face_up(LISTENER_FACE_STRIDE + 1, &pair.resp_actions, false));
        shared
            .port_subscriber("wz/flip/walked".to_owned(), Locality::Any, sink)
            .expect("the id space has room");
        let face = shared
            .face_sessions()
            .pop()
            .expect("the face has a session");
        assert!(face.shares_application_half());
        assert_eq!(
            rows(shared.local_session()),
            before + 2,
            "one row for each subscription"
        );
        assert_eq!(
            rows(&face),
            before + 2,
            "the face reaches the same rows, and holds none of its own"
        );
    }

    /// A C queryable is one row of the plane's half, as a subscription is. Red when a face or
    /// the plane registers a row of its own beside the entry's, or when `undeclare_queryable`
    /// leaves the entry's row in.
    #[cfg(feature = "queryable")]
    #[tokio::test]
    async fn a_queryable_is_one_row_of_the_planes_half() {
        let shared = SharedSession::new(
            TokioTime::new(),
            [0x11; 16].into(),
            SessionPolicy::of_original(wz_session_core::policy::Original::ZenohC),
        )
        .expect("test host entropy");
        let rows = || {
            shared
                .local_session()
                .observer()
                .guard()
                .read_app(|app_half| app_half.queryables.len())
        };
        let before = rows();
        let id = wz_capi_port::SessionApi::declare_entity_on_wire(
            &shared,
            "wz/plane/qbl",
            WireKey::literal(),
            None,
            wz_capi_port::EntityOrder::queryable(
                Locality::Any,
                false,
                false,
                wz_capi_port::QueryableSink::shared(|_, _, _queryable| {}),
            ),
        )
        .expect("the id space has room")
        .id;
        assert_eq!(rows(), before + 1, "one row for the one queryable");
        wz_capi_port::SessionApi::undeclare_entity(&shared, id);
        assert_eq!(rows(), before, "the undeclaration took the entry's row out");
    }

    /// A C liveliness token is one row of the plane's half, as a subscription is. Red when a face
    /// or the plane registers a row of its own beside the entry's, or when
    /// `undeclare_liveliness_token` leaves the entry's row in.
    #[cfg(feature = "liveliness")]
    #[tokio::test]
    async fn a_token_is_one_row_of_the_planes_half() {
        let shared = SharedSession::new(
            TokioTime::new(),
            [0x11; 16].into(),
            SessionPolicy::of_original(wz_session_core::policy::Original::ZenohC),
        )
        .expect("test host entropy");
        let rows = || {
            shared
                .local_session()
                .observer()
                .guard()
                .read_app(|app_half| app_half.local_tokens.len())
        };
        let before = rows();
        let id = shared
            .port_token("wz/plane/token", LinkRestriction::Any)
            .expect("the id space has room");
        assert_eq!(rows(), before + 1, "one row for the one token");
        shared.port_retract(id);
        assert_eq!(rows(), before, "the undeclaration took the entry's row out");
    }

    /// A C liveliness subscription is one row of the plane's half, as a subscription is. Red when
    /// a face or the plane registers a row of its own beside the entry's, or when
    /// `retract_subscriber` leaves the entry's row in.
    #[cfg(feature = "liveliness")]
    #[tokio::test]
    async fn a_liveliness_subscription_is_one_row_of_the_planes_half() {
        let shared = SharedSession::new(
            TokioTime::new(),
            [0x11; 16].into(),
            SessionPolicy::of_original(wz_session_core::policy::Original::ZenohC),
        )
        .expect("test host entropy");
        let rows = || {
            shared
                .local_session()
                .observer()
                .guard()
                .read_app(|app_half| app_half.liveliness_subscribers.slot_count())
        };
        let before = rows();
        let id = shared
            .port_liveliness_subscriber("wz/plane/live", false, LinkRestriction::Any, |_| {})
            .expect("the id space has room");
        assert_eq!(
            rows(),
            before + 1,
            "one row for the one liveliness subscription"
        );
        shared.port_retract(id);
        assert_eq!(rows(), before, "the undeclaration took the entry's row out");
    }
}

/// What a face holds of a C matching listener.
#[cfg(test)]
mod face_match_tests {
    use super::*;
    use wz_runtime_tokio_test_support::establish_capability_pair_between;

    /// A C matching listener is one watch in the node's half, which a face reads whether the
    /// listener was declared before the face came up (its replay asks the peer) or after (the walk
    /// over the faces), for as long as the listener is declared. Red when the undeclaration leaves
    /// the entry's row in place (`MatchingListenerRow`'s drop not run), or when a face registers a
    /// watch of its own beside the row (four, then three).
    #[tokio::test]
    async fn a_face_holds_a_matching_watch_until_the_listener_is_undeclared() {
        let pair = establish_capability_pair_between(0x0b, 0x0c, false, false, |_| {}).await;
        let shared = SharedSession::new(
            TokioTime::new(),
            [0x11; 16].into(),
            SessionPolicy::of_original(wz_session_core::policy::Original::ZenohC),
        )
        .expect("test host entropy");
        let replayed = shared.declare_matching_listener(
            "wz/match/replayed".to_owned(),
            MatchingSink::shared(|_| {}),
        );
        assert!(shared.face_up(LISTENER_FACE_STRIDE + 1, &pair.resp_actions, false));
        let walked = shared
            .declare_matching_listener("wz/match/walked".to_owned(), MatchingSink::shared(|_| {}));
        let session = shared
            .face_sessions()
            .pop()
            .expect("the face has a session");
        let watches = || {
            session
                .observer()
                .guard()
                .read_app(|app_half| app_half.remote_subscribers.matching_listener_len())
        };
        assert_eq!(watches(), 2, "one watch for each listener");
        shared.undeclare_matching_listener(walked);
        assert_eq!(watches(), 1, "the walked listener's watch is out");
        shared.undeclare_matching_listener(replayed);
        assert_eq!(watches(), 0, "and the replayed one's");
    }

    /// A face that goes down takes its peer's vote out of the listener's one watch in the node's
    /// half, and only its own: with two faces whose peers both subscribe, the first face going
    /// leaves the listener matching and the second going tells it `false`. Red when `face_down`
    /// flushes the face's tokens alone (`flush_on_link_loss` back to the liveliness flush): what
    /// the lost peers declared keeps its votes and the listener is never told `false`.
    #[tokio::test]
    async fn a_face_going_down_withdraws_its_peers_vote_alone() {
        use wz_runtime_tokio_test_support::{
            establish_pair_with_responder_engine, peer_declares_subscriber,
        };
        let shared = SharedSession::new(
            TokioTime::new(),
            [0x11; 16].into(),
            SessionPolicy::of_original(wz_session_core::policy::Original::ZenohC),
        )
        .expect("test host entropy");
        let observed = Arc::new(StdMutex::new(Vec::new()));
        let log = Arc::clone(&observed);
        shared.declare_matching_listener(
            "wz/match/down".to_owned(),
            MatchingSink::shared(move |now| log.lock().unwrap().push(now)),
        );
        let told = || observed.lock().unwrap().clone();
        let mut links = Vec::new();
        for (face, init, resp) in [
            (LISTENER_FACE_STRIDE + 1, 0x21, 0x22),
            (LISTENER_FACE_STRIDE + 2, 0x23, 0x24),
        ] {
            let (pair, mut engine) = establish_pair_with_responder_engine(init, resp).await;
            assert!(shared.face_up(face, &pair.resp_actions, false));
            peer_declares_subscriber(&pair, &mut engine, 1, "wz/match/down", &mut |event| {
                shared.dispatch(face, event)
            })
            .await;
            links.push((face, pair, engine));
        }
        assert_eq!(
            told(),
            [true],
            "the first peer's subscriber matches, and the second's is not a second `true`"
        );
        shared.face_down(links[0].0);
        assert_eq!(told(), [true], "the other face's peer still subscribes");
        shared.face_down(links[1].0);
        assert_eq!(
            told(),
            [true, false],
            "the last subscribing peer's face went down with its vote"
        );
    }

    /// zenoh-pico in peer mode answers no `Interest` on a unicast link
    /// (`vendor/zenoh-pico/src/session/interest.c` @ `return _Z_RES_OK;  // Nothing to do on unicast`):
    /// it pushes what it declared as it accepts the link instead, each declaration stamped with
    /// interest id 0 and the push closed by the `DeclareFinal` of that id
    /// (`_z_interest_push_declarations_to_peer`). A C matching listener counts what a face's peer
    /// declared whether the listener was declared before the declaration arrived or after it, and
    /// whether the declaration came as that push or on its own. Red when the face's peer casts no
    /// vote on a watch registered after its declarations (`announce_matching_row` asking without
    /// counting what the link holds): the two `after` cells are told nothing.
    #[tokio::test]
    async fn a_listener_counts_the_subscribers_a_pico_peer_pushes_on_accept() {
        use wz_runtime_tokio_test_support::{establish_pair_with_responder_engine, hand_responder};
        use wz_session_core::network_message::NetworkMessage;
        use wz_session_core_test_support as fx;
        let mut verdicts = Vec::new();
        for (listener_first, stamped) in
            [(false, true), (true, true), (false, false), (true, false)]
        {
            let shared = SharedSession::new(
                TokioTime::new(),
                [0x11; 16].into(),
                SessionPolicy::defaults(),
            )
            .expect("test host entropy");
            let observed = Arc::new(StdMutex::new(Vec::new()));
            let declare_listener = || {
                let log = Arc::clone(&observed);
                shared.declare_matching_listener(
                    "demo/example/leg5".to_owned(),
                    MatchingSink::shared(move |now| log.lock().unwrap().push(now)),
                )
            };
            let face = LISTENER_FACE_STRIDE + 1;
            let (pair, mut engine) = establish_pair_with_responder_engine(0x31, 0x32).await;
            assert!(shared.face_up(face, &pair.resp_actions, false));
            if listener_first {
                declare_listener();
            }
            hand_responder(
                &pair,
                &mut engine,
                |peer| {
                    if !stamped {
                        peer.with_outbound_key(0, Some("demo/example/**"), |key| {
                            peer.send_declare_subscriber(1, key)
                        })
                        .expect("the peer declares its subscriber");
                        return;
                    }
                    let pushed = [
                        fx::stamped(fx::answering(
                            fx::declare(fx::decl_subscriber(1, 0, Some("demo/example/**"))),
                            0,
                        )),
                        fx::stamped(fx::answering(fx::declare(fx::decl_final()), 0)),
                    ];
                    for declare in pushed {
                        peer.send_network_message(
                            NetworkMessage::Declare(Box::new(declare)),
                            true,
                            false,
                        )
                        .expect("the peer pushes its declaration");
                    }
                },
                &mut |event| shared.dispatch(face, event),
            )
            .await;
            if !listener_first {
                declare_listener();
            }
            verdicts.push((listener_first, stamped, observed.lock().unwrap().clone()));
        }
        assert!(
            verdicts.iter().all(|(_, _, told)| told == &[true]),
            "{verdicts:?}"
        );
    }
}

#[cfg(test)]
mod write_filter_scope_tests {
    use super::*;
    use wz_runtime_tokio_test_support::{
        establish_pair_through_with, establish_pair_with_responder_engine,
        peer_declares_subscriber, EstablishedPair,
    };
    use wz_session_core::inbound::InboundFrame;
    use wz_session_core::network_message::{parse_frame_payload, NetworkMessage};
    use wz_session_core::policy::{PeerAsksPeersEntities, PeerEndsAsksOnPeers};

    /// The key every write of these tests is on.
    const KEY: &str = "wz/scope/put";
    /// The face of listener 0 (listener 0's slot), whose peer declares nothing.
    const NEAR: u64 = 1;
    /// The face of listener 1 (listener 1's slot), whose peer subscribes to [`KEY`] where a test says so.
    const FAR: u64 = LISTENER_FACE_STRIDE + 1;

    /// A node under `scope`. The test build keeps every value of a policy in its domain
    /// (`policy-selection` reaches the session core through the runtime), so a value it leaves out
    /// is a broken test build and fails here rather than passing unrun.
    fn node_under(scope: WriteFilterScope) -> SharedSession {
        let mut policy = SessionPolicy::of_original(wz_session_core::policy::Original::ZenohC);
        policy
            .select_write_filter_scope(scope)
            .expect("the test build keeps every value of write-filter-scope in its domain");
        SharedSession::new(TokioTime::new(), [0x11; 16].into(), policy).expect("test host entropy")
    }

    /// How many sends the face has made: what a count since a moment starts from.
    fn sends(pair: &EstablishedPair) -> usize {
        pair.resp_driver.snapshot().sends.len()
    }

    /// The Puts and the Interests the face was sent since its `before`-th send.
    fn puts_and_interests_since(pair: &EstablishedPair, before: usize) -> (usize, usize) {
        let (mut puts, mut interests) = (0, 0);
        for (bytes, _) in pair.resp_driver.snapshot().sends.iter().skip(before) {
            let Ok(InboundFrame::Frame { payload, .. }) = pair.init_actions.handle_inbound(bytes)
            else {
                continue;
            };
            for message in parse_frame_payload(&payload).expect("the frame decodes") {
                match message {
                    NetworkMessage::Push(_) => puts += 1,
                    NetworkMessage::Interest(_) => interests += 1,
                    _ => {}
                }
            }
        }
        (puts, interests)
    }

    /// A node under `scope` with two faces, the far one's peer subscribed to [`KEY`] and the near
    /// one's declaring nothing, and a publisher's write filter on the key.
    async fn far_peer_subscribes(
        scope: WriteFilterScope,
    ) -> (SharedSession, EstablishedPair, EstablishedPair, FilterId) {
        let shared = node_under(scope);
        let (near, _) = establish_pair_with_responder_engine(0x31, 0x32).await;
        let (far, mut far_engine) = establish_pair_with_responder_engine(0x33, 0x34).await;
        assert!(shared.face_up(NEAR, &near.resp_actions, false));
        assert!(shared.face_up(FAR, &far.resp_actions, false));
        peer_declares_subscriber(&far, &mut far_engine, 1, KEY, &mut |event| {
            shared.dispatch(FAR, event)
        })
        .await;
        let filter = shared
            .declare_write_filter(
                FilterPlane::Subscribers,
                KEY.to_owned(),
                &WireKey::literal(),
                None,
                Locality::Remote,
            )
            .expect("a session with ids left declares")
            .id;
        assert!(
            !shared.write_filter_active(filter),
            "{scope:?}: the far peer's subscriber opens the filter"
        );
        (shared, near, far, filter)
    }

    /// A write filter of an entity that sends to its own session alone is opened by no peer's
    /// subscriber, and a matching listener on it is one of the session's own alone
    /// ([`filter_counts`], whatever the session delivers to them). The CONTROL is the filter for
    /// the peers on the same key, which the far peer's subscriber opened. Turned red by an answer
    /// that reads the faces whatever the filter counts (`write_filter_active`).
    #[tokio::test]
    async fn a_filter_for_the_sessions_own_alone_is_opened_by_no_peers_subscriber() {
        let (shared, _near, _far, for_peers) = far_peer_subscribes(WriteFilterScope::Session).await;
        let own = shared
            .declare_write_filter(
                FilterPlane::Subscribers,
                KEY.to_owned(),
                &WireKey::literal(),
                None,
                Locality::SessionLocal,
            )
            .expect("a session with ids left declares")
            .id;
        assert!(
            !shared.write_filter_active(for_peers),
            "CONTROL: the far peer's subscriber stands"
        );
        assert!(
            shared.write_filter_active(own),
            "no peer's subscriber opens it"
        );
        let counted = |id| shared.write_filter_facts(id).map(|(_, _, counted)| counted);
        assert_eq!(counted(own), Some(Locality::SessionLocal));
        assert_eq!(counted(for_peers), Some(Locality::Remote));
        assert_eq!(filter_counts(true, true), Locality::Any);
        assert_eq!(filter_counts(false, true), Locality::Remote);
        assert_eq!(filter_counts(true, false), Locality::SessionLocal);
        assert_eq!(filter_counts(false, false), Locality::SessionLocal);
    }

    /// Under `link` a put is written to the one of two faces whose peer subscribed to its key and
    /// not to the other, whose peer declared nothing; under `session`, the CONTROL, the filter's
    /// one answer for the session writes it to both. Turned red by a write through the filter
    /// that leaves out no face (`publish_through_filter` handing the fan-out no match).
    #[tokio::test]
    async fn under_link_a_put_reaches_only_the_face_whose_peer_subscribed() {
        for (scope, expected) in [
            (WriteFilterScope::Link, (0, 1)),
            (WriteFilterScope::Session, (1, 1)),
        ] {
            let (shared, near, far, filter) = far_peer_subscribes(scope).await;
            let before = (sends(&near), sends(&far));
            let put = shared.publish_through_filter(filter, b"x", &PublishOptions::put());
            assert!(
                matches!(put, FilteredPut::Sent(Ok(_))),
                "{scope:?}: the filter lets the put through"
            );
            assert_eq!(
                (
                    puts_and_interests_since(&near, before.0).0,
                    puts_and_interests_since(&far, before.1).0
                ),
                expected,
                "{scope:?}: (near, far) puts"
            );
        }
    }

    /// A filter's answer link by link names the far face's slot as the one whose peer
    /// subscribed, under every scope, and as routed what a put reaches: under `link` that face
    /// alone, under `session` both faces (the two listeners' slots), and under `session` with the
    /// publisher's set naming listener 0's slot that face alone. Turned red by an answer that reads the
    /// scope into `matching`, leaves the scope or the set out of `routed`
    /// (`SharedSession::write_filter_links`), or numbers a face by another slot than a set names
    /// it by (`link_slot_of_face`).
    #[tokio::test]
    async fn a_filters_answer_by_link_names_the_far_face_and_what_a_put_reaches() {
        for (scope, set, routed) in [
            (WriteFilterScope::Link, None, 1u64 << listener_slot(1)),
            (
                WriteFilterScope::Session,
                None,
                (1 << listener_slot(0)) | (1 << listener_slot(1)),
            ),
            (
                WriteFilterScope::Session,
                Some(listener_slot(0)),
                1 << listener_slot(0),
            ),
        ] {
            let (shared, _near, _far, filter) = far_peer_subscribes(scope).await;
            if let Some(slot) = set {
                let only = LinkRestriction::only([slot]).expect("one slot");
                assert!(shared.limit_write_filter_links(filter, only));
            }
            let links = shared
                .write_filter_links(filter)
                .expect("the session holds the filter");
            assert_eq!(
                links.matching,
                1 << listener_slot(1),
                "{scope:?} {set:?}: the far peer"
            );
            assert_eq!(links.routed, routed, "{scope:?} {set:?}: where a put goes");
            assert!(!links.matching_unnamed && !links.routed_unnamed);
        }
        let shared = node_under(WriteFilterScope::Session);
        assert_eq!(
            shared.write_filter_links(7),
            None,
            "a filter it does not hold"
        );
    }

    /// The plain lane of a write through the filter leaves out the same face under `link` as the
    /// general publish does, and under `session`, the CONTROL, writes to both. Turned red by a
    /// plain lane that writes the faces it read before the match (`put_filtered_plain`).
    #[tokio::test]
    async fn under_link_a_plain_put_reaches_only_the_face_whose_peer_subscribed() {
        if !wz_session_core::publish_options::SENDS_PLAIN_PUTS {
            // No plain lane in this build: what the test holds here is that the build says so.
            assert!(PublishOptions::put().plain_put_params().is_none());
            return;
        }
        let params = PublishOptions::put()
            .plain_put_params()
            .expect("a build with the lane sends plain puts");
        for (scope, expected) in [
            (WriteFilterScope::Link, (0, 1)),
            (WriteFilterScope::Session, (1, 1)),
        ] {
            let (shared, near, far, filter) = far_peer_subscribes(scope).await;
            let before = (sends(&near), sends(&far));
            let put = shared.put_plain_filtered(filter, b"x", &params);
            assert!(
                matches!(put, FilteredPut::Sent(Ok(_))),
                "{scope:?}: the plain lane sends the put"
            );
            assert_eq!(
                (
                    puts_and_interests_since(&near, before.0).0,
                    puts_and_interests_since(&far, before.1).0
                ),
                expected,
                "{scope:?}: (near, far) puts"
            );
        }
    }

    /// Under `off` a write filter asks its face's peer nothing and holds no put back: a peer that
    /// declares nothing is sent the put. Under `session`, the CONTROL, the face is asked an
    /// Interest and the put is held back while nothing matches. The face's session asks the peers
    /// beside it, so its link carries what the filter asks in both. Turned red by an `off` that
    /// still asks (`declare_write_filter`) or still holds back (`write_filter_holds_back`).
    #[tokio::test]
    #[cfg_attr(
        miri,
        ignore = "debt: a key's hold keeps its declaration's count as an integer address (session_tables.rs:1687, 4027) and reads the facts past it (1442); the decl lane restores this test"
    )]
    async fn under_off_nothing_is_asked_and_a_peer_that_declares_nothing_gets_the_put() {
        for (scope, puts, interests) in [
            (WriteFilterScope::Off, 1, 0),
            (WriteFilterScope::Session, 0, 1),
        ] {
            let shared = node_under(scope);
            let pair = establish_pair_through_with(
                0x41,
                0x42,
                |params| {
                    params
                        .policy
                        .select_peer_asks_peers_entities(PeerAsksPeersEntities::WhenARouter)
                        .expect("the test build asks a peer's entities");
                    params
                        .policy
                        .select_peer_ends_asks_on_peers(PeerEndsAsksOnPeers::Always)
                        .expect("the test build ends what it asked of a peer");
                },
                |recorder| recorder,
            )
            .await;
            assert!(shared.face_up(FAR, &pair.resp_actions, false));
            let before = sends(&pair);
            let filter = shared
                .declare_write_filter(
                    FilterPlane::Subscribers,
                    KEY.to_owned(),
                    &WireKey::literal(),
                    Some(InterestAsk {
                        mapping_id: 0,
                        suffix: Some(KEY),
                        aggregate: false,
                    }),
                    Locality::Remote,
                )
                .expect("a session with ids left declares")
                .id;
            assert!(
                shared.write_filter_active(filter),
                "{scope:?}: no peer declared anything, whatever the scope"
            );
            let put = shared.publish_through_filter(filter, b"x", &PublishOptions::put());
            assert_eq!(
                matches!(put, FilteredPut::Sent(Ok(_))),
                puts == 1,
                "{scope:?}: the put is sent only where nothing holds it back"
            );
            assert_eq!(
                puts_and_interests_since(&pair, before),
                (puts, interests),
                "{scope:?}: (puts, interests) on the face"
            );
        }
    }

    /// Under `link` a group whose members declare nothing to the session is sent every put and no
    /// longer opens the face, whose peer declared nothing; under `session`, the CONTROL, the
    /// group sends the put to the face as well. Turned red by a match that leaves out a group no
    /// write filter asks (`FilterMatch::group`), or one that keeps the face.
    #[cfg(feature = "multicast-transport")]
    #[tokio::test]
    async fn under_link_a_group_that_declares_nothing_gets_the_put_and_opens_no_face() {
        use super::send_deferral_tests::{
            face_and_group_under, prompt_group, pushes_on, pushes_since,
        };
        for (scope, expected) in [
            (WriteFilterScope::Link, (0, 1)),
            (WriteFilterScope::Session, (1, 1)),
        ] {
            let mut policy = SessionPolicy::of_original(wz_session_core::policy::Original::ZenohC);
            policy
                .select_write_filter_scope(scope)
                .expect("the test build keeps every value of write-filter-scope in its domain");
            let mut up = face_and_group_under(
                &prompt_group(2_048),
                policy,
                crate::drive::GroupDeclarations::None,
            )
            .await;
            let filter = up
                .shared
                .declare_write_filter(
                    FilterPlane::Subscribers,
                    KEY.to_owned(),
                    &WireKey::literal(),
                    None,
                    Locality::Remote,
                )
                .expect("a session with ids left declares")
                .id;
            assert!(
                up.shared.write_filter_active(filter),
                "no peer declared anything"
            );
            let _ = pushes_on(&mut up.tap);
            let before = up.face.resp_driver.snapshot().sends.len();
            let put = up
                .shared
                .publish_through_filter(filter, b"x", &PublishOptions::put());
            assert!(
                matches!(put, FilteredPut::Sent(Ok(_))),
                "{scope:?}: a group that declares nothing is sent the put"
            );
            assert_eq!(
                (pushes_since(&up.face, before), pushes_on(&mut up.tap).0),
                expected,
                "{scope:?}: (face, group) puts"
            );
        }
    }

    /// A querier's get under `link` is asked of the one of two faces whose peer declared a
    /// queryable on its key; with no match, the CONTROL, of both. Turned red by a fan of the get
    /// that does not read the match (`QueryReach::matching` in `fan_query`).
    #[cfg(feature = "queryable")]
    #[tokio::test]
    async fn under_link_a_queriers_get_is_asked_only_of_the_face_whose_peer_answers() {
        use wz_runtime_tokio_test_support::hand_responder;
        let shared = node_under(WriteFilterScope::Link);
        let (near, _) = establish_pair_with_responder_engine(0x51, 0x52).await;
        let (far, mut far_engine) = establish_pair_with_responder_engine(0x53, 0x54).await;
        assert!(shared.face_up(NEAR, &near.resp_actions, false));
        assert!(shared.face_up(FAR, &far.resp_actions, false));
        hand_responder(
            &far,
            &mut far_engine,
            |peer| {
                peer.with_outbound_key(0, Some(KEY), |key| {
                    peer.send_declare_queryable(1, key, true)
                })
                .expect("the peer declares its queryable");
            },
            &mut |event| shared.dispatch(FAR, event),
        )
        .await;
        let face_legs = |matching: Option<FilterMatch<'_>>| {
            let mut faces = 0;
            let reach = QueryReach {
                matching,
                ..QueryReach::default()
            };
            shared.fan_query(Locality::Remote, reach, None, |leg| {
                if matches!(leg, QueryLeg::Face(_)) {
                    faces += 1;
                }
                None
            });
            faces
        };
        let plane = FilterPlane::Queryables {
            complete_required: false,
        };
        assert_eq!(
            face_legs(shared.filter_match(plane, KEY)),
            1,
            "the get is asked only of the face whose peer answers on the key"
        );
        assert_eq!(face_legs(None), 2, "CONTROL: with no match, of both faces");
    }
}

#[cfg(all(test, feature = "query"))]
mod dispatch_wake_tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use wz_runtime_tokio::session_glue::{DriverLoopOutcome, LeaseCheckOutcome};
    use wz_runtime_tokio_test_support::establish_capability_pair_between;

    /// A pending get past its deadline is swept at the face's application wake, which a pumped
    /// face's step raises at its earliest get's deadline, and not by a frame that arrives before
    /// it: a frame cannot have expired a get. On paused time: the get's deadline is a millisecond
    /// away and the test moves the clock past it before either event, so the assertions read an
    /// order of events and no measured time. The lease check's wake sweeps too, which the face
    /// handle's test holds. Red on a dispatch that sweeps at the lease check alone
    /// (`deadline_wake` in `SharedSession::dispatch_on`).
    #[tokio::test(start_paused = true)]
    async fn a_due_get_is_swept_at_the_wake_and_not_by_a_frame() {
        let pair = establish_capability_pair_between(0x05, 0x06, false, false, |_| {}).await;
        let shared = SharedSession::new(
            TokioTime::new(),
            [0x11; 16].into(),
            SessionPolicy::of_original(wz_session_core::policy::Original::ZenohC),
        )
        .expect("test host entropy");
        let face = LISTENER_FACE_STRIDE + 1;
        assert!(shared.face_up(face, &pair.resp_actions, false));
        let session = shared
            .face_sessions()
            .pop()
            .expect("the face has a session");
        let finals = Arc::new(AtomicUsize::new(0));
        let counted = Arc::clone(&finals);
        session
            .query(
                "wz/wake/sweep",
                QueryOptions::default()
                    .with_timeout_ms(1)
                    .with_allowed_destination(Locality::Remote),
                |_reply: &ReplyRef<'_>| {},
                move |_rid| {
                    counted.fetch_add(1, Ordering::SeqCst);
                },
            )
            .expect("the get is issued on the face");
        tokio::time::advance(std::time::Duration::from_millis(20)).await;

        shared.dispatch(
            face,
            IterationEvent::Poll(&DriverLoopOutcome::SideEffectOnly),
        );
        assert_eq!(finals.load(Ordering::SeqCst), 0, "a frame sweeps no get");

        shared.dispatch(face, IterationEvent::AppWake);
        assert_eq!(
            finals.load(Ordering::SeqCst),
            1,
            "the application wake sweeps the get whose deadline passed"
        );
    }

    /// The face as its drive holds it reaches the face's own session with no lock of the
    /// registry: with the registry held by this thread, the handle reads the face's deadline and
    /// sweeps the due get at the wake on a thread of its own. On paused time, which the drive's
    /// thread reads through the test's runtime, so the get is past its deadline by the clock's
    /// move and not by a wait. Red on a handle that looks its face up by the id, as
    /// `SharedSession::dispatch` does.
    #[tokio::test(start_paused = true)]
    async fn a_face_handle_reaches_its_session_with_the_registry_held() {
        let pair = establish_capability_pair_between(0x05, 0x06, false, false, |_| {}).await;
        let shared = Arc::new(
            SharedSession::new(
                TokioTime::new(),
                [0x11; 16].into(),
                SessionPolicy::of_original(wz_session_core::policy::Original::ZenohC),
            )
            .expect("test host entropy"),
        );
        let face = LISTENER_FACE_STRIDE + 1;
        assert!(shared.face_up(face, &pair.resp_actions, false));
        let session = shared
            .face_sessions()
            .pop()
            .expect("the face has a session");
        let finals = Arc::new(AtomicUsize::new(0));
        let counted = Arc::clone(&finals);
        session
            .query(
                "wz/handle/sweep",
                QueryOptions::default()
                    .with_timeout_ms(1)
                    .with_allowed_destination(Locality::Remote),
                |_reply: &ReplyRef<'_>| {},
                move |_rid| {
                    counted.fetch_add(1, Ordering::SeqCst);
                },
            )
            .expect("the get is issued on the face");
        tokio::time::advance(std::time::Duration::from_millis(20)).await;
        let handle = shared.face_handle(face).expect("the face is registered");

        let (done_tx, done) = std::sync::mpsc::channel();
        let registry = shared.lock();
        let runtime = tokio::runtime::Handle::current();
        let drive = std::thread::spawn(move || {
            // The session's clock is the runtime's paused one only inside the runtime's context.
            let _entered = runtime.enter();
            let deadline = handle.next_reply_deadline_ms();
            handle.dispatch(IterationEvent::Lease(LeaseCheckOutcome::WithinLease));
            let _ = done_tx.send(deadline);
        });
        let answered = done.recv_timeout(std::time::Duration::from_secs(5));
        drop(registry);
        drive.join().expect("the drive's thread does not panic");
        assert!(
            matches!(answered, Ok(Some(_))),
            "the handle read the face's deadline with the registry held: {answered:?}"
        );
        assert_eq!(
            finals.load(Ordering::SeqCst),
            1,
            "and swept the get whose deadline passed"
        );
    }

    /// How long the gets below wait for an answer nobody gives, in milliseconds; the peer sends
    /// the face a frame each millisecond before then.
    const STEADY_DEADLINE_MS: u32 = 8;

    /// Counts the end of the get's leg whose reply callback holds it: a C get's leg ends so,
    /// whether its final came, its deadline passed or its face went down.
    struct LegEnd(Arc<AtomicUsize>);

    impl Drop for LegEnd {
        fn drop(&mut self) {
            self.0.fetch_add(1, Ordering::SeqCst);
        }
    }

    /// A reply callback that holds the end of its leg.
    fn leg_reply(ends: &Arc<AtomicUsize>) -> ReplyCallback {
        let end = LegEnd(Arc::clone(ends));
        Box::new(move |_reply: &ReplyRef<'_>| {
            let _ = &end;
        })
    }

    /// The link of the face's drive, which the test hands the peer's frames one at a time: the
    /// drive waits on it as on a socket with nothing to read.
    struct FedLink(tokio::sync::mpsc::UnboundedReceiver<Vec<u8>>);

    impl wz_runtime_tokio::LinkDriver for FedLink {
        async fn open(&mut self) -> std::io::Result<()> {
            Ok(())
        }
        async fn send(
            &mut self,
            _frame: &wz_runtime_tokio::TxFrame<'_>,
            _reliability: wz_runtime_tokio::Reliability,
        ) -> std::io::Result<()> {
            Ok(())
        }
        async fn close(&mut self) -> std::io::Result<()> {
            Ok(())
        }
        async fn poll_event(&mut self) -> wz_runtime_tokio::LinkEvent {
            match self.0.recv().await {
                Some(bytes) => {
                    wz_runtime_tokio::LinkEvent::Rx(wz_runtime_tokio::RxFrame::new(bytes))
                }
                None => wz_runtime_tokio::LinkEvent::Lost {
                    cause: wz_runtime_tokio::LostCause::PeerClosed,
                },
            }
        }
    }

    /// One event the face's drive handed the face's session.
    #[derive(Debug)]
    struct Seen {
        /// A frame of the peer's.
        frame: bool,
        /// The lease check of a deadline wake.
        wake: bool,
        /// A leg of the get ended while the session handled it.
        ended: bool,
        /// The face's clock then.
        at_ms: u64,
    }

    /// The event in which the face leg of the get `issue` asks ends, while the peer sends the face
    /// a frame each millisecond until the get's deadline and nobody answers the get. The face is
    /// driven by the drive loop with the hooks every face of a session is driven with (its
    /// dispatch, its ingress, its deadline and its re-arm signal), over a link the test feeds.
    /// `issue` is handed the session and the count of the legs' ends.
    ///
    /// On paused time, and the drive and the test are one task: the clock moves only when both
    /// wait, to the earliest of the test's sleep and the drive's wake. So each frame is handled at
    /// the millisecond it is sent, and after the last one the clock goes to whichever wake the
    /// drive armed, the deadline's if the get's leg rang the face's re-arm signal and the face's
    /// keepalive if it did not: what the test reads is an order of events, not a measured time.
    async fn the_event_a_get_under_steady_traffic_ends_in(
        issue: impl FnOnce(&SharedSession, &Arc<AtomicUsize>),
    ) -> Seen {
        use wz_runtime_core::TimeSource as _;
        use wz_runtime_tokio::session_glue::{
            drive_session_until_terminal_with_extra_deadline, ExtraDeadline, LoopStages,
            RecordIntake,
        };
        use wz_runtime_tokio_test_support::establish_pair_with_responder_engine;
        /// The node's ingress for the face, which every face of a session is driven with.
        struct NodeIngress<'a>(&'a SharedSession, u64);
        impl RecordIntake for NodeIngress<'_> {
            fn judges(&self) -> bool {
                self.0.has_policy()
            }
            fn admit(
                &mut self,
                facts: &wz_session_core::judged::JudgedFacts<'_>,
            ) -> wz_session_core::driver_loop::Admission {
                self.0.admit_record(self.1, facts)
            }
        }
        let (pair, mut engine) = establish_pair_with_responder_engine(0x05, 0x06).await;
        let shared = SharedSession::new(
            TokioTime::new(),
            [0x11; 16].into(),
            SessionPolicy::of_original(wz_session_core::policy::Original::ZenohC),
        )
        .expect("test host entropy");
        let face = LISTENER_FACE_STRIDE + 1;
        assert!(shared.face_up(face, &pair.resp_actions, false));
        let clock = **shared
            .face_sessions()
            .pop()
            .expect("the face has a session")
            .clock();
        let revised = shared.deadline_revised(face);
        assert!(revised.is_some(), "the face has a re-arm signal");
        let ends = Arc::new(AtomicUsize::new(0));
        let (frames, fed) = tokio::sync::mpsc::unbounded_channel();
        let mut link = FedLink(fed);
        let (seen, mut events) = tokio::sync::mpsc::unbounded_channel();
        let timeouts = wz_session_core::session_timeouts::SessionTimeouts::from_build();

        let drive = drive_session_until_terminal_with_extra_deadline(
            &mut link,
            &pair.resp_actions,
            &mut engine,
            None,
            &clock,
            &timeouts,
            |event: IterationEvent<'_, '_>| {
                let frame = matches!(event, IterationEvent::Poll(_));
                let wake = matches!(event, IterationEvent::Lease(_));
                let before = ends.load(Ordering::SeqCst);
                shared.dispatch(face, event);
                let _ = seen.send(Seen {
                    frame,
                    wake,
                    ended: ends.load(Ordering::SeqCst) > before,
                    at_ms: clock.now_monotonic_ms(),
                });
            },
            ExtraDeadline {
                next_ms: || shared.next_reply_deadline_ms(face),
                revised: revised.as_deref(),
            },
            LoopStages {
                intake: NodeIngress(&shared, face),
                after_dispatch: || core::future::ready(()),
            },
        );
        let script = async {
            issue(&shared, &ends);
            for sent in 0..STEADY_DEADLINE_MS {
                if sent > 0 {
                    tokio::time::sleep(std::time::Duration::from_millis(1)).await;
                }
                pair.init_actions
                    .send_push_literal("wz/wake/traffic", &sent.to_le_bytes(), true)
                    .expect("the peer sends a put");
                let put = pair
                    .init_driver
                    .snapshot()
                    .sends
                    .last()
                    .map(|(bytes, _)| bytes.clone())
                    .expect("the peer's put was written");
                frames.send(put).expect("the drive reads its link");
                loop {
                    let event = events.recv().await.expect("the drive runs");
                    if event.ended {
                        return event;
                    }
                    if event.frame {
                        break;
                    }
                }
            }
            loop {
                let event = events.recv().await.expect("the drive runs");
                if event.ended {
                    return event;
                }
            }
        };
        tokio::select! {
            biased;
            _ = drive => panic!("the face's drive ended while the get waited"),
            ended = script => ended,
        }
    }

    /// The leg ended in the lease check of the wake armed for its deadline: not before, in a
    /// frame, and not later, at the face's keepalive wake.
    fn assert_ended_at_the_deadline_wake(ended: &Seen) {
        assert!(
            ended.wake && ended.at_ms == u64::from(STEADY_DEADLINE_MS),
            "the get's face leg ends in the lease check of the wake at its deadline, \
             {STEADY_DEADLINE_MS} ms, with the peer's frames arriving each millisecond before \
             it; it ended in {ended:?}. A wake at the face's keepalive is a leg that did not \
             ring the face's re-arm signal."
        );
    }

    /// A get whose face receives a frame every millisecond ends at its deadline wake: a frame
    /// sweeps no get, so the deadline is kept by the wake alone, and the wake stands for the
    /// get's deadline only when the get's leg rang the face's re-arm signal. Red on the face
    /// leg's `notify_one` taken out of `fan_query`.
    #[tokio::test(start_paused = true)]
    async fn a_get_under_steady_traffic_ends_at_its_deadline_wake() {
        let ended = the_event_a_get_under_steady_traffic_ends_in(|shared, ends| {
            let mut legs = 0;
            shared.fan_query(Locality::Remote, QueryReach::default(), None, |leg| {
                let mut reply = leg_reply(ends);
                let issued = leg
                    .query(
                        "wz/wake/steady",
                        QueryOptions::default().with_timeout_ms(STEADY_DEADLINE_MS),
                        move |view: &ReplyRef<'_>| reply(view),
                    )
                    .map(|handle| handle.rid());
                assert!(issued.is_ok(), "the leg is issued on the face");
                legs += 1;
                issued.ok()
            });
            assert_eq!(legs, 1, "the get has one leg, on the face");
        })
        .await;
        assert_ended_at_the_deadline_wake(&ended);
    }

    /// The liveliness get's face leg, under the same traffic, ends at its deadline wake too. Red
    /// on the face leg's `notify_one` taken out of `liveliness_get_on_links`.
    #[cfg(feature = "liveliness-get")]
    #[tokio::test(start_paused = true)]
    async fn a_liveliness_get_under_steady_traffic_ends_at_its_deadline_wake() {
        let ended = the_event_a_get_under_steady_traffic_ends_in(|shared, ends| {
            let mut leg = || leg_reply(ends);
            let asked = shared.liveliness_get_on_links(
                "wz/wake/steady",
                &WireKey::literal(),
                crate::runtime::session::LivelinessGetOptions::default()
                    .with_timeout_ms(STEADY_DEADLINE_MS)
                    .with_deadline_told(wz_session_core::reply_sink::DeadlineTold::Reply),
                LinkRestriction::Any,
                None,
                &mut leg,
            );
            assert_eq!(asked, 1, "the get is asked on the face");
        })
        .await;
        assert_ended_at_the_deadline_wake(&ended);
    }
}

/// What a face hears of its peer's puts: the C subscriptions are rows of the node's one half,
/// which every face is opened over, and a face's drive dispatches the peer's frames into its own
/// session. The face is driven as `drive::open_blocking` drives an accepted one, over a link
/// the test feeds the peer's frames.
#[cfg(test)]
mod face_reception_tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use wz_runtime_tokio::session_glue::{
        drive_session_until_terminal_with_extra_deadline, ExtraDeadline, LoopStages, RecordIntake,
    };
    use wz_runtime_tokio_test_support::establish_pair_with_responder_engine;

    /// The key every put of these tests is on.
    const KEY: &str = "wz/rx/face";

    /// Whose space the id a peer names a key by is of: its own (`M=1`), or the receiver's (`M=0`),
    /// the form a node of fixed key ids may name a dictionary's id in.
    #[derive(Clone, Copy)]
    enum Mapping {
        #[cfg(feature = "shared-key-ids")]
        Sender,
        #[cfg(feature = "shared-key-ids")]
        Receiver,
    }

    /// A put the peer of `pair` sends naming its key by `id` in the receiver's space (`M=0`).
    #[cfg(feature = "shared-key-ids")]
    fn send_receiver_mapped(
        pair: &wz_runtime_tokio_test_support::EstablishedPair,
        id: wz_session_core::wire_id::ExprId,
        put: &[u8],
    ) -> Result<(), wz_session_core::send_wire_error::SendWireError> {
        let mut push = wz_session_core::push_build::build_push_aliased(id, None, put)
            .expect("a put that encodes");
        // The mapping bit of the Push header: clear names the receiver's space.
        push.header &= !0x40;
        push.keyexpr = wz_session_core::wireexpr_build::aliased_wireexpr(id, None, false)
            .expect("an id with no suffix");
        pair.init_actions.send_network_message(
            wz_session_core::network_message::NetworkMessage::Push(Box::new(push)),
            true,
            false,
        )
    }

    /// A link whose receive is the frames the test hands it, and whose send goes nowhere.
    struct FedLink(tokio::sync::mpsc::UnboundedReceiver<Vec<u8>>);

    impl wz_runtime_tokio::LinkDriver for FedLink {
        async fn open(&mut self) -> std::io::Result<()> {
            Ok(())
        }
        async fn send(
            &mut self,
            _frame: &wz_runtime_tokio::TxFrame<'_>,
            _reliability: wz_runtime_tokio::Reliability,
        ) -> std::io::Result<()> {
            Ok(())
        }
        async fn close(&mut self) -> std::io::Result<()> {
            Ok(())
        }
        async fn poll_event(&mut self) -> wz_runtime_tokio::LinkEvent {
            match self.0.recv().await {
                Some(bytes) => {
                    wz_runtime_tokio::LinkEvent::Rx(wz_runtime_tokio::RxFrame::new(bytes))
                }
                None => wz_runtime_tokio::LinkEvent::Lost {
                    cause: wz_runtime_tokio::LostCause::PeerClosed,
                },
            }
        }
    }

    /// The node's ingress for the face, which every face of a session is driven with.
    struct NodeIngress<'a>(&'a SharedSession, u64);

    impl RecordIntake for NodeIngress<'_> {
        fn judges(&self) -> bool {
            self.0.has_policy()
        }
        fn admit(
            &mut self,
            facts: &wz_session_core::judged::JudgedFacts<'_>,
        ) -> wz_session_core::driver_loop::Admission {
            self.0.admit_record(self.1, facts)
        }
    }

    /// How many of its peer's puts on [`KEY`] a C subscription of the node hears through face
    /// `face`, made `dialled` or accepted, the subscription declared before the face came up
    /// (`before`, the face's replay) or after it (the walk over the faces). The peer puts
    /// twice; the count is read once the face's drive has handled both frames.
    async fn heard_through(face: u64, dialled: bool, before: bool) -> usize {
        heard_under(
            SessionResources::under(SessionPolicy::of_original(
                wz_session_core::policy::Original::ZenohC,
            )),
            face,
            dialled,
            before,
            None,
        )
        .await
    }

    /// [`heard_through`] of a node opened with `resources`, whose peer names [`KEY`] by
    /// `by_id`, an id of the sender's mapping, or literally where it is `None`.
    async fn heard_under(
        resources: SessionResources,
        face: u64,
        dialled: bool,
        before: bool,
        by_id: Option<(wz_session_core::wire_id::ExprId, Mapping)>,
    ) -> usize {
        let (pair, mut engine) = establish_pair_with_responder_engine(0x05, 0x06).await;
        let shared =
            SharedSession::new_with_resources(TokioTime::new(), [0x11; 16].into(), resources)
                .expect("test host entropy");
        let heard = Arc::new(AtomicUsize::new(0));
        let counted = Arc::clone(&heard);
        let sink: SubscriberSink = Arc::new(move || {
            let counted = Arc::clone(&counted);
            Box::new(move |sample: &SampleRef<'_>| {
                if sample.keyexpr == KEY {
                    counted.fetch_add(1, Ordering::SeqCst);
                }
            })
        });
        let declare = |sink: SubscriberSink| {
            shared
                .port_subscriber(KEY.to_owned(), Locality::Any, sink)
                .expect("the id space has room")
        };
        let _early = before.then(|| declare(Arc::clone(&sink)));
        assert!(shared.face_up(face, &pair.resp_actions, dialled));
        let _late = (!before).then(|| declare(sink));
        let clock = **shared
            .face_sessions()
            .pop()
            .expect("the face has a session")
            .clock();
        let timeouts = wz_session_core::session_timeouts::SessionTimeouts::from_build();
        let (frames, fed) = tokio::sync::mpsc::unbounded_channel();
        let mut link = FedLink(fed);
        let (seen, mut handled) = tokio::sync::mpsc::unbounded_channel();
        let drive = drive_session_until_terminal_with_extra_deadline(
            &mut link,
            &pair.resp_actions,
            &mut engine,
            None,
            &clock,
            &timeouts,
            |event: IterationEvent<'_, '_>| {
                let frame = !matches!(
                    event,
                    IterationEvent::Lease(_) | IterationEvent::KeepAlive(_)
                );
                shared.dispatch(face, event);
                if frame {
                    let _ = seen.send(());
                }
            },
            ExtraDeadline {
                next_ms: || shared.next_reply_deadline_ms(face),
                revised: None,
            },
            LoopStages {
                intake: NodeIngress(&shared, face),
                after_dispatch: || core::future::ready(()),
            },
        );
        let script = async {
            for put in [b"one".as_slice(), b"two".as_slice()] {
                match by_id {
                    #[cfg(feature = "shared-key-ids")]
                    Some((id, Mapping::Sender)) => {
                        pair.init_actions.send_push_aliased(id, None, put, true)
                    }
                    #[cfg(feature = "shared-key-ids")]
                    Some((id, Mapping::Receiver)) => send_receiver_mapped(&pair, id, put),
                    // A build without the dictionary names every put literally.
                    #[cfg(not(feature = "shared-key-ids"))]
                    Some((_, never)) => match never {},
                    None => pair.init_actions.send_push_literal(KEY, put, true),
                }
                .expect("the peer sends a put");
                let bytes = pair
                    .init_driver
                    .snapshot()
                    .sends
                    .last()
                    .map(|(bytes, _)| bytes.clone())
                    .expect("the peer's put was written");
                frames.send(bytes).expect("the drive reads its link");
                handled.recv().await.expect("the drive handles the frame");
            }
        };
        tokio::select! {
            biased;
            _ = drive => panic!("the face's drive ended while the peer put"),
            () = script => {}
        }
        heard.load(Ordering::SeqCst)
    }

    /// A subscription declared before a peer dialled the node's listener hears that peer's puts
    /// on the face the listener accepted: the face's replay announces the entry's row, and the
    /// face's dispatch reaches it in the node's half. The case of a node that declares, listens
    /// and is dialled, which heard nothing once faces were opened over the half.
    #[tokio::test(start_paused = true)]
    async fn a_subscription_hears_its_peers_puts_on_an_accepted_face() {
        assert_eq!(
            heard_through(LISTENER_FACE_STRIDE + 1, false, true).await,
            2
        );
    }

    /// The same subscription declared after the accepted face came up, told to it by the walk
    /// over the faces, hears the puts as well.
    #[tokio::test(start_paused = true)]
    async fn a_subscription_declared_later_hears_its_peers_puts_on_an_accepted_face() {
        assert_eq!(
            heard_through(LISTENER_FACE_STRIDE + 1, false, false).await,
            2
        );
    }

    /// The dial role's face, the CONTROL of the two above: the same subscription hears the
    /// same puts there.
    #[tokio::test(start_paused = true)]
    async fn a_subscription_hears_its_peers_puts_on_the_dialled_face() {
        assert_eq!(heard_through(DIAL_FACE_ID, true, true).await, 2);
    }

    /// The listener every node of these tests is opened on, which its accepted faces are named by.
    #[cfg(feature = "shared-key-ids")]
    const LISTEN_AT: &str = "tcp/127.0.0.1:7447";

    /// The resources of a node that holds a dictionary naming [`KEY`] by id 1 and names keys in
    /// the `shared` form on its listener, as a deployment of fixed key ids opens one.
    #[cfg(feature = "shared-key-ids")]
    fn with_dictionary() -> SessionResources {
        use wz_session_core::policy::KeyWireForm;
        use wz_session_core::shared_key_ids::{KeyIds, KeyIdsAtOpen};
        let at_open = KeyIdsAtOpen {
            ids: Some(Arc::new(
                KeyIds::new([(1, KEY)]).expect("a valid dictionary"),
            )),
            links: vec![(LISTEN_AT.to_owned(), KeyWireForm::Shared)],
        };
        let mut resources = SessionResources::under(SessionPolicy::of_original(
            wz_session_core::policy::Original::ZenohC,
        ));
        resources.key_ids = KeyIdPlan::new(
            &at_open,
            &resources.session_policy,
            &resources.session_limits,
            &[],
            &[LISTEN_AT.to_owned()],
        )
        .expect("the plan is admitted");
        resources
    }

    /// A node that holds a dictionary hears on an accepted face a put its peer names literally.
    #[cfg(feature = "shared-key-ids")]
    #[tokio::test(start_paused = true)]
    async fn a_node_with_a_dictionary_hears_a_literal_put_on_an_accepted_face() {
        let face = LISTENER_FACE_STRIDE + 1;
        assert_eq!(
            heard_under(with_dictionary(), face, false, true, None).await,
            2
        );
    }

    /// A node that holds a dictionary hears on an accepted face a put its peer names by the
    /// dictionary's id, which nobody declared.
    #[cfg(feature = "shared-key-ids")]
    #[tokio::test(start_paused = true)]
    async fn a_node_with_a_dictionary_hears_a_put_by_id_on_an_accepted_face() {
        let face = LISTENER_FACE_STRIDE + 1;
        assert_eq!(
            heard_under(
                with_dictionary(),
                face,
                false,
                true,
                Some((1, Mapping::Sender))
            )
            .await,
            2
        );
    }

    /// A node that holds a dictionary hears on an accepted face a put its peer names by the
    /// dictionary's id in the receiver's space, as a node of fixed key ids may.
    #[cfg(feature = "shared-key-ids")]
    #[tokio::test(start_paused = true)]
    async fn a_node_with_a_dictionary_hears_a_receiver_mapped_id_on_an_accepted_face() {
        let face = LISTENER_FACE_STRIDE + 1;
        assert_eq!(
            heard_under(
                with_dictionary(),
                face,
                false,
                true,
                Some((1, Mapping::Receiver))
            )
            .await,
            2
        );
    }

    /// The key of a second subscription of the session, below [`KEY`].
    #[cfg(feature = "shared-key-ids")]
    const PROBE: &str = "wz/rx/face/probe";

    /// The resources of a node of fixed key ids under `policy`: a dictionary naming [`KEY`] by id 1
    /// and [`PROBE`] by id 2, and the `shared` form on its listener.
    #[cfg(feature = "shared-key-ids")]
    fn with_two_keys(policy: SessionPolicy) -> SessionResources {
        use wz_session_core::policy::KeyWireForm;
        use wz_session_core::shared_key_ids::{KeyIds, KeyIdsAtOpen};
        let at_open = KeyIdsAtOpen {
            ids: Some(Arc::new(
                KeyIds::new([(1, KEY), (2, PROBE)]).expect("a valid dictionary"),
            )),
            links: vec![(LISTEN_AT.to_owned(), KeyWireForm::Shared)],
        };
        let mut resources = SessionResources::under(policy);
        resources.key_ids = KeyIdPlan::new(
            &at_open,
            &policy,
            &resources.session_limits,
            &[],
            &[LISTEN_AT.to_owned()],
        )
        .expect("the plan is admitted");
        resources
    }

    /// The subscriber declarations the face of `pair` sent its peer after its `before`-th send:
    /// each subscriber's id and the id its key is named by.
    #[cfg(feature = "shared-key-ids")]
    fn subscribers_told(
        pair: &wz_runtime_tokio_test_support::EstablishedPair,
        before: usize,
    ) -> Vec<(u64, wz_session_core::wire_id::ExprId)> {
        use wz_codecs::wireexpr::WireexprOwnedVariant;
        use wz_session_core::inbound::InboundFrame;
        use wz_session_core::network_message::{parse_frame_payload, NetworkMessage};
        use wz_session_core::transport_profile::owned::DeclareOwnedVariant;
        let mut told = Vec::new();
        for (bytes, _) in pair.resp_driver.snapshot().sends.iter().skip(before) {
            let Ok(InboundFrame::Frame { payload, .. }) = pair.init_actions.handle_inbound(bytes)
            else {
                continue;
            };
            for message in parse_frame_payload(&payload).expect("the frame decodes") {
                let NetworkMessage::Declare(declare) = message else {
                    continue;
                };
                if let DeclareOwnedVariant::CodecZenohDeclSubscriber(subscriber) = &declare.body {
                    let key = match &subscriber.keyexpr.body {
                        WireexprOwnedVariant::WireexprLocal(wire) => wire.id,
                        WireexprOwnedVariant::WireexprNonlocal(wire) => wire.id,
                    };
                    told.push((subscriber.id, key));
                }
            }
        }
        told
    }

    /// A listening node of fixed key ids under `policy` that declared subscriptions on [`KEY`] and
    /// on [`PROBE`] before a peer dialled it tells the face it accepted of both, each by its
    /// dictionary id: what the face's peer sends on a key the node was not seen to subscribe to
    /// is the peer's to drop, and a deployment's peer then sends the probe no one answers.
    #[cfg(feature = "shared-key-ids")]
    async fn both_subscriptions_are_told_under(policy: SessionPolicy) {
        let pair = wz_runtime_tokio_test_support::establish_capability_pair_between(
            0x05,
            0x06,
            false,
            false,
            |_| {},
        )
        .await;
        let shared = SharedSession::new_with_resources(
            TokioTime::new(),
            [0x11; 16].into(),
            with_two_keys(policy),
        )
        .expect("test host entropy");
        let sink: SubscriberSink = Arc::new(|| Box::new(|_sample: &SampleRef<'_>| {}));
        for key in [KEY, PROBE] {
            shared
                .port_subscriber(key.to_owned(), Locality::Any, Arc::clone(&sink))
                .expect("the id space has room");
        }
        let before = pair.resp_driver.snapshot().sends.len();
        // A face the first listener accepted: its faces are numbered from the first listener's
        // range, whose endpoint is the one the shared form is stated for.
        assert!(shared.face_up(1, &pair.resp_actions, false));
        let mut keys: Vec<_> = subscribers_told(&pair, before)
            .into_iter()
            .map(|(_, key)| key)
            .collect();
        keys.sort_unstable();
        assert_eq!(
            keys,
            [1, 2],
            "each subscription told once, by its dictionary id"
        );
    }

    /// A node opened under `MAX_SUBSCRIPTIONS` of one, as the pico ABI opens a session whose config
    /// states no limit, refuses its second subscription by the table's cause, and tells a face it
    /// accepts the first alone, which it hears. The shape of a node that declares a key and a probe
    /// under it and is then dialled: since the faces share the node's half, the half's row is the
    /// subscription's one row, and a refused row once left the second subscription declared
    /// with nothing to announce it or deliver to it, a peer's puts on it dropped unheard. Turned
    /// red by a declaration that keeps an entry whose row the half refused
    /// (`SharedSession::declare_subscriber_on_links`).
    #[tokio::test(start_paused = true)]
    async fn a_subscription_the_half_has_no_room_for_is_refused() {
        use wz_session_core::limit_binding::Quota;
        let pair = wz_runtime_tokio_test_support::establish_capability_pair_between(
            0x05,
            0x06,
            false,
            false,
            |_| {},
        )
        .await;
        let mut resources = SessionResources::under(SessionPolicy::of_original(
            wz_session_core::policy::Original::ZenohC,
        ));
        if resources
            .session_limits
            .select_max_subscriptions(Quota::at_most(1))
            .is_err()
        {
            // A build whose domain of the limit leaves one out opens under no such bound.
            return;
        }
        let shared =
            SharedSession::new_with_resources(TokioTime::new(), [0x11; 16].into(), resources)
                .expect("test host entropy");
        let sink: SubscriberSink = Arc::new(|| Box::new(|_sample: &SampleRef<'_>| {}));
        let declare = |key: &str| {
            shared.port_subscriber_on_links(
                key.to_owned(),
                WireKey::literal(),
                Locality::Any,
                LinkRestriction::Any,
                None,
                Arc::clone(&sink),
            )
        };
        assert!(declare(KEY).is_ok(), "the first subscription has its row");
        assert_eq!(
            declare("wz/rx/face/probe").map(|declared| declared.id),
            Err(wz_capi_port::Refusal::TableFull),
            "the second has no row in the half and is refused"
        );
        assert!(shared.face_up(LISTENER_FACE_STRIDE + 1, &pair.resp_actions, false));
        let face = shared
            .face_sessions()
            .pop()
            .expect("the face has a session");
        assert!(face.shares_application_half());
    }

    /// Under the build's policies.
    #[cfg(feature = "shared-key-ids")]
    #[tokio::test(start_paused = true)]
    async fn both_subscriptions_are_told_to_an_accepted_face() {
        both_subscriptions_are_told_under(SessionPolicy::of_original(
            wz_session_core::policy::Original::ZenohC,
        ))
        .await;
    }

    /// Under the policies of a deployment whose nodes share one dictionary of key ids and whose
    /// declarations are replayed paced.
    #[cfg(feature = "shared-key-ids")]
    #[tokio::test(start_paused = true)]
    async fn both_subscriptions_are_told_to_an_accepted_face_under_a_shared_dictionary() {
        use wz_session_core::policy::POLICIES;
        let mut policy = SessionPolicy::defaults();
        for (id, value) in [
            ("key-wire-form", "shared"),
            ("handshake-cookie", "fixed"),
            ("declaration-sync-pacing", "on"),
            ("query-unanswerable-final", "empty-final"),
            ("zid-derivation", "address-ports"),
            ("write-filter-scope", "off"),
        ] {
            let entry = POLICIES
                .iter()
                .find(|entry| entry.id() == id)
                .expect("declared");
            entry
                .select(&mut policy, value)
                .expect("the test build keeps every value of every policy");
        }
        both_subscriptions_are_told_under(policy).await;
    }

    /// A node that ends its push to a peer with the initial interest's Final, as the pico ABI's
    /// does, hears on an accepted face as well.
    #[tokio::test(start_paused = true)]
    async fn a_node_that_ends_its_push_hears_on_an_accepted_face() {
        let mut resources = SessionResources::under(SessionPolicy::of_original(
            wz_session_core::policy::Original::ZenohC,
        ));
        resources.initial_interest = true;
        let face = LISTENER_FACE_STRIDE + 1;
        assert_eq!(heard_under(resources, face, false, true, None).await, 2);
    }
}

#[cfg(test)]
mod link_set_read_tests {
    use super::*;
    use wz_capi_port::EntityRow;

    /// Each entity reads back the set it was declared on and `Any` for one declared on none, each
    /// off its own entry; a write filter reads the set its entity was limited to; an entity
    /// retracted and a filter undeclared read none. Turned red by an answer read off another entry
    /// than the id's (`SharedSession::entity_link_set`), or a filter's set that is not the one
    /// `limit_write_filter_links` kept (`SharedSession::write_filter_link_set`).
    #[tokio::test]
    async fn each_entity_reads_back_the_set_it_was_declared_on() {
        let shared = SharedSession::new(
            TokioTime::new(),
            [0x11; 16].into(),
            SessionPolicy::of_original(wz_session_core::policy::Original::ZenohC),
        )
        .expect("test host entropy");
        let sink: SubscriberSink = Arc::new(|| Box::new(|_sample: &SampleRef<'_>| {}));
        let two = LinkRestriction::only([listener_slot(1)]).expect("one slot");
        let subscriber = |links| {
            shared
                .port_subscriber_on_links(
                    "wz/read/sub".to_owned(),
                    WireKey::literal(),
                    Locality::Any,
                    links,
                    None,
                    Arc::clone(&sink),
                )
                .expect("the id space has room")
                .id
        };
        let (limited, every) = (subscriber(two), subscriber(LinkRestriction::Any));
        let read = |id| wz_capi_port::SessionApi::entity_link_set(&shared, EntityRow::by_id(id));
        assert_eq!(read(limited), Some(two));
        assert_eq!(read(every), Some(LinkRestriction::Any));
        #[cfg(feature = "liveliness")]
        {
            let odd = LinkRestriction::only([1, 3]).expect("two slots");
            let token = shared
                .port_token("wz/read/token", odd)
                .expect("the id space has room");
            assert_eq!(read(token), Some(odd), "a token's own set");
            let watcher = shared
                .port_liveliness_subscriber("wz/read/**", false, two, |_| {})
                .expect("the id space has room");
            assert_eq!(
                read(watcher),
                Some(two),
                "a liveliness subscriber's own set"
            );
        }
        shared.port_retract(limited);
        assert_eq!(read(limited), None, "a retracted entity reads none");
        assert_eq!(read(every), Some(LinkRestriction::Any), "the other stands");

        let filter = shared
            .declare_write_filter(
                FilterPlane::Subscribers,
                "wz/read/pub".to_owned(),
                &WireKey::literal(),
                None,
                Locality::Remote,
            )
            .expect("a session with ids left declares")
            .id;
        let filtered = || wz_capi_port::SessionApi::write_filter_link_set(&shared, filter);
        assert_eq!(filtered(), Some(LinkRestriction::Any));
        assert!(shared.limit_write_filter_links(filter, two));
        assert_eq!(filtered(), Some(two));
        wz_capi_port::SessionApi::undeclare_write_filter(&shared, filter);
        assert_eq!(filtered(), None, "an undeclared filter reads none");
    }

    /// A token is told on each face its set admits as the face comes up, and a token with no set
    /// on every face; before any face is up it is told nowhere and owed nowhere, and a retracted
    /// token reads none. Turned red by a face counted that the token's set does not admit, or one
    /// counted told that holds no announcement of it (`SharedSession::token_state`).
    #[cfg(feature = "liveliness")]
    #[tokio::test]
    async fn a_token_is_told_on_each_face_its_set_admits() {
        use wz_runtime_tokio_test_support::establish_pair_with_responder_engine;
        let shared = SharedSession::new(
            TokioTime::new(),
            [0x11; 16].into(),
            SessionPolicy::of_original(wz_session_core::policy::Original::ZenohC),
        )
        .expect("test host entropy");
        let limited = shared
            .port_token(
                "wz/state/limited",
                LinkRestriction::only([listener_slot(1)]).expect("one slot"),
            )
            .expect("the id space has room");
        let every = shared
            .port_token("wz/state/every", LinkRestriction::Any)
            .expect("the id space has room");
        let read = |id| wz_capi_port::SessionApi::token_state(&shared, EntityRow::by_id(id));
        assert_eq!(
            read(limited),
            Some(wz_capi_port::TokenState::default()),
            "no face is up"
        );
        let (near, _near_engine) = establish_pair_with_responder_engine(0x31, 0x32).await;
        let (far, _far_engine) = establish_pair_with_responder_engine(0x33, 0x34).await;
        assert!(shared.face_up(1, &near.resp_actions, false));
        assert!(shared.face_up(LISTENER_FACE_STRIDE + 1, &far.resp_actions, false));
        let limited_state = read(limited).expect("the token stands");
        assert_eq!(
            limited_state.told,
            1 << listener_slot(1),
            "the far face's slot alone"
        );
        assert!(!limited_state.owed && !limited_state.told_unnamed);
        let every_state = read(every).expect("the token stands");
        assert_eq!(
            every_state.told,
            (1 << listener_slot(0)) | (1 << listener_slot(1)),
            "both faces"
        );
        assert!(!every_state.owed);
        shared.port_retract(limited);
        assert_eq!(read(limited), None, "a retracted token reads none");
    }
}
