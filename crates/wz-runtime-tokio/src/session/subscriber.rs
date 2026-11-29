// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Subscriber handle cluster split out of `session/mod.rs` (pure
//! refactor): [`SubscribeOptions`], the RAII [`Subscriber`] handle,
//! and [`SubscribeAliasError`]. The parent module re-exports these
//! via `pub use subscriber::*;` so the public path
//! `wz_runtime_tokio::session::Subscriber` is unchanged.

use super::*;
#[cfg(feature = "transport-unicast")]
use wz_session_core::row_callback::RowCallback as _;

/// R245 — options bundle for [`Session::declare_subscriber`].
/// Mirrors zenoh-pico's `z_subscriber_options_t`
/// (`vendor/zenoh-pico/include/zenoh-pico/api/types.h`) which
/// today carries only `allowed_origin`. `#[non_exhaustive]` so
/// future rounds add fields (e.g. `complete` for queryable-side
/// fast-path, or a callback-drop-sync handle) without an API break.
///
/// Construct via [`Self::default`] / [`Self::new`] plus optional
/// [`Self::with_allowed_origin`].
#[derive(Debug, Clone, Default)]
#[non_exhaustive]
pub struct SubscribeOptions {
    /// Subscriber-side locality predicate. `Any` (default) fires on
    /// every matching Sample regardless of origin; `Remote` fires
    /// only on wire-arrived Samples; `SessionLocal` fires only on
    /// loopback Samples (R227+
    /// [`wz_session_core::pubsub::LocalSubscribers::local_publish`]).
    pub allowed_origin: Locality,
    /// The key the retraction names, when it names one — see
    /// [`Self::with_retraction_naming`].
    retraction_key: Option<RetractionName>,
    /// Whether the callback sees the timestamp of a sample, when the declaration says: see
    /// [`Self::with_expose_timestamp`].
    expose_timestamp: Option<bool>,
    /// What a full delivery lane does, when the declaration says: see [`Self::with_overload`].
    overload: Option<wz_session_core::policy::SubscriberOverload>,
    /// The links the entity is limited to: see [`Self::with_links`].
    links: wz_session_core::link_restriction::RowLinks,
}

/// The key an entity's `Undeclare*` names beside its id, in the wire form it
/// is held under. Shared by [`SubscribeOptions`] and
/// [`crate::session::QueryableOptions`], whose retractions take the same shape,
/// and defined in session-core, which a C ABI over another engine also names.
pub use wz_session_core::declare_form::RetractionKey;

/// What a retraction names beside the entity's id, as the session keeps it until the entity's
/// drop sends it: the declaration's id and the rest of the entity's key, or `0` and the whole
/// key. The session keeps its own copy of the text a [`RetractionKey`] reads against the key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RetractionName {
    /// The declaration's id, `0` for the whole key.
    pub mapping_id: wz_session_core::wire_id::ExprId,
    /// What the retraction names after the id.
    pub suffix: String,
}

impl RetractionName {
    /// What `key` names of `keyexpr`, the entity's own key ([`RetractionKey::names`]).
    pub fn of(key: RetractionKey, keyexpr: &str) -> Self {
        let (mapping_id, rest) = key.names(keyexpr);
        Self {
            mapping_id,
            suffix: rest.into(),
        }
    }
}

impl SubscribeOptions {
    /// Limit the subscriber to the links `links` admits: a session that several faces open over one
    /// shared half lets it reach, and be told to, a peer only through a face whose link it names
    /// ([`crate::session::Session::set_face_link`]). Every link by default.
    pub fn with_links(mut self, links: wz_session_core::link_restriction::RowLinks) -> Self {
        self.links = links;
        self
    }

    /// The links the subscriber is limited to ([`Self::with_links`]).
    pub fn links(&self) -> wz_session_core::link_restriction::RowLinks {
        self.links
    }

    /// Default options — `allowed_origin = Locality::Any`, id-only retraction.
    pub fn new() -> Self {
        Self::default()
    }

    /// Pin the subscriber-side locality predicate.
    pub fn with_allowed_origin(mut self, locality: Locality) -> Self {
        self.allowed_origin = locality;
        self
    }

    /// Make the subscriber's `UndeclareSubscriber` carry `key` beside its id.
    ///
    /// Off by default because zenoh's session retracts by id alone; zenoh-pico
    /// attaches the key in every mode but client
    /// (`vendor/zenoh-pico/src/net/primitives.c` @
    /// `_z_wireexpr_t expr = _z_declared_keyexpr_alias_to_wire(&_Z_RC_IN_VAL(&s)->_key, zn);`).
    /// The two reference libraries disagree, so it is a declaring ABI's choice
    /// and not this session's — and the key is the ABI's too, since pico names
    /// the subscription's own key where it announced the caller's.
    pub fn with_retraction_naming(mut self, key: Option<RetractionName>) -> Self {
        self.retraction_key = key;
        self
    }

    /// See [`Self::with_retraction_naming`].
    pub fn retraction_key(&self) -> Option<&RetractionName> {
        self.retraction_key.as_ref()
    }

    /// Whether the callback sees the timestamp of the samples it is handed. When it does not,
    /// every sample reads as one with no timestamp (`SampleView::timestamp` and
    /// `timestamp_parts` answer `None`) and is the same in every other way.
    ///
    /// What a declaration that does not say gets is the `entity-timestamp-opt-in` policy of the
    /// session it is declared on ([`Self::expose_timestamp_by`]): the callback sees the timestamp
    /// when the policy is off, which is upstream's behaviour, and does not when the session makes
    /// taking part opt-in.
    pub fn with_expose_timestamp(mut self, expose: bool) -> Self {
        self.expose_timestamp = Some(expose);
        self
    }

    /// What the declaration says about the timestamp, or `None` when it leaves it to the session.
    pub fn expose_timestamp(&self) -> Option<bool> {
        self.expose_timestamp
    }

    /// Whether the callback sees the timestamp, on a session whose snapshot is `policy`.
    pub fn expose_timestamp_by(&self, policy: &wz_session_core::policy::SessionPolicy) -> bool {
        self.expose_timestamp
            .unwrap_or_else(|| wz_session_core::timestamp_visibility::exposed_by(policy))
    }

