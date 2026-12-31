// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! R311y70 — `ext-pubsub-advanced-subscriber` (§5.25): the per-source
//! ordering / de-duplication subscriber that consumes the `SourceInfo`
//! sequence numbers an [`crate::advanced_publisher::AdvancedPublisher`]
//! stamps. R311y82 adds the gap-recovery half (`ext-pubsub-advanced-recovery`).
//!
//! The wz mirror of zenoh-ext `advanced_subscriber.rs`'s `handle_sample`
//! state machine (advanced_subscriber.rs:476-566). It wraps a plain
//! subscriber and tracks, per source, the last in-order delivered marker:
//!
//! - **Sequenced** (the sample carries `SourceInfo(zid, eid, sn)`): keyed
//!   by `(zid, eid)`. `sn == last + 1` delivers in order; `sn <= last` is a
//!   duplicate / out-of-order-late sample and is DROPPED. A forward GAP
//!   (`sn > last + 1`) is handled per the recovery mode (below).
//! - **Timestamped** (R2522; no `SourceInfo`, but a body timestamp): keyed
//!   by the TIMESTAMP's own id, ordered by the uhlc `(time, id)` relation.
//!   A sample delivers only when it is STRICTLY newer than the newest
//!   already delivered for that id, so a retransmission at an equal instant
//!   and a late arrival at an older one are both DROPPED. This is what a
//!   `Sequencing::Timestamp` publisher's samples get.
//! - **Neither**: delivered immediately, no de-duplication — the fallback,
//!   which is why it is read LAST.
//!
//! Those three are upstream's three `handle_sample` arms, in upstream's
//! order; `State::deliver_unsequenced` holds the second and third, shared
//! by both ingest paths. The ordering primitive is
//! `wz_session_core::sample::timestamp_strictly_newer`, a shared SSOT since
//! R311y73 lifted it out of the storage-backend-gated `storage_state` so
//! this ext-pubsub atom could consume it WITHOUT pulling storage.
//!
//! R2522 replaced this paragraph's predecessor, which said the timestamped
//! path was "DEFERRED to the round that composes + tests a Timestamp-mode
//! publisher". No such publisher was needed in the end: `PublishOptions`
//! already carries `with_timestamp`, so the mode's WIRE SHAPE — a Put with
//! a body timestamp and no source_info — is reachable from the ordinary
//! publish path, and that shape is all the subscriber arm keys on.
//!
//! ## Forward-gap handling: `Miss` vs recovery (R311y82)
//!
//! What happens on a forward gap is set at declare time:
//!
//! - **Plain** ([`AdvancedSubscriber::declare`], the always-present form):
//!   the gap fires a [`Miss`] callback (`nb = sn - last - 1`), then delivers
//!   the just-received sample and advances past the hole (zenoh
//!   advanced_subscriber.rs:521-535 no-retransmission path). Lost samples are
//!   reported, never recovered.
//! - **Recovering** ([`AdvancedSubscriber::declare_with_options`], gated
//!   `ext-pubsub-advanced-recovery`): the gap is BUFFERED into a per-source
//!   sn-ordered reorder buffer (`SourceState::pending_samples`) instead of
//!   delivered, and a sample-driven `_sn=last+1..` recovery GET is issued to
//!   the publisher's `@adv` cache. The recovered (retransmitted) replies —
//!   each carrying the original `(zid, eid, sn)` on its inner-body source_info
//!   ext (the R311y74-y81 `reply-source-info` seam) — are re-keyed back into
//!   the per-source stream and the buffer drains in order as the holes fill;
//!   a hole the recovery does NOT fill surfaces a [`Miss`] at flush. This is
//!   the wz mirror of zenoh's `retransmission` path (advanced_subscriber.rs:
//!   517-540) + the sub_callback recovery get (:704-748) +
//!   `flush_sequenced_source` (:1266-1306).
//!
//! Issuing the GET re-enters `Session::query` from inside the subscriber
//! callback; this is safe because the wz subscriber callback runs at a
//! deferred-fire drain site OUTSIDE the observer lock (R311lh), so the
//! re-entrant query (and the loopback cache replies it drains) cannot
//! self-deadlock.
//!
//! ### Recovery triggers (all three built)
//!
//! zenoh drives recovery from THREE triggers, all mirrored here:
//! - **sample-driven** (R311y82) — the forward-gap handling above issues an
//!   open `_sn=last+1..` GET when a live gap leaves the buffer non-empty.
//! - **periodic** (R311y83, [`RecoveryConfig::periodic_queries`]) — a
//!   background task re-asks every source `_sn=last+1..` every period, catching
//!   a lost LAST sample no later live sample would trigger recovery for (zenoh
//!   advanced_subscriber.rs:585-643).
//! - **heartbeat** (R311y84, [`RecoveryConfig::heartbeat`]) — a second
//!   subscriber on `<key_expr>/@adv/pub/**` decodes each publisher's last-sn
//!   beacon (`z_deserialize::<u32>`) and issues a BOUNDED `_sn=last+1..hb` GET
//!   when the beacon is ahead of `last_delivered` (zenoh :1045-1149). The
//!   producer beacon is the separate `ext-pubsub-sample-miss-detection` atom.
//!
//! A recovered reply carries its original body timestamp in its record
//! ([`crate::reply_sink::ReplyRef`]) beside its source_info, encoding and
//! attachment, so a retransmitted sample keeps it (the recovery essential is
//! still the source identity that re-keys it).

use std::sync::Arc;

use wz_runtime_core::TimeSource;
use wz_session_core::link::SessionRuntime;
use wz_session_core::sample::{EntityGlobalId, Sample};
use wz_session_core::session_zid::SessionZid;
use wz_session_core::sink::SampleRef;

use crate::session::{
    Session, SubscribeAliasError, SubscribeError, SubscribeOptions, Subscriber, Unicast,
};
use crate::session_glue::SessionLinkActions;

use wz_session_core::locality::Locality;
#[cfg(feature = "ext-pubsub-advanced-recovery")]
use wz_session_core::reply_sink::ReplyRef;
#[cfg(feature = "ext-pubsub-advanced-recovery")]
use wz_session_core::sample_kind::SampleKind;
#[cfg(feature = "ext-pubsub-advanced-recovery")]
use wz_session_core::serde_codec::z_deserialize;
use wz_session_core::zid_hex::zid_to_zenoh_hex;

#[cfg(feature = "ext-pubsub-advanced-recovery")]
use crate::session::QueryOptions;

// R311y100 — detect_late_publishers: the liveliness subscriber + its sample.
#[cfg(feature = "ext-pubsub-advanced-history")]
use crate::declare::{LivelinessSample, LivelinessSampleKind};
#[cfg(feature = "ext-pubsub-advanced-history")]
use crate::session::{LivelinessSubscriberAliasError, LivelinessSubscriberOptions};

#[cfg(feature = "ext-pubsub-advanced-recovery")]
use crate::session::WeakSession;
#[cfg(feature = "ext-pubsub-advanced-recovery")]
use wz_ext_pubsub::advanced_subscriber::state::{Job, JobOut};
use wz_ext_pubsub::advanced_subscriber::{
    lock_state, owned_samples, MissHandlers, State, StateLock,
};
pub use wz_ext_pubsub::advanced_subscriber::{Miss, SampleMissListener};
#[cfg(feature = "ext-pubsub-advanced-recovery")]
use wz_ext_pubsub::advanced_subscriber::{RecoveryRequest, SourceTag};

/// R311y90 (review C5) — why declaring an advanced subscriber failed.
/// Distinct from the base [`SubscribeError`] (which stays the plain
/// `Session::declare_subscriber` surface): the advanced form declares more than
/// one entity and has failure modes of its own. Kept OUT of `SubscribeError` so toggling the additive
/// `ext-pubsub-advanced-recovery` feature cannot change `SubscribeError`'s shape
/// and break a base-subscriber caller's exhaustive match (the H1
/// signature-stability invariant); mirrors the publisher's dedicated
/// [`crate::advanced_publisher::AdvancedPublisherError`].
///
/// R2815 — in EVERY build, and both `declare` forms return it. Returning the
/// same type from both builds keeps the signature-stability invariant the
/// plain `declare` documents.
#[derive(Debug)]
#[non_exhaustive]
pub enum AdvancedSubscribeError {
    /// The base / recovery / heartbeat subscriber declaration was rejected.
    Subscribe(SubscribeError),
    /// A subscription declared in a host's own wire form
    /// ([`EntityForm`]) was rejected: the declaration it names is not held, or
    /// the key it resolves to is not one the wire takes.
    Alias(SubscribeAliasError),
    /// R311y100 — the late-publisher-detection liveliness subscriber
    /// declaration was rejected (only reachable with
    /// `HistoryConfig::detect_late_publishers`). Additive + gated, safe on the
    /// `#[non_exhaustive]` enum.
    #[cfg(feature = "ext-pubsub-advanced-history")]
    Liveliness(LivelinessSubscriberAliasError),
    /// R311y826 — the `@adv/sub` detection token declaration was rejected
    /// (only reachable with
    /// [`AdvancedSubscriberOptions::subscriber_detection`]). A REFUSAL, not a
    /// degradation: the caller asked to be detectable, and a subscriber that
    /// silently is not is the failure mode nobody can see from the outside.
    ///
    /// R2819 — in every build, with the detection option it answers for.
    DetectionToken(crate::session::LivelinessAliasError),
    /// R2550 — a [`HistoryConfig`] bound was set to ZERO, which upstream
    /// refuses at construction rather than honouring:
    /// `zenoh-ext/src/advanced_subscriber.rs` @ `bail!("max_samples must not be zero")`
    /// and @ `bail!("max_age must not be zero")`, both inside the `// Check config`
    /// block its `AdvancedSubscriber::new` opens with.
    ///
    /// REFUSED HERE FOR THE SAME REASON IT IS REFUSED THERE, which is not
    /// tidiness: a zero bound is a request for a history GET that can return
    /// nothing, so honouring it would arm the whole history machinery — the
    /// startup GET, the liveliness trigger, the pending buffer — around a
    /// selector guaranteed to recover no sample. Upstream's own doc says the
    /// builder fails on it twice over, once per knob.
    ///
    /// AT CONSTRUCTION, NOT AT THE SETTER, because that is where upstream puts
    /// it and where wz has a `Result` to put it in: [`HistoryConfig`]'s setters
    /// return `Self` and cannot refuse.
    #[cfg(feature = "ext-pubsub-advanced-history")]
    HistoryBoundZero {
        /// Which knob was zero — `"max_samples"` or `"max_age"`, spelled as
        /// upstream's builder names them so a reader porting a zenoh config
        /// recognises the one they set.
        knob: &'static str,
    },
    /// The heap had no room for what the subscriber holds samples back in, so nothing was
    /// declared.
    NoRoom,
}

impl From<SubscribeError> for AdvancedSubscribeError {
    fn from(e: SubscribeError) -> Self {
        AdvancedSubscribeError::Subscribe(e)
    }
}

impl From<SubscribeAliasError> for AdvancedSubscribeError {
    fn from(e: SubscribeAliasError) -> Self {
        AdvancedSubscribeError::Alias(e)
    }
}

#[cfg(feature = "ext-pubsub-advanced-history")]
impl From<LivelinessSubscriberAliasError> for AdvancedSubscribeError {
    fn from(e: LivelinessSubscriberAliasError) -> Self {
        AdvancedSubscribeError::Liveliness(e)
    }
}

impl From<crate::session::LivelinessAliasError> for AdvancedSubscribeError {
    fn from(e: crate::session::LivelinessAliasError) -> Self {
        AdvancedSubscribeError::DetectionToken(e)
    }
}

#[cfg(feature = "ext-pubsub-advanced-recovery")]
use wz_ext_pubsub::advanced_contract::AdvancedContract;
#[cfg(feature = "ext-pubsub-advanced-history")]
pub use wz_ext_pubsub::advanced_subscriber::options::HistoryConfig;
use wz_ext_pubsub::advanced_subscriber::options::Kept;
#[cfg(feature = "ext-pubsub-advanced-recovery")]
pub use wz_ext_pubsub::advanced_subscriber::options::PeriodicJobs;
#[cfg(feature = "ext-pubsub-advanced-recovery")]
pub use wz_ext_pubsub::advanced_subscriber::options::RecoveryConfig;
pub use wz_ext_pubsub::advanced_subscriber::options::{
    AdvancedSubscriberOptions, DeclarationForms, EntityForm, FormsHandle, SubscriberDetection,
};
#[cfg(feature = "ext-pubsub-advanced-history")]
use wz_ext_pubsub::advanced_subscriber::plans::history_selector;
#[cfg(feature = "ext-pubsub-advanced-recovery")]
use wz_ext_pubsub::advanced_subscriber::plans::{
    parse_heartbeat_source, recovered_sample_from_reply, recovery_query_timeout_ms,
    AdvPublisherSource, PendingGets,
};

