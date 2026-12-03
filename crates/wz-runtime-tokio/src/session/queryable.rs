// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Queryable handle cluster split out of `session/mod.rs` (pure
//! refactor): [`QueryableOptions`], the RAII [`Queryable`] handle,
//! and [`QueryableAliasError`]. The parent module re-exports these
//! via `pub use queryable::*;` so the public path
//! `wz_runtime_tokio::session::Queryable` is unchanged.

use super::*;

/// Why a stamped reply ([`NodeStamp::reply_at`]) was not staged.
///
/// `#[non_exhaustive]` so a later reason is a new variant and not a break.
#[cfg(feature = "pubsub-timestamp")]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum StampedReplyError {
    /// The queryable was declared not to stamp
    /// ([`QueryableOptions::with_stamp_timestamp`]). Nothing was staged.
    NotStamping,
    /// The reply itself was refused, for the reason a plain reply is.
    Reply(wz_session_core::query_sink::ReplyError),
}

#[cfg(feature = "pubsub-timestamp")]
impl From<wz_session_core::query_sink::ReplyError> for StampedReplyError {
    fn from(error: wz_session_core::query_sink::ReplyError) -> Self {
        Self::Reply(error)
    }
}

#[cfg(feature = "pubsub-timestamp")]
impl std::fmt::Display for StampedReplyError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NotStamping => write!(
                f,
                "StampedReplyError: the queryable was declared not to stamp; nothing was staged"
            ),
            Self::Reply(error) => write!(f, "StampedReplyError: {error}"),
        }
    }
}

#[cfg(feature = "pubsub-timestamp")]
impl std::error::Error for StampedReplyError {}

/// What a queryable's callback stamps a reply with: THIS session's node identity and the
/// declaration's choice about stamping, made by [`Session::queryable_stamp`] and by nothing else,
/// so a callback cannot name an identity of its own. The callback gives one time value
/// ([`Self::reply_at`]) and the node supplies the rest of the stamp.
///
/// Cheap to clone, and made before the callback, which moves it in:
///
/// ```ignore
/// let options = QueryableOptions::new().with_stamp_timestamp(true);
/// let stamp = session.queryable_stamp(&options);
/// session.declare_queryable("home/temp", options, move |query, out| {
///     let _ = stamp.reply_at(query, out, now_ntp64(), b"22.5");
/// });
/// ```
#[cfg(feature = "pubsub-timestamp")]
#[derive(Debug, Clone)]
pub struct NodeStamp {
    zid: Vec<u8>,
    stamps: bool,
}

#[cfg(feature = "pubsub-timestamp")]
impl NodeStamp {
    /// Only the session makes one: see [`Session::queryable_stamp`].
    pub(crate) fn new(zid: &[u8], stamps: bool) -> Self {
        Self {
            zid: zid.to_vec(),
            stamps,
        }
    }

    /// Whether the queryable this was made for stamps.
    pub fn stamps(&self) -> bool {
        self.stamps
    }

    /// Reply to `query` with `payload` under the query's own key, as a plain `reply` does, stamped
    /// with `time` (an NTP64 word; see
    /// [`wz_session_core::timestamp_visibility::ntp64_from_unix_ms`]) and this node's identity. A
    /// queryable declared not to stamp refuses and stages nothing: a time that was given and
    /// silently left off would read as a reply nobody stamped.
    pub fn reply_at(
        &self,
        query: &dyn QueryView,
        out: &mut dyn ReplyOut,
        time: u64,
        payload: &[u8],
    ) -> Result<(), StampedReplyError> {
        if !self.stamps {
            return Err(StampedReplyError::NotStamping);
        }
        let stamp = wz_session_core::sample::TimestampHint::new(time, &self.zid)
            .expect("a session's zid is at most sixteen bytes");
        Ok(
            out.send(wz_session_core::query_sink::AnswerParts::keyed_stamped(
                query.keyexpr(),
                payload,
                None,
                (&stamp).into(),
            ))?,
        )
    }
}

/// R246 — options bundle for [`Session::declare_queryable`].
/// Mirrors zenoh-pico's `z_queryable_options_t` — R311up wired the
/// `complete` flag (the BestMatching producer signal). `#[non_exhaustive]`.
///
///
/// R311o — type-ungated per `feedback_signature_stability` MEMORY
/// anchor. Struct + builder always defined regardless of the
/// `query-queryable` feature so caller-side option construction
/// compiles unconditionally.
///
/// R311r closure — the prior carry ("deferred to a future round when
/// the observer.queryables field + `crate::query` module become
/// unconditional") is now closed: the [`Queryable`] handle, the
/// `Session::declare_queryable{_aliased}` surface (Result form with
/// `FeatureDisabled` variant), the `observer.queryables` field, and
/// the `crate::query` module are all type-ungated. The only remaining
/// feature gates are the BODY of the two declare entry points, the
/// dispatch fan-out in `ApplicationLayerObserver`, and the wire-emit
/// drain in `flush_pending` (where `QueryReply::into_response` lives).
#[derive(Debug, Clone, Default)]
#[non_exhaustive]
pub struct QueryableOptions {
    /// Queryable-side locality predicate. `Any` (default) fires on
    /// every matching Query regardless of origin; `Remote` fires
    /// only on wire-arrived Queries; `SessionLocal` fires only on
    /// loopback Queries (R238+
    /// [`crate::query::QueryableRegistry::local_query`]).
    pub allowed_origin: Locality,
    /// Whether this queryable declares itself COMPLETE — it can FULLY
    /// answer queries for its keyexpr (e.g. a storage holding the whole
    /// key space). zenoh-pico's `z_queryable_options_t::complete`. The
    /// flag rides the declared `DeclareQueryable`'s `QueryableInfo` ext
    /// and drives a router's BestMatching routing: a complete queryable
    /// is the preferred (nearest-complete) target, and the sole target an
    /// `AllComplete` query reaches. Default `false` (incomplete) — the
    /// DEFAULT `QueryableInfo`, omitted on the wire (byte-identical to a
    /// plain declaration).
    pub complete: bool,
    /// The key the retraction names, when it names one — see
    /// [`Self::with_retraction_naming`].
    retraction_key: Option<RetractionName>,
    /// Whether this queryable stamps the replies it is given a time for: see
    /// [`Self::with_stamp_timestamp`].
    stamp_timestamp: wz_session_core::timestamp_visibility::StampTimestamp,
    /// The links the entity is limited to: see [`Self::with_links`].
    links: wz_session_core::link_restriction::RowLinks,
}

impl QueryableOptions {
    /// Limit the queryable to the links `links` admits: a session that several faces open over one
    /// shared half lets it reach, and be told to, a peer only through a face whose link it names
    /// ([`crate::session::Session::set_face_link`]). Every link by default.
    pub fn with_links(mut self, links: wz_session_core::link_restriction::RowLinks) -> Self {
        self.links = links;
        self
    }

    /// The links the queryable is limited to ([`Self::with_links`]).
    pub fn links(&self) -> wz_session_core::link_restriction::RowLinks {
        self.links
    }