    /// What the delivery lane of an OFFLOADED subscriber does when it is full: `block` makes the
    /// session wait for room, so no sample is lost and a slow callback slows the session; `reject`
    /// refuses the sample, so the session is never held and the sample is lost and counted;
    /// `keep-latest` admits it and takes out the newest samples already queued until it fits, so
    /// the session is never held and the newest sample is the one that is kept. Only
    /// [`Session::declare_subscriber_offloaded`] reads it: a plain subscriber's callback runs inline
    /// and has no lane.
    ///
    /// What a declaration that does not say gets is the `subscriber-overload` policy of the
    /// session it is declared on ([`Self::overload_by`]), which is `block`, upstream's behaviour,
    /// unless the session's snapshot states `reject` or `keep-latest`.
    pub fn with_overload(mut self, overload: wz_session_core::policy::SubscriberOverload) -> Self {
        self.overload = Some(overload);
        self
    }

    /// What the declaration says a full lane does, or `None` when it leaves it to the session.
    pub fn overload(&self) -> Option<wz_session_core::policy::SubscriberOverload> {
        self.overload
    }

    /// What a full lane does, on a session whose snapshot is `policy`.
    pub fn overload_by(
        &self,
        policy: &wz_session_core::policy::SessionPolicy,
    ) -> wz_session_core::policy::SubscriberOverload {
        self.overload
            .unwrap_or_else(|| policy.subscriber_overload())
    }
}

/// R245 — handle for a subscription declared through
/// [`Session::declare_subscriber`] / [`Session::declare_subscriber_aliased`].
/// Holds the [`SubscriptionId`] returned by the underlying
/// [`crate::pubsub::SubscriberRegistry::register_with_locality`]
/// call so [`Drop`] can auto-unregister.
///
/// ## Lifetime
///
/// The subscription stays active as long as this handle is alive.
/// Dropping the handle auto-unregisters (RAII); calling
/// [`Self::undeclare`] explicitly is the early-unregister
/// alternative (consumes the handle so the `Drop` does not run
/// a second time).
///
/// `!Clone` by construction — the underlying `SubscriptionId` is a
/// unique handle; cloning would let two drops race to unregister
/// the same id, and the second would silently no-op. Callers
/// wanting "multiple subscriptions on the same keyexpr" should
/// call [`Session::declare_subscriber`] multiple times instead
/// (the registry supports duplicate-keyexpr subscribers and fires
/// each callback in registration order).
///
/// `#[non_exhaustive]`. Construct only through
/// [`Session::declare_subscriber`] / [`Session::declare_subscriber_aliased`].
// R311cu — R267 helper cascade. `!Clone` by construction (per doc);
// Drop is generic via R::with_mutex_mut (R311ct API) so per-profile
// poison-recovery semantics stay inside the runtime impl.
#[non_exhaustive]
pub struct Subscriber<R: SessionRuntime = TokioRuntime> {
    /// R311nf — the observer handle (was a full `Session<R, T>` clone). A
    /// `Subscriber` is transport-agnostic: it only unregisters from the
    /// observer's subscriber registry on teardown, so it depends on the
    /// observer alone, not the typed `Session<R, T, Tp>` (ISP). This dropped
    /// the unused `T: TimeSource` param the stored `Session` had dragged in,
    /// and lets a `Session<R, T, Multicast>` declare subscribers (B4) without
    /// the handle gaining a transport type param.
    pub(super) observer: Arc<<R as Runtime>::Mutex<ApplicationLayerObserver>>,
    /// The declaration order of the session that declared this subscriber
    /// (`SessionInner::declaration_order`): the teardown retires the subscription and sends its
    /// retraction under it, so the retraction is ordered against the declarations the drive loop
    /// decided and has not sent yet.
    pub(super) declaration_order:
        Arc<<R as Runtime>::Mutex<wz_session_core::owed_replies::OwedReplies>>,
    pub(super) id: SubscriptionId,
    pub(super) keyexpr: String,
    pub(super) options: SubscribeOptions,
    /// What the handle holds of the callback, which its teardown stops: the deferred cell of an
    /// exclusive one, or the latch of a shared one. Either way the row's sink never runs the
    /// callback under the observer lock.
    pub(super) callback: SubscriberCallback<R>,
    /// R311lo — RAII disarm flag. [`Self::undeclare`] runs the teardown
    /// once and clears this so the natural [`Drop`] frees the owned
    /// fields (keyexpr String, the Session Arc clone, the cell Arc)
    /// instead of the prior `mem::forget(self)` leaking them. `true` at
    /// construction; `false` once teardown has run.
    pub(super) armed: bool,
    /// R311ou — the wire retraction for a ROUTED subscriber; see
    /// [`SubscriberRetraction`]. `Some` exactly when
    /// [`Session::declare_subscriber`] emitted a `Declare(DeclSubscriber)` to
    /// announce this subscription to the router (unicast transport AND
    /// `options.allowed_origin.allows_remote()`), so the retraction exists
    /// precisely when there is something to retract — the emit/retract pairing
    /// is unrepresentable-by-construction, not a runtime flag. `None` for a
    /// session-local subscriber (no wire announce) or a multicast subscriber
    /// (no router), mirroring zenoh-pico's `_z_undeclare_subscriber` gating the
    /// `UndeclSubscriber` emit on `_z_locality_allows_remote`
    /// (`vendor/zenoh-pico/src/net/primitives.c:292`).
    pub(super) retraction: Option<SubscriberRetraction>,
}

/// R311lh — the type-erased user callback a deferred subscriber's cell
/// holds: erased at registration so the [`Subscriber`] handle has a
/// nameable cell type (the [`DeclListener`] / [`MatchingListener`]
/// convention).
pub(super) type BoxedSampleCallback = Box<dyn FnMut(&dyn SampleView) + Send + 'static>;

/// What a subscriber's handle holds of its callback, which is what its teardown stops.
pub(super) enum SubscriberCallback<R: SessionRuntime> {
    /// An exclusive callback in its deferred cell, called by the jobs its sink stages.
    Exclusive(SampleCell<R>),
    /// A shared callback and the latch of its calls, called by the dispatch that matched it
    /// (`super::sample_round`).
    #[cfg(feature = "transport-unicast")]
    Shared(super::sample_round::SharedSampleCallback),
}

impl<R: SessionRuntime> SubscriberCallback<R> {
    /// Begin no call of the callback from here: a sample matched before and not handed yet is
    /// not handed.
    pub(super) fn stop(&self) {
        match self {
            Self::Exclusive(cell) => cell.kill(),
            #[cfg(feature = "transport-unicast")]
            Self::Shared(callback) => {
                callback.retire();
            }
        }
    }
}