/// An entity and what keeps its wire name valid. The entity is the FIRST field,
/// so it is retracted first and the name goes right after it — which is the
/// order a host that declares keys shows a peer.
struct Held<E> {
    entity: E,
    _keeps: Option<Kept>,
}

impl<E> Held<E> {
    fn new(entity: E, form: &EntityForm) -> Self {
        Self {
            entity,
            _keeps: form.kept().cloned(),
        }
    }
}

/// R311y95 (review L3) — the shared recovery / history GET scaffolding: issue the
/// GET on `keyexpr` with `opts`, feed each Put reply back into the per-source
/// ordering via [`recovered_sample_from_reply`] + [`State::handle_recovered`], and
/// run `finish` on the terminal Final OR (R311y89 review C3) on a GET that failed to
/// issue (the deadline sweep can never release it). The recovery and history issuers
/// differ ONLY in the KE, the selector `opts`, and the `finish` action
/// (`finish_recovery(tag)` vs `finish_history()`), so both delegate here. MUST be
/// called with the [`State`] lock RELEASED — `Session::query` re-enters the session
/// (and re-locks the state from the reply callback).
#[cfg(feature = "ext-pubsub-advanced-recovery")]
/// R311y442 review (REVIEWER 1, finding 2) — `sub_keyexpr` is the subscriber's
/// OWN declared keyexpr, and the filter it drives is the other half of `_anyke`.
///
/// `_anyke` is an opt-OUT of the responder's reply-keyexpr guard, not a licence to
/// take anything: upstream pairs `.accept_replies(ReplyKeyExpr::Any)` with a local
/// `if key_expr.intersects(s.key_expr())` in EVERY one of its seven GET callbacks
/// (`zenoh-ext/src/advanced_subscriber.rs` @ `global_pending_queries`, which
/// every such pair guards).
/// The round that added `_anyke` to wz's GETs took the opt-out at all three sites
/// and added none of the narrowing, which made the RX path strictly more permissive
/// than before the fix: a reply keyed outside the subscription — previously refused
/// by a conformant responder, now explicitly invited — was delivered into the
/// subscriber's callback as though it were a sample on the subscribed keyexpr.
#[allow(clippy::too_many_arguments)]
fn issue_recovery_get<R, T>(
    session: &Session<R, T, Unicast>,
    statesref: &Arc<StateLock>,
    pending: &Arc<PendingGets>,
    keyexpr: &str,
    sub_keyexpr: &str,
    opts: QueryOptions,
    dest: Locality,
    timeout_ms: u32,
    finish: impl Fn(&mut State) -> Option<RecoveryRequest> + Clone + Send + 'static,
) where
    R: SessionRuntime,
    T: TimeSource + 'static,
    SessionLinkActions<R, T>: Send + Sync + 'static,
{
    let reply_states = Arc::clone(statesref);
    let reply_clock = Arc::clone(session.clock());
    let final_states = Arc::clone(statesref);
    let final_pending = Arc::clone(pending);
    let final_finish = finish.clone();
    let final_session = session.downgrade();
    let final_sub = sub_keyexpr.to_owned();
    let sub = sub_keyexpr.to_owned();
    // R2505 — EVERY recovery / history GET carries `QueryTarget::All`, and it
    // is pinned HERE rather than at the three call sites because this helper is
    // the one seam all of them pass through: `session.query` below is the only
    // GET this module issues.
    //
    // Upstream pins the same value on every one of its GETs --
    // `zenoh-ext/src/advanced_subscriber.rs` @ `query_target: QueryTarget::All,`
    // is the default its builder carries, applied at each `.get(..)`.
    //
    // ⚠ WHY IT MATTERS ON THE WIRE, which is where the defect lives: wz's own
    // `query_mode.rs` records that `BEST_MATCHING (0)` is NEVER TRANSMITTED --
    // an absent target ext reads back as BestMatching. So a GET with no target
    // is answered by ONE queryable, and a history GET answered by one queryable
    // can return a strictly smaller history. That is a delivery difference, not
    // a cosmetic one.
    //
    // Fully qualified rather than imported, following this module's existing
    // habit at the `with_consolidation` pins: a `use` is a doc-link edit here
    // (Layer C1bz), and this needs none.
    let opts = opts.with_target(wz_session_core::query_mode::QueryTarget::All);
    let issued = session.query(
        keyexpr,
        opts,
        move |reply: &ReplyRef<'_>| {
            // The `_anyke` counterpart (see this fn's docs): a reply keyed outside
            // the subscription is dropped here rather than delivered as if it were
            // a sample on it. The subscription key is owned because the callback
            // is `'static`; the matcher reads both keys as text.
            if !wz_session_core::keyexpr_match::keyexpr_intersects(&sub, reply.keyexpr) {
                return;
            }
            // R2554 — the SAME entry the live subscription uses, which is what
            // upstream's GET callbacks do (`handle_sample(states, s)`, at every
            // one of them). `live = false`: the GET that produced this reply is
            // the one already in flight, so a gap here must not fan another.
            if let Some(sample) = recovered_sample_from_reply(reply) {
                let _ =
                    lock_state(&reply_states).ingest(sample, false, reply_clock.now_monotonic_ms());
            }
        },
        move |rid| {
            // R311y592 — forget the registration BEFORE running `finish`: a
            // terminal Final means there is nothing left for a teardown to
            // cancel, and `finish` re-enters the state lock.
            final_pending.finish(rid);
            end_recovery_get(
                final_session.upgrade().as_ref(),
                &final_states,
                &final_pending,
                &final_sub,
                dest,
                timeout_ms,
                &final_finish,
            );
        },
    );
    match issued {
        // R311y592 — record the GET so a teardown can cancel it. `record`
        // answers `false` when the subscriber was dropped WHILE this GET was
        // going out, and the only correct response is to undo the registration
        // that has just been made: the guard's `cancel` has already run and
        // will not run again, so an un-undone entry would outlive the
        // subscriber holding the only remaining handle on `State`. Same shape
        // as the cancelled-mid-fan rollback in `wz-capi-pico`'s C `z_get`.
        Ok(handle) => {
            if !pending.record(handle.rid()) {
                session.cancel_pending_query(handle.rid());
            }
        }
        Err(_) => end_recovery_get(
            Some(session),
            statesref,
            pending,
            sub_keyexpr,
            dest,
            timeout_ms,
            &finish,
        ),
    }
}

/// The end of a recovery / history GET: run its `finish` under the [`State`] lock, then issue,
/// with the lock released, the recovery of each hole no GET asked for. With no session left to ask,
/// such a hole is given up, so what lies behind it is still handed on.
#[cfg(feature = "ext-pubsub-advanced-recovery")]
fn end_recovery_get<R, T>(
    session: Option<&Session<R, T, Unicast>>,
    statesref: &Arc<StateLock>,
    pending: &Arc<PendingGets>,
    base_keyexpr: &str,
    dest: Locality,
    timeout_ms: u32,
    finish: &impl Fn(&mut State) -> Option<RecoveryRequest>,
) where
    R: SessionRuntime,
    T: TimeSource + 'static,
    SessionLinkActions<R, T>: Send + Sync + 'static,
{
    let mut request = finish(&mut lock_state(statesref));
    #[cfg(feature = "ext-pubsub-advanced-history")]
    let mut from = 0;
    loop {
        #[cfg(feature = "ext-pubsub-advanced-history")]
        if request.is_none() {
            request = lock_state(statesref).next_hole(&mut from);
        }
        let Some(asked) = request.take() else {
            return;
        };
        match session {
            Some(session) => issue_recovery_query(
                session,
                statesref,
                pending,
                base_keyexpr,
                asked,
                dest,
                timeout_ms,
            ),
            None => request = lock_state(statesref).finish_recovery(asked.tag),
        }
    }
}

/// Issue a sample-driven `_sn={from_sn}..` recovery GET against the gapped
/// source's `@adv` cache and feed the recovered replies back into the
/// per-source ordering. The recovery KE mirrors zenoh's
/// `key_expr/@adv/*/<zid>/<eid>/**` (advanced_subscriber.rs:710-715): the `*`
/// matches the `pub` chunk, the `**` matches the publisher's trailing empty
/// meta chunk. MUST be called with the [`State`] lock RELEASED — `Session::query`
/// re-enters the session (and locks the state again from the reply callback).
#[cfg(feature = "ext-pubsub-advanced-recovery")]
#[allow(clippy::too_many_arguments)]
fn issue_recovery_query<R, T>(
    session: &Session<R, T, Unicast>,
    statesref: &Arc<StateLock>,
    pending: &Arc<PendingGets>,
    base_keyexpr: &str,
    req: RecoveryRequest,
    dest: Locality,
    timeout_ms: u32,
) where
    R: SessionRuntime,
    T: TimeSource + 'static,
    SessionLinkActions<R, T>: Send + Sync + 'static,
{
    let zid_hex = zid_to_zenoh_hex(req.source.zid());
    let recovery_ke = crate::advanced_ke::recovery_get_ke(base_keyexpr, &zid_hex, req.source.eid());
    // Open `_sn=from..` (sample-driven / periodic) or bounded `_sn=from..to`
    // (heartbeat, which knows the publisher's last sn) — zenoh `seq_num_range`.
    // R311y442 — `_anyke` rides the recovery GET for the same reason it rides the
    // history GET: the `@adv` cache answers under the CACHED SAMPLE's keyexpr,
    // which never intersects the `<base>/@adv/*/<zid>/<eid>/**` this is addressed
    // to, and zenoh's responder refuses such a reply unless the querier said it
    // accepts any key. The `_sn` range is separator-independent on its own (it is
    // the only knob here), but it goes through the shared builder so the dialect
    // has ONE spelling rather than two that can drift apart again.
    // A source nothing was delivered of yet is asked from no first number (`_sn=..`), as zenoh's
    // `seq_num_range` writes an open start.
    let from = req.from_sn.map_or_else(String::new, |sn| sn.to_string());
    let sn_part = match req.to_sn {
        Some(to) => format!("_sn={from}..{to}"),
        None => format!("_sn={from}.."),
    };
    let params = wz_session_core::selector_params::anyke_params(&[sn_part]).into_bytes();
    // R311y89 (review C3) — bound the GET with a timeout so the deadline sweep can
    // fire `finish_recovery` if no `@adv` cache answers. R311y326 — the explicit
    // `recovery_query_timeout_ms` (>= 1 ms) is what arms the deadline; a raw 0 would
    // now resolve to the 10s platform default rather than never-expire, so the
    // pre-y326 "else pending_queries wedges the reorder buffer forever" no longer
    // holds on this build. The explicit timeout still pins the recovery bound.
    // The recovery reads each reply's timestamp (`reply.timestamp()` becomes the sample's), and
    // it is the runtime's own query, not an entity of the application: a build that makes
    // timestamps opt-in (`entity-timestamp-opt-in`) must not blind it.
    let opts = QueryOptions::get()
        .with_expose_timestamp(true)
        .with_allowed_destination(dest)
        .with_parameters(params)
        .with_timeout_ms(timeout_ms);
    // R311y836 — PIN THE MODE, do not ride the default. An `_sn` range asks for
    // EVERY sample in the gap; the resolved default is now LATEST
    // (`ConsolidationMode::resolve_auto`), which would collapse a retransmission
    // burst to one sample per keyexpr and silently unfix the very gap this GET
    // exists to close. Both upstreams pay exactly this cost explicitly and for
    // exactly this reason — zenoh-ext at every one of its recovery / history
    // GETs (`zenoh-ext/src/advanced_subscriber.rs` @ `global_pending_queries`)
    // and zenoh-pico immediately after `z_get_options_default`
    // (`vendor/zenoh-pico/src/api/advanced_subscriber.c:915`). The `_time` arm of
    // the resolution would cover the history GETs below but NOT this one, which
    // carries `_sn` and no `_time`; an explicit pin covers all three alike.
    //
    // Gated because the pin is only MEANINGFUL where the capability exists:
    // without `query-consolidation` nothing consolidates and the requirement is
    // already met, so a feature edge here would buy footprint and no behaviour.
    #[cfg(feature = "query-consolidation")]
    let opts = opts.with_consolidation(wz_session_core::query_mode::ConsolidationMode::None);

    // The finish action decrements the source's in-flight count + flushes
    // (`finish_recovery` also handles the C3 failed-to-issue rollback via the
    // shared [`issue_recovery_get`]), naming the source by its row's tag.
    let tag = req.tag;
    issue_recovery_get(
        session,
        statesref,
        pending,
        &recovery_ke,
        base_keyexpr,
        opts,
        dest,
        timeout_ms,
        move |state| state.finish_recovery(tag),
    );
}