    /// Whether a queryable declared with these options takes a time per reply and stamps it, through
    /// the [`NodeStamp`] that [`Session::queryable_stamp`] makes of them. The stamp supplies this
    /// session's node identity beside the caller's time, so a caller cannot sign a reply as another
    /// node. When it does not stamp, the stamped reply is refused rather than sent without the stamp.
    ///
    /// What a declaration that does not say gets is the `entity-timestamp-opt-in` policy of the
    /// session it is declared on ([`Self::stamp_timestamp_by`]): it stamps when the policy is off,
    /// which is upstream's behaviour of attaching what it is given.
    pub fn with_stamp_timestamp(mut self, stamp: bool) -> Self {
        self.stamp_timestamp = wz_session_core::timestamp_visibility::StampTimestamp::Chosen(stamp);
        self
    }

    /// What the declaration says about stamping, or `None` when it leaves it to the session.
    pub fn stamp_timestamp(&self) -> Option<bool> {
        self.stamp_timestamp.chosen()
    }

    /// Whether a queryable declared with these options stamps, on a session whose snapshot is
    /// `policy`: the session resolves it when the queryable is declared.
    pub fn stamp_timestamp_by(&self, policy: &wz_session_core::policy::SessionPolicy) -> bool {
        self.stamp_timestamp.resolve(policy)
    }

    /// Default options — `allowed_origin = Locality::Any`, `complete = false`,
    /// id-only retraction.
    pub fn new() -> Self {
        Self::default()
    }

    /// Make the queryable's `UndeclareQueryable` carry `key` beside its id —
    /// the query-plane twin of [`SubscribeOptions::with_retraction_naming`],
    /// for the same reason: zenoh-pico does in every mode but client
    /// (`vendor/zenoh-pico/src/net/primitives.c` @
    /// `_z_wireexpr_t expr = _z_declared_keyexpr_alias_to_wire(&_Z_RC_IN_VAL(&q)->_key, zn);`).
    pub fn with_retraction_naming(mut self, key: Option<RetractionName>) -> Self {
        self.retraction_key = key;
        self
    }

    /// See [`Self::with_retraction_naming`].
    pub fn retraction_key(&self) -> Option<&RetractionName> {
        self.retraction_key.as_ref()
    }

    /// Pin the queryable-side locality predicate.
    pub fn with_allowed_origin(mut self, locality: Locality) -> Self {
        self.allowed_origin = locality;
        self
    }

    /// Declare this queryable COMPLETE (it can fully answer its keyexpr —
    /// the BestMatching producer signal). See
    /// [`complete`](QueryableOptions::complete).
    pub fn with_complete(mut self, complete: bool) -> Self {
        self.complete = complete;
        self
    }
}

/// R246 — handle for a queryable declared through
/// [`Session::declare_queryable`] / [`Session::declare_queryable_aliased`].
/// Responder-side mirror of [`Subscriber`]. Holds the
/// [`QueryableId`] returned by
/// [`crate::query::QueryableRegistry::register_with_locality`]
/// so [`Drop`] can auto-unregister.
///
/// `!Clone` by construction for the same reason as [`Subscriber`]:
/// the underlying id is a unique handle; cloning would race two
/// drops to unregister the same id.
///
/// `#[non_exhaustive]`. Construct only through
/// [`Session::declare_queryable`] / [`Session::declare_queryable_aliased`].
///
/// R311r — type-ungated. The struct, impl, and Drop are always defined
/// so the `Session::declare_queryable{_aliased}` Result-form signature
/// compiles regardless of feature state; a feature-OFF call returns
/// `Err(QueryableAliasError::FeatureDisabled)` without ever
/// constructing this handle. Drop calls `observer.queryables.unregister`
/// — unconditionally available after R311r observer field ungate.
// R311cu — R267 helper cascade. Same pattern as Subscriber: `!Clone`
// by construction; Drop is generic via R::with_mutex_mut.
/// R3062 -- send ONE staged reply on the wire, as the descriptor of its buffer when it is one and
/// the face negotiated shared memory, and as bytes otherwise. The one place a staged reply
/// leaves for a peer, shared by the deferred handler job and by a query a handler kept
/// ([`HeldQuery`]), so the two cannot answer differently.
///
/// The reference taken for the receiver (see `QueryReply::into_response_shm`) is committed only
/// when the link took the frame: a send that is refused returns it with the reservation's drop,
/// where the old fire-and-forget would have left the chunk pinned for good.
#[cfg(feature = "query-queryable")]
pub(super) fn send_staged_reply<R: SessionRuntime, T: TimeSource>(
    actions: &SessionLinkActions<R, T>,
    reply: wz_session_core::query::QueryReply,
) {
    #[cfg(feature = "transport-shm")]
    if let Ok((response, reservation)) =
        reply.into_response_shm(|protocol| actions.shm_admits(protocol))
    {
        // The egress policy is asked BEFORE the send, not inside it: a reply the policy denies
        // has to give back the reference it reserved for its receiver, which the send would
        // report as taken (a denied reply is consumed, not refused). Dropping the reservation
        // is what returns it.
        let Some(response) = actions.reply_egress_verdict(response) else {
            drop(reservation);
            return;
        };
        let left = actions.send_response_admitted(response).is_ok();
        if let (true, Some(reservation)) = (left, reservation) {
            reservation.commit();
        }
    }
    #[cfg(not(feature = "transport-shm"))]
    if let Ok(response) = reply.into_response() {
        actions.send_response(response);
    }
}

/// R311li — the type-erased user handler a deferred queryable's cell
/// holds: erased at registration so the [`Queryable`] handle has a
/// nameable cell type (the [`Subscriber`] / [`DeclListener`]
/// convention).
#[cfg(feature = "query-queryable")]
pub(super) type BoxedQueryHandler =
    Box<dyn FnMut(&dyn QueryView, &mut dyn ReplyOut) + Send + 'static>;

/// R311li — the per-queryable deferred-fire cell (take-call-restore
/// with the lossless backlog; see [`wz_session_core::deferred_fire`]).
/// The registry-installed staging sink fires against it;
/// [`Queryable::undeclare`] / `Drop` kill it so a staged-but-undrained
/// query never reaches a removed queryable's handler.
#[cfg(feature = "query-queryable")]
pub(super) type QueryHandlerCell<R> =
    wz_session_core::deferred_fire::DeferredListenerCell<R, BoxedQueryHandler>;

