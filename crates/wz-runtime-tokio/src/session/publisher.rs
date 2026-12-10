// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The `transport-unicast` publisher handle cluster: the [`Publisher`] /
//! [`PublisherAliased`] handles and [`PublishAliasError`]. The parent
//! module re-exports the public types via `pub use publisher::*;` so the
//! path `wz_runtime_tokio::session::Publisher` etc. is unchanged.
//!
//! R311nb (Level B, B5b-2b tail) — the transport-AGNOSTIC publish value
//! surface ([`PublishOptions`], [`PublishError`], `build_loopback_sample`)
//! moved to [`publish_common`](super::publish_common) so the unified
//! [`Session::publish`](super::Session::publish) reaches them on every
//! transport. What stays here is genuinely unicast: the aliased handle
//! resolves the unicast outbound keyexpr-mapping table
//! (`actions().resolve_outbound_mapping`), which a handshake-free multicast
//! session has no analogue of, so the whole module keeps its
//! `transport-unicast` gate.

use super::*;

/// Why a stamped put or delete ([`Publisher::put_at`], [`Publisher::delete_at`]) was not sent.
///
/// `#[non_exhaustive]` so a later reason is a new variant and not a break.
#[cfg(feature = "pubsub-timestamp")]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum StampedPutError {
    /// The publisher was declared not to stamp
    /// ([`PublishOptions::with_stamp_timestamp`]). Nothing was sent.
    NotStamping,
    /// The publish itself failed, for the reason a plain put fails for.
    Publish(PublishError),
}

#[cfg(feature = "pubsub-timestamp")]
impl From<PublishError> for StampedPutError {
    fn from(error: PublishError) -> Self {
        Self::Publish(error)
    }
}

#[cfg(feature = "pubsub-timestamp")]
impl std::fmt::Display for StampedPutError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NotStamping => write!(
                f,
                "StampedPutError: the publisher was declared not to stamp; nothing was sent"
            ),
            Self::Publish(error) => write!(f, "StampedPutError: {error}"),
        }
    }
}

#[cfg(feature = "pubsub-timestamp")]
impl std::error::Error for StampedPutError {}

/// R244 — reusable publish target with pre-set keyexpr + options.
/// Pub-side mirror of [`Querier`]. A caller declares the publisher
/// once ([`Session::declare_publisher`]) and emits repeated
/// outbound `Push` records through [`Self::put`] / [`Self::delete`]
/// without restating the keyexpr or options on every call.
///
/// `Clone` is cheap (Arc-backed Session + value-clone of
/// PublishOptions). Background tasks can hold per-task Publisher
/// clones; all clones share the same observer + actions handle so
/// loopback dispatches still reach the main drive_session loop.
///
/// `#[non_exhaustive]`. Construct only through
/// [`Session::declare_publisher`].
///
/// Mirrors zenoh-pico's `z_publisher_t`
/// (`vendor/zenoh-pico/include/zenoh-pico/api/types.h`) with
/// `z_declare_publisher` + `z_publisher_put` + `z_publisher_delete`.
// R311cs — R267 helper cascade. Manual Clone impl mirrors Querier
// pattern (no derive auto-added R: Clone bound on Runtime).
#[non_exhaustive]
pub struct Publisher<R: SessionRuntime = TokioRuntime, T: TimeSource = TokioTime> {
    pub(super) session: Session<R, T, Unicast>,
    pub(super) keyexpr: String,
    pub(super) options: PublishOptions<'static>,
    /// Whether this publisher stamps the messages it is given a time for: the declaration's
    /// choice, or the session's `entity-timestamp-opt-in` when it states none, resolved by the
    /// session at declare ([`PublishOptions::stamp_timestamp_by`]).
    #[cfg(feature = "pubsub-timestamp")]
    pub(super) stamps: bool,
    /// The key this publisher's subscribers interest stands on: [`Self::keyexpr`], or the
    /// `aggregation/publishers` aggregate that includes it, as the session decided at declare.
    /// Kept so the clone and the drop take and release the reference the declare took, whatever
    /// the session's aggregation says later. `None` for a publisher whose destination is its own
    /// session alone, which asks no neighbour for anything, as upstream's declares no interest
    /// for one (`zenoh/src/api/session.rs` @ `let declared_pub = (destination != Locality::SessionLocal)`).
    #[cfg(all(feature = "session-matching", feature = "declare-interest"))]
    pub(super) interest_key: Option<String>,
}