/// How a declaration hands its subscriber's callback, which decides how its row reaches it.
pub(super) trait CallbackForm {
    /// The sink the row keeps and what the handle keeps, for a callback shown each sample's
    /// timestamp when `expose`, staging on `queue` what it hands at a drain.
    fn install<R: SessionRuntime>(
        self,
        queue: &wz_session_core::deferred_fire::DeferredFireQueue<R>,
        expose: bool,
    ) -> (SubscriberCallback<R>, wz_session_core::sink::BoxedSink);
}

/// An exclusive callback (`FnMut`): called once at a time, in the order the session accepted
/// its samples, through a deferred cell.
pub(super) struct ExclusiveCallback<F>(pub(super) F);

impl<F: FnMut(&dyn SampleView) + Send + 'static> CallbackForm for ExclusiveCallback<F> {
    fn install<R: SessionRuntime>(
        self,
        queue: &wz_session_core::deferred_fire::DeferredFireQueue<R>,
        expose: bool,
    ) -> (SubscriberCallback<R>, wz_session_core::sink::BoxedSink) {
        let mut callback = self.0;
        // `entity-timestamp-opt-in`: the one place a subscriber's samples are handed to its
        // callback, so the one place the declaration's choice about the timestamp is applied.
        let callback = move |sample: &dyn SampleView| {
            if expose {
                callback(sample);
            } else {
                callback(&wz_session_core::timestamp_visibility::HiddenTimestamp(
                    sample,
                ));
            }
        };
        let (cell, sink) = deferred_sample_sink(queue, callback);
        (SubscriberCallback::Exclusive(cell), sink)
    }
}

/// A shared callback (`Fn + Send + Sync`): called through a shared borrow, from the thread of
/// the dispatch that matched it, with no cell between the row and the call.
#[cfg(feature = "transport-unicast")]
pub(super) struct SharedCallback<F>(pub(super) F);

#[cfg(feature = "transport-unicast")]
impl<F: Fn(&dyn SampleView) + Send + Sync + 'static> CallbackForm for SharedCallback<F> {
    fn install<R: SessionRuntime>(
        self,
        queue: &wz_session_core::deferred_fire::DeferredFireQueue<R>,
        expose: bool,
    ) -> (SubscriberCallback<R>, wz_session_core::sink::BoxedSink) {
        install_shared(self.0, None, queue, expose)
    }
}

/// A shared callback whose row tells `watch` each sample as it is offered
/// ([`super::OfferWatch`]).
#[cfg(feature = "transport-unicast")]
pub(super) struct WatchedCallback<F> {
    pub(super) callback: F,
    pub(super) watch: super::OfferWatch,
}

#[cfg(feature = "transport-unicast")]
impl<F: Fn(&dyn SampleView) + Send + Sync + 'static> CallbackForm for WatchedCallback<F> {
    fn install<R: SessionRuntime>(
        self,
        queue: &wz_session_core::deferred_fire::DeferredFireQueue<R>,
        expose: bool,
    ) -> (SubscriberCallback<R>, wz_session_core::sink::BoxedSink) {
        install_shared(self.callback, Some(self.watch), queue, expose)
    }
}

/// The row's sink and the handle's part of a shared callback, its row watched by `watch` when
/// there is one.
#[cfg(feature = "transport-unicast")]
fn install_shared<R: SessionRuntime, F: Fn(&dyn SampleView) + Send + Sync + 'static>(
    callback: F,
    watch: Option<super::OfferWatch>,
    queue: &wz_session_core::deferred_fire::DeferredFireQueue<R>,
    expose: bool,
) -> (SubscriberCallback<R>, wz_session_core::sink::BoxedSink) {
    // The timestamp choice is made once here, and not at every call.
    let callback: super::sample_round::SharedSampleFn = if expose {
        Box::new(callback)
    } else {
        Box::new(move |sample: &dyn SampleView| {
            callback(&wz_session_core::timestamp_visibility::HiddenTimestamp(
                sample,
            ));
        })
    };
    let callback = super::sample_round::SharedSampleCallback::new(callback);
    let sink =
        super::sample_round::SharedSampleSink::new(callback.clone(), queue.clone()).watched(watch);
    (
        SubscriberCallback::Shared(callback),
        wz_session_core::sink::BoxedSink::from_frame_sink(sink),
    )
}

/// R311ou — the type-erased wire retraction a ROUTED subscriber carries.
/// `Session<_, _, Unicast>::declare_subscriber` emitted a
/// `Declare(DeclSubscriber)` to announce the subscription to the router, so on
/// teardown this closure emits the matching `Declare(UndeclSubscriber)` (RAII),
/// capturing the unicast `SessionLinkActions` Arc + the wire subscriber id.
/// Type-erased like [`BoxedSampleCallback`] so the [`Subscriber<R>`] handle
/// stays free of the `T` clock param the captured `SessionLinkActions<R, T>`
/// would otherwise drag back in — preserving the R311nf transport-agnostic
/// handle (a `Session<R, T, Multicast>` can still return a `Subscriber<R>`).
pub(super) type SubscriberRetraction = Box<dyn FnMut() + Send + 'static>;

/// R311lh — the per-subscriber deferred-fire cell (take-call-restore
/// with the lossless backlog; see [`wz_session_core::deferred_fire`]).
/// The registry-installed staging sink fires against it;
/// [`Subscriber::undeclare`] / `Drop` kill it so a
/// staged-but-undrained sample is suppressed and self-undeclare from
/// inside the callback is safe.
pub(super) type SampleCell<R> =
    wz_session_core::deferred_fire::DeferredListenerCell<R, BoxedSampleCallback>;

/// R311lh — build the deferred cell + the staging sink an exclusive callback's declaration
/// installs in the registry: the sink materializes each matched borrowed view into the owned
/// retention [`crate::sample::Sample`] (via `Sample::from_view` — full-fidelity copy including
/// the five rich metadata fields) and stages one job on `queue` per sample; the job redelivers
/// the owned sample as `&dyn SampleView` when it invokes the user callback OUTSIDE the observer
/// lock. The callback signature is unchanged — deferral is invisible at the type level.
fn deferred_sample_sink<R: SessionRuntime>(
    queue: &wz_session_core::deferred_fire::DeferredFireQueue<R>,
    callback: impl FnMut(&dyn SampleView) + Send + 'static,
) -> (SampleCell<R>, wz_session_core::sink::BoxedSink) {
    let erased: BoxedSampleCallback = Box::new(callback);
    let cell: SampleCell<R> = wz_session_core::deferred_fire::DeferredListenerCell::new(erased);
    let sink = DeferredSampleSink {
        cell: cell.clone(),
        queue: queue.clone(),
        row: super::frame_offer::RowKey::new(),
        spare: Arc::new(R::new_mutex(PlainLists::default())),
    };
    (
        cell,
        wz_session_core::sink::BoxedSink::from_frame_sink(sink),
    )
}