/// R311li — owned copy of one matched inbound query, staged for the
/// deferred handler job (a deferred fire outlives the dispatch
/// borrow). The job rebuilds a [`crate::query_sink::BorrowedQuery`]
/// over these fields when it runs the handler.
#[cfg(feature = "query-queryable")]
struct OwnedQueryEvent {
    keyexpr: String,
    parameters: Option<Vec<u8>>,
    // The attachment, and R311y248's querier VALUE ext (payload + encoding), kept so
    // the deferred handler can read them at drain time (the borrowed view is gone by
    // then). Held as the shareable type: when the view held them so (a range of the
    // frame the query arrived in, or a chunk of shared memory, R3061) this is a second
    // reference to that storage and not a copy of the bytes, and `*_lent` says so; a
    // view that only borrows them is copied here, once, as it always was.
    attachment: Option<wz_session_core::link::RxBytes>,
    attachment_lent: bool,
    payload: Option<wz_session_core::link::RxBytes>,
    payload_lent: bool,
    source_info: Option<SourceInfo>,
    encoding: Option<EncodingHint>,
    rid: wz_session_core::wire_id::RequestId,
    is_local: bool,
    // R2594 — the query's QoS, copied out for the same reason as every field
    // above: the deferred job rebuilds the responder after the borrowed view
    // is gone, and every reply it stages inherits this value.
    qos: wz_session_core::sample::QosLevel,
    // The timestamp stack the query carried, which the handler reads at drain time.
    #[cfg(feature = "pubsub-ts-stack")]
    ts_stack: Option<wz_session_core::ts_stack::TsStack>,
}

#[cfg(feature = "query-queryable")]
impl OwnedQueryEvent {
    /// Keep what `view` holds past its borrow: the parameters and the key
    /// expression are copied (selector text, a few dozen bytes), the value and the
    /// attachment are taken as the shareable bytes the view holds them in, or copied
    /// when it only borrows them.
    fn from_view(view: &dyn QueryView) -> Self {
        use wz_session_core::link::RxBytes;
        let query = wz_session_core::value_records::QueryRef::of(view);
        let hold = |shared: Option<&RxBytes>, borrowed: Option<&[u8]>| match shared {
            Some(shared) => (Some(shared.clone()), true),
            None => (borrowed.map(|bytes| RxBytes::from(bytes.to_vec())), false),
        };
        let (attachment, attachment_lent) = hold(query.attachment_shared, query.attachment);
        let (payload, payload_lent) = hold(query.payload_shared, query.payload);
        Self {
            keyexpr: query.keyexpr.to_string(),
            parameters: query.parameters.map(<[u8]>::to_vec),
            attachment,
            attachment_lent,
            payload,
            payload_lent,
            source_info: query.source_info.cloned(),
            encoding: query.encoding.map(EncodingHint::of),
            rid: query.rid,
            is_local: query.is_local,
            qos: query.qos,
            #[cfg(feature = "pubsub-ts-stack")]
            ts_stack: query.ts_stack.cloned(),
        }
    }

    /// The event as a borrowed query, for the handler to read.
    fn borrowed(&self) -> crate::query_sink::BorrowedQuery<'_> {
        crate::query_sink::BorrowedQuery {
            keyexpr: &self.keyexpr,
            parameters: self.parameters.as_deref(),
            attachment: self.attachment.as_deref(),
            source_info: self.source_info.as_ref(),
            payload: self.payload.as_deref(),
            encoding: self.encoding.as_ref(),
            rid: self.rid,
            is_local: self.is_local,
            qos: self.qos,
        }
    }

    /// The event as a query that LENDS the value and the attachment, when the view
    /// it was taken from held either shareable (R3061): the handler is then told so
    /// through [`QueryView::payload_shared`] and [`QueryView::attachment_shared`],
    /// as it would be had it been called in the dispatcher's own borrow. `None` when
    /// neither was, and the handler is given [`Self::borrowed`] as it always was.
    fn lent(&self) -> Option<crate::query_sink::SharedQuery<'_>> {
        #[cfg(feature = "pubsub-ts-stack")]
        let carries_stack = self.ts_stack.is_some();
        #[cfg(not(feature = "pubsub-ts-stack"))]
        let carries_stack = false;
        (self.payload_lent || self.attachment_lent || carries_stack).then(|| {
            crate::query_sink::SharedQuery {
                base: self.borrowed(),
                value: self.payload.as_ref().filter(|_| self.payload_lent),
                attachment: self.attachment.as_ref().filter(|_| self.attachment_lent),
                #[cfg(feature = "pubsub-ts-stack")]
                ts_stack: self.ts_stack.as_ref(),
            }
        })
    }
}

/// The clock a queryable's plain replies are stamped with, by the `reply-auto-timestamp` policy:
/// the node's `clock` when the policy is on and the queryable stamps (`stamps`, its declaration's
/// choice, whose default is the `entity-timestamp-opt-in` policy's), and none otherwise. One place
/// decides it, so the two ways a queryable is declared cannot answer differently.
#[cfg(feature = "query-queryable")]
fn reply_clock_for(
    policy: &wz_session_core::policy::SessionPolicy,
    stamps: bool,
    clock: &crate::node_clock::NodeHlc,
) -> Option<crate::node_clock::NodeHlc> {
    (policy.reply_auto_timestamp() && stamps).then(|| clock.clone())
}