/// R311y86 — issue the startup history GET over `<base>/@adv/**` (capped by
/// `_max=N` when `sample_depth` is set + bounded by `_time=[now(-age)..]` when
/// `max_age` is set, R311y98), feeding the recovered cached samples from EVERY
/// publisher into the per-source ordering. On the terminal Final,
/// [`State::finish_history`] clears `history_pending` + flushes the buffered
/// history oldest-first. MUST be called with the [`State`] lock RELEASED.
#[cfg(feature = "ext-pubsub-advanced-history")]
#[allow(clippy::too_many_arguments)]
fn issue_history_query<R, T>(
    session: &Session<R, T, Unicast>,
    statesref: &Arc<StateLock>,
    pending: &Arc<PendingGets>,
    base_keyexpr: &str,
    sample_depth: Option<usize>,
    max_age: Option<core::time::Duration>,
    dest: Locality,
    timeout_ms: u32,
) where
    R: SessionRuntime,
    T: TimeSource + 'static,
    SessionLinkActions<R, T>: Send + Sync + 'static,
{
    let history_ke = crate::advanced_ke::history_get_ke(base_keyexpr);
    // R311y89 (review C3) — bound the GET with a timeout so the deadline sweep can
    // fire `finish_history` if no `@adv` cache answers. Without it `history_pending`
    // stays set forever and EVERY live sample buffers undelivered (the subscriber
    // delivers nothing at all).
    // The recovery reads each reply's timestamp (`reply.timestamp()` becomes the sample's), and
    // it is the runtime's own query, not an entity of the application: a build that makes
    // timestamps opt-in (`entity-timestamp-opt-in`) must not blind it.
    let opts = QueryOptions::get()
        .with_expose_timestamp(true)
        .with_allowed_destination(dest)
        .with_timeout_ms(timeout_ms);
    // R311y86 `_max=N` (sample_depth) + R311y98 `_time=[now(-age)..]` (max_age)
    // ride the one GET; the cache filters on whichever it sees. zenoh emits
    // `now({offset_secs}s)` with offset_secs = -age, i.e. `now(-{age}s)`.
    // R311y442 — the selector is now unconditional (it carries `_anyke` even when
    // neither knob is set), so there is no longer a no-parameters arm.
    let opts = opts.with_parameters(history_selector(sample_depth, max_age).into_bytes());
    // R311y836 — pin the mode; see `issue_sn_recovery_get`'s note for the full
    // reasoning and the seven upstream sites that do the same. A history GET
    // asks the cache for a RING, and `_max=N` alone carries no `_time`, so the
    // resolution's carve-out would not save this call.
    #[cfg(feature = "query-consolidation")]
    let opts = opts.with_consolidation(wz_session_core::query_mode::ConsolidationMode::None);

    // `finish_history` clears `history_pending` + flushes the buffer oldest-first
    // (the shared [`issue_recovery_get`] also runs it on the C3 failed-to-issue
    // path so the subscriber does not buffer live samples forever).
    issue_recovery_get(
        session,
        statesref,
        pending,
        &history_ke,
        base_keyexpr,
        opts,
        dest,
        timeout_ms,
        |state: &mut State| {
            state.finish_history();
            None
        },
    );
}

/// R311y100 — issue a per-publisher HISTORY GET against a single detected late
/// publisher `(zid, eid)`'s `@adv` cache (zenoh advanced_subscriber.rs:847-870).
/// Unlike [`issue_history_query`] (which fans `<base>/@adv/**` over EVERY
/// publisher), this targets the one source via [`recovery_get_ke`] and carries
/// the same `_max` / `_time` history selector. Recovered replies feed the
/// per-source ordering; the terminal Final runs [`State::finish_recovery`] for
/// THIS source (decrement its `pending_queries`, flush when 0 + history idle).
/// MUST be called with the [`State`] lock RELEASED.
#[cfg(feature = "ext-pubsub-advanced-history")]
#[allow(clippy::too_many_arguments)]
fn issue_late_publisher_query<R, T>(
    session: &Session<R, T, Unicast>,
    statesref: &Arc<StateLock>,
    pending: &Arc<PendingGets>,
    base_keyexpr: &str,
    zid: &[u8],
    eid: u32,
    tag: wz_ext_pubsub::advanced_subscriber::SourceTag,
    sample_depth: Option<usize>,
    max_age: Option<core::time::Duration>,
    dest: Locality,
    timeout_ms: u32,
) where
    R: SessionRuntime,
    T: TimeSource + 'static,
    SessionLinkActions<R, T>: Send + Sync + 'static,
{
    let zid_hex = zid_to_zenoh_hex(zid);
    let recovery_ke = crate::advanced_ke::recovery_get_ke(base_keyexpr, &zid_hex, eid);
    // R311y442 — the late-publisher GET shares the history selector, so it picks
    // up the `;` separator and the mandatory `_anyke` with it. This is the site
    // where the omission bit hardest: a publisher detected AFTER the subscriber
    // joined is reachable ONLY through this GET, so without `_anyke` a late
    // publisher's whole cache was unreachable rather than merely stale.
    // The recovery reads each reply's timestamp (`reply.timestamp()` becomes the sample's), and
    // it is the runtime's own query, not an entity of the application: a build that makes
    // timestamps opt-in (`entity-timestamp-opt-in`) must not blind it.
    let opts = QueryOptions::get()
        .with_expose_timestamp(true)
        .with_allowed_destination(dest)
        .with_timeout_ms(timeout_ms)
        .with_parameters(history_selector(sample_depth, max_age).into_bytes());
    // R311y836 — pin the mode; see `issue_sn_recovery_get`. A late publisher's
    // WHOLE cache arrives through this one GET, so consolidating it would leave
    // the subscriber holding a single sample of a ring it just discovered.
    #[cfg(feature = "query-consolidation")]
    let opts = opts.with_consolidation(wz_session_core::query_mode::ConsolidationMode::None);
    issue_recovery_get(
        session,
        statesref,
        pending,
        &recovery_ke,
        base_keyexpr,
        opts,
        dest,
        timeout_ms,
        move |state| state.finish_recovery(tag),
    );
}

/// R2553 — the TIMESTAMPED twin of [`issue_late_publisher_query`]: the history
/// GET for a publisher whose `@adv` token carries the `uhlc` discriminator.
///
/// # The target is the token's OWN key expression
///
/// Upstream queries `Selector::from((s.key_expr(), params))` — the liveliness
/// sample's keyexpr verbatim, i.e. `<base>/@adv/pub/<zid>/uhlc/_`, the exact KE
/// the publisher declared its cache queryable on. The sequenced path above
/// instead builds a `<base>/@adv/*/<zid>/<eid>/**` wildcard, and both reach the
/// same queryable; the difference is that a wildcard form would have to invent a
/// spelling for the `uhlc` chunk in a second place, and this module's `@adv`
/// SSOT exists to stop exactly that. So this one takes the token KE it was
/// handed, which is both the faithful form and the one with no second spelling.
///
/// # No `_sn`, two history knobs
///
/// A timestamped source has no sequence numbers, so there is no range to ask
/// for: the selector is [`history_selector`]'s `_max` + `_time` pair and
/// nothing else — which is what upstream builds here too, the same two
/// `historyconf` knobs its sequenced arm uses. R2550's zero-bound refusal
/// therefore covers this GET as well, because it refuses the knobs before any
/// selector is built from them.
#[cfg(feature = "ext-pubsub-advanced-history")]
#[allow(clippy::too_many_arguments)]
fn issue_timestamped_late_publisher_query<R, T>(
    session: &Session<R, T, Unicast>,
    statesref: &Arc<StateLock>,
    pending: &Arc<PendingGets>,
    base_keyexpr: &str,
    token_keyexpr: &str,
    tag: wz_ext_pubsub::advanced_subscriber::SourceTag,
    sample_depth: Option<usize>,
    max_age: Option<core::time::Duration>,
    dest: Locality,
    timeout_ms: u32,
) where
    R: SessionRuntime,
    T: TimeSource + 'static,
    SessionLinkActions<R, T>: Send + Sync + 'static,
{
    // The recovery reads each reply's timestamp (`reply.timestamp()` becomes the sample's), and
    // it is the runtime's own query, not an entity of the application: a build that makes
    // timestamps opt-in (`entity-timestamp-opt-in`) must not blind it.
    let opts = QueryOptions::get()
        .with_expose_timestamp(true)
        .with_allowed_destination(dest)
        .with_timeout_ms(timeout_ms)
        .with_parameters(history_selector(sample_depth, max_age).into_bytes());
    // R311y836 — pin the mode; see `issue_late_publisher_query`. The argument is
    // identical and the stake is the same: a timestamped publisher's WHOLE cache
    // arrives through this one GET.
    #[cfg(feature = "query-consolidation")]
    let opts = opts.with_consolidation(wz_session_core::query_mode::ConsolidationMode::None);
    issue_recovery_get(
        session,
        statesref,
        pending,
        token_keyexpr,
        base_keyexpr,
        opts,
        dest,
        timeout_ms,
        move |state| state.finish_recovery(tag),
    );
}

/// R2555 — the THIRD late-publisher GET: for a token whose zid chunk does not
/// decode, so there is no source to key a slot on
/// ([`AdvPublisherSource::Unidentified`]). Upstream's own arm,
/// `zenoh-ext/src/advanced_subscriber.rs` @ `} else if s.kind() == SampleKind::Put {`.
///
/// # Why it is accounted GLOBALLY and what that buys
///
/// The other two GETs open a per-source slot so their replies flush in that
/// source's order. This one has no identity to open a slot against, so it rides
/// the GLOBAL count instead — which is upstream's `states.global_pending_queries += 1`
/// paired with its `InitialRepliesHandler`, the same handler the startup
/// `@adv/**` GET uses. The effect is the honest one: every source's buffer
/// holds until this GET finishes too, because a reply from an unidentified
/// publisher may be older than something already buffered and nothing else can
/// say which source it belongs to.
///
/// ⚠ THIS IS THE CALLER THAT MAKES THE COUNT EXCEED ONE, which is why
/// [`State::global_pending_queries`] had to stop being a `bool` in the commit
/// before this one. On a flag, this GET's Final would have released every
/// buffer while the startup GET was still returning older samples.
#[cfg(feature = "ext-pubsub-advanced-history")]
#[allow(clippy::too_many_arguments)]
fn issue_unidentified_late_publisher_query<R, T>(
    session: &Session<R, T, Unicast>,
    statesref: &Arc<StateLock>,
    pending: &Arc<PendingGets>,
    base_keyexpr: &str,
    token_keyexpr: &str,
    sample_depth: Option<usize>,
    max_age: Option<core::time::Duration>,
    dest: Locality,
    timeout_ms: u32,
) where
    R: SessionRuntime,
    T: TimeSource + 'static,
    SessionLinkActions<R, T>: Send + Sync + 'static,
{
    // The recovery reads each reply's timestamp (`reply.timestamp()` becomes the sample's), and
    // it is the runtime's own query, not an entity of the application: a build that makes
    // timestamps opt-in (`entity-timestamp-opt-in`) must not blind it.
    let opts = QueryOptions::get()
        .with_expose_timestamp(true)
        .with_allowed_destination(dest)
        .with_timeout_ms(timeout_ms)
        .with_parameters(history_selector(sample_depth, max_age).into_bytes());
    // R311y836 — pin the mode; see the two GETs above. Same argument, same stake.
    #[cfg(feature = "query-consolidation")]
    let opts = opts.with_consolidation(wz_session_core::query_mode::ConsolidationMode::None);
    issue_recovery_get(
        session,
        statesref,
        pending,
        token_keyexpr,
        base_keyexpr,
        opts,
        dest,
        timeout_ms,
        // The GLOBAL finish, not a per-source one: this GET was counted
        // globally because it has no source to be counted against.
        |state: &mut State| {
            state.finish_history();
            None
        },
    );
}