/// The sink [`deferred_sample_sink`] installs in the subscriber registry: it never
/// runs the callback (the observer lock is held), it stages the callback's call on the
/// deferred-fire queue.
///
/// A sample that arrives on its own is copied to the owned retention form and staged as one
/// job. The plain `Put`s of a received frame arrive as ranges of the frame and are gathered
/// instead: what the callback needs of each (which key, which range of the frame, the QoS
/// byte) is a few words, kept in one list, and the frame's end hands the list over as ONE
/// staged job that calls the callback for each, in order. So a stream pays for a job, a
/// ticket and a take of the callback per frame and not per message, and builds no
/// owned sample at all. The order of the callback's calls and what guards them are the
/// cell's, as for a single sample: the job is one invocation through
/// [`SampleCell::stage`] (so a callback undeclared before the drain is not called), and it
/// checks the cell between calls (so one that undeclares itself is not called again).
struct DeferredSampleSink<R: SessionRuntime> {
    cell: SampleCell<R>,
    queue: wz_session_core::deferred_fire::DeferredFireQueue<R>,
    /// The row's name among the rows a thread gathers a frame for: the plain `Put`s of the frame
    /// being delivered are gathered by the thread that offers them (`PLAIN_BATCHES`), so two
    /// threads offering this row a frame each never gather into one batch.
    row: super::frame_offer::RowKey,
    /// The lists of a frame whose job has run, handed back by the job for the next frame to
    /// gather into: a frame of a stream is gathered and delivered with the room the frame
    /// before it made, not with lists, and key text, of its own.
    spare: Arc<<R as Runtime>::Mutex<PlainLists>>,
}

thread_local! {
    /// The plain `Put`s each exclusive row was offered of the frame this thread is reading,
    /// gathered until the frame's end.
    static PLAIN_BATCHES: core::cell::RefCell<super::frame_offer::FrameOffers<PlainBatch>> =
        const { core::cell::RefCell::new(super::frame_offer::FrameOffers::new()) };
}

/// What a callback is called with for the plain `Put`s of one frame.
struct PlainBatch {
    /// The frame, whose storage the payloads are ranges of; one reference, kept until the
    /// callback has run.
    frame: wz_session_core::link::RxBytes,
    /// The frame is one run of bytes, which is what a received frame is: found out once here
    /// and not for every payload, a range of it, the callback is handed.
    single_run: bool,
    reliability: wz_session_core::reliability::Reliability,
    /// The distinct keys of the frame, in order of first appearance, and the room of earlier
    /// frames' after them; a stream has one.
    lists: PlainLists,
    /// How many of `lists.keys` are this frame's.
    keys_held: usize,
}

/// The two lists a frame's plain `Put`s are gathered in, which pass from one frame to the next.
#[derive(Default)]
struct PlainLists {
    keys: Vec<String>,
    items: Vec<PlainItem>,
}

impl PlainBatch {
    /// Gather `sample`, a plain `Put` of this batch's frame.
    fn gather(&mut self, sample: &wz_session_core::sink::PlainSample<'_>) {
        // A sample that names the key of the one offered before it in this frame, to every sink
        // alike, was given the entry of that one: no text is compared. Otherwise the last key
        // first, since consecutive messages of a stream carry the same one.
        let repeated = if sample.repeats_previous_key() {
            self.lists.items.last().map(|last| last.key as usize)
        } else {
            None
        };
        let index = match repeated {
            Some(index) => index,
            None => self.key_entry(sample.keyexpr()),
        };
        let range = sample.payload_range();
        self.lists.items.push(PlainItem {
            key: index as u32,
            range: (range.start as u32, range.end as u32),
            qos: sample.qos(),
        });
    }

    /// The entry of `key` among this frame's keys, made in the room of an earlier frame's key
    /// when there is one.
    fn key_entry(&mut self, key: &str) -> usize {
        let held = self.lists.keys.get(..self.keys_held).unwrap_or_default();
        if let Some(index) = held.iter().rposition(|known| known == key) {
            return index;
        }
        let index = self.keys_held;
        match self.lists.keys.get_mut(index) {
            Some(room) => {
                room.clear();
                room.push_str(key);
            }
            None => self.lists.keys.push(String::from(key)),
        }
        self.keys_held += 1;
        index
    }
}

/// One gathered `Put`: its key (an index into the frame's keys), the range of the
/// frame that is its payload, and its QoS.
struct PlainItem {
    key: u32,
    range: (u32, u32),
    qos: Option<wz_session_core::sample::QosLevel>,
}

impl<R: SessionRuntime> wz_session_core::sink::FrameSink for DeferredSampleSink<R> {
    fn sample(&mut self, view: &dyn SampleView) {
        let owned = crate::sample::Sample::from_view(view);
        let cell = self.cell.clone();
        cell.stage(&self.queue, move |cb| cb(&owned));
    }

    fn plain(&mut self, sample: &wz_session_core::sink::PlainSample<'_>) {
        PLAIN_BATCHES.with(|batches| {
            let mut batches = batches.borrow_mut();
            let batch = batches.entry(self.row, || PlainBatch {
                frame: sample.frame().clone(),
                single_run: sample.frame().single_run_len().is_some(),
                reliability: sample.reliability(),
                lists: R::with_mutex_mut(&self.spare, core::mem::take),
                keys_held: 0,
            });
            batch.gather(sample);
        });
    }

    fn plain_frame_end(&mut self) {
        let Some(batch) = PLAIN_BATCHES.with(|batches| batches.borrow_mut().take(self.row)) else {
            return;
        };
        let cell = self.cell.clone();
        let watched = cell.clone();
        let spare = Arc::clone(&self.spare);
        cell.stage(&self.queue, move |cb| {
            // The entry of the key the callback was handed last in this loop: an item on the
            // same entry names the same key, which the callback is told so that it need not
            // read the text to find out.
            let mut previous = None;
            for item in &batch.lists.items {
                // A call that undeclared the subscriber stops the calls after it, as the
                // cell stops a later job: the callback is not started again once its
                // undeclare has returned.
                if watched.is_dead() {
                    break;
                }
                let mut sample = wz_session_core::sink::PlainSample::new(
                    &batch.lists.keys[item.key as usize],
                    &batch.frame,
                    item.range,
                    batch.reliability,
                    item.qos,
                );
                if previous == Some(item.key) {
                    sample = sample.with_unchanged_key();
                }
                if batch.single_run {
                    sample = sample.with_single_run_frame();
                }
                previous = Some(item.key);
                cb(&sample);
            }
            // The frame goes back to its pool now; the lists go back to the sink, emptied of
            // items and keeping their key text's room for the next frame.
            let PlainBatch {
                frame, mut lists, ..
            } = batch;
            drop(frame);
            lists.items.clear();
            R::with_mutex_mut(&spare, |held| *held = lists);
        });
    }
}