impl<R: SessionRuntime, T: TimeSource, Tp: TransportState<R, T>> Session<R, T, Tp> {
    /// R311li — build the deferred cell + the staging sink one
    /// `declare_queryable{_aliased}` call installs in the registry: the
    /// sink copies the matched query out (owned) and stages one queue
    /// job; the job runs the user handler OUTSIDE the observer lock
    /// over a [`wz_session_core::query::QueryResponder`] bound to a
    /// [`wz_session_core::reply_pass::ReplyPass`], which routes each
    /// reply by query origin as the handler makes it — wire queries
    /// emit it on the transport's route (the
    /// [`Self::dispatch_iteration_event_with`] SSOT emits the matching
    /// ResponseFinal after the drain, so Reply-before-Final holds),
    /// local queries deliver it into the local reply registry (whose
    /// own deferred reply fires drain in the same pass). No count of
    /// rows bounds how many replies one query has, as zenoh-pico's
    /// queryable sends each at the call; the payload bound still
    /// refuses a longer one. The handler signature is unchanged —
    /// deferral is invisible at the type level.
    ///
    /// The wire-reply leg answers on the transport's route
    /// ([`TransportState::reply_route`]): the unicast link's actions, or the group's
    /// producer. It used to take the unicast actions and live on the unicast block alone, so a
    /// multicast session had no deferred queryable; the route is the only part that differs, and
    /// both transports now build this one sink (open-debt item 913).
    ///
    /// `stamps` is whether the queryable stamps, as the session resolved the declaration's option
    /// from its snapshot ([`QueryableOptions::stamp_timestamp_by`]). Under the
    /// `reply-auto-timestamp` policy a queryable that stamps has its plain replies stamped with
    /// this node's clock as they are staged
    /// ([`wz_session_core::query::QueryResponder::with_reply_clock`]); one that does not stamp,
    /// and every queryable with the policy off, has none stamped.
    #[cfg(feature = "query-queryable")]
    pub(super) fn deferred_query_sink(
        &self,
        stamps: bool,
        handler: impl FnMut(&dyn QueryView, &mut dyn ReplyOut) + Send + 'static,
    ) -> (
        QueryHandlerCell<R>,
        impl FnMut(&dyn QueryView, &mut dyn ReplyOut) + Send + 'static,
    )
    where
        Tp: 'static,
        <Tp as TransportState<R, T>>::Payload: Send + Sync,
        <Tp as TransportState<R, T>>::ReplyRoute: Send + 'static,
    {
        let route = Tp::reply_route(&self.transport);
        let erased: BoxedQueryHandler = Box::new(handler);
        let cell: QueryHandlerCell<R> =
            wz_session_core::deferred_fire::DeferredListenerCell::new(erased);
        let queue = self.fires.clone();
        let cell_for_sink = cell.clone();
        let observer = self.observer.clone();
        let session = self.downgrade();
        // The clock a reply is stamped with: this session's own, shared with every other
        // consumer of it (`Session::node_hlc`), and held only where the policy asks for it.
        let reply_clock = reply_clock_for(&self.policy, stamps, &self.node_hlc);
        // The payload bound a job's replies are held to: the session's, read without the
        // observer's lock, since the job runs outside it.
        let reply_bounds = self.reply_bounds;
        // How the session reads which reply keys a query accepts, read as the bound is.
        let reply_keys = self.reply_keys;
        let sink = move |view: &dyn QueryView, _out: &mut dyn ReplyOut| {
            // The registry-provided responder (`_out`, bound to the
            // observer's pending_replies) is deliberately unused: the
            // deferred handler's replies leave from its job, each as it
            // is made, and the registry's Final trigger keys on the MATCH
            // count (R311li), not on staged replies.
            let owned = OwnedQueryEvent::from_view(view);
            let cell = cell_for_sink.clone();
            let observer = observer.clone();
            // A query a face of a node whose faces share the half offers is answered on that face's
            // link, whichever session registered the row (`arrival`), and its handler is run
            // with that face as the one the query arrived on, so an escape holds it there.
            // The session's own query is answered into its own pending GET, wherever it is asked.
            let arrival = if owned.is_local {
                None
            } else {
                super::arrival::arrival(|face: &Self| {
                    (Tp::reply_route(&face.transport), face.downgrade())
                })
            };
            let (route, arrived) = match arrival {
                Some((route, face)) => (route, Some(face)),
                None => (route.clone(), None),
            };
            let reply_clock = reply_clock.clone();
            // A local GET's Final must follow this job's replies whichever
            // thread runs the job: taken here, inside the query's own loopback
            // window, and released when the job ends. See `HandlerJobHold`.
            let job_hold = if owned.is_local {
                session
                    .upgrade()
                    .map(|session| session.hold_for_handler_job(owned.rid))
            } else {
                None
            };
            cell.stage(&queue, move |handler| {
                // Held for the whole job and released at its end, after the replies
                // below have been delivered to the requester: a job that ends any
                // other way (unrun, or unwinding) drops it and releases it as a
                // held query that is let go of is.
                let job_hold = job_hold;
                let borrowed = owned.borrowed();
                // R3061 -- lent as the buffer when the query held it as one.
                let shared_view = owned.lent();
                let view: &dyn QueryView = match &shared_view {
                    Some(shared) => shared,
                    None => &borrowed,
                };
                // Each reply leaves as the handler makes it. The job holds no lock of the
                // session, so nothing has to wait for one to be let go, and a stage here would
                // bound how many replies one query may have by rows that keep none of them past
                // the call. The Finals still follow them: a local query's is released at the end
                // of this job, and a wire query's is staged by the dispatch behind it.
                let local = owned.is_local;
                let mut replies = wz_session_core::reply_pass::ReplyPass::new(
                    reply_bounds,
                    |parts: wz_session_core::reply_stage::ReplyParts<'_>| {
                        let reply = wz_session_core::query::QueryReply::from_parts(&parts);
                        if local {
                            // Loopback origin: into the local reply registry (the requester's
                            // pending entry). The reply plane's own deferred fires staged here
                            // drain in the same outer pass.
                            let inbound: crate::reply::InboundReply = reply.into();
                            R::with_mutex_mut(&observer, |obs| {
                                obs.face().replies.deliver_local_reply(&inbound);
                            });
                        } else {
                            // Wire origin: onto the route the query came in on; the dispatch
                            // SSOT emits the ResponseFinal after the drain.
                            route.send_reply(reply);
                        }
                    },
                );
                {
                    // R311y834 — the DEFERRED job runs the handler outside
                    // the observer lock, so it rebuilds the responder and
                    // must rebuild its acceptance policy from the SAME
                    // query it captured. Reading it off `owned.parameters`
                    // rather than carrying a flag keeps this path and the
                    // in-lock dispatcher on one derivation.
                    let mut responder = wz_session_core::query::QueryResponder::new(
                        owned.rid,
                        owned.keyexpr.clone(),
                        wz_session_core::reply_acceptance::ReplyKeyExpr::from_parameter_bytes_in(
                            reply_keys,
                            owned.parameters.as_deref(),
                        ),
                        owned.qos,
                        &mut replies,
                    );
                    if let Some(clock) = &reply_clock {
                        responder.with_reply_clock(clock);
                    }
                    match arrived.as_ref().and_then(|face| face.upgrade()) {
                        Some(face) => {
                            super::arrival::arriving(&face, || handler(view, &mut responder));
                        }
                        None => super::arrival::apart(|| handler(view, &mut responder)),
                    }
                }
                // The Final this job owes is staged behind those replies, and taken by the
                // loop that runs the job once the job has returned: a drain made here would
                // run the requester's callbacks inside the call of this handler's cell.
                if let Some(hold) = job_hold {
                    hold.release_within_job();
                }
            });
        };
        (cell, sink)
    }
}

/// R311ow — the type-erased wire retraction a ROUTED queryable carries, the
/// queryable sibling of
/// [`SubscriberRetraction`](crate::session::subscriber::SubscriberRetraction).
/// `Session<_, _, Unicast>::declare_queryable` emitted a
/// `Declare(DeclQueryable)` to announce the queryable to the router, so on
/// teardown this closure emits the matching `Declare(UndeclQueryable)` (RAII),
/// capturing the unicast `SessionLinkActions` Arc + the wire queryable id.
/// Type-erased so the [`Queryable`] handle stays free of the wire-codec types
/// the captured `SessionLinkActions<R, T>` would otherwise name.
pub(super) type QueryableRetraction = Box<dyn FnMut() + Send + 'static>;

/// A session a query can be held on, whichever transport it came over: what a C ABI's
/// queryable is handed for each session it is declared on, and keeps for a handler that may
/// let its query escape (zenoh-pico's `z_query_take_from_loaned`, zenoh-c's `z_query_clone`).
/// The escape then holds the query on the session it arrived on, a link's or a group's
/// (open-debt item 913: the shims kept a unicast session, so a group query could not escape).
#[derive(Clone)]
#[non_exhaustive]
pub enum TokioQueryHolder {
    /// A unicast session: a face, or the local plane.
    Unicast(super::TokioSession),
    /// A multicast session: a group.
    #[cfg(feature = "transport-multicast")]
    Group(super::TokioMulticastSession),
}