/// R311y100 — the late-publisher liveliness callback body, factored out as a
/// single source of truth the real liveliness subscriber closure is thin glue
/// over: a plain readability extraction (the closure at the declare site calls
/// only this fn). On a `Put`,
/// open a recovery slot for the detected publisher and issue its per-publisher
/// history GET (OUTSIDE the lock).
///
/// R2553 — BOTH shapes are handled now. A `uhlc` token takes the timestamped
/// arm ([`issue_timestamped_late_publisher_query`]) instead of being declined,
/// which is upstream's own branch at
/// `zenoh-ext/src/advanced_subscriber.rs` @ `if parsed.eid() == KE_UHLC {`,
/// together with its `else if let Ok(eid)` sibling.
#[cfg(feature = "ext-pubsub-advanced-history")]
#[allow(clippy::too_many_arguments)]
fn on_late_publisher_detected<R, T>(
    session: &Session<R, T, Unicast>,
    statesref: &Arc<StateLock>,
    pending: &Arc<PendingGets>,
    base_keyexpr: &str,
    sample_kind: LivelinessSampleKind,
    sample_keyexpr: &str,
    sample_depth: Option<usize>,
    max_age: Option<core::time::Duration>,
    dest: Locality,
    timeout_ms: u32,
) where
    R: SessionRuntime,
    T: TimeSource + 'static,
    SessionLinkActions<R, T>: Send + Sync + 'static,
{
    // A Delete (the token's publisher left) needs no recovery — but it is no
    // longer a bare early return.
    //
    // ⚠ R2553 MEASURED WHAT UPSTREAM DOES INSTEAD OF RETURNING: its Delete arms
    // do exactly one thing, set `state.alive = false`, and that flag has exactly
    // one reader — its retention sweep. R2553 could not follow, because wz
    // reclaimed neither source map, so the flag would have been written by this
    // arm and read by nobody.
    //
    // R2621 BUILT THE READER, so the write lands. `mark_source_gone` sets the
    // flag on both shapes and the sweep is what acts on it; the recovery
    // short-circuit below is unchanged, because a departed publisher still has
    // nothing to recover.
    if sample_kind != LivelinessSampleKind::Put {
        // The write is recovery-scoped because the flag's only reader, the
        // retention sweep, is: see [`Retention`] for why that scope is the
        // configuration's and not an omission.
        #[cfg(feature = "ext-pubsub-advanced-recovery")]
        if let Some(source) = parse_heartbeat_source(AdvancedContract::Zenoh, sample_keyexpr) {
            // `Unidentified` names no source, so there is no state to mark —
            // the same reason it is accounted globally on the Put side.
            if let Some((zid, eid)) = match source {
                AdvPublisherSource::Sequenced { zid, eid } => Some((zid, Some(eid))),
                AdvPublisherSource::Timestamped { zid } => Some((zid, None)),
                AdvPublisherSource::Unidentified => None,
            } {
                lock_state(statesref).set_source_alive(&zid, eid, false);
            }
        }
        return;
    }
    match parse_heartbeat_source(AdvancedContract::Zenoh, sample_keyexpr) {
        Some(AdvPublisherSource::Sequenced { zid, eid }) => {
            let asked = {
                let mut states = lock_state(statesref);
                // R2621 — the token's PUT arm is where `alive` becomes true,
                // upstream's `state.alive = true;`. Ordered before the late-
                // publisher decision so the state exists to mark.
                let asked =
                    states.handle_late_publisher(&zid, eid, session.clock().now_monotonic_ms());
                #[cfg(feature = "ext-pubsub-advanced-recovery")]
                states.set_source_alive(&zid, Some(eid), true);
                asked
            };
            if let Some(tag) = asked {
                issue_late_publisher_query(
                    session,
                    statesref,
                    pending,
                    base_keyexpr,
                    &zid,
                    eid,
                    tag,
                    sample_depth,
                    max_age,
                    dest,
                    timeout_ms,
                );
            }
        }
        Some(AdvPublisherSource::Timestamped { zid }) => {
            let asked = {
                let mut states = lock_state(statesref);
                // R2621 — the `uhlc` twin of the sequenced Put arm above.
                let asked = states
                    .handle_late_timestamped_publisher(&zid, session.clock().now_monotonic_ms());
                #[cfg(feature = "ext-pubsub-advanced-recovery")]
                states.set_source_alive(&zid, None, true);
                asked
            };
            if let Some(tag) = asked {
                issue_timestamped_late_publisher_query(
                    session,
                    statesref,
                    pending,
                    base_keyexpr,
                    sample_keyexpr,
                    tag,
                    sample_depth,
                    max_age,
                    dest,
                    timeout_ms,
                );
            }
        }
        // R2555 — the publisher announced itself but wz cannot read its zid, so
        // no per-source slot can be keyed. Upstream queries it anyway under the
        // GLOBAL count, and so does this.
        Some(AdvPublisherSource::Unidentified) => {
            lock_state(statesref).open_global_history_slot();
            issue_unidentified_late_publisher_query(
                session,
                statesref,
                pending,
                base_keyexpr,
                sample_keyexpr,
                sample_depth,
                max_age,
                dest,
                timeout_ms,
            );
        }
        // R2555 — this arm now means ONE thing, which it did not before: a key
        // expression that is not an `@adv/pub` token, or whose discriminator is
        // neither `uhlc` nor a `u32`. The zid case used to land here too and
        // was the hidden third shape; it has its own arm above.
        None => {}
    }
}

/// R311y83 — run ONE period of the periodic job `job`: each request read under
/// the state lock ([`State::periodic_next`]) and its GET issued
/// OUTSIDE the lock (same re-entrancy discipline as the sample-driven path).
/// Every periodic task of the subscriber runs this one body, the declaration's
/// (`Job::Periodic`) and each source's (`Job::Source`).
#[cfg(feature = "ext-pubsub-advanced-recovery")]
fn run_period<R, T>(
    session: &Session<R, T, Unicast>,
    statesref: &Arc<StateLock>,
    pending: &Arc<PendingGets>,
    base_keyexpr: &str,
    dest: Locality,
    timeout_ms: u32,
    job: Job,
) where
    R: SessionRuntime,
    T: TimeSource + 'static,
    SessionLinkActions<R, T>: Send + Sync + 'static,
{
    let mut from = 0;
    loop {
        // The lock is let go at the end of the statement, so each query is issued without the
        // state held.
        let request = lock_state(statesref).periodic_next(job, &mut from);
        let Some(req) = request else {
            return;
        };
        issue_recovery_query(
            session,
            statesref,
            pending,
            base_keyexpr,
            req,
            dest,
            timeout_ms,
        );
    }
}

/// What a periodic task of the subscriber runs over: the session and the state,
/// both held WEAKLY (R2817, see [`AbortOnDropTask`]), the GET registry and the
/// GETs' shape, and the period.
#[cfg(feature = "ext-pubsub-advanced-recovery")]
struct PeriodicRun<R: SessionRuntime, T: TimeSource> {
    session: WeakSession<R, T, Unicast>,
    state: std::sync::Weak<StateLock>,
    pending: Arc<PendingGets>,
    base_keyexpr: String,
    clock: Arc<T>,
    dest: Locality,
    timeout_ms: u32,
    period_ms: u64,
}

#[cfg(feature = "ext-pubsub-advanced-recovery")]
impl<R, T> PeriodicRun<R, T>
where
    R: SessionRuntime + 'static,
    T: TimeSource + Send + Sync + 'static,
    SessionLinkActions<R, T>: Send + Sync + 'static,
    Session<R, T, Unicast>: Send + 'static,
{
    fn new(
        session: &Session<R, T, Unicast>,
        state: std::sync::Weak<StateLock>,
        pending: &Arc<PendingGets>,
        base_keyexpr: &str,
        dest: Locality,
        timeout_ms: u32,
        period: core::time::Duration,
    ) -> Self {
        Self {
            session: session.downgrade(),
            state,
            pending: Arc::clone(pending),
            base_keyexpr: base_keyexpr.to_owned(),
            clock: Arc::clone(session.clock()),
            dest,
            timeout_ms,
            // R311y87 (review C4) — clamp to >=1ms: a sub-ms Duration truncates
            // to 0, turning the loop into a zero-delay GET storm / busy spin.
            period_ms: (period.as_millis() as u64).max(1),
        }
    }

    /// A task that runs one period of `job` ([`run_period`]) every period, until
    /// it is aborted or the session or the state is gone.
    fn spawn(&self, job: Job) -> AbortOnDropTask {
        let session = self.session.clone();
        let state = self.state.clone();
        let pending = Arc::clone(&self.pending);
        let base_keyexpr = self.base_keyexpr.clone();
        let clock = Arc::clone(&self.clock);
        let (dest, timeout_ms, period_ms) = (self.dest, self.timeout_ms, self.period_ms);
        // The APPLICATION subsystem — upstream's own choice for the same
        // task: `ZRuntime::Application.spawn` wraps `spawn_periodic_queries`
        // (`zenoh-ext/src/advanced_subscriber.rs`
        // @ `AbortOnDropHandle::new(ZRuntime::Application.spawn(`). It issues GETs
        // on the consumer's behalf, so it is application work even though
        // nothing awaits it.
        AbortOnDropTask::new(
            crate::runtime_pool::WzRuntime::Application.spawn(async move {
                loop {
                    clock.sleep(period_ms).await;
                    let (Some(session), Some(state)) = (session.upgrade(), state.upgrade()) else {
                        return;
                    };
                    run_period(
                        &session,
                        &state,
                        &pending,
                        &base_keyexpr,
                        dest,
                        timeout_ms,
                        job,
                    );
                }
            }),
        )
    }
}

/// The tasks of each source's periodic job, one row for each row of the machine's
/// table of sources up to the last that ran one, which the machine's job signal fills and empties
/// ([`State::with_source_jobs`]). A start for a row that holds a task replaces it,
/// as zenoh replaces a source's `periodic_task` (the history get's end starts
/// every source's again); once the subscriber is taken down no start is taken.
#[cfg(feature = "ext-pubsub-advanced-recovery")]
struct SourceTasks {
    closing: std::sync::atomic::AtomicBool,
    rows: std::sync::Mutex<Vec<Option<(u64, AbortOnDropTask)>>>,
}

#[cfg(feature = "ext-pubsub-advanced-recovery")]
impl SourceTasks {
    fn new() -> Self {
        Self {
            closing: std::sync::atomic::AtomicBool::new(false),
            rows: std::sync::Mutex::new(Vec::new()),
        }
    }

    /// Take the machine's `job` signal: a start runs the task `spawn` makes in the
    /// source's row, a stop ends the row's task if it is still that source's.
    /// Whether it was taken.
    fn take(&self, job: JobOut, spawn: impl FnOnce(Job) -> AbortOnDropTask) -> bool {
        let (JobOut::Start(word) | JobOut::Stop(word)) = job;
        // The rows are only ever replaced or emptied whole, so a holder that
        // panicked left none half written.
        let mut rows = self
            .rows
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        // Read under the rows' lock, which the teardown takes after setting it,
        // so no start lands after the teardown emptied the rows.
        if self.closing.load(std::sync::atomic::Ordering::SeqCst) {
            return false;
        }
        let slot = SourceTag::of_word(word).slot();
        if matches!(job, JobOut::Start(_)) && slot >= rows.len() {
            rows.resize_with(slot + 1, || None);
        }
        let Some(row) = rows.get_mut(slot) else {
            return matches!(job, JobOut::Stop(_));
        };
        match job {
            JobOut::Start(_) => {
                // The task the row held before, if any, is aborted as it drops.
                *row = Some((word, spawn(Job::Source(word))));
            }
            JobOut::Stop(_) => {
                if row.as_ref().is_some_and(|(held, _)| *held == word) {
                    *row = None;
                }
            }
        }
        true
    }

    /// Stop every task and refuse every start from here: the subscriber is taken down.
    fn close(&self) {
        self.closing
            .store(true, std::sync::atomic::Ordering::SeqCst);
        let mut rows = self
            .rows
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        for row in rows.iter_mut() {
            *row = None;
        }
    }
}

/// The subscriber's handle on its sources' tasks: dropping it stops them
/// ([`SourceTasks::close`]), and [`Self::detach`] leaves them to the machine for a
/// backgrounded subscriber, whose machine goes on starting and stopping them.
#[cfg(feature = "ext-pubsub-advanced-recovery")]
struct SourceJobs {
    tasks: Arc<SourceTasks>,
    armed: bool,
}

#[cfg(feature = "ext-pubsub-advanced-recovery")]
impl SourceJobs {
    fn detach(mut self) {
        self.armed = false;
    }
}

#[cfg(feature = "ext-pubsub-advanced-recovery")]
impl Drop for SourceJobs {
    fn drop(&mut self) {
        if self.armed {
            self.tasks.close();
        }
    }
}

/// RAII handle for the subscriber's timer tasks — each periodic job's loop
/// (thin glue over [`run_period`])
/// and the R2621 retention sweep (thin glue over
/// [`State::reclaim_expired_sources`]). Dropping it aborts the loop, so an
/// undeclared subscriber stops re-asking and stops sweeping at once.
///
/// R2817 — ONE type for both, as upstream holds both in one
/// (`zenoh-ext/src/advanced_subscriber.rs` @ `_gc_task: AbortOnDropHandle<()>,`
/// and `periodic_task: Option<AbortOnDropHandle<()>>,`), and DETACHABLE,
/// because a backgrounded subscriber has no handle left to hold it. What ends
/// a detached loop is the loop itself: each task holds only WEAK references to
/// the state and the session, which is upstream's own shape
/// (`zenoh-ext/src/advanced_subscriber.rs` @ `async fn gc_task(statesref: Weak<Mutex<State>>, retention_period: Duration) {`),
/// and returns on the first tick either is gone. Until R2817 the tasks held
/// both strongly and relied on this abort alone — which is also why a
/// backgrounded subscriber could not be built on them: a detached task
/// holding its session strongly keeps that session alive forever.
#[cfg(feature = "ext-pubsub-advanced-recovery")]
struct AbortOnDropTask {
    /// `Some` until [`Self::detach`] takes it.
    handle: Option<tokio::task::JoinHandle<()>>,
}

#[cfg(feature = "ext-pubsub-advanced-recovery")]
impl AbortOnDropTask {
    fn new(handle: tokio::task::JoinHandle<()>) -> Self {
        Self {
            handle: Some(handle),
        }
    }