impl<R: SessionRuntime, T: TimeSource> Clone for Publisher<R, T> {
    fn clone(&self) -> Self {
        // R2577 — a clone is another live publisher on this keyexpr, so it
        // takes its own reference on the session's SUBSCRIBERS Interest. The
        // pair with `Drop` below is what lets the interest be retracted at all:
        // without it, "retract when a handle drops" would cut a live
        // publisher's interest the moment any clone went out of scope.
        #[cfg(all(feature = "session-matching", feature = "declare-interest"))]
        if let Some(key) = &self.interest_key {
            self.session
                .acquire_matching_interest(crate::session::MatchingPlane::Subscribers, key);
        }
        Self {
            session: self.session.clone(),
            keyexpr: self.keyexpr.clone(),
            options: self.options.clone(),
            #[cfg(feature = "pubsub-timestamp")]
            stamps: self.stamps,
            #[cfg(all(feature = "session-matching", feature = "declare-interest"))]
            interest_key: self.interest_key.clone(),
        }
    }
}

/// R2577 — the handle's half of the Interest lifecycle.
///
/// `declare_publisher` is infallible and returns by value, which is why this
/// reason's residual stood for so long: there was no id and no `undeclare`, so
/// nothing could carry the `Interest(Final)`. `Drop` is that carrier, and it
/// works only because the count lives on the SESSION rather than on the handle.
impl<R: SessionRuntime, T: TimeSource> Drop for Publisher<R, T> {
    fn drop(&mut self) {
        #[cfg(all(feature = "session-matching", feature = "declare-interest"))]
        if let Some(key) = &self.interest_key {
            self.session
                .release_matching_interest(crate::session::MatchingPlane::Subscribers, key);
        }
    }
}

impl<R: SessionRuntime, T: TimeSource> Publisher<R, T> {
    /// Borrow the declared keyexpr.
    pub fn keyexpr(&self) -> &str {
        &self.keyexpr
    }