impl TokioQueryHolder {
    /// The face the query whose handler runs on this thread arrived on, when the queryable is a
    /// row of an application half the faces of one node share: the session an escape holds the
    /// query on, in place of the one the row was registered through. `None` for a query of a
    /// session alone, and for the session's own.
    #[cfg(feature = "query-queryable")]
    pub fn arrived() -> Option<Self> {
        super::arrival::arrival(|face: &super::TokioSession| Self::Unicast(face.clone()))
    }

    /// Keep the query `view` describes past its handler, on this session; see
    /// [`Session::hold_query`].
    #[cfg(feature = "query-queryable")]
    pub fn hold_query(&self, view: &dyn QueryView) -> TokioHeldQuery {
        match self {
            Self::Unicast(session) => TokioHeldQuery::Unicast(session.hold_query(view)),
            #[cfg(feature = "transport-multicast")]
            Self::Group(session) => TokioHeldQuery::Group(session.hold_query(view)),
        }
    }
}

#[non_exhaustive]
pub struct Queryable<R: SessionRuntime = TokioRuntime, T: TimeSource = TokioTime> {
    // R311ek — `observer` is read only by the `query-queryable`-gated
    // observer-unregister in `undeclare` / `Drop`; the handle is only
    // ever constructed inside the same gate (`declare_queryable` returns
    // `Err(FeatureDisabled)` otherwise), so a `query-queryable`-off build
    // would carry this field unread. Gating it on the feature keeps the
    // struct dead-code-clean under `deny(warnings)` without an `#[allow]`.
    // It is the observer and not the session, as a `Subscriber`'s is, so a
    // multicast session's queryable is the same handle (open-debt item 913).
    #[cfg(feature = "query-queryable")]
    pub(super) observer: Arc<<R as Runtime>::Mutex<ApplicationLayerObserver>>,
    // R311ek — `PhantomData` keeps the `T` type parameter live (no field
    // carries it), and with `query-queryable` off `R` too. PhantomData fields
    // are exempt from the dead-code lint, so this composes under
    // `deny(warnings)`.
    pub(super) _marker: core::marker::PhantomData<(R, T)>,
    pub(super) id: QueryableId,
    pub(super) keyexpr: String,
    pub(super) options: QueryableOptions,
    /// R311li — the deferred-fire cell holding the user handler (the
    /// registry-installed sink only stages; the drain runs the handler
    /// outside the observer lock — the R311lf lock-free callback
    /// invariant on the queryable plane). Gated like the `session`
    /// field: the handle is only constructed under the feature.
    #[cfg(feature = "query-queryable")]
    pub(super) cell: QueryHandlerCell<R>,
    /// R311lo — RAII disarm flag. [`Self::undeclare`] runs the teardown
    /// once and clears this so the natural [`Drop`] frees the owned
    /// fields (keyexpr String, the Session Arc clone, the handler cell
    /// Arc) instead of the prior `mem::forget(self)` leaking them.
    /// Unconditional (the OFF build never constructs a Queryable but the
    /// struct must compile). `true` at construction; `false` once
    /// teardown has run.
    pub(super) armed: bool,
    /// R311ow — the wire retraction for a ROUTED queryable; see
    /// [`QueryableRetraction`]. `Some` exactly when
    /// [`Session::declare_queryable`] emitted a `Declare(DeclQueryable)` to
    /// announce this queryable to the router (`query-queryable` +
    /// `declare-queryable` AND `options.allowed_origin.allows_remote()`), so the
    /// retraction exists precisely when there is something to retract — the
    /// emit/retract pairing is unrepresentable-by-construction, not a runtime
    /// flag. `None` for a session-local queryable (no wire announce) or a build
    /// without the `declare-queryable` codec, mirroring zenoh-pico's
    /// `_z_undeclare_queryable` gating the `UndeclQueryable` emit on
    /// `_z_locality_allows_remote` (`vendor/zenoh-pico/src/net/primitives.c:404`).
    /// Unconditional (read in every build by `teardown`, so it is not dead-code
    /// under `deny(warnings)` even on a `query-queryable`-off build).
    pub(super) retraction: Option<QueryableRetraction>,
}

impl<R: SessionRuntime, T: TimeSource> Queryable<R, T> {
    /// The stable id assigned by
    /// [`crate::query::QueryableRegistry::register_with_locality`].
    pub fn id(&self) -> QueryableId {
        self.id
    }

    /// The keyexpr the queryable was registered against. For
    /// [`Session::declare_queryable_aliased`] this is the resolved
    /// literal form.
    pub fn keyexpr(&self) -> &str {
        &self.keyexpr
    }

    /// Borrow the declared options.
    pub fn options(&self) -> &QueryableOptions {
        &self.options
    }

    /// Explicitly unregister this queryable. Consumes the handle so
    /// the [`Drop`] impl will not run a second time. Mirrors
    /// [`Subscriber::undeclare`].
    pub fn undeclare(mut self) -> bool {
        self.teardown()
    }

    /// R311lo — shared teardown for [`Self::undeclare`] + [`Drop`], the
    /// single source of the kill-then-unregister discipline (R311li
    /// previously kept the two bodies in lock-step by hand). Idempotent
    /// via `armed`: the first caller kills the deferred cell FIRST (so a
    /// query staged before this call but not yet drained is suppressed —
    /// the handler never observes a post-undeclare query; the requester
    /// still receives its registry-staged Final) then unregisters under
    /// the observer lock and disarms; a second call is a no-op. Returns
    /// whether THIS call removed the registry entry. `unregister` is
    /// panic-free, so a corrupted observer leaves the queryable
    /// registered rather than panicking — caller can re-`undeclare`.
    /// R311dz — the observer's `queryables` field gates on
    /// `query-queryable`; a build without it never constructs a
    /// Queryable (`declare_queryable` returns `Err(FeatureDisabled)`),
    /// so the off-branch is unreachable at runtime but must compile.
    fn teardown(&mut self) -> bool {
        if !self.armed {
            return false;
        }
        self.armed = false;
        #[cfg(feature = "query-queryable")]
        self.cell.kill();
        // R311ow — emit the wire `Declare(UndeclQueryable)` for a ROUTED
        // queryable BEFORE the local unregister, mirroring zenoh-pico's
        // `_z_undeclare_queryable` (`_z_send_undeclare` then
        // `_z_unregister_session_queryable`,
        // `vendor/zenoh-pico/src/net/primitives.c:404-417`). `Some` exactly when
        // `declare_queryable` announced this queryable to the router; a
        // session-local queryable (or a build without the declare-queryable
        // codec) has `None` and skips the wire emit, the same gating pico
        // applies via `_z_locality_allows_remote`. Read in every build so the
        // field is not dead-code under `deny(warnings)`. `take()` so the
        // `armed`-guarded second teardown cannot double-emit.
        if let Some(mut retract) = self.retraction.take() {
            retract();
        }
        #[cfg(feature = "query-queryable")]
        {
            retire_queryable::<R>(&self.observer, self.id)
        }
        #[cfg(not(feature = "query-queryable"))]
        {
            false
        }
    }
}