impl<R: SessionRuntime> Subscriber<R> {
    /// The stable id assigned by
    /// [`crate::pubsub::SubscriberRegistry::register_with_locality`].
    /// Exposed for diagnostics; callers should not rely on the
    /// exact value across runs.
    pub fn id(&self) -> SubscriptionId {
        self.id
    }

    /// The keyexpr the subscription was registered against. For
    /// [`Session::declare_subscriber_aliased`] this is the resolved
    /// literal form (the alias was resolved at declare time and
    /// stored).
    pub fn keyexpr(&self) -> &str {
        &self.keyexpr
    }

    /// Borrow the declared options.
    pub fn options(&self) -> &SubscribeOptions {
        &self.options
    }

    /// Explicitly unregister this subscription. Consumes the
    /// handle so the [`Drop`] impl will not run a second time
    /// against an already-removed id. Returns `true` if the
    /// registry had the id and removed it; `false` if a concurrent
    /// caller already removed it (currently no public API exposes
    /// raw `unregister(id)` outside this handle, so the false case
    /// is reachable only via a future round adding such a surface).
    pub fn undeclare(mut self) -> bool {
        self.teardown()
    }

    /// R2817 — run this subscriber in the BACKGROUND: it keeps delivering
    /// until the session is dropped, and no handle is returned to retract it.
    ///
    /// Upstream's form, `zenoh/src/api/builders/subscriber.rs` @ `pub fn background(self) -> SubscriberBuilder<'a, 'b, Callback<Sample>, true> {`,
    /// and the plain-subscriber twin of `LivelinessSubscriber::background`
    /// (named, not linked: that type is behind `liveliness-subscriber`): the
    /// RAII disarm and nothing else. Clearing `armed` suppresses every
    /// part of the private `teardown` — the cell kill, the wire
    /// `Declare(UndeclSubscriber)`, the registry unregister — so the
    /// subscription stays declared on both sides of the wire.
    ///
    /// Dropping the handle afterwards frees its owned fields, the retraction
    /// closure included, without running it; the registry's sink holds its
    /// own clone of the cell or the shared callback, so delivery does not
    /// depend on the handle.
    pub fn background(mut self) {
        self.armed = false;
    }

    /// R311lo — shared teardown for [`Self::undeclare`] + [`Drop`], the
    /// single source of the kill-then-unregister discipline (R311lh
    /// previously had to keep the `undeclare` and `Drop` bodies in
    /// lock-step by hand). Idempotent via `armed`: the first caller
    /// stops the callback FIRST (suppressing a sample matched before
    /// this call but not yet handed, so the callback never observes a
    /// post-undeclare sample), unregisters the row's sink under the
    /// observer lock, and only then, with the lock let go, sends the
    /// wire retraction; a second call is a no-op. Returns
    /// whether THIS call removed the registry entry. `unregister` is
    /// panic-free (boolean return), so the worst-case observable outcome
    /// on a corrupted observer is "id stays registered" — caller can
    /// re-`undeclare`.
    fn teardown(&mut self) -> bool {
        if !self.armed {
            return false;
        }
        self.armed = false;
        self.callback.stop();
        // R311ou — emit the wire `Declare(UndeclSubscriber)` for a ROUTED
        // subscriber, as zenoh-pico's `_z_undeclare_subscriber` does
        // (`_z_send_undeclare` and `_z_unregister_subscription`,
        // `vendor/zenoh-pico/src/net/primitives.c:300-307`), after the local
        // unregister for the reason below.
        // `Some` exactly when `declare_subscriber` announced this subscription
        // to the router; a session-local / multicast subscriber has `None` and
        // skips the wire emit, the same gating pico applies via
        // `_z_locality_allows_remote`. `take()` so a hypothetical second
        // teardown (already guarded by `armed`) cannot double-emit.
        //
        // R2290 (open-debt item 626) — the subscription is RETIRED before its
        // retraction leaves, both under the session's declaration order, and
        // the retraction is emitted after the observer is let go. The drive
        // loop resolves each staged interest reply against
        // `observer.subscribers` and sends what it resolved under the same
        // order: a retraction that left while the table still held this
        // subscription let the drive loop announce it AFTER the
        // `UndeclSubscriber`, and the peer re-inserted the remote subscriber it
        // was just told to drop (measured as a 1-2%
        // `wz-capi-pico::matching_multiface` failure delivering
        // `[true, false, true, false]`). Under the order, the drive loop
        // either resolved and sent its declaration before this retirement, or
        // resolves after it and finds nothing to announce.
        //
        // Not inside the observer acquisition: the emit asks the link for
        // room and waits for it when the link is full, and a thread that waits
        // for an event while it holds the observer stops the drive thread,
        // which needs the observer to deliver anything at all. pico's order
        // (send, then unregister: `vendor/zenoh-pico/src/net/primitives.c` @
        // `_z_unregister_subscription(zn, _Z_SUBSCRIBER_KIND_SUBSCRIBER, &s);`)
        // holds no lock across its send; what the reversed order changes is
        // only that a sample arriving in between is not delivered, which the
        // killed cell above already guarantees.
        let id = self.id;
        let observer = &self.observer;
        let retraction = &mut self.retraction;
        R::with_mutex_mut(&*self.declaration_order, |_owed| {
            let removed = Self::retire(observer, id);
            if let Some(mut retract) = retraction.take() {
                retract();
            }
            removed
        })
    }