    /// Let the task run on without this handle; it ends when its weak
    /// references stop upgrading.
    fn detach(mut self) {
        self.handle.take();
    }
}

#[cfg(feature = "ext-pubsub-advanced-recovery")]
impl Drop for AbortOnDropTask {
    fn drop(&mut self) {
        if let Some(handle) = self.handle.take() {
            handle.abort();
        }
    }
}

/// RAII teardown for the subscriber's in-flight recovery / history GETs: on
/// drop, unregister every one that has not reached its terminal Final.
///
/// R2816 — it holds the session. It held a boxed cancel closure because
/// [`AdvancedSubscriber`] was generic over `R` alone; the subscriber is
/// `(R, T)` now, and `Session::cancel_pending_query` needs no bound a `Drop`
/// impl could not carry.
///
/// R2817 — and it can be DISARMED, for [`AdvancedSubscriber::background`]: a
/// backgrounded subscriber is still running, so the GETs it has in flight are
/// still its own and must complete rather than be cancelled. They end with
/// the session, whose reply registry holds them.
#[cfg(feature = "ext-pubsub-advanced-recovery")]
struct RecoveryCancel<R: SessionRuntime, T: TimeSource> {
    pending: Arc<PendingGets>,
    session: Session<R, T, Unicast>,
    /// `true` until [`Self::disarm`]; the `Drop` cancels only while armed.
    armed: bool,
}

#[cfg(feature = "ext-pubsub-advanced-recovery")]
impl<R: SessionRuntime, T: TimeSource> RecoveryCancel<R, T> {
    fn disarm(mut self) {
        self.armed = false;
    }
}

#[cfg(feature = "ext-pubsub-advanced-recovery")]
impl<R: SessionRuntime, T: TimeSource> Drop for RecoveryCancel<R, T> {
    fn drop(&mut self) {
        if !self.armed {
            return;
        }
        for rid in self.pending.cancel() {
            self.session.cancel_pending_query(rid);
        }
    }
}

/// A live advanced subscriber bound to a [`Session`]: owns the wrapped
/// plain [`Subscriber`] (RAII: dropping it undeclares) whose callback runs
/// the per-source ordering / de-duplication state machine.
///
/// R2816 — GENERIC OVER THE SESSION'S `T` AND HOLDING THE SESSION, the shape
/// `AdvancedPublisher<R, T>` has had all along and upstream's has too (its
/// `detect_publishers` reaches the session through the wrapped subscriber).
/// It was `R`-only, and three members of this struct had to be type-erased to
/// `Box<dyn Send>` or a boxed closure for exactly that reason; `detect_publishers`
/// could not be written at all, because nothing on the handle could declare.
pub struct AdvancedSubscriber<
    R: SessionRuntime = crate::runtime_impl::TokioRuntime,
    T: TimeSource = crate::runtime_impl::TokioTime,
> {
    // ⚠ THE FIELD ORDER IS THE RETRACTION ORDER, and for the entities it is
    // zenoh-pico's: the subscription, then the late-publisher subscription, then
    // the heartbeat subscription, then the detection token
    // (`vendor/zenoh-pico/src/api/advanced_subscriber.c` @
    // `z_result_t _ze_advanced_subscriber_undeclare(_ze_advanced_subscriber_t *sub) {`
    // undeclares the first three, and the token goes with the state it lives in).
    // Rust drops fields in the order they are declared. Each entity is [`Held`]
    // with the declaration that names it, so a host that declares keys retracts
    // each key right after its entity, which is where a peer sees it.
    _subscriber: Held<Subscriber<R>>,
    /// R2816 — the session this subscriber was declared on; see the type doc.
    session: Session<R, T, Unicast>,
    /// R2815 — the global identity [`Self::id`] reports; see [`global_id_of`].
    id: EntityGlobalId,
    /// The shared ordering state — upstream's `statesref`, and for the same
    /// reason upstream keeps it on the handle: a sample-miss listener is
    /// declared on the SUBSCRIBER after it exists, so the handle must be able
    /// to reach the registry the callbacks fire into.
    ///
    /// R2814 — unconditional. R311y83 kept it only so a test could drive a
    /// recovery tick, and R311y95 then gated it `cfg(test)` because production
    /// never read it; [`Self::sample_miss_listener`] is the production reader
    /// that makes it a real field in every build.
    statesref: Arc<StateLock>,
    /// R311y83 — the declaration's periodic task (RAII abort-on-drop), `Some` only
    /// when a period was set and the jobs run from the declaration
    /// (`PeriodicJobs::AtDeclare`).
    #[cfg(feature = "ext-pubsub-advanced-recovery")]
    _periodic: Option<AbortOnDropTask>,
    /// The tasks of each source's periodic job (`PeriodicJobs::PerSource`), which the machine
    /// starts and stops; dropping the handle stops them and every start after it.
    #[cfg(feature = "ext-pubsub-advanced-recovery")]
    _source_jobs: Option<SourceJobs>,
    /// R2621 — the retention sweep's RAII handle. Held so a dropped subscriber
    /// stops sweeping; see [`AbortOnDropTask`].
    #[cfg(feature = "ext-pubsub-advanced-recovery")]
    _retention: Option<AbortOnDropTask>,
    /// R311y592 — the in-flight recovery / history GET cancellation (RAII
    /// cancel-on-drop), `None` only for the plain [`Self::declare`] form, which
    /// issues no GET at all. Aborting `_periodic` stops the subscriber ASKING;
    /// this is what stops it ANSWERING — the two are separate teardowns because
    /// a GET already on the wire outlives the timer that started it.
    #[cfg(feature = "ext-pubsub-advanced-recovery")]
    _recovery_cancel: Option<RecoveryCancel<R, T>>,
    /// R311y100 — the late-publisher-detection LIVELINESS subscriber on
    /// `<ke>/@adv/pub/**` (RAII undeclare-on-drop), `Some` only when
    /// `HistoryConfig::detect_late_publishers` was set.
    #[cfg(feature = "ext-pubsub-advanced-history")]
    _liveliness_sub: Option<Held<crate::session::LivelinessSubscriber<R, T>>>,
    /// R311y84 — the heartbeat subscriber on `<ke>/@adv/pub/**` (RAII
    /// undeclare-on-drop), `Some` only when `RecoveryConfig::heartbeat` was set.
    #[cfg(feature = "ext-pubsub-advanced-recovery")]
    _heartbeat_sub: Option<Held<Subscriber<R>>>,
    /// R311y826 — the `@adv/sub` DETECTION liveliness token (RAII
    /// undeclare-on-drop), `Some` only when
    /// [`AdvancedSubscriberOptions::subscriber_detection`] was set.
    ///
    /// The sibling of the publisher's `@adv/pub` token: this is what makes the
    /// subscriber visible to a third party, and dropping the subscriber must
    /// retract it, or an observer keeps seeing a subscriber that is gone.
    ///
    /// R2816 — the token itself rather than R311y826's `DetectionTokenGuard`,
    /// a `Box<dyn Send>` that existed only because this struct had no `T`.
    _detection_token: Option<Held<crate::session::LivelinessToken<R, T>>>,
    /// The host's naming of the entities, kept for [`Self::background`]: a
    /// backgrounded subscriber has no handle left to let go of the declarations
    /// that name its entities, so it hands them back to the host that made them.
    forms: Option<FormsHandle>,
}

#[cfg(feature = "ext-pubsub-advanced-recovery")]
impl<R: SessionRuntime, T: TimeSource> AdvancedSubscriber<R, T> {
    /// Whether this subscriber holds a heartbeat subscription, which
    /// [`declare_with_options`](Self::declare_with_options) declares where its
    /// recovery asks for one.
    pub fn heartbeat_channel_is_live(&self) -> bool {
        self._heartbeat_sub.is_some()
    }
}

/// R2815 — the subscriber's global identity: its session's zid and the id its
/// declaration carries on the wire, which is upstream's
/// `zenoh-ext/src/advanced_subscriber.rs` @ `pub fn id(&self) -> EntityGlobalId {`
/// delegating to the plain subscriber's own id.
///
/// The eid is the plain subscription's id because that IS what the
/// declaration sends (`announce_subscriber`: "the wire subscriber id IS the
/// local SubscriptionId").
fn global_id_of<R: SessionRuntime>(zid: SessionZid, subscriber: &Subscriber<R>) -> EntityGlobalId {
    EntityGlobalId::of_session(zid, subscriber.id().entity_id())
}

/// The identity a subscriber reports: its host's, when the host has one
/// ([`DeclarationForms::entity_id`]), else the plain subscription's own
/// ([`global_id_of`]).
///
/// A host that declares this subscriber once per connection has one identity
/// for it and as many plain subscription ids as it has connections, and the
/// identity is what the detection token is named with.
fn identity_of<R: SessionRuntime>(
    zid: SessionZid,
    subscriber: &Subscriber<R>,
    forms: Option<&FormsHandle>,
) -> EntityGlobalId {
    match forms.and_then(|f| f.forms().entity_id()) {
        Some(eid) => EntityGlobalId::of_session(zid, eid),
        None => global_id_of(zid, subscriber),
    }
}

/// What `forms` says about one entity, the literal form when it says nothing.
fn form_of(
    forms: Option<&FormsHandle>,
    ask: impl FnOnce(&dyn DeclarationForms) -> EntityForm,
) -> EntityForm {
    forms.map(|f| ask(f.forms())).unwrap_or_default()
}