impl<R: SessionRuntime, T: TimeSource> Drop for Queryable<R, T> {
    fn drop(&mut self) {
        // R311lo — RAII teardown; disarmed after an explicit
        // `undeclare`, so this frees the owned fields without a second
        // unregister.
        let _ = self.teardown();
    }
}

/// Take queryable `id` out of `observer`'s registry, and re-judge what its going changes for the
/// matching listeners. Whether it was there.
#[cfg(feature = "query-queryable")]
pub(super) fn retire_queryable<R: SessionRuntime>(
    observer: &<R as Runtime>::Mutex<ApplicationLayerObserver>,
    id: QueryableId,
) -> bool {
    R::with_mutex_mut(observer, |observer| {
        let removed = observer.with_app(|app| app.queryables.unregister(id));
        // R311y797 — the undeclare twin of the declare-side
        // re-evaluation (pico `_z_write_filter_notify_queryable`
        // with `add = false` ->
        // `_z_write_filter_ctx_remove_local_match`,
        // `vendor/zenoh-pico/src/net/filtering.c:94-101`): dropping
        // the last local queryable must flip a querier's matching
        // status back to false. Runs even when `removed` is false —
        // an already absent id leaves the verdict unchanged, so the
        // re-evaluation fires nothing, and branching on it would
        // only add a way to skip it.
        #[cfg(all(feature = "declare-queryable", feature = "session-matching"))]
        {
            observer.with_parts(|app, face| {
                let queryables = &*app.queryables;
                app.remote_queryables
                    .reevaluate_matching(&*face.remote_queryables, &|c| {
                        c.matches_local(queryables)
                    });
            });
        }
        removed
    })
}

/// A queryable's row in the application half its session reaches, apart from what any link was
/// told of it ([`QueryableAnnouncement`]), as [`SubscriberRow`] is a subscriber's. Made by
/// [`Session::register_queryable_row`]; a build without `query-queryable` makes none.
///
/// Dropping the row stops its handler (a query staged and not run is not handed to it) and takes
/// the queryable out of the table, re-judging the matching listeners its going changes; it sends
/// nothing. A holder drops the row before the announcements made of it.
#[non_exhaustive]
pub struct QueryableRow<R: SessionRuntime = TokioRuntime> {
    #[cfg(feature = "query-queryable")]
    observer: Arc<<R as Runtime>::Mutex<ApplicationLayerObserver>>,
    #[cfg(feature = "query-queryable")]
    cell: QueryHandlerCell<R>,
    id: QueryableId,
    keyexpr: String,
    options: QueryableOptions,
    _marker: core::marker::PhantomData<R>,
}

impl<R: SessionRuntime> QueryableRow<R> {
    #[cfg(all(feature = "transport-unicast", feature = "query-queryable"))]
    pub(super) fn new(
        observer: Arc<<R as Runtime>::Mutex<ApplicationLayerObserver>>,
        cell: QueryHandlerCell<R>,
        id: QueryableId,
        keyexpr: String,
        options: QueryableOptions,
    ) -> Self {
        Self {
            observer,
            cell,
            id,
            keyexpr,
            options,
            _marker: core::marker::PhantomData,
        }
    }

    /// The id the table gave the row, which every link is told the queryable under.
    pub fn id(&self) -> QueryableId {
        self.id
    }

    /// The literal key the row answers.
    pub fn keyexpr(&self) -> &str {
        &self.keyexpr
    }

    /// The options the row was registered with.
    pub fn options(&self) -> &QueryableOptions {
        &self.options
    }
}

impl<R: SessionRuntime> Drop for QueryableRow<R> {
    fn drop(&mut self) {
        #[cfg(feature = "query-queryable")]
        {
            self.cell.kill();
            let _ = retire_queryable::<R>(&self.observer, self.id);
        }
    }
}

/// What one link was told of a [`QueryableRow`]: dropping it sends the link the retraction and
/// leaves the row registered. A queryable the link was not told of (one local to the session, or
/// a build without the declaration codec) holds no retraction and sends nothing. Made by
/// [`Session::announce_queryable_row`].
#[non_exhaustive]
pub struct QueryableAnnouncement {
    retraction: Option<QueryableRetraction>,
}

impl QueryableAnnouncement {
    #[cfg(all(feature = "transport-unicast", feature = "query-queryable"))]
    pub(super) fn new(retraction: Option<QueryableRetraction>) -> Self {
        Self { retraction }
    }
}

impl Drop for QueryableAnnouncement {
    fn drop(&mut self) {
        if let Some(mut retract) = self.retraction.take() {
            retract();
        }
    }
}

/// R246 / R311ow — typed error returned by
/// [`Session::declare_queryable_aliased`]. `transport-unicast`-gated (it names
/// [`OutboundKeyexprError`] and the aliased declare lives on
/// `impl Session<R, T, Unicast>`). Structurally identical to
/// [`SubscribeAliasError`]: the alias resolution can miss (`UnknownMapping`),
/// and — since R311ow routed the aliased queryable by delegating to the
/// emitting literal [`Session::declare_queryable`] — the wire
/// `Declare(DeclQueryable)` can fail the same way as the literal path. Those
/// reject variants are projected verbatim from [`QueryableError`] via the
/// [`From`] impl below, so the literal and aliased routed-queryable paths share
/// ONE error surface (SSOT) rather than diverging. R311r had type-ungated this
/// enum while `declare_queryable` was still a local-only wire-no-op; R311ow
/// re-gates it on `transport-unicast` now that it names the unicast-only
/// outbound-keyexpr gate type, mirroring the subscriber re-gate in R311ou.
#[cfg(feature = "transport-unicast")]
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum QueryableAliasError {
    /// No prior `send_declare_keyexpr` registered this id on the
    /// outbound mapping table (or a later `send_undeclare_kexpr`
    /// retracted it before the declare_queryable_aliased call).
    UnknownMapping(wz_session_core::wire_id::ExprId),
    /// R311ow — the resolved keyexpr (`outbound_mapping[id] || inline_suffix`)
    /// failed the R300 outbound pico-safety gate. Projected from
    /// [`QueryableError::InvalidKeyexpr`]; the local registration was rolled
    /// back, so no orphan queryable lingers.
    InvalidKeyexpr(OutboundKeyexprError),
    /// R311ow — the resolved keyexpr exceeded the bounded-codec capacity.
    /// Projected from [`QueryableError::ExceedsCapacity`].
    ExceedsCapacity,
    /// R311r / R311ow — a feature needed for this declare is OFF at compile
    /// time: either `query-queryable` (no local registry — the
    /// [`Session::declare_queryable_aliased`] cfg-off arm) or the
    /// `declare-queryable` send-seam codec (projected from
    /// [`QueryableError::FeatureDisabled`]). Caller must feature-detect at the
    /// consumer-crate level before relying on queryable callbacks.
    FeatureDisabled,
    /// R311ow — the transport is not currently accepting sends (link released /
    /// reconnecting). Projected from [`QueryableError::TransportUnavailable`].
    TransportUnavailable,
    /// R2238 — the fragment chain carrying this aliased DECLARE was abandoned
    /// mid-flight. Projected from
    /// [`QueryableError::FragmentChainAbandoned`].
    FragmentChainAbandoned,
    /// The session's queryable registry refused the local registration, and
    /// nothing was announced. Projected from [`QueryableError::Refused`].
    Refused(RegisterError),
}