    /// Borrow the declared options.
    pub fn options(&self) -> &PublishOptions<'static> {
        &self.options
    }

    /// Emit one outbound Put through the declared keyexpr + options.
    /// Returns the loopback fire count (number of matching local
    /// subscribers that fired), matching [`Session::publish`]'s
    /// return contract.
    ///
    /// Per-call `opts.kind` is overridden to [`SampleKind::Put`] —
    /// the declared options retain the caller's reliability /
    /// locality / metadata choices; only the discriminator that
    /// selects put vs delete is overridden by the call shape.
    pub fn put(&self, payload: &[u8]) -> Result<usize, PublishError> {
        let mut opts = self.options.clone();
        opts.kind = SampleKind::Put;
        self.session.publish(&self.keyexpr, payload, opts)
    }

    /// Emit one outbound Del (delete-keyexpr signal) through the
    /// declared keyexpr + options. Payload is the empty slice (Del
    /// kind carries none on the wire — `MsgDel` body has no payload
    /// slot per zenoh-pico `_z_msg_del_t`).
    ///
    /// Per-call `opts.kind` is overridden to [`SampleKind::Del`].
    pub fn delete(&self) -> Result<usize, PublishError> {
        let mut opts = self.options.clone();
        opts.kind = SampleKind::Del;
        self.session.publish(&self.keyexpr, &[], opts)
    }

    /// [`Self::put`] stamped with `time`, an NTP64 word (see
    /// [`wz_session_core::timestamp_visibility::ntp64_from_unix_ms`] for a caller whose clock counts
    /// milliseconds). The caller gives one time value and the publisher supplies the rest of the
    /// stamp, the identity of THIS session's node, so a caller cannot sign a message as another
    /// node. A publisher declared not to stamp
    /// ([`PublishOptions::with_stamp_timestamp`]) refuses, and sends nothing: a time that was
    /// given and silently left off would read as a message nobody stamped.
    #[cfg(feature = "pubsub-timestamp")]
    pub fn put_at(&self, time: u64, payload: &[u8]) -> Result<usize, StampedPutError> {
        let mut opts = self.stamped_options(time)?;
        opts.kind = SampleKind::Put;
        Ok(self.session.publish(&self.keyexpr, payload, opts)?)
    }

    /// [`Self::delete`] stamped with `time`, as [`Self::put_at`] stamps a put.
    #[cfg(feature = "pubsub-timestamp")]
    pub fn delete_at(&self, time: u64) -> Result<usize, StampedPutError> {
        let mut opts = self.stamped_options(time)?;
        opts.kind = SampleKind::Del;
        Ok(self.session.publish(&self.keyexpr, &[], opts)?)
    }

    /// The declared options with the stamp of `time` and this node set, or the refusal of a
    /// publisher that does not stamp.
    #[cfg(feature = "pubsub-timestamp")]
    fn stamped_options(&self, time: u64) -> Result<PublishOptions<'static>, StampedPutError> {
        if !self.stamps {
            return Err(StampedPutError::NotStamping);
        }
        Ok(self.options.clone().with_timestamp(
            wz_session_core::sample::TimestampHint::new(time, &self.session.zid())
                .expect("a session's zid is at most sixteen bytes"),
        ))
    }

    /// R290 — pub-side mirror of [`Querier::get_matching_status`].
    /// Mirror of zenoh-pico's `z_publisher_get_matching_status`
    /// (`vendor/zenoh-pico/src/api/api.c`): returns a
    /// [`MatchingStatus`] whose `matching` field is `true` iff at
    /// least one peer has currently declared a subscriber whose
    /// keyexpr matches the publisher's keyexpr.
    ///
    /// Consults
    /// [`crate::declare::RemoteSubscriberRegistry::has_matching`]
    /// inside the session's observer (the registry tracks the
    /// `{peer_decl_id -> resolved keyexpr}` membership maintained
    /// by the drive_session loop dispatch of inbound
    /// `Declare(DeclSubscriber)` / `Declare(UndeclSubscriber)`
    /// records). Lock contention is the single observer mutex held
    /// briefly to consult the membership; no wire frame is emitted.
    ///
    /// Match algorithm is the same bidirectional asymmetric pattern-
    /// match approximation used by [`Querier::get_matching_status`]
    /// — see that doc-comment for the boundary description and the
    /// R291 honest-intersection carry.
    ///
    /// R310.5c — the method signature is always visible whenever
    /// `Publisher` exists (always, since `Publisher` has no cfg
    /// gate), preserving zenoh-cpp API parity. The body branches on
    /// `feature = "declare-subscriber"`: when the
    /// `RemoteSubscriberRegistry` observer field is elided (the
    /// feature is off), the method conservatively returns
    /// `MatchingStatus { matching: false }` rather than disappearing
    /// from the surface. R310 previously gated the entire signature
    /// on `declare-subscriber`, which broke the zenoh-cpp parity
    /// (consumers had to themselves cfg-gate every call site).
    pub fn get_matching_status(&self) -> MatchingStatus {
        // R311dd — observer access via R::with_mutex_mut closure form.
        //
        // R311y788 — BOTH halves, each gated by this publisher's own
        // `locality`, which until this round was typed and unread here.
        // pico computes exactly this: `state` is ACTIVE (no match) only
        // when the remote target list is empty AND `local_targets == 0`
        // (`vendor/zenoh-pico/src/net/filtering.c:71`), with each half
        // admitted by `allow_local` / `allow_remote` derived from the
        // publisher's locality (`:66`, `:261-262`). Before this round wz
        // consulted the remote registry only, so a publisher whose only
        // subscriber sat on its own session reported `false` while its
        // own `put` delivered to it.
        //
        // R311y797 — the remote half now asks through the criterion
        // consult rather than open-coding the locality gate beside it, so
        // the poll and the WATCH provably share one predicate: the watch
        // stores the same `PublisherCriterion` and re-evaluates through the
        // same fn. The open-coded form was correct here and wrong in the
        // watch, which is precisely the failure two copies produce.
        #[cfg(feature = "declare-subscriber")]
        let matching = R::with_mutex_mut(&self.session.observer, |obs| {
            let locality = self.options.allowed_destination;
            obs.face_ref()
                .remote
                .subscribers()
                .has_matching_at(&self.keyexpr, locality)
                || (locality.allows_local()
                    && self.session.policy().local_subscriber()
                    && obs.read_app(|app| app.subscribers.has_local_matching(&self.keyexpr)))
        });
        #[cfg(not(feature = "declare-subscriber"))]
        let matching = false;
        MatchingStatus { matching }
    }

    /// R311kh — callback counterpart of [`Self::get_matching_status`]
    /// (zenoh-pico `z_publisher_declare_matching_listener`,
    /// `Z_FEATURE_MATCHING`): `callback` fires on every matching-status
    /// TRANSITION of this publisher's keyexpr against the remote
    /// subscriber set — a remote `DeclSubscriber` whose keyexpr starts
    /// intersecting flips it `true`, the matching `UndeclSubscriber`
    /// flips it back.
    ///
    /// Registration fires `true` IMMEDIATELY when the publisher is
    /// already matching, and is silent otherwise — pico's
    /// `_z_write_filter_ctx_add_callback` arm
    /// (`vendor/zenoh-pico/src/net/filtering.c:341-357`). Earlier
    /// rounds documented the opposite here ("registration itself never
    /// fires (pico transition-only)"), which misread pico; see
    /// [`wz_session_core::declare::matching::MatchingWatchList::register`]
    /// for the corrected reading and why it matters (a publisher joining
    /// an established session would otherwise never learn about the
    /// subscribers already there). [`Self::get_matching_status`] remains
    /// the poll, and still seeds the watch baseline.
    ///
    /// R311kz — DEFERRED FIRE (the F-6 fix; supersedes the R311kj
    /// callback constraint): the registry-installed sink only STAGES
    /// the transition onto the session's deferred-fire queue, and the
    /// drive loop's [`Session::drain_deferred_fires`] runs `callback`
    /// AFTER the observer lock drops. The callback may therefore call
    /// any observer-locking session API — `get_matching_status`,
    /// declares, further listener registration, even its own handle's
    /// `undeclare` — without self-deadlocking. Transitions arrive in
    /// stage order; a transition staged before `undeclare` but drained
    /// after it is suppressed. A custom drive closure that dispatches
    /// this session's observer directly must pair each dispatch with a
    /// `drain_deferred_fires()` call or deferred listeners starve.
    ///
    /// R311y771 — declaring a listener EMITS an `Interest` asking the peer
    /// for its subscriber declarations, and [`MatchingListener::undeclare`]
    /// retracts it with the matching `Interest(Final)`. That emit is what
    /// makes the watch work against a zenoh ROUTER, which forwards a
    /// subscriber declaration to a face only if that face registered such an
    /// interest — `zenoh/src/net/routing/hat/peer/pubsub.rs` @ `.remote_interests`
    /// is where that filter lives at the pin. A failed emit is surfaced
    /// as `Err(MatchingListenerError::Wire)` with NO watch registered, rather
    /// than a listener that can never fire.
    ///
    /// WITHOUT `declare-interest` the listener still registers and no
    /// Interest is sent — a real degradation, but deliberately not a refusal:
    /// a wz peer pushes its declarations unsolicited, so a wz-to-wz session
    /// keeps working, and only a router-mediated topology goes quiet. That
    /// is the one build state in which this handle carries no `interest_id`.
    ///
    /// R310.5c / R311g1 — the signature is always visible; the body
    /// rejects typed (`Err(FeatureDisabled)`) when `session-matching`
    /// or the backing `declare-subscriber` registry is off.
    pub fn declare_matching_listener(
        &self,
        callback: impl FnMut(MatchingStatus) + Send + 'static,
    ) -> Result<MatchingListener<R, T>, MatchingListenerError> {
        #[cfg(all(feature = "session-matching", feature = "declare-subscriber"))]
        {
            let staging = self.session.registration_staging();
            let (id, cell) = self.register_matching_watch(callback, false)?;
            // R311y771 — ASK THE PEER FOR THE DECLARATIONS THIS WATCH IS FED
            // BY. Without it the watch is registered against a registry the
            // neighbour will never fill: propagation to a face is gated on
            // that face's own `remote_interests` carrying `options
            // .subscribers()` and matching the resource. Emitted AFTER the
            // register so a CURRENT-mode replay that arrives immediately finds
            // the watch already installed — the same register-first ordering
            // the liveliness subscriber declare uses, and for the same race.
            //
            // ⚠ R2577 CORRECTED THE CITATION THAT SENTENCE CARRIED. It pointed
            // at line numbers in the ROUTER hat, and at this tree's pin that
            // file holds no interest logic at all:
            // `zenoh/src/net/routing/hat/router/pubsub.rs` @ `fn propagate_subscriber(`
            // reaches net children only. The gate is real and lives on the
            // hats that own a client's face —
            // `zenoh/src/net/routing/hat/peer/pubsub.rs` @ `.remote_interests`
            // and `zenoh/src/net/routing/hat/broker/pubsub.rs` @ `.remote_interests`,
            // each filtering `i.options.subscribers() && i.matches(res)`.
            //
            // ⚠ R2577 ALSO RETIRED THE DIVERGENCE THIS COMMENT USED TO
            // RECORD. It said wz could not emit the Interest from
            // `declare_publisher` because that handle is infallible, by value,
            // with no id and no undeclare — so it could carry neither a failed
            // emit nor the `Interest(Final)`. The second half was the real
            // blocker and it is now solved the way upstream solves it: the
            // COUNT lives on the session, keyed by keyexpr, so `Clone` takes a
            // reference and `Drop` releases one, and only the last release
            // retracts (`Session::acquire_publisher_interest` /
            // `release_publisher_interest`). The first half is accepted and
            // stated where it happens: a failed emit at declare is dropped as
            // a dead link drops it.
            //
            // THIS EMIT STAYS, and is not redundant with the publisher's: the
            // publisher's interest was replayed before this watch existed,
            // while the watch needs a `current=true` replay of its own to be
            // seeded against what is live NOW. Two asks, two lifetimes.
            #[cfg(feature = "declare-interest")]
            let interest_id = {
                // Spent interest ids are rolled back as a failed emit is below: the peer could
                // never be asked to feed the watch.
                let Some(interest_id) = self.session.actions().alloc_next_interest_id() else {
                    cell.kill();
                    R::with_mutex_mut(&self.session.observer, |obs| {
                        obs.with_app(|app| app.remote_subscribers.undeclare_matching_listener(id))
                    });
                    return Err(MatchingListenerError::IdsExhausted);
                };
                let interest_id = u64::from(interest_id);
                // Recorded for reconnect replay and sent through the seam, as one step.
                let emit = self.session.actions().declare_matching_interest_recorded(
                    interest_id,
                    wz_session_core::session_actions::InterestAsk {
                        kinds: wz_session_core::interest_build::InterestKinds::SUBSCRIBERS,
                        current: true,
                        future: true,
                        aggregate: false,
                    },
                    /*keyexpr_mapping_id=*/ 0,
                    Some(&self.keyexpr),
                    || {
                        wz_session_core::interest_build::build_interest_subscribers(
                            interest_id,
                            /*current=*/ true,
                            /*future=*/ true,
                            /*keyexpr_mapping_id=*/ 0,
                            Some(&self.keyexpr),
                        )
                        .map_err(wz_session_core::send_wire_error::SendWireError::Codec)
                        .and_then(|interest| {
                            self.session.send_network_message(
                                wz_session_core::network_message::NetworkMessage::Interest(
                                    interest,
                                ),
                                /*reliable=*/ true,
                                /*express=*/ false,
                            )
                        })
                    },
                );
                if let Err(e) = emit {
                    // Roll the registration back exactly as the liveliness
                    // declare's Finding-B rollback does: kill the cell first
                    // (suppressing anything staged in the register->send
                    // window), drop the orphaned watch, surface the error. A
                    // watch left installed here would be one the peer was
                    // never asked to feed.
                    cell.kill();
                    R::with_mutex_mut(&self.session.observer, |obs| {
                        obs.with_app(|app| app.remote_subscribers.undeclare_matching_listener(id))
                    });
                    return Err(MatchingListenerError::Wire(e));
                }
                interest_id
            };
            let listener = MatchingListener {
                session: self.session.clone(),
                id,
                scope: MatchingScope::RemoteSubscribers,
                cell,
                #[cfg(feature = "declare-interest")]
                interest_id,
            };
            // An already-matching registration STAGED a `true` fire inside the
            // registry (pico's fire-before-insert), and a staged fire that
            // nothing drains reaches the application as silence. pico invokes
            // the callback SYNCHRONOUSLY inside
            // `_z_write_filter_ctx_add_callback`, so the parity contract is
            // "the callback has run by the time registration returns" — drain
            // here to deliver it on the registering thread. The lock is
            // already released, so the callback is unconstrained; and the
            // drain is placed AFTER the handle is built so a callback that
            // reaches for session APIs sees a fully-formed listener.
            //
            // Unconditional rather than gated on the initial verdict, which
            // keeps the call from re-deriving a verdict the registry already
            // consumed. Over a shared half it runs only what this registration
            // staged; on a session alone it may also run fires the drive loop
            // staged, which is that loop's own contract.
            self.session.drain_registration_fires(staging);
            Ok(listener)
        }
        #[cfg(not(all(feature = "session-matching", feature = "declare-subscriber")))]
        {
            let _ = callback;
            Err(MatchingListenerError::FeatureDisabled)
        }
    }

    /// Register the watch of a matching listener of this publisher in the application half its
    /// session reaches, its fires staged for `callback`'s cell, and ask nothing of the link: the
    /// watch's id in its table and the cell. Refused as [`Self::declare_matching_listener`] is
    /// refused before it asks the link.
    #[cfg(all(feature = "session-matching", feature = "declare-subscriber"))]
    fn register_matching_watch(
        &self,
        callback: impl FnMut(MatchingStatus) + Send + 'static,
        local_any_origin: bool,
    ) -> Result<(u64, super::matching_listener::MatchingListenerCell<R>), MatchingListenerError>
    {
        use super::matching_listener::{BoxedMatchingCallback, MatchingListenerCell};
        // The watch holds its key in place: a key it cannot hold is refused before
        // anything is registered or asked of the peer.
        let criterion = wz_session_core::declare::subscriber::PublisherCriterion::new(
            &self.keyexpr,
            self.options.allowed_destination,
        )
        .map_err(|_| MatchingListenerError::KeyexprTooLong)?
        .with_local_any_origin(local_any_origin)
        .counting_own(self.session.policy().local_subscriber());
        let erased: BoxedMatchingCallback = Box::new(callback);
        let cell: MatchingListenerCell<R> =
            wz_session_core::deferred_fire::DeferredListenerCell::new(erased);
        let queue = self.session.fires.clone();
        let cell_for_sink = cell.clone();
        let sink = wz_session_core::declare::matching::BoxedMatchingSink::new(move |m| {
            let cell = cell_for_sink.clone();
            cell.stage(&queue, move |cb| cb(MatchingStatus { matching: m }));
        });
        let id = R::with_mutex_mut(&self.session.observer, |obs| {
            // R311y788 — seed with the SAME verdict the poll reports, so
            // registration and `get_matching_status` cannot disagree at
            // the instant the listener is created. The local half is
            // gated on this publisher's own locality, exactly as the
            // poll gates it.
            let local = obs.read_app(|app| criterion.matches_local(app.subscribers));
            // R311y797 — the watch now STORES the locality it was
            // seeded under, so every later re-evaluation applies the
            // same gate the seed and the poll do.
            // A session at its MAX_MATCHING_LISTENERS refuses the watch in the same hold
            // as it would register it, before the peer is asked anything; the sink it
            // drops holds a clone of the cell only, so no callback of the caller runs.
            obs.with_parts(|app, face| {
                app.admits_matching_listener().then(|| {
                    app.remote_subscribers.declare_matching_listener_seeded(
                        face.remote.subscribers(),
                        criterion,
                        local,
                        sink,
                    )
                })
            })
        })
        .ok_or(MatchingListenerError::TableFull)?;
        Ok((id, cell))
    }

    /// The row of a matching listener of this publisher, registered in the application half its
    /// session reaches and asked of no link: [`Session::announce_matching_row`] asks a link for
    /// the declarations it counts, on this session or on any other over the same half. A
    /// registration that already matches delivers its `true` before this returns, as
    /// [`Self::declare_matching_listener`] does. The row is refused as that declaration is refused
    /// before it asks the link; a build without `session-matching` or `declare-subscriber` refuses with
    /// [`MatchingListenerError::FeatureDisabled`].
    pub fn register_matching_row(
        &self,
        callback: impl FnMut(MatchingStatus) + Send + 'static,
    ) -> Result<MatchingListenerRow<R>, MatchingListenerError> {
        self.register_matching_row_counting(false, callback)
    }

    /// [`Self::register_matching_row`], the session's own subscribers counted whatever origin
    /// each accepts when `local_any_origin` is set, as zenoh's session counts them, and not only
    /// those that hear the session itself (the pico rule, and the default).
    pub fn register_matching_row_counting(
        &self,
        local_any_origin: bool,
        callback: impl FnMut(MatchingStatus) + Send + 'static,
    ) -> Result<MatchingListenerRow<R>, MatchingListenerError> {
        #[cfg(all(feature = "session-matching", feature = "declare-subscriber"))]
        {
            let (callback, let_go) = super::matching_listener::latched(callback);
            let staging = self.session.registration_staging();
            let (watch, cell) = self.register_matching_watch(callback, local_any_origin)?;
            let row = MatchingListenerRow::new(
                self.session.observer.clone(),
                watch,
                MatchingScope::RemoteSubscribers,
                self.keyexpr.clone(),
                cell,
                let_go,
            );
            self.session.drain_registration_fires(staging);
            Ok(row)
        }
        #[cfg(not(all(feature = "session-matching", feature = "declare-subscriber")))]
        {
            let _ = (local_any_origin, callback);
            Err(MatchingListenerError::FeatureDisabled)
        }
    }
}