    /// Take subscription `id` out of `observer`'s registry, and re-judge what its going changes
    /// for the matching listeners. Whether it was there.
    fn retire(
        observer: &<R as Runtime>::Mutex<ApplicationLayerObserver>,
        id: SubscriptionId,
    ) -> bool {
        // R311de — observer access via R::with_mutex_mut closure form;
        // per-profile poison-recovery lives inside the runtime impl (AP:
        // PoisonError::into_inner; MCU: no poison concept under panic =
        // abort).
        R::with_mutex_mut(observer, |observer| {
            let removed = observer.unregister_subscriber(id);
            // R311y788 — the undeclare twin of the declare-side
            // re-evaluation (pico `_z_write_filter_ctx_remove_local_match`,
            // `vendor/zenoh-pico/src/net/filtering.c:94-101`): dropping the
            // last local subscriber must flip a publisher's matching status
            // back to false. Runs even when `removed` is false — an already
            // absent id leaves the verdict unchanged, so the re-evaluation
            // fires nothing, and branching on it would only add a way to
            // skip it.
            #[cfg(all(feature = "declare-subscriber", feature = "session-matching"))]
            {
                observer.with_parts(|app, face| {
                    let subscribers = &*app.subscribers;
                    app.remote_subscribers
                        .reevaluate_matching(&*face.remote_subscribers, &|c| {
                            c.locality.allows_local() && subscribers.has_local_matching(&c.keyexpr)
                        });
                });
            }
            removed
        })
    }
}

impl<R: SessionRuntime> Drop for Subscriber<R> {
    fn drop(&mut self) {
        // R311lo — RAII teardown; disarmed after an explicit
        // `undeclare`, so this frees the owned fields without a second
        // unregister.
        let _ = self.teardown();
    }
}

/// A subscriber's row in the application half its session reaches, apart from what any link was
/// told of it ([`SubscriberAnnouncement`]): the faces of one node that share a half hold one row
/// for a subscriber and tell each link of it on their own. Made by
/// [`Session::register_subscriber_row_shared`].
///
/// Dropping the row stops its callback and takes the subscription out of the table, re-judging
/// the matching listeners its going changes; it sends nothing. A holder drops the row before
/// the announcements made of it, so that no link's drive loop announces the subscription again
/// after its retraction: the loop resolves an interest reply against the table and sends it under
/// the declaration order the retraction waits for.
#[non_exhaustive]
pub struct SubscriberRow<R: SessionRuntime = TokioRuntime> {
    observer: Arc<<R as Runtime>::Mutex<ApplicationLayerObserver>>,
    id: SubscriptionId,
    keyexpr: String,
    options: SubscribeOptions,
    callback: SubscriberCallback<R>,
}

impl<R: SessionRuntime> SubscriberRow<R> {
    #[cfg(feature = "transport-unicast")]
    pub(super) fn new(
        observer: Arc<<R as Runtime>::Mutex<ApplicationLayerObserver>>,
        id: SubscriptionId,
        keyexpr: String,
        options: SubscribeOptions,
        callback: SubscriberCallback<R>,
    ) -> Self {
        Self {
            observer,
            id,
            keyexpr,
            options,
            callback,
        }
    }

    /// The id the table gave the row, which every link is told the subscription under.
    pub fn id(&self) -> SubscriptionId {
        self.id
    }

    /// The literal key the row matches.
    pub fn keyexpr(&self) -> &str {
        &self.keyexpr
    }

    /// The options the row was registered with.
    pub fn options(&self) -> &SubscribeOptions {
        &self.options
    }
}

impl<R: SessionRuntime> Drop for SubscriberRow<R> {
    fn drop(&mut self) {
        self.callback.stop();
        let _ = Subscriber::<R>::retire(&self.observer, self.id);
    }
}

/// What one link was told of a [`SubscriberRow`]: dropping it sends the link the retraction,
/// under the declaration order of the session that told it, and leaves the row registered. A
/// subscription the link was not told of (one local to the session, or a build without the
/// declaration codec) holds no retraction and sends nothing. Made by
/// [`Session::announce_subscriber_row`].
#[non_exhaustive]
pub struct SubscriberAnnouncement<R: SessionRuntime = TokioRuntime> {
    declaration_order: Arc<<R as Runtime>::Mutex<wz_session_core::owed_replies::OwedReplies>>,
    retraction: Option<SubscriberRetraction>,
}

impl<R: SessionRuntime> SubscriberAnnouncement<R> {
    #[cfg(feature = "transport-unicast")]
    pub(super) fn new(
        declaration_order: Arc<<R as Runtime>::Mutex<wz_session_core::owed_replies::OwedReplies>>,
        retraction: Option<SubscriberRetraction>,
    ) -> Self {
        Self {
            declaration_order,
            retraction,
        }
    }
}

impl<R: SessionRuntime> Drop for SubscriberAnnouncement<R> {
    fn drop(&mut self) {
        if let Some(mut retract) = self.retraction.take() {
            R::with_mutex_mut(&*self.declaration_order, |_owed| retract());
        }
    }
}

/// R245 / R311ou — typed error returned by
/// [`Session::declare_subscriber_aliased`]. `transport-unicast`-gated (it names
/// [`OutboundKeyexprError`] and the aliased declare lives on
/// `impl Session<R, T, Unicast>`). Structurally identical to
/// [`LivelinessAliasError`]: the alias resolution can miss (`UnknownMapping`),
/// and — since R311ou routed the aliased subscriber by delegating to the
/// emitting literal [`Session::declare_subscriber`] — the wire
/// `Declare(DeclSubscriber)` can fail the same way as the literal path. Those
/// reject variants are projected verbatim from [`SubscribeError`] via the
/// [`From`] impl below, so the literal and aliased routed-subscriber paths
/// share ONE error surface (SSOT) rather than diverging.
#[cfg(feature = "transport-unicast")]
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SubscribeAliasError {
    /// No prior `send_declare_keyexpr` registered this id on the
    /// outbound mapping table (or a later `send_undeclare_kexpr`
    /// retracted it before the declare_subscriber_aliased call).
    UnknownMapping(wz_session_core::wire_id::ExprId),
    /// R311ou — the resolved keyexpr (`outbound_mapping[id] || inline_suffix`)
    /// failed the R300 outbound pico-safety gate. Projected from
    /// [`SubscribeError::InvalidKeyexpr`]; the local registration was rolled
    /// back, so no orphan subscriber lingers.
    InvalidKeyexpr(OutboundKeyexprError),
    /// R311ou — the resolved keyexpr exceeded the bounded-codec capacity.
    /// Projected from [`SubscribeError::ExceedsCapacity`].
    ExceedsCapacity,
    /// R311ou — the `declare-subscriber` feature is disabled on this build, so
    /// the routed announce cannot be emitted. Projected from
    /// [`SubscribeError::FeatureDisabled`].
    FeatureDisabled,
    /// R311ou — the transport is not currently accepting sends (link released /
    /// reconnecting). Projected from [`SubscribeError::TransportUnavailable`].
    TransportUnavailable,
    /// R2238 — the fragment chain carrying this routed announce was abandoned
    /// mid-flight. Projected from
    /// [`SubscribeError::FragmentChainAbandoned`].
    FragmentChainAbandoned,
    /// The session's subscriber table refused the local registration, and
    /// nothing was announced. Projected from [`SubscribeError::Refused`].
    Refused(RegisterError),
}