#[cfg(feature = "transport-unicast")]
impl From<QueryableError> for QueryableAliasError {
    fn from(e: QueryableError) -> Self {
        match e {
            QueryableError::InvalidKeyexpr(inner) => QueryableAliasError::InvalidKeyexpr(inner),
            QueryableError::ExceedsCapacity => QueryableAliasError::ExceedsCapacity,
            QueryableError::FeatureDisabled => QueryableAliasError::FeatureDisabled,
            QueryableError::TransportUnavailable => QueryableAliasError::TransportUnavailable,
            QueryableError::FragmentChainAbandoned => QueryableAliasError::FragmentChainAbandoned,
            QueryableError::Refused(refusal) => QueryableAliasError::Refused(refusal),
        }
    }
}

#[cfg(feature = "transport-unicast")]
impl std::fmt::Display for QueryableAliasError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            QueryableAliasError::UnknownMapping(id) => write!(
                f,
                "QueryableAliasError: mapping id {id} not present in outbound table; \
                 call SessionLinkActions::send_declare_keyexpr({id}, …) first"
            ),
            QueryableAliasError::InvalidKeyexpr(e) => write!(
                f,
                "QueryableAliasError: resolved keyexpr failed the outbound pico-safety gate: {e}"
            ),
            QueryableAliasError::ExceedsCapacity => write!(
                f,
                "QueryableAliasError: resolved keyexpr exceeds the bounded-codec capacity \
                 (MAX_KEYEXPR_BYTES)"
            ),
            QueryableAliasError::FeatureDisabled => write!(
                f,
                "QueryableAliasError: a feature needed for the queryable declare \
                 (query-queryable or declare-queryable) is OFF at compile time"
            ),
            QueryableAliasError::TransportUnavailable => write!(
                f,
                "QueryableAliasError: transport not accepting sends (link released / reconnecting)"
            ),
            QueryableAliasError::FragmentChainAbandoned => write!(
                f,
                "QueryableAliasError: the session's fragment TX budget ran out while \
                 emitting this DECLARE's chain, so it was abandoned; nothing was \
                 cached — re-declare once the budget is refilled"
            ),
            QueryableAliasError::Refused(refusal) => write!(
                f,
                "QueryableAliasError: the session refused the queryable: {refusal}"
            ),
        }
    }
}

#[cfg(feature = "transport-unicast")]
impl std::error::Error for QueryableAliasError {}

/// R311ow — typed error from the routed (emitting) [`Session::declare_queryable`].
/// Mirrors zenoh-pico's `z_result_t` return from `_z_register_queryable`
/// (`vendor/zenoh-pico/src/net/primitives.c:320`): the local registration
/// can be refused ([`Self::Refused`]), and the wire `Declare(DeclQueryable)`
/// that announces the queryable to the router can fail. The queryable sibling of
/// [`SubscribeError`]. There is no `UnknownMapping` variant: the literal
/// `declare_queryable` never resolves a mapping id (only
/// [`Session::declare_queryable_aliased`] does, and a miss there maps to
/// [`QueryableAliasError::UnknownMapping`]) — making the literal path's error
/// surface unable to express a reject it can never produce. There is no
/// `RequiresUnicast` variant either: `declare_queryable` lives on
/// `impl Session<R, T, Unicast>`, so a multicast call is a compile error, not a
/// runtime reject (typestate makes the transport mismatch unrepresentable).
///
/// `transport-unicast`-gated: it names [`OutboundKeyexprError`] (the
/// `transport-unicast`-gated R300 gate type) and is returned only by the
/// unicast `Session::declare_queryable`.
#[cfg(feature = "transport-unicast")]
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum QueryableError {
    /// R300 — the keyexpr failed the outbound pico-safety gate: either
    /// non-canonical per the zenoh keyexpr grammar, OR matching the R299 bug #3
    /// SIGABRT pattern family. The wire bytes never left; the local
    /// registration was rolled back so no orphan queryable lingers.
    InvalidKeyexpr(OutboundKeyexprError),
    /// W3 — the literal keyexpr exceeded the declared bounded-codec capacity
    /// (`MAX_KEYEXPR_BYTES`) while copying into the no-alloc owned DECLARE
    /// mirror, so no wire bytes were emitted. The local registration was
    /// rolled back.
    ExceedsCapacity,
    /// R311g1 — a feature needed for the queryable declare is disabled on this
    /// build: either `query-queryable` (the registry — the
    /// [`Session::declare_queryable`] cfg-off arm) or the `declare-queryable`
    /// send-seam codec. The signature stays available (signature-stability) but
    /// the queryable cannot be installed / announced.
    FeatureDisabled,
    /// F2 — the transport is not currently accepting data sends (link released
    /// or reconnecting; Established not re-entered). The DECLARE was not
    /// emitted; re-declare after the session re-establishes (zenoh-pico
    /// `_Z_ERR_TRANSPORT_NOT_AVAILABLE`).
    TransportUnavailable,
    /// R2238 (open-debt item 580) — the session's fragment TX budget ran out
    /// while this DECLARE's chain was being emitted, so it was abandoned.
    ///
    /// ⚠ Kept apart from [`Self::ExceedsCapacity`], which the codec and
    /// reassembly bounds share because both mean "too large to send; NO WIRE
    /// BYTES EMITTED, and nothing cached". Only the second half differs here
    /// and it is the half a caller acts on: fragments may already be on the
    /// wire, followed by a `0x3 Drop` stop fragment telling the peer to
    /// discard them. Nothing was cached either way, so re-declaring once the
    /// budget is refilled is the repair.
    FragmentChainAbandoned,
    /// The session's queryable registry refused the local registration
    /// ([`RegisterError`]): it holds the quota its creator stated
    /// (`MAX_QUERYABLES`) or its capacity, or the declaration ids are spent.
    /// Nothing was registered and nothing announced.
    Refused(RegisterError),
}

#[cfg(feature = "transport-unicast")]
impl std::fmt::Display for QueryableError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            QueryableError::InvalidKeyexpr(e) => {
                write!(
                    f,
                    "QueryableError: keyexpr failed the outbound pico-safety gate: {e}"
                )
            }
            QueryableError::ExceedsCapacity => write!(
                f,
                "QueryableError: keyexpr exceeds the bounded-codec capacity (MAX_KEYEXPR_BYTES)"
            ),
            QueryableError::FeatureDisabled => write!(
                f,
                "QueryableError: a feature needed for the queryable declare \
                 (query-queryable or declare-queryable) is disabled on this build"
            ),
            QueryableError::TransportUnavailable => write!(
                f,
                "QueryableError: transport not accepting sends (link released / reconnecting)"
            ),
            QueryableError::FragmentChainAbandoned => write!(
                f,
                "QueryableError: the session's fragment TX budget ran out while \
                 emitting this DECLARE's chain, so it was abandoned (a 0x3 Drop \
                 stop fragment followed any fragments already sent); nothing was \
                 cached — re-declare once the budget is refilled"
            ),
            QueryableError::Refused(refusal) => write!(
                f,
                "QueryableError: the session refused the queryable: {refusal}"
            ),
        }
    }
}