/// R244 — aliased-keyexpr counterpart of [`Publisher`]. Holds
/// `(mapping_id, inline_suffix, options)` so subsequent [`Self::put`]
/// / [`Self::delete`] calls route through
/// [`Session::publish_aliased_auto`] which resolves the loopback
/// literal through the outbound mapping table.
///
/// Returns `Err(PublishAliasError::UnknownMapping(id))` from
/// [`Self::put`] / [`Self::delete`] when the declared mapping id
/// was never registered (or was retracted via
/// [`SessionLinkActions::send_undeclare_kexpr`]). Mirror of
/// [`QuerierAliased`] on the pub side.
///
/// `#[non_exhaustive]`. Construct only through
/// [`Session::declare_publisher_aliased`].
// R311cs — R267 helper cascade. Manual Clone impl mirrors Querier
// pattern (no derive auto-added R: Clone bound on Runtime).
#[non_exhaustive]
pub struct PublisherAliased<R: SessionRuntime = TokioRuntime, T: TimeSource = TokioTime> {
    pub(super) session: Session<R, T, Unicast>,
    pub(super) mapping_id: wz_session_core::wire_id::ExprId,
    pub(super) inline_suffix: Option<String>,
    pub(super) options: PublishOptions<'static>,
}

impl<R: SessionRuntime, T: TimeSource> Clone for PublisherAliased<R, T> {
    fn clone(&self) -> Self {
        Self {
            session: self.session.clone(),
            mapping_id: self.mapping_id,
            inline_suffix: self.inline_suffix.clone(),
            options: self.options.clone(),
        }
    }
}