/// What a literal subscriber declare reports of the error its routed declare answered: the same
/// refusal, as the literal form's type.
#[cfg(feature = "transport-unicast")]
pub(super) fn literal_subscribe_error(e: SubscribeAliasError) -> SubscribeError {
    match e {
        SubscribeAliasError::InvalidKeyexpr(inner) => SubscribeError::InvalidKeyexpr(inner),
        SubscribeAliasError::ExceedsCapacity => SubscribeError::ExceedsCapacity,
        SubscribeAliasError::FeatureDisabled => SubscribeError::FeatureDisabled,
        SubscribeAliasError::TransportUnavailable => SubscribeError::TransportUnavailable,
        SubscribeAliasError::FragmentChainAbandoned => SubscribeError::FragmentChainAbandoned,
        SubscribeAliasError::Refused(refusal) => SubscribeError::Refused(refusal),
        // A literal announce names no mapping, so none can be unknown.
        SubscribeAliasError::UnknownMapping(id) => {
            unreachable!("a literal subscriber declare reported unknown mapping {id}")
        }
    }
}

#[cfg(feature = "transport-unicast")]
impl From<SubscribeError> for SubscribeAliasError {
    fn from(e: SubscribeError) -> Self {
        match e {
            SubscribeError::InvalidKeyexpr(inner) => SubscribeAliasError::InvalidKeyexpr(inner),
            SubscribeError::ExceedsCapacity => SubscribeAliasError::ExceedsCapacity,
            SubscribeError::FeatureDisabled => SubscribeAliasError::FeatureDisabled,
            SubscribeError::TransportUnavailable => SubscribeAliasError::TransportUnavailable,
            SubscribeError::FragmentChainAbandoned => SubscribeAliasError::FragmentChainAbandoned,
            SubscribeError::Refused(refusal) => SubscribeAliasError::Refused(refusal),
        }
    }
}

#[cfg(feature = "transport-unicast")]
impl std::fmt::Display for SubscribeAliasError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            SubscribeAliasError::UnknownMapping(id) => write!(
                f,
                "SubscribeAliasError: mapping id {id} not present in outbound table; \
                 call SessionLinkActions::send_declare_keyexpr({id}, …) first"
            ),
            SubscribeAliasError::InvalidKeyexpr(e) => write!(
                f,
                "SubscribeAliasError: resolved keyexpr failed the outbound pico-safety gate: {e}"
            ),
            SubscribeAliasError::ExceedsCapacity => write!(
                f,
                "SubscribeAliasError: resolved keyexpr exceeds the bounded-codec capacity \
                 (MAX_KEYEXPR_BYTES)"
            ),
            SubscribeAliasError::FeatureDisabled => write!(
                f,
                "SubscribeAliasError: the declare-subscriber feature is disabled on this build"
            ),
            SubscribeAliasError::TransportUnavailable => write!(
                f,
                "SubscribeAliasError: transport not accepting sends (link released / reconnecting)"
            ),
            SubscribeAliasError::FragmentChainAbandoned => write!(
                f,
                "SubscribeAliasError: the session's fragment TX budget ran out while \
                 emitting this DECLARE's chain, so it was abandoned; nothing was \
                 cached — re-declare once the budget is refilled"
            ),
            SubscribeAliasError::Refused(refusal) => write!(
                f,
                "SubscribeAliasError: the session refused the subscriber: {refusal}"
            ),
        }
    }
}

#[cfg(feature = "transport-unicast")]
impl std::error::Error for SubscribeAliasError {}

/// R311ou — typed error from the routed (emitting) [`Session::declare_subscriber`].
/// Mirrors zenoh-pico's `z_result_t` return from `_z_register_subscriber`
/// (`vendor/zenoh-pico/src/net/primitives.c:210`): the local registration
/// always succeeds, but the wire `Declare(DeclSubscriber)` that announces the
/// subscription to the router can fail. Variants mirror the non-alias arms of
/// [`LivelinessAliasError`] (the `declare_token` sibling). There is no
/// `RequiresUnicast` variant: `declare_subscriber` that emits lives on
/// `impl Session<R, T, Unicast>`, so a multicast call is a compile error, not a
/// runtime reject (typestate makes the transport mismatch unrepresentable).
///
/// `transport-unicast`-gated: it names [`OutboundKeyexprError`] (the
/// `transport-unicast`-gated R300 gate type) and is returned only by the
/// unicast `Session::declare_subscriber`, so a multicast-only build neither has
/// the type in scope nor a caller — mirroring the `liveliness` submodule's gate
/// on `LivelinessAliasError`.
#[cfg(feature = "transport-unicast")]
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SubscribeError {
    /// R300 — the keyexpr failed the outbound pico-safety gate: either
    /// non-canonical per the zenoh keyexpr grammar, OR matching the R299 bug #3
    /// SIGABRT pattern family. The wire bytes never left; the local
    /// registration was rolled back so no orphan subscriber lingers.
    InvalidKeyexpr(OutboundKeyexprError),
    /// W3 — the literal keyexpr exceeded the declared bounded-codec capacity
    /// (`MAX_KEYEXPR_BYTES`) while copying into the no-alloc owned DECLARE
    /// mirror, so no wire bytes were emitted. The local registration was
    /// rolled back.
    ExceedsCapacity,
    /// R311g1 — the `declare-subscriber` feature is disabled on this build, so
    /// the wire emit path is elided. The `declare_subscriber` signature stays
    /// available (signature-stability) but the routed announce cannot be made.
    FeatureDisabled,
    /// F2 — the transport is not currently accepting data sends (link released
    /// or reconnecting; Established not re-entered). The DECLARE was not
    /// emitted; re-declare after the session re-establishes (zenoh-pico
    /// `_Z_ERR_TRANSPORT_NOT_AVAILABLE`).
    TransportUnavailable,
    /// R2238 (open-debt item 580) — the session's fragment TX budget ran out
    /// while this DECLARE's chain was being emitted, so it was abandoned.
    ///
    /// ⚠ Kept apart from [`Self::ExceedsCapacity`] for the reason given on
    /// `QueryableError::FragmentChainAbandoned`: that variant's group claims
    /// "no wire bytes emitted", and this one may have emitted some. Nothing
    /// was cached, so re-declaring once the budget is refilled is the repair.
    FragmentChainAbandoned,
    /// The session's subscriber table refused the local registration
    /// ([`RegisterError`]): it holds the quota its creator stated
    /// (`MAX_SUBSCRIPTIONS`) or its capacity, the key is not in a closed key
    /// set, or the declaration ids are spent. Nothing was registered and
    /// nothing announced.
    Refused(RegisterError),
}