#[cfg(feature = "transport-unicast")]
impl std::error::Error for QueryableError {}

#[cfg(all(test, feature = "query-queryable"))]
mod tests {
    use super::*;
    use crate::query_sink::{BorrowedQuery, SharedQuery};
    use wz_session_core::link::RxBytes;

    fn borrowed<'a>(value: &'a [u8], attachment: &'a [u8]) -> BorrowedQuery<'a> {
        BorrowedQuery {
            keyexpr: "demo/q",
            parameters: Some(b"a=1"),
            attachment: Some(attachment),
            source_info: None,
            payload: Some(value),
            encoding: None,
            rid: 3,
            is_local: false,
            qos: wz_session_core::sample::QosLevel::DEFAULT,
        }
    }

    /// A staged event keeps what a view holds shareable as a second reference to the
    /// same storage and lends it again at drain time: the bytes are the view's own,
    /// at the same address, and the handler is told they are lent. The value and
    /// the attachment are different buffers, so one answered in place of the other
    /// cannot pass.
    #[test]
    fn a_staged_query_keeps_the_value_and_the_attachment_the_view_lent() {
        let value = RxBytes::lend(b"the value".to_vec());
        let attachment = RxBytes::lend(b"the attachment".to_vec());
        let view = SharedQuery {
            base: borrowed(value.as_slice(), attachment.as_slice()),
            value: Some(&value),
            attachment: Some(&attachment),
            #[cfg(feature = "pubsub-ts-stack")]
            ts_stack: None,
        };

        let event = OwnedQueryEvent::from_view(&view);

        let lent = event.lent().expect("both were lent, so the event lends");
        let kept_value = lent.payload_shared().expect("the value is lent");
        let kept_attachment = lent.attachment_shared().expect("the attachment is lent");
        assert_eq!(
            kept_value.as_ptr(),
            value.as_ptr(),
            "not a copy of the value"
        );
        assert_eq!(
            kept_attachment.as_ptr(),
            attachment.as_ptr(),
            "not a copy of the attachment"
        );
        assert_eq!(lent.payload(), Some(&b"the value"[..]));
        assert_eq!(lent.attachment(), Some(&b"the attachment"[..]));
    }

    /// A view that only borrows is copied once, as it always was, and the event
    /// then lends nothing: it must not claim storage it does not share.
    #[test]
    fn a_staged_query_copies_what_the_view_only_borrows_and_lends_nothing() {
        let value = b"the value".to_vec();
        let attachment = b"the attachment".to_vec();
        let view = borrowed(&value, &attachment);

        let event = OwnedQueryEvent::from_view(&view);

        assert!(event.lent().is_none(), "nothing was shared to lend");
        let kept = event.borrowed();
        assert_eq!(kept.payload, Some(&value[..]));
        assert_eq!(kept.attachment, Some(&attachment[..]));
        assert_ne!(kept.payload.map(<[u8]>::as_ptr), Some(value.as_ptr()));
        assert_ne!(
            kept.attachment.map(<[u8]>::as_ptr),
            Some(attachment.as_ptr())
        );
    }

    /// A staged query keeps every part a proven view hands, and the encoding as the parts the
    /// dispatcher read in the frame, even when the view under it holds no hint of it.
    #[test]
    fn a_staged_query_keeps_every_part_and_the_encoding_read_in_the_frame() {
        let value = b"the value".to_vec();
        let attachment = b"the attachment".to_vec();
        let source = SourceInfo::new(&[0x44; 8], 2, 9);
        let mut view = borrowed(&value, &attachment);
        view.source_info = Some(&source);
        view.is_local = true;
        let proven = wz_session_core::query_sink::ProvenQuery {
            inner: &view,
            peer: None,
            encoding: Some((11, Some(&b"schema"[..]))),
        };

        let event = OwnedQueryEvent::from_view(&proven);

        assert_eq!(event.keyexpr, "demo/q");
        assert_eq!(event.parameters.as_deref(), Some(&b"a=1"[..]));
        assert_eq!(event.rid, 3);
        assert!(event.is_local);
        assert_eq!(event.qos, wz_session_core::sample::QosLevel::DEFAULT);
        assert_eq!(event.source_info.as_ref(), Some(&source));
        assert_eq!(
            event.encoding,
            Some(EncodingHint {
                packed_id: 11,
                schema: Some(b"schema".to_vec()),
            })
        );
        let kept = event.borrowed();
        assert_eq!(kept.payload, Some(&value[..]));
        assert_eq!(kept.attachment, Some(&attachment[..]));
    }

    /// The clock reaches a queryable only when the policy is on AND the queryable stamps: the
    /// policy says the node may stamp what a handler left unstamped, and the declaration says
    /// whether this queryable takes part in stamping at all.
    #[test]
    fn a_queryable_gets_the_nodes_clock_only_when_the_policy_is_on_and_it_stamps() {
        use wz_session_core::policy::ReplyAutoTimestamp;
        use wz_session_core::policy_binding::PolicyValue;
        if ReplyAutoTimestamp::DOMAIN.is_singleton() {
            // The build allows one value: there is no other snapshot to compare.
            return;
        }
        let mut on = wz_session_core::policy::SessionPolicy::defaults();
        on.select_reply_auto_timestamp(ReplyAutoTimestamp::On)
            .expect("the domain holds both values");
        let mut off = on;
        off.select_reply_auto_timestamp(ReplyAutoTimestamp::Off)
            .expect("the domain holds both values");
        let clock = crate::node_clock::NodeHlc::disabled();

        assert!(reply_clock_for(&on, true, &clock).is_some());
        assert!(reply_clock_for(&on, false, &clock).is_none());
        assert!(reply_clock_for(&off, true, &clock).is_none());
        assert!(reply_clock_for(&off, false, &clock).is_none());
    }

    /// The two are independent: a view that lends only the attachment yields an
    /// event that lends only the attachment.
    #[test]
    fn a_staged_query_lends_only_what_the_view_lent() {
        let value = b"the value".to_vec();
        let attachment = RxBytes::lend(b"the attachment".to_vec());
        let view = SharedQuery {
            base: borrowed(&value, attachment.as_slice()),
            value: None,
            attachment: Some(&attachment),
            #[cfg(feature = "pubsub-ts-stack")]
            ts_stack: None,
        };

        let event = OwnedQueryEvent::from_view(&view);

        let lent = event.lent().expect("the attachment was lent");
        assert!(lent.payload_shared().is_none(), "the value was not");
        assert!(lent.attachment_shared().is_some());
    }
}