impl<R: SessionRuntime, T: TimeSource> PublisherAliased<R, T> {
    /// The declared mapping id.
    pub fn mapping_id(&self) -> wz_session_core::wire_id::ExprId {
        self.mapping_id
    }

    /// The optional inline suffix (composite-aliased keyexpr).
    pub fn inline_suffix(&self) -> Option<&str> {
        self.inline_suffix.as_deref()
    }

    /// Borrow the declared options.
    pub fn options(&self) -> &PublishOptions<'static> {
        &self.options
    }

    /// Emit one outbound Put through the aliased mapping. Returns
    /// `Err(PublishAliasError::UnknownMapping(id))` when the declared
    /// `mapping_id` is no longer present on the outbound mapping
    /// table — neither wire nor loopback branch fires.
    pub fn put(&self, payload: &[u8]) -> Result<usize, PublishAliasError> {
        let mut opts = self.options.clone();
        opts.kind = SampleKind::Put;
        self.session.publish_aliased_auto(
            self.mapping_id,
            self.inline_suffix.as_deref(),
            payload,
            opts,
        )
    }

    /// Emit one outbound Del through the aliased mapping. Returns
    /// `Err(PublishAliasError::UnknownMapping(id))` on mapping
    /// absence per [`Self::put`]'s contract.
    pub fn delete(&self) -> Result<usize, PublishAliasError> {
        let mut opts = self.options.clone();
        opts.kind = SampleKind::Del;
        self.session
            .publish_aliased_auto(self.mapping_id, self.inline_suffix.as_deref(), &[], opts)
    }

    /// R290 — aliased-keyexpr counterpart of
    /// [`Publisher::get_matching_status`]. Mirrors
    /// [`QuerierAliased::get_matching_status`] on the pub side:
    /// resolves the declared `mapping_id` through the outbound
    /// keyexpr table, composes the optional `inline_suffix` to the
    /// effective keyexpr, and consults
    /// [`crate::declare::RemoteSubscriberRegistry::has_matching`].
    /// Returns `Err(PublishAliasError::UnknownMapping(id))` when
    /// the declared `mapping_id` is not present on the outbound
    /// mapping table — same contract as [`Self::put`] /
    /// [`Self::delete`], mirroring the declare-before-publish
    /// invariant for the matching-status consult path.
    ///
    /// R310.5c — same shape pattern as
    /// [`Publisher::get_matching_status`] /
    /// [`QuerierAliased::get_matching_status`]: signature always
    /// visible, body branches on `feature = "declare-subscriber"`.
    /// The `UnknownMapping(id)` validation always fires (callers
    /// still see the declare-before-publish invariant); only the
    /// actual registry consult is skipped when the feature is off,
    /// yielding `Ok(MatchingStatus { matching: false })` on the
    /// success path.
    pub fn get_matching_status(&self) -> Result<MatchingStatus, PublishAliasError> {
        let base = self
            .session
            .actions()
            .resolve_outbound_mapping(self.mapping_id)
            .ok_or(PublishAliasError::UnknownMapping(self.mapping_id))?;
        let _effective_keyexpr = match self.inline_suffix.as_deref() {
            None => base,
            Some(s) => {
                let mut composed = base;
                composed.push_str(s);
                composed
            }
        };
        // R311dd — observer access via R::with_mutex_mut closure form.
        // R311y788 — both halves under this publisher's locality, the
        // same rule as the literal `Publisher::get_matching_status`; the
        // alias only changes WHICH keyexpr is asked about.
        #[cfg(feature = "declare-subscriber")]
        let matching = R::with_mutex_mut(&self.session.observer, |obs| {
            let locality = self.options.allowed_destination;
            (locality.allows_remote()
                && obs
                    .face_ref()
                    .remote
                    .subscribers()
                    .has_matching(&_effective_keyexpr))
                || (locality.allows_local()
                    && self.session.policy().local_subscriber()
                    && obs.read_app(|app| app.subscribers.has_local_matching(&_effective_keyexpr)))
        });
        #[cfg(not(feature = "declare-subscriber"))]
        let matching = false;
        Ok(MatchingStatus { matching })
    }
}