#[cfg(feature = "transport-unicast")]
impl std::fmt::Display for SubscribeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            SubscribeError::InvalidKeyexpr(e) => {
                write!(
                    f,
                    "SubscribeError: keyexpr failed the outbound pico-safety gate: {e}"
                )
            }
            SubscribeError::ExceedsCapacity => write!(
                f,
                "SubscribeError: keyexpr exceeds the bounded-codec capacity (MAX_KEYEXPR_BYTES)"
            ),
            SubscribeError::FeatureDisabled => write!(
                f,
                "SubscribeError: the declare-subscriber feature is disabled on this build"
            ),
            SubscribeError::TransportUnavailable => write!(
                f,
                "SubscribeError: transport not accepting sends (link released / reconnecting)"
            ),
            SubscribeError::FragmentChainAbandoned => write!(
                f,
                "SubscribeError: the session's fragment TX budget ran out while \
                 emitting this DECLARE's chain, so it was abandoned (a 0x3 Drop \
                 stop fragment followed any fragments already sent); nothing was \
                 cached — re-declare once the budget is refilled"
            ),
            SubscribeError::Refused(refusal) => write!(
                f,
                "SubscribeError: the session refused the subscriber: {refusal}"
            ),
        }
    }
}

#[cfg(feature = "transport-unicast")]
impl std::error::Error for SubscribeError {}

#[cfg(test)]
mod plain_lists_tests {
    use super::*;
    use wz_session_core::sink::{FrameSink as _, PlainSample};

    /// The samples a callback saw, each its key and its payload, in the order it saw them.
    type Delivered = Arc<std::sync::Mutex<Vec<(String, Vec<u8>)>>>;

    /// A frame gathered in the lists the frame before it handed back delivers its own keys and
    /// payloads. Its keys are written over the earlier frame's text and never looked up in it: a
    /// lookup that found `k/b` in the first frame's room would hand it out while the room is
    /// still free, and the third key, written there next, would rename the item that took it.
    #[test]
    fn a_frame_gathered_in_the_lists_of_the_frame_before_delivers_its_own_keys() {
        let delivered: Delivered = Arc::default();
        let seen = Arc::clone(&delivered);
        let callback: BoxedSampleCallback = Box::new(move |view: &dyn SampleView| {
            seen.lock()
                .expect("the log")
                .push((view.keyexpr().to_owned(), view.payload().to_vec()));
        });
        let queue = wz_session_core::deferred_fire::DeferredFireQueue::<TokioRuntime>::new();
        let mut sink = DeferredSampleSink {
            cell: wz_session_core::deferred_fire::DeferredListenerCell::new(callback),
            queue: queue.clone(),
            row: crate::session::frame_offer::RowKey::new(),
            spare: Arc::new(TokioRuntime::new_mutex(PlainLists::default())),
        };
        let serializer = TokioRuntime::new_mutex(());
        let frame = wz_session_core::link::RxBytes::from(b"abcdefghij".to_vec());
        let reliability = wz_session_core::reliability::Reliability::default();
        let mut deliver = |puts: &[(&str, (u32, u32))]| {
            for &(key, range) in puts {
                sink.plain(&PlainSample::new(key, &frame, range, reliability, None));
            }
            sink.plain_frame_end();
            queue.drain(&serializer);
        };
        deliver(&[("k/a", (0, 2)), ("k/b", (2, 4))]);
        deliver(&[("k/b", (4, 6)), ("k/x", (6, 8)), ("k/y", (8, 10))]);
        let expected: Vec<(String, Vec<u8>)> = [
            ("k/a", "ab"),
            ("k/b", "cd"),
            ("k/b", "ef"),
            ("k/x", "gh"),
            ("k/y", "ij"),
        ]
        .iter()
        .map(|(key, payload)| ((*key).to_owned(), payload.as_bytes().to_vec()))
        .collect();
        assert_eq!(*delivered.lock().expect("the log"), expected);
        let kept = TokioRuntime::with_mutex_mut(&sink.spare, |lists| {
            (lists.keys.len(), lists.items.is_empty())
        });
        assert_eq!(
            kept,
            (3, true),
            "the lists come back with their keys' room and no items"
        );
    }

    /// A frame another thread offered the row and did not end is not gathered into this thread's
    /// frame: the batch this thread hands over holds its own `Put` alone, read against its own
    /// frame. Red on a batch the row keeps for every thread, where this frame's range is read
    /// against the other thread's frame and its `Put` is handed over beside this one.
    #[test]
    fn a_frame_another_thread_left_open_is_not_gathered_into_this_threads_frame() {
        let delivered: Delivered = Arc::default();
        let seen = Arc::clone(&delivered);
        let callback: BoxedSampleCallback = Box::new(move |view: &dyn SampleView| {
            seen.lock()
                .expect("the log")
                .push((view.keyexpr().to_owned(), view.payload().to_vec()));
        });
        let queue = wz_session_core::deferred_fire::DeferredFireQueue::<TokioRuntime>::new();
        let sink = std::sync::Mutex::new(DeferredSampleSink {
            cell: wz_session_core::deferred_fire::DeferredListenerCell::new(callback),
            queue: queue.clone(),
            row: crate::session::frame_offer::RowKey::new(),
            spare: Arc::new(TokioRuntime::new_mutex(PlainLists::default())),
        });
        let reliability = wz_session_core::reliability::Reliability::default();
        std::thread::scope(|scope| {
            scope
                .spawn(|| {
                    let frame = wz_session_core::link::RxBytes::from(b"ab".to_vec());
                    sink.lock().expect("the sink").plain(&PlainSample::new(
                        "k/a",
                        &frame,
                        (0, 2),
                        reliability,
                        None,
                    ));
                })
                .join()
                .expect("the other thread");
        });
        let frame = wz_session_core::link::RxBytes::from(b"cd".to_vec());
        {
            let mut sink = sink.lock().expect("the sink");
            sink.plain(&PlainSample::new("k/b", &frame, (0, 2), reliability, None));
            sink.plain_frame_end();
        }
        queue.drain(&TokioRuntime::new_mutex(()));
        assert_eq!(
            *delivered.lock().expect("the log"),
            vec![("k/b".to_owned(), b"cd".to_vec())]
        );
    }
}