/// Declare a plain subscription on `keyexpr` in `form`: announced literally or
/// on a declared key, retracted the way the form says, and held together with
/// what names it.
fn declare_subscription<R, T>(
    session: &Session<R, T, Unicast>,
    keyexpr: &str,
    form: &EntityForm,
    options: SubscribeOptions,
    callback: impl FnMut(&SampleRef<'_>) + Send + 'static,
) -> Result<Held<Subscriber<R>>, AdvancedSubscribeError>
where
    R: SessionRuntime,
    T: TimeSource + 'static,
    SessionLinkActions<R, T>: Send + Sync + 'static,
{
    let options = options.with_retraction_naming(
        form.retraction()
            .map(|key| crate::session::RetractionName::of(*key, keyexpr)),
    );
    let subscriber = if form.is_literal() {
        session.declare_subscriber(keyexpr.to_owned(), options, callback)?
    } else {
        session.declare_subscriber_aliased(form.mapping_id(), form.suffix(), options, callback)?
    };
    Ok(Held::new(subscriber, form))
}

/// R2814 — the surface every build has, whatever the recovery feature says:
/// the handle's own accessors and the miss-listener declarations.
impl<R: SessionRuntime, T: TimeSource> AdvancedSubscriber<R, T> {
    /// R2815 — this subscriber's global identity, upstream's
    /// `zenoh-ext/src/advanced_subscriber.rs` @ `pub fn id(&self) -> EntityGlobalId {`.
    ///
    /// The same pair its `@adv/sub` detection token is named with, by
    /// construction: both are read from here.
    pub fn id(&self) -> EntityGlobalId {
        self.id
    }

    /// R2815 — the key expression this subscriber subscribes to, upstream's
    /// `zenoh-ext/src/advanced_subscriber.rs` @ `pub fn key_expr(&self) -> &KeyExpr<'static> {`.
    ///
    /// Spelled `keyexpr` like the plain [`Subscriber::keyexpr`] and
    /// `AdvancedPublisher::keyexpr` (R2619): one concept, one spelling in this
    /// crate.
    pub fn keyexpr(&self) -> &str {
        self._subscriber.entity.keyexpr()
    }

    /// R2815 — undeclare this subscriber, upstream's
    /// `zenoh-ext/src/advanced_subscriber.rs` @ `pub fn undeclare(self) -> SubscriberUndeclaration<()> {`.
    ///
    /// Consuming and infallible, the shape R2619 gave the advanced publisher
    /// for the same reason: every piece of this subscriber's wire and task
    /// state retracts on drop — the plain subscription, the heartbeat and
    /// late-publisher subscribers, the detection token, the recovery and
    /// retention tasks and the in-flight GETs. What the method adds is that the
    /// caller says WHEN, at a point after which the handle no longer exists.
    pub fn undeclare(self) {
        drop(self);
    }

    /// R2817 — run this subscriber in the BACKGROUND until its session is
    /// dropped, with no handle left to retract it: upstream's
    /// `zenoh-ext/src/advanced_subscriber.rs` @ `pub fn background(self) -> AdvancedSubscriberBuilder<'a, 'b, 'c, Callback<Sample>, true> {`.
    ///
    /// Upstream resolves that builder by setting its plain subscribers to the
    /// background (`zenoh-ext/src/advanced_subscriber.rs` @ `fn set_background_impl(&mut self, background: bool) {`)
    /// and keeps everything else in the state their callbacks share, so the
    /// whole subscriber lives exactly as long as those callbacks — until the
    /// session closes. Every piece here reaches that same lifetime: the live,
    /// heartbeat and late-publisher subscriptions stay declared, the detection
    /// token stays asserted, the GETs in flight run to their Final, and the
    /// timer tasks run on until their weak references stop upgrading.
    ///
    /// Nothing left behind holds the session strongly, which is what makes
    /// "until the session is dropped" true rather than "forever": each
    /// callback and task downgrades it (see the private `AbortOnDropTask`).
    ///
    /// A method on the handle rather than a declare flag, as
    /// [`SampleMissListener::background`] and the plain subscriber's are in
    /// this crate; upstream offers it on the builder, which wz does not have.
    pub fn background(self) {
        let Self {
            _subscriber,
            session: _,
            id: _,
            statesref: _,
            #[cfg(feature = "ext-pubsub-advanced-recovery")]
            _periodic,
            #[cfg(feature = "ext-pubsub-advanced-recovery")]
            _source_jobs,
            #[cfg(feature = "ext-pubsub-advanced-recovery")]
            _retention,
            #[cfg(feature = "ext-pubsub-advanced-recovery")]
            _recovery_cancel,
            #[cfg(feature = "ext-pubsub-advanced-recovery")]
            _heartbeat_sub,
            #[cfg(feature = "ext-pubsub-advanced-history")]
            _liveliness_sub,
            _detection_token,
            forms,
        } = self;
        // What names an entity is handed to the host that made it, since nothing
        // is left to let it go after the entity: the entity stays declared for
        // the session's life, and so must its name.
        let retain = |keeps: Option<Kept>| {
            if let (Some(forms), Some(keeps)) = (forms.as_ref(), keeps) {
                forms.forms().retain(keeps);
            }
        };
        // In the order the entities retract, which is the order the host will
        // let their names go in.
        let Held { entity, _keeps } = _subscriber;
        entity.background();
        retain(_keeps);
        #[cfg(feature = "ext-pubsub-advanced-history")]
        if let Some(Held { entity, _keeps }) = _liveliness_sub {
            entity.background();
            retain(_keeps);
        }
        #[cfg(feature = "ext-pubsub-advanced-recovery")]
        {
            for task in [_periodic, _retention].into_iter().flatten() {
                task.detach();
            }
            if let Some(jobs) = _source_jobs {
                jobs.detach();
            }
            if let Some(cancel) = _recovery_cancel {
                cancel.disarm();
            }
            if let Some(Held { entity, _keeps }) = _heartbeat_sub {
                entity.background();
                retain(_keeps);
            }
        }
        if let Some(Held { entity, _keeps }) = _detection_token {
            entity.background();
            retain(_keeps);
        }
    }

    /// R2816 — watch the advanced PUBLISHERS of this subscriber's key
    /// expression come and go, upstream's
    /// `zenoh-ext/src/advanced_subscriber.rs` @ `pub fn detect_publishers(&self) -> LivelinessSubscriberBuilder<'_, '_, DefaultHandler> {`.
    ///
    /// A liveliness subscriber on `<keyexpr>/@adv/pub/**`, which is where a
    /// publisher that opts into detection declares its token; `callback` sees
    /// each one appear (`Put`) and go (`Delete`). Upstream returns the plain
    /// liveliness builder, so the caller picks history and handler there;
    /// here `options` carries the same choice, and the returned handle is the
    /// plain one, undeclared on drop.
    pub fn detect_publishers(
        &self,
        options: crate::session::LivelinessSubscriberOptions,
        callback: impl FnMut(crate::declare::LivelinessSample<'_>) + Send + 'static,
    ) -> Result<
        crate::session::LivelinessSubscriber<R, T>,
        crate::session::LivelinessSubscriberAliasError,
    > {
        self.session.declare_liveliness_subscriber(
            crate::advanced_ke::publisher_detection_ke(self.keyexpr()),
            options,
            callback,
        )
    }

    /// Declare a sample-miss listener: `callback` receives a [`Miss`] for every
    /// forward gap this subscriber detects on a sequenced source from now on.
    /// Upstream's `zenoh-ext/src/advanced_subscriber.rs` @ `pub fn sample_miss_listener(&self) -> SampleMissListenerBuilder<'_, DefaultHandler> {`
    /// in its `.callback(..)` form.
    ///
    /// Any number may be declared, and each is retracted on its own — by
    /// dropping the returned handle or calling [`SampleMissListener::undeclare`];
    /// [`SampleMissListener::background`] keeps one for the subscriber's life.
    ///
    /// A listener hears only misses detected AFTER it is declared, as
    /// upstream's does: a hole already reported to nobody is not replayed.
    pub fn sample_miss_listener<F>(&self, callback: F) -> SampleMissListener
    where
        F: FnMut(Miss) + Send + 'static,
    {
        let id = lock_state(&self.statesref)
            .miss_handlers()
            .register(Box::new(callback));
        SampleMissListener::new(id, Arc::downgrade(&self.statesref))
    }

    /// Declare a sample-miss listener whose misses arrive on a channel —
    /// upstream's DEFAULT form, `sample_miss_listener()` resolved with its
    /// `DefaultHandler`, a FIFO the caller receives from.
    ///
    /// Unbounded, as `LivelinessSubscriber`'s channel form is in this crate:
    /// a miss is reported under the subscriber's state lock, so a bounded
    /// channel that blocked on a slow reader would stall sample delivery for
    /// every source — the opposite of what reporting a gap is for.
    pub fn sample_miss_listener_with_channel(
        &self,
    ) -> (
        SampleMissListener,
        tokio::sync::mpsc::UnboundedReceiver<Miss>,
    ) {
        let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
        let listener = self.sample_miss_listener(move |miss| {
            // A receiver that has gone away is a listener nobody reads; the
            // miss is dropped exactly as it is with no listener at all.
            let _ = tx.send(miss);
        });
        (listener, rx)
    }

    /// R2819 — [`Self::declare`] with the samples handed to a queue instead of
    /// a callback: upstream's handler form, `zenoh-ext/src/advanced_subscriber.rs`
    /// @ `pub fn with<Handler>(self, handler: Handler) -> AdvancedSubscriberBuilder<'a, 'b, 'c, Handler>`,
    /// whose default resolves to a FIFO the caller receives from, through
    /// @ `pub fn handler(&self) -> &Handler {`.
    ///
    /// BOUNDED, AND IT WAITS RATHER THAN DROPS. Upstream's FIFO blocks its
    /// sender when full; this is the crate's same answer for a plain
    /// subscription, [`Session::declare_subscriber_buffered`]: a delivery
    /// stages and returns, and the drive loop awaits capacity at its drain. So
    /// a slow reader slows this session instead of losing samples, and it is
    /// safe that the advanced subscriber delivers under its state lock —
    /// staging never waits. `capacity` sizes the memory a slow reader may pin,
    /// as for the plain form.
    ///
    /// The receiver and drain handle are returned beside the subscriber, as
    /// the plain form returns theirs; upstream reaches its handler through the subscriber instead.
    ///
    /// # Panics
    ///
    /// If `capacity` is 0: a queue nothing can enter is a subscription the
    /// loop would wait on forever.
    #[allow(clippy::type_complexity)]
    pub fn declare_buffered(
        session: &Session<R, T, Unicast>,
        keyexpr: impl Into<String>,
        capacity: usize,
    ) -> Result<
        (
            Self,
            tokio::sync::mpsc::Receiver<Sample>,
            crate::session::BufferedDrainStage,
        ),
        AdvancedSubscribeError,
    >
    where
        T: TimeSource + 'static,
        SessionLinkActions<R, T>: Send + Sync + 'static,
        <R as SessionRuntime>::IterationWork: crate::session::BufferedWork,
    {
        let (deliver, rx, drain_stage) = session.buffered_delivery::<Sample>(capacity);
        let subscriber = Self::declare(session, keyexpr, deliver)?;
        Ok((subscriber, rx, drain_stage))
    }

    /// R2819 — [`Self::declare_with_options`] with the samples on a queue; see
    /// [`Self::declare_buffered`]. Every delivery path the options arm — live,
    /// recovered, history, and a flushed reorder buffer — reaches the queue,
    /// because all of them deliver through the one `on_sample` this stages.
    ///
    /// # Panics
    ///
    /// If `capacity` is 0, as [`Self::declare_buffered`].
    #[allow(clippy::type_complexity)]
    pub fn declare_with_options_buffered(
        session: &Session<R, T, Unicast>,
        keyexpr: impl Into<String>,
        options: AdvancedSubscriberOptions,
        capacity: usize,
    ) -> Result<
        (
            Self,
            tokio::sync::mpsc::Receiver<Sample>,
            crate::session::BufferedDrainStage,
        ),
        AdvancedSubscribeError,
    >
    where
        R: 'static,
        T: TimeSource + Send + Sync + 'static,
        SessionLinkActions<R, T>: Send + Sync + 'static,
        Session<R, T, Unicast>: Send + 'static,
        <R as SessionRuntime>::IterationWork: crate::session::BufferedWork,
    {
        let (deliver, rx, drain_stage) = session.buffered_delivery::<Sample>(capacity);
        let subscriber = Self::declare_with_options(session, keyexpr, options, deliver)?;
        Ok((subscriber, rx, drain_stage))
    }
}

#[cfg(not(feature = "ext-pubsub-advanced-recovery"))]
impl<R: SessionRuntime, T: TimeSource> AdvancedSubscriber<R, T> {
    /// Declare an advanced subscriber on `keyexpr`. `on_sample` receives
    /// each in-order / de-duplicated [`Sample`]; a detected forward gap on a
    /// sequenced source is reported to the listeners declared through
    /// [`Self::sample_miss_listener`].
    pub fn declare<OnSample>(
        session: &Session<R, T, Unicast>,
        keyexpr: impl Into<String>,
        on_sample: OnSample,
    ) -> Result<Self, AdvancedSubscribeError>
    where
        T: TimeSource + 'static,
        SessionLinkActions<R, T>: Send + Sync + 'static,
        OnSample: FnMut(Sample) + Send + 'static,
    {
        Self::declare_ordering(session, keyexpr, Locality::Any, None, on_sample)
    }

    /// R2819 — declare an advanced subscriber from [`AdvancedSubscriberOptions`]
    /// in a build without recovery, where the options that exist are the two
    /// upstream offers on every advanced subscriber: the live subscription's
    /// origin and subscriber detection.
    ///
    /// Its bounds are the recovery build's `declare_with_options` bounds, not
    /// this build's lighter [`Self::declare`] ones, so compiling recovery in
    /// cannot tighten the signature under a caller (the invariant R311y88
    /// states for `declare`).
    pub fn declare_with_options<OnSample>(
        session: &Session<R, T, Unicast>,
        keyexpr: impl Into<String>,
        options: AdvancedSubscriberOptions,
        on_sample: OnSample,
    ) -> Result<Self, AdvancedSubscribeError>
    where
        R: 'static,
        T: TimeSource + Send + Sync + 'static,
        SessionLinkActions<R, T>: Send + Sync + 'static,
        Session<R, T, Unicast>: Send + 'static,
        OnSample: FnMut(Sample) + Send + 'static,
    {
        let mut declared = Self::declare_ordering(
            session,
            keyexpr,
            options.allowed_origin,
            options.forms.clone(),
            on_sample,
        )?;
        // Declared last, as the recovery build declares it: a token that
        // outraces its own subscription tells an observer something untrue.
        // A refusal drops `declared`, which retracts the subscription.
        declared._detection_token =
            declare_detection_token(session, declared.keyexpr(), &options, declared.id)?;
        Ok(declared)
    }

    /// The ordering subscriber both declare forms of this build share.
    fn declare_ordering<OnSample>(
        session: &Session<R, T, Unicast>,
        keyexpr: impl Into<String>,
        allowed_origin: Locality,
        forms: Option<FormsHandle>,
        on_sample: OnSample,
    ) -> Result<Self, AdvancedSubscribeError>
    where
        T: TimeSource + 'static,
        SessionLinkActions<R, T>: Send + Sync + 'static,
        OnSample: FnMut(Sample) + Send + 'static,
    {
        let state = Arc::new(StateLock::new(
            State::new(owned_samples(on_sample), MissHandlers::default())
                .ok_or(AdvancedSubscribeError::NoRoom)?,
        ));
        let cb_state = Arc::clone(&state);
        let cb_clock = Arc::clone(session.clock());
        let keyexpr: String = keyexpr.into();
        let form = form_of(forms.as_ref(), |f| f.subscriber(&keyexpr));
        let subscriber = declare_subscription(
            session,
            &keyexpr,
            &form,
            SubscribeOptions::default().with_allowed_origin(allowed_origin),
            move |view: &SampleRef<'_>| {
                lock_state(&cb_state).handle(view, cb_clock.now_monotonic_ms());
            },
        )?;
        let id = identity_of(session.zid(), &subscriber.entity, forms.as_ref());
        Ok(Self {
            _subscriber: subscriber,
            session: session.clone(),
            id,
            statesref: state,
            // The option-free `declare()` cannot ask for detection.
            _detection_token: None,
            forms,
        })
    }
}

#[cfg(feature = "ext-pubsub-advanced-recovery")]
impl<R: SessionRuntime, T: TimeSource> AdvancedSubscriber<R, T> {
    /// Declare a plain advanced subscriber (no recovery): a forward gap is
    /// reported to the declared miss listeners and delivers past the hole. See
    /// [`Self::declare_with_options`] for the gap-recovering form.
    ///
    /// R311y88 (review H1) — this form does NOT route through `declare_impl`
    /// (which `tokio::spawn`s + whose callback captures the session): it builds
    /// a non-spawning subscriber whose callback only orders. Its bounds are
    /// therefore IDENTICAL to the recovery-OFF build's `declare` — so toggling
    /// `ext-pubsub-advanced-recovery` (an additive feature) cannot tighten this
    /// signature and break a downstream `declare` caller (the signature-stability
    /// invariant). The spawn-requiring bounds live only on `declare_with_options`.
    pub fn declare<OnSample>(
        session: &Session<R, T, Unicast>,
        keyexpr: impl Into<String>,
        on_sample: OnSample,
    ) -> Result<Self, AdvancedSubscribeError>
    where
        T: TimeSource + 'static,
        SessionLinkActions<R, T>: Send + Sync + 'static,
        OnSample: FnMut(Sample) + Send + 'static,
    {
        let state = Arc::new(StateLock::new(
            State::new(owned_samples(on_sample), MissHandlers::default())
                .ok_or(AdvancedSubscribeError::NoRoom)?,
        ));
        let cb_state = Arc::clone(&state);
        let cb_clock = Arc::clone(session.clock());
        let subscriber = session.declare_subscriber(
            keyexpr,
            SubscribeOptions::default(),
            move |view: &SampleRef<'_>| {
                // retransmission off + no history -> `handle_live` never returns a
                // RecoveryRequest, so the callback neither captures the session nor
                // spawns. Identical behaviour to the recovery-OFF `handle`
                // (forward gap = Miss + deliver), with no spawn-requiring bounds.
                let _ = lock_state(&cb_state).handle_live(view, cb_clock.now_monotonic_ms());
            },
        )?;
        let id = global_id_of(session.zid(), &subscriber);
        Ok(Self {
            // The option-free form has no host to name anything: literal.
            _subscriber: Held::new(subscriber, &EntityForm::literal()),
            session: session.clone(),
            id,
            statesref: state,
            _periodic: None,
            _source_jobs: None,
            #[cfg(feature = "ext-pubsub-advanced-recovery")]
            _retention: None,
            // The plain miss-form `declare()` issues no recovery / history GET
            // (its callback only orders), so there is nothing to cancel.
            _recovery_cancel: None,
            _heartbeat_sub: None,
            // The plain miss-form `declare()` never sets history, so no
            // late-publisher liveliness subscriber.
            #[cfg(feature = "ext-pubsub-advanced-history")]
            _liveliness_sub: None,
            // The option-free `declare()` cannot ask for detection.
            _detection_token: None,
            forms: None,
        })
    }

    /// Declare a configured advanced subscriber from [`AdvancedSubscriberOptions`]:
    /// any combination of retransmission (gap recovery), a startup history query,
    /// the GET locality, and the GET timeout. Recovery and history are INDEPENDENT
    /// (zenoh `.recovery()` / `.history()`): `options` with only `history` set is a
    /// history-without-retransmission subscriber. With recovery on, a forward gap is
    /// buffered and a sample-driven `_sn`-range recovery GET refills it from the
    /// publisher's `@adv` cache; a miss listener hears only a hole recovery does
    /// NOT fill. With recovery off, a forward gap reports a [`Miss`] and delivers
    /// past the hole. Misses go to the listeners declared through
    /// [`Self::sample_miss_listener`].
    pub fn declare_with_options<OnSample>(
        session: &Session<R, T, Unicast>,
        keyexpr: impl Into<String>,
        options: AdvancedSubscriberOptions,
        on_sample: OnSample,
    ) -> Result<Self, AdvancedSubscribeError>
    where
        R: 'static,
        T: TimeSource + Send + Sync + 'static,
        SessionLinkActions<R, T>: Send + Sync + 'static,
        Session<R, T, Unicast>: Send + 'static,
        OnSample: FnMut(Sample) + Send + 'static,
    {
        Self::declare_impl(
            session,
            keyexpr,
            on_sample,
            MissHandlers::default(),
            options,
        )
    }

    /// R2814 — [`Self::declare_with_options`] with ONE miss listener registered
    /// BEFORE the subscriber can detect anything, kept for the subscriber's
    /// life (the [`SampleMissListener::background`] form).
    ///
    /// # Why this exists beside the upstream-shaped pair
    ///
    /// `declare_with_options` issues its startup history GET inside the call,
    /// and those replies can complete — and flush their holes — before a
    /// listener declared afterwards is registered; in loopback they complete
    /// synchronously, so the window is not theoretical. Upstream has the same
    /// window and its callers live with it. Two kinds of wz host cannot: one
    /// that re-declares ONE logical subscriber on each connection it opens (the
    /// C ABIs' per-face replay, where the C program's listener already exists
    /// when the wz subscriber is made), and one whose reports are graded (the
    /// demo's `ADVANCED MISS` line, which the history legs read). Seeding the
    /// registry before the subscriber exists closes that window rather than
    /// narrowing it. Every other listener is declared on the handle, as
    /// upstream's are.
    pub fn declare_with_options_and_miss_listener<OnSample, OnMiss>(
        session: &Session<R, T, Unicast>,
        keyexpr: impl Into<String>,
        options: AdvancedSubscriberOptions,
        on_sample: OnSample,
        on_miss: OnMiss,
    ) -> Result<Self, AdvancedSubscribeError>
    where
        R: 'static,
        T: TimeSource + Send + Sync + 'static,
        SessionLinkActions<R, T>: Send + Sync + 'static,
        Session<R, T, Unicast>: Send + 'static,
        OnSample: FnMut(Sample) + Send + 'static,
        OnMiss: FnMut(Miss) + Send + 'static,
    {
        let mut miss_handlers = MissHandlers::default();
        miss_handlers.register(Box::new(on_miss));
        Self::declare_impl(session, keyexpr, on_sample, miss_handlers, options)
    }

    fn declare_impl<OnSample>(
        session: &Session<R, T, Unicast>,
        keyexpr: impl Into<String>,
        on_sample: OnSample,
        miss_handlers: MissHandlers,
        options: AdvancedSubscriberOptions,
    ) -> Result<Self, AdvancedSubscribeError>
    where
        R: 'static,
        T: TimeSource + Send + Sync + 'static,
        SessionLinkActions<R, T>: Send + Sync + 'static,
        Session<R, T, Unicast>: Send + 'static,
        OnSample: FnMut(Sample) + Send + 'static,
    {
        // R2550 — CHECK CONFIG FIRST, which is both upstream's order and the
        // only order that means anything:
        // `zenoh-ext/src/advanced_subscriber.rs` @ `bail!("max_samples must not be zero")`
        // sits in the block `AdvancedSubscriber::new` opens with, before a
        // single subscriber is declared. Refusing
        // after the base subscriber went out would leave a declaration on the
        // wire for a subscriber the caller never gets.
        //
        // The knob order is upstream's too — `max_samples` then `max_age` — so a
        // caller who zeroed BOTH is told about the same one either reference
        // would name.
        #[cfg(feature = "ext-pubsub-advanced-history")]
        if let Some(history) = options.history.as_ref() {
            if history.sample_depth == Some(0) {
                return Err(AdvancedSubscribeError::HistoryBoundZero {
                    knob: "max_samples",
                });
            }
            if history.max_age == Some(core::time::Duration::ZERO) {
                return Err(AdvancedSubscribeError::HistoryBoundZero { knob: "max_age" });
            }
        }
        // R311y91 (review M1) — recovery + history are INDEPENDENT (zenoh keeps
        // `.recovery()` / `.history()` separate): `retransmission` is driven by
        // `options.recovery`, `history_pending` by `options.history` — a
        // history-only subscriber (recovery None) is now representable.
        let recovery = options.recovery;
        let retransmission = recovery.is_some();
        // R311y96 (review-arbiter MED) — the GET destination and the sub origin are
        // now INDEPENDENT (zenoh keeps them on separate axes). `dest` = the
        // recovery/history GET locality; `sub_origin` = the live/heartbeat sub origin.
        let dest = options.get_locality;
        let sub_origin = options.allowed_origin;
        let periodic = options.periodic_queries_period();
        // R2621 — retention is configured through `RecoveryConfig` because that
        // is where upstream puts it, so a subscriber with no recovery config
        // runs no sweep: the same scope its `gc_task` has.
        let retention = recovery.map(|c| c.retention_period());
        // R3064 -- there is no off-runtime precondition here, and the one R311y90 put
        // here was false from R2366 on. The periodic task was a bare `tokio::spawn`,
        // which PANICS without a runtime, so a declare off one was refused with a
        // variant of its own; R2366 moved it onto the process's `Application`
        // runtime, as upstream spawns the same task (see the spawn below), and
        // nothing this declare does asks the calling thread for a runtime any more.
        // What survived was a refusal of a declaration that would have worked, and
        // on a C session that is the ordinary case: the in-process plane declares
        // from the C application thread, the refusal was swallowed by the
        // best-effort fan-out, and the subscriber was dead while the declare
        // reported success.
        let heartbeat = recovery.map(|c| c.heartbeat()).unwrap_or(false);
        // R311y89 (review C3) — the recovery + history GET timeout (zenoh's shared
        // builder `query_timeout`), threaded to every GET so the deadline sweep can
        // release a no-answerer query.
        let timeout_ms = recovery_query_timeout_ms(options.query_timeout);
        #[cfg(feature = "ext-pubsub-advanced-history")]
        let history = options.history;
        let base_keyexpr: String = keyexpr.into();

        let state = State::new(owned_samples(on_sample), miss_handlers)
            .ok_or(AdvancedSubscribeError::NoRoom)?
            .with_retransmission(retransmission);
        // The startup history get is one in flight from the start; the buffer's ceiling is
        // upstream's own derivation, field for field — see the machine's field doc.
        #[cfg(feature = "ext-pubsub-advanced-history")]
        let state = state.with_history(
            usize::from(history.is_some()),
            history
                .as_ref()
                .and_then(|h| h.sample_depth)
                .unwrap_or(usize::MAX),
        );
        // R311y592 — the in-flight GET registry every issuing site below shares,
        // and that the returned subscriber cancels through on drop.
        let pending = Arc::new(PendingGets::new());
        // One periodic job for each sequenced source (`PeriodicJobs::PerSource`, both upstreams'
        // shape): the machine hands each start and stop by the one outlet an engine's host stages
        // them through, here a callback that runs a task for each, over the body the declaration's
        // job runs too. The machine reaches its own lock weakly, so it is made in its place.
        let source_tasks = (periodic.is_some() && options.periodic_jobs == PeriodicJobs::PerSource)
            .then(|| Arc::new(SourceTasks::new()));
        let state = Arc::new_cyclic(|weak: &std::sync::Weak<StateLock>| {
            let state = match (periodic, source_tasks.as_ref()) {
                (Some(period), Some(tasks)) => {
                    let run = PeriodicRun::new(
                        session,
                        weak.clone(),
                        &pending,
                        &base_keyexpr,
                        dest,
                        timeout_ms,
                        period,
                    );
                    let tasks = Arc::clone(tasks);
                    state.with_source_jobs(Box::new(move |job| {
                        tasks.take(job, |job| run.spawn(job))
                    }))
                }
                _ => state,
            };
            StateLock::new(state)
        });
        let cb_state = Arc::clone(&state);
        let cb_clock = Arc::clone(session.clock());
        let cb_pending = Arc::clone(&pending);
        // R2817 — every callback and task below holds its session WEAKLY,
        // upstream's `conf.session.downgrade()` at each of them. They live in
        // the session's own registries, so a strong clone there is a cycle:
        // harmless while the handle's teardown unregisters them, a session
        // kept alive forever once `background` leaves them registered.
        let q_session = session.downgrade();
        let q_base = base_keyexpr.clone();
        // How the host names each entity on the wire (see [`DeclarationForms`]):
        // asked entity by entity, at the moment each is declared, in the order
        // they are declared.
        let forms = options.forms.clone();
        let subscriber_form = form_of(forms.as_ref(), |f| f.subscriber(&base_keyexpr));
        let subscriber = declare_subscription(
            session,
            &base_keyexpr,
            &subscriber_form,
            // R311y96 (review-arbiter MED) — the live subscription honors its OWN
            // origin knob (`options.allowed_origin`), independent of the GET
            // locality (zenoh's `conf.origin`, faithful; default `Any`).
            SubscribeOptions::default().with_allowed_origin(sub_origin),
            move |view: &SampleRef<'_>| {
                let request = lock_state(&cb_state).handle_live(view, cb_clock.now_monotonic_ms());
                // Issue the recovery GET OUTSIDE the state lock: Session::query
                // re-enters the session (the loopback fan drains the cache's
                // replies, which lock `cb_state` again). R311lh deferred-fire
                // makes this re-entrant call safe.
                // Upgraded only when there is a GET to issue; a `None` means
                // the session has gone and there is no one to ask.
                if let Some(request) = request {
                    if let Some(q_session) = q_session.upgrade() {
                        issue_recovery_query(
                            &q_session,
                            &cb_state,
                            &cb_pending,
                            &q_base,
                            request,
                            dest,
                            timeout_ms,
                        );
                    }
                }
            },
        )?;
        // R2815 — read off the plain subscription just declared; the detection
        // token below is named with the same pair. A host with ONE identity for
        // a subscriber it declares on every connection supplies it instead.
        let id = identity_of(session.zid(), &subscriber.entity, forms.as_ref());

        // R311y83 — the periodic recovery trigger: a task for each periodic job,
        // spawned on the process's `Application` runtime and aborted on drop,
        // each one period of its job at a time ([`run_period`]).
        // R2621 — the retention sweep. Same glue shape as the periodic tasks
        // below, and the same clamp: a sub-ms period would truncate to a
        // zero-delay spin.
        //
        // R2817 — both loops hold the state and the session WEAKLY and return
        // on the first tick either is gone; see [`AbortOnDropTask`].
        let retention_task = retention.map(|period| {
            let r_state = Arc::downgrade(&state);
            let clock = Arc::clone(session.clock());
            let period_ms = (period.as_millis() as u64).max(1);
            AbortOnDropTask::new(
                crate::runtime_pool::WzRuntime::Application.spawn(async move {
                    loop {
                        clock.sleep(period_ms).await;
                        let Some(r_state) = r_state.upgrade() else {
                            return;
                        };
                        lock_state(&r_state)
                            .reclaim_expired_sources(clock.now_monotonic_ms(), period);
                    }
                }),
            )
        });

        // The declaration's periodic job, one task over every source (wz's,
        // `PeriodicJobs::AtDeclare`), on the same runner and body as each source's.
        let periodic_task = match (periodic, options.periodic_jobs) {
            (Some(period), PeriodicJobs::AtDeclare) => Some(
                PeriodicRun::new(
                    session,
                    Arc::downgrade(&state),
                    &pending,
                    &base_keyexpr,
                    dest,
                    timeout_ms,
                    period,
                )
                .spawn(Job::Periodic),
            ),
            _ => None,
        };
        let source_jobs = source_tasks.map(|tasks| SourceJobs { tasks, armed: true });

        // R311y84 — the heartbeat subscriber: on each `<ke>/@adv/pub/**` beacon,
        // decode the publisher's last sn (`z_deserialize::<u32>`) and issue a
        // bounded `_sn=last+1..hb` recovery GET (zenoh advanced_subscriber.rs:
        // 1053-1145). Callback-driven (no task); the GET re-enters Session::query
        // OUTSIDE the state lock, the sample-driven re-entrancy discipline.
        //
        // Declared whatever the base: `@adv` after a `**`-tailed base is a key like any
        // other, and the history GET for the same base sends its twin.
        //
        // ⚠ DEFINED HERE AND RUN LATER, after the history query and the
        // late-publisher subscription. zenoh-pico declares the heartbeat
        // subscription after both (`vendor/zenoh-pico/src/api/advanced_subscriber.c` @
        // `// Heartbeat subscriber`), and a host that declares keys shows the
        // order on the wire. Nothing here depends on it: a beacon waits a whole
        // period, and the GET in flight is gated by its own pending state.
        let declare_heartbeat =
            || -> Result<Option<Held<Subscriber<R>>>, AdvancedSubscribeError> {
                Ok(if heartbeat {
                    let hb_state = Arc::clone(&state);
                    let hb_clock = Arc::clone(session.clock());
                    let hb_pending = Arc::clone(&pending);
                    let hb_session = session.downgrade();
                    let hb_base = base_keyexpr.clone();
                    let hb_keyexpr = crate::advanced_ke::publisher_detection_ke(&base_keyexpr);
                    let hb_form = form_of(forms.as_ref(), |f| f.heartbeat(&hb_keyexpr));
                    Some(declare_subscription(
                        session,
                        &hb_keyexpr,
                        &hb_form,
                        // R311y96 — the heartbeat sub shares the live sub's origin knob.
                        SubscribeOptions::default().with_allowed_origin(sub_origin),
                        move |hb_view: &SampleRef<'_>| {
                            if hb_view.kind != SampleKind::Put {
                                return;
                            }
                            // R2552 — SEQUENCED ONLY, and here that is INHERENT rather
                            // than deferred: a heartbeat's payload IS a sequence number
                            // (`z_deserialize::<u32>` below) and a timestamped
                            // publisher has none to send, so a `uhlc` token on this
                            // path would be a beacon with nothing to beacon.
                            let Some(AdvPublisherSource::Sequenced { zid, eid }) =
                                parse_heartbeat_source(AdvancedContract::Zenoh, hb_view.keyexpr)
                            else {
                                return;
                            };
                            let Ok(hb_sn) = z_deserialize::<u32>(hb_view.payload) else {
                                return;
                            };
                            let request = lock_state(&hb_state).handle_heartbeat(
                                &zid,
                                eid,
                                hb_sn,
                                hb_clock.now_monotonic_ms(),
                            );
                            if let Some(request) = request {
                                if let Some(hb_session) = hb_session.upgrade() {
                                    issue_recovery_query(
                                        &hb_session,
                                        &hb_state,
                                        &hb_pending,
                                        &hb_base,
                                        request,
                                        dest,
                                        timeout_ms,
                                    );
                                }
                            }
                        },
                    )?)
                } else {
                    None
                })
            };

        // R311y86 — the startup history GET: fire it AFTER the live subscriber is
        // declared (so a live sample arriving during the GET is gated by
        // `history_pending` + buffered) to recover the publishers' cached history.
        // In loopback it completes synchronously here (the cache answers + the
        // terminal Final flushes the buffered history oldest-first).
        #[cfg(feature = "ext-pubsub-advanced-history")]
        if let Some(history) = history {
            issue_history_query(
                session,
                &state,
                &pending,
                &base_keyexpr,
                history.sample_depth,
                history.max_age,
                dest,
                timeout_ms,
            );
        }

        // R311y100 — the late-publisher LIVELINESS subscriber: a publisher whose
        // `@adv` token appears on `<ke>/@adv/pub/**` (a `Put`) triggers a
        // per-publisher history GET. R311y101 (review MED) — declared
        // `history(true)` (matching zenoh advanced_subscriber.rs:1034), NOT
        // future-only: the startup history GET above is a point-in-time snapshot
        // fired just before this declare, so a publisher present at declare whose
        // cache filled in that window would otherwise be missed; `history(true)`
        // sets the CURRENT bit on the outbound interest so the answerer replays
        // its current tokens, INTENDING to re-trigger that publisher's GET.
        // A replay GET is dedup/reorder-idempotent. The
        // closure is thin glue over [`on_late_publisher_detected`]. `HistoryConfig`
        // is `Copy`, so `history` is readable after the `if let`.
        #[cfg(feature = "ext-pubsub-advanced-history")]
        let liveliness_sub: Option<Held<crate::session::LivelinessSubscriber<R, T>>> =
            if history.is_some_and(|h| h.detect_late_publishers) {
                let lp_state = Arc::clone(&state);
                let lp_pending = Arc::clone(&pending);
                let lp_session = session.downgrade();
                let lp_base = base_keyexpr.clone();
                let lp_keyexpr = crate::advanced_ke::publisher_detection_ke(&base_keyexpr);
                let (lp_depth, lp_age) = history
                    .map(|h| (h.sample_depth, h.max_age))
                    .unwrap_or((None, None));
                let lp_form = form_of(forms.as_ref(), |f| f.late_publishers(&lp_keyexpr));
                let sub = declare_late_publisher_subscription(
                    session,
                    &lp_keyexpr,
                    &lp_form,
                    LivelinessSubscriberOptions::new().with_history(true),
                    move |sample: LivelinessSample<'_>| {
                        let Some(lp_session) = lp_session.upgrade() else {
                            return;
                        };
                        on_late_publisher_detected(
                            &lp_session,
                            &lp_state,
                            &lp_pending,
                            &lp_base,
                            sample.kind,
                            sample.keyexpr,
                            lp_depth,
                            lp_age,
                            dest,
                            timeout_ms,
                        );
                    },
                )?;
                Some(sub)
            } else {
                None
            };

        // The heartbeat subscription, in the place pico declares it (see
        // `declare_heartbeat`'s definition).
        let heartbeat_sub = declare_heartbeat()?;

        // R311y592 — the teardown that stops the subscriber ANSWERING.
        let recovery_cancel = Some(RecoveryCancel {
            pending: Arc::clone(&pending),
            session: session.clone(),
            armed: true,
        });

        // R311y826 — the `@adv/sub` detection token. Declared LAST, after the
        // live subscription and every recovery channel, so a subscriber only
        // advertises itself once it is actually able to receive: a token that
        // outraces its own subscription tells an observer something untrue for
        // the width of the gap.
        let detection_token = declare_detection_token(session, &base_keyexpr, &options, id)?;

        Ok(Self {
            _subscriber: subscriber,
            session: session.clone(),
            id,
            statesref: state,
            _periodic: periodic_task,
            _source_jobs: source_jobs,
            #[cfg(feature = "ext-pubsub-advanced-recovery")]
            _retention: retention_task,
            _recovery_cancel: recovery_cancel,
            _heartbeat_sub: heartbeat_sub,
            #[cfg(feature = "ext-pubsub-advanced-history")]
            _liveliness_sub: liveliness_sub,
            _detection_token: detection_token,
            forms,
        })
    }
}