/// R234 — typed error returned by
/// [`Session::publish_aliased_auto`] when the requested mapping id
/// was never declared on this session's outbound link (or was
/// retracted via [`SessionLinkActions::send_undeclare_kexpr`]). The
/// caller's contract is "declare before publish"; this enum names
/// the violation explicitly so a buggy caller does not silently
/// emit wire frames the peer will reject + run loopback on a
/// guessed literal.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PublishAliasError {
    /// No prior `send_declare_keyexpr` registered this id on the
    /// outbound mapping table (or a later `send_undeclare_kexpr`
    /// retracted it). The wrapped value is the offending mapping id.
    UnknownMapping(wz_session_core::wire_id::ExprId),
    /// W3 (SCE pin 7a94d084a) — the payload or resolved keyexpr
    /// exceeded the declared bounded-codec capacity while being copied
    /// into the no-alloc owned Push mirror, so no wire bytes were
    /// emitted (projected from the underlying [`PublishError`]).
    ExceedsCapacity,
    /// F2 — the transport is not currently accepting data sends (link
    /// released or reconnecting; Established not re-entered); projected
    /// from the underlying [`PublishError::TransportUnavailable`].
    TransportUnavailable,
    /// B5b-2b (R311nc) — the aliased publish surface (which resolves the
    /// unicast outbound keyexpr-mapping table) was used on a session whose
    /// transport is not unicast. A multicast session has no mapping table;
    /// the `Session::actions()` projection rejects. No wire bytes were
    /// emitted.
    RequiresUnicast,
    /// R2238 (open-debt item 580) — the session's fragment TX budget ran out
    /// while this Push's chain was being emitted, so it was abandoned.
    /// Unlike every variant above, wire bytes MAY have been emitted (followed
    /// by a `0x3 Drop` stop fragment); resend once the budget is refilled.
    FragmentChainAbandoned,
    /// The session had no time left to give the publication; projected from the underlying
    /// [`PublishError::TimestampExhausted`]. No wire bytes were emitted.
    TimestampExhausted,
    /// The `trusted-only` clock policy held back the time the publication carries; projected
    /// from the underlying [`PublishError::ClockUntrusted`]. No wire bytes were emitted.
    ClockUntrusted,
    /// Another sender held the droppable Push's conduit and the session's queue profile drops it
    /// at once; projected from the underlying [`PublishError::HeldConduit`]. No wire bytes were
    /// emitted.
    HeldConduit,
    /// The sample's record is longer than its session's cache ring; projected from the
    /// underlying [`PublishError::ExceedsCacheRoom`]. No wire bytes were emitted.
    ExceedsCacheRoom,
    /// The build has no Push codec; projected from the underlying
    /// [`PublishError::FeatureDisabled`]. No wire bytes were emitted.
    FeatureDisabled,
    /// The blocking Push found no room within its deadline and the session was kept; projected
    /// from the underlying [`PublishError::Expired`]. No wire bytes of it were emitted.
    Expired,
}