/// R311y826 — declare the `@adv/sub` detection token when the caller asked for
/// it, else `None`.
///
/// Split out of `declare_with_options` so the KE construction and the
/// opt-in test have one home rather than being inlined into an already long
/// constructor.
///
/// R2819 — in every build: both builds' `declare_with_options` call it.
fn declare_detection_token<R, T>(
    session: &Session<R, T, Unicast>,
    keyexpr: &str,
    options: &AdvancedSubscriberOptions,
    id: EntityGlobalId,
) -> Result<Option<Held<crate::session::LivelinessToken<R, T>>>, AdvancedSubscribeError>
where
    R: SessionRuntime + 'static,
    T: TimeSource + 'static,
    SessionLinkActions<R, T>: Send + Sync + 'static,
{
    let Some(detection) = options.subscriber_detection.as_ref() else {
        return Ok(None);
    };

    // R2815 — named with the subscriber's OWN identity, which is what upstream
    // reads here: `zenoh-ext/src/advanced_subscriber.rs` @ `/ &subscriber.id().zid().into_keyexpr()`.
    // Until R2815 the zid was one the CALLER supplied on `SubscriberDetection`
    // and the eid was minted from `alloc_next_entity_id`, so the token named a
    // pair that matched no other id of the same subscriber — and could name a
    // zid that was not this session's at all.
    let ke = crate::advanced_ke::subscriber_adv_ke(
        keyexpr,
        &zid_to_zenoh_hex(id.zid()),
        id.eid(),
        detection.metadata.as_deref(),
    );
    // The host names the token's key where it declares keys; asked only now,
    // because this is the moment the token is declared.
    let form = form_of(options.forms.as_ref(), |f| f.token(&ke));
    let token_options = crate::session::LivelinessOptions::default()
        .with_retraction_naming_the_key(form.names_key_on_retraction());
    let token = if form.is_literal() {
        session.declare_token(ke, token_options)?
    } else {
        session.declare_token_aliased(form.mapping_id(), form.suffix(), token_options)?
    };
    Ok(Some(Held::new(token, &form)))
}

/// Declare the late-publisher liveliness subscription on `keyexpr` in `form`,
/// held together with what names it.
#[cfg(feature = "ext-pubsub-advanced-history")]
fn declare_late_publisher_subscription<R, T>(
    session: &Session<R, T, Unicast>,
    keyexpr: &str,
    form: &EntityForm,
    options: LivelinessSubscriberOptions,
    sink: impl FnMut(LivelinessSample<'_>) + Send + 'static,
) -> Result<Held<crate::session::LivelinessSubscriber<R, T>>, AdvancedSubscribeError>
where
    R: SessionRuntime,
    T: TimeSource + 'static,
    SessionLinkActions<R, T>: Send + Sync + 'static,
{
    let subscription = if form.is_literal() {
        session.declare_liveliness_subscriber(keyexpr.to_owned(), options, sink)?
    } else {
        session.declare_liveliness_subscriber_aliased(
            form.mapping_id(),
            form.suffix(),
            options,
            sink,
        )?
    };
    Ok(Held::new(subscription, form))
}