impl std::fmt::Display for PublishAliasError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            PublishAliasError::UnknownMapping(id) => write!(
                f,
                "PublishAliasError: mapping id {id} not present in outbound table; \
                 call SessionLinkActions::send_declare_keyexpr({id}, …) first"
            ),
            PublishAliasError::ExceedsCapacity => write!(
                f,
                "PublishAliasError: payload or keyexpr exceeded the declared codec \
                 capacity; the Push was not emitted"
            ),
            PublishAliasError::TransportUnavailable => write!(
                f,
                "PublishAliasError: transport not available (link released or \
                 reconnecting); the Push was not emitted — retry after the \
                 session re-establishes"
            ),
            PublishAliasError::RequiresUnicast => write!(
                f,
                "PublishAliasError: aliased publish requires a unicast transport; \
                 this session holds a multicast transport (no outbound keyexpr- \
                 mapping table); the Push was not emitted"
            ),
            PublishAliasError::FragmentChainAbandoned => write!(
                f,
                "PublishAliasError: the session's fragment TX budget ran out while \
                 emitting this Push's chain, so it was abandoned (a 0x3 Drop stop \
                 fragment followed any fragments already sent); resend once the \
                 budget is refilled"
            ),
            PublishAliasError::TimestampExhausted => write!(
                f,
                "PublishAliasError: the session has no time left to give; the Push \
                 was not emitted"
            ),
            PublishAliasError::ClockUntrusted => write!(
                f,
                "PublishAliasError: the trusted-only clock policy holds back the \
                 time this publication carries; the Push was not emitted"
            ),
            PublishAliasError::HeldConduit => write!(
                f,
                "PublishAliasError: another sender held this droppable Push's \
                 conduit and the queue profile drops it at once; the Push was not \
                 emitted"
            ),
            PublishAliasError::ExceedsCacheRoom => write!(
                f,
                "PublishAliasError: the sample's record is longer than its \
                 session's cache ring; the Push was not emitted"
            ),
            PublishAliasError::FeatureDisabled => write!(
                f,
                "PublishAliasError: this build has no Push codec (codec-push is \
                 off); the Push was not emitted"
            ),
            PublishAliasError::Expired => write!(
                f,
                "PublishAliasError: the link took nothing within the deadline and \
                 the session was kept; the Push was dropped"
            ),
        }
    }
}

impl std::error::Error for PublishAliasError {}

impl From<PublishError> for PublishAliasError {
    fn from(e: PublishError) -> Self {
        match e {
            PublishError::ExceedsCapacity => PublishAliasError::ExceedsCapacity,
            PublishError::TransportUnavailable => PublishAliasError::TransportUnavailable,
            PublishError::RequiresUnicast => PublishAliasError::RequiresUnicast,
            PublishError::FragmentChainAbandoned => PublishAliasError::FragmentChainAbandoned,
            PublishError::TimestampExhausted => PublishAliasError::TimestampExhausted,
            PublishError::ClockUntrusted => PublishAliasError::ClockUntrusted,
            PublishError::HeldConduit => PublishAliasError::HeldConduit,
            PublishError::ExceedsCacheRoom => PublishAliasError::ExceedsCacheRoom,
            PublishError::FeatureDisabled => PublishAliasError::FeatureDisabled,
            PublishError::Expired => PublishAliasError::Expired,
            // No session of this crate asks its sends to try for room, so none answers that it
            // found none.
            PublishError::NoRoom => {
                unreachable!("a publish of a session that waits for room answered NoRoom")
            }
        }
    }
}
