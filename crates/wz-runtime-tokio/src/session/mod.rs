// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! R228 — application-level [`Session`] bundle.
//!
//! [`Session`] owns the outbound action handle ([`SessionLinkActions`])
//! and a shared reference to the inbound observer
//! ([`ApplicationLayerObserver`]) so a single [`Session::publish`] call
//! routes through both the wire-side codec and the in-process
//! subscriber loopback. Mirrors zenoh-pico's `_z_session_t`, which
//! similarly owns both the transport handle and the local subscription
//! table (`vendor/zenoh-pico/include/zenoh-pico/net/session.h` 172,
//! `vendor/zenoh-pico/src/net/primitives.c::_z_write` 170-205 fans the
//! outbound publish across `allows_remote()` / `allows_local()` from a
//! single entry point).
//!
//! ## Scope (R228 minimum-viable)
//!
//! * [`Session::publish`] handles literal-keyexpr Put + Del. Aliased
//!   (`mapping_id != 0`) publish is an R229 carry — the symmetric
//!   counterpart to [`crate::session_glue::SessionLinkActions::send_push_aliased`]
//!   will land as `publish_aliased` once a use case surfaces.
//! * [`PublishOptions`] carries the three load-bearing knobs
//!   (`allowed_destination`, `reliability`, `kind`) plus the five
//!   [`crate::sample::Sample`] body-metadata fields (`qos`,
//!   `attachment`, `timestamp`, `encoding`, `source_info`), which
//!   since landed (R232/R233) and ARE preserved on the wire:
//!   `Session::publish` routes a metadata-bearing publish through
//!   `build_push_literal_with_meta` + the `send_network_message_qos`
//!   seam (NOT the metadata-agnostic `send_push_literal`), so the wire
//!   branch matches the loopback branch — each field foreign-proven
//!   wz->pico (encoding R311y207 .. source_info y243).
//! * `Session` is a NEW public surface introduced in parallel with
//!   the legacy direct-`SessionLinkActions` + direct-`ApplicationLayerObserver`
//!   pattern that `wz-ap-demo` and the integration suite still use.
//!   R230+ carry: migrate `wz-ap-demo` to `Session` and route every
//!   subscriber registration through `Session::observer().lock()`
//!   instead of directly on `observer.subscribers`.
//!
//! ## Locking discipline
//!
//! The observer is wrapped in the per-runtime synchronous `Mutex`
//! alias exposed by [`crate::sync`] (R311y option (a) per-runtime
//! type alias; R311ar trait shape mechanical land). On the AP profile
//! this resolves to [`std::sync::Mutex`]; the future MCU profiles
//! (`wz-runtime-coop` / `wz-runtime-embassy`) will rebind the alias
//! to a profile-native synchronous lock with the same
//! exclusive-access semantic (e.g. `critical_section::Mutex<T>` on
//! single-core MCU, `embassy_sync::Mutex<RawMutex, T>` on
//! multi-priority embassy executors). The choice of a *synchronous*
//! lock (over [`tokio::sync::Mutex`] or its embassy async-mutex
//! equivalents) reflects the loopback branch's contract: subscriber
//! callbacks run synchronously — exactly the semantic of a locally-
//! published Sample under zenoh-pico's
//! `_z_session_deliver_push_locally`
//! (`vendor/zenoh-pico/src/session/loopback.c` 70-100) which fires
//! the subscription callbacks in-line under the session lock. A
//! `tokio::sync::Mutex` would force `publish` to be `async`, which
//! would in turn force callers to be `async`, propagating a
//! coloring change for no measurable benefit — the lock window is
//! the time it takes to walk the subscriber table once. R311as
//! migration replaces the previous direct `std::sync::Mutex` import
//! with the alias so the eventual `Session<R: Runtime, T:
//! TimeSource>` reparam (R311at+) lifts to `Arc<R::Mutex<...>>`
//! mechanically; the underlying type on the AP profile is unchanged.
//!
//! ## A callback runs with no lock held, and a reply is written where it is made
//!
//! A dispatch of what the link carried runs under the declaration order
//! (`SessionInner::declaration_order`) and, inside it, the observer. Under the observer it
//! decides and sends nothing:
//!
//! - a queryable that matches is not called there. Its sink pins what its call needs and queues
//!   one job on the session's queue: a copy of the query, a clone of the cell that holds the
//!   handler, the route its replies leave by and, for this session's own query, a hold that keeps
//!   the query's Final behind the job. A reply made under the observer has no route: the dispatch
//!   lends `NoReplyUnderLock`, which refuses it.
//! - a peer's Interest is answered into the declaration order's `OwedReplies`, and so is what the
//!   subscription table owes the peer since it last looked.
//!
//! With the observer let go, the declarations owed are sent, still under the declaration order,
//! so one decided before a retraction leaves before it. Then the queued jobs run with no lock of
//! the session held: each handler is called and writes each reply to its route as it makes it
//! (`ReplyPass`). A send that waits for room on a full link stops no thread that needs the
//! observer, so a subscribe, a publish or the drive thread go on meanwhile.
//!
//! An undeclaration kills the handler's cell: a job queued before it runs nothing, and the
//! query's Final, held by the session's Finals and the job's hold, still leaves when the job ends.
//!
//! Upstream zenoh takes the same order: `Session::handle_query` clones each matching queryable's
//! callback under the state lock (`zenoh/src/api/session.rs` @
//! `.map(|(id, qable)| (*id, qable.callback.clone()))`), lets the lock go (`drop(state);`, the
//! next statement) and only then calls them (`for (eid, cb) in queryables {`), each reply
//! leaving as it is made and the Final when the last clone of the query drops.
//!
//! ## Wire / loopback symmetry today (R228) vs zenoh-pico
//!
//! zenoh-pico's `_z_write` constructs the same [`crate::sample::Sample`]-
//! shaped record once and routes both branches off the same record.
//! wz at R228 constructs the wire-side `Push` via the legacy
//! `send_push_literal` / `send_push_del_literal` builders AND
//! constructs the loopback-side `Sample` via the `new_put` / `new_del`
//! builder — two separate constructions. R229+ candidate: unify the
//! construction so both branches read the same source struct (an
//! intermediate `PublishRecord` that the wire side encodes and the
//! loopback side projects to `Sample`).

use std::sync::Arc;
// R311as — Session<observer> migrates from direct `std::sync::Mutex`
// to the per-runtime synchronous lock alias exposed by
// [`crate::sync::Mutex`] (R311y option (a) per-runtime type alias;
// R311ar trait shape lock). The alias resolves to
// `std::sync::Mutex<T>` on the AP profile (no behavioural change);
// the future MCU profiles re-bind the same name to a profile-native
// synchronous lock so the eventual `Session<R: Runtime, T:
// TimeSource>` reparam (R311at+) lifts to `Arc<R::Mutex<...>>`
// mechanically. Closes the §5.P "Session-last" gate raised at R311x.
// R311da — after Session::new lifted to impl<R, T> Session<R, T>
// (the observer parameter now reads `Arc<<R as Runtime>::Mutex<...>>`,
// no longer the crate-level `Mutex<...>` alias), production-side code
// in session.rs stops referring to the `Mutex` alias name. Tests still
// use it (`Arc::new(crate::sync::PlainMutex::new(ApplicationLayerObserver::new()))`),
// so the import is cfg(test)-gated to keep test compilation working
// without producing an unused-import lint on the lib build.
#[cfg(test)]
use crate::sync::Mutex;

// R311y252 — the loopback fan no longer references `wz_codecs::query::Query`
// bare: `build_loopback_query` now reuses the wire SSOT
// `build_request_query_with_meta` and lifts the inner Query body out of the
// resulting `wz_codecs::request::RequestOwnedVariant::CodecZenohQuery`, so the
// former `use wz_codecs::query::Query;` (its sole consumer) is gone. The
// `declare_queryable` callback signature already used the fully-qualified path.

/// R311y94 (review V2) — build the loopback Query so a `SessionLocal`
/// queryable's handler observes the same Query-body surface the wire path
/// delivers. Before R311y94 the loopback fan built an empty `Query`, so a
/// queryable's `answer_from_ring` never filtered on loopback (`_max`
/// over-returned; `_sn` only "worked" because the advanced subscriber's reorder
/// buffer masked the cache's over-return).
///
/// R311y252 — extended from selector-parameters-only to the FULL
/// queryable-observable Query body. It now reuses the wire SSOT
/// ([`build_request_query_with_meta`](wz_session_core::request_build)) and lifts
/// out the inner Query body, so `parameters` (Q_P) AND the value (ext 0x03) /
/// source_info (ext 0x01) / attachment (ext 0x05) ext chain — assembled once, in
/// zenoh-pico body order with the Q_Z + Z-continuation bits — reach the loopback
/// queryable exactly as they reach a wire queryable. `fire_matching_queryables`
/// then extracts all four (`extract_query_value`, `extract_query_source_info`,
/// `extract_query_attachment`, and `query.parameters`) identically for both
/// origins; each slot's threading is gated on the same feature its receive-side
/// extractor is (`query-value` / `query-source-info` / `query-attachment` /
/// `query-selector-parameters`), so the loopback surface stays symmetric with
/// the wire surface across every feature subset — no ext-chain assembly is
/// duplicated here.
///
/// Only the queryable-observable Query-BODY slots are carried: `target` /
/// `consolidation` / `timeout_ms` stay out of the loopback meta, so the trimmed
/// meta also emits no discarded Request-level ext chain. Per slot, R311y321 —
/// the pre-y321 rationale was one sentence and two thirds of it were wrong:
///
/// - `consolidation` — CORRECTLY absent, but NOT because "the single-source
///   loopback cannot produce duplicate replies": it can, and that is the whole
///   point of a `History::All` storage answering one keyexpr with N versions.
///   It is absent because consolidation is a REQUESTER-side concern that the
///   queryable never reads — it is applied by the `ConsolidatingSink` wrapping
///   the pending's sink, which serves the loopback origin exactly as it serves
///   the wire.
/// - `timeout_ms` — correctly absent: the deadline is armed on the pending
///   entry from the option directly, never through this body.
/// - `target` — correctly absent FROM THE BODY, but its selection axis is now
///   honoured on the call. zenoh's `handle_query` applies
///   `(queryable.complete || target != AllComplete)` on its LOCAL path too, so
///   the axis is real on one host; the old code dropped it entirely and an
///   `AllComplete` loopback query fired incomplete queryables. Resolved: the
///   GET's `target` rides the `local_query(.., target, ..)` argument (a
///   Request-level slot, not a Query-body slot), so the loopback applies the
///   same completeness filter as the wire `dispatch_request`. The
///   `query-target` PARTIAL residual is closed.
///
/// The `rid = 0` / literal-id 0 envelope `build_request_query_with_meta` wraps
/// the body in is discarded: the loopback rid + resolved keyexpr ride the
/// `local_query()` call arguments, not the Query body. A part the codec refuses
/// (a source info that names no zid) is answered as the value, and the query is
/// refused whole before anything is sent, as a refused wire emit is.
///
/// ## Panic contract (R311y252 — a deliberate wire/loopback unification)
///
/// Reusing the wire builder also adopts its caller-error asserts, of which
/// exactly one is reachable from the trimmed meta: `RequestQueryBuilder::
/// parameters` panics on a selector longer than
/// [`REQUEST_QUERY_PARAMETERS_MAX_LEN`](wz_session_core::request_build::REQUEST_QUERY_PARAMETERS_MAX_LEN)
/// (256). A `Locality::Any` / `Remote` query ALREADY hits that assert today (its
/// wire branch calls the same builder), so only the `SessionLocal`-only path
/// changes: it used to accept an over-256-byte selector silently (the old
/// `SceBytes<256>` copy is unbounded under `alloc`, `N` advisory) and now panics
/// like every other locality. That is the intended outcome — a selector that
/// exceeds the wire bound could never have reached a real wire queryable, so
/// letting it through on loopback alone was a latent wire/loopback divergence.
/// The other builder asserts are unreachable here: `query_attachment`'s
/// empty-slice panic is guarded by `build_request_query_with_meta`'s
/// `!attachment.is_empty()` check, `request_timeout_ms`'s zero panic cannot fire
/// because the trimmed meta pins `timeout_ms` to its `0` default, and
/// `query_value` asserts nothing.
#[cfg(all(feature = "query-get", feature = "query-queryable"))]
fn build_loopback_query(
    opts: &QueryOptions,
) -> Result<wz_session_core::wire::parts::QueryOwned, sce_forge_runtime::codec::CodecError> {
    // The assembly is session-core's (`QueryOptions::loopback_query`), shared with the other
    // engines' loopback legs; this engine's own part is the leg that delivers it.
    opts.loopback_query()
}
// R311s — `TimeSource` is the generic-parameter bound on the
// type-ungated `Session::query` + `Querier::get` + `QuerierAliased::get`
// surfaces; the import stays unconditional alongside those methods.
use wz_runtime_core::Runtime;
use wz_runtime_core::TimeSource;
// Stage 2b — `Session<R, T>` (and every handle that wraps it) holds an
// `Arc<SessionLinkActions<R, T>>`, which now bounds `R: SessionRuntime`
// (the runtime-tier owner of `R::LinkSink`). `SessionRuntime: Runtime`,
// so the `<R as Runtime>::Mutex<...>` field types still resolve.
use wz_session_core::link::SessionRuntime;
use wz_session_core::registry_error::RegisterError;

use crate::runtime_impl::TokioRuntime;
// R311cw — `TokioTime` is the AP-profile default binding for the
// new `T: TimeSource` 2nd type parameter on `Session<R, T>` and on
// the `Querier<R, T>` / `QuerierAliased<R, T>` helper cascade. The
// `TokioSession` / `TokioQuerier{,Aliased}` type aliases name it
// explicitly so the default-param shape is documented at the alias
// site rather than relying on the struct definition's default.
use crate::runtime_impl::TokioTime;

// R311q — `LivelinessSample` is type-ungated because the unconditional
// `Session::declare_liveliness_subscriber{_aliased}` Result-form
// signatures bind it as the callback parameter type. R311gb-3d — the
// `BoxedLivelinessSampleSink` seam adapter is only referenced inside the
// cfg-gated body of those methods (it wraps the `impl FnMut(LivelinessSample)`
// closure before the registry `register` call), so it follows the body
// gate; the split prevents an `unused import` lint on the feature-OFF build. Those bodies, and
// the `liveliness` submodule that holds the deferred sink, are `transport-unicast`'s: a
// multicast-only build with the subscriber plane on reads it nowhere.
#[cfg(all(feature = "liveliness-subscriber", feature = "transport-unicast"))]
use crate::declare::BoxedLivelinessSampleSink;
// R311mn (B2) — `LivelinessSample` is the callback parameter type of the
// `transport-unicast`-gated `declare_liveliness_subscriber{_aliased}`
// methods (and is re-exported into the gated `liveliness` submodule); gate
// the import so a multicast-only build does not flag it unused.
#[cfg(feature = "transport-unicast")]
use crate::declare::LivelinessSample;
// R311o — `OutboundKeyexprError` is wrapped by
// `LivelinessAliasError::InvalidKeyexpr` which is itself unconditional
// after the R311o type-ungating cascade; the import must therefore be
// unconditional too.
// R311mn (B2) — `LivelinessAliasError` lives in the `transport-unicast`-
// gated `liveliness` submodule, the sole consumer of this import, so it now
// follows the same gate.
#[cfg(feature = "transport-unicast")]
use crate::keyexpr_canon::OutboundKeyexprError;
use crate::locality::Locality;
use crate::observer::ApplicationLayerObserver;
use crate::pubsub::SubscriptionId;
// R311gb-2b — the subscriber registry now delivers `&SampleRef<'_>`
// (the sink seam accessor contract) rather than the owned `&Sample`.
use crate::sink::SampleRef;
// R311mn (B2) — `QueryableId` names a queryable-plane id used only by the
// `transport-unicast`-gated `queryable` submodule (via `use super::*`) and
// the gated query loopback; gate it so the multicast-only build does not see
// an unused import.
#[cfg(feature = "transport-unicast")]
use crate::query::QueryableId;
// The queryable callback is handed the query as a record (`QueryRef`)
// and answers through `ReplyOut`. Both are unconditional so the
// type-ungated `Session::declare_queryable{_aliased}` Result-form
// signatures compile in any consumer-feature subset; the reply
// accumulator `QueryResponder` impls `ReplyOut` directly.
// The record and the `ReplyOut` seam are named only by
// the `transport-unicast`-gated `declare_queryable{_aliased}` signatures
// (and the gated `queryable` submodule via `use super::*`); gate so the
// multicast-only build is unused-import clean.
#[cfg(feature = "transport-unicast")]
use crate::query_sink::{QueryRef, ReplyOut};
// R311s — `crate::reply` is type-ungated; `ReplyHandle` is the inner
// success value of [`Session::query`]'s `Result<ReplyHandle, ...>` and is
// used unconditionally. R311gb-3c — the z_get `on_reply` callback now
// is handed the reply's record (`&ReplyRef<'_>`,
// also unconditional — the signatures are type-ungated), not the owned
// `&InboundReply`. `InboundReply` is now named only on the
// `query-queryable` loopback path (the `QueryReply -> InboundReply`
// projection fed into `deliver_local_reply`) + its tests, so the import
// follows that gate; a `query-queryable`-OFF subset (e.g. handshake-only)
// would otherwise see it unused. R311lg — the deferred reply staging
// sink copies each inbound reply into the owned `InboundReply` form, so
// the import widens to plain `query-get` (the staging sink exists on
// every getter build, queryable plane or not). R311lk — the
// liveliness-get plane installs the same staging sink (it does NOT imply
// `query-get`), so the import follows the `deferred_reply_sink` gate:
// `any(query-get, liveliness-get)`.
#[cfg(all(
    feature = "transport-unicast",
    any(feature = "query-get", feature = "liveliness-get")
))]
use crate::reply::InboundReply;
// R311mn (B2) — `ReplyHandle` is the success value of the
// `transport-unicast`-gated `query{,_aliased,_aliased_auto}` methods (and is
// re-exported into the gated `querier` submodule); `ReplyRef` is the z_get
// reply seam those same gated methods + `liveliness_get` consume. Both are
// unused in a multicast-only build, so they follow `transport-unicast`.
#[cfg(feature = "transport-unicast")]
use crate::reply::ReplyHandle;
#[cfg(feature = "transport-unicast")]
use crate::reply_sink::ReplyRef;
// R311nb (Level B, B5b-2b tail) — import each `Sample` metadata-hint enum to
// exactly where it has a consumer so every feature subset stays unused-import
// clean after the publish convergence:
//   * `SampleKind` — the Put/Del discriminator the now-AGNOSTIC
//     `Session::publish` remote leg matches (codec-push) and the
//     `transport-unicast` `Publisher` / `publish_aliased` set (via `super::*`);
//     gated on either so a multicast-only + codec-push build still sees it.
//   * `EncodingHint` / `SourceInfo` — named by the owned query event a
//     `queryable` keeps (consumed via `super::*`); the tests import their own.
//   * `Reliability` / `TimestampHint` / `QosLevel` — named only by the
//     `cfg(test)` module now (their former lib consumer `PublishOptions` moved
//     to `publish_common`, which carries its own imports). `Reliability` rides
//     the always-compiled option tests; `TimestampHint` / `QosLevel` ride only
//     the feature-gated `with_timestamp` / `with_qos` loopback tests, so each
//     ANDs in the populator's own feature gate to stay subset-clean.
#[cfg(all(test, feature = "pubsub-qos"))]
use crate::sample::QosLevel;
#[cfg(test)]
use crate::sample::Reliability;
#[cfg(any(feature = "transport-unicast", feature = "codec-push"))]
use crate::sample::SampleKind;
#[cfg(all(test, feature = "pubsub-timestamp"))]
use crate::sample::TimestampHint;
// The owned query event a queryable keeps (`queryable.rs`). A test that names these imports them
// itself: their gates are not this one, and a test build without `query-queryable` lost them here.
#[cfg(all(feature = "transport-unicast", feature = "query-queryable"))]
use crate::sample::{EncodingHint, SourceInfo};
// R311gb-2b / R311nb — `declare_subscriber` takes `impl FnMut(&SampleRef<'_>)`
// and the `pubsub-allow-loop` loopback assembly
// (`build_loopback_sample`) moved to `publish_common` (importing `Sample`
// itself), so the only remaining mod.rs consumer of the owned `Sample` type
// is the `cfg(test)` module (via `super::*`); `subscriber.rs` names it by the
// full `crate::sample::Sample` path. Gate the import to `test` to keep every
// non-test lib build unused-import clean.
#[cfg(test)]
use crate::sample::Sample;
// R311mn (B2) — every `session_glue` import gains a `transport-unicast`
// conjunct: `session_glue` is `#[cfg(feature = "transport-unicast")]`, so
// in a multicast-only build the module (and these types) do not exist.
// The consumers (the gated unicast `Session` methods + the gated
// submodules) all carry the same `transport-unicast` gate, so ANDing it in
// here is a no-op in a unicast-on build and elides a dangling import in a
// multicast-only build.
// R311pb — `SendDeclareError` is named by THREE error projectors, each with its
// own feature gate: `map_decl_err` (liveliness-token, declare_token{,_aliased}),
// `map_subscribe_err` (declare-subscriber, announce_subscriber), and
// `map_queryable_err` (declare-queryable AND query-queryable, since
// announce_queryable is query-queryable-gated). The import gate is the EXACT
// union of those three so the type is in scope iff at least one projector
// compiles — no missing-import (a `declare-subscriber`/`declare-queryable` build
// with liveliness-token OFF previously failed E0425, the R311ou/ow latent gate
// bug this round fixes) and no unused-import (a `declare-queryable` build with
// query-queryable OFF must NOT pull it in, since `announce_queryable` is absent).
#[cfg(all(
    feature = "transport-unicast",
    any(
        feature = "liveliness-token",
        feature = "declare-subscriber",
        all(feature = "query-queryable", feature = "declare-queryable")
    )
))]
use crate::session_glue::SendDeclareError;
#[cfg(feature = "transport-unicast")]
use crate::session_glue::SendWireError;
#[cfg(feature = "transport-unicast")]
use crate::session_glue::SessionLinkActions;
/// The buffer a query's value is (R3048): the remote leg carries its descriptor in
/// place of the bytes, when the session negotiated SHM, and the local leg hands a
/// queryable the chunk (R3061). Without `transport-shm` there is no such buffer and the option is
/// always `None`, which is why the type is uninhabited there and not absent: the
/// ordinary query takes the same parameter in every build. Its two users are in the
/// unicast `impl`, so a multicast-only build has no use for it and the alias is
/// gated with them.
///
/// The buffer is the engine-neutral handle (`ShmSendHandle`), the one a publication and a
/// router node's query take as well, so that a chunk any owner of a segment holds can be a
/// query's value and not only one this crate's provider allocated.
#[cfg(all(feature = "transport-unicast", feature = "transport-shm"))]
type ShmValueRef<'a> = &'a wz_session_core::extshm::ShmSendHandle;
#[cfg(all(feature = "transport-unicast", not(feature = "transport-shm")))]
type ShmValueRef<'a> = &'a core::convert::Infallible;
thread_local! {
    /// How many drains of a session's deferred fires this thread is inside of: the jobs of a
    /// drain run on the thread that drains, so a nonzero depth says a callback may be running.
    static DRAIN_DEPTH: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// A thread's stay inside a drain of the deferred fires, counted in [`DRAIN_DEPTH`].
struct Draining;

impl Draining {
    fn enter() -> Self {
        DRAIN_DEPTH.with(|depth| depth.set(depth.get() + 1));
        Draining
    }

    /// Whether this thread is inside a drain, and so may be running a callback.
    fn active() -> bool {
        DRAIN_DEPTH.with(|depth| depth.get() > 0)
    }
}

impl Drop for Draining {
    fn drop(&mut self) {
        DRAIN_DEPTH.with(|depth| depth.set(depth.get() - 1));
    }
}

/// The staging of one registration a thread makes through a session over an application half the
/// faces of a node share ([`Session::registration_staging`]): while it is open, what this thread
/// stages on the half's queue is the registration's, and finishing it runs exactly that, on this
/// thread, and none of the fires a face's drive staged beside it, which that face's drain runs.
/// Dropped unfinished, on a registration's early return, it runs what was staged all the same;
/// while the thread unwinds it only closes.
#[must_use = "a registration's fires run when its staging is finished or dropped"]
pub struct RegistrationStaging<R: wz_runtime_core::Runtime> {
    own: Option<OwnStaging<R>>,
}

/// An open staging and the queue its jobs are kept on.
struct OwnStaging<R: wz_runtime_core::Runtime> {
    fires: wz_session_core::deferred_fire::DeferredFireQueue<R>,
    origin: wz_session_core::deferred_fire::Origin,
    previous: Option<wz_session_core::deferred_fire::Origin>,
}

impl<R: wz_runtime_core::Runtime> OwnStaging<R> {
    /// Close the staging and run what it staged: how many ran. Closed first, so what the
    /// callbacks stage is left to the drains it would have gone to without the registration.
    fn run(self) -> usize {
        crate::observer::close_staging(self.previous);
        let _draining = Draining::enter();
        self.fires.drain_origin(self.origin)
    }
}

impl<R: wz_runtime_core::Runtime> RegistrationStaging<R> {
    /// The staging of a registration whose fires are staged on `fires`, a shared half's queue.
    fn open(fires: &wz_session_core::deferred_fire::DeferredFireQueue<R>) -> Self {
        let (origin, previous) = crate::observer::open_staging();
        Self {
            own: Some(OwnStaging {
                fires: fires.clone(),
                origin,
                previous,
            }),
        }
    }

    /// Close the staging and run what the registration staged: how many ran.
    fn finish(mut self) -> usize {
        self.own.take().map_or(0, OwnStaging::run)
    }
}

impl<R: wz_runtime_core::Runtime> Drop for RegistrationStaging<R> {
    fn drop(&mut self) {
        if let Some(own) = self.own.take() {
            if std::thread::panicking() {
                crate::observer::close_staging(own.previous);
            } else {
                own.run();
            }
        }
    }
}

/// How one query's selector is spelled, on the wire and for the legs that stay in
/// this process: the `(mapping_id, suffix)` pair the wire carries (`0` and the whole
/// literal when nothing was declared), and the LITERAL expression the loopback leg and
/// the reply filter read, which is the same expression either way. A build without
/// `query-get` never reads the fields, which is why they are allowed to be unread
/// there.
#[cfg(feature = "transport-unicast")]
#[cfg_attr(not(feature = "query-get"), allow(dead_code))]
#[derive(Clone, Copy)]
struct QuerySelector<'a> {
    mapping_id: wz_session_core::wire_id::ExprId,
    suffix: Option<&'a str>,
    loopback_keyexpr: &'a str,
}
#[cfg(feature = "transport-unicast")]
impl<'a> QuerySelector<'a> {
    /// A selector nothing was declared for: the wire carries the literal itself.
    fn literal(keyexpr: &'a str) -> Self {
        Self {
            mapping_id: 0,
            suffix: Some(keyexpr),
            loopback_keyexpr: keyexpr,
        }
    }
}
// R311nb — the `PushMetadata` import is retired here: its sole mod.rs
// consumer was `PublishOptions::push_metadata`, which moved to
// `publish_common` (importing `PushMetadata` from its ungated real home
// `wz_session_core::metadata`). `Session::publish` only handles the *value*
// `opts.push_metadata()` returns, never naming the type.
// `QueryOptions`, which named these, is session-core's now (`query_options`); this module's
// tests still reach them through `super::*`.
#[cfg(all(test, feature = "transport-unicast"))]
use crate::session_glue::{ConsolidationMode, QueryTarget};

// Per-cluster handle submodules split out of this file (pure refactor).
// Each holds one responsibility cluster (its options + handle + error
// types and their impls); `pub use <mod>::*` preserves the public
// `wz_runtime_tokio::session::<Type>` paths unchanged.
//
// R311mn (Level B, B2) — the four UNICAST clusters (publisher / querier /
// queryable / liveliness) are gated `transport-unicast`: each names a
// `session_glue` type (`SendWireError` / `PushMetadata` / `QueryMetadata` /
// `QueryTarget` / `ConsolidationMode`) or projects the unicast transport
// variant (`self.actions()`), so they do not compile in a multicast-only
// build. The three remaining clusters (subscriber / decl_listener /
// matching_listener) touch only the transport-AGNOSTIC observer surface
// (`self.session.observer()` / `deferred_sample_sink`), so they stay
// ungated and compile in every transport configuration. Each `mod X;` is
// gated together with its `pub use X::*;` so the re-export disappears in
// lockstep with the module.
// R311nf — `decl_listener` / `matching_listener` are UNICAST-only features
// (declare-listeners + publisher/querier matching status; a multicast session
// has no declares / publishers / queriers), so the typestate gates them
// `transport-unicast` and they store a `Session<R, T, Unicast>`.
// R2690 — the pure-Session admin host's per-entity declaration materialization
// (§5.23). Gated on the atom that consumes it: no other build has a reader, and
// an always-compiled module would carry the fold as dead code.
#[cfg(all(
    feature = "adminspace-introspection-handlers",
    feature = "adminspace-core"
))]
mod admin_declarations;
// R2860 — the Session-hosted adminspace handle (queryable + config-write
// subscriber) and the library's one config-write handler.
#[cfg(feature = "transport-unicast")]
mod admin_space;
// What a put owes this session's peer, kept against the peer's declaration epoch; see
// [`Session::peer_wants_no_put_on`].
#[cfg(all(
    feature = "declare-subscriber",
    feature = "declare-final",
    target_has_atomic = "64"
))]
mod put_route;
#[cfg(all(feature = "transport-unicast", feature = "adminspace-write"))]
pub use admin_space::apply_admin_config_write;
#[cfg(feature = "transport-unicast")]
pub use admin_space::{AdminSpace, AdminSpaceError};
// R2703 — buffered subscriptions, whose delivery can apply backpressure
// instead of dropping. See the module docs for why the waiting happens at a
// loop-awaited drain rather than in the callback.
#[cfg(feature = "transport-unicast")]
mod buffered;
/// R2707 (open-debt item 783) — the drain obligation is PUBLIC while the module
/// that defines it stays private: it appears in
/// [`Session::declare_subscriber_buffered`]'s return type, so a caller must be
/// able to name it, and everything else about the staging seam is this crate's
/// own business.
#[cfg(feature = "transport-unicast")]
pub use buffered::{BufferedDrainStage, BufferedRegistry};
// R2708 (item 785) — in scope so a generic `Session<R, ..>` can call the two
// synchronous things a profile's per-iteration work offers.
// R2819 — and crate-visible, because it is also the bound
// `Session::buffered_delivery` carries, which the advanced subscriber's
// buffered forms must carry too. That made the anonymous `as _` import this
// replaces redundant.
#[cfg(feature = "transport-unicast")]
pub(crate) use buffered::BufferedWork;
// A subscription whose callback runs on a task of its own, over a bounded delivery lane
// (the receive delivery lane, one lane per offloaded subscription):
// [`Session::declare_subscriber_offloaded`].
#[cfg(feature = "transport-unicast")]
mod offload;
#[cfg(feature = "transport-unicast")]
pub use offload::{
    DetachedOffload, DetachedOffloadError, OffloadError, OffloadFeed, OffloadLane, OffloadStats,
    OffloadedSubscriber,
};
#[cfg(feature = "transport-unicast")]
mod decl_listener;
#[cfg(feature = "transport-unicast")]
mod liveliness;
#[cfg(feature = "transport-unicast")]
mod matching_listener;
// R311nb (Level B, B5b-2b tail) — the transport-AGNOSTIC publish value
// surface (`PublishOptions` / `PublishError` / `build_loopback_sample`),
// ungated so the unified `Session::publish` reaches it on every transport.
// The `transport-unicast` `publisher` cluster (handles + aliased path) is
// split below.
mod publish_common;
#[cfg(feature = "transport-unicast")]
mod publisher;
#[cfg(feature = "transport-unicast")]
mod querier;
// R2953 — a query that outlives its handler, and the route it answers on.
#[cfg(all(feature = "transport-unicast", feature = "query-queryable"))]
mod held_query;
// The session a message arrived on, for a row of a half the faces of one node share.
#[cfg(feature = "transport-unicast")]
mod arrival;
#[cfg(feature = "transport-unicast")]
mod queryable;
// What a row's sink keeps between a frame's plain `Put`s and its end, kept by the offering thread.
mod frame_offer;
// The calls a dispatch owes the session's shared subscriber callbacks, which only a unicast
// session's declarations make.
#[cfg(feature = "transport-unicast")]
mod sample_round;
mod subscriber;

/// What a watched subscriber row ([`Session::register_subscriber_row_watched`]) is told of each
/// sample as it is offered, in the dispatch that offers it and before its callback is handed the
/// sample: called under the observer's lock, so it does no more than note the sample.
#[cfg(feature = "transport-unicast")]
pub type OfferWatch = Arc<dyn Fn(&wz_session_core::sink::SampleRef<'_>) + Send + Sync>;
// R311nf — the per-session transport TYPESTATE (was the R311mm `SessionTransport`
// runtime sum). Internal module; the public surface is re-exported below.
mod transport;
// R311nf — the transport typestate (was the `SessionTransport` runtime sum).
// `TransportState` is the ungated trait surface (struct bound + agnostic impl
// bound); the `Unicast` / `Multicast` markers are each gated on their catalog
// atom, named only by the matching transport-gated alias + impl block.
#[cfg(feature = "transport-unicast")]
pub use decl_listener::*;
#[cfg(all(feature = "transport-unicast", feature = "query-queryable"))]
pub use held_query::{HeldQuery, TokioHeldQuery};
#[cfg(feature = "transport-unicast")]
pub use liveliness::*;
#[cfg(feature = "transport-unicast")]
pub use matching_listener::*;
pub use publish_common::*;
#[cfg(feature = "transport-unicast")]
pub use publisher::*;
#[cfg(feature = "transport-unicast")]
pub use querier::*;
#[cfg(feature = "transport-unicast")]
pub use queryable::*;
pub use subscriber::*;
#[cfg(feature = "transport-multicast")]
pub use transport::Multicast;
#[cfg(feature = "query-queryable")]
pub use transport::RemoteReplyRoute;
#[cfg(all(
    feature = "transport-multicast",
    feature = "query-queryable",
    not(all(feature = "codec-push", feature = "codec-response-final"))
))]
pub use transport::SilentGroupRoute;
pub use transport::TransportState;
#[cfg(feature = "transport-unicast")]
pub use transport::Unicast;

/// Application-level session bundle. Owns the outbound action handle
/// plus a shared reference to the inbound observer so a single call
/// to [`Session::publish`] routes both branches per the
/// `allowed_destination` predicate on [`PublishOptions`].
///
/// See module-level docs for the wire / loopback symmetry contract,
/// the locking discipline, and the R228 → R229+ carry map.
///
/// `Clone` is cheap (both fields are `Arc`) — application code spawns
/// background tasks (publisher / query / declare emitters) with their
/// own `Session` clone so the task can call `publish` /
/// `publish_aliased_auto` without re-deriving the bundle. Every clone
/// shares the same outbound actions and the same observer mutex, so
/// loopback dispatches from a background task are observable to the
/// main `drive_session` loop's `observer.dispatch` calls and vice
/// versa.
/// R311y554 — WHO runs the deferred-fire queue for an in-process delivery a
/// caller-thread API call stages.
///
/// The queue itself has always had two drainers: the drive loop (after every
/// dispatch) and the staging call (`publish` / `query`, inline before they
/// return). The second one is what this policy makes optional, because it is
/// the only thing that can run a listener callback on a thread that is not the
/// drive task — and for an FFI host, "which thread invokes the callback" is not
/// an implementation detail but the premise its `unsafe impl Sync` rests on.
///
/// This is a property of the HOST, not of one call: a host that needs the
/// guarantee needs it on every plane, including planes added after it opted in.
/// So it lives on the session and every local-delivery site consults it, rather
/// than being an option each new call site must remember to set.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum LocalDeliveryDrain {
    /// The staging call drains its own fires before returning, so an
    /// in-process publish delivers synchronously — the behaviour every wz host
    /// had before this policy existed, and what a single-threaded Rust
    /// application wants.
    #[default]
    Caller,
    /// The staging call STAGES ONLY; the drive task drains. An in-process
    /// publish therefore delivers asynchronously, shortly after the publishing
    /// call returns, on the one thread the host allows callbacks on.
    ///
    /// A host in this mode owes the queue a wake: staging alone does not make
    /// the drive loop iterate, so it must arm the loop (the C ABI does it
    /// through its per-face `next_extra_deadline_ms` / `deadline_revised`
    /// seam) or the fires wait for the next inbound message or keepalive tick.
    /// Nothing is lost either way — an undrained queue delays, never drops.
    DriveTask,
}

/// Open-debt item 913 — the keyexprs a group session declared to its group, and the members'
/// interests in them it still owes an answer. zenoh-pico answers a CURRENT interest that asks
/// for keyexprs with a declaration of each key it holds that meets the interest's, ahead of its
/// other declarations and the final (`vendor/zenoh-pico/src/session/interest.c` @
/// `ret = _z_interest_send_decl_resource(zn, id, NULL, restr_key_opt);`); the session sends it
/// from the hook that runs after the JOIN the interest asked for, ahead of the observer's. The
/// rule is the session core's (`GroupKeyexprAnswers`), and this engine is its one user: the
/// cooperative engine's group answers from its session table (`CoopTables`). This is its lock.
#[cfg(all(
    feature = "transport-multicast",
    feature = "codec-push",
    any(feature = "liveliness-token", feature = "declare-subscriber")
))]
#[derive(Default)]
pub(crate) struct GroupKeyexprs {
    state: std::sync::Mutex<wz_session_core::multicast_reply_sink::GroupKeyexprAnswers>,
}

#[cfg(all(
    feature = "transport-multicast",
    feature = "codec-push",
    any(feature = "liveliness-token", feature = "declare-subscriber")
))]
impl GroupKeyexprs {
    fn state(
        &self,
    ) -> std::sync::MutexGuard<'_, wz_session_core::multicast_reply_sink::GroupKeyexprAnswers> {
        self.state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// The session declared `keyexpr` to the group as `mapping_id`.
    fn declared(&self, mapping_id: wz_session_core::wire_id::ExprId, keyexpr: &str) {
        self.state().declared(mapping_id, keyexpr);
    }

    /// The session retracted declaration `mapping_id`.
    fn retracted(&self, mapping_id: wz_session_core::wire_id::ExprId) {
        self.state().retracted(mapping_id);
    }

    /// Note each interest in `event` that asks for keyexprs now.
    fn asked(&self, event: &wz_session_core::driver_loop::IterationEvent<'_, '_>) {
        self.state().asked(event);
    }

    /// Send every owed answer through `producer`, with the lock let go: a push may wait for room.
    fn answer(
        &self,
        form: wz_session_core::policy::DeclareQosExt,
        producer: &crate::multicast_pipeline::MulticastTxProducer,
    ) {
        let mut answers = Vec::new();
        self.state().take_answers(form, |item| answers.push(item));
        for item in answers {
            let _ = producer.push(item);
        }
    }
}

/// Open-debt item 913 — the kind of entity a group session announces or retracts
/// ([`Session::announce`], [`Session::retract`]), and how it names a key on the group: the
/// session core's, which every engine that joins groups names.
pub use wz_session_core::declare_form::{GroupDeclaration, GroupKey};

/// The declaration kinds an Interest asks for — what [`Session::ask`] takes.
#[cfg(feature = "declare-interest")]
pub use wz_session_core::interest_build::InterestKinds;

/// The Push a publish sends on the wire, as `wire` names its key: the Put or Del of `kind`, by the
/// literal `keyexpr` (`wire.mapping_id` 0) or by the declaration and the rest of the key. The one
/// place the four shapes are chosen, for the send that waits for room ([`Session::publish`]) and
/// the one that does not (`Session::publish_probe`).
#[cfg(feature = "codec-push")]
fn build_publish_push(
    kind: SampleKind,
    keyexpr: &str,
    wire: GroupKey<'_>,
    payload: &[u8],
    meta: &wz_session_core::metadata::PushMetadata,
) -> Result<wz_session_core::wire::PushOwned, wz_session_core::send_wire_error::SendWireError> {
    use wz_session_core::push_build;
    match (kind, wire.mapping_id) {
        (SampleKind::Put, 0) => push_build::build_push_literal_with_meta(keyexpr, payload, meta),
        (SampleKind::Del, 0) => push_build::build_push_del_literal_with_meta(keyexpr, meta),
        (SampleKind::Put, mapping_id) => {
            push_build::build_push_aliased_with_meta(mapping_id, wire.suffix, payload, meta)
        }
        (SampleKind::Del, mapping_id) => {
            push_build::build_push_del_aliased_with_meta(mapping_id, wire.suffix, meta)
        }
    }
    .map_err(wz_session_core::send_wire_error::SendWireError::Codec)
}

/// What a publish that may not wait for room (`Session::publish_probe`) found on a session's
/// link.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum WireProbe {
    /// The frame is on the link's queue, or nothing was owed to the link: the publish has no
    /// remote leg, or the session's egress policy consumed the frame, as it does for a send that
    /// waits.
    Queued,
    /// The link had no room. Nothing was sent, counted as a drop or closed, and the frame may be
    /// offered again.
    NoRoom,
}

/// The Push of a publish's wire leg once it has been through the egress policy and the routing
/// namespace, with what the link is handed it with (see `Session::stage_wire_push`).
#[cfg(all(feature = "transport-unicast", feature = "codec-push"))]
struct StagedPush {
    msg: wz_session_core::network_message::NetworkMessage,
    reliable: bool,
    express: bool,
    priority: wz_session_core::qos::Priority,
}

/// Room on a session's link that `Session::reserve_wire` promised to one publish: while it
/// lives, the link's queue counts the room as taken, so no other sender is given it, and the
/// publish can be sent under it without asking for room again (`Session::publish_reserved`).
/// Dropping it, sent under or not, gives the room back.
///
/// It is for the options it was reserved with: a publish sent under it states the same
/// reliability and priority, as the registry's fan-out does by building both from one value.
///
/// A reservation of a whole chain (`Session::reserve_wire_chain`) holds the Push it was measured
/// for as well, and the publish sent under it is that Push, every frame of it under the room.
#[must_use = "a reservation that is dropped at once promises nothing: send under it, or do not ask"]
pub struct WireReservation {
    permit: wz_session_core::link::RoomPermit,
    /// The Push whose every frame the permit covers, for a reservation of a whole chain.
    #[cfg(all(feature = "transport-unicast", feature = "codec-push"))]
    staged: Option<StagedPush>,
}

impl core::fmt::Debug for WireReservation {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        let mut out = f.debug_struct("WireReservation");
        out.field("permit", &self.permit);
        #[cfg(all(feature = "transport-unicast", feature = "codec-push"))]
        out.field("whole_chain", &self.staged.is_some());
        out.finish()
    }
}

impl WireReservation {
    /// Whether the reservation holds room of a link's queue, and not the trivial promise of a link
    /// with no queue or of a publish that owes the link nothing.
    pub fn is_held(&self) -> bool {
        self.permit.is_held()
    }

    /// Whether the reservation covers every frame of the Push it was taken for, and not only the
    /// first (`Session::reserve_wire_chain`).
    #[cfg(all(feature = "transport-unicast", feature = "codec-push"))]
    pub fn is_whole_chain(&self) -> bool {
        self.staged.is_some()
    }
}

/// What `Session::reserve_wire` found on a session's link.
#[derive(Debug)]
pub enum WireRoom {
    /// The link promised room: the publish may be sent under the reservation.
    Granted(WireReservation),
    /// The link had no room to promise. Nothing was reserved, counted as a drop or closed.
    NoRoom,
}

/// Room on a group's lanes that `Session::reserve_on_group` promised one publish: the room of
/// every datagram its Push can take, the Push built and judged by the egress chain as the group's
/// publish builds and judges it. While it lives no other sender is given that room, and the
/// publish sent under it (`Session::publish_on_group_reserved`) asks for none. Dropping it, sent
/// under or not, gives the room back.
#[cfg(all(feature = "transport-multicast", feature = "codec-push"))]
#[must_use = "a reservation that is dropped at once promises nothing: send under it, or do not ask"]
#[derive(Debug)]
pub struct GroupReservation {
    /// `None` for a publish that owes the group nothing: one that may not go remote, or whose
    /// message the egress chain consumed.
    held: Option<crate::multicast_pipeline::MulticastTxReservation>,
}

#[cfg(all(feature = "transport-multicast", feature = "codec-push"))]
impl GroupReservation {
    /// Whether the reservation holds room of the group's lanes, and not the empty promise of a
    /// publish that owes the group nothing.
    pub fn is_held(&self) -> bool {
        self.held.is_some()
    }

    /// How many datagrams of room the reservation holds: every one the publish can take, the
    /// fragments of a payload past the group's batch included.
    pub fn datagrams(&self) -> usize {
        self.held.as_ref().map_or(
            0,
            crate::multicast_pipeline::MulticastTxReservation::datagrams,
        )
    }
}

/// What `Session::reserve_on_group` found on a group's lanes.
#[cfg(all(feature = "transport-multicast", feature = "codec-push"))]
#[derive(Debug)]
pub enum GroupRoom {
    /// The lanes promised room for every datagram of the publish.
    Granted(GroupReservation),
    /// The lane cannot take every datagram of the publish now. Nothing was reserved or pushed.
    NoRoom,
}

/// R3069 -- how a chunk publish holds the payload it hands to its LOCAL leg: borrowed from a
/// caller that goes on holding it, or handed over by one that gave it up. See
/// [`Session::deliver_shm_local_handle`] for why the second exists.
///
/// Gated on `pubsub-allow-loop` as well as `transport-shm`, because that is where it is READ:
/// a session without the loopback has no local leg, so a value of this type there would be
/// built and never looked at, which hosted CI turned into three dead-code errors (R3069's own
/// first push). A type that exists only where it is read cannot be left unread.
#[cfg(all(feature = "transport-shm", feature = "pubsub-allow-loop"))]
enum ShmHand<'a> {
    Borrowed(&'a dyn wz_shm_host::shm_buffer::ShmPublishable),
    Handed(wz_session_core::extshm::ShmSendHandle),
}

#[cfg(all(feature = "transport-shm", feature = "pubsub-allow-loop"))]
impl ShmHand<'_> {
    /// The payload, whichever way it is held.
    fn payload(&self) -> &dyn wz_shm_host::shm_buffer::ShmPublishable {
        match self {
            ShmHand::Borrowed(payload) => *payload,
            ShmHand::Handed(payload) => payload,
        }
    }

    /// The view a local subscriber is handed, built before a handed payload's reference is
    /// given back. `self` is consumed, so a handed handle is released when this returns, which
    /// is BEFORE the callbacks run: the view is then the chunk's sole holder, unless another
    /// handle of it is alive, which keeps the owner alive and is a holder.
    fn into_view(self) -> Option<wz_session_core::link::RxBytes> {
        match self {
            ShmHand::Borrowed(payload) => payload.receiver_view(),
            ShmHand::Handed(payload) => payload.receiver_view(),
        }
    }
}

/// R2543 — the session's OWNED STATE, behind the [`Session`] handle's `Arc`.
///
/// Split out so a handle can hold a session WEAKLY. `liveliness-token`'s last
/// residual is that wz's token keeps a strong clone where upstream's holds a
/// `WeakSession`, so a live token keeps its whole session alive; a weak
/// reference needs an `Arc` to be weak TO, and before this split there was
/// none — [`Session`] was a value struct whose `clone` bumped each field's own
/// `Arc` separately, which no `Weak` can point at.
///
/// ⚠ NOT `pub`-constructible and not part of the crate's surface: every method
/// stays on [`Session`], which derefs here, so this split is invisible to
/// callers and to the 72 `&self` methods that read these fields.
pub struct SessionInner<R: SessionRuntime, T: TimeSource, Tp>
where
    Tp: TransportState<R, T>,
{
    /// R311y554 — who drains a locally-staged fire; see [`LocalDeliveryDrain`].
    /// `Copy`, and copied rather than shared on `clone()`: it is fixed at
    /// construction by the host and a clone is the same host.
    local_delivery: LocalDeliveryDrain,
    /// How this session reads which reply keys a query accepts, on its gets, its liveliness
    /// snapshots and its queryables' replies alike: the dialect of the API it was opened through
    /// ([`Session::with_reply_keys`]). `Copy`, fixed at construction as the drain is.
    reply_keys: wz_session_core::reply_acceptance::ReplyKeyDialect,
    /// R2932 — what a [`LocalDeliveryDrain::DriveTask`] host is woken on when a
    /// loopback publish stages a fire, if it handed one over
    /// ([`Session::with_local_stage_wake`]).
    ///
    /// That policy's contract is that the host owes the queue a wake, and until
    /// this field the host could pay it only at the call sites IT owned: the C
    /// ABIs' plane notified after its own `publish` calls. A publish the host
    /// does not make — a zenoh-ext group's keep-alive beacon, running on its
    /// own task over the same session — staged a fire and woke nobody, so it
    /// waited for an unrelated event to be drained. The session is the one
    /// place every loopback publish passes, so the wake is paid here.
    ///
    /// Shared on `clone()`: a clone is the same host with the same drive loop.
    local_stage_wake: Option<Arc<tokio::sync::Notify>>,
    /// The transport-specific payload, projected from the [`Tp`](TransportState)
    /// typestate marker: the unicast [`SessionLinkActions`] bundle on a
    /// `Session<R, T, Unicast>`, or the multicast TX seam on a
    /// `Session<R, T, Multicast>`. R311nf lifted this from the R311mm runtime
    /// sum `SessionTransport<R, T>` to the `<Tp as TransportState<R, T>>::Payload`
    /// projection: the transport is now known at the type level, so the
    /// transport-specific surface (unicast `actions` / `dispatch_iteration_event`,
    /// multicast `dispatch_multicast_iteration_event`) lives on transport-gated
    /// `impl` blocks and an illegal cross-transport call is a compile error,
    /// not a runtime `Err(UnsupportedVariant)` / silent no-op. R311di-pre-f1b
    /// binds the unicast payload's TimeSource parameter to the same `T` as the
    /// surrounding Session so the action bundle's `clock` field shares the
    /// monotonic epoch with the Session's own `clock: Arc<T>` slot (the R311cw
    /// single-epoch invariant).
    transport: <Tp as TransportState<R, T>>::Payload,
    /// Inbound observer wrapped in the per-runtime mutex alias
    /// (`R::Mutex<...>` — R311ar GAT) so [`Session::publish`]'s
    /// loopback branch can borrow the subscriber registry through
    /// the same handle the main dispatch loop uses. R267 cascade
    /// lifts this from the prior `Arc<crate::sync::Mutex<...>>`
    /// (R311as alias-pierced) to the trait-projected form so MCU
    /// profiles can bind their own mutex (`embassy_sync::Mutex<...>`,
    /// `critical_section::Mutex<...>`) without touching this field.
    observer: Arc<<R as Runtime>::Mutex<ApplicationLayerObserver>>,
    /// The order of what this session sends on the declaration plane, and what the drive loop
    /// owes its peer between deciding and sending it
    /// ([`OwedReplies`](wz_session_core::owed_replies::OwedReplies)).
    ///
    /// Taken BEFORE the observer, by the drive loop around its dispatch and the send of what the
    /// dispatch owes, and by a teardown around the retirement of what it retracts and the
    /// retraction: a declaration the drive loop resolved reaches the link before the retraction
    /// of an entity retired after it, and a retraction never leaves while the drive loop still
    /// holds a declaration of the entity it retracts. The sends themselves run with the observer
    /// let go, because a send may wait for room on a full link and the drive thread needs the
    /// observer to go on. Held across that wait, so it is made as a lock that may be
    /// ([`Runtime::new_mutex_held_across_waits`]), and taken by nobody who holds another lock.
    /// Shared on `clone()`, as the observer is.
    declaration_order: Arc<<R as Runtime>::Mutex<wz_session_core::owed_replies::OwedReplies>>,
    /// The observer's count of subscribers a publish from this session can reach, read
    /// without the observer's lock ([`SubscriberTable::local_live`](wz_session_core::pubsub::SubscriberTable::local_live)).
    /// A publish asks whether anything here wants it once per message; with no subscriber
    /// the answer is a load. Shared on `clone()`, as the observer is.
    local_live: Arc<core::sync::atomic::AtomicUsize>,
    /// The bound of each querier declared on this session, `QUERIER_MAX_PENDING_QUERIES` as the
    /// session's creator stated it to the observer the session is made with
    /// ([`ApplicationLayerObserver::querier_max_pending_queries`]). Read from the observer once,
    /// when the session is made, so a querier is declared without the observer's lock.
    querier_max_pending_queries: wz_session_core::limit_binding::Quota,
    /// The bounds the replies of this session's queryables are staged under, as the session's
    /// creator stated them to the observer the session is made with
    /// ([`ApplicationLayerObserver::reply_bounds`]). Read from the observer once, when the
    /// session is made, so a handler job run outside the observer's lock, or a query held past
    /// its handler, stages its replies under them without that lock.
    #[cfg(all(feature = "transport-unicast", feature = "query-queryable"))]
    reply_bounds: wz_session_core::reply_stage::ReplyBounds,
    /// R311kz — per-session deferred-fire queue (the F-6 fix): the
    /// matching-listener sinks installed in the registries stage their
    /// fires here (under the observer lock), and the drive-loop
    /// dispatch site drains it through [`Self::drain_deferred_fires`]
    /// AFTER the observer lock drops — so the user callbacks run
    /// lock-free and may re-enter any observer-locking session API.
    /// Cheap-`Clone` handle (Arc inside), shared with every deferred
    /// sink this session registers.
    ///
    /// R311lc — the decl-sink planes' staging sinks (decl_listener.rs)
    /// share this queue; R311lg added the first data planes
    /// (liveliness samples + z_get reply/final). R311lh — the field is
    /// UNCONDITIONAL: the always-compiled subscriber plane defers
    /// (R311lf round (b)), so every Session build needs the queue.
    /// This host-only crate's `wz-session-core` dependency enables the
    /// `deferred-fire` consumer arm, so the core module exists in
    /// every feature subset here; the prior six-feature cfg union
    /// (R311le forced-inline) is superseded for this tier — core keeps
    /// its plane-arm union for direct consumers.
    fires: wz_session_core::deferred_fire::DeferredFireQueue<R>,
    /// The lock of the application half the faces of this session's node share, when the session
    /// is one of them ([`Session::over_shared_half`]): `fires` is then the half's one queue, every
    /// face stages on it under this lock and a drain takes its batch under it, in place of this
    /// session's observer.
    shared_half: Option<Arc<dyn crate::observer::HalfLock>>,
    /// R311cw — the trait-mediated monotonic clock the query / get
    /// methods use to compute reply-pending deadlines. Folded from
    /// the prior method-level `<T: TimeSource>` generic into a
    /// type-level parameter so a single Session value owns the
    /// monotonic epoch its background sweep + per-call deadlines
    /// share, closing the R311w "Session-last" reparam target (T
    /// fold-in pending since R311ab carry).
    ///
    /// Held behind `Arc` so cheap `Session::clone` is unchanged —
    /// every helper (Querier / QuerierAliased / Publisher /
    /// Subscriber / Queryable / LivelinessToken /
    /// LivelinessSubscriber) propagates its own Session clone, and
    /// the Arc-shared clock keeps the same monotonic anchor across
    /// all helper-issued query / get calls. AP-profile T binds to
    /// [`TokioTime`] (Copy), MCU profile will bind to
    /// `wz_runtime_coop::CoopTime<C>` once Session moves to a
    /// runtime-agnostic crate (post-R311cw architectural step).
    clock: Arc<T>,
    /// R311y450 — THIS node's §5.18 Hybrid Logical Clock, or a non-stamping
    /// handle. wz's counterpart of the `Option<Arc<HLC>>` zenoh hangs on the
    /// Runtime (`zenoh/src/net/runtime/mod.rs:147`) and exposes to its own
    /// auto-stamp consumers through `Session::new_timestamp()`
    /// (`zenoh/src/api/session.rs:833`).
    ///
    /// Built ONCE per Session, in [`Self::new`], from the handshake identity and
    /// role (`actions.params.zid` / `.whatami`) against
    /// [`TimestampingEnabled::default`](crate::node_clock::TimestampingEnabled::default)
    /// — zenoh's shipped `{ router: true, peer: false, client: false }`. Every
    /// auto-stamp consumer on this session BORROWS it via [`Self::node_hlc`]
    /// instead of constructing its own; that is the R311y450 fix, because two
    /// clocks derived from one zid share a `uhlc::ID` while keeping separate
    /// `last_time`, and uhlc's uniqueness guarantee does not survive that.
    ///
    /// Zero-sized without `time-hlc`, and `Clone` is an `Arc` bump — so every
    /// `Session` clone (each helper propagates one) hands out the SAME clock
    /// rather than forking it.
    node_hlc: crate::node_clock::NodeHlc,
    /// The value of every policy this session's machines read: on a unicast session the snapshot
    /// its creator put in its `SessionInitParams`, on a multicast session the one its creator
    /// made it with (`Session::new_multicast`). A declaration that states no choice of its own takes
    /// the session's from here, never from the build.
    policy: wz_session_core::policy::SessionPolicy,
    /// R311y531 — requests whose `ResponseFinal` a queryable handler has taken
    /// over, keyed by rid.
    ///
    /// wz's default terminator rule is "the dispatch owes exactly one Final per
    /// dispatched request, staged contiguously with the handler jobs" — which is
    /// correct precisely while the handler cannot outlive its dispatch. Both
    /// upstreams use the more general rule: the Final is owed by whoever HOLDS
    /// the query, and is emitted when the last holder releases it (zenoh drops
    /// `QueryInner`, `api/queryable.rs:75-83`; zenoh-pico's `_z_query_clear`
    /// sends `ResponseFinal` outright, `src/net/query.c:54-61`). A handler that
    /// escapes its query — zenoh-pico's `z_query_take_from_loaned`, which is how
    /// `z_queryable_channel.c` answers from the application thread minutes later
    /// — needs that general rule, because a Final emitted at dispatch closes the
    /// requester's pending entry and every later reply is dropped by the
    /// querier.
    ///
    /// So each query holds a row of these, from its arrival until its Final
    /// leaves ([`QueryFinals`]): its dispatch holds it until the staged Final job
    /// lets go (the job runs after every handler job in the same drain batch), and
    /// a handler job or a handler that keeps the query holds it too; the last
    /// release emits the Final ([`HeldQuery`]). A query that finds no row free is
    /// refused as it arrives, as many rows as the session's `MAX_PENDING_FINALS`.
    ///
    /// R2953 (open-debt item 836) — keyed by rid AND origin. A query this
    /// session made of ITSELF is held the same way — upstream's local query is a
    /// `Query` like any other, answered through the session's own primitives,
    /// and its `ResponseFinal` goes when the last holder drops it — so the local
    /// get's Final is owed by the holder too. The two rid spaces are distinct
    /// (a wire rid is the PEER's, a local one this session's own), which is why
    /// the origin is part of the key rather than a property of the entry.
    ///
    /// A `std::sync::Mutex` rather than the runtime-projected `R::Mutex`: the
    /// rows are touched from the application thread (a C `z_drop` on an escaped
    /// query) as well as the drive thread, it is never held across a callback,
    /// and it must not share the observer's lock — a holder releasing under the
    /// observer mutex is exactly the re-entrancy the deferred-fire queue exists
    /// to avoid.
    ///
    /// `query-queryable`-gated, unlike its sibling fields: a build with no
    /// queryable dispatch emits no `ResponseFinal` at all, so there is nothing
    /// to hold and the rows would be a field no code path can reach.
    #[cfg(feature = "query-queryable")]
    final_holds: Arc<QueryFinals>,
    /// R2577 — the SUBSCRIBERS Interest a publisher owns, REFCOUNTED by
    /// keyexpr: `keyexpr -> (interest_id, live publisher handles)`.
    ///
    /// ## Why this exists at all
    ///
    /// `Publisher::get_matching_status` answers from
    /// `RemoteSubscriberRegistry`, and that registry is fed by inbound
    /// `Declare(DeclSubscriber)` records. A neighbour only SENDS those for a
    /// resource its face has declared an interest in: measured at the pin,
    /// `zenoh/src/net/routing/hat/peer/pubsub.rs` @ `.remote_interests` and
    /// `zenoh/src/net/routing/hat/broker/pubsub.rs` @ `.remote_interests` both
    /// filter on `i.options.subscribers() && i.matches(res)` before notifying a
    /// face. Until R2577 wz emitted that Interest ONLY from
    /// `Publisher::declare_matching_listener`, so a bare
    /// `get_matching_status()` poll read a registry nothing had been asked to
    /// fill -- the §5.4 `session-matching` residual.
    ///
    /// ## Why a REFCOUNT rather than a per-handle interest
    ///
    /// `Publisher` is `Clone` (publisher.rs), so "retract when this handle
    /// drops" would cut a live publisher's interest the moment any clone fell
    /// out of scope. Upstream has exactly this problem and solves it the same
    /// way: `zenoh/src/api/session.rs` @ `pub(crate) fn declare_publisher_inner(`
    /// declares only when no twin publisher already covers the keyexpr, and
    /// `zenoh/src/api/session.rs` @ `pub(crate) fn undeclare_publisher_inner(`
    /// sends `InterestMode::Final` only when the one going away was the last.
    /// wz has no `remote_id` table, so the keyexpr string IS the key here.
    ///
    /// Shared on a fork, never copied: two handles that each believed they
    /// owned the count would emit a Final the other still needs.
    #[cfg(all(feature = "session-matching", feature = "declare-interest"))]
    matching_interests: Arc<std::sync::Mutex<MatchingInterestTable>>,
    /// R2690 (§5.23) — this host's per-entity admin introspection answer, rebuilt
    /// WHOLESALE from the observer's declaration tables whenever they move.
    ///
    /// ## Why the admin host needs a cache at all
    ///
    /// The admin GET handler is stored INSIDE the observer's queryable registry
    /// and is dispatched with `&mut ApplicationLayerObserver` held
    /// (`crates/wz-session-core/src/observer.rs` @
    /// `self.queryables.dispatch_iteration_event`). It can
    /// therefore neither borrow the observer back nor re-lock it, and the tables
    /// it must report are sibling fields of the very struct that is borrowed. So
    /// the answer has to be somewhere the handler CAN reach, and this is it.
    ///
    /// ## Why this is a cache and not a second source of truth
    ///
    /// Every write is a whole-state rebuild from the live tables
    /// ([`admin_declarations::materialize`]); nothing ever patches it in place
    /// and nothing reads its previous value. What it holds is therefore always a
    /// state the tables actually held, which an incremental side-table fed by
    /// declaration sinks would not be — that shape can miss a mutation and then
    /// disagree with the tables indefinitely.
    ///
    /// `R::Mutex` rather than `std::sync::Mutex` because it is written under the
    /// observer lock and read by a `Fn()` the handler calls, so it must bind per
    /// profile exactly as the observer does. Lock order is observer -> this, on
    /// BOTH paths (the refresh holds the observer; the handler runs under it), so
    /// the pair cannot invert.
    #[cfg(all(
        feature = "adminspace-introspection-handlers",
        feature = "adminspace-core"
    ))]
    admin_declarations: Arc<<R as Runtime>::Mutex<Vec<wz_admin::adminspace::AdminDeclaration>>>,
    /// R2702 — the §5.16 EGRESS interceptor chain this session consults before
    /// it puts a locally-originated message on the wire.
    ///
    /// wz installed chains at exactly two seams before this round and both were
    /// forwarders, which is why `access-acl`'s residual could say enforcement
    /// "needs a routing build while zenoh applies it to a client transport too".
    /// A forwarder may keep its chains in a `RefCell` because it is task-local;
    /// this handle is shared with every clone of the session and read from every
    /// thread that publishes, so it needs a real lock — and needed
    /// [`Interceptor`](crate::interceptor::Interceptor) to be `Send + Sync`,
    /// which R2701 established was upstream's bound all along.
    ///
    /// `Arc<Mutex<..>>` and SHARED on clone, not forked. A session's clones are
    /// the same participant: a fork would let one handle publish under a policy
    /// a `set_interceptors` had already replaced, which is the reconfigure that
    /// silently does nothing for exactly the handle that was already busy.
    ///
    #[cfg(feature = "access-acl")]
    interceptors_egress: Arc<<R as Runtime>::Mutex<crate::interceptor::InterceptorChain>>,
    /// Whether the egress chain above holds anything: set by [`InterceptorSink::set_interceptors`],
    /// read on every put. It is what lets a build that CAN enforce a policy keep the fast ways to
    /// send a plain Put for the sessions that have none. Those paths were once compiled out of
    /// every build that has `access-acl`, so merely being able to enforce cost every session the
    /// borrowed-bytes send; it is now paid by the session that actually states a policy.
    /// SHARED on clone, as the chain is.
    #[cfg(feature = "access-acl")]
    egress_policy: Arc<std::sync::atomic::AtomicBool>,
    /// What a put owes this session's peer, remembered against the peer's declaration epoch
    /// ([`Self::peer_wants_no_put_on`]). SHARED on clone: it is one link's fact.
    #[cfg(all(
        feature = "declare-subscriber",
        feature = "declare-final",
        target_has_atomic = "64"
    ))]
    put_route: Arc<put_route::PutRouteMemo>,
    /// R2702 — the §5.16 INGRESS chain, the twin of the field above, consulted
    /// on the inbound batch before the observer fans it out.
    ///
    /// ⛔ A SECOND SLOT, never a reuse of the egress one, and the reason is that
    /// enforcers are built PER FLOW: `build_chain(flow)` makes an ACL enforcer
    /// bound to that flow and a downsampling interceptor with its own timers, so
    /// pointing ingress at the egress chain would enforce egress rules on
    /// inbound traffic and share one rate limiter between two directions. zenoh
    /// keeps separate per-flow enforcers for exactly this reason, and both wz
    /// forwarders already hold two chains apiece.
    #[cfg(feature = "access-acl")]
    interceptors_ingress: Arc<<R as Runtime>::Mutex<crate::interceptor::InterceptorChain>>,
    /// `aggregation/{subscribers,publishers}`: the keys this session declares its subscribers and
    /// publishers under ([`crate::declaration_aggregation`]). SHARED on a fork: the handles of a
    /// session are one participant, and one that declared under another aggregation would split
    /// a declaration the other still stands on.
    aggregation: Arc<std::sync::RwLock<crate::declaration_aggregation::DeclarationAggregation>>,
    /// The one subscriber declaration each aggregate stands for on the wire, and how many of this
    /// session's subscribers stand on it. SHARED on a fork for the reason the matching refcount
    /// is: a copy would retract a declaration another handle's subscribers still hold.
    #[cfg(all(feature = "transport-unicast", feature = "declare-subscriber"))]
    aggregated_subscribers: Arc<std::sync::Mutex<AggregatedSubscriberTable>>,
    // R2708 (item 785) — the buffered registry used to live HERE, on the
    // handle, and that placement was the defect: the drive loop never holds a
    // `Session`, so the only route from a registration to the loop was a stage
    // the host had to wire. It now hangs off the kernel
    // (`SessionLinkActions::core`, as `SessionRuntime::IterationWork`), which is
    // the one thing the loop already has that means "this session". Sharing on
    // clone comes free from that: every handle of a session derefs the same
    // core.
}

/// R2578 — does THIS build carry `session-matching`?
///
/// Exists because the question cannot be asked from anywhere else. A consumer
/// that writes `cfg!(feature = "session-matching")` in its OWN crate gets
/// `false` unless that crate happens to declare a feature by that name, and
/// `wz-ap-demo` does not: it forwards `wz/preset-ap-*`, and the gate lives on
/// `wz-runtime-tokio` (`session-matching = ["wz-session-core/session-matching"]`).
/// So the obvious line prints `off` on an ON build -- a silent lie in exactly
/// the place an anti-vacuity assertion is supposed to be load-bearing.
///
/// WHY A CONSUMER NEEDS IT AT ALL: `Publisher::declare_matching_listener` is
/// typed-rejected when the feature is off, so a listener knob can distinguish
/// "absent" from "not yet" by its own `Err`. A POLL cannot -- `get_matching_status`
/// is gated on `declare-subscriber` alone and answers `false` in both cases --
/// so a fixture that waits on a poll needs the build reported to it, or a
/// feature-off run and a transition-never-happened run are the same timeout.
pub const fn session_matching_compiled() -> bool {
    cfg!(feature = "session-matching")
}

/// R2577 — `(plane, keyexpr) -> (interest id, live handles)`.
///
/// Named rather than spelled inline because clippy's `type_complexity` refused
/// the inline form at `-D warnings`, and it was right for a reason worth
/// keeping: the shape carries four facts (which plane, which keyexpr, which id
/// went on the wire, how many handles stand) and a reader meeting it inside an
/// `Arc<Mutex<..>>` has to reconstruct all four. MEASURED by gate 7, the
/// all-features clippy — `cargo test` had been green on this field all along,
/// which is the blind spot that gate exists for.
#[cfg(all(feature = "session-matching", feature = "declare-interest"))]
type MatchingInterestTable = std::collections::HashMap<(MatchingPlane, String), (u64, usize)>;

/// R2577 — which declaration plane a matching Interest asks about.
///
/// ONE seam for both planes rather than two tables: a publisher's matching
/// status counts SUBSCRIBERS and a querier's counts QUERYABLES, and the only
/// thing that differs between them is the kind bit on the wire. Two tables
/// would be two things to keep in step, and this tree has paid for that shape
/// before.
#[cfg(all(feature = "session-matching", feature = "declare-interest"))]
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(crate) enum MatchingPlane {
    /// A publisher asking who subscribes.
    Subscribers,
    /// A querier asking who answers.
    Queryables,
}

#[cfg(all(feature = "session-matching", feature = "declare-interest"))]
impl MatchingPlane {
    fn kinds(self) -> wz_session_core::interest_build::InterestKinds {
        match self {
            Self::Subscribers => wz_session_core::interest_build::InterestKinds::SUBSCRIBERS,
            Self::Queryables => wz_session_core::interest_build::InterestKinds::QUERYABLES,
        }
    }
}

/// R2962 — HOW a matching Interest names its key and what it asks of the peer,
/// for a caller that is not this session's own `declare_publisher` /
/// `declare_querier`, which ask in one fixed way (the literal keyexpr, no
/// aggregate). Defined in session-core, which a C ABI over another engine also
/// names.
#[cfg(all(feature = "session-matching", feature = "declare-interest"))]
pub use wz_session_core::declare_form::InterestForm;

/// R2962 — a reference on a matching Interest, released on drop.
///
/// `Session::declare_publisher` / `declare_querier` take the same reference
/// through a handle that ALSO publishes or queries; this is the reference alone,
/// for a caller that publishes through its own path and only needs the peer
/// asked and, later, told to stop. It shares the session's refcount, so a hold
/// and a publisher on one key share ONE Interest: whichever asked first chose
/// its form, and the Final goes out when the last of them lets go.
#[cfg(all(feature = "session-matching", feature = "declare-interest"))]
#[must_use = "a matching-interest hold is released the moment it is dropped"]
pub struct MatchingInterestHold<R: SessionRuntime = TokioRuntime, T: TimeSource = TokioTime> {
    session: Session<R, T, Unicast>,
    plane: MatchingPlane,
    keyexpr: String,
}

#[cfg(all(feature = "session-matching", feature = "declare-interest"))]
impl<R: SessionRuntime, T: TimeSource> Drop for MatchingInterestHold<R, T> {
    fn drop(&mut self) {
        self.session
            .release_matching_interest(self.plane, &self.keyexpr);
    }
}

/// The session HANDLE: a shared, cheaply-cloned pointer to [`SessionInner`].
///
/// R2543 made this a newtype over `Arc` where it used to be the state itself.
/// The change is deliberately invisible: [`Deref`](core::ops::Deref) to the
/// inner means every `&self` method and every `self.field` read keeps compiling
/// unchanged, and `clone` becomes one refcount bump instead of nine field
/// clones. What it BUYS is [`WeakSession`] — upstream's shape
/// (`zenoh/src/api/liveliness.rs` @ `session: WeakSession`), which wz could not
/// express while a session was a value struct.
///
/// ⛔ NO `DerefMut`, on purpose. Mutation through a shared handle is exactly
/// what the old value struct made impossible and what this must not quietly
/// introduce; the two by-value builders use `Arc::make_mut`, which forks when
/// shared and so reproduces the old field-wise clone semantics EXACTLY.
pub struct Session<R: SessionRuntime, T: TimeSource, Tp>(Arc<SessionInner<R, T, Tp>>)
where
    Tp: TransportState<R, T>;

/// R2543 — a session held WEAKLY, upstream's `WeakSession`.
///
/// A handle that keeps a session alive is a leak with a protocol consequence:
/// a liveliness token that outlives its owner goes on asserting presence for a
/// node that has gone. Upgrading answers `None` once the last [`Session`] is
/// dropped, which is the signal a handle needs to stop acting.
pub struct WeakSession<R: SessionRuntime, T: TimeSource, Tp>(
    std::sync::Weak<SessionInner<R, T, Tp>>,
)
where
    Tp: TransportState<R, T>;

impl<R: SessionRuntime, T: TimeSource, Tp: TransportState<R, T>> core::ops::Deref
    for Session<R, T, Tp>
{
    type Target = SessionInner<R, T, Tp>;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl<R: SessionRuntime, T: TimeSource, Tp: TransportState<R, T>> Session<R, T, Tp> {
    /// Wrap owned state in a handle. The ONE place an `Arc` is minted, so the
    /// refcount has a single origin.
    pub(crate) fn from_inner(inner: SessionInner<R, T, Tp>) -> Self {
        Self(Arc::new(inner))
    }

    /// Hand out a weak reference to this session; the counterpart of
    /// [`WeakSession::upgrade`].
    pub fn downgrade(&self) -> WeakSession<R, T, Tp> {
        WeakSession(Arc::downgrade(&self.0))
    }

    /// The snapshot of this session's policies: what a declaration that states no choice of its
    /// own is given.
    pub fn policy(&self) -> &wz_session_core::policy::SessionPolicy {
        &self.policy
    }

    /// Whether `other` is a handle on THIS session — not merely an equal one.
    ///
    /// For a host that files work under a key it may later find reused: a
    /// declaration made on one session must not be filed under another that took
    /// the same key.
    pub fn is_same_session(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }

    /// Declare this session's subscribers and publishers under `aggregation`, as a session of
    /// upstream opened with `aggregation/subscribers` and `aggregation/publishers` declares them
    /// ([`crate::declaration_aggregation`]). A declaration already made keeps the key it was made
    /// under, so a host sets this before it declares.
    pub fn set_declaration_aggregation(
        &self,
        aggregation: crate::declaration_aggregation::DeclarationAggregation,
    ) {
        *self
            .aggregation
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = aggregation;
    }

    /// The aggregation this session declares under ([`Self::set_declaration_aggregation`]).
    pub fn declaration_aggregation(
        &self,
    ) -> crate::declaration_aggregation::DeclarationAggregation {
        self.aggregation
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }

    /// How many handles share this session. Test-facing: it is how a leak is
    /// PROVEN rather than argued -- a handle that should not keep a session
    /// alive must not move this number.
    #[cfg(test)]
    pub(crate) fn strong_count(&self) -> usize {
        Arc::strong_count(&self.0)
    }
}

impl<R: SessionRuntime, T: TimeSource, Tp: TransportState<R, T>> WeakSession<R, T, Tp> {
    /// The session, if it is still alive. `None` is not an error: it is the
    /// answer that the owner has gone and this handle must stop acting.
    pub fn upgrade(&self) -> Option<Session<R, T, Tp>> {
        self.0.upgrade().map(Session)
    }
}

impl<R: SessionRuntime, T: TimeSource, Tp: TransportState<R, T>> Clone for WeakSession<R, T, Tp> {
    fn clone(&self) -> Self {
        Self(self.0.clone())
    }
}

/// R2953 (open-debt item 836) — which query a hold of the session's rows of its queries' Finals
/// is for: its rid, and whether this session asked it of itself, which a peer's query of the same
/// id is not.
#[cfg(feature = "query-queryable")]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct FinalKey {
    pub(crate) rid: wz_session_core::wire_id::RequestId,
    pub(crate) local: bool,
}

#[cfg(feature = "query-queryable")]
impl FinalKey {
    /// The generation the session's rows key the query by: the session's own get's
    /// ([`wz_session_core::query_plane::LOCAL_QUERY`]), or its transport's, the one link or group
    /// every peer's query of the session came over.
    pub(crate) fn generation(self) -> u64 {
        if self.local {
            wz_session_core::query_plane::LOCAL_QUERY
        } else {
            WIRE_QUERIES
        }
    }
}

/// The generation the session's rows key a peer's query by: the transport is the session's one
/// link or group, so every query that came over it is of one generation.
#[cfg(feature = "query-queryable")]
const WIRE_QUERIES: u64 = 1;

/// The rows of the queries a session answers, one from a query's arrival until its Final leaves,
/// held by the dispatch it arrived by, by each handler job and by each query a handler keeps
/// ([`wz_session_core::query_plane::FinalHolds`]), as many as the session's `MAX_PENDING_FINALS`.
/// Touched from the application thread (a C `z_drop` on a kept query) as well as the drive
/// thread, never held across a callback, and apart from the observer's lock: a holder releasing
/// under the observer mutex is the re-entrancy the deferred-fire queue exists to avoid.
#[cfg(feature = "query-queryable")]
pub(crate) type QueryFinals =
    std::sync::Mutex<wz_session_core::query_plane::FinalHolds<wz_session_core::bounded::OnUse>>;

/// Whether `event` is a peer's Interest lent where its frame lies: what a unicast session whose
/// `interest-answer` policy is off drops unread. A build that reads no frame lends none.
#[cfg(feature = "transport-unicast")]
fn lends_an_interest(event: &crate::session_glue::IterationEvent<'_, '_>) -> bool {
    #[cfg(feature = "codec-frame")]
    {
        matches!(
            event,
            wz_session_core::driver_loop::IterationEvent::InPlace(record) if record.interest().is_some()
        )
    }
    #[cfg(not(feature = "codec-frame"))]
    {
        let _ = event;
        false
    }
}

/// Whether a session under `policy` keeps a row of each subscriber Interest its peers ask, to
/// answer what is declared later: where it answers its unicast peers' Interests or its
/// `interest-future` policy is on, as the cooperative engine's sessions keep them. Off, an
/// Interest is answered by subscription and nothing of it is kept, as zenoh-pico's multicast
/// answer does.
#[cfg(feature = "declare-subscriber")]
fn keeps_peer_interests(policy: &wz_session_core::policy::SessionPolicy) -> bool {
    policy.interest_future() || policy.interest_answer()
}

/// The rows of a session's queries, held to `most`, the session's `MAX_PENDING_FINALS` its
/// observer was stated; taken at the first query. The table's storage holds a count past the
/// build's bound, or none stated, to that bound (`BoundedVec::counted`).
#[cfg(feature = "query-queryable")]
pub(crate) fn query_finals(most: wz_session_core::limit_binding::Quota) -> Arc<QueryFinals> {
    let rows = most.most().unwrap_or(usize::MAX);
    Arc::new(std::sync::Mutex::new(
        wz_session_core::query_plane::FinalHolds::over(
            wz_session_core::bounded::BoundedVec::counted(rows),
        ),
    ))
}

/// The session's own get `rid` lets go of its row of the session's Finals: whether its Final goes
/// now, nothing else holding the query. A get that holds no row (one its egress refused before
/// anything was asked) ends at once.
// Built with its one caller, `deliver_own_final`, or a build without it holds dead code.
#[cfg(all(
    feature = "query-queryable",
    feature = "transport-unicast",
    feature = "query-get"
))]
pub(crate) fn end_own_query(holds: &QueryFinals, rid: wz_session_core::wire_id::RequestId) -> bool {
    holds.lock().map_or(true, |mut holds| {
        holds
            .end_owing(
                wz_session_core::query_plane::LOCAL_QUERY,
                rid,
                wz_session_core::sample::QosLevel::DEFAULT,
            )
            .is_some()
    })
}

/// The queries a dispatch of the session's transport hands the queryables, as the dispatch tells
/// of their Finals: each takes its row as it arrives, or is refused and counted, and the one it
/// owes is let go of by a job staged right after the handler jobs of the query, in the same window
/// of the queue, which sends it through `send` once no handler or kept query holds the query.
#[cfg(feature = "query-queryable")]
pub(crate) struct ArrivingQueries<'a, R: Runtime, S> {
    pub(crate) holds: &'a Arc<QueryFinals>,
    pub(crate) fires: &'a wz_session_core::deferred_fire::DeferredFireQueue<R>,
    pub(crate) send: S,
}

#[cfg(feature = "query-queryable")]
impl<R: Runtime, S> ArrivingQueries<'_, R, S>
where
    S: Fn(wz_session_core::wire_id::RequestId, wz_session_core::sample::QosLevel)
        + Clone
        + Send
        + 'static,
{
    /// Stage the job that lets go of the dispatch's hold on the query of `rid` right after the
    /// query's handler jobs, sending the Final it owes through `send` once nothing else holds it.
    fn stage_release(&self, rid: wz_session_core::wire_id::RequestId) {
        let (holds, send) = (Arc::clone(self.holds), self.send.clone());
        self.fires.stage(Box::new(move || {
            let due = holds
                .lock()
                .ok()
                .and_then(|mut holds| holds.release(WIRE_QUERIES, rid));
            if let Some(qos) = due {
                send(rid, qos);
            }
        }));
    }
}

#[cfg(feature = "query-queryable")]
impl<R: Runtime, S> wz_session_core::reply_stage::RequestFinals for ArrivingQueries<'_, R, S>
where
    S: Fn(wz_session_core::wire_id::RequestId, wz_session_core::sample::QosLevel)
        + Clone
        + Send
        + 'static,
{
    fn arrive(&mut self, rid: wz_session_core::wire_id::RequestId) -> bool {
        self.holds
            .lock()
            .is_ok_and(|mut holds| holds.arrive(WIRE_QUERIES, rid, 0))
    }

    fn owe_final(
        &mut self,
        rid: wz_session_core::wire_id::RequestId,
        qos: wz_session_core::sample::QosLevel,
    ) {
        if let Ok(mut holds) = self.holds.lock() {
            holds.owe(WIRE_QUERIES, rid, qos);
        }
        self.stage_release(rid);
    }

    fn close(&mut self, rid: wz_session_core::wire_id::RequestId) {
        if let Ok(mut holds) = self.holds.lock() {
            holds.close(WIRE_QUERIES, rid);
        }
    }

    fn forget(&mut self, rid: wz_session_core::wire_id::RequestId) {
        // Counted and owed in one take of the rows, as an owed Final is; it leaves as one does,
        // behind the handler jobs staged for the query.
        if let Ok(mut holds) = self.holds.lock() {
            holds.forget(WIRE_QUERIES, rid);
        }
        self.stage_release(rid);
    }
}

// R267 cascade — manual Clone impl avoids the derive(Clone) auto-added
// `R: Clone` + `T: Clone` bounds. Neither `Runtime` nor `TimeSource`
// requires `Clone` (instances are zero-sized or carry small handles,
// and all three fields are `Arc<...>` — `Arc<X>: Clone` for any `X`,
// so the inner mutex alias's and TimeSource impl's Clone-status are
// irrelevant). R311cw extends the bound set with `T: TimeSource` so
// `Session<R, T>` clones uniformly across both type parameters.
// R311nf — `where <Tp as TransportState>::Payload: Clone` replaces the
// old enum's hand-written cfg'd `Clone` match. Both concrete payloads
// satisfy it: the unicast `Arc<SessionLinkActions<R, T>>` is `Clone` for any
// inner; the multicast `MulticastPayload` derives `Clone` (its `tx` sender is
// `Clone`, and the no-`codec-push` form is field-less).
impl<R: SessionRuntime, T: TimeSource, Tp: TransportState<R, T>> Clone for Session<R, T, Tp>
where
    <Tp as TransportState<R, T>>::Payload: Clone,
{
    /// R2543 — ONE refcount bump where this used to clone nine fields.
    ///
    /// The `Payload: Clone` bound is KEPT even though this body no longer
    /// clones a payload: [`SessionInner`]'s own `Clone` needs it, and that is
    /// what the two by-value builders reach through `Arc::make_mut`. Dropping
    /// the bound here would move the error to those and say less.
    ///
    /// The two field comments this replaces said a clone must SHARE the node
    /// clock and the hold map rather than fork them. That is now true by
    /// construction rather than by each field's own `clone` -- every field is
    /// shared, because there is one `SessionInner` and all handles point at it.
    fn clone(&self) -> Self {
        Self(Arc::clone(&self.0))
    }
}

impl<R: SessionRuntime, T: TimeSource, Tp: TransportState<R, T>> Clone for SessionInner<R, T, Tp>
where
    <Tp as TransportState<R, T>>::Payload: Clone,
{
    /// The old `Session::clone` body, moved here unchanged. It is reached ONLY
    /// by `Arc::make_mut` in the by-value builders, and only when the handle is
    /// shared -- which is exactly when the old code would have forked too, so
    /// the semantics the builders see are the ones they always saw.
    fn clone(&self) -> Self {
        Self {
            local_delivery: self.local_delivery,
            reply_keys: self.reply_keys,
            local_stage_wake: self.local_stage_wake.clone(),
            transport: self.transport.clone(),
            observer: self.observer.clone(),
            declaration_order: self.declaration_order.clone(),
            // The count of the very observer shared above.
            local_live: self.local_live.clone(),
            querier_max_pending_queries: self.querier_max_pending_queries,
            #[cfg(all(feature = "transport-unicast", feature = "query-queryable"))]
            reply_bounds: self.reply_bounds,
            fires: self.fires.clone(),
            shared_half: self.shared_half.clone(),
            clock: self.clock.clone(),
            // An Arc bump, deliberately: a fork must SHARE the node clock, not
            // copy it (see the field doc).
            node_hlc: self.node_hlc.clone(),
            policy: self.policy,
            // Shared, for the same reason: a fork that copied the rows
            // would let one handle emit a terminator another still holds.
            #[cfg(feature = "query-queryable")]
            final_holds: self.final_holds.clone(),
            // Shared for the same reason, one step sharper: the map holds a
            // REFCOUNT, and a fork that copied it would let one handle emit an
            // Interest(Final) while the other still has publishers standing.
            #[cfg(all(feature = "session-matching", feature = "declare-interest"))]
            matching_interests: self.matching_interests.clone(),
            // R2690 — shared, and here the reason is the tightest of the three:
            // the cache is written by the dispatch SSOT and read by an admin
            // handler that was declared through a DIFFERENT handle. A fork that
            // copied it would leave the handler reading a vector nothing refreshes
            // any more, which reports an empty table exactly as convincingly as a
            // node with nothing declared.
            #[cfg(all(
                feature = "adminspace-introspection-handlers",
                feature = "adminspace-core"
            ))]
            admin_declarations: self.admin_declarations.clone(),
            // R2702 — SHARED for the same reason the line above is, and one step
            // stronger: a forked chain would let this clone keep enforcing a
            // policy that `set_interceptors` has already replaced on the other.
            #[cfg(feature = "access-acl")]
            interceptors_egress: self.interceptors_egress.clone(),
            #[cfg(feature = "access-acl")]
            egress_policy: self.egress_policy.clone(),
            #[cfg(all(
                feature = "declare-subscriber",
                feature = "declare-final",
                target_has_atomic = "64"
            ))]
            put_route: self.put_route.clone(),
            #[cfg(feature = "access-acl")]
            interceptors_ingress: self.interceptors_ingress.clone(),
            aggregation: self.aggregation.clone(),
            #[cfg(all(feature = "transport-unicast", feature = "declare-subscriber"))]
            aggregated_subscribers: self.aggregated_subscribers.clone(),
        }
    }
}

/// The subscriber declarations a session shares between the subscribers an aggregate holds,
/// keyed by the aggregate.
#[cfg(all(feature = "transport-unicast", feature = "declare-subscriber"))]
type AggregatedSubscriberTable = std::collections::HashMap<String, AggregatedSubscriber>;

/// One aggregate's declaration: how many subscribers stand on it, and the retraction its first
/// subscriber's announce returned.
#[cfg(all(feature = "transport-unicast", feature = "declare-subscriber"))]
struct AggregatedSubscriber {
    holders: usize,
    /// `None` while the first holder is still putting the declaration on the wire.
    retraction: Option<SubscriberRetraction>,
}

/// The retraction one subscriber under `aggregate` holds: it leaves the shared declaration, and
/// the last to leave retracts it. The table's lock is released before the declaration's own
/// retraction runs, which is called under the observer lock by a subscriber's teardown and must
/// not be called holding a lock a declare takes before the observer.
#[cfg(all(feature = "transport-unicast", feature = "declare-subscriber"))]
fn leave_aggregated_subscriber(
    table: Arc<std::sync::Mutex<AggregatedSubscriberTable>>,
    aggregate: String,
) -> SubscriberRetraction {
    Box::new(move || {
        let last = {
            let mut held = table
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let Some(entry) = held.get_mut(&aggregate) else {
                return;
            };
            if entry.holders > 1 {
                entry.holders -= 1;
                return;
            }
            held.remove(&aggregate).and_then(|entry| entry.retraction)
        };
        if let Some(mut retract) = last {
            retract();
        }
    })
}

/// R2702 — the per-message [`InterceptorContext`] for a SESSION's own egress,
/// the third implementation of that trait beside the two forwarders' face
/// contexts.
///
/// It borrows the transport's action bundle for the three session-derived
/// subject axes and carries the governed keyexpr ALREADY RESOLVED. That last
/// part is the difference from a face context and is deliberate: a forwarder
/// resolves inside `full_keyexpr` because it holds its alias table directly,
/// while a session's table lives under the observer lock, and resolving there
/// would mean holding the observer lock inside the chain lock. Pre-resolving
/// turns a nested pair into a sequential one. The cost is one `String` clone per
/// governed message on a session that HAS a policy installed; a session with no
/// policy never builds this at all.
/// The §5.16 egress verdict on one REPLY, asked from the action bundle's reply gate: a query's
/// `Response`, or a `Declare` that answers a peer's Interest with what this session holds.
///
/// A free function over the two things it needs, the egress chain and the bundle, because the
/// gate that calls it lives INSIDE the bundle and has to be `Send + Sync` without holding the
/// session (whose transport payload is not).
///
/// Replies are sent from inside the observer's own lock (its pending replies flush there), so
/// this must not take that lock, which `Session::acl_admits_on` does to read the peer's alias
/// table. A reply's key is the one the queryable (or the declaration answered) wrote: a
/// literal, or an id of OUR space (the link's own declarations, behind their own mutex), and
/// never the peer's, so the peer's table is not needed and an empty one stands in for it. A key that still does not resolve is denied, as
/// everywhere in the chain.
#[cfg(feature = "access-acl")]
fn acl_admits_reply_egress<R: SessionRuntime, T: TimeSource>(
    chain_slot: &Arc<<R as Runtime>::Mutex<crate::interceptor::InterceptorChain>>,
    actions: &Arc<wz_session_core::session_actions::SessionLinkActions<R, T>>,
    facts: &crate::interceptor::JudgedFacts<'_>,
) -> bool {
    if R::with_mutex_mut(chain_slot, |chain| chain.is_empty()) {
        return true;
    }
    let no_peer: hashbrown::HashMap<wz_session_core::wire_id::ExprId, String> =
        hashbrown::HashMap::new();
    // The tokio engine's links keep their own declarations, so the table is always lent; a key
    // with no table to resolve it against is denied as one that does not resolve.
    let keyexpr = actions
        .with_held_keyexprs(|ours| {
            crate::interceptor::keyexpr::resolve_governed_keyexpr_in(
                facts,
                wz_session_core::wireexpr_resolve::MappingSpaces::as_sent(ours, &no_peer),
            )
        })
        .flatten();
    let ctx = SessionAclContext { actions, keyexpr };
    R::with_mutex_mut(chain_slot, |chain| chain.admit(&ctx, facts).is_admitted())
}

/// The §5.16 verdict on one message of a GROUP, in either direction: the one body the egress
/// check of the session and the ingress gate the dispatcher holds both answer through, so the two
/// cannot disagree about the same message.
///
/// A group has no peer to ask, so the subject is the group's LINK and the message's key, nothing
/// more: [`GroupContext`](crate::interceptor::GroupContext) answers no zid and no user, which
/// under the chain's own rules means a rule scoped by either never applies, and a rule scoped by
/// `link_protocols` or `interfaces` applies when the link matches. A key that does not resolve to
/// a literal is denied, as everywhere in the chain.
///
/// Built where the group's reply gate (`new_multicast`) is, its one caller: a build that sends a
/// group an answer.
#[cfg(all(
    feature = "access-acl-multicast",
    feature = "codec-push",
    any(
        feature = "liveliness-token",
        feature = "declare-subscriber",
        all(feature = "query-queryable", feature = "codec-response-final")
    )
))]
fn acl_admits_group<R: SessionRuntime>(
    chain_slot: &Arc<<R as Runtime>::Mutex<crate::interceptor::InterceptorChain>>,
    link: &wz_session_core::link::LinkSubject,
    msg: &wz_session_core::network_message::NetworkMessage,
) -> bool {
    if R::with_mutex_mut(chain_slot, |chain| chain.is_empty()) {
        return true;
    }
    // A group's chain holds no QoS overwrite (upstream installs none on a multicast transport),
    // the one interceptor that reads the frame's reliability, so the gates that hand no frame
    // state none.
    acl_judges_group::<R>(
        chain_slot,
        link,
        &crate::interceptor::JudgedFacts::of_message(msg, true),
    )
}

/// [`acl_admits_group`] for the facts of a message the receive read, lent or whole: the ingress
/// gate's answer (the session's `ingress_gate`), with the same empty-chain fast path.
#[cfg(feature = "access-acl-multicast")]
fn acl_admits_group_facts<R: SessionRuntime>(
    chain_slot: &Arc<<R as Runtime>::Mutex<crate::interceptor::InterceptorChain>>,
    link: &wz_session_core::link::LinkSubject,
    facts: &crate::interceptor::JudgedFacts<'_>,
) -> bool {
    if R::with_mutex_mut(chain_slot, |chain| chain.is_empty()) {
        return true;
    }
    acl_judges_group::<R>(chain_slot, link, facts)
}

/// [`acl_admits_group`] for the facts of a message already read, past its empty-chain check.
#[cfg(feature = "access-acl-multicast")]
fn acl_judges_group<R: SessionRuntime>(
    chain_slot: &Arc<<R as Runtime>::Mutex<crate::interceptor::InterceptorChain>>,
    link: &wz_session_core::link::LinkSubject,
    facts: &crate::interceptor::JudgedFacts<'_>,
) -> bool {
    let ctx = crate::interceptor::GroupContext::of_facts(link, facts, &crate::interceptor_now);
    R::with_mutex_mut(chain_slot, |chain| chain.admit(&ctx, facts).is_admitted())
}

#[cfg(feature = "access-acl")]
struct SessionAclContext<'a, R: SessionRuntime, T: TimeSource> {
    actions: &'a Arc<wz_session_core::session_actions::SessionLinkActions<R, T>>,
    keyexpr: Option<String>,
}

#[cfg(feature = "access-acl")]
impl<R: SessionRuntime, T: TimeSource> crate::interceptor::InterceptorContext
    for SessionAclContext<'_, R, T>
{
    fn subject(&self) -> Option<wz_routing_graph::Zid> {
        crate::peer_identity::peer_zid_routing(self.actions)
    }

    // Lent by `actions` for the read — no interface-name clone per message,
    // exactly as the face contexts do it.
    fn with_link_subject(&self, read: &mut dyn FnMut(Option<&wz_session_core::link::LinkSubject>)) {
        self.actions.with_link_subject(read);
    }

    fn username(&self) -> Option<String> {
        self.actions.peer_acl_username()
    }

    // Already resolved, under a lock this context no longer holds. The facts are
    // ignored because there is exactly ONE message per context by construction —
    // `acl_admits_egress` builds a fresh one for each — and answering from a
    // stored value for a DIFFERENT message would be a silent lie, which is why
    // the field is not a cache and this context is not reused.
    fn full_keyexpr(&self, _facts: &crate::interceptor::JudgedFacts<'_>) -> Option<String> {
        self.keyexpr.clone()
    }

    // The process's interceptor clock, not the session's `TimeSource`: the group
    // context of the same chain reads that one, and a rate compares the two.
    fn now(&self) -> core::time::Duration {
        crate::interceptor_now()
    }
}

/// R2702 — a session is an [`InterceptorSink`](crate::interceptor::InterceptorSink),
/// so the typed `WzConfig` SSOT drives it through the SAME seam it drives a
/// forwarder through. No new configuration surface was needed for client-mode
/// enforcement; the seam was already abstract over its target and had exactly
/// one implementor.
#[cfg(feature = "access-acl")]
impl<R: SessionRuntime, T: TimeSource, Tp: TransportState<R, T>> crate::interceptor::InterceptorSink
    for Session<R, T, Tp>
where
    // The reply gate is held by the action bundle and called from whichever thread sends a
    // reply, so the bundle has to be shareable. A runtime whose bundle is not (a single-thread
    // one) takes no part in this impl rather than weakening the gate's bound.
    wz_session_core::session_actions::SessionLinkActions<R, T>: Send + Sync,
{
    fn set_interceptors(&self, config: crate::interceptor::InterceptorConfig) {
        // REPLACES, never appends — the seam's contract, and what makes a
        // re-drive idempotent. Each chain is rebuilt at a fresh version so any
        // keyexpr cache computed against the previous one compares unequal; the
        // session keeps no such cache today, and building at a version rather
        // than at zero is what keeps that true if it ever does.
        //
        // BOTH FLOWS, from one config, as the forwarders' twin does. The two
        // chains hold DIFFERENT enforcer instances — `build_chain` binds the ACL
        // enforcer to its flow and gives the downsampler its own timers — so
        // installing one and leaving the other empty is not "half configured",
        // it is a policy that silently governs one direction.
        //
        // A policy handed to a GROUP session that does not govern the group protects nothing
        // there. Upstream's own interceptors leave a multicast transport alone without a word,
        // which is how an operator comes to believe a group is covered by an ACL it is outside,
        // so this says it, once per install, and names the way to change it.
        #[cfg(feature = "access-acl-multicast")]
        let govern_multicast = self.policy.govern_multicast();
        #[cfg(not(feature = "access-acl-multicast"))]
        let govern_multicast = false;
        if let Some(notice) = crate::interceptor::group_policy_notice(
            Tp::acl_subject_source(&self.transport).is_none(),
            !config.is_inert(),
            govern_multicast,
        ) {
            log::warn!("{notice}");
        }
        // A GROUP session is governed only where its `govern-multicast` policy is on. Upstream
        // installs no interceptor on a multicast transport, so a config written for the node's
        // unicast sessions must leave a group's traffic alone unless the policy says otherwise; an
        // inert config here keeps both chains empty, which is the fast path and the flag staying
        // false.
        #[cfg(feature = "access-acl-multicast")]
        let config = if Tp::acl_group_link(&self.transport).is_some() && !govern_multicast {
            crate::interceptor::InterceptorConfig::default()
        } else {
            config
        };
        R::with_mutex_mut(&self.interceptors_egress, |chain| {
            let version = chain.version().wrapping_add(1);
            *chain =
                config.build_chain_versioned(crate::interceptor::InterceptorFlow::Egress, version);
            // Under the chain's own lock, so a put that reads the flag and a put that takes
            // the chain cannot disagree about which policy is current.
            self.egress_policy
                .store(!chain.is_empty(), std::sync::atomic::Ordering::Release);
        });
        // The replies this session sends leave through the action bundle, which has no chain of
        // its own: it is handed the verdict. WEAKLY, because the bundle lives inside the
        // session and a strong handle in it would keep the session alive for ever.
        if let Some(actions) = Tp::acl_subject_source(&self.transport) {
            let gate: Option<wz_session_core::session_actions::ReplyEgressGate> = if self
                .egress_policy
                .load(std::sync::atomic::Ordering::Acquire)
            {
                let chain = self.interceptors_egress.clone();
                let bundle = Arc::downgrade(actions);
                // A bundle that is gone has no reply left to send; deny is the safe answer.
                Some(Box::new(
                    move |reply: &crate::interceptor::JudgedFacts<'_>| {
                        bundle
                            .upgrade()
                            .is_some_and(|actions| acl_admits_reply_egress(&chain, &actions, reply))
                    },
                ))
            } else {
                None
            };
            actions.set_egress_reply_gate(gate);
        }
        R::with_mutex_mut(&self.interceptors_ingress, |chain| {
            let version = chain.version().wrapping_add(1);
            *chain =
                config.build_chain_versioned(crate::interceptor::InterceptorFlow::Ingress, version);
        });
    }
}

/// R311cq — explicit alias for the tokio-runtime-bound UNICAST Session.
/// R311nf dropped the bare-`Session` default-param ergonomic (the transport
/// typestate `Tp` has no safe default: a `Tp = Unicast` default would name a
/// `transport-unicast`-gated marker that is absent in a multicast-only build,
/// and the "defaults must be trailing" rule forbids a non-defaulted `Tp` after
/// the defaulted `R` / `T`). So the bare `Session` name no longer resolves;
/// call sites name the transport explicitly through this alias (unicast) or
/// [`TokioMulticastSession`] (multicast). Gated `transport-unicast` because it
/// names the `Unicast` marker; a future wz-runtime-coop surfaces its own
/// `CoopSession<C> = Session<CoopRuntime<C>, CoopTime<C>, Unicast>` alias.
#[cfg(feature = "transport-unicast")]
pub type TokioSession = Session<TokioRuntime, TokioTime, Unicast>;

/// R311nf — explicit alias for the tokio-runtime-bound MULTICAST Session (the
/// multicast counterpart of [`TokioSession`]). Gated `transport-multicast`.
/// A both-transport build exposes both aliases side by side; the typestate
/// keeps their surfaces disjoint (no `dispatch_iteration_event` on this one,
/// no `dispatch_multicast_iteration_event` on [`TokioSession`]).
#[cfg(feature = "transport-multicast")]
pub type TokioMulticastSession = Session<TokioRuntime, TokioTime, Multicast>;

// R311mn (Level B, B2) — the TRANSPORT-AGNOSTIC `Session` surface. These
// methods read the transport-independent fields (`observer` / `fires` /
// `clock`) without ever projecting the transport sum's unicast variant
// (no `self.actions()`, no `session_glue` type), so they compile in EVERY
// transport configuration — unicast-only, both, AND the new
// multicast-only build. They are split out of the (now `transport-unicast`-
// gated) big impl block below precisely so a multicast-only `Session` still
// exposes observer / clock / deferred-fire-drain / zid-dedup. The unicast
// publish / query / declare surface stays on the `Unicast` block.
//
// R311nf — the block is generic over the transport typestate
// `Tp: TransportState<R, T>`, so every method here compiles for BOTH a
// `Session<R, T, Unicast>` and a `Session<R, T, Multicast>`. The send seam
// (`send_network_message`) dispatches through `Tp::send_network_message` at
// compile time; the loopback / observer / clock / zid surface touches no
// transport payload at all.
impl<R: SessionRuntime, T: TimeSource, Tp: TransportState<R, T>> Session<R, T, Tp> {
    /// Say which link this session's face came in on: the rows of an application half several
    /// faces share are reached through this session's peer, and told to it, only when their links
    /// admit it (each kind's `with_links` option, [`SubscribeOptions::with_links`]). A session
    /// that is never told reads as a face with no slot, which only a row without a restriction
    /// admits.
    pub fn set_face_link(&self, face: wz_session_core::link_restriction::FaceLink) {
        R::with_mutex_mut(&self.observer, |observer| observer.set_face_link(face));
    }

    /// R311nb (Level B, B5b-2b tail) — publish a literal-keyexpr Sample. The
    /// single, TRANSPORT-AGNOSTIC publish SSOT: it supersedes BOTH the prior
    /// `transport-unicast` `publish` and the multicast-only
    /// `publish(keyexpr, payload)` (R311mo/mp), because neither leg needs to
    /// know the transport.
    ///
    /// * **Remote leg** (`codec-push`-gated): builds the Put / Del as a
    ///   transport-agnostic `NetworkMessage::Push` and hands it to
    ///   [`Self::send_network_message`] (the `_z_send_n_msg`-analogue send
    ///   seam), which runtime-dispatches to the owned transport — the unicast
    ///   `SessionLinkActions` `dispatch_push` + express batch-flush, or the
    ///   multicast TX channel the
    ///   [`drive_multicast_session`](crate::multicast_glue::drive_multicast_session)
    ///   loop drains. Fire-and-forget (the seam swallows a dead unicast link /
    ///   a closed multicast receiver). Routed only when
    ///   `opts.allowed_destination` allows remote; a build without `codec-push`
    ///   elides the leg entirely (loopback still runs) rather than `?`-aborting
    ///   on a `FeatureDisabled` reject.
    /// * **Local loopback leg** (`pubsub-allow-loop`-gated): builds the Sample
    ///   via `build_loopback_sample` (threading every `opts` metadata field —
    ///   timestamp / encoding / source_info / attachment / qos, R232), delivers
    ///   it in-process through
    ///   [`wz_session_core::pubsub::LocalSubscribers::local_publish`], then drains the
    ///   deferred-fire queue so the subscriber callbacks run on the caller
    ///   thread OUTSIDE the observer lock (R227+ / R311lh / R311lj). Routed only
    ///   when `opts.allowed_destination` allows local. A
    ///   `Locality::SessionLocal`/`Any` subscriber fires; a `Remote`-only one
    ///   is suppressed.
    ///
    /// Returns the number of loopback subscriber callbacks fired (0 when
    /// `allows_local()` is false, no subscriber matches, or `pubsub-allow-loop`
    /// is off). Wire-leg outcomes are fire-and-forget, not reported here.
    ///
    /// Mirrors zenoh-pico's `_z_write` (`vendor/zenoh-pico/src/net/primitives.c`
    /// 170-205): wire branch under `allows_remote()`, loopback under
    /// `allows_local()`, both under the `Locality::Any` default. The transport
    /// split lives in [`Self::send_network_message`], NOT at this API boundary —
    /// the north-star pico shape (build a `NetworkMessage`, call the one seam).
    pub fn publish(
        &self,
        keyexpr: &str,
        payload: &[u8],
        opts: PublishOptions,
    ) -> Result<usize, PublishError> {
        // R311y-item3 — the conduit band is derived from the SINGLE priority
        // source `opts.qos` (set via `PublishOptions::with_priority` / the raw
        // `with_qos`), so a prioritized publish rides the matching per-priority
        // conduit AND is observable as `Sample.priority` from ONE value (the
        // y226/y232 two-input unification — mirrors zenoh's single `QoSType`
        // driving both conduit-select and the carried ext). No QoS attached ->
        // `priority_band()` returns `Priority::DEFAULT`, byte-identical to the
        // pre-QoS single-conduit send (the base-publish contract at
        // `tests::multicast_publish_qos_stamps_band_base_publish_stays_default`).
        let band = opts.priority_band();
        self.publish_prioritized(keyexpr, payload, opts, band)
    }

    /// R311y232 (transport-qos ACTIVATION) / R311y-item3 — publish with an
    /// EXPLICIT conduit band `priority`. On a MULTICAST session that offered
    /// `is_qos` this rides the per-priority conduit + stamps the frame `ext_qos`
    /// (the WHOLE-SESSION finding it closed: the multicast send seam previously
    /// hard-coded `Priority::DEFAULT`, so a direct QoS-group publish egressed at
    /// DEFAULT); on the unicast transport the band reaches `dispatch_push`'s
    /// per-priority conduit; a non-QoS session / group clamps back to DEFAULT
    /// downstream, so this behaves exactly like [`Self::publish`] there.
    ///
    /// R311y-item3 — under `pubsub-qos` the explicit band is FOLDED into
    /// the single `opts.qos` source via
    /// [`PublishOptions::with_priority`](PublishOptions::with_priority) and the
    /// call delegates to [`Self::publish`], so the app-observable Push qos ext /
    /// loopback `Sample.priority` and the conduit band CANNOT diverge (closing
    /// the y226 two-input smell — `with_qos(low)` + `publish_qos(high)` no longer
    /// desyncs; the explicit band now wins for BOTH legs). Without
    /// `pubsub-qos` there is no observable qos byte to desync, so the band
    /// threads straight to the WIRE conduit (the transport-qos-only path this
    /// method exists for). The signature stays feature-independent
    /// (signature-stability rule) — only the internal routing branches.
    ///
    /// R311y314 — this doc said `pubsub-priority`, twice, and was FALSE from
    /// R311y307 onward: that round merged the priority/congestion/express trio
    /// into `pubsub-qos`, which is what the arm below actually gates. The claim
    /// "without `pubsub-priority` there is no observable qos byte" is refuted by
    /// a subset this repo BUILDS — Layer C1bi runs
    /// `--features transport-unicast,codec-push,pubsub-put,pubsub-allow-loop,pubsub-qos`,
    /// no `pubsub-priority`, and the whole byte rides. The alias only IMPLIES the
    /// gate; it is sufficient, never necessary. Recorded rather than silently
    /// corrected because R311y310-y312 rebuilt the §5.8 inventory reasons, the
    /// section prose and the proof axis and then declared the merge "consistent
    /// on all four legs" — while THIS rustdoc, cited by `pubsub-qos`'s own
    /// inventory reason as evidence of its gate, still asserted the semantics the
    /// merge dissolved. A merge moves the gate; the claims about it sit in prose
    /// no gate reads. Grep the OLD atom name everywhere, in the same round.
    pub fn publish_qos(
        &self,
        keyexpr: &str,
        payload: &[u8],
        opts: PublishOptions,
        priority: wz_session_core::qos::Priority,
    ) -> Result<usize, PublishError> {
        // R311y-item3 — fold into the single `opts.qos` source when the
        // observable qos byte exists, else thread the band directly to the
        // conduit. `publish` re-derives the identical band via `priority_band()`.
        #[cfg(feature = "pubsub-qos")]
        {
            self.publish(keyexpr, payload, opts.with_priority(priority))
        }
        #[cfg(not(feature = "pubsub-qos"))]
        {
            self.publish_prioritized(keyexpr, payload, opts, priority)
        }
    }

    /// R311y232 / R311y-item3 — the shared publish body behind [`Self::publish`]
    /// (band derived from `opts` via
    /// [`PublishOptions::priority_band`](PublishOptions::priority_band)) and
    /// [`Self::publish_qos`] (explicit band, folded into `opts` under
    /// `pubsub-qos` — R311y314; said `pubsub-priority`, an alias, pre-y307). Factored out so both entry points share the remote +
    /// loopback leg logic and only the frame band differs; the remote leg hands
    /// `priority` to [`Self::send_network_message_qos`].
    /// R311y818 — resolve the effective publish timestamp: the CALLER's if
    /// there is one, otherwise this node's own clock. zenoh's counterpart is
    /// the first statement of `resolve_put`:
    ///
    /// ```text
    /// // zenoh/src/api/session.rs:2129
    /// let timestamp = timestamp.or_else(|| self.runtime.new_timestamp());
    /// ```
    ///
    /// Three properties of that line are load-bearing and each has a test:
    ///
    /// 1. **`or_else`, not `Some(..)`.** A caller-supplied timestamp wins. The
    ///    advanced publisher sets one on every put precisely so a recovery
    ///    reply can re-stamp the identical identity, and overwriting it here
    ///    would break that.
    /// 2. **Role-gated, through the clock's absence.** `Runtime::new_timestamp`
    ///    (`net/runtime/mod.rs:296-297`) is
    ///    `self.state.hlc.as_ref().map(|hlc| hlc.new_timestamp())`, so a node
    ///    whose role does not timestamp publishes bare. wz inherits the whole
    ///    gate from [`NodeHlc::stamp`](crate::node_clock::NodeHlc::stamp)
    ///    returning `None` — off a router, and on every build without
    ///    `time-hlc`.
    /// 3. **Resolved ONCE, before either leg.** zenoh binds `timestamp` above
    ///    the `destination` branches and hands the SAME binding to the wire
    ///    `PushBody` (`:2133` / `:2151`) and to the session-local `DataInfo`
    ///    (`:2193`). Stamping each leg separately would mint two different
    ///    times for one publish.
    ///
    /// Called at the head of each of wz's publish bodies — the literal
    /// [`Self::publish_prioritized`], the aliased [`Self::publish_aliased`],
    /// and the SHM [`Self::publish_shm`]. zenoh needs one site because it
    /// resolves the wire expression INSIDE `resolve_put`; wz splits those forms
    /// into separate bodies, so the resolution is shared as this helper rather
    /// than restated. Idempotent, which is what lets `publish_shm` call it and
    /// then fall through to `publish`.
    ///
    /// `pubsub-timestamp`-gated: that feature is what makes the field reach
    /// either leg (`gated_timestamp`), so without it minting would take the
    /// clock's lock per publish to produce a value both consumers drop.
    fn resolve_publish_timestamp(&self, opts: &mut PublishOptions) {
        #[cfg(feature = "pubsub-timestamp")]
        if opts.timestamp.is_none() {
            opts.timestamp = self.node_hlc.stamp();
        }
        #[cfg(not(feature = "pubsub-timestamp"))]
        let _ = opts;
    }

    fn publish_prioritized(
        &self,
        keyexpr: &str,
        payload: &[u8],
        opts: PublishOptions,
        priority: wz_session_core::qos::Priority,
    ) -> Result<usize, PublishError> {
        self.publish_named(keyexpr, GroupKey::literal(keyexpr), payload, opts, priority)
    }

    /// [`Self::publish_prioritized`] with the key named on the wire as `wire`: by its literal,
    /// or by a declaration the far side holds and the rest of the key. `keyexpr` is the whole
    /// key either way, which the loopback leg delivers on.
    fn publish_named(
        &self,
        keyexpr: &str,
        wire: GroupKey<'_>,
        payload: &[u8],
        mut opts: PublishOptions,
        priority: wz_session_core::qos::Priority,
    ) -> Result<usize, PublishError> {
        // R311y818 — zenoh's `resolve_put` head: fill an absent timestamp from
        // this node's clock BEFORE either leg reads `opts`, so the wire Push
        // and the loopback Sample carry one value rather than two.
        self.resolve_publish_timestamp(&mut opts);
        // `priority` and `wire` are consumed only by the `codec-push` remote leg below; a
        // build without it (loopback-only) never reads the band or the wire name.
        #[cfg(not(feature = "codec-push"))]
        let _ = (priority, wire);
        // W3 — the remote wire leg is `codec-push`-gated (symmetric with the
        // `pubsub-allow-loop` loopback gate below). On a build without
        // `codec-push` the Push codec is statically absent, so the remote leg
        // is elided entirely and the loopback leg still runs. With `codec-push`
        // on, the only runtime reject is a payload/keyexpr that overflows the
        // declared codec capacity (`PublishError::ExceedsCapacity`).
        #[cfg(feature = "codec-push")]
        if opts.allowed_destination.allows_remote() {
            let reliable = opts.reliable_bool();
            let meta = opts.push_metadata();
            // R311mv (session review) — `express` is the SSOT projection on
            // `PushMetadata` (`meta.is_express()`); the seam gates its *effect*
            // on `transport-batching` (the unicast arm drains the open batch
            // window after an express send; the multicast arm ignores it — UDP
            // multicast has no batch window).
            let express = meta.is_express();
            // A plain Put (nothing but, at most, the QoS byte) is sent from the borrowed
            // text and bytes: the owned message below is a copy of each, a chain and a
            // `Box`, built to be encoded once and dropped. A transport with no such path, or a
            // session that rewrites what it originates (a routing namespace), answers `None`
            // and takes the owned one. The egress policy reads the owned message, so a session
            // that holds one takes it too; a session that does not keeps this path in a build
            // that can enforce (`Self::egress_policy_active`).
            let sent_plain = if opts.kind == SampleKind::Put
                && meta.is_plain_apart_from_qos()
                && !self.egress_policy_active()
            {
                match Tp::named_by(&self.transport, keyexpr, wire.mapping_id).and_then(|key| {
                    Tp::send_plain_put_qos(
                        &self.transport,
                        key,
                        payload,
                        meta.qos,
                        reliable,
                        express,
                        priority,
                    )
                }) {
                    Some(sent) => {
                        sent?;
                        true
                    }
                    None => false,
                }
            } else {
                false
            };
            if !sent_plain {
                // R311ms / R311nb — build the Put / Del as a `NetworkMessage::Push`
                // (the transport-agnostic outbound currency) and route it through
                // the [`Self::send_network_message`] seam, which runtime-dispatches
                // to the owned transport. The builder's `CodecError` maps to
                // `SendWireError::Codec` -> `ExceedsCapacity` via
                // `From<SendWireError> for PublishError`.
                let push = build_publish_push(opts.kind, keyexpr, wire, payload, &meta)?;
                self.send_network_message_qos(
                    wz_session_core::network_message::NetworkMessage::Push(Box::new(push)),
                    reliable,
                    express,
                    priority,
                )?;
            }
        }
        // R311cc — pubsub-allow-loop gates the local_publish loopback branch.
        // cfg-off short-circuits to 0 (only remote dispatch fires; the
        // `Locality::Any` default becomes effectively Remote-only). R311db —
        // observer access via the R::with_mutex_mut closure form (R311ct API).
        #[cfg(feature = "pubsub-allow-loop")]
        {
            let delivered =
                if opts.allowed_destination.allows_local() && self.has_local_subscriber(keyexpr) {
                    let sample = build_loopback_sample(keyexpr, payload, &opts);
                    let staging = self.local_delivery_staging();
                    let delivered = R::with_mutex_mut(&self.observer, |observer| {
                        observer.with_app(|app| {
                            wz_session_core::pubsub::LocalSubscribers::local_publish(
                                &mut *app.subscribers,
                                &mut (),
                                &sample.record(),
                            )
                        })
                    });
                    // R311lh / R311lj — drain the fires THIS publish staged (the
                    // loopback `local_publish`) so the local subscriber callbacks
                    // run synchronously on the caller thread, outside the observer
                    // lock, before `publish` returns. Gated on the local-delivery
                    // path (a Remote-only publish stages nothing). The
                    // observer-serialized take keeps a concurrent drive-loop batch
                    // atomic (R311lj).
                    //
                    // R311y554 — subject to the session's `LocalDeliveryDrain`: a
                    // host that forbids callbacks off its drive task stages here
                    // and the drive loop delivers. Ordering survives either way,
                    // because the queue is FIFO and this call stages before it
                    // returns.
                    self.drain_local_fires_if_inline(staging);
                    delivered
                } else {
                    0
                };
            Ok(delivered)
        }
        #[cfg(not(feature = "pubsub-allow-loop"))]
        {
            let _ = (keyexpr, payload, opts);
            Ok(0)
        }
    }

    /// R311mr (B5b-1) / R311ms (B5b-2) — the transport-dispatch SEND SEAM, the
    /// wz analogue of zenoh-pico's `_z_send_n_msg`
    /// (`zenoh-pico/src/transport/transport.c:29` — `switch (zt->_type)` over
    /// the unicast / multicast transport tag, called by every put / get /
    /// declare primitive in `src/net/primitives.c`). Takes a fully-built
    /// [`NetworkMessage`](wz_session_core::network_message::NetworkMessage) (the
    /// transport-agnostic outbound currency, pico's `_z_network_message_t`) plus
    /// the channel `reliable` flag and the batching `express` hint, and routes
    /// it to the owned transport's send path. The whole point is that the
    /// application API above it (`publish`, later query / declare / reply) stays
    /// transport-agnostic — it builds a `NetworkMessage` and calls this seam;
    /// the transport split lives HERE, not at every call site (the north-star
    /// pico shape, not a fallible `actions()` projection exposed everywhere).
    ///
    /// `express` mirrors pico `_z_send_n_msg`'s `cong_ctrl` arm: the UNICAST arm
    /// drains its open batch window after an express-flagged send (the
    /// `flush_batch_if_express` parity); the MULTICAST arm ignores it (UDP
    /// multicast is best-effort with no per-session batch window).
    ///
    /// B5b-2 scope: both arms now exist, but they never COEXIST in one build —
    /// the unicast arm is `transport-unicast`-gated and the multicast arm
    /// `all(transport-multicast, not(transport-unicast))`-gated, so the `match`
    /// is a degenerate single arm in every build (unicast in a unicast-only /
    /// both-transports build; multicast in a multicast-only build). Dropping
    /// the `not(transport-unicast)` gate so a both-transports build holds a
    /// multicast `Session` and the `match` runtime-dispatches is B5b-2b — that
    /// round also dismantles [`Self::actions`] across its remaining call sites
    /// (publish having moved here).
    ///
    /// Origination on the unicast arm is Push (publish) + Request (z_get, added
    /// R311mu / B5b-2b-2) + Declare (liveliness-token declare/undeclare, added
    /// R311mw / B5b-2b-3) + Interest (liveliness subscriber/get/final, added
    /// R311mx / B5b-2b-4); the remaining outbound variant (Response) migrates
    /// as its operations move onto the seam. The multicast
    /// arm stays Push-only and exposes only
    /// `publish` (the reply messages are emitted by the drive-loop
    /// [`MulticastReplySink`](crate::multicast_glue::MulticastReplySink), not
    /// this seam). A non-`Push` reaching the MULTICAST arm returns
    /// [`SendWireError::UnsupportedVariant`](wz_session_core::send_wire_error::SendWireError)
    /// — the one transport-variant mismatch the seam reports (a multicast
    /// session originates only Push); a build whose transport has no wire codec
    /// returns [`SendWireError::FeatureDisabled`] instead (the build-time codec
    /// elision, kept distinct from the variant mismatch per #3b). Both are
    /// honest no-emit rejects, never a panic. `SendWireError` is the SAME error
    /// the unicast `dispatch_*` family returns and lives ungated in
    /// `wz_session_core` (the `transport-unicast`-gated `session_glue` re-export
    /// is just a path), so the seam's `Result` is already transport-uniform.
    // R311nf — the send seam is now a thin forwarder to the typestate's
    // [`TransportState::send_network_message`]: the per-transport send body
    // lives in `session::transport` (one place each — the unicast
    // `SessionLinkActions` dispatch family, the multicast owned-message
    // push), and this agnostic method dispatches by type at compile time
    // (no runtime `match`, no `_ =>` arm, no transport-mismatch projection).
    // The gate is unchanged from R311nd — it pins the seam to exactly the
    // builds with a caller: the unicast publish + query + liveliness surface
    // (`any(codec-push, codec-request, codec-declare, declare-interest)`) and
    // the multicast publish (`all(transport-multicast, codec-push)`).
    #[cfg(any(
        all(
            feature = "transport-unicast",
            any(
                feature = "codec-push",
                feature = "codec-request",
                feature = "codec-declare",
                feature = "declare-interest"
            )
        ),
        all(feature = "transport-multicast", feature = "codec-push")
    ))]
    pub fn send_network_message(
        &self,
        msg: wz_session_core::network_message::NetworkMessage,
        reliable: bool,
        express: bool,
    ) -> Result<(), wz_session_core::send_wire_error::SendWireError> {
        // The §5.16 egress verdict, here as well as in `send_network_message_qos`: a query, a
        // declaration and a liveliness message leave through this seam and not through that one,
        // so a policy that was asked only of the prioritised publish was never asked of them. A
        // denied message is CONSUMED, as it is there: the caller sees a send that succeeded
        // and the peer sees nothing, which is what upstream's egress interceptor does at the
        // `Mux`.
        #[cfg(feature = "access-acl")]
        if !self.acl_admits_egress(&msg, reliable) {
            self.end_refused_ask(&msg);
            return Ok(());
        }
        // The QoS overwrite of the egress chain. The base seam sends at the default band; a
        // message whose rules name another is sent through the priority-carrying seam, which is
        // this one with the default band.
        #[cfg(all(feature = "access-acl", feature = "access-qos-overwrite"))]
        {
            let (msg, express, priority) = self.overwritten_egress(
                msg,
                reliable,
                express,
                wz_session_core::qos::Priority::DEFAULT,
            )?;
            Tp::send_network_message_qos(&self.transport, msg, reliable, express, priority)
        }
        #[cfg(not(all(feature = "access-acl", feature = "access-qos-overwrite")))]
        Tp::send_network_message(&self.transport, msg, reliable, express)
    }

    /// A query or a liveliness query that this session's egress chain refuses is ended for whoever
    /// asked, as upstream's multiplexer ends it, so that the asker does not wait out its timeout:
    /// the query gets the final of its own id and the liveliness query the final of its interest
    /// (`zenoh/src/net/primitives/mux.rs` @ `send declare final to avoid timeout on blocked interest`).
    #[cfg(feature = "access-acl")]
    fn end_refused_ask(&self, msg: &wz_session_core::network_message::NetworkMessage) {
        // Qualified in each arm: a build with neither `query-get` nor `liveliness-get` has no arm
        // that names the type, and an import then stands unused.
        match msg {
            #[cfg(all(feature = "transport-unicast", feature = "query-get"))]
            wz_session_core::network_message::NetworkMessage::Request(request) => {
                self.end_refused_leg(request.rid)
            }
            #[cfg(feature = "liveliness-get")]
            wz_session_core::network_message::NetworkMessage::Interest(interest) => {
                let interest_id = interest.interest_id;
                match self.local_delivery {
                    LocalDeliveryDrain::Caller => {
                        R::with_mutex_mut(&self.observer, |observer| {
                            observer.face().liveliness_gets.dispatch_final(interest_id)
                        });
                        self.drain_deferred_fires_settled();
                    }
                    LocalDeliveryDrain::DriveTask => {
                        let observer = self.observer.clone();
                        self.fires.stage(Box::new(move || {
                            R::with_mutex_mut(&observer, |observer| {
                                observer.face().liveliness_gets.dispatch_final(interest_id)
                            });
                        }));
                    }
                }
            }
            _ => {}
        }
    }

    /// R311y232 (transport-qos ACTIVATION) — the priority-carrying twin of
    /// [`Self::send_network_message`]: threads the caller's QoS band through the
    /// typestate's [`TransportState::send_network_message_qos`] to the owned
    /// transport. The base seam above is exactly `_qos` with
    /// [`Priority::DEFAULT`](wz_session_core::qos::Priority), so every existing
    /// caller stays byte-identical; only [`Self::publish_qos`] threads a
    /// non-DEFAULT band. On the MULTICAST transport this is what lets a direct
    /// prioritized `Session::publish_qos` select the per-priority conduit on a
    /// QoS group (before this the multicast arm hard-coded DEFAULT); a non-QoS
    /// session / group clamps back to DEFAULT downstream.
    #[cfg(any(
        all(
            feature = "transport-unicast",
            any(
                feature = "codec-push",
                feature = "codec-request",
                feature = "codec-declare",
                feature = "declare-interest"
            )
        ),
        all(feature = "transport-multicast", feature = "codec-push")
    ))]
    pub fn send_network_message_qos(
        &self,
        msg: wz_session_core::network_message::NetworkMessage,
        reliable: bool,
        express: bool,
        priority: wz_session_core::qos::Priority,
    ) -> Result<(), wz_session_core::send_wire_error::SendWireError> {
        let Some((msg, express, priority)) = self.egress_stage(msg, reliable, express, priority)?
        else {
            return Ok(());
        };
        Tp::send_network_message_qos(&self.transport, msg, reliable, express, priority)
    }

    /// The egress chain's part of a send that originates `msg` here: the message, the express
    /// flag and the band it goes with, or `None` for a message the chain consumed. The waiting
    /// send ([`Self::send_network_message_qos`]) and the one that does not wait
    /// (`Session::publish_probe`) both go through it, so a policy judges a message the same
    /// whichever of them sends it.
    #[cfg(any(
        all(
            feature = "transport-unicast",
            any(
                feature = "codec-push",
                feature = "codec-request",
                feature = "codec-declare",
                feature = "declare-interest"
            )
        ),
        all(feature = "transport-multicast", feature = "codec-push")
    ))]
    fn egress_stage(
        &self,
        msg: wz_session_core::network_message::NetworkMessage,
        reliable: bool,
        express: bool,
        priority: wz_session_core::qos::Priority,
    ) -> Result<
        Option<(
            wz_session_core::network_message::NetworkMessage,
            bool,
            wz_session_core::qos::Priority,
        )>,
        wz_session_core::send_wire_error::SendWireError,
    > {
        // §5.16 EGRESS — the local-origin admission point, and the seam whose
        // absence `access-acl`'s residual named. A denied message is CONSUMED,
        // not errored: upstream's egress interceptor returns false at the `Mux`
        // and the message is simply not written, so a publisher on a face whose
        // policy denies it sees a successful publish and no wire traffic. wz's
        // own forwarders do the same on the relay path, and a session that
        // reported an `Err` here would be the one place in this tree where a
        // denial is distinguishable from a delivery the network dropped.
        #[cfg(feature = "access-acl")]
        if !self.acl_admits_egress(&msg, reliable) {
            self.end_refused_ask(&msg);
            return Ok(None);
        }
        // The QoS overwrite of the egress chain: the message is sent with the QoS the rules give
        // it, at the band and express flag that QoS names.
        #[cfg(all(feature = "access-acl", feature = "access-qos-overwrite"))]
        let (msg, express, priority) = self.overwritten_egress(msg, reliable, express, priority)?;
        #[cfg(not(all(feature = "access-acl", feature = "access-qos-overwrite")))]
        let _ = reliable;
        Ok(Some((msg, express, priority)))
    }

    /// Whether this session holds an egress policy, so a Put it sends must be judged on the
    /// owned message. One atomic read, and a constant `false` in a build that cannot enforce
    /// one, so the fast sends cost the sessions that have none nothing.
    #[inline]
    fn egress_policy_active(&self) -> bool {
        #[cfg(feature = "access-acl")]
        {
            self.egress_policy
                .load(std::sync::atomic::Ordering::Acquire)
        }
        #[cfg(not(feature = "access-acl"))]
        {
            false
        }
    }

    /// transport-shm -- put one Push that carries `payload`'s DESCRIPTOR on the wire, built by
    /// `build` from the descriptor and the options' metadata. The remote leg of every SHM
    /// publish, whatever its key and whichever transport carries it: a link, or a group.
    #[cfg(all(feature = "transport-shm", feature = "codec-push"))]
    fn send_shm_descriptor<B, E>(
        &self,
        payload: &dyn wz_shm_host::shm_buffer::ShmPublishable,
        opts: &PublishOptions,
        build: B,
    ) -> Result<(), PublishError>
    where
        B: FnOnce(
            &wz_session_core::extshm::ShmDescriptor,
            &wz_session_core::metadata::PushMetadata,
        ) -> Result<wz_session_core::wire::PushOwned, E>,
        E: Into<wz_session_core::send_wire_error::SendWireError>,
    {
        let meta = opts.push_metadata();
        // R3038 -- SERIALIZING THE DESCRIPTOR TAKES A REFERENCE FOR THE
        // RECEIVER, as it does upstream, and the receiver's resolver gives it
        // back. The guard returns it if the frame does not build or the send
        // refuses, so the count is only left raised for a frame that left.
        let wire = payload.reserve();
        let push = build(&wire.descriptor(), &meta)
            .map_err(Into::<wz_session_core::send_wire_error::SendWireError>::into)?;
        // R311y-item3 — route the SHM descriptor leg through the QoS send
        // seam with the band derived from the SINGLE `opts.qos` source, so a
        // prioritized zero-copy publish rides the matching per-priority
        // conduit like `Self::publish` (was `send_network_message` = hard
        // DEFAULT conduit — the last split literal-publish surface, which
        // already carried the observable qos ext + `express` but pinned the
        // conduit to DEFAULT). The `_qos` seam is present under this
        // `codec-push` leg (same gate `publish` uses).
        self.send_network_message_qos(
            wz_session_core::network_message::NetworkMessage::Push(Box::new(push)),
            opts.reliable_bool(),
            meta.is_express(),
            opts.priority_band(),
        )?;
        wire.commit();
        Ok(())
    }

    /// Whether a Put on this session may be sent from borrowed bytes: nothing judges it (an
    /// egress policy reads the owned message) and nothing rewrites its key on the way out (a
    /// routing namespace prefixes the owned message's). The question a caller of
    /// `publish_plain_declared` asks before it takes that road.
    pub fn plain_put_lane_open(&self) -> bool {
        !self.egress_policy_active() && !Tp::rewrites_originated_keys(&self.transport)
    }

    /// R2702 — whether the §5.16 egress chain admits `msg`, sent on a frame of the given
    /// reliability, from THIS session. The verdict body is shared with the ingress twin; see
    /// [`Self::acl_admits_on`]. A session with no egress policy reads nothing of the message.
    #[cfg(feature = "access-acl")]
    fn acl_admits_egress(
        &self,
        msg: &wz_session_core::network_message::NetworkMessage,
        reliable: bool,
    ) -> bool {
        if !self.egress_policy_active() {
            return true;
        }
        self.acl_admits_on(
            &self.interceptors_egress,
            &crate::interceptor::JudgedFacts::of_message(msg, reliable),
            crate::interceptor::InterceptorFlow::Egress,
        )
    }

    /// The ingress chain's answer for the message of `facts`: refused by an interceptor, handed
    /// with the QoS the chain gives it, or handed as it is. The admission the one receive walk asks
    /// of a host that judges ([`wz_session_core::driver_loop::EventSink::admit`]).
    #[cfg(feature = "access-acl")]
    pub fn admit_ingress_facts(
        &self,
        facts: &crate::interceptor::JudgedFacts<'_>,
    ) -> wz_session_core::driver_loop::Admission {
        if !self.acl_admits_on(
            &self.interceptors_ingress,
            facts,
            crate::interceptor::InterceptorFlow::Ingress,
        ) {
            return wz_session_core::driver_loop::Admission::Drop;
        }
        #[cfg(feature = "access-qos-overwrite")]
        if let Some(qos) = self.overwritten_qos_on(
            &self.interceptors_ingress,
            facts,
            crate::interceptor::InterceptorFlow::Ingress,
        ) {
            return wz_session_core::driver_loop::Admission::DeliverWith(qos);
        }
        wz_session_core::driver_loop::Admission::Deliver
    }

    /// The verdict body BOTH flows share, so the two cannot answer differently
    /// about the same message for any reason other than the chain they were
    /// given. The flow lives in the chain — `build_chain` binds each enforcer to
    /// it — which is why this takes a chain rather than a flow.
    ///
    /// The fast path is first and is the whole path for every build that
    /// configures no policy: an empty chain admits, and nothing below it runs —
    /// no context, no keyexpr resolution, no second lock. That mirrors the
    /// forwarders' `chain.is_empty()` guard.
    ///
    /// ⚠ THE TWO LOCKS ARE SEQUENTIAL, NEVER NESTED, and this is the ordering
    /// decision rather than an accident of writing. The keyexpr resolver reads
    /// the peer alias table under the OBSERVER lock; the verdict reads the chain
    /// under the ACL lock. Resolving first and carrying only the answer means
    /// the observer lock is released before the chain lock is taken, so a
    /// subscriber callback that re-enters a session API cannot meet a held ACL
    /// lock, and a `set_interceptors` cannot meet a held observer lock.
    #[cfg(feature = "access-acl")]
    fn acl_admits_on(
        &self,
        chain_slot: &Arc<<R as Runtime>::Mutex<crate::interceptor::InterceptorChain>>,
        facts: &crate::interceptor::JudgedFacts<'_>,
        flow: crate::interceptor::InterceptorFlow,
    ) -> bool {
        let empty = R::with_mutex_mut(chain_slot, |chain| chain.is_empty());
        if empty {
            return true;
        }
        // No authenticated peer on this transport means no peer subject to govern by,
        // and a multicast session is the case that answers `None`. See
        // `TransportState::acl_subject_source`. A group that the host governs still has its
        // link and its keys, and is judged by those; any other transport without a peer is
        // admitted, as upstream does.
        let Some(actions) = Tp::acl_subject_source(&self.transport) else {
            #[cfg(feature = "access-acl-multicast")]
            if let Some(link) = Tp::acl_group_link(&self.transport) {
                return acl_judges_group::<R>(chain_slot, link, facts);
            }
            return true;
        };
        // FIRST lock: the alias tables, for the governed keyexpr. Released here.
        let keyexpr = self.governed_keyexpr(actions, facts, flow);
        let ctx = SessionAclContext { actions, keyexpr };
        // SECOND lock: the chain. The context holds no lock of its own.
        R::with_mutex_mut(chain_slot, |chain| chain.admit(&ctx, facts).is_admitted())
    }

    /// The literal key the message of `facts` names on this session's link, in the direction
    /// `flow`, or `None` when it names none the session can resolve.
    ///
    /// Which table answers which mapping bit depends on who SENT the message. An inbound
    /// message was sent by the peer: its `M=1` is the peer's table and its `M=0` is ours. An
    /// outbound message was sent by us: its `M=1` is OUR table (the ids this node declared,
    /// which every put on a declared publisher carries) and its `M=0` the peer's. Reading
    /// our own ids out of the peer's table is not a harmless miss: an unresolved governed key
    /// is DENIED, so an egress policy refused every put on a declared key, whether the
    /// policy named that key or not.
    ///
    /// Takes the observer lock and releases it before returning, which is the ordering the
    /// callers depend on (see [`Self::acl_admits_on`]).
    #[cfg(feature = "access-acl")]
    fn governed_keyexpr(
        &self,
        actions: &Arc<wz_session_core::session_actions::SessionLinkActions<R, T>>,
        facts: &crate::interceptor::JudgedFacts<'_>,
        flow: crate::interceptor::InterceptorFlow,
    ) -> Option<String> {
        R::with_mutex_mut(&self.observer, |obs| {
            let spaces = obs.face_ref().subscribers.mapping_spaces();
            let peer = spaces.peer();
            match flow {
                crate::interceptor::InterceptorFlow::Ingress => {
                    crate::interceptor::keyexpr::resolve_governed_keyexpr_in(
                        facts,
                        spaces.with_own_space(&**actions),
                    )
                }
                crate::interceptor::InterceptorFlow::Egress => actions
                    .with_held_keyexprs(|ours| {
                        crate::interceptor::keyexpr::resolve_governed_keyexpr_in(
                            facts,
                            wz_session_core::wireexpr_resolve::MappingSpaces::as_sent(ours, &peer),
                        )
                    })
                    .flatten(),
            }
        })
    }

    /// The QoS the message of `facts` should leave this session's chain `chain_slot` with, or
    /// `None` when no rule changes it. The twin of [`Self::acl_admits_on`] for the interceptor
    /// that rewrites: the same
    /// fast path (a chain with no rewriter takes no lock past the first), the same two sequential
    /// locks, the same context. A multicast transport answers none, as upstream installs no QoS
    /// overwrite on a group.
    #[cfg(all(feature = "access-acl", feature = "access-qos-overwrite"))]
    fn overwritten_qos_on(
        &self,
        chain_slot: &Arc<<R as Runtime>::Mutex<crate::interceptor::InterceptorChain>>,
        facts: &crate::interceptor::JudgedFacts<'_>,
        flow: crate::interceptor::InterceptorFlow,
    ) -> Option<wz_session_core::sample::QosLevel> {
        if !R::with_mutex_mut(chain_slot, |chain| chain.overwrites_qos()) {
            return None;
        }
        let actions = Tp::acl_subject_source(&self.transport)?;
        let keyexpr = self.governed_keyexpr(actions, facts, flow);
        let ctx = SessionAclContext { actions, keyexpr };
        R::with_mutex_mut(chain_slot, |chain| chain.overwritten_qos(&ctx, facts))
    }

    /// `msg` as this session sends it: the message with the QoS its egress chain gives it, and the
    /// band and express flag that QoS names. A message no rule changes is returned as it came. A
    /// chain with no room for the QoS is the error of the send, which does not go on.
    #[cfg(all(feature = "access-acl", feature = "access-qos-overwrite"))]
    fn overwritten_egress(
        &self,
        mut msg: wz_session_core::network_message::NetworkMessage,
        reliable: bool,
        express: bool,
        priority: wz_session_core::qos::Priority,
    ) -> Result<
        (
            wz_session_core::network_message::NetworkMessage,
            bool,
            wz_session_core::qos::Priority,
        ),
        wz_session_core::send_wire_error::SendWireError,
    > {
        let overwritten = self.overwritten_qos_on(
            &self.interceptors_egress,
            &crate::interceptor::JudgedFacts::of_message(&msg, reliable),
            crate::interceptor::InterceptorFlow::Egress,
        );
        match overwritten {
            Some(qos) => {
                crate::interceptor::qos_overwrite::apply_qos(&mut msg, qos)
                    .map_err(wz_session_core::send_wire_error::SendWireError::Codec)?;
                Ok((msg, qos.is_express(), qos.priority()))
            }
            None => Ok((msg, express, priority)),
        }
    }

    /// Borrow the observer handle. Application code registers
    /// callbacks on the contained registries through this — typically
    /// `session.observer().lock().unwrap().with_app(|app| app.subscribers.register(...))?`
    /// (the table refuses a registration past its quota) on the AP
    /// profile (where `R::Mutex<T>` resolves to
    /// `std::sync::Mutex<T>`); generic-R callers must route through
    /// [`wz_runtime_core::Runtime::with_mutex_mut`] instead since the
    /// `Runtime` trait does not expose a direct `.lock()` method
    /// across profiles.
    pub fn observer(&self) -> &Arc<<R as Runtime>::Mutex<ApplicationLayerObserver>> {
        &self.observer
    }

    /// R311kz — drain the deferred-fire queue, running every staged
    /// listener callback (matching listeners, the R311lc decl
    /// listeners, and the R311lg data-plane callbacks — liveliness
    /// samples + z_get reply/final) OUTSIDE the observer mutex (the
    /// F-6 deferred-fire contract). The drive-loop dispatch site calls
    /// this once per iteration event, AFTER its `observer` lock scope
    /// ends:
    ///
    /// ```text
    /// { observer.lock().dispatch(event, &actions); }  // lock dropped
    /// session.drain_deferred_fires();                 // callbacks run free
    /// ```
    ///
    /// The callbacks may therefore re-enter any observer-locking
    /// session API — `get_matching_status`, declares, further listener
    /// registration, even their own `MatchingListener::undeclare` —
    /// without self-deadlocking. Fires staged BY a running callback are
    /// drained in the same call (the queue loops until empty). Returns
    /// the number of callbacks run.
    ///
    /// An undrained queue delays fires until the next drain; it never
    /// drops them — but a dispatch site that never drains starves every
    /// deferred listener, so any custom drive closure that dispatches
    /// this session's observer MUST pair it with a drain.
    ///
    /// R311lh — unconditional body (no more feature-union fork): the
    /// always-compiled subscriber plane defers, so a deferred sink can
    /// exist in every feature subset of this host-only crate and the
    /// queue field is always present.
    ///
    /// R311lm — delegates to the single serialized drain SSOT
    /// ([`wz_session_core::deferred_fire::DeferredFireQueue::drain`]),
    /// passing the observer mutex as the serializer. The discipline that
    /// closes the Finding-A Reply-before-Final hazard (R311li review,
    /// R311lj fix) — take each batch under the observer lock so a take
    /// observes only whole staging windows — now lives THERE, enforced
    /// structurally: `take_batch` is `pub(crate)`, so `drain` is the only
    /// representable way to empty the queue and an auxiliary drainer (a
    /// query-tail / publish / sweep drain) physically cannot `mem::take`
    /// a half-staged window. Jobs run OUTSIDE the lock (the lock-free
    /// callback invariant), so a callback may re-enter any
    /// observer-locking session API; the drain loops until empty.
    ///
    /// MUST be called with the observer lock RELEASED (the standing
    /// drain-after-dispatch contract); calling it while holding the
    /// observer lock self-deadlocks on the first take.
    pub fn drain_deferred_fires(&self) -> usize {
        // Nothing staged runs no callback, so the thread is not counted inside a drain for it,
        // and the queue's count is the one word read.
        if self.fires.is_empty() {
            return 0;
        }
        let _draining = Draining::enter();
        match &self.shared_half {
            Some(half) => self.fires.drain_under(&**half),
            None => self.fires.drain(&self.observer),
        }
    }

    /// Open the staging of a registration this thread is about to make through this session, to
    /// be handed to [`Self::drain_registration_fires`] once the host's own locks are let go of.
    /// On a session over a shared application half ([`Self::over_shared_half`]) what the
    /// registration stages until then is kept apart from what the faces' drives stage on the
    /// half's one queue; on a session alone it marks nothing.
    pub fn registration_staging(&self) -> RegistrationStaging<R> {
        if self.shared_half.is_some() {
            RegistrationStaging::open(&self.fires)
        } else {
            RegistrationStaging { own: None }
        }
    }

    /// Run the fires a registration staged on the registering thread (`staging`, opened before
    /// it with [`Self::registration_staging`]). On a session over a shared half: those fires and
    /// none other, so a face's batch staged beside them is never run inside the registering call
    /// and the call waits for no face's batch. On a session alone, as the policy of the session
    /// has the staging calls of a host do: settled under [`LocalDeliveryDrain::Caller`], which
    /// promises the callback has run when the registration returns, and as before under
    /// [`LocalDeliveryDrain::DriveTask`], whose host may be holding a lock the drive task's
    /// callbacks want. A host that registers or retires a row of the half through one session
    /// calls it once its own locks are let go of, so that the matching listeners the row moved
    /// are told before the call returns.
    pub fn drain_registration_fires(&self, staging: RegistrationStaging<R>) -> usize {
        let own = staging.finish();
        match (&self.shared_half, self.local_delivery) {
            (Some(_), _) => own,
            (None, LocalDeliveryDrain::Caller) => self.drain_deferred_fires_settled(),
            (None, LocalDeliveryDrain::DriveTask) => self.drain_deferred_fires(),
        }
    }

    /// [`Self::drain_deferred_fires`] for a call that must not return before the fires it staged
    /// have run, the guarantee of [`LocalDeliveryDrain::Caller`]: the drive loop drains the same
    /// queue, and when it takes the batch first the caller finds the queue empty while its fires
    /// are still being run, so a plain drain returns early. This waits for the batches taken
    /// before the caller's own take found nothing.
    ///
    /// A call made from a callback that a drain is running does not wait: it is part of one of
    /// those batches and would wait for itself, and the callbacks of the other batches may be
    /// parked behind it by their cells.
    pub fn drain_deferred_fires_settled(&self) -> usize {
        let nested = Draining::active();
        let (fired, mark) = {
            let _draining = Draining::enter();
            match &self.shared_half {
                Some(half) => self.fires.drain_marked_under(&**half),
                None => self.fires.drain_marked(&self.observer),
            }
        };
        if !nested {
            let mut waited = 0u32;
            while !self.fires.is_settled(mark) {
                waited += 1;
                if waited < 64 {
                    std::thread::yield_now();
                } else {
                    std::thread::sleep(std::time::Duration::from_micros(100));
                }
            }
        }
        fired
    }

    /// R311y554 — adopt a [`LocalDeliveryDrain`] policy for this session.
    ///
    /// Consuming builder rather than a setter because the policy is a
    /// construction-time property of the host: `Session::new` has upwards of a
    /// hundred call sites and none of them should have to name a default, while
    /// the one host that needs the non-default gets it in the same expression
    /// that builds the session.
    #[must_use]
    pub fn with_local_delivery_drain(mut self, drain: LocalDeliveryDrain) -> Self
    where
        <Tp as TransportState<R, T>>::Payload: Clone,
    {
        // R2543 — `make_mut` rather than a field write, because the handle is
        // now shared. It forks ONLY when another handle exists, which is the
        // case the old value struct forked too (`base.clone().with_…()` in the
        // session tests is a real call site of exactly that shape), so this
        // reproduces the previous semantics instead of changing them.
        Arc::make_mut(&mut self.0).local_delivery = drain;
        self
    }

    /// This session as one face of a node whose faces share `half`: its deferred fires are staged
    /// on the half's one queue and drained under the half's lock, so what any face's dispatch
    /// stages is run in the half's order by whichever face drains.
    ///
    /// For a session made over an observer opened on the same half
    /// ([`ApplicationLayerObserver::sharing`] over [`SharedHalf::lock`]), before anything is
    /// registered on it: a sink takes its queue when it is registered.
    ///
    /// [`SharedHalf::lock`]: crate::observer::SharedHalf::lock
    #[must_use]
    pub fn over_shared_half(mut self, half: &crate::observer::SharedHalf<R>) -> Self
    where
        <Tp as TransportState<R, T>>::Payload: Clone,
    {
        let inner = Arc::make_mut(&mut self.0);
        inner.fires = half.fires().clone();
        inner.shared_half = Some(half.lock());
        self
    }

    /// Whether this session is one face of a node whose faces share an application half
    /// ([`Self::over_shared_half`]).
    pub fn shares_application_half(&self) -> bool {
        self.shared_half.is_some()
    }

    /// This session's [`LocalDeliveryDrain`] policy.
    pub fn local_delivery_drain(&self) -> LocalDeliveryDrain {
        self.local_delivery
    }

    /// Read which reply keys a query accepts in `dialect`, the one of the API this session is
    /// opened through: its gets, its liveliness snapshots and its queryables' replies alike. A
    /// construction-time property of the host, as [`Self::with_local_delivery_drain`] is; zenoh's
    /// reading until one is stated.
    #[must_use]
    pub fn with_reply_keys(
        mut self,
        dialect: wz_session_core::reply_acceptance::ReplyKeyDialect,
    ) -> Self
    where
        <Tp as TransportState<R, T>>::Payload: Clone,
    {
        Arc::make_mut(&mut self.0).reply_keys = dialect;
        self
    }

    /// How this session reads which reply keys a query accepts ([`Self::with_reply_keys`]).
    pub fn reply_keys(&self) -> wz_session_core::reply_acceptance::ReplyKeyDialect {
        self.reply_keys
    }

    /// R2932 — hand a [`LocalDeliveryDrain::DriveTask`] session the `Notify`
    /// its drive loop waits on, so every loopback publish that stages a fire
    /// wakes it — including publishes the host did not make itself. See the
    /// `local_stage_wake` field. Ignored under [`LocalDeliveryDrain::Caller`],
    /// where the publishing call drains before it returns.
    #[must_use]
    pub fn with_local_stage_wake(mut self, wake: Arc<tokio::sync::Notify>) -> Self
    where
        <Tp as TransportState<R, T>>::Payload: Clone,
    {
        Arc::make_mut(&mut self.0).local_stage_wake = Some(wake);
        self
    }

    /// Whether a staged fire is waiting for a drain.
    ///
    /// The wake-arm companion to [`LocalDeliveryDrain::DriveTask`]: a host that
    /// defers the drain to its drive task asks this to decide whether the loop
    /// is due to iterate NOW rather than at its next keepalive tick. Cheap (a
    /// queue length read), and truthful in both directions — an empty queue
    /// arms nothing, so a session that never publishes locally pays nothing and
    /// the loop cannot hot-spin on a queue it has already emptied.
    pub fn has_pending_fires(&self) -> bool {
        !self.fires.is_empty()
    }

    /// Drop a pending get's reply registration before its Final arrives,
    /// answering whether one was there to drop.
    ///
    /// R311y575 — the CANCELLATION seam. pico's cancellation token runs
    /// `_z_cancel_pending_query`, which is exactly
    /// `_z_unregister_pending_query(zn, qid)`
    /// (`vendor/zenoh-pico/src/session/query.c:290-298`), so a cancelled get is
    /// not a special delivery state: the pending entry simply stops existing.
    /// Dropping it drops the sink, and dropping the sink is already this tree's
    /// completion signal on every other path (a real Final, a timeout sweep, a
    /// face death), so cancellation reuses the mechanism rather than adding a
    /// fourth one.
    ///
    /// Idempotent, and truthful about it: `false` means the rid was never
    /// registered or has already completed, which is a cancel that arrived after
    /// the get finished — a race the caller cannot prevent and must not treat as
    /// an error. Upstream answers the same way (its `_z_unregister_pending_query`
    /// on an absent qid is a no-op).
    ///
    /// The C `drop(context)` of a cancelled get therefore runs on the CANCELLING
    /// thread and inside the observer lock, which is the same shape the
    /// register→emit rollback in [`Self::query`] already has. Named because it is
    /// a real constraint on what a drop handler may do, not because it is new
    /// here.
    ///
    /// Ungated: `observer.replies` is an unconditional field
    /// (`wz-session-core/src/observer.rs:306`) and this method names nothing
    /// else, so gating it on `query-get` would only make the C ABI's own
    /// cancellation plane vanish on a feature subset that still compiles the
    /// token type.
    pub fn cancel_pending_query(&self, rid: wz_session_core::wire_id::RequestId) -> bool {
        R::with_mutex_mut(&self.observer, |observer| {
            observer.face().replies.unregister(rid)
        })
    }

    /// The link of this session is gone: end every query still pending on it as a final from the
    /// wire would, and run the callbacks that this stages (outside the observer lock), returning
    /// how many it ended.
    ///
    /// A query pending on a link that is down has nobody to end it. The remote cannot send its
    /// final, and the deadline sweep belongs to the drive loop of the link, which has stopped; the
    /// entry keeps the callback of the get, and the handle that cancels the leg keeps this
    /// session, so the two hold one another and the get waits for ever for a drop that cannot
    /// come ([`wz_session_core::reply::ReplyRegistry::finish_all`]).
    pub fn end_pending_queries(&self) -> usize {
        let ended = R::with_mutex_mut(&self.observer, |observer| {
            observer.face().replies.finish_all()
        });
        if ended > 0 {
            self.drain_deferred_fires();
        }
        ended
    }

    /// The liveliness twin of [`Self::cancel_pending_query`] — drop a pending
    /// liveliness snapshot get by the interest id [`Self::liveliness_get`]
    /// returned.
    ///
    /// A separate method rather than one that takes "an id" because the two ids
    /// come from DIFFERENT allocators (`alloc_next_request_id` vs
    /// `alloc_next_interest_id`) and land in different registries; a single
    /// entry point would silently accept a request id and unregister nothing.
    /// Upstream keeps them apart for the same reason — liveliness has its own
    /// `_z_liveliness_pending_query_register_cancellation`
    /// (`vendor/zenoh-pico/src/net/liveliness.c:284-310`).
    /// Type-ungated and `false` on a `liveliness-get`-off build, matching the
    /// Result-form discipline [`Self::liveliness_get`] itself uses: the registry
    /// field is `liveliness-get`-gated
    /// (`wz-session-core/src/observer.rs:288`), but the C ABI that calls this
    /// compiles on every feature subset, so gating the method would make the
    /// caller carry a `cfg` for a plane whose own entry point does not.
    /// `false` is the honest answer there — nothing was registered, so nothing
    /// was cancelled.
    pub fn cancel_pending_liveliness_get(&self, interest_id: u64) -> bool {
        #[cfg(feature = "liveliness-get")]
        {
            R::with_mutex_mut(&self.observer, |observer| {
                observer.face().liveliness_gets.unregister(interest_id)
            })
        }
        #[cfg(not(feature = "liveliness-get"))]
        {
            let _ = interest_id;
            false
        }
    }

    /// Whether a subscriber of THIS session would receive a local publish on
    /// `keyexpr`.
    ///
    /// The loopback leg asks it first: a publish that no local subscriber
    /// matches has nothing to deliver, so it builds no sample (a copy of the
    /// payload and of the key), stages no fire and wakes no drive loop. Most
    /// publishers have no subscriber in their own process, and without the
    /// question each of their messages paid for all three. It is the registry's
    /// own prediction of `local_publish`, which its tests hold to the delivery.
    ///
    /// `pubsub-allow-loop`-gated for the reason of
    /// `drain_local_fires_if_inline`, whose callers it shares.
    #[cfg(feature = "pubsub-allow-loop")]
    fn has_local_subscriber(&self, keyexpr: &str) -> bool {
        // A session whose `local-subscriber` policy is off delivers to none of its own, as
        // zenoh-pico's default build; nothing in this process can want it either way when no
        // subscriber is live, which is answered without the observer's lock. A publisher with no
        // subscriber of its own asks this once per message.
        if !self.policy.local_subscriber()
            || self.local_live.load(core::sync::atomic::Ordering::Acquire) == 0
        {
            return false;
        }
        R::with_mutex_mut(&self.observer, |observer| {
            observer.read_app(|app| app.subscribers.has_local_matching(keyexpr))
        })
    }

    /// Open the staging of a loopback delivery this thread is about to stage, for
    /// [`Self::drain_local_fires_if_inline`]: kept apart only on a session over a shared half whose
    /// policy runs the delivery on the caller. Under [`LocalDeliveryDrain::DriveTask`] nothing is
    /// marked, since a face's drain, which never takes a call's own jobs, is to run them.
    #[cfg(feature = "pubsub-allow-loop")]
    fn local_delivery_staging(&self) -> RegistrationStaging<R> {
        match (&self.shared_half, self.local_delivery) {
            (Some(_), LocalDeliveryDrain::Caller) => RegistrationStaging::open(&self.fires),
            _ => RegistrationStaging { own: None },
        }
    }

    /// Run the caller-thread half of the deferred drain, subject to this
    /// session's [`LocalDeliveryDrain`] policy.
    ///
    /// Every in-process delivery site calls THIS rather than
    /// [`Self::drain_deferred_fires`] directly, which is what makes the policy
    /// mechanical instead of a promise: a plane added later gets the host's
    /// guarantee by using the same helper its siblings use, and a plane that
    /// bypasses it is visible as a direct `drain_deferred_fires` call at a
    /// non-drive-thread site.
    ///
    /// `pubsub-allow-loop`-gated: that is the OR of every arm that calls it
    /// (all three loopback-publish legs), and a helper whose cfg is wider than
    /// its callers' is dead code in the subset build — the class R311y537's
    /// hosted-red block was four fifths made of.
    ///
    /// Over a shared application half the caller runs only what its own delivery staged
    /// (`staging`, from [`Self::local_delivery_staging`]): the half's queue holds the faces'
    /// batches too, which their drains run, and a publish neither runs them on the
    /// application's thread nor waits for them.
    #[cfg(feature = "pubsub-allow-loop")]
    fn drain_local_fires_if_inline(&self, staging: RegistrationStaging<R>) -> usize {
        let own = staging.finish();
        match (&self.shared_half, self.local_delivery) {
            (Some(_), LocalDeliveryDrain::Caller) => own,
            (None, LocalDeliveryDrain::Caller) => self.drain_deferred_fires_settled(),
            (_, LocalDeliveryDrain::DriveTask) => {
                // R2932 — the wake this policy owes, paid where every loopback
                // publish passes. A spurious one (nothing matched) costs the
                // drive loop one empty drain.
                if let Some(wake) = &self.local_stage_wake {
                    wake.notify_one();
                }
                0
            }
        }
    }

    /// Close the loopback half of a local query's pending entry, preserving
    /// Reply-before-Final under EITHER [`LocalDeliveryDrain`].
    ///
    /// R311y554, and this exists because a test caught the naive version. The
    /// `Caller` sequence is R311li's: drain the local queryable handlers, THEN
    /// deliver the synthetic Final, then drain what that staged — so `on_final`
    /// arrives after every local `on_reply`, which is pico's own
    /// `_z_session_deliver_query_locally` emit-final-at-tail ordering. Simply
    /// dropping the drains under `DriveTask` does NOT preserve that: the
    /// handler jobs are still queued when `deliver_local_final` runs, the
    /// pending entry completes and is removed, and every reply the handler was
    /// about to produce is dropped on the floor. Measured, not reasoned:
    /// `an_in_process_get_reaches_this_sessions_own_queryable_exactly_once...`
    /// saw the handler fire once and the querier receive zero replies.
    ///
    /// The fix is one hop of the queue's own ordering rather than a drain: the
    /// Final is STAGED, so it lands in the same batch as the handler jobs and
    /// runs after them, and the `on_reply` fires those handlers stage land in
    /// the batch before the `on_final` this one stages. FIFO does the rest.
    ///
    /// R2953 (open-debt item 836) — and the Final is the HOLDER's when a
    /// handler kept the query ([`HeldQuery`]): the get lets go of its row of the
    /// session's Finals ([`end_own_query`]) after the handlers ran under either
    /// policy, so the get stays open until the last holder drops the query, as
    /// upstream's does.
    /// Its one caller is the shared query body, which exists with `transport-unicast`.
    #[cfg(all(feature = "transport-unicast", feature = "query-get"))]
    fn finalize_local_query(&self, rid: wz_session_core::wire_id::RequestId) {
        self.deliver_own_final(rid, true);
    }

    /// The Final of the leg of the session's own get `rid` that its egress refused, as upstream's
    /// multiplexer sends a refused Request's face its `ResponseFinal`
    /// (`zenoh/src/net/primitives/mux.rs` @ `fn send_request(&self, msg: &mut Request) -> bool {`):
    /// that leg alone ends, and the leg of the session's own queryables, which no egress refuses,
    /// keeps the get's row and ends it with its own Final.
    #[cfg(all(
        feature = "access-acl",
        feature = "transport-unicast",
        feature = "query-get"
    ))]
    fn end_refused_leg(&self, rid: wz_session_core::wire_id::RequestId) {
        self.deliver_own_final(rid, false);
    }

    /// One Final of the session's own get `rid`, handed to its pending entry under the session's
    /// [`LocalDeliveryDrain`]: the leg of its own queryables', which first lets go of the get's
    /// row and sends nothing while a handler or a kept query still holds it (`ends_row`), or a
    /// leg that holds no row.
    #[cfg(all(feature = "transport-unicast", feature = "query-get"))]
    fn deliver_own_final(&self, rid: wz_session_core::wire_id::RequestId, ends_row: bool) {
        #[cfg(not(feature = "query-queryable"))]
        let _ = ends_row;
        match self.local_delivery {
            LocalDeliveryDrain::Caller => {
                self.drain_deferred_fires_settled();
                #[cfg(feature = "query-queryable")]
                if ends_row && !end_own_query(&self.final_holds, rid) {
                    return;
                }
                R::with_mutex_mut(&self.observer, |observer| {
                    observer.face().replies.deliver_local_final(rid);
                });
                self.drain_deferred_fires_settled();
            }
            LocalDeliveryDrain::DriveTask => {
                let observer = self.observer.clone();
                #[cfg(feature = "query-queryable")]
                let holds = self.final_holds.clone();
                self.fires.stage(Box::new(move || {
                    #[cfg(feature = "query-queryable")]
                    if ends_row && !end_own_query(&holds, rid) {
                        return;
                    }
                    R::with_mutex_mut(&observer, |observer| {
                        observer.face().replies.deliver_local_final(rid);
                    });
                }));
            }
        }
    }

    /// Sweep expired pending queries (reply-registry deadline enforcement)
    /// using the Session's own monotonic clock, then drain any resulting
    /// `on_final` fires. A `query` registered with a `query-timeout` deadline
    /// leaks its pending entry unless something sweeps it once the deadline
    /// passes — the drive loop no longer ticks the reply sweep (it was
    /// relocated to a dedicated peer task, `session_glue.rs`). A long-running
    /// query driver (e.g. wz-ap-demo's sweep task, or the REST bridge's
    /// `serve` loop) periodically calls this. Idempotent + cheap when nothing
    /// is expired; safe to call alongside another sweeper (a swept entry is a
    /// no-op the second time). Returns the number of entries swept.
    #[cfg(feature = "query-get")]
    pub fn sweep_expired_queries(&self) -> usize {
        self.sweep_expired_queries_at(self.clock.now_monotonic_ms())
    }

    /// [`Self::sweep_expired_queries`] as of `now_ms` on this Session's monotonic scale, which is
    /// what a test reads a deadline's end at, on no wall clock.
    #[cfg(feature = "query-get")]
    fn sweep_expired_queries_at(&self, now_ms: u64) -> usize {
        let swept = self.sweep_expired_queries_staged_at(now_ms);
        // Drain OUTSIDE the observer lock (the standing drain-after-dispatch
        // contract) — a timed-out query's staged `on_final` runs here.
        self.drain_deferred_fires();
        swept
    }

    /// [`Self::sweep_expired_queries`] without the drain: the fires of the
    /// entries swept are STAGED and left for the caller's own
    /// [`Self::drain_deferred_fires`]. For a caller that drains right after
    /// anyway (the C ABI's deadline wake runs two sweeps and one drain), so a
    /// wake that expires nothing does not pay a drain, with its two lock
    /// acquisitions, per sweep.
    #[cfg(feature = "query-get")]
    pub fn sweep_expired_queries_staged(&self) -> usize {
        self.sweep_expired_queries_staged_at(self.clock.now_monotonic_ms())
    }

    /// [`Self::sweep_expired_queries_staged`] as of `now_ms`.
    #[cfg(feature = "query-get")]
    fn sweep_expired_queries_staged_at(&self, now_ms: u64) -> usize {
        R::with_mutex_mut(&self.observer, |observer| {
            observer.face().replies.sweep_timed_out(now_ms)
        })
    }

    /// R311y296 — when the earliest pending query is due, on this
    /// Session's own monotonic scale, or `None` when nothing is pending
    /// with a deadline.
    ///
    /// The wake-arm companion to [`Self::sweep_expired_queries`]: that
    /// one enforces a deadline that has already passed, this one says
    /// when to come back and enforce it. A driver that owns a wake
    /// `select!` folds this into its deadline `min` (see
    /// [`crate::session_glue::drive_session_until_terminal_with_extra_deadline`])
    /// so the sweep runs when a query is actually due rather than on
    /// whatever unrelated cadence the driver's other deadlines impose.
    ///
    /// The value shares the epoch of [`Self::clock`], so it is directly
    /// comparable with the `clock.now_monotonic_ms()` a drive loop
    /// reads — as long as the application threads the same `Arc<T>`
    /// into both `Session::new` and the drive loop, the contract
    /// [`Self::query`] already documents for its own deadline
    /// computation.
    ///
    /// Read-only and cheap (`O(n)` over a bounded table); takes the
    /// observer lock, so it must NOT be called from inside a closure
    /// that already holds it.
    #[cfg(feature = "query-get")]
    pub fn next_reply_deadline_ms(&self) -> Option<u64> {
        R::with_mutex_mut(&self.observer, |observer| {
            observer.face().replies.next_deadline_ms()
        })
    }

    /// R311cy — borrow the Session-owned clock (R311cw fold-in
    /// stored `clock: Arc<T>`). Callers that need to thread the same
    /// monotonic epoch into a peer task (sweep_task,
    /// drive_session_until_terminal, etc.) clone this Arc rather
    /// than rebuilding a separate `T` instance which would carry a
    /// fresh epoch.
    pub fn clock(&self) -> &Arc<T> {
        &self.clock
    }

    /// R231 — forward this session's own zid (1..=16 bytes) to the
    /// inbound subscriber registry so wire-arrived self-echoes (a
    /// `Locality::Any` publish that the network routes back to its
    /// publisher) are recognised by
    /// `SubscriberRegistry::dispatch_push` and
    /// suppressed before the local callback fires a second time.
    ///
    /// Returns `true` when the registry accepted the install,
    /// `false` when `zid.len()` was outside `1..=16` (the wire-form
    /// `_z_id_t` range) — an invalid length is a hard reject so a
    /// buggy caller cannot accidentally silence dedup with a
    /// length-0 or length-17 input.
    ///
    /// Production deployment path: the session-FSM open handshake
    /// settles with both peers' zids known
    /// (`SessionInitParams.zid` is the local zid passed into
    /// outbound `InitSyn`; the peer's zid lands in
    /// [`crate::session_glue::SessionLinkActions`]'s `inbound_peer_zid`
    /// field).
    //
    // Round 2017 — the field is NAMED and not linked. `SessionLinkActions` is
    // a type ALIAS, and rustdoc cannot resolve an associated item through one,
    // so the old link had never resolved for anyone who clicked it. Found by
    // `pre-push`'s C1bz on a count of 525 against a budget of 524 that has
    // been stale since at least Round 2015 -- see this round's carry.
    /// The local zid is therefore already authoritative at
    /// [`Session::new`] time, so R236 wires the install
    /// automatically from `actions.params.zid` — the application
    /// no longer needs to call this method explicitly after the
    /// handshake completes. The method remains public for two
    /// scenarios: (1) explicit override when the application
    /// derives a per-session zid outside the
    /// `SessionInitParams` block (rare but supported), and
    /// (2) session re-init flows where a prior
    /// [`Session::clear_own_zid`] released the install and the
    /// caller now wants to reinstate the dedup guard with the
    /// same or a different zid.
    ///
    /// R311cz — migrated from direct `self.observer.lock().expect()` to
    /// the [`wz_runtime_core::Runtime::with_mutex_mut`] closure form
    /// (R311ct API). Per-runtime poison-recovery semantics live inside
    /// the impl: tokio recovers via PoisonError::into_inner, MCU
    /// profiles whose mutex has no poison concept just acquire and
    /// drop the guard at closure exit. Lifts this method to the
    /// R-generic impl block.
    pub fn set_own_zid(&self, zid: Vec<u8>) -> bool {
        R::with_mutex_mut(&self.observer, |observer| {
            observer.face().subscribers.set_own_zid_bytes(&zid)
        })
    }

    /// Open upstream's `demux{zid}` and `register_subscriber` / `register_queryable` spans for
    /// every declaration the link of this session tells it, through the sinks the registries
    /// already fan a declaration to ([`crate::session_spans`]). `zid_hex` is the node's own.
    /// For a session over its own half alone: a half the faces of a node share is given its spans
    /// once, by the node ([`crate::observer::SharedHalf::open_routing_spans`]).
    ///
    /// The spans are a view of the session, not part of it: an observer list that refuses the
    /// sink (`MAX_DECL_OBSERVERS`, as the observer's creator stated it) leaves the session open
    /// without that plane's spans, and says so.
    #[cfg(all(
        feature = "tracing-spans",
        any(feature = "declare-subscriber", feature = "declare-queryable")
    ))]
    fn open_routing_spans(&self, zid_hex: &str) {
        #[cfg(feature = "declare-subscriber")]
        {
            let installed = R::with_mutex_mut(&self.observer, |observer| {
                observer.with_app(|app| {
                    app.remote_subscribers
                        .on_subscriber_declared_sink(crate::session_spans::subscriber_sink(zid_hex))
                })
            });
            if let Err(refusal) = installed {
                log::warn!("the subscriber routing spans are not opened: {refusal}");
            }
        }
        #[cfg(feature = "declare-queryable")]
        {
            let installed = R::with_mutex_mut(&self.observer, |observer| {
                observer.with_app(|app| {
                    app.remote_queryables
                        .on_queryable_declared_sink(crate::session_spans::queryable_sink(zid_hex))
                })
            });
            if let Err(refusal) = installed {
                log::warn!("the queryable routing spans are not opened: {refusal}");
            }
        }
    }

    /// transport-shm — install the AP SHM resolver onto the subscriber registry
    /// (`wz_shm_host::shm_reader::ShmReaderResolver`, zenoh-shm's reader). Call once at bring-up so an inbound
    /// SHM Put's descriptor can be resolved off /dev/shm; absent the resolver an
    /// SHM Put drops. The registry forwarder (the `set_own_zid` sibling).
    #[cfg(feature = "transport-shm")]
    pub fn set_shm_resolver(
        &self,
        resolver: Box<dyn wz_session_core::extshm::ShmResolver + Send + Sync>,
    ) {
        // R3042 -- ONE resolver for every registry that receives a payload: the
        // push registry reads a Put with it and the reply registry reads a Reply
        // with the same one, because upstream un-swaps both the same way.
        let resolver: std::sync::Arc<dyn wz_session_core::extshm::ShmResolver + Send + Sync> =
            std::sync::Arc::from(resolver);
        R::with_mutex_mut(&self.observer, |observer| {
            observer
                .face()
                .subscribers
                .set_shm_resolver_shared(resolver.clone());
            observer
                .face()
                .replies
                .set_shm_resolver_shared(resolver.clone());
            // R3044 -- and the queryable registry, which reads the value of a
            // query that arrives as a list of slices.
            observer.face().queries.set_shm_resolver_shared(resolver);
        });
    }

    /// R311y739 — install OUR keyexpr id space on the inbound registries, so an
    /// `M=0` (`Mapping::Receiver`) alias resolves against the ids this session
    /// declared instead of being dropped.
    ///
    /// [`Session::new`] calls this automatically with the session's own actions
    /// handle; the method stays public for the same two scenarios
    /// [`Session::set_own_zid`] does — an application that resolves its aliases
    /// through a surface of its own, and a re-init flow after
    /// [`Session::clear_own_mapping_space`].
    pub fn set_own_mapping_space(
        &self,
        space: Arc<dyn wz_session_core::wireexpr_resolve::OwnMappingSpace + Send + Sync>,
    ) {
        R::with_mutex_mut(&self.observer, |observer| {
            observer.face().subscribers.set_own_mapping_space(space);
        });
    }

    /// R311y739 — release the installed own space; `M=0` aliases refuse again
    /// (the pre-R311y739 answer). The `clear_own_zid` sibling.
    pub fn clear_own_mapping_space(&self) {
        R::with_mutex_mut(&self.observer, |observer| {
            observer.face().subscribers.clear_own_mapping_space();
        });
    }

    /// R231 — release the previously-installed own zid (paired with
    /// [`Session::set_own_zid`]). After clear, every wire-arrived
    /// Push fires its matching subscribers; the self-echo guard
    /// stays disabled until a fresh `set_own_zid` install. Useful
    /// in session re-init / close scenarios where the prior zid
    /// must not bleed into a new session's dispatch state.
    ///
    /// R311cz — see [`Self::set_own_zid`] for the R::with_mutex_mut
    /// migration rationale.
    pub fn clear_own_zid(&self) {
        R::with_mutex_mut(&self.observer, |observer| {
            observer.face().subscribers.clear_own_zid();
        });
    }

    /// R311ou — the transport-agnostic LOCAL-registration half of
    /// `declare_subscriber`, shared by the unicast (routed, emitting —
    /// [`Session::declare_subscriber`] on `impl Session<R, T, Unicast>`) and
    /// the multicast (local-only — the same name on `impl Session<R, T,
    /// Multicast>`) entry points. Builds the deferred-fire cell + the staging
    /// sink and registers them in the observer's subscriber registry under the
    /// caller's locality, returning the assigned [`SubscriptionId`] + the cell
    /// so the caller assembles the [`Subscriber`] handle — with a wire
    /// retraction on the unicast routed path, without one on the
    /// session-local / multicast path.
    ///
    /// Mirrors the local subscriber-table insert in zenoh-pico's
    /// `_z_register_subscriber` that runs BEFORE the
    /// `_z_locality_allows_remote` wire-emit gate
    /// (`vendor/zenoh-pico/src/net/primitives.c:213-234`). The wire emit half
    /// lives in [`Session::announce_subscriber`] (unicast only).
    ///
    /// R311lh — the registry stores a sink that never runs the callback under the observer lock:
    /// an exclusive callback's stages each matched sample on the deferred-fire queue, and a shared
    /// callback's owes it to the dispatch that matched it (`sample_round`). Either way
    /// `callback` runs OUTSIDE the observer lock and may re-enter any observer-locking session
    /// API (publish loopback, queries, declares, handle Drop, even its own handle's `undeclare`).
    fn register_subscriber_local(
        &self,
        keyexpr: &str,
        options: &SubscribeOptions,
        callback: impl CallbackForm,
    ) -> Result<(SubscriptionId, SubscriberCallback<R>), RegisterError> {
        let (callback, sink) =
            callback.install(&self.fires, options.expose_timestamp_by(&self.policy));
        // R311de — observer access via R::with_mutex_mut closure form.
        // The table admits what the quota its creator stated admits, on every backing, so a
        // refusal is the caller's to report.
        let id = R::with_mutex_mut(&self.observer, |observer| {
            let id = observer.register_subscriber_linked(
                keyexpr,
                options.allowed_origin,
                options.links(),
                sink,
            )?;
            // R311y788 — a LOCAL declaration can flip a publisher's
            // matching status just as an inbound remote one can, and pico
            // reports both (`_z_write_filter_ctx_add_local_match`,
            // `vendor/zenoh-pico/src/net/filtering.c:87-92`). The remote
            // registry owns the watches, so it is driven here with the
            // local half read from the sibling field.
            #[cfg(all(feature = "declare-subscriber", feature = "session-matching"))]
            {
                observer.with_parts(|app, face| {
                    let subscribers = &*app.subscribers;
                    app.remote_subscribers
                        .reevaluate_matching(face.remote.subscribers(), &|c| {
                            c.matches_local(subscribers)
                        });
                });
            }
            Ok(id)
        })?;
        Ok((id, callback))
    }
}

// R311nf — the MULTICAST `Session` surface: `impl Session<R, T, Multicast>`.
// The handshake-free constructor + the multicast dispatch SSOT. A
// `Session<R, T, Unicast>` does not have these methods, and a
// `Session<R, T, Multicast>` does not have the unicast
// `dispatch_iteration_event` / declare / query surface — the typestate keeps
// the two disjoint, so the review's illegal-state-representable
// (`dispatch_iteration_event` silently no-op on multicast) is now a compile
// error rather than a runtime guard.
#[cfg(feature = "transport-multicast")]
impl<R: SessionRuntime, T: TimeSource> Session<R, T, Multicast> {
    /// R311mn (Level B, B2) / R311nf — construct a multicast `Session` from the
    /// shared observer + clock (the handshake-free multicast transport has no
    /// `SessionLinkActions` bundle). R311mo (B3) adds the `codec-push`-gated
    /// `tx` argument: the group's producer (R2937), whose pipeline
    /// [`drive_multicast_session`](crate::multicast_glue::drive_multicast_session)
    /// attaches, so [`Self::publish`] pushes onto it on the caller's thread (a
    /// bare multicast build with no data plane omits `tx` and gets an RX-only
    /// session). R311nf — returns the `Multicast` typestate; the `transport`
    /// field IS the `MulticastPayload` (no enum-variant wrap, no `PhantomData`).
    ///
    /// `policy` is the snapshot the group's creator resolved, the one its
    /// [`MulticastParams::policy`](wz_session_core::multicast_params::MulticastParams::policy)
    /// carries to the drive loop: the session's declarations read it, as a
    /// unicast session's read the snapshot of its params.
    pub fn new_multicast(
        observer: Arc<<R as Runtime>::Mutex<ApplicationLayerObserver>>,
        clock: Arc<T>,
        policy: wz_session_core::policy::SessionPolicy,
        #[cfg(feature = "codec-push")] tx: crate::multicast_pipeline::MulticastTxProducer,
    ) -> Self {
        // A member's Interest is answered whatever the policies say, as zenoh-pico answers on its
        // multicast transport; what is kept of it is the session's to say, told before the group
        // dispatches anything.
        let local_live = R::with_mutex_mut(&observer, |o| {
            #[cfg(feature = "declare-subscriber")]
            o.with_app(|app| {
                app.subscribers
                    .keep_interests(keeps_peer_interests(&policy))
            });
            o.read_app(|app| app.subscribers.local_live())
        });
        let querier_max_pending_queries =
            R::with_mutex_mut(&observer, |o| o.querier_max_pending_queries());
        #[cfg(feature = "query-queryable")]
        let final_holds = query_finals(R::with_mutex_mut(&observer, |o| o.max_pending_finals()));
        #[cfg(all(feature = "transport-unicast", feature = "query-queryable"))]
        let reply_bounds = R::with_mutex_mut(&observer, |o| o.reply_bounds());
        let declaration_order = Arc::new(R::new_mutex_held_across_waits(
            wz_session_core::owed_replies::OwedReplies::new(),
        ));
        #[cfg(feature = "access-acl")]
        let interceptors_egress: Arc<
            <R as Runtime>::Mutex<crate::interceptor::InterceptorChain>,
        > = Arc::new(R::new_mutex(crate::interceptor::InterceptorChain::new()));
        #[cfg(feature = "access-acl-multicast")]
        let group_link: Arc<std::sync::OnceLock<wz_session_core::link::LinkSubject>> =
            Arc::new(std::sync::OnceLock::new());
        // The answers a member's Interest or query is given leave through the group's reply
        // backing and not through this session's send, which judges every other message the group
        // sends: the backing asks the same verdict, over the same chain and link. Built where a
        // build has either kind of answer to send.
        #[cfg(all(
            feature = "access-acl-multicast",
            feature = "codec-push",
            any(
                feature = "liveliness-token",
                feature = "declare-subscriber",
                all(feature = "query-queryable", feature = "codec-response-final")
            )
        ))]
        let reply_gate: crate::multicast_glue::GroupReplyGate = {
            let chain = interceptors_egress.clone();
            let link = group_link.clone();
            Arc::new(move |msg| {
                let link = link.get().unwrap_or(&transport::GROUP_LINK_UNKNOWN);
                acl_admits_group::<R>(&chain, link, msg)
            })
        };
        // Open-debt item 913 — a member's interest is answered after a JOIN, as zenoh-pico
        // answers one (`vendor/zenoh-pico/src/session/interest.c` @
        // `// Push a join in case it's a new node`): the dispatch that stages the answer asks the
        // loop for a JOIN (`Self::dispatch_multicast_iteration_event`), and the loop runs this
        // right after queueing it, so a sender that had not admitted this member yet does admit
        // it before the answer arrives. Weak, as the producer holds the hook. The keyexprs the
        // session declared go first, as zenoh-pico sends them before its other declarations.
        #[cfg(all(
            feature = "codec-push",
            any(feature = "liveliness-token", feature = "declare-subscriber")
        ))]
        let keyexprs = Arc::new(GroupKeyexprs::default());
        #[cfg(all(
            feature = "codec-push",
            any(feature = "liveliness-token", feature = "declare-subscriber")
        ))]
        {
            let declaration_order = declaration_order.clone();
            let keyexprs = keyexprs.clone();
            let producer = tx.downgrade();
            let declare_form = policy.declare_qos_ext();
            let err_form = wz_session_core::policy::ErrForm::of(&policy);
            #[cfg(feature = "access-acl-multicast")]
            let reply_gate = reply_gate.clone();
            tx.set_after_join(Arc::new(move || {
                let Some(producer) = producer.upgrade() else {
                    return;
                };
                // The keyexprs a member asks for are not judged: no §5.16 rule governs a keyexpr
                // declaration, which names a key and grants nothing.
                keyexprs.answer(declare_form, &producer);
                #[cfg(feature = "access-acl-multicast")]
                let backing =
                    crate::multicast_glue::TokioReplyBacking::gated(producer, reply_gate.clone());
                #[cfg(not(feature = "access-acl-multicast"))]
                let backing = crate::multicast_glue::TokioReplyBacking::new(producer);
                let sink = wz_session_core::multicast_reply_sink::MulticastReplySink::new(
                    backing,
                    declare_form,
                    err_form,
                );
                // Written by the dispatch that read the member's Interest, sent with the observer let
                // go: a push onto the group waits for room on its lane
                // ([`SessionInner::declaration_order`]).
                R::with_mutex_mut(&*declaration_order, |owed| owed.send_declarations(&sink));
            }));
        }
        Self::from_inner(SessionInner {
            local_delivery: LocalDeliveryDrain::default(),
            reply_keys: wz_session_core::reply_acceptance::ReplyKeyDialect::Zenoh,
            local_stage_wake: None,
            transport: transport::MulticastPayload {
                #[cfg(feature = "codec-push")]
                tx,
                #[cfg(all(
                    feature = "query-queryable",
                    feature = "codec-push",
                    feature = "codec-response-final"
                ))]
                declare_form: policy.declare_qos_ext(),
                #[cfg(all(
                    feature = "query-queryable",
                    feature = "codec-push",
                    feature = "codec-response-final"
                ))]
                err_form: wz_session_core::policy::ErrForm::of(&policy),
                #[cfg(feature = "access-acl-multicast")]
                link: group_link,
                #[cfg(all(
                    feature = "access-acl-multicast",
                    feature = "query-queryable",
                    feature = "codec-push",
                    feature = "codec-response-final"
                ))]
                reply_gate,
                #[cfg(feature = "query-get")]
                request_ids: Arc::new(std::sync::atomic::AtomicU32::new(0)),
                #[cfg(feature = "query-get")]
                membership: Arc::new(std::sync::OnceLock::new()),
                #[cfg(all(
                    feature = "codec-push",
                    any(feature = "liveliness-token", feature = "declare-subscriber")
                ))]
                keyexprs,
            },
            observer,
            declaration_order,
            local_live,
            querier_max_pending_queries,
            #[cfg(all(feature = "transport-unicast", feature = "query-queryable"))]
            reply_bounds,
            fires: wz_session_core::deferred_fire::DeferredFireQueue::new(),
            shared_half: None,
            clock,
            // The holds on the Finals this session's queryables owe: a group's queryable answers
            // queries that came over the group, and its handler jobs and held queries keep their
            // Finals here exactly as a unicast session's do (open-debt item 913; until then the
            // hold API was unicast-only and this map stayed empty).
            #[cfg(feature = "query-queryable")]
            final_holds,
            #[cfg(all(feature = "session-matching", feature = "declare-interest"))]
            matching_interests: Arc::new(std::sync::Mutex::new(std::collections::HashMap::new())),
            // R311y450 — a multicast session is handshake-free, so it has
            // neither of the two inputs the node clock is gated on: no
            // `SessionInitParams` means no zid to derive a `uhlc::ID` from and no
            // role to resolve `timestamping.enabled` against. Non-stamping is
            // therefore the only honest state, and it matches upstream in
            // substance — zenoh's clock lives on the Runtime, never on the
            // multicast transport, and no auto-stamp consumer takes a multicast
            // session (both take `Session<R, T, Unicast>`).
            node_hlc: crate::node_clock::NodeHlc::disabled(),
            policy,
            // R2690 — allocated but never filled on a multicast session: the
            // admin declare surface is `Session<R, T, Unicast>`-only, and a
            // multicast session holds no face whose declarations could be
            // reported. Empty is the answer, not a gap.
            #[cfg(all(
                feature = "adminspace-introspection-handlers",
                feature = "adminspace-core"
            ))]
            admin_declarations: Arc::new(R::new_mutex(Vec::new())),
            // R2702 — an EMPTY chain, which is access control DISABLED and
            // admits every message (zenoh `AclConfig.enabled = false`). A deploy
            // installs a policy through `InterceptorSink::set_interceptors`,
            // exactly as a forwarder is driven, so a session that is never
            // configured stays byte-identical to one built before this round.
            // Built above, so the group's reply gate reads the same chain.
            #[cfg(feature = "access-acl")]
            interceptors_egress,
            #[cfg(feature = "access-acl")]
            egress_policy: Arc::new(std::sync::atomic::AtomicBool::new(false)),
            #[cfg(all(
                feature = "declare-subscriber",
                feature = "declare-final",
                target_has_atomic = "64"
            ))]
            put_route: Arc::new(put_route::PutRouteMemo::new()),
            #[cfg(feature = "access-acl")]
            interceptors_ingress: Arc::new(R::new_mutex(
                crate::interceptor::InterceptorChain::new(),
            )),
            aggregation: Arc::new(std::sync::RwLock::new(
                crate::declaration_aggregation::DeclarationAggregation::none(),
            )),
            #[cfg(all(feature = "transport-unicast", feature = "declare-subscriber"))]
            aggregated_subscribers: Arc::new(std::sync::Mutex::new(
                std::collections::HashMap::new(),
            )),
        })
    }

    /// Hold liveliness token `id` on `keyexpr`, the literal it is declared on, so that a member's
    /// `Interest` for the tokens that stand is answered with it, as zenoh-pico answers one from
    /// its `_local_tokens` (`vendor/zenoh-pico/src/net/liveliness.c` @ `_z_declare_liveliness_token`).
    #[cfg_attr(
        all(feature = "codec-push", feature = "codec-declare"),
        doc = "What the session announces to the group ([`Self::announce`]) reaches the members"
    )]
    #[cfg_attr(
        not(all(feature = "codec-push", feature = "codec-declare")),
        doc = "What the session announces to the group (`announce`, which a build with \
               `codec-push` and `codec-declare` has) reaches the members"
    )]
    /// that listen when it is declared; this is what reaches the ones that listen later. Holding
    /// an id held already changes nothing. A token the session's registry refuses (the quota its
    /// creator stated, `MAX_LOCAL_TOKENS`, or the fixed table's capacity) is not held, and the
    /// refusal is returned.
    #[cfg(feature = "liveliness-token")]
    pub fn hold_token(&self, id: u64, keyexpr: &str) -> Result<(), RegisterError> {
        R::with_mutex_mut(&self.observer, |observer| {
            observer.with_app(|app| app.local_tokens.register(id, keyexpr).map(|_| ()))
        })
    }

    /// Stop answering for liveliness token `id` ([`Self::hold_token`]). Releasing an id that is
    /// not held changes nothing.
    #[cfg(feature = "liveliness-token")]
    pub fn release_token(&self, id: u64) {
        R::with_mutex_mut(&self.observer, |observer| {
            observer.with_app(|app| app.local_tokens.unregister(id));
        });
    }

    /// Tell this session the link its group runs over, for the interceptors' `link_protocols` and
    /// `interfaces` axes. Read it off the joined link, e.g. `link.driver().and_then(|d|
    /// d.link_subject())`, once the group is open. Set ONCE: a re-join of the same group keeps the
    /// same link description, so a second call is refused (`false`) and changes nothing. Until it
    /// is called the link reads as [`LinkSubject::UNKNOWN`](wz_session_core::link::LinkSubject::UNKNOWN),
    /// which every scoped rule matches, so a session that never calls this is governed more
    /// strictly, not less.
    #[cfg(feature = "access-acl-multicast")]
    pub fn set_group_link_subject(&self, subject: wz_session_core::link::LinkSubject) -> bool {
        self.transport.link.set(subject).is_ok()
    }

    /// Open-debt item 913 — announce the entity `what` to the group: a `Declare` of its kind with
    /// id `id` on `key`, answering no interest. What a session announces, and
    /// with which id, is its ABI's: zenoh announces each subscriber with id 0
    /// (`zenoh/src/net/routing/hat/peer/pubsub.rs` @
    /// `if we have a multicast group, we use it to propagate subscribers to upstream gateways.`;
    /// MEASURED off the group's wire: `decl_subscriber(0, demo/mc/**)`), and zenoh-pico each
    /// subscriber, queryable and token with its own entity id, over whatever transport it holds
    /// (MEASURED: `decl_subscriber(1, demo/mc/**)`, `decl_queryable(1, demo/mc/q)`,
    /// `decl_token(1, demo/mc/token)`), each on the literal at pico's default and on the key it
    /// declared to the group when its multicast declarations are on (MEASURED:
    /// `decl_queryable(2, 1:)`). It routes nothing here: the group's data reaches every member
    /// whatever it declared. `Err` for a key past the codec's bound, or a kind this build cannot
    /// declare.
    #[cfg(all(feature = "codec-push", feature = "codec-declare"))]
    pub fn announce(
        &self,
        what: GroupDeclaration,
        id: u64,
        key: GroupKey<'_>,
    ) -> Result<(), wz_session_core::send_wire_error::SendWireError> {
        // The session core's builder, which the cooperative engine's groups announce by too.
        let declare = wz_session_core::declare_build::build_group_announcement(
            self.policy().declare_qos_ext(),
            what,
            id,
            key,
        )?;
        self.send_declare_to_group(declare)
    }

    /// Open-debt item 913 — retract the entity `what` the session announced: an `Undeclare` of
    /// its kind with id `id`, naming `key`, as a zenoh-pico peer retracts one
    /// (`vendor/zenoh-pico/src/net/primitives.c` @
    /// `declaration = _z_make_undecl_subscriber(sub->_entity_id, &expr);`).
    #[cfg(all(feature = "codec-push", feature = "codec-declare"))]
    pub fn retract(
        &self,
        what: GroupDeclaration,
        id: u64,
        key: GroupKey<'_>,
    ) -> Result<(), wz_session_core::send_wire_error::SendWireError> {
        // The session core's builder, which the cooperative engine's groups retract by too.
        let declare = wz_session_core::declare_build::build_group_retraction(
            self.policy().declare_qos_ext(),
            what,
            id,
            key,
        )?;
        self.send_declare_to_group(declare)
    }

    /// Open-debt item 913 — declare `keyexpr` to the group as `mapping_id`, as zenoh-pico
    /// declares a key over its multicast transport when its multicast declarations are on
    /// (`vendor/zenoh-pico/src/session/keyexpr.c` @ `#if Z_FEATURE_MULTICAST_DECLARATIONS == 0`;
    /// MEASURED off the group's wire: `decl_kexpr(1, demo/mc/q)`). The members map the id to the
    /// key for this session, so what it later names by the id they read as the key. Id 0 is the
    /// wire's literal and names no declaration, hence `NonZeroU16`, an `ExprId` that is not 0.
    #[cfg(all(feature = "codec-push", feature = "codec-declare"))]
    pub fn announce_keyexpr(
        &self,
        mapping_id: core::num::NonZeroU16,
        keyexpr: &str,
    ) -> Result<(), wz_session_core::send_wire_error::SendWireError> {
        let declare = wz_session_core::declare_build::build_declare_kexpr(
            self.policy().declare_qos_ext(),
            mapping_id.get(),
            keyexpr,
        )
        .map_err(wz_session_core::send_wire_error::SendWireError::Codec)?;
        // Held for the members that ask for the session's keyexprs ([`GroupKeyexprs`]).
        #[cfg(any(feature = "liveliness-token", feature = "declare-subscriber"))]
        self.transport.keyexprs.declared(mapping_id.get(), keyexpr);
        self.send_declare_to_group(declare)
    }

    /// Open-debt item 913 — retract the keyexpr [`Self::announce_keyexpr`] declared as
    /// `mapping_id`.
    #[cfg(all(feature = "codec-push", feature = "codec-declare"))]
    pub fn retract_keyexpr(
        &self,
        mapping_id: wz_session_core::wire_id::ExprId,
    ) -> Result<(), wz_session_core::send_wire_error::SendWireError> {
        #[cfg(any(feature = "liveliness-token", feature = "declare-subscriber"))]
        self.transport.keyexprs.retracted(mapping_id);
        self.send_declare_to_group(wz_session_core::declare_build::build_undeclare_kexpr(
            self.policy().declare_qos_ext(),
            mapping_id,
        ))
    }

    /// Open-debt item 913 — [`Self::publish`] with the key named on the group as `key`: by a
    /// keyexpr the session declared to the group ([`Self::announce_keyexpr`]) and the rest of
    /// the key, as zenoh-pico names a put's key on its multicast transport when its multicast
    /// declarations are on (`vendor/zenoh-pico/src/session/keyexpr.c` @
    /// `#if Z_FEATURE_MULTICAST_DECLARATIONS == 0`). `keyexpr` is the whole key, which the
    /// loopback leg delivers on.
    pub fn publish_named_on_group(
        &self,
        keyexpr: &str,
        key: GroupKey<'_>,
        payload: &[u8],
        opts: PublishOptions,
    ) -> Result<usize, PublishError> {
        let band = opts.priority_band();
        self.publish_named(keyexpr, key, payload, opts, band)
    }

    /// Promise this group's lanes the room of every datagram of the publish of `payload` on
    /// `keyexpr` with `opts`, without waiting and without marking a lane congested: the first
    /// phase of a publish that reaches all of its links or none, which a group takes part in as a
    /// unicast link does (`Session::reserve_wire_chain`). The key is named on the group as
    /// [`Self::publish_named_on_group`] names it when `key` is given, and by the literal
    /// otherwise.
    ///
    /// The Push is built, stamped and judged by the egress chain here, as the group's publish
    /// does it, and measured in datagrams at the group's frame budget: a payload past the batch
    /// is the room of its whole fragment chain, promised at once or not at all
    /// ([`GroupRoom::NoRoom`]). A publish that may not go remote, or whose message the chain
    /// consumes, owes the group nothing and is granted a reservation that holds nothing.
    ///
    /// A group with no link, or whose namespace makes the key too long for the codec, is
    /// [`PublishError::TransportUnavailable`]: a push of the message would be dropped there, so
    /// the group takes no part, as a link that is down takes none. A message the codec refuses is
    /// the refusal it would be on every link.
    #[cfg(feature = "codec-push")]
    pub fn reserve_on_group(
        &self,
        keyexpr: &str,
        key: Option<GroupKey<'_>>,
        payload: &[u8],
        opts: &PublishOptions,
    ) -> Result<GroupRoom, PublishError> {
        use wz_session_core::network_message::NetworkMessage;
        if !opts.allowed_destination.allows_remote() {
            return Ok(GroupRoom::Granted(GroupReservation { held: None }));
        }
        let mut opts = opts.clone();
        self.resolve_publish_timestamp(&mut opts);
        let reliable = opts.reliable_bool();
        let meta = opts.push_metadata();
        let express = meta.is_express();
        let priority = opts.priority_band();
        let wire = key.unwrap_or(GroupKey::literal(keyexpr));
        let push = build_publish_push(opts.kind, keyexpr, wire, payload, &meta)?;
        let Some((msg, _, priority)) = self.egress_stage(
            NetworkMessage::Push(Box::new(push)),
            reliable,
            express,
            priority,
        )?
        else {
            return Ok(GroupRoom::Granted(GroupReservation { held: None }));
        };
        // The egress chain hands back the kind of message it was handed.
        if !matches!(msg, NetworkMessage::Push(_)) {
            return Err(wz_session_core::send_wire_error::SendWireError::UnsupportedVariant.into());
        }
        match self
            .transport
            .tx
            .try_reserve(wz_session_core::owned_send::OwnedSend::new(
                msg, reliable, priority,
            )) {
            Ok(Some(held)) => Ok(GroupRoom::Granted(GroupReservation { held: Some(held) })),
            Ok(None) => Ok(GroupRoom::NoRoom),
            Err(_) => Err(PublishError::TransportUnavailable),
        }
    }

    /// The wire leg of [`Self::publish_named_on_group`], pushed under the room `reservation`
    /// holds ([`Self::reserve_on_group`]): the Push the reservation was measured for goes onto
    /// the group's lanes without asking for room, every datagram of it, and is never a congestion
    /// drop. It waits for its conduit's stage where a droppable push would give up, since a
    /// promise that a held stage could drop would break what the reservation was taken for. Only
    /// the wire leg runs. The reservation is given back when this returns.
    #[cfg(feature = "codec-push")]
    pub fn publish_on_group_reserved(
        &self,
        reservation: GroupReservation,
    ) -> Result<(), PublishError> {
        let Some(held) = reservation.held else {
            return Ok(());
        };
        Ok(transport::group_sent(
            self.transport.tx.push_reserved(held),
        )?)
    }

    /// zenoh-pico `zp_batch_start` on a multicast transport: open the group's batch window
    /// (`MulticastTxProducer::batch_start`),
    /// so what this session sends on the group leaves in as few datagrams as fit. The unicast
    /// twin is `Session::<_, _, Unicast>::batch_start`. Without `transport-batching`, or with no
    /// codec that sends on a group, it rejects with `SendWireError::FeatureDisabled`.
    pub fn batch_start(&self) -> Result<(), wz_session_core::send_wire_error::SendWireError> {
        #[cfg(all(feature = "transport-batching", feature = "codec-push"))]
        {
            self.transport.tx.batch_start();
            Ok(())
        }
        #[cfg(not(all(feature = "transport-batching", feature = "codec-push")))]
        Err(wz_session_core::send_wire_error::SendWireError::FeatureDisabled)
    }

    /// zenoh-pico `zp_batch_flush` on a multicast transport: send the open frames now and keep
    /// the window open.
    pub fn batch_flush(&self) -> Result<(), wz_session_core::send_wire_error::SendWireError> {
        #[cfg(all(feature = "transport-batching", feature = "codec-push"))]
        {
            self.transport.tx.batch_flush();
            Ok(())
        }
        #[cfg(not(all(feature = "transport-batching", feature = "codec-push")))]
        Err(wz_session_core::send_wire_error::SendWireError::FeatureDisabled)
    }

    /// zenoh-pico `zp_batch_stop` on a multicast transport: close the window and send the open
    /// frames.
    pub fn batch_stop(&self) -> Result<(), wz_session_core::send_wire_error::SendWireError> {
        #[cfg(all(feature = "transport-batching", feature = "codec-push"))]
        {
            self.transport.tx.batch_stop();
            Ok(())
        }
        #[cfg(not(all(feature = "transport-batching", feature = "codec-push")))]
        Err(wz_session_core::send_wire_error::SendWireError::FeatureDisabled)
    }

    /// transport-shm -- make this group's transports shared-memory ones: what the group
    /// delivers is read as shared memory where it names a segment, as upstream reads every
    /// message of a multicast transport that holds a shared-memory context
    /// (`io/zenoh-transport/src/multicast/rx.rs` @ `if let Some(shm_context) = &self.shm_context`).
    ///
    /// Stamped once, when the group's session is made, and not per iteration as a link's is: a
    /// group negotiates nothing with its members, so there is no capability a reconnect could
    /// lower. The reader is [`Self::set_shm_resolver`]'s. No handoff is installed, because
    /// the group is unreliable and upstream does not hand off on it either
    /// (`RxHandoffChannel::Disabled`, "Multicast transport is unreliable").
    #[cfg(feature = "transport-shm")]
    pub fn enable_shm(&self) {
        R::with_mutex_mut(&self.observer, |obs| {
            obs.face().subscribers.set_shm_negotiated(true);
            obs.face().replies.set_shm_negotiated(true);
            obs.face().queries.set_shm_negotiated(true);
        });
    }

    /// transport-shm -- the remote leg of an SHM publish on a group that [`Self::enable_shm`]
    /// made a shared-memory one: ONE descriptor reaches every member, as one send reaches
    /// every member with bytes. The key is named as [`Self::publish_named_on_group`] names it
    /// when `key` is given and is the literal `keyexpr` otherwise. The local leg is the
    /// caller's, as it is for bytes, and a member that cannot read the segment drops the
    /// message, as upstream's does: a group has no negotiation to ask first.
    #[cfg(all(feature = "transport-shm", feature = "codec-push"))]
    pub fn publish_shm_on_group(
        &self,
        keyexpr: &str,
        key: Option<GroupKey<'_>>,
        payload: &dyn wz_shm_host::shm_buffer::ShmPublishable,
        mut opts: PublishOptions,
    ) -> Result<(), PublishError> {
        self.resolve_publish_timestamp(&mut opts);
        match key {
            None => self.send_shm_descriptor(payload, &opts, |descriptor, meta| {
                wz_session_core::push_build::build_push_shm_literal(keyexpr, descriptor, meta)
            }),
            Some(key) => self.send_shm_descriptor(payload, &opts, |descriptor, meta| {
                wz_session_core::push_build::build_push_shm_aliased(
                    key.mapping_id,
                    key.suffix,
                    descriptor,
                    meta,
                )
            }),
        }
    }

    /// Open-debt item 913 — ask the group's members for their declarations of `kinds`, on `key`
    /// or, with `None`, on every key: an `Interest` with id `interest_id`, `current` and `future`
    /// as given, whose kinds are exactly `kinds`
    /// ([`build_interest_exact`](wz_session_core::interest_build::build_interest_exact)). Each
    /// member answers on the group with its matching declarations and a `DeclFinal`, which this
    /// session's observer reads as it reads a unicast peer's.
    #[cfg(all(feature = "codec-push", feature = "declare-interest"))]
    pub fn ask(
        &self,
        interest_id: u64,
        kinds: InterestKinds,
        current: bool,
        future: bool,
        key: Option<GroupKey<'_>>,
    ) -> Result<(), wz_session_core::send_wire_error::SendWireError> {
        use wz_session_core::send_wire_error::SendWireError;
        let interest = wz_session_core::interest_build::build_interest_exact(
            interest_id,
            kinds,
            current,
            future,
            key.map(|k| (k.mapping_id, k.suffix)),
        )
        .map_err(SendWireError::Codec)?;
        self.send_network_message(
            wz_session_core::network_message::NetworkMessage::Interest(interest),
            true,
            false,
        )
    }

    /// Open-debt item 913 — end interest `interest_id` [`Self::ask`] sent: its `Interest(Final)`,
    /// as zenoh-pico sends one on its multicast transport when it removes an interest there
    /// (`vendor/zenoh-pico/src/net/primitives.c` @
    /// `z_result_t _z_remove_interest(_z_session_t *zn, uint32_t interest_id) {`).
    #[cfg(all(feature = "codec-push", feature = "declare-interest"))]
    pub fn ask_final(
        &self,
        interest_id: u64,
    ) -> Result<(), wz_session_core::send_wire_error::SendWireError> {
        self.send_network_message(
            wz_session_core::network_message::NetworkMessage::Interest(
                wz_session_core::interest_build::build_interest_final(interest_id),
            ),
            true,
            false,
        )
    }

    /// One `Declare` onto the group.
    #[cfg(all(feature = "codec-push", feature = "codec-declare"))]
    fn send_declare_to_group(
        &self,
        declare: wz_session_core::transport_profile::owned::DeclareOwned,
    ) -> Result<(), wz_session_core::send_wire_error::SendWireError> {
        self.send_network_message(
            wz_session_core::network_message::NetworkMessage::Declare(Box::new(declare)),
            true,
            false,
        )
    }

    /// Tell this session the membership the drive loop keeps for its group, the one handed to
    /// [`drive_multicast_session_with_membership`](crate::multicast_glue::drive_multicast_session_with_membership):
    /// a [`Self::query`] that may go remote waits for one final per member it holds when the query
    /// is sent. Set ONCE (a re-join keeps the same membership), so a second call is refused
    /// (`false`). A session never told counts no member, and its remote-only query ends at once.
    #[cfg(feature = "query-get")]
    pub fn attach_group_membership(
        &self,
        membership: &crate::multicast_glue::McastGroupMembership,
    ) -> bool {
        self.transport.membership.set(membership.clone()).is_ok()
    }

    /// The admission gate over this group's INBOUND messages, to install on the dispatcher that
    /// builds them (`MulticastDispatcher::set_ingress_gate`); [`Self::install_ingress_gate`] is
    /// the one call. It answers through the same body as this session's egress check, reads the
    /// live ingress chain (a later `set_interceptors` takes effect without reinstalling), and is
    /// the empty-chain fast path when no policy governs the group.
    #[cfg(feature = "access-acl-multicast")]
    pub fn ingress_gate(&self) -> wz_session_core::multicast_dispatch::MulticastIngressGate
    where
        R: 'static,
        Arc<<R as Runtime>::Mutex<crate::interceptor::InterceptorChain>>: Send + Sync + 'static,
    {
        let chain = self.interceptors_ingress.clone();
        let link = self.transport.link.clone();
        Box::new(move |facts: &crate::interceptor::JudgedFacts<'_>| {
            let link = link.get().unwrap_or(&transport::GROUP_LINK_UNKNOWN);
            acl_admits_group_facts::<R>(&chain, link, facts)
        })
    }

    /// Install [`Self::ingress_gate`] on `dispatcher`. A dispatcher is built anew on every
    /// re-join, so call this on each one before its drive loop spins.
    #[cfg(feature = "access-acl-multicast")]
    pub fn install_ingress_gate<
        Grow: wz_session_core::multicast_dispatch::TableGrowth,
        const MAX_PEERS: usize,
    >(
        &self,
        dispatcher: &mut wz_session_core::multicast_dispatch::MulticastDispatcher<MAX_PEERS, Grow>,
    ) where
        R: 'static,
        Arc<<R as Runtime>::Mutex<crate::interceptor::InterceptorChain>>: Send + Sync + 'static,
    {
        dispatcher.set_ingress_gate(Some(self.ingress_gate()));
    }

    /// R311mq (Level B, B5a) — the MULTICAST dispatch SSOT: fan one drive-loop
    /// [`IterationEvent`](wz_session_core::driver_loop::IterationEvent) into THIS
    /// session's observer under its lock, then drain the deferred-fire queue
    /// after the lock drops. The multicast analogue of the unicast
    /// [`Session::dispatch_iteration_event`], MINUS the unicast reply flush (a
    /// multicast session has no `SessionLinkActions`; the multicast reply plane
    /// drains separately through
    /// [`MulticastReplySink`](crate::multicast_glue::MulticastReplySink)). Carries
    /// only the `dispatch -> (lock drops) -> drain` pairing the deferred
    /// subscriber plane needs (the F-6 contract). Wire the multicast drive
    /// loop's `on_event` to this:
    ///
    /// ```text
    /// drive_multicast_session(
    ///     .., |event| session.dispatch_multicast_iteration_event(event), ..)
    /// ```
    ///
    /// The group's queryables answer on the group, as the unicast dispatch answers on the link:
    /// the replies staged during the dispatch leave through the session's producer, and each
    /// query's `ResponseFinal` is STAGED behind the deferred handler jobs the same dispatch
    /// queued, so it leaves after their replies, and after a handler that kept the query lets
    /// it go ([`Self::hold_query`]). Open-debt item 913: the group's queryable replies used to be
    /// the host's to flush, and a deferred handler had no route at all.
    pub fn dispatch_multicast_iteration_event(
        &self,
        event: wz_session_core::driver_loop::IterationEvent<'_, '_>,
    ) {
        // Open-debt item 913 — a member's interest is answered on the group: the session's
        // subscribers, queryables and tokens that match it, then its final, staged by the
        // dispatch below. zenoh-pico answers an interest on a multicast transport whatever its
        // declarations switch, a JOIN first, which is what lets a member's write filter open on
        // this session's subscriber; the answer leaves right after that JOIN (the hook
        // `Self::new_multicast` installs). The `interest-answer` policy is not read here: every
        // original answers its group's members, and only zenoh-pico's unicast session answers
        // none (`vendor/zenoh-pico/src/session/interest.c` @ `// Nothing to do on unicast`), so
        // the policy governs a unicast face alone, as `deploy/wz-config.toml` declares it.
        #[cfg(all(
            feature = "codec-push",
            any(feature = "liveliness-token", feature = "declare-subscriber")
        ))]
        if wz_session_core::multicast_reply_sink::asks_for_declarations(&event) {
            self.transport.keyexprs.asked(&event);
            self.transport.tx.request_join();
        }
        // What a member that left declared goes with it, and every member's with the link: the
        // rows of the observer are walked once it is told, below.
        #[cfg(feature = "codec-declare")]
        let left = {
            use wz_session_core::driver_loop::IterationEvent;
            use wz_session_core::multicast_member_scope::MemberRows;
            match &event {
                IterationEvent::MulticastPeerLost(lost) => Some(MemberRows::of(lost.sender)),
                IterationEvent::MulticastLinkLost => Some(MemberRows::of_every_member()),
                _ => None,
            }
        };
        // Nothing leaves the group from under the observer: a push waits for room on its lane
        // ([`SessionInner::declaration_order`]). A queryable answers from its job, once the
        // observer is let go, and a reply made under it is refused (`NoReplyUnderLock`). The
        // answers to a member's Interests are written into `owed` by the dispatch and wait there
        // for the JOIN it asked (the hook `Self::new_multicast` installs).
        R::with_mutex_mut(&self.declaration_order, |owed| {
            R::with_mutex_mut(&self.observer, |obs| {
                // The group's own answer to a query it cannot resolve, as the unicast dispatch
                // states its session's: the observer may serve more than this session.
                obs.set_unanswerable_final(self.policy.query_unanswerable_final());
                obs.set_reply_keys(self.reply_keys);
                #[cfg(not(all(
                    feature = "query-queryable",
                    feature = "codec-push",
                    feature = "codec-response-final"
                )))]
                obs.dispatch_event(event, &*owed);
                // The finals are staged in the dispatch's hold of the application half, one
                // window with the handler jobs before them, which a half shared by several faces
                // needs of its one queue.
                #[cfg(all(
                    feature = "query-queryable",
                    feature = "codec-push",
                    feature = "codec-response-final"
                ))]
                {
                    let route = <Multicast as TransportState<R, T>>::reply_route(&self.transport);
                    let mut arriving = ArrivingQueries {
                        holds: &self.final_holds,
                        fires: &self.fires,
                        send: move |rid, qos| route.send_final(rid, qos),
                    };
                    obs.dispatch_event_with_finals(
                        event,
                        &mut arriving,
                        &*owed,
                        &mut wz_session_core::reply_pass::NoReplyUnderLock,
                    );
                }
            });
        });
        self.drain_deferred_fires();
        #[cfg(feature = "codec-declare")]
        if let Some(mut rows) = left {
            while let Some(retraction) =
                R::with_mutex_mut(&self.observer, |obs| obs.next_member_row(&mut rows))
            {
                retraction.lend(|record| {
                    self.dispatch_multicast_iteration_event(
                        wz_session_core::driver_loop::IterationEvent::InPlace(record),
                    );
                });
            }
        }
    }

    /// R311ou — declare a LOCAL-only [`Subscriber`] on a MULTICAST session.
    /// Registers the callback in the observer's subscriber registry (fired by
    /// the multicast RX leg + the loopback leg of [`Self::publish`]); emits NO
    /// wire frame. A multicast session is connectionless and has no router to
    /// announce a subscription to — the B4 local-filter model — so unlike the
    /// unicast [`Session::declare_subscriber`] there is no
    /// `Declare(DeclSubscriber)` emit and no RAII retraction (`retraction:
    /// None`). The keyexpr never reaches the outbound wire, so the R300
    /// outbound pico-safety gate (run by the unicast routed path) does not
    /// apply; the one refusal is the subscriber table's ([`RegisterError`]),
    /// which holds the quota the session's creator stated. Whole-group
    /// subscriber-declaration exchange among multicast peers is a separate,
    /// later concern.
    pub fn declare_subscriber(
        &self,
        keyexpr: impl Into<String>,
        options: SubscribeOptions,
        callback: impl FnMut(&SampleRef<'_>) + Send + 'static,
    ) -> Result<Subscriber<R>, RegisterError> {
        let keyexpr_string = keyexpr.into();
        let (id, callback) =
            self.register_subscriber_local(&keyexpr_string, &options, ExclusiveCallback(callback))?;
        Ok(Subscriber {
            observer: self.observer.clone(),
            declaration_order: self.declaration_order.clone(),
            id,
            keyexpr: keyexpr_string,
            options,
            callback,
            armed: true,
            retraction: None,
        })
    }

    /// Declare a [`Queryable`] on a MULTICAST session: registered in this session's queryable
    /// registry and answered by the same deferred handler a unicast session's queryable is (run
    /// outside the observer lock), its replies and its `ResponseFinal` leaving on the group
    /// ([`Self::dispatch_multicast_iteration_event`]). It emits NO wire declaration, as
    /// [`Self::declare_subscriber`] emits none: a group member answers every query the group
    /// carries whether or not anyone was told of the queryable, which is how zenoh-pico's
    /// multicast transport behaves without `Z_FEATURE_MULTICAST_DECLARATIONS`. No outbound
    /// keyexpr gate applies, for the reason the subscriber's does not: the keyexpr never reaches
    /// the outbound wire. A registration the session's registry refuses (`MAX_QUERYABLES`, as its
    /// creator stated it) is returned as that refusal.
    #[cfg(all(feature = "transport-unicast", feature = "query-queryable"))]
    pub fn declare_queryable(
        &self,
        keyexpr: impl Into<String>,
        options: QueryableOptions,
        callback: impl FnMut(&QueryRef<'_>, &mut dyn ReplyOut) + Send + 'static,
    ) -> Result<Queryable<R, T>, RegisterError> {
        let keyexpr_string = keyexpr.into();
        let (cell, sink) =
            self.deferred_query_sink(options.stamp_timestamp_by(&self.policy), callback);
        let id = R::with_mutex_mut(&self.observer, |observer| {
            observer.with_app(|app| {
                app.queryables.register_sink(
                    &keyexpr_string,
                    options.allowed_origin,
                    options.complete,
                    crate::query_sink::BoxedQuerySink::new(sink),
                )
            })
        })?;
        Ok(Queryable {
            observer: self.observer.clone(),
            _marker: core::marker::PhantomData,
            id,
            keyexpr: keyexpr_string,
            options,
            cell,
            armed: true,
            retraction: None,
        })
    }
}

// R311nf — the UNICAST `Session` surface: `impl Session<R, T, Unicast>`. Every
// method here is unicast-only (it borrows the `SessionLinkActions` bundle via
// the now-infallible `self.actions()`, or names a `session_glue` type), so the
// typestate confines it to a `Session<R, T, Unicast>` — a `Session<R, T,
// Multicast>` simply does not have `dispatch_iteration_event` / `query` /
// `declare_*` (the illegal call is a compile error, not a runtime reject). The
// transport-agnostic surface (publish / observer / clock / drain / zid + the
// `register_subscriber_local` core) lives in the `impl<R, T, Tp> Session<R, T,
// Tp>` block above; the multicast-only surface lives in the `impl Session<R, T,
// Multicast>` block below. R311ou — `declare_subscriber` is now per-transport
// (it shares `register_subscriber_local`): the unicast one emits the routed
// `Declare(DeclSubscriber)`, the multicast one is local-only.
#[cfg(feature = "transport-unicast")]
impl<R: SessionRuntime, T: TimeSource> Session<R, T, Unicast> {
    /// Construct a new session bundle from existing handles.
    /// `actions` typically comes from
    /// `SessionLinkActions::new`;
    /// `observer` is a freshly-wrapped
    /// [`ApplicationLayerObserver::new`](crate::observer::ApplicationLayerObserver::new)
    /// inside the per-runtime mutex alias (`R::Mutex<...>`);
    /// `clock` is the shared `Arc<T>` monotonic source the session
    /// uses to compute reply-pending deadlines from
    /// [`QueryOptions::timeout_ms`] (R311cw fold-in — previously
    /// passed per-call to each `query` / `get` invocation).
    ///
    /// ## R236 — auto-wire self-echo dedup from `SessionInitParams.zid`
    ///
    /// `actions.params.zid` is a
    /// [`SessionZid`](wz_session_core::session_zid::SessionZid), one to sixteen bytes by
    /// construction (the wire-form `_z_id_t` range), and this constructor
    /// forwards it into the inbound subscriber registry via
    /// [`Session::set_own_zid`] so the application is shielded by the
    /// R231 self-echo dedup guard without writing an explicit hook
    /// against a future FSM `Established` event. Mirrors
    /// zenoh-pico's `_z_session_init` which stamps the local zid
    /// into `_z_session_t._local_zid` at session creation —
    /// `vendor/zenoh-pico/src/session/utils.c` @ `zn->_local_zid = *zid;`
    /// (`_z_session_init` sets it before any RX/TX driver runs).
    ///
    /// An application that wants to override or re-install the
    /// dedup zid after construction still has the explicit
    /// `set_own_zid` / `clear_own_zid` surface available.
    ///
    /// R311da — constructor lifts from the AP-bound `impl<T>`
    /// Session<TokioRuntime, T> block to the R-generic impl<R, T>
    /// Session<R, T> block. The observer parameter type lifts from
    /// the per-runtime alias `Arc<Mutex<...>>` (resolved to
    /// std::sync::Mutex on AP) to the trait-projected `Arc<<R as
    /// Runtime>::Mutex<...>>`; for R = TokioRuntime the resolved
    /// concrete type is identical so existing call sites
    /// (`Arc::new(Mutex::new(...))` where `Mutex` is the
    /// `crate::sync` alias) compile unchanged. The internal
    /// `set_own_zid` call composes generically over R because
    /// R311cz lifted that method too. Closes the R311cz carry.
    pub fn new(
        actions: Arc<SessionLinkActions<R, T>>,
        observer: Arc<<R as Runtime>::Mutex<ApplicationLayerObserver>>,
        clock: Arc<T>,
    ) -> Self
    where
        // R311y739 — the own-mapping install below hands the actions bundle to
        // the observer as a shared trait object, and the observer must stay
        // `Send` (it crosses into the drive task), so `Arc<Self>` needs the
        // bundle `Send + Sync + 'static`. Stated as ONE honest bound on the
        // composite rather than as three on `R`'s associated types: it is the
        // property the install actually needs, and every real runtime that
        // constructs a `Session` (all of them go through `TokioSession::new`)
        // already has it.
        SessionLinkActions<R, T>: Send + Sync + 'static,
    {
        // R236 — read the local zid from SessionInitParams BEFORE moving
        // `actions` into the transport sum, so the dedup install below needs
        // no fallible re-projection of a value this ctor builds as `Unicast`
        // by construction (R311ne — drops the defensive `if let Ok` that
        // re-asked a known-`Ok` question).
        let zid = actions.params.zid;
        // The snapshot the creator handed the session's machines, read before `actions` moves.
        let policy = actions.params.policy;
        // R311y450 — build THIS node's HLC once, here, from the same handshake
        // identity and role the dedup install below reads. Derived rather than
        // passed so the 100-plus existing `Session::new` call sites keep working
        // unchanged; the inputs are exactly zenoh's
        // (`enabled().get(whatami).then(|| ..)`, runtime/mod.rs:147), so a
        // peer / client session gets the non-stamping handle and only a
        // router-role one gets a clock. Its `clock-quality-stamping` policy is the snapshot's.
        // A session holds a session's limits alone, so its clock runs under the build's runtime
        // limits; a host that holds the node's builds the clock with them
        // ([`Self::with_timestamping`], [`Self::with_node_clock`]).
        let node_hlc = crate::node_clock::NodeHlc::for_node_by(
            &zid,
            actions.params.whatami,
            crate::node_clock::TimestampingEnabled::default(),
            &policy,
            &wz_session_core::limits::RuntimeLimits::BUILD,
        );
        // Told before the session dispatches anything, so no peer's Interest arrives first.
        let local_live = R::with_mutex_mut(&observer, |o| {
            #[cfg(feature = "declare-subscriber")]
            o.with_app(|app| {
                app.subscribers
                    .keep_interests(keeps_peer_interests(&policy))
            });
            o.read_app(|app| app.subscribers.local_live())
        });
        let querier_max_pending_queries =
            R::with_mutex_mut(&observer, |o| o.querier_max_pending_queries());
        #[cfg(feature = "query-queryable")]
        let final_holds = query_finals(R::with_mutex_mut(&observer, |o| o.max_pending_finals()));
        #[cfg(all(feature = "transport-unicast", feature = "query-queryable"))]
        let reply_bounds = R::with_mutex_mut(&observer, |o| o.reply_bounds());
        let session = Self::from_inner(SessionInner {
            // R311y554 — the default is the pre-policy behaviour; a host that
            // needs the drive-task hand-off opts in with
            // [`Self::with_local_delivery_drain`].
            local_delivery: LocalDeliveryDrain::default(),
            reply_keys: wz_session_core::reply_acceptance::ReplyKeyDialect::Zenoh,
            local_stage_wake: None,
            // R311nf — on `Session<R, T, Unicast>` the `transport` field IS the
            // `Arc<SessionLinkActions<R, T>>` payload (`<Unicast as
            // TransportState<R, T>>::Payload`); no enum-variant wrap.
            transport: actions,
            observer,
            declaration_order: Arc::new(R::new_mutex_held_across_waits(
                wz_session_core::owed_replies::OwedReplies::new(),
            )),
            local_live,
            querier_max_pending_queries,
            #[cfg(all(feature = "transport-unicast", feature = "query-queryable"))]
            reply_bounds,
            // R311kz — fresh deferred-fire queue per logical session;
            // every deferred sink (matching, decl listeners, data
            // planes) clones a handle out of it at registration.
            // R311lh — unconditional, see the field doc.
            fires: wz_session_core::deferred_fire::DeferredFireQueue::new(),
            shared_half: None,
            clock,
            node_hlc,
            policy,
            #[cfg(feature = "query-queryable")]
            final_holds,
            #[cfg(all(feature = "session-matching", feature = "declare-interest"))]
            matching_interests: Arc::new(std::sync::Mutex::new(std::collections::HashMap::new())),
            // R2690 — empty until the first dispatch refreshes it, which is
            // correct: a session that has dispatched nothing has been told
            // nothing, so "no declarations" is the true answer rather than an
            // unfilled one.
            #[cfg(all(
                feature = "adminspace-introspection-handlers",
                feature = "adminspace-core"
            ))]
            admin_declarations: Arc::new(R::new_mutex(Vec::new())),
            // R2702 — empty chains = access control disabled; see the twin
            // constructor above.
            #[cfg(feature = "access-acl")]
            interceptors_egress: Arc::new(
                R::new_mutex(crate::interceptor::InterceptorChain::new()),
            ),
            #[cfg(feature = "access-acl")]
            egress_policy: Arc::new(std::sync::atomic::AtomicBool::new(false)),
            #[cfg(all(
                feature = "declare-subscriber",
                feature = "declare-final",
                target_has_atomic = "64"
            ))]
            put_route: Arc::new(put_route::PutRouteMemo::new()),
            #[cfg(feature = "access-acl")]
            interceptors_ingress: Arc::new(R::new_mutex(
                crate::interceptor::InterceptorChain::new(),
            )),
            aggregation: Arc::new(std::sync::RwLock::new(
                crate::declaration_aggregation::DeclarationAggregation::none(),
            )),
            #[cfg(all(feature = "transport-unicast", feature = "declare-subscriber"))]
            aggregated_subscribers: Arc::new(std::sync::Mutex::new(
                std::collections::HashMap::new(),
            )),
        });
        // The spans of upstream's routing code, for a registration this session makes of what its
        // link declared: the node's own zid names them, as upstream's `demux` does.
        #[cfg(all(
            feature = "tracing-spans",
            any(feature = "declare-subscriber", feature = "declare-queryable")
        ))]
        {
            // A face over the half the faces of a node share opens none: each face would open them
            // again for every declaration the one half registers.
            let shares = R::with_mutex_mut(&session.observer, |observer| {
                observer.shares_application_half()
            });
            if !shares {
                session.open_routing_spans(&wz_session_core::zid_hex::zid_to_zenoh_hex(&zid));
            }
        }
        // Wire-arrived self-echo Pushes are dedup'd from session creation onward. The install
        // cannot be refused: a `SessionZid` is in the range `set_own_zid` checks.
        let _ = session.set_own_zid(zid.to_vec());
        // R311y739 — hand the inbound registries OUR id space, so a peer that
        // names an id WE declared (`M=0`, which zenoh PREFERS emitting once we
        // have declared one) resolves instead of being dropped.
        //
        // Installed HERE rather than left to the application for the same reason
        // R236 moved the zid install here: the fact is already authoritative at
        // construction — the actions bundle answers for our declarations and this
        // ctor is holding it — so making the application ask for it would only
        // create a way to forget. Unconditional: an empty table simply resolves
        // nothing, which is the same answer as no install, and the table fills
        // in later as `send_declare_keyexpr` runs.
        let own_space: Arc<dyn wz_session_core::wireexpr_resolve::OwnMappingSpace + Send + Sync> =
            session.actions().clone();
        session.set_own_mapping_space(own_space);
        // R2862 — and the POSIX SHM resolver, for the reason the two installs
        // above give: until this round only tests called `set_shm_resolver`, so
        // every shipped wz host negotiated SHM with a zenoh peer and then
        // dropped each SHM payload it was sent. Upstream's reader carries the
        // POSIX client whenever `shared-memory` is built
        // (`commons/zenoh-shm/src/reader.rs` @ `let client = self`), and wz
        // already refuses an SHM Put from a peer that did NOT negotiate SHM
        // (R311y516), so installing the reader for every session admits
        // nothing that negotiation did not.
        #[cfg(feature = "transport-shm")]
        session.set_shm_resolver(Box::new(
            wz_shm_host::shm_reader::ShmReaderResolver::global(),
        ));
        session
    }

    /// Rebuild this session's node clock against the `timestamping.enabled` map
    /// a HOST read out of its config document, bounded by `limits`, the runtime limits the
    /// host resolved for the node (`CLOCK_MAX_FORWARD_STEP_MS`).
    ///
    /// R2112 (open-debt item 102) — [`Self::new`] derives the clock from
    /// zenoh's shipped map LITERALLY, and that was the only reachable spelling:
    /// wz's config reader parsed `timestamping/enabled` into
    /// `ZenohNodeConfig::timestamping` and the value had nowhere to go, so the
    /// key was honoured by the reader and ignored by the node. The item's own
    /// note is why this is a BUILDER rather than a parameter on `new` — that
    /// ctor has over a hundred call sites, and every one of them wants exactly
    /// the default this method exists to displace.
    ///
    /// The role and identity are NOT re-supplied: they are already this
    /// session's handshake facts (`actions.params.whatami` / `.zid`), the same
    /// two `new` derived the clock from. Passing them again would be a second
    /// assertion of a fact the session already holds, and the two could drift.
    ///
    /// Chain it onto the ctor, as the other session builders are chained:
    ///
    /// ```text
    /// let session = TokioSession::new(actions, observer, clock)
    ///     .with_timestamping(TimestampingEnabled::default().with_role(role, on), &limits);
    /// ```
    pub fn with_timestamping(
        self,
        enabled: crate::node_clock::TimestampingEnabled,
        limits: &wz_session_core::limits::RuntimeLimits,
    ) -> Self
    where
        <Unicast as TransportState<R, T>>::Payload: Clone,
    {
        // The read of `transport.params` is taken BEFORE the mutable borrow so
        // the two do not overlap.
        let hlc = crate::node_clock::NodeHlc::for_node_by(
            &self.transport.params.zid,
            self.transport.params.whatami,
            enabled,
            self.policy(),
            limits,
        );
        self.with_node_clock(hlc)
    }

    /// R3064 -- install a node clock that was built ELSEWHERE, so every session of ONE node can
    /// share it. [`Self::with_timestamping`] builds a clock from this session's own identity and
    /// is right for a node that is one session; a host whose node is several sessions (a C
    /// session is one per face plus an in-process plane) built one clock per session, and two
    /// clocks with the same `uhlc::ID` are worse than none: uhlc's "unique across the system"
    /// guarantee stops holding while every individual stamp still looks well-formed
    /// ([`crate::node_clock::NodeHlc`]). Such a host builds the clock once and installs a clone
    /// of it here on each.
    pub fn with_node_clock(mut self, hlc: crate::node_clock::NodeHlc) -> Self
    where
        <Unicast as TransportState<R, T>>::Payload: Clone,
    {
        // R2543 — see `with_local_delivery_drain` for why this is `make_mut`.
        Arc::make_mut(&mut self.0).node_hlc = hlc;
        self
    }

    /// Borrow the outbound action handle. Useful when the caller
    /// needs to invoke non-publish methods like `send_declare_*` or
    /// `send_request_query` directly on the actions surface.
    ///
    /// R311nf — INFALLIBLE on `Session<R, T, Unicast>`: the `transport` field
    /// IS the `Arc<SessionLinkActions<R, T>>` payload, so this is a plain field
    /// borrow. The R311nc fallible `Result<_, SendWireError>` projection (whose
    /// `Err(UnsupportedVariant)` arm signalled "called on a multicast session")
    /// is retired: a multicast session is now a distinct type
    /// `Session<R, T, Multicast>` that simply has no `actions()` method, so the
    /// transport mismatch is a compile error rather than a runtime reject.
    pub fn actions(&self) -> &Arc<SessionLinkActions<R, T>> {
        &self.transport
    }

    /// Install what this session's link knows of the key ids every node of the deployment shares
    /// (`shared-key-ids`): the dictionary on the inbound registries, so an id the peer never
    /// declared and the dictionary holds resolves, and the dictionary with the link's key-wire
    /// form on the link's actions, so what is sent over it names its keys in that form. Called by
    /// the engine that made the session, before its link carries anything.
    #[cfg(feature = "shared-key-ids")]
    pub fn install_link_keys(&self, keys: wz_session_core::shared_key_ids::LinkKeys) {
        if let Some(ids) = keys.shared_ids().cloned() {
            R::with_mutex_mut(&self.observer, |observer| {
                observer.face().subscribers.set_shared_key_ids(ids);
            });
        }
        self.actions().install_link_keys(keys);
    }

    /// R3073 -- end the declarations this session just replayed to a NEW face with the
    /// `DeclareFinal` of the initial interest, when the peer hat does: upstream's peer acts as if
    /// a face it meets as a north-bound peer had asked for everything with an interest of id 0,
    /// answers with what it holds and ends it with that Final
    /// (`zenoh/src/net/routing/hat/peer/mod.rs` @ `let do_initial_interest =`), and the other
    /// end's open does not return before it has it (it waits out `scouting/delay` instead, and
    /// logs "Scouting delay elapsed before start conditions are met").
    ///
    /// The decision is [`wz_session_core::extbound::sends_initial_interest_final`] over this
    /// node's role, the role the handshake told it the remote has and the bound the remote
    /// announced on its Open, all read off the session's own link; a remote whose role never
    /// arrived is not met as a peer. Returns whether the Final went out. Call it LAST, after the
    /// session's declarations have been replayed, so the Final ends them and does not precede
    /// them.
    ///
    /// Always present and `false` in a build with neither `liveliness-token` nor
    /// `declare-subscriber`, which are the two features that compile the sender: such a build
    /// has no declaration to end, and a caller (the C ABI's registry) cannot name those features.
    pub fn send_initial_interest_final(&self) -> bool {
        #[cfg(any(feature = "liveliness-token", feature = "declare-subscriber"))]
        {
            use wz_session_core::extbound::INITIAL_INTEREST_ID;
            use wz_session_core::response_sink::DeclareReplySink;

            if !self.meets_remote_as_peer_hat() {
                return false;
            }
            let _ = self.actions().send_declare_final_reply(INITIAL_INTEREST_ID);
            true
        }
        #[cfg(not(any(feature = "liveliness-token", feature = "declare-subscriber")))]
        {
            false
        }
    }

    /// Whether this node and the remote meet as the peer hat's two north-bound peers: each end
    /// PUSHES what it declares and ends it with the `DeclareFinal` of the initial interest
    /// (`zenoh/src/net/routing/hat/peer/mod.rs` @ `let do_initial_interest =`). Every other pair
    /// is pull mode, where what a remote has declared to us is only what we asked for.
    ///
    /// Read off the session's own link: this node's role, the role the handshake told it the
    /// remote has and the bound the remote announced on its Open. A remote whose role never
    /// arrived is not met as a peer.
    #[cfg(any(feature = "liveliness-token", feature = "declare-subscriber"))]
    fn meets_remote_as_peer_hat(&self) -> bool {
        self.peer_hat_link() == Some(true)
    }

    /// [`Self::meets_remote_as_peer_hat`] with the third answer it hides: `None` while the
    /// remote's role has not arrived, which is not the same as a remote that is not a peer.
    #[cfg(any(feature = "liveliness-token", feature = "declare-subscriber"))]
    fn peer_hat_link(&self) -> Option<bool> {
        self.actions().meets_remote_as_peer_hat()
    }

    /// Whether a put on `keyexpr` need not be written to this session's link, because the
    /// remote has said it wants nothing that key reaches.
    ///
    /// That is only knowable on a peer-to-peer link, where the remote pushes its declarations
    /// and ends them with the `DeclareFinal` of the initial interest: before that final a
    /// declaration may simply not have arrived, and on any other pair (a router, a client)
    /// the remote declares only what it was asked for, so an absent subscriber says nothing.
    /// Upstream's peer hat routes a put the same way: to a face that holds a matching
    /// subscriber or whose subscriber interest is not yet finalized, and to no other
    /// (`zenoh/src/net/routing/hat/peer/pubsub.rs` @ `fn compute_data_route(`). A remote that
    /// never sends the final (zenoh-pico) is therefore always written to.
    ///
    /// One read of the remote's declarations under the observer's lock, which the put did not
    /// take before; `false` in a build without the subscriber plane.
    pub fn peer_wants_no_put_on(&self, keyexpr: &str) -> bool {
        #[cfg(all(
            feature = "declare-subscriber",
            feature = "declare-final",
            target_has_atomic = "64"
        ))]
        {
            use put_route::Link;
            let memo = &self.put_route;
            let epoch = memo.epoch(|| {
                R::with_mutex_mut(&self.observer, |obs| {
                    obs.face_ref().remote.subscribers().epoch()
                })
            });
            // Read BEFORE the answer is worked out: a declaration that lands in between moves the
            // epoch past this one, so the answer kept is a miss next time and never a stale hit.
            let seen = epoch.load(std::sync::atomic::Ordering::Acquire);
            let link = match memo.link_at(seen) {
                Some(link) => link,
                None => {
                    // The role arrives with the handshake. Until it has, the peer is written to
                    // and the question is asked again.
                    let Some(peer_hat) = self.peer_hat_link() else {
                        return false;
                    };
                    let link = if peer_hat { Link::PeerHat } else { Link::Other };
                    memo.set_link(link, seen);
                    link
                }
            };
            // Almost every link of a node that dials a router, and the whole cost of the
            // question there: two loads.
            if link == Link::Other {
                return false;
            }
            if let Some(skip) = memo.recall(keyexpr, seen) {
                return skip;
            }
            let skip = self.peer_wants_no_put_on_now(keyexpr);
            memo.remember(keyexpr, seen, skip);
            skip
        }
        #[cfg(all(
            feature = "declare-subscriber",
            feature = "declare-final",
            not(target_has_atomic = "64")
        ))]
        {
            self.peer_wants_no_put_on_now(keyexpr)
        }
        #[cfg(not(all(feature = "declare-subscriber", feature = "declare-final")))]
        {
            let _ = keyexpr;
            false
        }
    }

    /// [`Self::peer_wants_no_put_on`] worked out from the peer's declarations, without the memo.
    #[cfg(all(feature = "declare-subscriber", feature = "declare-final"))]
    fn peer_wants_no_put_on_now(&self, keyexpr: &str) -> bool {
        if !self.meets_remote_as_peer_hat() {
            return false;
        }
        R::with_mutex_mut(&self.observer, |obs| {
            obs.face_ref()
                .remote
                .subscribers()
                .initial_declarations_final()
                && !obs
                    .face_ref()
                    .remote
                    .subscribers()
                    .has_matching_at(keyexpr, Locality::Remote)
        })
    }

    /// R2815 — this session's own zenoh id, upstream's `session.zid()`
    /// (`zenoh/src/api/session.rs` @ `pub fn zid(&self) -> ZenohId {`).
    ///
    /// The value the handshake already sends: [`SessionInitParams::zid`]. It
    /// was reachable only by spelling that path, so the advanced entities that
    /// need their own session's id took it BY HAND instead — a subscriber's
    /// detection token was named with a zid the caller supplied, which could
    /// disagree with the session it rode on. An entity that asks the session
    /// cannot.
    ///
    /// A validated id, one to sixteen bytes by its type, so an entity that
    /// names itself by it has nothing to refuse
    /// ([`wz_session_core::sample::EntityGlobalId::of_session`]).
    ///
    /// [`SessionInitParams::zid`]: wz_session_core::session_init_params::SessionInitParams::zid
    pub fn zid(&self) -> wz_session_core::session_zid::SessionZid {
        self.transport.params.zid
    }

    /// The stamp a queryable declared with `options` replies with: this session's node identity and
    /// whether it stamps, the declaration's choice ([`QueryableOptions::with_stamp_timestamp`]) or,
    /// when it states none, this session's snapshot. Made here and nowhere else, so the identity a
    /// reply carries is the session's, which a callback cannot name. Make it before declaring and
    /// move it into the callback ([`NodeStamp`]).
    #[cfg(feature = "pubsub-timestamp")]
    pub fn queryable_stamp(&self, options: &QueryableOptions) -> NodeStamp {
        NodeStamp::new(&self.zid(), options.stamp_timestamp_by(&self.policy))
    }

    /// R311y450 — borrow THIS node's §5.18 clock, wz's counterpart of zenoh's
    /// `Runtime::hlc()` (`zenoh/src/net/runtime/mod.rs:336`).
    ///
    /// Every auto-stamp consumer on this session takes its clock from here and
    /// clones the handle (an `Arc` bump — the clone SHARES). Constructing a
    /// second [`NodeHlc`](crate::node_clock::NodeHlc) from this session's zid
    /// instead is the defect R311y450 removed: the two would derive the same
    /// `uhlc::ID` and keep separate `last_time`, so simultaneous stamps from two
    /// consumers could collide on `(time, zid)` while each stamp still looked
    /// well-formed.
    pub fn node_hlc(&self) -> &crate::node_clock::NodeHlc {
        &self.node_hlc
    }

    /// transport-shm — publish a SHM-backed payload. When this session has
    /// NEGOTIATED SHM, the REMOTE leg carries only the segment DESCRIPTOR (+ the
    /// 0x2 ext_shm marker) instead of the bytes — the receiver mmaps the segment
    /// off /dev/shm (zero-copy on the wire). Without negotiation the remote leg is
    /// the ordinary inline publish of the bytes read back from the segment, so the
    /// API is always usable. The LOCAL leg hands a subscriber of this session the
    /// chunk itself, as a remote receiver is handed it (R3059), and not a copy of
    /// its bytes. The caller may let go of `payload` as soon as this returns
    /// (R3038): the descriptor on the wire carries a reference the receiver
    /// releases, and the segment stays until it has.
    #[cfg(feature = "transport-shm")]
    pub fn publish_shm(
        &self,
        keyexpr: &str,
        payload: &dyn wz_shm_host::shm_buffer::ShmPublishable,
        mut opts: PublishOptions,
    ) -> Result<usize, PublishError> {
        // R311y818 — the third publish body, and the same `resolve_put` head.
        // Idempotent, so the inline remote leg below re-runs it as a no-op rather
        // than double-stamping.
        self.resolve_publish_timestamp(&mut opts);
        self.publish_shm_legs(
            keyexpr,
            payload,
            opts,
            |descriptor, meta| {
                wz_session_core::push_build::build_push_shm_literal(keyexpr, descriptor, meta)
            },
            |remote| self.publish(keyexpr, payload.bytes(), remote),
        )
    }

    /// transport-shm -- the two legs of an SHM publish, whatever its key: the REMOTE leg
    /// puts the descriptor on the wire where this session negotiated shared memory and
    /// `inline` sends the bytes where it did not, and the LOCAL leg hands a subscriber of
    /// this session the chunk.
    ///
    /// `inline` is given the options narrowed to `Locality::Remote`, because the local leg
    /// is this function's: an inline publish that delivered locally as well would hand a
    /// subscriber the bytes and then the chunk.
    #[cfg(feature = "transport-shm")]
    fn publish_shm_legs<B, E, I>(
        &self,
        loopback_keyexpr: &str,
        payload: &dyn wz_shm_host::shm_buffer::ShmPublishable,
        opts: PublishOptions,
        build: B,
        inline: I,
    ) -> Result<usize, PublishError>
    where
        B: FnOnce(
            &wz_session_core::extshm::ShmDescriptor,
            &wz_session_core::metadata::PushMetadata,
        ) -> Result<wz_session_core::wire::PushOwned, E>,
        E: Into<wz_session_core::send_wire_error::SendWireError>,
        I: FnOnce(PublishOptions) -> Result<usize, PublishError>,
    {
        #[cfg(feature = "codec-push")]
        if opts.allowed_destination.allows_remote() {
            // R3065 -- negotiating shared memory is not enough: the peer's reader must also
            // have a client for THIS chunk's protocol, or the descriptor is dropped on arrival
            // and the message is lost behind a success code. Otherwise the bytes go out.
            if self.actions().shm_admits(payload.protocol()) {
                self.send_shm_descriptor(payload, &opts, build)?;
            } else {
                inline(
                    opts.clone()
                        .with_locality(crate::locality::Locality::Remote),
                )?;
            }
        }
        #[cfg(not(feature = "codec-push"))]
        let _ = (build, inline);
        #[cfg(feature = "pubsub-allow-loop")]
        {
            Ok(self.deliver_shm_loopback(loopback_keyexpr, ShmHand::Borrowed(payload), &opts))
        }
        // No loopback in this build: nothing in this session can hear the publish.
        #[cfg(not(feature = "pubsub-allow-loop"))]
        {
            let _ = (loopback_keyexpr, payload, &opts);
            Ok(0)
        }
    }

    /// transport-shm -- [`Self::publish_shm`] on a DECLARED keyexpr: the wire names the key
    /// by `mapping_id` (and `inline_suffix` after the declared prefix) while the link holds the
    /// declaration and by its whole text, `loopback_keyexpr`, otherwise, and the loopback leg
    /// fires on `loopback_keyexpr`, as [`Self::publish_aliased`] does for bytes.
    ///
    /// A payload that lives in shared memory and a key that was declared are independent
    /// choices, and a program that makes both is owed the descriptor and not the bytes:
    /// without this the declared-key publish was the one SHM publish a program could make
    /// that silently copied. Everything that is not the key is [`Self::publish_shm`]'s,
    /// through the same two helpers.
    #[cfg(feature = "transport-shm")]
    pub fn publish_shm_aliased(
        &self,
        mapping_id: wz_session_core::wire_id::ExprId,
        inline_suffix: Option<&str>,
        loopback_keyexpr: &str,
        payload: &dyn wz_shm_host::shm_buffer::ShmPublishable,
        mut opts: PublishOptions,
    ) -> Result<usize, PublishError> {
        // The same `resolve_put` head as the two bodies around it; idempotent, so the
        // inline remote leg re-runs it as a no-op.
        self.resolve_publish_timestamp(&mut opts);
        self.publish_shm_legs(
            loopback_keyexpr,
            payload,
            opts,
            |descriptor, meta| {
                // Named as the bytes are, by what the link holds.
                let wire = self.named_on_link(
                    loopback_keyexpr,
                    GroupKey {
                        mapping_id,
                        suffix: inline_suffix,
                    },
                );
                match wire.mapping_id {
                    0 => wz_session_core::push_build::build_push_shm_literal(
                        loopback_keyexpr,
                        descriptor,
                        meta,
                    ),
                    mapping_id => wz_session_core::push_build::build_push_shm_aliased(
                        mapping_id,
                        wire.suffix,
                        descriptor,
                        meta,
                    ),
                }
            },
            |remote| {
                self.publish_aliased(
                    mapping_id,
                    inline_suffix,
                    loopback_keyexpr,
                    payload.bytes(),
                    remote,
                )
            },
        )
    }

    /// transport-shm -- [`Self::publish_shm_aliased`] with the loopback literal resolved from
    /// the outbound mapping table, as [`Self::publish_aliased_auto`] does for bytes. An id no
    /// prior declaration registered fires neither branch.
    #[cfg(feature = "transport-shm")]
    pub fn publish_shm_aliased_auto(
        &self,
        mapping_id: wz_session_core::wire_id::ExprId,
        inline_suffix: Option<&str>,
        payload: &dyn wz_shm_host::shm_buffer::ShmPublishable,
        opts: PublishOptions,
    ) -> Result<usize, PublishAliasError> {
        let mut loopback_keyexpr = self
            .actions()
            .resolve_outbound_mapping(mapping_id)
            .ok_or(PublishAliasError::UnknownMapping(mapping_id))?;
        if let Some(suffix) = inline_suffix {
            loopback_keyexpr.push_str(suffix);
        }
        Ok(self.publish_shm_aliased(mapping_id, inline_suffix, &loopback_keyexpr, payload, opts)?)
    }

    /// transport-shm -- whether a subscriber of this session hears a publish on `keyexpr` made
    /// with `opts`: the question the local leg of an SHM publish asks before it builds a view of
    /// the chunk. A caller that gives its chunk up asks it before the remote legs, so that a
    /// publish nobody here hears lets the chunk go as soon as those legs are done, and waits on
    /// this session's observer only while nothing of the publish is on the wire yet.
    #[cfg(feature = "transport-shm")]
    pub fn shm_loopback_heard(&self, keyexpr: &str, opts: &PublishOptions) -> bool {
        #[cfg(feature = "pubsub-allow-loop")]
        {
            opts.allowed_destination.allows_local()
                && self.policy.local_subscriber()
                && R::with_mutex_mut(&self.observer, |o| {
                    o.read_app(|app| app.subscribers.has_local_matching(keyexpr))
                })
        }
        // No loopback in this build: nothing in this session can hear the publish.
        #[cfg(not(feature = "pubsub-allow-loop"))]
        {
            let _ = (keyexpr, opts);
            false
        }
    }

    /// transport-shm -- the LOCAL leg of an SHM publish: any subscriber of this session that
    /// the options' locality reaches is handed the CHUNK, the page it lies on and not a copy
    /// of its bytes, with a reference of its own that goes back when it lets go
    /// ([`IssuedBuffer::receiver_view`](wz_shm_host::shm_buffer::IssuedBuffer::receiver_view)).
    /// Upstream hands a local subscriber the buffer (MEASURED against the real library), and
    /// the view is built only when a subscriber matches, so a publish nobody here listens to
    /// maps nothing. Returns the number of subscriber callbacks that fired.
    #[cfg(all(feature = "transport-shm", feature = "pubsub-allow-loop"))]
    fn deliver_shm_loopback(
        &self,
        keyexpr: &str,
        payload: ShmHand<'_>,
        opts: &PublishOptions,
    ) -> usize {
        if !self.shm_loopback_heard(keyexpr, opts) {
            return 0;
        }
        let mut sample = build_loopback_sample(keyexpr, payload.payload().bytes(), opts);
        // The chunk where it can be handed over; the copy built above when it cannot.
        if let Some(shared) = payload.into_view() {
            sample.payload = shared;
        }
        let staging = self.local_delivery_staging();
        let delivered = R::with_mutex_mut(&self.observer, |o| {
            o.with_app(|app| {
                wz_session_core::pubsub::LocalSubscribers::local_publish(
                    &mut *app.subscribers,
                    &mut (),
                    &sample.record(),
                )
            })
        });
        // R311y554 — same policy gate as `Session::publish`.
        self.drain_local_fires_if_inline(staging);
        delivered
    }

    /// transport-shm -- [`Self::deliver_shm_local_handle`] for a buffer this crate's provider
    /// issued: `payload` becomes the handle without a second reference, so when it is the
    /// chunk's only `Arc` the subscriber's view is still its sole holder.
    #[cfg(feature = "transport-shm")]
    pub fn deliver_shm_local_owned(
        &self,
        keyexpr: &str,
        payload: std::sync::Arc<wz_shm_host::shm_buffer::IssuedBuffer>,
        opts: PublishOptions,
    ) -> usize {
        self.deliver_shm_local_handle(
            keyexpr,
            wz_shm_host::shm_buffer::IssuedBuffer::into_send_handle(payload),
            opts,
        )
    }

    /// transport-shm -- the LOCAL leg of an SHM publish alone, for a caller that GIVES UP the
    /// payload: a subscriber of this session is handed the chunk, and when `payload` is the
    /// chunk's only handle the subscriber's view is its SOLE holder, so a callback that asks
    /// whether it may write the buffer again is told yes.
    ///
    /// R3069 -- the real library moves a put's buffer into the sample, and with the
    /// callback now running inside the put (`LocalDeliveryDrain::Caller`) the difference is
    /// visible: a borrowed owner leaves two holders and the buffer reads `SHM (IMMUT)` where
    /// the real library's reads `SHM (MUT)` (`zenoh/src/api/session.rs` @
    /// `callbacks.call(`, whose first argument consumes the message for the last callback).
    /// The remote legs of the same publish are the caller's, made first with the borrowing
    /// form, so a descriptor in flight is still a holder when there is one. The caller's handle
    /// is released after the view is built and before the callbacks run; where another handle
    /// of the chunk is alive the owner stays alive with it, which is the answer that other
    /// holder is owed.
    #[cfg(feature = "transport-shm")]
    pub fn deliver_shm_local_handle(
        &self,
        keyexpr: &str,
        payload: wz_session_core::extshm::ShmSendHandle,
        opts: PublishOptions,
    ) -> usize {
        #[cfg(feature = "pubsub-allow-loop")]
        {
            // The same `resolve_put` head as the publish bodies; idempotent.
            let mut opts = opts;
            self.resolve_publish_timestamp(&mut opts);
            self.deliver_shm_loopback(keyexpr, ShmHand::Handed(payload), &opts)
        }
        // No loopback in this build: nothing in this session can hear the publish.
        #[cfg(not(feature = "pubsub-allow-loop"))]
        {
            let _ = (keyexpr, payload, opts);
            0
        }
    }

    // R311mn (B2) — `observer` / `drain_deferred_fires` are
    // transport-agnostic and now live in the ungated impl block above.

    /// R311ld — the dispatch SSOT (session-review minor F closure):
    /// fan one drive-loop [`IterationEvent`](crate::session_glue::IterationEvent)
    /// into the observer under its lock, then drain the deferred-fire
    /// queue AFTER the lock drops — the lock/dispatch/drain pairing the
    /// F-6 contract requires, mechanized in one method so a dispatch
    /// site cannot forget the drain. The canonical drive-loop closure
    /// is now:
    ///
    /// ```text
    /// |event: IterationEvent<'_, '_>| session.dispatch_iteration_event(event)
    /// ```
    ///
    /// Uses the session's own actions handle as the flush sink (the
    /// same `Arc` the dispatch closures previously threaded by hand —
    /// [`Session::new`] receives it from the same bundle). A site that
    /// needs extra work under the same lock scope (e.g. the wz-ap-demo
    /// switchboard fan) uses
    /// [`Self::dispatch_iteration_event_with`]; a site that bypasses
    /// both and locks the observer directly retains the documented
    /// obligation to pair every dispatch with
    /// [`Self::drain_deferred_fires`].
    pub fn dispatch_iteration_event(&self, event: crate::session_glue::IterationEvent<'_, '_>)
    where
        SessionLinkActions<R, T>: Send + Sync + 'static,
    {
        self.dispatch_iteration_event_with(event, |_obs| {});
    }

    /// R311ld — [`Self::dispatch_iteration_event`] with an
    /// `under_lock` extension hook that runs INSIDE the same observer
    /// lock scope, after the registry fan + pending flush. The hook
    /// receives the locked observer; it carries the R311kj inline
    /// constraint (no observer-locking session API re-entry from inside
    /// it). The deferred-fire drain still runs after the lock drops,
    /// covering fires staged by the hook too.
    ///
    /// R311li — each queryable-matched request's ResponseFinal is
    /// staged as a deferred-fire JOB, contiguous (same observer lock
    /// window) with the handler jobs the registry fan just staged. A
    /// drainer takes the whole staged batch and runs it sequentially,
    /// so each rid's deferred handler replies precede its
    /// ResponseFinal on the wire EVEN when an auxiliary drainer (a
    /// query/publish tail, the sweep task) steals the batch — the
    /// ordering is structural, not drainer-identity-dependent. Inline
    /// (raw-registry) handler replies flush under the lock, before any
    /// staged job runs. The `SessionLinkActions: Send + Sync` bound is
    /// the deferred wire-emit capability: the tokio profile satisfies
    /// it (`Arc` + `Send + Sync` link sink); the MCU profile drives
    /// registries directly and never constructs these jobs.
    /// R2690 (§5.23) — rebuild this host's admin introspection answer from the
    /// observer's live declaration tables.
    ///
    /// ## Call it from wherever those tables MOVE
    ///
    /// Two sites do today, and they are two because the tables have two mutators,
    /// not because two seemed enough: [`Self::dispatch_iteration_event_with`] (an
    /// inbound `Decl*` / `Undecl*` record) and the link-loss flush
    /// (`crates/wz-runtime-tokio/src/reconnect.rs` @
    /// `flush_declarations_on_link_loss`, which empties them
    /// with no iteration event in sight — on a dead link there may be no further
    /// event at all, and a local GET would otherwise go on reporting a departed
    /// peer's subscriptions indefinitely).
    ///
    /// Safe to call more often than needed: it is a whole-state rebuild, so
    /// calling it twice for one mutation costs a rebuild and changes nothing.
    /// Calling it too SELDOM is the failure that matters, which is why the rule
    /// is stated as a property of the call sites rather than left to a list.
    ///
    /// MUST be called with `obs` already borrowed from the observer lock — the
    /// parameter is that borrow, not a handle to re-lock, which is what keeps the
    /// observer -> cache lock order the same here as on the handler's path.
    #[cfg(all(
        feature = "adminspace-introspection-handlers",
        feature = "adminspace-core"
    ))]
    pub(crate) fn refresh_admin_declarations(&self, obs: &ApplicationLayerObserver) {
        use wz_codecs::whatami::WhatAmI;
        use wz_session_core::zid_hex::zid_to_zenoh_hex;

        // The face's identity, resolved the same way the `sessions[]` leg
        // resolves it a few hundred lines below, so one node cannot name its peer
        // one way in one admin leg and another way in the next.
        let zid_hex = self.actions().peer_zid().map(|z| zid_to_zenoh_hex(&z));
        let face = zid_hex
            .as_deref()
            .map(|zid_hex| admin_declarations::AdminFace {
                zid_hex,
                whatami: self
                    .actions()
                    .peer_whatami_wire()
                    .and_then(WhatAmI::from_wire),
            });
        let built = admin_declarations::materialize(obs, face);
        R::with_mutex_mut(&self.admin_declarations, |slot| *slot = built);
    }

    pub fn dispatch_iteration_event_with(
        &self,
        event: crate::session_glue::IterationEvent<'_, '_>,
        under_lock: impl FnOnce(&mut ApplicationLayerObserver),
    ) where
        SessionLinkActions<R, T>: Send + Sync + 'static,
    {
        // A final the peer sends for an interest this node sent ends the wait that
        // `declarations_synced` reports on; the registries below read the same final for their own
        // interests, so this notes it without claiming it.
        self.actions().note_declare_finals_in(event);
        // A session whose `interest-answer` policy is off answers no Interest its peer sends on
        // this face, as zenoh-pico's unicast session answers none
        // (`vendor/zenoh-pico/src/session/interest.c` @ `// Nothing to do on unicast`): the
        // Interest is dropped unread, before any table reads it.
        if !self.policy.interest_answer() && lends_an_interest(&event) {
            return;
        }
        // What the dispatch owes the shared subscriber callbacks it matches is handed over when
        // this span ends, after the locks below are let go and before what the dispatch staged on
        // the queue runs, which is what the rows staged behind ([`sample_round`]).
        let round = sample_round::RoundScope::enter();
        // What the dispatch owes the peer (the declarations that answer the peer's interests) is
        // decided under the observer and sent once the observer is let go, all under the
        // declaration order ([`SessionInner::declaration_order`]).
        R::with_mutex_mut(&self.declaration_order, |owed| {
            self.arriving(|| self.dispatch_under_observer(event, under_lock, owed));
            owed.send_declarations(self.actions().as_ref());
        });
        drop(round);
        self.drain_deferred_fires();
    }

    /// Run `f`, a dispatch of what this session's link carried, with this session as the one the
    /// messages arrived on (`arrival`), when it is one face of a node whose faces share an
    /// application half: a row of that half was registered through another session, and what it
    /// owes the link (a query's replies) is sent on this one. A session alone has only its own rows.
    fn arriving<U>(&self, f: impl FnOnce() -> U) -> U {
        if self.shared_half.is_some() {
            arrival::arriving(self, f)
        } else {
            f()
        }
    }

    /// The part of [`Self::dispatch_iteration_event_with`] that holds the observer: the dispatch
    /// itself, and the decision of what it owes the peer, taken into `owed` and not sent.
    fn dispatch_under_observer(
        &self,
        event: crate::session_glue::IterationEvent<'_, '_>,
        under_lock: impl FnOnce(&mut ApplicationLayerObserver),
        owed: &mut wz_session_core::owed_replies::OwedReplies,
    ) where
        SessionLinkActions<R, T>: Send + Sync + 'static,
    {
        R::with_mutex_mut(&self.observer, |obs| {
            // R311y516 (transport-shm) — restamp the LIVE negotiated SHM
            // capability onto the subscriber registry BEFORE the un-swap can
            // run. This is wz's counterpart of the zenoh boundary that carries
            // the same guard: `TransportUnicastUniversal::trigger_callback`
            // wraps its `map_zmsg_to_shmbuf` in `if self.config.shm.is_some()`
            // (io/zenoh-transport/src/unicast/universal/rx.rs:50-51) before the
            // message reaches the app callback. Reading it here, per iteration,
            // rather than snapshotting at construction, is load-bearing:
            // `negotiate_shm_against_peer` is a monotonic `&=`, so a reconnect
            // can only drive the capability DOWN and a stale snapshot would
            // fail OPEN. The multicast dispatch path
            // ([`Self::dispatch_multicast_iteration_event`]) deliberately does
            // NOT stamp — a multicast registry has no SHM negotiation and stays
            // fail-closed at the field default.
            #[cfg(feature = "transport-shm")]
            {
                let negotiated = self.actions().is_shm();
                obs.face().subscribers.set_shm_negotiated(negotiated);
                // R3042 -- and onto the reply registry, which un-swaps a reply as
                // the subscriber registry does a push, behind the same gate.
                obs.face().replies.set_shm_negotiated(negotiated);
                // R3044 -- and the queryable registry, which un-swaps a query's
                // value behind the same gate.
                obs.face().queries.set_shm_negotiated(negotiated);
            }
            // R3040 -- hand the registry the means of ACKNOWLEDGING the peer's
            // shared-memory slices, before the un-swap can run, as the negotiated
            // flag above is. The Open exchange opens it (the counters the peer
            // names live in its auth segment), and a new establishment withdraws
            // the old one, so a registry never writes the counters of a peer this
            // session has moved on from. Taken, not read: the actions hold it only
            // until the registry has it, and a change is reported once.
            #[cfg(feature = "session-extshm")]
            if let Some(update) = self.actions().shm_take_handoff_update() {
                // R3042 -- the counters the peer named are the peer's, whichever
                // message a slice arrives in, so a reply's slice is acknowledged
                // through the same handoff a push's is.
                let shared: Option<std::sync::Arc<dyn wz_session_core::extshm::ShmHandoff>> =
                    update.map(std::sync::Arc::from);
                obs.face()
                    .subscribers
                    .set_shm_handoff_shared(shared.clone());
                obs.face().replies.set_shm_handoff_shared(shared.clone());
                obs.face().queries.set_shm_handoff_shared(shared);
            }
            // The observer may serve more than this session, so the session states its own
            // `query-unanswerable-final` value, from the snapshot it was handed, before each
            // dispatch, as it states its negotiated SHM capability above.
            obs.set_unanswerable_final(self.actions().params.policy.query_unanswerable_final());
            obs.set_reply_keys(self.reply_keys);
            // `declarations-synced-event` — the peer's `DeclareFinal` of the initial interest
            // turns the subscriber plane's flag on; read before and after, the dispatch that
            // turns it on is the one that tells the listeners, and one that finds it on already
            // (a peer repeating its final) tells nobody. A new establishment clears the flag with
            // the tables, so the next one is told again.
            #[cfg(feature = "declarations-synced-event")]
            let was_final = obs
                .face_ref()
                .remote
                .subscribers()
                .initial_declarations_final();
            // Each query takes its row of the session's Finals as it arrives, and the job that lets
            // go of the dispatch's hold is staged behind its handler jobs, in the dispatch's hold of
            // the application half: one window of the queue, which a half several faces share needs.
            #[cfg(feature = "query-queryable")]
            {
                let actions = self.actions().clone();
                let mut arriving = ArrivingQueries {
                    holds: &self.final_holds,
                    fires: &self.fires,
                    send: move |rid, qos| actions.send_response_final(rid, qos),
                };
                obs.dispatch_event_with_finals(
                    event,
                    &mut arriving,
                    &*owed,
                    &mut wz_session_core::reply_pass::NoReplyUnderLock,
                );
            }
            #[cfg(not(feature = "query-queryable"))]
            obs.dispatch_event(event, &*owed);
            #[cfg(feature = "declarations-synced-event")]
            if !was_final
                && obs
                    .face_ref()
                    .remote
                    .subscribers()
                    .initial_declarations_final()
            {
                obs.with_app(|app| app.declarations_final.fire());
            }
            // R2690 (§5.23) — refresh the admin introspection cache from the
            // tables this dispatch has just moved. AFTER `dispatch_event`, not
            // before: an inbound `DeclSubscriber` must be answerable by the very
            // next GET, and the GET that arrives in the SAME event was already
            // answered above (the queryable fan runs first inside `dispatch_event`
            // — `crates/wz-session-core/src/observer.rs` @
            // `self.queryables.dispatch_iteration_event`), so a
            // pre-dispatch refresh would report this event's declare one event
            // late for nothing.
            #[cfg(all(
                feature = "adminspace-introspection-handlers",
                feature = "adminspace-core"
            ))]
            self.refresh_admin_declarations(obs);
            // The liveliness gets that ended are pruned here, which sends nothing: the queryables
            // answer from their jobs and the answers to the peer's interests wait in `owed`, both
            // with the observer let go.
            obs.prune_ended_gets(self.actions().as_ref());
            under_lock(obs);
        });
    }

    /// Whether the peer has ended its initial declarations: it sent the `DeclareFinal` of the
    /// initial interest, so what the declaration listeners have been given is everything it held
    /// when this session was established. The other half of [`DeclEvent::Synced`]: that event
    /// reaches the listeners declared before the peer finished, and this answers for one declared
    /// after. `false` before the peer's final, and again once the link is lost.
    ///
    /// Not [`Self::declarations_synced`], which is about this node's declarations reaching the
    /// peer; this is about the peer's reaching this node.
    #[cfg(feature = "declare-subscriber")]
    pub fn peer_declarations_final(&self) -> bool {
        R::with_mutex_mut(&self.observer, |obs| {
            obs.face_ref()
                .remote
                .subscribers()
                .initial_declarations_final()
        })
    }

    /// Whether this session's declarations are in step with its peer right now (the synced state
    /// of `declaration-sync-pacing`): no paced replay is still owed to the peer, and
    /// every interest this node sent that asks for what exists now has been answered by its final,
    /// or has waited `DECLARATION_SYNC_FINAL_TIMEOUT_MS`. A session that sent no such interest and
    /// replays nothing is synced.
    ///
    /// A snapshot: a declaration made a moment later makes it stale. Use
    /// [`Self::wait_declarations_stable`] to wait for a state that holds.
    pub fn declarations_synced(&self) -> bool {
        self.actions().declarations_synced()
    }

    /// Waits until the declarations are synced and stay so for one pacing interval, or until
    /// `timeout` has passed. Returns whether they were stable in time.
    ///
    /// A declaration made, or withdrawn, while the wait runs restarts the check: the set the peer
    /// must hold has changed, and a sync that was true of the old set says nothing of the new one.
    /// The interval is `DECLARATION_SYNC_INTERVAL_MS` of the session's snapshot, the pace a paced
    /// replay is driven at. Both the interval and `timeout` are of the session's clock, as the
    /// sync it reads is.
    pub async fn wait_declarations_stable(&self, timeout: std::time::Duration) -> bool {
        let step = self.actions().params.limits.declaration_sync_interval_ms() as u64;
        let deadline = self
            .clock
            .now_monotonic_ms()
            .saturating_add(crate::runtime_impl::whole_ms(timeout));
        loop {
            let seen = self.actions().declaration_generation();
            let synced = self.actions().declarations_synced();
            let now = self.clock.now_monotonic_ms();
            if now >= deadline {
                return false;
            }
            self.clock.sleep(step.min(deadline - now)).await;
            if synced
                && seen == self.actions().declaration_generation()
                && self.actions().declarations_synced()
            {
                return true;
            }
        }
    }

    // R311mn (B2) — `clock` is transport-agnostic and now lives in the
    // ungated impl block above.

    /// R283 — `true` once the session-FSM has entered `Established`.
    /// Thin proxy over
    /// [`crate::session_glue::SessionLinkActions::is_established`];
    /// see that method's doc-comment for the underlying mechanism
    /// (the `record_established_at` Lua action wired to
    /// `Established.onentry` in `session_fsm_unicast.scxml`).
    ///
    /// Callers that emit Interest / declare wire frames pre-Established
    /// risk silent peer-side discard: the peer's `remote-interests`
    /// table is empty until handshake completes, so a pre-Established
    /// Interest never lands. The R283 gate on
    /// [`Self::declare_liveliness_subscriber_aliased`] enforces this
    /// invariant at the declare API boundary; callers wanting to time
    /// their declares against the FSM directly can poll this
    /// predicate. The non-aliased
    /// [`Self::declare_liveliness_subscriber`] remains best-effort —
    /// see its doc-comment for the asymmetric-gate carry.
    pub fn is_established(&self) -> bool {
        // R311nf — on `Session<R, T, Unicast>` `actions()` is the infallible
        // bundle borrow, so this is a direct proxy (the R311ne
        // `.unwrap_or(false)` that absorbed the multicast projection is gone;
        // a multicast session has no `is_established` — it has no unicast FSM).
        self.actions().is_established()
    }

    /// R311jp — zenoh-pico `zp_batch_start` parity: open a TX batching
    /// window. Subsequent network-message sends on this session (puts /
    /// queries / declares / replies) accumulate into one outbound
    /// transport frame — up to the negotiated `batch_size` byte budget —
    /// instead of flushing per message, until [`Self::batch_flush`] /
    /// [`Self::batch_stop`] drains the window (an overflow or an
    /// express-flagged publish drains it implicitly, mirroring pico).
    /// Idempotent on an already-open window.
    ///
    /// Errors with `SendWireError::FeatureDisabled` when the
    /// `transport-batching` feature is off (R311g signature stability).
    pub fn batch_start(&self) -> Result<(), SendWireError> {
        self.actions().batch_start()
    }

    /// R311jp — zenoh-pico `zp_batch_flush` parity: send the currently
    /// batched messages now, keeping the batching window open. No-op when
    /// nothing is batched.
    pub fn batch_flush(&self) -> Result<(), SendWireError> {
        self.actions().batch_flush()
    }

    /// R311jp — zenoh-pico `zp_batch_stop` parity: close the batching
    /// window and send the currently batched messages. Sends after this
    /// call flush per message again.
    pub fn batch_stop(&self) -> Result<(), SendWireError> {
        self.actions().batch_stop()
    }

    // R311mn (B2) — `set_own_zid` / `clear_own_zid` are transport-agnostic
    // and now live in the ungated impl block above.

    /// R229 — aliased-keyexpr counterpart of [`Session::publish`].
    /// Routes the wire branch through
    /// [`SessionLinkActions::send_push_aliased`] (Put) or
    /// [`SessionLinkActions::send_push_del_aliased`] (Del) so the
    /// peer resolves the keyexpr through its inbound mapping table
    /// (populated by an earlier
    /// [`SessionLinkActions::send_declare_keyexpr`] from this side),
    /// and routes the loopback branch through the same
    /// [`wz_session_core::pubsub::LocalSubscribers::local_publish`] as
    /// [`Session::publish`] using `loopback_keyexpr` as the resolved
    /// literal form.
    ///
    /// `inline_suffix = None` emits a pure-aliased Push (the declared
    /// literal is the full keyexpr). `inline_suffix = Some(s)` emits
    /// a composite Push (declared prefix + `s`) — the wire branch
    /// passes the pair through to the peer as-is; the loopback branch
    /// trusts `loopback_keyexpr` to already be the resolved form
    /// (typically `<declared prefix> + s`).
    ///
    /// ## Caller precondition
    ///
    /// `loopback_keyexpr` MUST equal the literal form the peer would
    /// resolve `(mapping_id, inline_suffix)` to through its inbound
    /// mapping table. Typical usage:
    ///
    /// 1. `session.actions().send_declare_keyexpr(7, "home/temp")` —
    ///    registers `7 -> "home/temp"` on the peer.
    /// 2. `session.publish_aliased(7, None, "home/temp", payload, opts)`
    ///    — wire carries `(id=7, suffix=None)`; loopback fires on the
    ///    literal `"home/temp"`.
    /// 3. `session.publish_aliased(7, Some("/kitchen"), "home/temp/kitchen", payload, opts)`
    ///    — wire carries `(id=7, suffix="/kitchen")`; loopback fires
    ///    on `"home/temp/kitchen"`.
    ///
    /// A wz-side outbound mapping table that auto-resolves the
    /// `loopback_keyexpr` from `(mapping_id, inline_suffix)` is an
    /// R230+ carry; until that lands, the caller's assertion is the
    /// single source of truth for the loopback literal.
    ///
    /// Returns the number of loopback subscriber callbacks that
    /// fired, same as [`Session::publish`].
    ///
    /// Mirrors zenoh-pico's `_z_write` with a `_z_declared_keyexpr_t`
    /// carrying both the aliased pair and the resolved literal —
    /// zenoh-pico embeds both forms in one type
    /// (`vendor/zenoh-pico/include/zenoh-pico/session/resource.h`),
    /// the wz R229 surface separates them for now since wz lacks the
    /// outbound mapping table that would produce them as a pair.
    pub fn publish_aliased(
        &self,
        mapping_id: wz_session_core::wire_id::ExprId,
        inline_suffix: Option<&str>,
        loopback_keyexpr: &str,
        payload: &[u8],
        mut opts: PublishOptions,
    ) -> Result<usize, PublishError> {
        // R311y818 — the same `resolve_put` head the literal body runs. wz
        // splits zenoh's one function into a literal and an aliased body; a
        // seam on only the literal one would leave every `PublisherAliased`
        // publishing bare.
        self.resolve_publish_timestamp(&mut opts);
        // W3 — remote wire leg `codec-push`-gated (see Session::publish);
        // a codec-push-less build elides it and runs loopback only.
        #[cfg(feature = "codec-push")]
        if opts.allowed_destination.allows_remote() {
            let reliable = opts.reliable_bool();
            let meta = opts.push_metadata();
            // R311mt (B5b-2b-1) — express batch-flush hint for the send
            // seam's unicast arm: the `flush_batch_if_express(meta)` parity
            // the prior `send_push_*_with_meta_aliased` carried inline now
            // rides the seam's `express` arm (drains the open batch window
            // after an express-flagged send). Moot without
            // `transport-batching`. Derivation byte-identical to the literal
            // `publish` (R311ms).
            // R311mv (session review) — `express` is the SSOT projection on
            // `PushMetadata` (`meta.is_express()`); the seam gates its *effect*
            // on `transport-batching`, so this site no longer forks on the
            // feature (the flag is always computable, only its batch-flush
            // effect is batching-gated). The prior inline derivation was
            // duplicated across `publish` (R311ms) and `publish_aliased`
            // (R311mt).
            let express = meta.is_express();
            // R311mt (B5b-2b-1) — build the aliased Put / Del as a
            // `NetworkMessage::Push` and route it through the
            // [`Self::send_network_message`] send seam instead of
            // `self.actions().send_push_*_with_meta_aliased` — the SECOND
            // data-plane op lifted off the unicast action bundle and onto the
            // seam (after the literal `publish`, R311ms), a further step
            // toward the B5b-2b `actions()` dismantling. Behaviour-preserving:
            // the seam's unicast arm runs the same `dispatch_push` + express
            // flush the `send_push_*_with_meta_aliased` pair did, and the
            // builder's `CodecError` maps to `SendWireError::Codec` exactly as
            // before (`From<SendWireError> for PublishError`). The
            // `resolve_outbound_mapping` lookup in `publish_aliased_auto`
            // stays on `actions()` — it is unicast keyexpr-table bookkeeping,
            // not a wire send.
            // A plain aliased Put is sent from the borrowed bytes, as the literal one is in
            // `Self::publish`: with the key as a one-id alias, the message is the id, the
            // QoS byte and the payload, and building an owned copy of them to encode once is
            // most of what the send costs. Not for a session that holds an egress policy: it is
            // judged on the owned message (`Self::egress_policy_active`); nor for one that
            // rewrites what it originates, which the bundle answers with `None`.
            let sent_plain = if opts.kind == SampleKind::Put
                && meta.is_plain_apart_from_qos()
                && !self.egress_policy_active()
            {
                // This body is the unicast session's, so the bundle is the send seam.
                // The bundle names the key from its record of the session's declarations: the
                // declared literal and the suffix the caller names, or the whole key.
                let actions = self.actions();
                match actions
                    .named_by(loopback_keyexpr, mapping_id)
                    .and_then(|key| {
                        actions.send_plain_put_qos(
                            key,
                            payload,
                            meta.qos,
                            wz_session_core::session_actions::SendAs {
                                reliable,
                                express,
                                priority: opts.priority_band(),
                            },
                        )
                    }) {
                    Some(sent) => {
                        sent?;
                        true
                    }
                    None => false,
                }
            } else {
                false
            };
            if !sent_plain {
                // Named as the plain lane names it, by what the link holds.
                let wire = self.named_on_link(
                    loopback_keyexpr,
                    GroupKey {
                        mapping_id,
                        suffix: inline_suffix,
                    },
                );
                let push = build_publish_push(opts.kind, loopback_keyexpr, wire, payload, &meta)?;
                // R311y-item3 — route through the QoS send seam with the band
                // derived from the SINGLE `opts.qos` source, so an aliased publish
                // rides the matching per-priority conduit exactly like the literal
                // `Self::publish` (was `send_network_message` = hard DEFAULT conduit,
                // which left the aliased path split while `publish` was unified). The
                // `_qos` seam is present wherever this `codec-push` + `transport-
                // unicast` leg compiles (same gate `Self::publish`'s remote leg uses).
                self.send_network_message_qos(
                    wz_session_core::network_message::NetworkMessage::Push(Box::new(push)),
                    reliable,
                    express,
                    opts.priority_band(),
                )?;
            }
        }
        #[cfg(not(feature = "codec-push"))]
        let _ = (mapping_id, inline_suffix);
        // R311cc — pubsub-allow-loop gates the aliased-publish
        // loopback fan-out (mirror of Session::publish gate).
        // R311db — observer access via R::with_mutex_mut (closure form).
        #[cfg(feature = "pubsub-allow-loop")]
        {
            let delivered = if opts.allowed_destination.allows_local()
                && self.has_local_subscriber(loopback_keyexpr)
            {
                let sample = build_loopback_sample(loopback_keyexpr, payload, &opts);
                let staging = self.local_delivery_staging();
                let delivered = R::with_mutex_mut(&self.observer, |observer| {
                    observer.with_app(|app| {
                        wz_session_core::pubsub::LocalSubscribers::local_publish(
                            &mut *app.subscribers,
                            &mut (),
                            &sample.record(),
                        )
                    })
                });
                // R311lh / R311lj — drain the loopback-staged fires;
                // gated on the local-delivery path, see `Session::publish`.
                // R311y554 — and on the session's `LocalDeliveryDrain`.
                self.drain_local_fires_if_inline(staging);
                delivered
            } else {
                0
            };
            Ok(delivered)
        }
        #[cfg(not(feature = "pubsub-allow-loop"))]
        {
            let _ = (loopback_keyexpr, payload, opts);
            Ok(0)
        }
    }

    /// R234 — auto-resolved counterpart of [`Self::publish_aliased`].
    /// Looks up `mapping_id` in the outbound keyexpr table populated
    /// by prior
    /// [`SessionLinkActions::send_declare_keyexpr`] calls, composes
    /// with `inline_suffix` per the same rule as the caller-asserted
    /// form (`id != 0, suffix = None` → declared literal; `id != 0,
    /// suffix = Some(s)` → declared literal + `s`), then routes both
    /// wire and loopback branches without the caller restating the
    /// resolved literal. Mirrors zenoh-pico's
    /// `_z_session_t._local_resources` lookup on the publish path
    /// (`_z_write` → `_z_resource_get_by_id`), retiring the R229
    /// caller-asserted `loopback_keyexpr` workaround on this surface.
    ///
    /// Returns `Err(PublishAliasError::UnknownMapping(id))` when no
    /// prior `send_declare_keyexpr` registered `mapping_id` OR when
    /// a subsequent `send_undeclare_kexpr` retracted it. In the
    /// error case NEITHER branch fires — sending a wire Push with an
    /// id the peer cannot resolve would also fail there, and
    /// running the loopback branch on a guess at the literal would
    /// silently mis-deliver. The caller treats `Err` as a contract
    /// violation (declare-before-publish ordering bug) and either
    /// re-declares the mapping or falls back to
    /// [`Self::publish_aliased`] with an explicit loopback literal.
    pub fn publish_aliased_auto(
        &self,
        mapping_id: wz_session_core::wire_id::ExprId,
        inline_suffix: Option<&str>,
        payload: &[u8],
        opts: PublishOptions,
    ) -> Result<usize, PublishAliasError> {
        let loopback_keyexpr = self.outbound_key(mapping_id, inline_suffix)?;
        Ok(self.publish_aliased(mapping_id, inline_suffix, &loopback_keyexpr, payload, opts)?)
    }

    /// The whole text of the key named by the declaration `mapping_id` of this session's outbound
    /// table and the rest of the key, `inline_suffix`: what a link whose peer was not told that
    /// declaration is sent (`Self::named_on_link`). An id the table does not hold is
    /// [`PublishAliasError::UnknownMapping`].
    fn outbound_key(
        &self,
        mapping_id: wz_session_core::wire_id::ExprId,
        inline_suffix: Option<&str>,
    ) -> Result<String, PublishAliasError> {
        let mut key = self
            .actions()
            .resolve_outbound_mapping(mapping_id)
            .ok_or(PublishAliasError::UnknownMapping(mapping_id))?;
        if let Some(suffix) = inline_suffix {
            key.push_str(suffix);
        }
        Ok(key)
    }

    /// [`Self::publish`]'s wire leg for a caller that may not wait for room: the frame is offered
    /// to this session's link once and is either on its queue ([`WireProbe::Queued`]) or not
    /// ([`WireProbe::NoRoom`]). A frame with no room is not sent, not counted as a congestion drop
    /// and does not ask the session to close, so the caller owns what becomes of it (see
    /// [`wz_session_core::admission_retry`]). Only the wire leg runs: the loopback leg is not a
    /// link and has no queue to lack room in, so the caller delivers to its own subscribers
    /// itself.
    ///
    /// The same egress policy, routing namespace, timestamp and metadata apply as to
    /// [`Self::publish`]. A payload too long to be sent whole without waiting between its
    /// fragments is sent as [`Self::publish`] sends it, with the wait, because a send that does
    /// not wait can never send it, however much room there is.
    #[cfg(feature = "codec-push")]
    pub fn publish_probe(
        &self,
        keyexpr: &str,
        payload: &[u8],
        opts: PublishOptions,
    ) -> Result<WireProbe, PublishError> {
        self.probe_wire(keyexpr, GroupKey::literal(keyexpr), payload, opts)
    }

    /// [`Self::publish_probe`] on a key named by the declaration `mapping_id` and the rest of the
    /// key, `inline_suffix`, whose whole text is `keyexpr`, as [`Self::publish_aliased`] names it:
    /// by the declaration while the link holds it, whole otherwise.
    ///
    /// # Panics
    ///
    /// When `mapping_id` is 0, which names no declaration (the frame builder refuses it as
    /// [`Self::publish_aliased`]'s does).
    #[cfg(feature = "codec-push")]
    pub fn publish_aliased_probe(
        &self,
        mapping_id: wz_session_core::wire_id::ExprId,
        inline_suffix: Option<&str>,
        keyexpr: &str,
        payload: &[u8],
        opts: PublishOptions,
    ) -> Result<WireProbe, PublishError> {
        assert!(
            mapping_id != 0,
            "publish_aliased_probe requires a non-zero mapping id; use publish_probe for a literal",
        );
        self.probe_wire(
            keyexpr,
            GroupKey {
                mapping_id,
                suffix: inline_suffix,
            },
            payload,
            opts,
        )
    }

    /// [`Self::publish_aliased_probe`] on an id this session's outbound table must hold, as
    /// [`Self::publish_aliased_auto`] requires: an id it does not know is
    /// [`PublishAliasError::UnknownMapping`] and nothing is offered to the link.
    #[cfg(feature = "codec-push")]
    pub fn publish_aliased_auto_probe(
        &self,
        mapping_id: wz_session_core::wire_id::ExprId,
        inline_suffix: Option<&str>,
        payload: &[u8],
        opts: PublishOptions,
    ) -> Result<WireProbe, PublishAliasError> {
        let keyexpr = self.outbound_key(mapping_id, inline_suffix)?;
        Ok(self.probe_wire(
            &keyexpr,
            GroupKey {
                mapping_id,
                suffix: inline_suffix,
            },
            payload,
            opts,
        )?)
    }

    /// The one body of the probing publishes: build the Push as the waiting publish does, put it
    /// through the same egress policy and namespace, and offer it to the link without a wait.
    #[cfg(feature = "codec-push")]
    fn probe_wire(
        &self,
        keyexpr: &str,
        wire: GroupKey<'_>,
        payload: &[u8],
        opts: PublishOptions,
    ) -> Result<WireProbe, PublishError> {
        use wz_session_core::session_actions::Unsent;

        let Some(StagedPush {
            msg,
            reliable,
            express,
            priority,
        }) = self.stage_wire_push(keyexpr, wire, payload, opts)?
        else {
            return Ok(WireProbe::Queued);
        };
        match self
            .actions()
            .try_send_network_message_qos(&msg, reliable, express, priority)
        {
            Ok(()) => Ok(WireProbe::Queued),
            Err(Unsent::NoRoom) => Ok(WireProbe::NoRoom),
            // The message is still this call's and already past the policy and the namespace, so
            // it goes to the floor of the send, which waits, and not through the stages again.
            Err(Unsent::Chain) => Ok(self
                .actions()
                .send_network_message_qos(msg, reliable, express, priority)
                .map(|()| WireProbe::Queued)?),
            Err(Unsent::Failed(e)) => Err(e.into()),
        }
    }

    /// `wire`, a key whose whole text is `keyexpr`, as this session's link names it: by the
    /// declaration while the link holds it (its own record of the session's declarations, or the
    /// dictionary of shared key ids) and it begins the key, and whole otherwise, as zenoh names a
    /// put on each face by the best declaration that face holds
    /// (`zenoh/src/net/routing/dispatcher/resource.rs` @
    /// `.unwrap_or_else(|| [&self.expr, suffix].concat().into())`).
    #[cfg(any(feature = "codec-push", feature = "transport-shm"))]
    fn named_on_link<'k>(&self, keyexpr: &'k str, wire: GroupKey<'k>) -> GroupKey<'k> {
        if wire.mapping_id == 0 {
            return wire;
        }
        self.actions()
            .named_by(keyexpr, wire.mapping_id)
            .map_or(wire, |named| named.wire().into())
    }

    /// The part of a publish's wire leg that comes before the link: the Push the options and the
    /// key name, put through the egress policy and the routing namespace. `None` when nothing is
    /// owed to the link, because the publish may not go remote or the policy consumed the message,
    /// as it does for a send that waits. The one place the probing and the reserved publishes build
    /// what they send, so that neither can send a different frame from the other.
    #[cfg(feature = "codec-push")]
    fn stage_wire_push(
        &self,
        keyexpr: &str,
        wire: GroupKey<'_>,
        payload: &[u8],
        mut opts: PublishOptions,
    ) -> Result<Option<StagedPush>, PublishError> {
        use wz_session_core::network_message::NetworkMessage;

        if !opts.allowed_destination.allows_remote() {
            return Ok(None);
        }
        self.resolve_publish_timestamp(&mut opts);
        let reliable = opts.reliable_bool();
        let meta = opts.push_metadata();
        let express = meta.is_express();
        let priority = opts.priority_band();
        let wire = self.named_on_link(keyexpr, wire);
        let push = build_publish_push(opts.kind, keyexpr, wire, payload, &meta)?;
        let Some((msg, express, priority)) = self.egress_stage(
            NetworkMessage::Push(Box::new(push)),
            reliable,
            express,
            priority,
        )?
        else {
            return Ok(None);
        };
        let msg = transport::namespace_egress_stage(self.actions(), msg)?;
        Ok(Some(StagedPush {
            msg,
            reliable,
            express,
            priority,
        }))
    }

    /// Promise this session's link room for one frame of a publish stated as `opts`, without
    /// waiting and without marking the link's lane congested: [`WireRoom::Granted`] with a
    /// reservation the publish is then sent under ([`Self::publish_reserved`]), or
    /// [`WireRoom::NoRoom`] when the lane has none. A publish that may not go remote owes the link
    /// nothing, and is granted a reservation that holds nothing.
    ///
    /// A session that cannot send at all (its link is down, or a congestion close was ordered) is
    /// [`PublishError::TransportUnavailable`], which is not a lack of room: the caller skips that
    /// link, as a send to it would be skipped.
    ///
    /// The room is the lane of the options' reliability and priority. An egress policy that
    /// rewrites a message's QoS (`access-qos-overwrite`) can send it on another lane than the one
    /// promised, which the reservation does not follow.
    #[cfg(feature = "codec-push")]
    pub fn reserve_wire(&self, opts: &PublishOptions) -> Result<WireRoom, PublishError> {
        if !opts.allowed_destination.allows_remote() {
            return Ok(WireRoom::Granted(WireReservation {
                permit: wz_session_core::link::RoomPermit::trivial(),
                #[cfg(all(feature = "transport-unicast", feature = "codec-push"))]
                staged: None,
            }));
        }
        match self
            .actions()
            .try_reserve_wire_room(opts.reliable_bool(), opts.priority_band())
        {
            Ok(Some(permit)) => Ok(WireRoom::Granted(WireReservation {
                permit,
                #[cfg(all(feature = "transport-unicast", feature = "codec-push"))]
                staged: None,
            })),
            Ok(None) => Ok(WireRoom::NoRoom),
            Err(e) => Err(e.into()),
        }
    }

    /// [`Self::reserve_wire`] for the WHOLE frame chain of the publish of `payload` on `keyexpr`
    /// with `opts`: the Push is built as the send builds it, measured in frames at this link's
    /// frame budget, and room for every one of them is promised at once, or none is
    /// ([`WireRoom::NoRoom`]). A publish sent under the reservation is that Push, and no frame of
    /// its chain asks for room, so none waits for room the publish itself holds and the chain is
    /// delivered whole or not at all.
    #[cfg(all(feature = "transport-unicast", feature = "codec-push"))]
    pub fn reserve_wire_chain(
        &self,
        keyexpr: &str,
        payload: &[u8],
        opts: &PublishOptions,
    ) -> Result<WireRoom, PublishError> {
        self.reserve_staged(keyexpr, GroupKey::literal(keyexpr), payload, opts)
    }

    /// [`Self::reserve_wire_chain`] on a key named by a declaration, as
    /// [`Self::publish_aliased_reserved`] names it.
    ///
    /// # Panics
    ///
    /// When `mapping_id` is 0, which names no declaration.
    #[cfg(all(feature = "transport-unicast", feature = "codec-push"))]
    pub fn reserve_wire_chain_aliased(
        &self,
        mapping_id: wz_session_core::wire_id::ExprId,
        inline_suffix: Option<&str>,
        keyexpr: &str,
        payload: &[u8],
        opts: &PublishOptions,
    ) -> Result<WireRoom, PublishError> {
        assert!(
            mapping_id != 0,
            "reserve_wire_chain_aliased requires a non-zero mapping id; use reserve_wire_chain for a literal",
        );
        self.reserve_staged(
            keyexpr,
            GroupKey {
                mapping_id,
                suffix: inline_suffix,
            },
            payload,
            opts,
        )
    }

    /// [`Self::reserve_wire_chain_aliased`] on an id this session's outbound table must hold, as
    /// [`Self::publish_aliased_auto`] requires: an id it does not know is
    /// [`PublishAliasError::UnknownMapping`] and nothing is reserved.
    #[cfg(all(feature = "transport-unicast", feature = "codec-push"))]
    pub fn reserve_wire_chain_aliased_auto(
        &self,
        mapping_id: wz_session_core::wire_id::ExprId,
        inline_suffix: Option<&str>,
        payload: &[u8],
        opts: &PublishOptions,
    ) -> Result<WireRoom, PublishAliasError> {
        let keyexpr = self.outbound_key(mapping_id, inline_suffix)?;
        Ok(self.reserve_staged(
            &keyexpr,
            GroupKey {
                mapping_id,
                suffix: inline_suffix,
            },
            payload,
            opts,
        )?)
    }

    /// The one body of the two chain reservations.
    #[cfg(all(feature = "transport-unicast", feature = "codec-push"))]
    fn reserve_staged(
        &self,
        keyexpr: &str,
        wire: GroupKey<'_>,
        payload: &[u8],
        opts: &PublishOptions,
    ) -> Result<WireRoom, PublishError> {
        let Some(staged) = self.stage_wire_push(keyexpr, wire, payload, opts.clone())? else {
            // Nothing goes on the wire, so nothing is owed to the link.
            return Ok(WireRoom::Granted(WireReservation {
                permit: wz_session_core::link::RoomPermit::trivial(),
                staged: None,
            }));
        };
        let frames = self
            .actions()
            .wire_frames_of(&staged.msg, staged.reliable)?;
        match self
            .actions()
            .try_reserve_wire_frames(staged.reliable, staged.priority, frames)
        {
            Ok(Some(permit)) => Ok(WireRoom::Granted(WireReservation {
                permit,
                staged: Some(staged),
            })),
            Ok(None) => Ok(WireRoom::NoRoom),
            Err(e) => Err(e.into()),
        }
    }

    /// [`Self::publish`]'s wire leg, sent under the room `reservation` holds: the frame goes to
    /// this session's link without the ask for room that [`Self::publish`] makes, since the
    /// promise is the room, and it is never a congestion drop for want of it. Only the wire leg
    /// runs, as for [`Self::publish_probe`].
    ///
    /// It waits for its conduit's lock, where a probe gives up: a promise that failed because
    /// another sender held the lock would break what the reservation was taken for. That lock is
    /// held across a wait for room only by a sender whose own wait ends at its deadline, and the
    /// promised room is not given to it. Under a reservation of one frame
    /// ([`Self::reserve_wire`]) a payload too long to be sent whole is sent with the ordinary wait
    /// between its fragments after the first; under one of the whole chain
    /// (`Self::reserve_wire_chain`) the Push it was measured for is sent and no fragment waits.
    ///
    /// The same egress policy, routing namespace, timestamp and metadata apply as to
    /// [`Self::publish`]. The reservation is given back when this returns, sent or refused.
    #[cfg(feature = "codec-push")]
    pub fn publish_reserved(
        &self,
        keyexpr: &str,
        payload: &[u8],
        opts: PublishOptions,
        reservation: WireReservation,
    ) -> Result<(), PublishError> {
        self.reserved_wire(
            keyexpr,
            GroupKey::literal(keyexpr),
            payload,
            opts,
            reservation,
        )
    }

    /// [`Self::publish_reserved`] on a key named by the declaration `mapping_id` and the rest of
    /// the key, `inline_suffix`, whose whole text is `keyexpr`, as [`Self::publish_aliased`]
    /// names it: by the declaration while the link holds it, whole otherwise.
    ///
    /// # Panics
    ///
    /// When `mapping_id` is 0, which names no declaration.
    #[cfg(feature = "codec-push")]
    pub fn publish_aliased_reserved(
        &self,
        mapping_id: wz_session_core::wire_id::ExprId,
        inline_suffix: Option<&str>,
        keyexpr: &str,
        payload: &[u8],
        opts: PublishOptions,
        reservation: WireReservation,
    ) -> Result<(), PublishError> {
        assert!(
            mapping_id != 0,
            "publish_aliased_reserved requires a non-zero mapping id; use publish_reserved for a literal",
        );
        self.reserved_wire(
            keyexpr,
            GroupKey {
                mapping_id,
                suffix: inline_suffix,
            },
            payload,
            opts,
            reservation,
        )
    }

    /// [`Self::publish_aliased_reserved`] on an id this session's outbound table must hold, as
    /// [`Self::publish_aliased_auto`] requires: an id it does not know is
    /// [`PublishAliasError::UnknownMapping`], nothing is offered to the link and the reservation
    /// is given back.
    #[cfg(feature = "codec-push")]
    pub fn publish_aliased_auto_reserved(
        &self,
        mapping_id: wz_session_core::wire_id::ExprId,
        inline_suffix: Option<&str>,
        payload: &[u8],
        opts: PublishOptions,
        reservation: WireReservation,
    ) -> Result<(), PublishAliasError> {
        let keyexpr = self.outbound_key(mapping_id, inline_suffix)?;
        Ok(self.reserved_wire(
            &keyexpr,
            GroupKey {
                mapping_id,
                suffix: inline_suffix,
            },
            payload,
            opts,
            reservation,
        )?)
    }

    /// The one body of the reserved publishes: build the Push as the waiting and the probing
    /// publish do, and hand it to the link under the reservation's room.
    #[cfg(feature = "codec-push")]
    fn reserved_wire(
        &self,
        keyexpr: &str,
        wire: GroupKey<'_>,
        payload: &[u8],
        opts: PublishOptions,
        reservation: WireReservation,
    ) -> Result<(), PublishError> {
        let WireReservation { permit, staged } = reservation;
        // A reservation of a whole chain was measured for its own Push: that Push is the one
        // sent, every frame of it under the room.
        if let Some(StagedPush {
            msg,
            reliable,
            express,
            priority,
        }) = staged
        {
            return Ok(self
                .actions()
                .send_network_message_reserved_chain(msg, reliable, express, priority, permit)?);
        }
        let Some(StagedPush {
            msg,
            reliable,
            express,
            priority,
        }) = self.stage_wire_push(keyexpr, wire, payload, opts)?
        else {
            return Ok(());
        };
        Ok(self
            .actions()
            .send_network_message_reserved(msg, reliable, express, priority, permit)?)
    }

    /// Send a plain Put on a key this session declared, to the peer, and nothing else: the
    /// message of a publisher whose options are fixed for the stream
    /// ([`PublishOptions::plain_put_params`]), without the per-message work the general
    /// [`Self::publish_aliased`] does for options that may differ each time (a clone of them,
    /// the timestamp resolution, a metadata bundle, the loopback leg).
    ///
    /// The caller owns what that work decided: that this session does not stamp what it
    /// publishes ([`Self::stamps_publishes`]) and that no subscriber of this session wants the
    /// Put ([`Self::has_local_delivery_for`]); a put for which either holds takes the general
    /// publish.
    ///
    /// A build that does not send plain Puts from borrowed bytes never has the parameters to
    /// call this with ([`PublishOptions::plain_put_params`] answers `None` there), and a session
    /// whose lane is closed ([`Self::plain_put_lane_open`]) is not asked; both answer with a
    /// refusal and not a send.
    pub fn publish_plain_declared(
        &self,
        keyexpr: &str,
        mapping_id: wz_session_core::wire_id::ExprId,
        payload: &[u8],
        params: &PlainPutParams,
    ) -> Result<(), PublishError> {
        // A session whose lane is closed is refused here, as a build that has no such path is:
        // this send never builds the message an egress policy reads or a namespace rewrites, so
        // letting it through would be sending around either. The caller (the C API's plain lane)
        // asks `Self::plain_put_lane_open` first and takes the general publish; this is the lock
        // on the door.
        if self.egress_policy_active() {
            return Err(PublishError::ExceedsCapacity);
        }
        #[cfg(feature = "codec-push")]
        {
            // `keyexpr` is the whole key the declaration names; the bundle names it by that
            // declaration from its own record.
            let actions = self.actions();
            match actions.named_by(keyexpr, mapping_id).and_then(|key| {
                actions.send_plain_put_qos(
                    key,
                    payload,
                    params.qos,
                    wz_session_core::session_actions::SendAs {
                        reliable: params.reliable,
                        express: params.express,
                        priority: params.priority,
                    },
                )
            }) {
                Some(sent) => Ok(sent?),
                None => Err(PublishError::ExceedsCapacity),
            }
        }
        #[cfg(not(feature = "codec-push"))]
        {
            let _ = (keyexpr, mapping_id, payload, params);
            Err(PublishError::ExceedsCapacity)
        }
    }

    /// Whether this session stamps what it publishes with its node clock, which makes every
    /// Put it sends carry a timestamp and so not a plain one.
    pub fn stamps_publishes(&self) -> bool {
        #[cfg(feature = "pubsub-timestamp")]
        {
            self.node_hlc.is_stamping()
        }
        #[cfg(not(feature = "pubsub-timestamp"))]
        {
            false
        }
    }

    /// Whether a subscriber of this session wants a Put on `keyexpr`: the answer the
    /// loopback leg of a publish acts on.
    pub fn has_local_delivery_for(&self, keyexpr: &str) -> bool {
        #[cfg(feature = "pubsub-allow-loop")]
        {
            self.has_local_subscriber(keyexpr)
        }
        #[cfg(not(feature = "pubsub-allow-loop"))]
        {
            let _ = keyexpr;
            false
        }
    }
}

// The query surface both transports share: one body that a unicast session and a multicast one
// both send through, so the two cannot drift apart as two copies of it would (R3049 recorded
// two copies of this body drifting twice). What differs per transport is asked of
// `TransportState`: the request id, how many remote finals a query waits for, and whether its
// value may travel as a shared-memory descriptor. Gated on `transport-unicast` because the
// option, selector and error types it names live there; a build with only the multicast
// transport has no query, as before.
#[cfg(feature = "transport-unicast")]
impl<R: SessionRuntime, T: TimeSource, Tp: TransportState<R, T>> Session<R, T, Tp> {
    /// R311lg — build the deferred staging sink a reply-stream
    /// registration installs: the z_get `query*` path stores it in the
    /// [`crate::reply::ReplyRegistry`]; R311lk routes the liveliness-get
    /// path through the same helper into its
    /// `LivelinessGetRegistry` (both share the `ReplySink` seam, so one
    /// staging helper backs both reply-stream planes). The
    /// user `(on_reply, on_final)` pair lives in a deferred-fire
    /// cell, and the registry-stored sink only copies each inbound
    /// reply out to its owned form ([`InboundReply`] — the existing AP
    /// retention form, no third reply struct) and stages one queue job
    /// per fire. The drain runs the user callbacks OUTSIDE the
    /// observer lock (the R311lf lock-free callback invariant on the
    /// reply/final plane), so they may re-enter any observer-locking
    /// session API — including issuing further queries or gets.
    ///
    /// The staged `on_final` job is the cell's LAST call: Final is
    /// terminal (the registry auto-removes the pending entry, so no
    /// later fire can stage), and retiring the cell drops the user
    /// closures promptly — outside every framework lock, unlike the
    /// pre-R311lg inline path which dropped them inside the observer lock
    /// window. It retires through `invoke_last` and not through a `kill`
    /// after the `invoke`: with a second drainer the `invoke` may only
    /// have backlogged the Final, and the `kill` would then discard it
    /// together with the replies queued ahead of it.
    #[cfg(any(feature = "query-get", feature = "liveliness-get"))]
    fn deferred_reply_sink(
        &self,
        on_reply: impl FnMut(&ReplyRef<'_>) + Send + 'static,
        on_final: impl FnMut(wz_session_core::wire_id::RequestId) + Send + 'static,
        told: wz_session_core::reply_sink::DeadlineTold,
    ) -> crate::reply_sink::BoxedReplySink {
        use crate::reply_sink::BoxedReplySink;
        let cell: wz_session_core::deferred_fire::DeferredListenerCell<R, BoxedReplySink> =
            wz_session_core::deferred_fire::DeferredListenerCell::new(BoxedReplySink::new(
                on_reply, on_final,
            ));
        let queue = self.fires.clone();
        let cell_for_reply = cell.clone();
        let staged_reply = move |view: &ReplyRef<'_>| {
            // Owned copy — a deferred fire outlives the dispatch borrow. The
            // projection is the wz-session-core SSOT (InboundReply::from_record),
            // so the attachment / encoding side-bands (A8b) thread through
            // here without this duplicating the per-arm projection.
            let owned = InboundReply::from_record(view);
            cell_for_reply.stage(&queue, move |sink| {
                use crate::reply_sink::ReplySink as _;
                sink.on_reply(&owned.record())
            });
        };
        let queue = self.fires.clone();
        let staged_final = move |rid: wz_session_core::wire_id::RequestId| {
            cell.stage_last(&queue, move |sink| {
                use crate::reply_sink::ReplySink as _;
                sink.on_final(rid)
            });
        };
        // The staging sink is the one the registry keeps and sweeps, so it is the one that tells
        // the get's deadline as its caller chose.
        BoxedReplySink::new(staged_reply, staged_final).with_deadline_told(told)
    }

    /// R239 — issue a query on `keyexpr` and route replies to
    /// `on_reply` (one fire per Reply or Err) plus `on_final` (one
    /// fire after every expected branch has emitted its Final).
    ///
    /// Routes both branches per `opts.allowed_destination`:
    ///
    /// * [`Locality::allows_remote`] → wire send via
    ///   [`SessionLinkActions::send_request_query`] with
    ///   `(mapping_id = 0, suffix = Some(keyexpr))` (literal-only at
    ///   R239; aliased / suffix-composite form is a follow-up).
    /// * [`Locality::allows_local`] → loopback fan via
    ///   [`crate::query::QueryableRegistry::local_query`] (R238)
    ///   into every locally-registered queryable that matches the
    ///   keyexpr pattern. Each emitted [`QueryReply`](crate::query::QueryReply) projects into
    ///   an [`InboundReply`] (via `From<QueryReply>`) and routes
    ///   through [`crate::reply::ReplyRegistry::deliver_local_reply`]
    ///   so the same callback fires regardless of wire vs loopback
    ///   origin — the R239 single-dispatch-path commitment.
    ///
    /// The rid is allocated through the transport
    /// ([`TransportState::alloc_request_id`]: the unicast link's counter, or a
    /// group's own) so wire and loopback branches see the same id; the
    /// [`crate::reply::ReplyRegistry`] pending entry registers with one final
    /// per peer the transport reaches (one on unicast, each member on a group)
    /// plus the loopback's, mirroring zenoh-pico's
    /// `_z_pending_query_t._remaining_finals` initialisation so
    /// `on_final` fires exactly once after every contributing branch
    /// has emitted its Final (loopback is synchronous so its Final
    /// arrives before this call returns; the wire Final arrives
    /// asynchronously via [`crate::reply::ReplyRegistry::dispatch_response_final`]).
    ///
    /// Order of effects:
    /// 1. Allocate `rid = actions.alloc_next_request_id()`.
    /// 2. Take the observer lock; register the pending entry on
    ///    `observer.replies`. If `allows_local()` holds, fan the
    ///    loopback inline (queryable callbacks → `QueryReply` →
    ///    `InboundReply` → `deliver_local_reply` → eventually
    ///    `deliver_local_final`) under the same lock so the
    ///    pending entry's `remaining_finals` decrement happens
    ///    while no Final from the wire can race in.
    /// 3. Drop the observer lock. If `allows_remote()` holds, dispatch
    ///    the outbound wire `Request(Query)` via
    ///    [`SessionLinkActions::send_request_query`].
    ///
    /// The wire send happens OUTSIDE the observer lock so the actions
    /// layer's outbound mutex (driver channel) doesn't nest with the
    /// observer mutex — order discipline mirrors
    /// [`Session::publish`]'s wire-after-loopback (or wire-only)
    /// dispatch pattern.
    ///
    /// Mirrors zenoh-pico's `_z_query` (`vendor/zenoh-pico/src/net/query.c`):
    /// `_z_unsafe_register_pending_query` inside the session mutex,
    /// `_z_send_n_msg` outside, `_z_session_deliver_query_locally`
    /// reads the local queryable table under the session mutex.
    ///
    /// R307 — gated on `feature = "query-get"`.
    ///
    /// R311y330 — this doc used to open: "The implication chain
    /// (`query-get` → `query-reply` + `query-queryable`) guarantees both the
    /// `ReplyRegistry` pending-entry registration and the loopback
    /// `QueryableRegistry::local_query` fan are available; the body holds no
    /// further per-feature cfg when query-get is ON." RETRACTED — both halves
    /// are false, and they were false in opposite directions:
    ///
    /// - The chain is `query-get = ["query-reply", "codec-request"]`
    ///   (wz-runtime-tokio/Cargo.toml:204). `query-queryable` is NOT implied,
    ///   deliberately: R311fq decoupled the responder plane, and that manifest's
    ///   own comment (`:201-203`) states the supported shape — "no queryable
    ///   capability ⇒ no local queryable to answer". A pure getter is a real
    ///   composition, not an accident. Only `query-reply` is guaranteed, and it
    ///   is what backs the `ReplyRegistry` half of the retracted sentence.
    /// - The body therefore DOES hold a further per-feature cfg: the loopback
    ///   fan gates on `query-queryable` at `:2053`, exactly the site the old
    ///   text claimed was guaranteed unnecessary. Its inline comment (`:2044`)
    ///   has described the real rule since R311fq — the rot was confined to
    ///   this rustdoc, 170 lines above the code it mis-described.
    ///
    /// Do not re-derive the old chain from this symbol's `source` pointer in the
    /// feature inventory either: it cites `wz-runtime-tokio/src/query.rs
    /// Session::get`, a 35-line re-export shell that contains neither
    /// `Session::get` nor any `query-get` gate (R311y330; the pointer is prose,
    /// nothing gates it).
    ///
    /// R311t — signature is type-ungated and Result-form. When
    /// `query-get` is OFF the body returns
    /// `Err(QueryAliasError::FeatureDisabled)` without touching the
    /// observer or emitting any wire frame; callers branch uniformly
    /// across consumer-feature subsets on the same enum that the
    /// aliased variants ([`Self::query_aliased`],
    /// [`Self::query_aliased_auto`]) already surface. Promoted from
    /// the R311s stub-form fall-through (sentinel `ReplyHandle(0)`)
    /// because the silent-no-op path was an honest-signal anti-pattern
    /// — callers that did not check the rid would silently misfile
    /// replies into a non-registration. The R311t transition costs
    /// ~22 internal-test callsites a `.expect()` chaining, which is
    /// the textbook price for the honest-signal property.
    pub fn query(
        &self,
        keyexpr: &str,
        opts: QueryOptions,
        on_reply: impl FnMut(&ReplyRef<'_>) + Send + 'static,
        on_final: impl FnMut(wz_session_core::wire_id::RequestId) + Send + 'static,
    ) -> Result<ReplyHandle, QueryAliasError> {
        self.query_via(
            QuerySelector::literal(keyexpr),
            opts,
            None,
            on_reply,
            on_final,
        )
    }

    /// transport-shm -- the query whose VALUE is a shared-memory buffer, the getter's
    /// counterpart of [`Self::publish_shm`]. When this session has NEGOTIATED SHM and
    /// the query may go remote, the wire carries the marker and the buffer's
    /// DESCRIPTOR in place of the bytes, as upstream's `get(..).payload(shm_buf)` does,
    /// and the receiver maps the segment. The SessionLocal leg, and a session that did
    /// not negotiate SHM, carry the bytes read back out of the segment, so the API is
    /// always usable. The caller may let go of `value` as soon as this returns: the
    /// descriptor on the wire carries a reference the receiver releases (R3038).
    ///
    /// The buffer IS the query's value: `opts.payload` is replaced by it, and
    /// `opts.encoding` still names its encoding.
    #[cfg(all(feature = "transport-shm", feature = "query-value"))]
    pub fn query_shm(
        &self,
        keyexpr: &str,
        mut opts: QueryOptions,
        value: &wz_session_core::extshm::ShmSendHandle,
        on_reply: impl FnMut(&ReplyRef<'_>) + Send + 'static,
        on_final: impl FnMut(wz_session_core::wire_id::RequestId) + Send + 'static,
    ) -> Result<ReplyHandle, QueryAliasError> {
        Self::adopt_shm_value(&mut opts, value);
        self.query_via(
            QuerySelector::literal(keyexpr),
            opts,
            Some(value),
            on_reply,
            on_final,
        )
    }

    /// The one body of every query this session sends: [`Self::query`],
    /// [`Self::query_shm`], [`Self::query_aliased`] and
    /// [`Self::query_aliased_auto`] differ in how the selector is spelled on the wire
    /// and in whether the value is a buffer, and in nothing else, so they are four
    /// spellings of one call. They were two copies of this body until R3049, and the
    /// copies had already drifted twice (R311y833, R311y836: the aliased getter kept a
    /// different promise for the same options). `shm_value` is the buffer whose
    /// descriptor the REMOTE leg carries in place of `opts.payload`; `None` is the
    /// ordinary query.
    fn query_via(
        &self,
        selector: QuerySelector<'_>,
        opts: QueryOptions,
        shm_value: Option<ShmValueRef<'_>>,
        on_reply: impl FnMut(&ReplyRef<'_>) + Send + 'static,
        on_final: impl FnMut(wz_session_core::wire_id::RequestId) + Send + 'static,
    ) -> Result<ReplyHandle, QueryAliasError> {
        #[cfg(not(feature = "query-get"))]
        {
            let _ = (selector, opts, shm_value, on_reply, on_final);
            Err(QueryAliasError::FeatureDisabled)
        }
        #[cfg(feature = "query-get")]
        {
            let rid = Tp::alloc_request_id(&self.transport);
            // A session whose `local-queryable` policy is off asks none of its own queryables, as
            // zenoh-pico's default build.
            let allows_local =
                opts.allowed_destination.allows_local() && self.policy.local_queryable();
            // One final per peer the transport reaches, plus the loopback's: a unicast session
            // reaches one peer, a group the members it holds now.
            let remote_targets = Tp::remote_query_targets(&self.transport);
            // A query with no peer to reach sends nothing: a group with no member, or one the
            // session was never told the membership of.
            let allows_remote = opts.allowed_destination.allows_remote() && remote_targets > 0;
            let expected_finals = opts
                .remote_finals(remote_targets)
                .saturating_add(u32::from(allows_local));
            // And one that reaches nobody at all is over at once, on the caller's thread, as
            // pico finishes it (`vendor/zenoh-pico/src/net/primitives.c` @
            // `_z_drop_handler_execute(dropper, arg);`): nothing is registered, and the final
            // runs before this returns.
            if expected_finals == 0 {
                let mut on_final = on_final;
                drop(on_reply);
                on_final(rid);
                return Ok(ReplyHandle::ended(rid));
            }
            // R262 — compute the absolute monotonic-ms deadline from
            // `self.clock.now_monotonic_ms()` + the effective timeout.
            // R311y326 — the effective timeout is `0` ONLY on a `query-timeout`-off
            // build; there `deadline_ms` is `None` and the pending entry survives
            // every sweep until a wire/loopback Final arrives. With the atom ON,
            // `effective_timeout_ms` resolves the `0` default to
            // `DEFAULT_QUERY_TIMEOUT_MS`, so a default query always arms a deadline
            // (§LEG A) — matching pico/zenoh, which never leave a client get
            // unbounded. The Session-
            // owned clock (R311cw fold-in) shares monotonic epoch with
            // `drive_session_until_terminal`'s `clock` parameter as long
            // as the application threads the same `Arc<T>` instance into
            // both `Session::new` and `drive_session_until_terminal`; this
            // is the contract every production caller honours (see
            // wz-ap-demo/src/runner.rs which builds one `session_clock`
            // and forks it through both call sites).
            // R311y317 — read the timeout through the gated accessor, NOT the
            // pub field: `opts.timeout_ms` bypasses `with_timeout_ms`'s gate,
            // and this site never touches `query_metadata`, so gating only the
            // wire threading would leave this deadline armed with
            // `query-timeout` off while every wire-byte test stayed green.
            let t = opts.effective_timeout_ms();
            let deadline_ms = (t > 0).then(|| self.clock.now_monotonic_ms() + t as u64);

            // R311lg — DEFERRED FIRE (the R311lf lock-free callback
            // invariant on the reply/final plane): the registry stores
            // a staging sink; `on_reply` / `on_final` run at a drain
            // site OUTSIDE the observer lock and may re-enter any
            // observer-locking session API. Loopback fires staged by
            // the `deliver_local_*` calls below are drained at this
            // method's tail, so SessionLocal replies still arrive
            // synchronously before `query` returns (pico parity:
            // `_z_session_deliver_query_locally` fires on the caller
            // thread, outside the session mutex).
            //
            // R311y321 — the sink is wrapped with this query's consolidation
            // mode, which is the APPLY half of `query-consolidation`: before
            // y321 the mode reached the wire as the Q_C ext and did nothing
            // locally. `effective_consolidation` is the gate (R311y317's "last
            // hop that knows"), so a build without the feature reads `None` here
            // and the wrapper is a passthrough — same delivery as pre-y321.
            //
            // R311y836 — the `.unwrap_or(None)` that used to stand here was the
            // DEFAULT-path divergence: a caller who named no mode got no
            // consolidation, where zenoh resolves the unnamed case to LATEST
            // (`zenoh/src/api/session.rs:2247-2252`). `resolved_consolidation`
            // is that resolution, `_time` carve-out included.
            //
            // `entity-timestamp-opt-in`: the query's choice about the timestamp is applied to
            // the callback the caller wrote, INSIDE the consolidating sink, so consolidation
            // still orders the replies by the timestamp and only the result is shown without it.
            let mut on_reply = on_reply;
            let expose_timestamp = opts.expose_timestamp_by(&self.policy);
            let on_reply = move |reply: &ReplyRef<'_>| {
                if expose_timestamp {
                    on_reply(reply);
                } else {
                    on_reply(&reply.without_timestamp());
                }
            };
            let sink = wz_session_core::reply_sink::ConsolidatingSink::new(
                opts.resolved_consolidation(),
                self.deferred_reply_sink(on_reply, on_final, opts.deadline_told()),
                self.policy.held_replies_at_deadline(),
            );
            // `pubsub-ts-stack`: a reply of an instrumented query is completed as it reaches the
            // registry, ahead of what the consolidation does with it, so a `Latest` query records
            // the receive of a reply when it arrives and not when the final releases it.
            #[cfg(feature = "pubsub-ts-stack")]
            let sink = sink.with_arrival(opts.reply_arrival().cloned());

            // R311dc — observer access migrates from `.lock().expect()` to
            // R::with_mutex_mut closure form (R311ct API). The closure body
            // performs all observer-side mutations (replies.register +
            // queryables.local_query + replies.deliver_local_*) under a
            // single lock acquisition, identical to the prior pattern; the
            // closure returns the ReplyHandle which propagates out.
            // R311ln (Finding B sibling) — register the pending sink,
            // THEN emit the wire Query, THEN fan the loopback, mirroring
            // zenoh-pico's `_z_query`
            // (`vendor/zenoh-pico/src/net/primitives.c:585-629`):
            // register the pending query under the session mutex, run
            // `_z_send_n_msg`, then `_z_session_deliver_query_locally`
            // ONLY when the send returned `_Z_RES_OK`, and
            // `_z_unregister_pending_query` on any failure. The R239
            // shape fanned the loopback inside the register lock BEFORE
            // the wire emit, so a failed `send_request_query` left the
            // pending entry as a permanent orphan — firing `on_final` on
            // the deadline sweep for a query the caller got an `Err`
            // from, plus staged loopback fires invoking `on_reply` for
            // that same failed query. Emitting first keeps the rollback
            // unregister-only: the rid is FRESH (`alloc_next_request_id`,
            // so no solicited reply can correlate before the send) and no
            // loopback has fanned yet, so dropping the pending entry
            // drops the sink and its deferred cell — a complete rollback
            // with no cell kill, the same shape as `liveliness_get`
            // (R311ll).
            // R311y833 — the pending entry is told which keyexpr this get was
            // asked under, so it can keep zenoh's stated guarantee that "Unless
            // explicitly requested via accept_replies, replies are guaranteed
            // to have key expressions that match the requested selector"
            // (`zenoh/src/api/session.rs:1181`). Measured before the fix: a
            // default `Session::query("demo/**")` delivered a reply keyed
            // `other/outside`, which zenoh (`session.rs:2847`) and pico
            // (`vendor/zenoh-pico/src/session/query.c:121`) both drop.
            //
            // The mode comes from `effective_accept_replies`, i.e. from the
            // selector parameters, so an `_anyke` GET — every `@adv` history /
            // recovery GET this tree already emits — keeps accepting replies
            // keyed on the cached sample's own expression.
            //
            // R3049 -- the guarantee is about the expression the caller asked under,
            // which is the selector's literal whichever way the wire spells it: the
            // same value the loopback fan matches queryables against. The aliased
            // getter used to carry its own copy of this gate.
            let accept = wz_session_core::reply_acceptance::ReplyAcceptance::for_query(
                selector.loopback_keyexpr,
                opts.effective_accept_replies_in(self.reply_keys),
            );

            // A query the registry refuses is registered nowhere and sent to no one.
            let handle = R::with_mutex_mut(&self.observer, |observer| {
                observer.face().replies.register_sink(
                    rid,
                    expected_finals,
                    deadline_ms,
                    accept,
                    sink,
                )
            })
            .map_err(QueryAliasError::Refused)?;

            // R3061 -- the buffer the REMOTE leg sends as a descriptor: `shm_value` is the
            // query's value whichever way it travels, and only a session that negotiated
            // SHM can carry it as one. The bytes in `opts.payload` serve the rest.
            #[cfg(feature = "transport-shm")]
            let descriptor_value = shm_value
                .filter(|value| allows_remote && Tp::shm_admits(&self.transport, value.protocol()));
            #[cfg(not(feature = "transport-shm"))]
            let descriptor_value = shm_value;

            // The body the session's own queryables are handed, made before anything is sent: a
            // part the codec refuses refuses the query whole, as a refused wire emit does. It
            // carries the GET's selector params (`_sn` / `_max`), so a SessionLocal queryable
            // filters as the wire path does.
            #[cfg(feature = "query-queryable")]
            let loopback = match allows_local
                .then(|| build_loopback_query(&opts))
                .transpose()
            {
                Ok(query) => query,
                Err(e) => {
                    R::with_mutex_mut(&self.observer, |observer| {
                        observer.face().replies.unregister(rid);
                    });
                    return Err(SendWireError::Codec(e).into());
                }
            };
            // The session's own leg takes the get's row of the session's Finals before anything is
            // sent, as a peer's query takes one as it arrives: with no row free the get is refused
            // whole, counted by the rows, and its caller told, so none of its own queryables runs
            // for it and no Request leaves.
            #[cfg(feature = "query-queryable")]
            if loopback.is_some()
                && !self.final_holds.lock().is_ok_and(|mut holds| {
                    holds.arrive(wz_session_core::query_plane::LOCAL_QUERY, rid, 0)
                })
            {
                R::with_mutex_mut(&self.observer, |observer| {
                    observer.face().replies.unregister(rid);
                });
                return Err(QueryAliasError::Refused(
                    wz_session_core::registry_error::RegisterError::TableFull,
                ));
            }

            if allows_remote {
                // R240 — thread QueryOptions metadata (target /
                // consolidation / attachment / timeout_ms) through the
                // wire branch. The R233 PushMetadata pattern is mirrored
                // here: empty bundle short-circuits to the no-metadata
                // builder so the byte-stable
                // `send_request_query` wire shape stays unchanged for
                // callers that pass `QueryOptions::default()`.
                #[allow(unused_mut)] // only the descriptor leg writes it
                let mut meta = opts.query_metadata();
                // R3048 -- on the descriptor leg the value rides as a list of
                // slices after the marker, so the plain slot must not carry it too.
                #[cfg(feature = "transport-shm")]
                if descriptor_value.is_some() {
                    meta.value = None;
                }
                // R311mu (B5b-2b-2) — build the Query as a
                // `NetworkMessage::Request` and route through the
                // [`Self::send_network_message`] send seam instead of
                // `self.actions().send_request_query[_with_meta]` — the Request
                // family lifted onto the seam (after the Push family,
                // R311ms/mt). The rid alloc + reply-pending register (above) +
                // the unregister-only rollback (below) stay session-level: the
                // seam emits the wire Query only, mirroring zenoh-pico keeping
                // `_z_register_pending_query` outside `_z_send_n_msg`.
                // reliable=true / express=false match the prior
                // `send_request_query` (dispatch_request reliable, no flush);
                // the builder's `CodecError` maps to `SendWireError::Codec`.
                // A selector of the id 0 and no text names no key: the bound the wire puts on a
                // key's length refuses it.
                // Named as the link's peer was told the declaration, whole until it was
                // (`TransportState::named_by`); a transport that names no key sends it as asked.
                let asked = GroupKey {
                    mapping_id: selector.mapping_id,
                    suffix: selector.suffix,
                };
                let named = match selector.mapping_id {
                    0 => asked,
                    id => Tp::named_by(&self.transport, selector.loopback_keyexpr, id)
                        .map_or(asked, |named| named.wire().into()),
                };
                let emit =
                    wz_session_core::wire_key::WireKey::from_parts(named.mapping_id, named.suffix)
                        .ok_or(sce_forge_runtime::codec::CodecError::LengthOutOfRange)
                        .and_then(|key| {
                            if meta.is_empty() {
                                wz_session_core::request_build::build_request_query(rid, key)
                            } else {
                                wz_session_core::request_build::build_request_query_with_meta(
                                    rid,
                                    key,
                                    &meta,
                                    wz_session_core::policy::QueryForm::of(self.policy()),
                                )
                            }
                        })
                        .map_err(SendWireError::Codec)
                        .and_then(|request| {
                            self.send_query_request(
                                request,
                                descriptor_value,
                                opts.encoding
                                    .clone()
                                    .map(wz_session_core::sample::CarriedEncoding::into_hint)
                                    .as_ref(),
                            )
                        });
                // R311ln — roll the pending entry back on a failed wire
                // emit (unregister-only; see the header comment).
                if let Err(e) = emit {
                    R::with_mutex_mut(&self.observer, |observer| {
                        observer.face().replies.unregister(rid);
                    });
                    return Err(e.into());
                }
            }

            // R311ln — loopback fan AFTER a successful wire emit (pico
            // parity: `_z_session_deliver_query_locally` runs only on
            // `ret == _Z_RES_OK`). R311fq — the in-process queryable fan
            // is gated on `query-queryable`: `observer.queryables` only
            // exists when this process selected the queryable responder
            // plane. A pure getter (query-queryable OFF) has no local
            // queryable to answer, so the loopback yields zero replies
            // and only the synthetic Final (below) fires.
            #[cfg(feature = "query-queryable")]
            if let Some(query) = loopback {
                // R3061 -- a value that is a chunk is handed to a local queryable AS the
                // chunk, the way a local subscriber is handed a published one. Looked up
                // only when some local queryable listens, because the view takes a
                // reference to the segment that nobody would release. `false` for
                // completeness is the wider test: a complete-only query that dispatch
                // then refuses just drops the view.
                #[cfg(feature = "transport-shm")]
                let local_value = shm_value
                    .filter(|_| {
                        R::with_mutex_mut(&self.observer, |observer| {
                            observer.read_app(|app| {
                                app.queryables
                                    .has_local_matching(selector.loopback_keyexpr, false)
                            })
                        })
                    })
                    .and_then(|chunk| chunk.receiver_view())
                    .map(|view| {
                        (
                            opts.encoding
                                .clone()
                                .map(wz_session_core::sample::CarriedEncoding::into_hint)
                                .unwrap_or_default(),
                            view,
                        )
                    });
                #[cfg(not(feature = "transport-shm"))]
                let local_value: Option<(
                    wz_session_core::sample::EncodingHint,
                    wz_session_core::link::RxBytes,
                )> = None;
                R::with_mutex_mut(&self.observer, |observer| {
                    let bounds = observer.reply_bounds();
                    // R311y321 residual closed: the GET's `target` is a
                    // Request-level slot the loopback body does not carry, so
                    // it rides the call. Use the GATED `effective_target()` —
                    // the SAME accessor the wire path (`query_metadata`) uses
                    // — NEVER the raw `opts.target` pub field: with
                    // `query-target` OFF that field is a bypassable pub write
                    // (R311y317), and reading it here would re-arm the
                    // completeness filter on the loopback leg in a build that
                    // cannot emit a target — the last-hop-that-knows trap the
                    // accessor exists to close. Gated, an `AllComplete` GET
                    // fires only complete SessionLocal queryables, as the wire
                    // path does; `query-target` OFF leaves the leg inert.
                    // R2594 — the GET's QoS rides the call beside its
                    // target, and it is the value a remote queryable reads
                    // off this GET's Request: the request default where the
                    // GET states none.
                    let envelope = wz_session_core::query::QueryEnvelope {
                        rid,
                        target: opts.effective_target(),
                        qos: opts.effective_qos(),
                        reply_keys: self.reply_keys,
                    };
                    // Each reply the session's own queryable makes is handed to the get where
                    // it is made, as a reply to a remote query is written onto the wire there.
                    observer.with_parts(|app, face| {
                        let mut pass = wz_session_core::reply_pass::ReplyPass::new(
                            bounds,
                            |parts: wz_session_core::reply_stage::ReplyParts<'_>| {
                                let inbound: InboundReply =
                                    wz_session_core::query::QueryReply::from_parts(&parts).into();
                                face.replies.deliver_local_reply(&inbound.record());
                            },
                        );
                        // The stack of the loopback leg is the query's own, not the wire's:
                        // the session's own queryables are not reached through a route.
                        #[cfg(feature = "pubsub-ts-stack")]
                        app.queryables.local_query_with_stack(
                            envelope,
                            selector.loopback_keyexpr,
                            &query,
                            local_value,
                            opts.ts_stack.as_ref(),
                            &mut pass,
                        );
                        #[cfg(not(feature = "pubsub-ts-stack"))]
                        app.queryables.local_query_with_value(
                            envelope,
                            selector.loopback_keyexpr,
                            &query,
                            local_value,
                            &mut pass,
                        );
                    });
                });
            }

            // R311y290 — BOTH drains are gated on `allows_local`, mirroring
            // [`Self::publish`], which drains only inside its `allows_local()`
            // arm ("a Remote-only publish stages nothing"). Everything this call
            // stages is loopback-only (the `deliver_local_reply` path + the
            // deferred local queryable handler jobs), so a Remote-only query has
            // nothing of its OWN to drain — but an UNGATED drain here still takes
            // the whole per-session queue and would run ANOTHER plane's staged
            // fires (e.g. a subscriber callback) on THIS caller's thread. That is
            // a real hazard for a caller whose dispatch runs on a different
            // thread (wz-capi-pico drives faces on a drive thread while a C app
            // thread calls `z_get`): the same callback context would run on two
            // threads at once. Gating restores "only the drive loop drains".
            //
            // Blast radius, stated precisely (R311y291 corrects R311y290, which
            // claimed this was "provably a no-op because no caller passes Remote
            // to query" — false: `with_allowed_destination` is the QUERY-side
            // setter, `with_locality` the PUBLISH-side one, and ~19 in-tree TEST
            // callers do pass `Locality::Remote` here). No in-tree PRODUCTION
            // caller passes `Locality::Remote` to `query`; the Remote query
            // callers are tests that stage nothing before this point, so draining
            // an empty queue made the gate OBSERVABLY inert for them (294/294 lib,
            // 72/72 query-filtered) — an empirical result, not a proof. It is not
            // statically guaranteed either: `GroupOptions::with_get_locality` and
            // `AdvancedSubscriberOptions::get_locality` are public knobs that can
            // carry `Remote` into `query` at runtime. What IS guaranteed is the
            // property this gate exists for: a Remote query stages nothing of its
            // own, so skipping the drain can lose none of ITS fires.
            if allows_local {
                // R311lg / R311li — drain the local queryable handlers, THEN
                // close the loopback half of the pending entry's
                // `remaining_finals` counter, so `on_final` fires after every
                // local `on_reply` (the pico
                // `_z_session_deliver_query_locally` emit-final-at-tail
                // ordering, preserved across the deferred handler shape).
                // Under `query-get` so a wire-only getter finalises the
                // loopback half even with no queryable plane (R311fq).
                //
                // R311y554 — the whole sequence moved into
                // [`Self::finalize_local_query`], because the ordering above is
                // exactly what a naive `LocalDeliveryDrain::DriveTask` breaks.
                // See that function.
                self.finalize_local_query(rid);
            }

            Ok(handle)
        }
    }

    /// Send the built query. On the descriptor leg (`shm_value`) the marker and the
    /// buffer's descriptor are put in the Query's chain first, and the reference the
    /// receiver will release is held by a guard that returns it if the frame does not
    /// build or the send refuses, so the count is only left raised for a frame that
    /// left (R3038). Without a buffer this is the ordinary send.
    #[cfg(feature = "query-get")]
    #[cfg_attr(not(feature = "transport-shm"), allow(unused_variables))]
    fn send_query_request(
        &self,
        request: wz_session_core::wire::RequestOwned,
        shm_value: Option<ShmValueRef<'_>>,
        encoding: Option<&wz_session_core::sample::EncodingHint>,
    ) -> Result<(), SendWireError> {
        #[cfg(feature = "transport-shm")]
        let (request, reference) = match shm_value {
            Some(value) => {
                let mut request = request;
                let reference = value.reserve_for_receiver();
                let wz_session_core::wire::RequestOwnedVariant::CodecZenohQuery(query) =
                    &mut request.body
                else {
                    unreachable!("a query is built as a Query body")
                };
                wz_session_core::request_build::attach_query_value_shm(
                    query,
                    &encoding.cloned().unwrap_or_default(),
                    &reference.descriptor(),
                )
                .map_err(SendWireError::Codec)?;
                (request, Some(reference))
            }
            None => (request, None),
        };
        self.send_network_message(
            wz_session_core::network_message::NetworkMessage::Request(Box::new(request)),
            /*reliable=*/ true,
            /*express=*/ false,
        )?;
        #[cfg(feature = "transport-shm")]
        if let Some(reference) = reference {
            reference.commit();
        }
        Ok(())
    }

    /// Make `value` the query's value: its bytes go in `opts.payload`, which serves every
    /// leg that cannot carry the buffer. The buffer itself rides beside the options into
    /// [`Self::query_via`], which decides per leg: the remote one sends the descriptor on a
    /// session that negotiated SHM, and the local one hands a queryable the chunk (R3061).
    #[cfg(all(feature = "transport-shm", feature = "query-value"))]
    fn adopt_shm_value(opts: &mut QueryOptions, value: &wz_session_core::extshm::ShmSendHandle) {
        opts.payload = Some(std::borrow::Cow::Owned(value.bytes().to_vec()));
    }

    /// R2962 — whether a REMOTE peer has declared a subscriber matching
    /// `keyexpr`, read off the registry the peer fills. The poll behind a
    /// publisher's matching status without the publisher: no handle is made and
    /// no Interest is taken, so calling it asks the peer nothing.
    ///
    /// `locality` gates the remote half exactly as `Publisher::get_matching_status`
    /// does; the session-local half is deliberately NOT read, because a caller
    /// that wants only what a peer says (zenoh-pico's default build counts no
    /// local subscriber) must be able to ask for that alone.
    ///
    /// Open-debt item 913 — on every transport: a group session's registry is filled by what
    /// its members declare on the group.
    pub fn remote_subscribers_match(&self, keyexpr: &str, locality: Locality) -> bool {
        #[cfg(feature = "declare-subscriber")]
        {
            R::with_mutex_mut(&self.observer, |obs| {
                obs.face_ref()
                    .remote
                    .subscribers()
                    .has_matching_at(keyexpr, locality)
            })
        }
        #[cfg(not(feature = "declare-subscriber"))]
        {
            let _ = (keyexpr, locality);
            false
        }
    }

    /// R2962 — the QUERYABLE-plane twin of [`Self::remote_subscribers_match`],
    /// `complete_required` being a querier whose target is `ALL_COMPLETE`.
    pub fn remote_queryables_match(
        &self,
        keyexpr: &str,
        locality: Locality,
        complete_required: bool,
    ) -> bool {
        self.remote_queryables_match_by(keyexpr, locality, complete_required, false)
    }

    /// [`Self::remote_queryables_match`] under the rule of zenoh's router tables when
    /// `by_inclusion` says so: a queryable of the peer answers only if its key includes
    /// `keyexpr`, complete or not (see
    /// [`QuerierCriterion::remote_includes`](wz_session_core::declare::queryable::QuerierCriterion::remote_includes)).
    pub fn remote_queryables_match_by(
        &self,
        keyexpr: &str,
        locality: Locality,
        complete_required: bool,
        by_inclusion: bool,
    ) -> bool {
        #[cfg(feature = "declare-queryable")]
        {
            R::with_mutex_mut(&self.observer, |obs| {
                obs.face_ref().remote.queryables().has_matching_at(
                    keyexpr,
                    locality,
                    complete_required,
                    by_inclusion,
                )
            })
        }
        #[cfg(not(feature = "declare-queryable"))]
        {
            let _ = (keyexpr, locality, complete_required, by_inclusion);
            false
        }
    }

    /// The two counters that move after every change to what a peer has declared to this
    /// session, subscribers first and queryables second, to be read without the session's
    /// lock ([`wz_session_core::declare::DeclEpoch`]). A reader that read both, computed an
    /// answer from [`Self::remote_subscribers_match`] / [`Self::remote_queryables_match`],
    /// and later finds both unchanged, holds an answer that is still true.
    ///
    /// `None` on a build without the two declaration planes: its reader asks the tables
    /// every time. The method exists only on a target with 64-bit atomics.
    #[cfg(target_has_atomic = "64")]
    pub fn remote_declaration_epochs(
        &self,
    ) -> Option<(
        Arc<std::sync::atomic::AtomicU64>,
        Arc<std::sync::atomic::AtomicU64>,
    )> {
        #[cfg(all(feature = "declare-subscriber", feature = "declare-queryable"))]
        {
            Some(R::with_mutex_mut(&self.observer, |obs| {
                (
                    obs.face_ref().remote.subscribers().epoch(),
                    obs.face_ref().remote.queryables().epoch(),
                )
            }))
        }
        #[cfg(not(all(feature = "declare-subscriber", feature = "declare-queryable")))]
        {
            None
        }
    }
}

#[cfg(feature = "transport-unicast")]
impl<R: SessionRuntime, T: TimeSource> Session<R, T, Unicast> {
    /// R241 — aliased-keyexpr counterpart of [`Session::query`].
    /// Mirror of [`Session::publish_aliased`] on the z_get side:
    /// the wire branch encodes the `(mapping_id, inline_suffix)`
    /// pair so the peer resolves the keyexpr through its inbound
    /// mapping table (populated by an earlier
    /// [`SessionLinkActions::send_declare_keyexpr`] from this side),
    /// while the loopback branch trusts `loopback_keyexpr` to
    /// already be the literal form the peer would resolve.
    ///
    /// `mapping_id = 0` is invalid for this surface — use
    /// [`Self::query`] for the literal-only path. `inline_suffix =
    /// None` emits a pure-aliased Query (declared literal is the
    /// full keyexpr); `inline_suffix = Some(s)` emits a composite
    /// Query (declared prefix + `s`).
    ///
    /// ## Caller precondition
    ///
    /// `loopback_keyexpr` MUST equal the literal form the peer would
    /// resolve `(mapping_id, inline_suffix)` to through its inbound
    /// mapping table. Use [`Self::query_aliased_auto`] to skip the
    /// caller assertion when the mapping was declared through this
    /// session's outbound table.
    ///
    /// Routes both branches per `opts.allowed_destination`, allocates
    /// rid through [`SessionLinkActions::alloc_next_request_id`],
    /// registers the pending [`crate::reply::ReplyRegistry`] entry
    /// with one final per branch (`QueryOptions::expected_finals`). Same
    /// lock-discipline as [`Self::query`]: observer locked during
    /// register + loopback fan, dropped before the wire dispatch.
    ///
    /// Mirrors zenoh-pico's `_z_query` with a
    /// `_z_declared_keyexpr_t` (`vendor/zenoh-pico/src/net/query.c`)
    /// carrying both the aliased pair and the resolved literal.
    ///
    /// mapping_id + inline_suffix + loopback_keyexpr are the aliased triple
    /// (`QuerySelector`'s three fields), opts is the metadata bundle, and the two
    /// closures are the on_reply / on_final consumer callbacks. Since R3049 the body
    /// is `query_via`, shared with the literal query.
    ///
    /// R311t — signature type-ungated and Result-form alongside
    /// [`Self::query`]. When `query-get` is OFF the body returns
    /// `Err(QueryAliasError::FeatureDisabled)`; the aliased variant
    /// already carried `Result<_, QueryAliasError>` for the
    /// `UnknownMapping` signal, so the FeatureDisabled variant
    /// (introduced at R311s) is now the active OFF arm here too.
    pub fn query_aliased(
        &self,
        mapping_id: wz_session_core::wire_id::ExprId,
        inline_suffix: Option<&str>,
        loopback_keyexpr: &str,
        opts: QueryOptions,
        on_reply: impl FnMut(&ReplyRef<'_>) + Send + 'static,
        on_final: impl FnMut(wz_session_core::wire_id::RequestId) + Send + 'static,
    ) -> Result<ReplyHandle, QueryAliasError> {
        self.query_via(
            QuerySelector {
                mapping_id,
                suffix: inline_suffix,
                loopback_keyexpr,
            },
            opts,
            None,
            on_reply,
            on_final,
        )
    }

    /// R241 — auto-resolved counterpart of [`Self::query_aliased`].
    /// Mirror of [`Self::publish_aliased_auto`] on the z_get side:
    /// looks up `mapping_id` in the outbound keyexpr table populated
    /// by prior [`SessionLinkActions::send_declare_keyexpr`] calls,
    /// composes with `inline_suffix` per the same rule as the
    /// caller-asserted form, then routes both wire and loopback
    /// branches without the caller restating the resolved literal.
    ///
    /// Returns `Err(QueryAliasError::UnknownMapping(id))` when no
    /// prior `send_declare_keyexpr` registered `mapping_id` OR when
    /// a subsequent `send_undeclare_kexpr` retracted it. In the
    /// error case NEITHER branch fires — sending a wire Query with
    /// an id the peer cannot resolve would also fail there, and
    /// running the loopback branch on a guess at the literal would
    /// silently mis-deliver replies into a stale pending entry. The
    /// caller treats `Err` as a contract violation
    /// (declare-before-query ordering bug) and either re-declares
    /// the mapping or falls back to [`Self::query_aliased`] with an
    /// explicit `loopback_keyexpr`.
    ///
    /// R311t — signature type-ungated and Result-form (unchanged
    /// from R311s in this method; the surface already carried
    /// `Result<_, QueryAliasError>` for `UnknownMapping` signaling).
    /// At R311t [`Self::query`] and [`Self::query_aliased`] also
    /// adopted Result-form, so the inner delegate call propagates
    /// the inner Result with `?` rather than re-wrapping an inner
    /// `ReplyHandle` in `Ok(...)`.
    pub fn query_aliased_auto(
        &self,
        mapping_id: wz_session_core::wire_id::ExprId,
        inline_suffix: Option<&str>,
        opts: QueryOptions,
        on_reply: impl FnMut(&ReplyRef<'_>) + Send + 'static,
        on_final: impl FnMut(wz_session_core::wire_id::RequestId) + Send + 'static,
    ) -> Result<ReplyHandle, QueryAliasError> {
        self.query_aliased_auto_via(mapping_id, inline_suffix, opts, None, on_reply, on_final)
    }

    /// transport-shm -- [`Self::query_aliased_auto`] whose VALUE is a shared-memory
    /// buffer, the aliased counterpart of [`Self::query_shm`] and the call a
    /// [`QuerierAliased`] makes. The wire carries the marker and the buffer's
    /// descriptor on a session that negotiated SHM, and the bytes read back out of the
    /// segment otherwise, exactly as [`Self::query_shm`] does.
    #[cfg(all(feature = "transport-shm", feature = "query-value"))]
    pub fn query_aliased_auto_shm(
        &self,
        mapping_id: wz_session_core::wire_id::ExprId,
        inline_suffix: Option<&str>,
        mut opts: QueryOptions,
        value: &wz_session_core::extshm::ShmSendHandle,
        on_reply: impl FnMut(&ReplyRef<'_>) + Send + 'static,
        on_final: impl FnMut(wz_session_core::wire_id::RequestId) + Send + 'static,
    ) -> Result<ReplyHandle, QueryAliasError> {
        Self::adopt_shm_value(&mut opts, value);
        self.query_aliased_auto_via(
            mapping_id,
            inline_suffix,
            opts,
            Some(value),
            on_reply,
            on_final,
        )
    }

    /// The body of [`Self::query_aliased_auto`] and its shared-memory sibling: the
    /// outbound mapping is resolved first, so an unknown id fires neither leg.
    fn query_aliased_auto_via(
        &self,
        mapping_id: wz_session_core::wire_id::ExprId,
        inline_suffix: Option<&str>,
        opts: QueryOptions,
        shm_value: Option<ShmValueRef<'_>>,
        on_reply: impl FnMut(&ReplyRef<'_>) + Send + 'static,
        on_final: impl FnMut(wz_session_core::wire_id::RequestId) + Send + 'static,
    ) -> Result<ReplyHandle, QueryAliasError> {
        #[cfg(not(feature = "query-get"))]
        {
            let _ = (
                mapping_id,
                inline_suffix,
                opts,
                shm_value,
                on_reply,
                on_final,
            );
            Err(QueryAliasError::FeatureDisabled)
        }
        #[cfg(feature = "query-get")]
        {
            let base = self
                .actions()
                .resolve_outbound_mapping(mapping_id)
                .ok_or(QueryAliasError::UnknownMapping(mapping_id))?;
            let loopback_keyexpr = match inline_suffix {
                None => base,
                Some(s) => {
                    let mut composed = base;
                    composed.push_str(s);
                    composed
                }
            };
            // R311cw — clock fold-in: `query_via` reads `self.clock` directly;
            // no clock parameter to thread.
            self.query_via(
                QuerySelector {
                    mapping_id,
                    suffix: inline_suffix,
                    loopback_keyexpr: &loopback_keyexpr,
                },
                opts,
                shm_value,
                on_reply,
                on_final,
            )
        }
    }

    /// R242 — declare a reusable [`Querier`] bound to `keyexpr` +
    /// `options`. The returned Querier holds a clone of this
    /// session and emits subsequent outbound queries through
    /// [`Querier::get`] without restating the keyexpr or options
    /// on every call.
    ///
    /// Unlike zenoh-pico's `z_declare_querier`, this constructor
    /// does NOT emit any wire frame at declare time — there is no
    /// peer-side state to register (the Query side has no
    /// `DeclareQueryable`-equivalent emitted from the requester
    /// side; queryables live on the responder). The "declaration"
    /// is purely a caller-side aggregation of (keyexpr, options).
    /// Matches the zenoh-pico C API ergonomically while skipping
    /// the no-op wire emit.
    ///
    /// Use [`Querier::get`] to issue each query; the rid allocator
    /// hands a fresh rid per call so concurrent gets through the
    /// same Querier remain independent.
    ///
    /// R311s — type-ungated. The body is a pure aggregator (no
    /// observer access, no wire emit) so the constructor compiles
    /// regardless of `query-get` feature state. Calling
    /// [`Querier::get`] on the returned handle without `query-get`
    /// returns `Err(QueryAliasError::FeatureDisabled)` (R311t
    /// Result-form transition — no wire frame, no callback
    /// registration).
    pub fn declare_querier(
        &self,
        keyexpr: impl Into<String>,
        options: QueryOptions,
    ) -> Querier<R, T> {
        let keyexpr = keyexpr.into();
        // R2577 — the QUERYABLES mirror of the publisher's ask, and it lands in
        // the same round for the reason the seam is shared: `Querier` has the
        // identical shape (`Clone`, no `Drop`, infallible by-value declare) and
        // `Querier::get_matching_status` reads a queryable registry the
        // neighbour fills only for a face that asked. zenoh-pico declares its
        // querier's filter the same way -- `vendor/zenoh-pico/src/api/api.c` @
        // `_z_write_filter_create(zs, &querier->_val._filter` with
        // `_Z_INTEREST_FLAG_QUERYABLES`.
        #[cfg(all(feature = "session-matching", feature = "declare-interest"))]
        self.acquire_matching_interest(MatchingPlane::Queryables, &keyexpr);
        Querier {
            session: self.clone(),
            keyexpr,
            options,
            slots: querier::QuerierSlots::with_limit(self.querier_max_pending_queries),
        }
    }

    /// R243 — aliased-keyexpr counterpart of [`Self::declare_querier`].
    /// Holds the `(mapping_id, inline_suffix, options)` triple so
    /// subsequent [`QuerierAliased::get`] calls route through
    /// [`Self::query_aliased_auto`] without restating them.
    ///
    /// Same no-wire-emit contract as [`Self::declare_querier`]: the
    /// outbound `send_declare_keyexpr` that registers `mapping_id`
    /// on the peer is the caller's earlier responsibility; this
    /// constructor only aggregates state on the caller side.
    ///
    /// R311s — type-ungated alongside [`Self::declare_querier`]; body
    /// is aggregator-only with no observer / wire dependency. The
    /// aliased querier's `.get` path returns
    /// `Err(QueryAliasError::FeatureDisabled)` via
    /// [`Session::query_aliased_auto`] when `query-get` is OFF
    /// (R311t Result-form transition).
    pub fn declare_querier_aliased(
        &self,
        mapping_id: wz_session_core::wire_id::ExprId,
        inline_suffix: Option<&str>,
        options: QueryOptions,
    ) -> QuerierAliased<R, T> {
        QuerierAliased {
            session: self.clone(),
            mapping_id,
            inline_suffix: inline_suffix.map(str::to_string),
            options,
            slots: querier::QuerierSlots::with_limit(self.querier_max_pending_queries),
        }
    }

    /// R244 — declare a reusable [`Publisher`] bound to `keyexpr` +
    /// `options`. Pub-side mirror of [`Self::declare_querier`]: the
    /// returned handle holds a clone of this session and emits
    /// subsequent outbound publishes through [`Publisher::put`] /
    /// [`Publisher::delete`] without restating the keyexpr or
    /// options on every call.
    ///
    /// Same no-wire-emit contract as [`Self::declare_querier`]:
    /// declaration is a caller-side aggregation only. Mirrors
    /// zenoh-pico's `z_declare_publisher` minus the wire-emitted
    /// `DeclarePublisher` record. That record is a router-side
    /// optimization hint (it lets a router pre-resolve the
    /// publisher's keyexpr), not a routing precondition: a
    /// publisher's `Put` carries its keyexpr inline, so a router
    /// (zenohd) routes wz's Puts whether or not a `DeclarePublisher`
    /// preceded them — verified e2e against zenohd (the Layer Z
    /// publish leg, `wz_publish_routes_through_zenohd_to_pico_zsub`).
    /// wz elides the declaration; the data plane is unaffected.
    /// (R311pb — the prior "wz is router-less today" justification
    /// predated the R311ou+ routed-declare zenohd interop.)
    pub fn declare_publisher(
        &self,
        keyexpr: impl Into<String>,
        options: PublishOptions<'static>,
    ) -> Publisher<R, T> {
        let keyexpr = keyexpr.into();
        // R2577 — ASK THE NEIGHBOUR FOR THE DECLARATIONS THIS PUBLISHER'S
        // MATCHING STATUS IS COMPUTED FROM, at DECLARE time, which is where
        // both upstreams ask. Until this round the only asker was
        // `declare_matching_listener`, so a bare `get_matching_status()` poll
        // read a registry nobody had been asked to fill. Refcounted by keyexpr
        // (see the `matching_interests` field doc) because `Publisher` is
        // `Clone`.
        //
        // Under `aggregation/publishers` the interest names the aggregate that
        // includes the key, and every publisher under it shares the one
        // interest (`zenoh/src/api/session.rs` @ `.aggregated_publishers`).
        //
        // A publisher whose destination is its own session alone asks nothing:
        // no remote subscriber can match it, and upstream declares no interest
        // for one (`zenoh/src/api/session.rs` @ `let declared_pub = (destination != Locality::SessionLocal)`).
        #[cfg(all(feature = "session-matching", feature = "declare-interest"))]
        let interest_key = options
            .allowed_destination
            .allows_remote()
            .then(|| self.publisher_interest_key(&keyexpr));
        #[cfg(all(feature = "session-matching", feature = "declare-interest"))]
        if let Some(key) = &interest_key {
            self.acquire_matching_interest(MatchingPlane::Subscribers, key);
        }
        Publisher {
            session: self.clone(),
            keyexpr,
            #[cfg(feature = "pubsub-timestamp")]
            stamps: options.stamp_timestamp_by(&self.policy),
            options,
            #[cfg(all(feature = "session-matching", feature = "declare-interest"))]
            interest_key,
        }
    }

    /// The key a publisher on `keyexpr` asks for subscribers on: the first publisher aggregate
    /// that includes it, else the key itself.
    #[cfg(all(feature = "session-matching", feature = "declare-interest"))]
    pub(crate) fn publisher_interest_key(&self, keyexpr: &str) -> String {
        self.aggregation
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .publisher_aggregate(keyexpr)
            .unwrap_or(keyexpr)
            .to_string()
    }

    /// R2577 — take a reference on this keyexpr's matching Interest, emitting
    /// it the first time and never again while a handle stands.
    ///
    /// The emit has no error channel to return into: `declare_publisher` and
    /// `declare_querier` are infallible by value and every caller in the tree
    /// relies on that. A failed emit is therefore DROPPED exactly as a dead
    /// link drops it -- the same `F2` argument
    /// `SessionActions::send_interest_final` records for the retraction side --
    /// and the refcount is still taken, so the Final stays balanced. What that
    /// costs is stated rather than hidden: on a transport that was down at
    /// declare time the matching registry stays empty until a reconnect
    /// replays the cached Interest (`cache_matching_interest`, which
    /// `send_interest_kinds` writes).
    #[cfg(all(feature = "session-matching", feature = "declare-interest"))]
    pub(crate) fn acquire_matching_interest(&self, plane: MatchingPlane, keyexpr: &str) {
        self.acquire_matching_interest_as(plane, keyexpr, None);
    }

    /// [`Self::acquire_matching_interest`] naming the key as `form` says,
    /// `None` being the literal keyexpr with no aggregate. R2962.
    ///
    /// The table is keyed by the LITERAL, so a second reference on a key whose
    /// Interest already stands takes the first asker's form and emits nothing.
    #[cfg(all(feature = "session-matching", feature = "declare-interest"))]
    pub(crate) fn acquire_matching_interest_as(
        &self,
        plane: MatchingPlane,
        keyexpr: &str,
        form: Option<&InterestForm>,
    ) {
        let key = (plane, keyexpr.to_string());
        let mut table = match self.matching_interests.lock() {
            Ok(t) => t,
            Err(poisoned) => poisoned.into_inner(),
        };
        if let Some((_, refs)) = table.get_mut(&key) {
            *refs += 1;
            return;
        }
        // A session with no interest id left asks nothing and holds no reference: the release
        // of the handle then finds no entry and sends no Final, as for a key never asked.
        let Some(interest_id) = self.actions().alloc_next_interest_id() else {
            return;
        };
        let interest_id = u64::from(interest_id);
        table.insert(key, (interest_id, 1));
        drop(table);
        let (aggregate, mapping_id, suffix) = match form {
            Some(f) => (f.aggregate, f.mapping_id, f.suffix.as_deref()),
            None => (false, 0, Some(keyexpr)),
        };
        let _ = self.actions().send_interest_kinds(
            interest_id,
            wz_session_core::session_actions::InterestAsk {
                kinds: plane.kinds(),
                current: true,
                future: true,
                aggregate,
            },
            mapping_id,
            suffix,
        );
    }

    /// R2962 — ask the peer for the SUBSCRIBER declarations that answer "does
    /// anyone subscribe to `keyexpr`", in `form`, and answer for the returned
    /// hold. See [`MatchingInterestHold`].
    #[cfg(all(feature = "session-matching", feature = "declare-interest"))]
    pub fn hold_subscribers_interest(
        &self,
        keyexpr: &str,
        form: &InterestForm,
    ) -> MatchingInterestHold<R, T> {
        self.acquire_matching_interest_as(MatchingPlane::Subscribers, keyexpr, Some(form));
        MatchingInterestHold {
            session: self.clone(),
            plane: MatchingPlane::Subscribers,
            keyexpr: keyexpr.to_string(),
        }
    }

    /// R2962 — the QUERYABLE-plane twin of [`Self::hold_subscribers_interest`].
    #[cfg(all(feature = "session-matching", feature = "declare-interest"))]
    pub fn hold_queryables_interest(
        &self,
        keyexpr: &str,
        form: &InterestForm,
    ) -> MatchingInterestHold<R, T> {
        self.acquire_matching_interest_as(MatchingPlane::Queryables, keyexpr, Some(form));
        MatchingInterestHold {
            session: self.clone(),
            plane: MatchingPlane::Queryables,
            keyexpr: keyexpr.to_string(),
        }
    }

    /// R2577 — the interest id standing for this plane and keyexpr, or `None`
    /// when no handle holds one. Exists so a test can assert against the id the
    /// emit ACTUALLY allocated rather than a literal: an emit that allocated
    /// one id and put another on the wire would satisfy a hardcoded
    /// expectation, which is the trap
    /// `a_publisher_matching_listener_asks_the_peer_for_subscriber_declarations`
    /// already records for the listener's own id.
    #[cfg(all(test, feature = "session-matching", feature = "declare-interest"))]
    pub(crate) fn matching_interest_id(&self, plane: MatchingPlane, keyexpr: &str) -> Option<u64> {
        let table = match self.matching_interests.lock() {
            Ok(t) => t,
            Err(poisoned) => poisoned.into_inner(),
        };
        table.get(&(plane, keyexpr.to_string())).map(|(id, _)| *id)
    }

    /// R2577 — drop a reference, terminating the Interest when the LAST handle
    /// on that plane and keyexpr goes away. Upstream's rule, in upstream's
    /// order: `undeclare_publisher_inner` checks "is any other publisher still
    /// on this resource?" before sending `InterestMode::Final`.
    #[cfg(all(feature = "session-matching", feature = "declare-interest"))]
    pub(crate) fn release_matching_interest(&self, plane: MatchingPlane, keyexpr: &str) {
        let key = (plane, keyexpr.to_string());
        let mut table = match self.matching_interests.lock() {
            Ok(t) => t,
            Err(poisoned) => poisoned.into_inner(),
        };
        let Some((interest_id, refs)) = table.get_mut(&key) else {
            return;
        };
        *refs -= 1;
        if *refs > 0 {
            return;
        }
        let interest_id = *interest_id;
        table.remove(&key);
        drop(table);
        let _ = self.actions().send_interest_final(interest_id);
    }

    /// R244 — aliased-keyexpr counterpart of [`Self::declare_publisher`].
    /// Holds `(mapping_id, inline_suffix, options)` so subsequent
    /// [`PublisherAliased::put`] / [`PublisherAliased::delete`]
    /// calls route through [`Self::publish_aliased_auto`] without
    /// restating them.
    ///
    /// Same outbound-mapping-table dependency as
    /// [`Self::declare_querier_aliased`]: the caller is responsible
    /// for the earlier [`SessionLinkActions::send_declare_keyexpr`]
    /// that registers `mapping_id`.
    pub fn declare_publisher_aliased(
        &self,
        mapping_id: wz_session_core::wire_id::ExprId,
        inline_suffix: Option<&str>,
        options: PublishOptions<'static>,
    ) -> PublisherAliased<R, T> {
        PublisherAliased {
            session: self.clone(),
            mapping_id,
            inline_suffix: inline_suffix.map(str::to_string),
            options,
        }
    }

    // R311mp (B4) — `declare_subscriber` (non-aliased) is TRANSPORT-AGNOSTIC
    // (it touches only `self.fires` via `deferred_sample_sink` + the
    // observer's subscriber registry, never `self.actions()`), so it was
    // lifted into the ungated impl block above so a multicast-only `Session`
    // can declare subscribers too. The aliased `declare_subscriber_aliased`
    // below STAYS here: it resolves through the unicast outbound mapping
    // table (`self.actions().resolve_outbound_mapping`), which a
    // connectionless multicast session has no analogue of.

    /// R245 — aliased-keyexpr counterpart of
    /// [`Self::declare_subscriber`]. Resolves `mapping_id` +
    /// `inline_suffix` to the literal form *at declare time* via the
    /// outbound mapping table and registers the subscriber against
    /// the resolved literal.
    ///
    /// Unlike [`Self::query_aliased_auto`] /
    /// [`Self::publish_aliased_auto`] (which resolve at call time
    /// and so can fail on every call), subscribers resolve once at
    /// declare and the [`Subscriber`] handle thereafter holds the
    /// resolved literal. A later
    /// [`SessionLinkActions::send_undeclare_kexpr`] retracting
    /// `mapping_id` does NOT affect this Subscriber — the
    /// registration already captured the literal pattern. Mirrors
    /// zenoh-pico's `_z_register_subscription` resolving the
    /// keyexpr once at declare and storing the literal on
    /// `_z_subscription_t`.
    ///
    /// Returns `Err(SubscribeAliasError::UnknownMapping(id))` only
    /// when the mapping is absent at declare time — no
    /// caller-facing error on every callback fire.
    pub fn declare_subscriber_aliased(
        &self,
        mapping_id: wz_session_core::wire_id::ExprId,
        inline_suffix: Option<&str>,
        options: SubscribeOptions,
        callback: impl FnMut(&SampleRef<'_>) + Send + 'static,
    ) -> Result<Subscriber<R>, SubscribeAliasError>
    where
        // R311ou — same honest bound as the literal `declare_subscriber` it
        // delegates to: the routed subscriber's RAII retraction box captures the
        // `SessionLinkActions<R, T>`, so a `Send` handle needs a `Send + Sync`
        // bundle (transparent on concrete `TokioRuntime`) and a `'static` clock.
        wz_session_core::session_actions::SessionLinkActions<R, T>: Send + Sync,
        T: 'static,
    {
        let resolved = self.resolve_subscriber_alias(mapping_id, inline_suffix)?;
        // R311ou — ONE routed SSOT with the literal declare, and the same
        // local-registration rollback on a gate reject.
        //
        // R2959 — the local registration matches the RESOLVED literal, and the
        // announcement now carries the ALIAS. It used to announce the resolved
        // literal too, which put a declared keyexpr's full text back on the wire
        // — the one thing a declaration exists to keep off it, and not what
        // zenoh-pico sends for a subscriber on a declared key.
        self.declare_subscriber_on_wire(
            resolved,
            mapping_id,
            inline_suffix,
            options,
            ExclusiveCallback(callback),
        )
    }

    /// [`Self::declare_subscriber_aliased`] for a shared callback, as
    /// [`Self::declare_subscriber_shared`] declares one on a literal.
    pub fn declare_subscriber_aliased_shared(
        &self,
        mapping_id: wz_session_core::wire_id::ExprId,
        inline_suffix: Option<&str>,
        options: SubscribeOptions,
        callback: impl Fn(&SampleRef<'_>) + Send + Sync + 'static,
    ) -> Result<Subscriber<R>, SubscribeAliasError>
    where
        wz_session_core::session_actions::SessionLinkActions<R, T>: Send + Sync,
        T: 'static,
    {
        let resolved = self.resolve_subscriber_alias(mapping_id, inline_suffix)?;
        self.declare_subscriber_on_wire(
            resolved,
            mapping_id,
            inline_suffix,
            options,
            SharedCallback(callback),
        )
    }

    /// The literal `mapping_id` and `inline_suffix` name, resolved through the outbound mapping
    /// table at declare time.
    fn resolve_subscriber_alias(
        &self,
        mapping_id: wz_session_core::wire_id::ExprId,
        inline_suffix: Option<&str>,
    ) -> Result<String, SubscribeAliasError> {
        let mut resolved = self
            .actions()
            .resolve_outbound_mapping(mapping_id)
            .ok_or(SubscribeAliasError::UnknownMapping(mapping_id))?;
        if let Some(suffix) = inline_suffix {
            resolved.push_str(suffix);
        }
        Ok(resolved)
    }

    /// R246 / R311ow — declare a ROUTED [`Queryable`] for `keyexpr` + `options`
    /// that fires `callback` on every matching inbound `Request(Query)`, AND
    /// announces the queryable to the peer/router by emitting a
    /// `Declare(DeclQueryable)` on the outbound link (when
    /// `options.allowed_origin` allows remote). The responder/replier-side
    /// mirror of [`Self::declare_subscriber`], and the wz analogue of
    /// zenoh-pico's `z_declare_queryable` / `_z_register_queryable`
    /// (`vendor/zenoh-pico/src/net/primitives.c:320`): register the local
    /// callback table entry, then — iff `_z_locality_allows_remote(allowed_origin)`
    /// — emit the wire `DeclQueryable` so a router routes matching `Query`
    /// requests to this session. The callback fires synchronously inside
    /// `wz_session_core::query::QueryPeer::dispatch_request` (wire arrival) and
    /// [`crate::query::QueryableRegistry::local_query`] (loopback, R238+).
    ///
    /// Returns a [`Queryable`] handle whose `Drop` (RAII) unregisters the local
    /// callback AND, for a routed queryable, emits the matching
    /// `Declare(UndeclQueryable)` retraction so the router stops routing. A
    /// session-local queryable (`Locality::SessionLocal`) registers locally
    /// only and emits nothing, exactly as pico gates the emit on
    /// `_z_locality_allows_remote`.
    ///
    /// Fallible (pico `z_result_t` parity): the keyexpr now reaches the outbound
    /// wire, so it runs the R300 outbound pico-safety gate. A non-canonical /
    /// R299-bug-#3 keyexpr returns [`QueryableError::InvalidKeyexpr`] with the
    /// local registration ROLLED BACK (pico unregisters on `_z_send_declare`
    /// failure, primitives.c:359), so a rejected declare leaves no orphan
    /// queryable. `ExceedsCapacity` / `FeatureDisabled` / `TransportUnavailable`
    /// mirror the [`Self::declare_subscriber`] reject family. There is no
    /// `UnknownMapping` (the literal path resolves no mapping id — that reject
    /// belongs to [`Self::declare_queryable_aliased`]) and no `RequiresUnicast`
    /// (this method lives on `impl Session<R, T, Unicast>`, so a multicast call
    /// is a compile error).
    ///
    /// R311ow — the wire emit routes through the [`Self::send_network_message`]
    /// transport send seam (the B5b SSOT, uniform with [`Self::declare_subscriber`]
    /// / [`Self::declare_token`]); the build half + reconnect-replay cache are
    /// the `SessionLinkActions::prepare_declare_queryable` /
    /// `cache_queryable_declaration` SSOTs shared with the
    /// `send_declare_queryable` wrapper. The wire queryable id IS the local
    /// [`QueryableId`] (one entity id for the local table key + the
    /// `DeclQueryable` + the `UndeclQueryable`), mirroring pico's single
    /// `_z_get_entity_id` — no separate wire-id counter. The handler still fires
    /// via the R311li DEFERRED-FIRE path (the registry stages a sink; the
    /// handler runs at a drain site OUTSIDE the observer lock over a job-local
    /// responder, and its replies precede the matching ResponseFinal on the
    /// wire).
    pub fn declare_queryable(
        &self,
        keyexpr: impl Into<String>,
        options: QueryableOptions,
        callback: impl FnMut(&QueryRef<'_>, &mut dyn ReplyOut) + Send + 'static,
    ) -> Result<Queryable<R, T>, QueryableError>
    where
        // R311ow — the routed queryable's RAII `Drop` emits the
        // `Declare(UndeclQueryable)` from the type-erased retraction closure,
        // which captures the `Arc<SessionLinkActions<R, T>>`; for that closure
        // (and so the handle) to be `Send` the bundle must be `Send + Sync`.
        // The deferred-fire sink already required this bound, so the routed
        // path adds no new constraint.
        SessionLinkActions<R, T>: Send + Sync + 'static,
    {
        self.declare_queryable_on_wire(keyexpr.into(), 0, None, options, callback)
            .map_err(|e| match e {
                QueryableAliasError::InvalidKeyexpr(inner) => QueryableError::InvalidKeyexpr(inner),
                QueryableAliasError::ExceedsCapacity => QueryableError::ExceedsCapacity,
                QueryableAliasError::FeatureDisabled => QueryableError::FeatureDisabled,
                QueryableAliasError::TransportUnavailable => QueryableError::TransportUnavailable,
                QueryableAliasError::FragmentChainAbandoned => {
                    QueryableError::FragmentChainAbandoned
                }
                QueryableAliasError::Refused(refusal) => QueryableError::Refused(refusal),
                // A literal announce names no mapping, so none can be unknown.
                QueryableAliasError::UnknownMapping(id) => {
                    unreachable!("a literal queryable declare reported unknown mapping {id}")
                }
            })
    }

    /// Register a queryable with `callback` on `keyexpr` in the application half this session
    /// reaches, re-judging the matching listeners its coming changes; nothing is announced. The
    /// one refusal is the queryable table's.
    #[cfg(feature = "query-queryable")]
    fn register_queryable_local<H>(
        &self,
        keyexpr: &str,
        options: &QueryableOptions,
        make: impl FnOnce(QueryableId) -> H,
    ) -> Result<(QueryableId, queryable::QueryHandlerCell<R>), RegisterError>
    where
        H: FnMut(&QueryRef<'_>, &mut dyn ReplyOut) + Send + 'static,
        SessionLinkActions<R, T>: Send + Sync + 'static,
    {
        // R311nf — this method lives on `impl Session<R, T, Unicast>`, so
        // the unicast guarantee is structural: `actions()` is the
        // infallible bundle borrow (a multicast session has no
        // SessionLinkActions for the wire-reply leg, and no
        // `declare_queryable` — a compile error, not a runtime reject).
        // Thread the resolved bundle into the sink builder, which the registry runs with the id
        // it declares the queryable under, so the handler is made knowing it.
        let stamps = options.stamp_timestamp_by(&self.policy);
        // R311df — observer access via R::with_mutex_mut closure form.
        R::with_mutex_mut(
            &self.observer,
            |observer| -> Result<(QueryableId, queryable::QueryHandlerCell<R>), RegisterError> {
                // Full-fidelity registration through the `register_sink` SSOT:
                // the runtime is the one caller that knows the declared
                // completeness, so it threads `options.complete` into the LOCAL
                // dispatch table here — the responder-side operand of zenoh's
                // `handle_query` filter. The table's `complete` and the wire
                // `QueryableInfo` ext (stamped below from the same
                // `options.complete`) now agree by construction. The closure
                // convenience wrappers default `complete = false`, so a
                // complete queryable must take this path.
                // A registration the registry refuses changes nothing and is
                // announced to no one.
                let registered = observer.with_app(|app| {
                    app.queryables.register_numbered(
                        keyexpr,
                        options.allowed_origin,
                        options.links(),
                        options.complete,
                        |id| {
                            let (cell, sink) = self.deferred_query_sink(stamps, make(id));
                            (crate::query_sink::BoxedQuerySink::new(sink), cell)
                        },
                    )
                })?;
                // R311y797 — a LOCAL declaration can flip a querier's
                // matching status just as an inbound remote one can, and
                // pico reports both
                // (`_z_write_filter_notify_queryable` ->
                // `_z_write_filter_ctx_add_local_match`,
                // `vendor/zenoh-pico/src/net/filtering.c:87-92`,`:427-429`).
                // The queryable-plane twin of the R311y788 subscriber site;
                // the remote registry owns the watches, so it is driven here
                // with the local half read from the sibling field.
                #[cfg(all(feature = "declare-queryable", feature = "session-matching"))]
                {
                    observer.with_parts(|app, face| {
                        let queryables = &*app.queryables;
                        app.remote_queryables
                            .reevaluate_matching(face.remote.queryables(), &|c| {
                                c.matches_local(queryables)
                            });
                    });
                }
                Ok(registered)
            },
        )
    }

    /// The row of a queryable, registered in the application half this session reaches and told
    /// to no link: [`Self::announce_queryable_row`] tells a link of it, on this session or on
    /// any other session over the same half. Its callback is made by `make` with the id the row
    /// is declared under, the id the row is announced and retracted by, so a callback that names
    /// its queryable names it by that one id. Refused by the queryable table's refusal, or as
    /// `FeatureDisabled` on a build without `query-queryable`.
    pub fn register_queryable_row<H>(
        &self,
        keyexpr: impl Into<String>,
        options: QueryableOptions,
        make: impl FnOnce(QueryableId) -> H,
    ) -> Result<QueryableRow<R>, QueryableAliasError>
    where
        H: FnMut(&QueryRef<'_>, &mut dyn ReplyOut) + Send + 'static,
        SessionLinkActions<R, T>: Send + Sync + 'static,
    {
        #[cfg(feature = "query-queryable")]
        {
            let keyexpr = keyexpr.into();
            let (id, cell) = self
                .register_queryable_local(&keyexpr, &options, make)
                .map_err(QueryableAliasError::Refused)?;
            Ok(QueryableRow::new(
                self.observer.clone(),
                cell,
                id,
                keyexpr,
                options,
            ))
        }
        #[cfg(not(feature = "query-queryable"))]
        {
            let _ = (keyexpr, options, make);
            Err(QueryableAliasError::FeatureDisabled)
        }
    }

    /// Tell this session's link of `row`, as `(mapping_id, suffix)` (the row's literal when
    /// `mapping_id` is `0`) and under the row's id, as [`Self::declare_queryable`] announces a
    /// queryable it registers. A refusal sends nothing and leaves the row as it was.
    pub fn announce_queryable_row(
        &self,
        row: &QueryableRow<R>,
        mapping_id: wz_session_core::wire_id::ExprId,
        suffix: Option<&str>,
    ) -> Result<QueryableAnnouncement, QueryableAliasError>
    where
        SessionLinkActions<R, T>: Send + Sync + 'static,
    {
        #[cfg(feature = "query-queryable")]
        {
            let suffix = if mapping_id == 0 {
                Some(row.keyexpr())
            } else {
                suffix
            };
            let retraction =
                self.announce_queryable(row.id(), mapping_id, suffix, row.options())?;
            Ok(QueryableAnnouncement::new(retraction))
        }
        #[cfg(not(feature = "query-queryable"))]
        {
            let _ = (row, mapping_id, suffix);
            Err(QueryableAliasError::FeatureDisabled)
        }
    }

    /// The one routed queryable declare — the twin of the subscriber's: the
    /// callback is registered on `literal`, and the peer is told
    /// `(mapping_id, suffix)`, the literal itself when `mapping_id == 0`.
    ///
    /// zenoh-pico announces a queryable on the key the QUERYABLE holds, which it
    /// has just declared as the non-wild prefix of the caller's
    /// (`vendor/zenoh-pico/src/net/primitives.c` @
    /// `_z_wireexpr_t wire_expr = _z_declared_keyexpr_alias_to_wire(&q._key, _Z_RC_IN_VAL(zn));`),
    /// so its announcement is an alias with the wild tail as suffix. Which form
    /// to announce is the declaring ABI's, so it is a parameter here.
    fn declare_queryable_on_wire(
        &self,
        literal: String,
        mapping_id: wz_session_core::wire_id::ExprId,
        suffix: Option<&str>,
        options: QueryableOptions,
        callback: impl FnMut(&QueryRef<'_>, &mut dyn ReplyOut) + Send + 'static,
    ) -> Result<Queryable<R, T>, QueryableAliasError>
    where
        SessionLinkActions<R, T>: Send + Sync + 'static,
    {
        #[cfg(feature = "query-queryable")]
        {
            let keyexpr_string = literal;
            let (id, cell) = self
                .register_queryable_local(&keyexpr_string, &options, |_| callback)
                .map_err(QueryableAliasError::Refused)?;
            // R311ow — announce the queryable to the router iff the locality
            // allows remote (pico `_z_register_queryable`, primitives.c:348),
            // rolling the just-registered local entry back on a gate / transport
            // reject so a rejected declare leaves no orphan queryable
            // (primitives.c:359). `cell.kill()` suppresses any query staged
            // between the register and this rollback.
            let wire_suffix = if mapping_id == 0 {
                Some(keyexpr_string.as_str())
            } else {
                suffix
            };
            let retraction = match self.announce_queryable(id, mapping_id, wire_suffix, &options) {
                Ok(retraction) => retraction,
                Err(e) => {
                    cell.kill();
                    // The rollback undoes the watch re-evaluation the register fired too
                    // (R311y797), or a rejected declare leaves every querier watching this
                    // keyexpr believing it matched.
                    let _ = queryable::retire_queryable::<R>(&self.observer, id);
                    return Err(e);
                }
            };
            Ok(Queryable {
                observer: self.observer.clone(),
                _marker: core::marker::PhantomData,
                id,
                keyexpr: keyexpr_string,
                options,
                cell,
                // R311lo — armed: Drop/undeclare teardown frees this handle.
                armed: true,
                retraction,
            })
        }
        #[cfg(not(feature = "query-queryable"))]
        {
            let _ = (literal, mapping_id, suffix, options, callback);
            Err(QueryableAliasError::FeatureDisabled)
        }
    }

    /// §5.23 `adminspace-core` — register the built-in admin queryable on
    /// `@/<zid>/<whatami>/**` and answer a GET under it with the node's
    /// `local_data` JSON (`{zid, version, locators, sessions, ...}`,
    /// `application/json`). The wz mirror of zenoh `AdminSpace::start`
    /// (`net/runtime/adminspace.rs:155`) + `local_data` (`:561`).
    ///
    /// zenoh's `AdminSpace` is owned by the `Runtime`, which supplies the node
    /// `version` and reads the listening `locators` off
    /// `transport_mgr.get_locators()` (`AdminSpace::start(runtime, version)`).
    /// wz is session-centric, so the embedder that opens this session — the
    /// analogue of zenoh's `Runtime` — passes both in here rather than the
    /// `Session` reading them off transport state it does not own. The
    /// `sessions` array is this session's connected peer
    /// (`SessionLinkActions::peer_zid` + `peer_whatami_wire`), resolved live per
    /// query — the session-centric mirror of zenoh's `get_transports_unicast()`
    /// enumeration (`adminspace.rs:664`). The `read` GET-permission gate
    /// (`:457`), the `config/**` write path (`:392`), the per-entity
    /// (subscriber/publisher/queryable) + `metrics` + router `linkstate`
    /// handlers, and the per-link `{src,dst}` detail are SEPARATE §5.23 catalog
    /// atoms layered on this core.
    ///
    /// R2860 — and, like upstream's `AdminSpace::start`, it ALSO declares the
    /// config-write subscriber on `@/<zid>/<whatami>/config/**` (under
    /// `adminspace-write`, the feature that decides whether a node has a write
    /// surface). Both answer from, and write into, ONE live config seeded from
    /// this session's handshake params, so a permitted remote PUT is what the
    /// next GET reports. See [`AdminSpace`].
    ///
    /// Returns the [`AdminSpace`] handle; dropping it undeclares both (RAII).
    /// Without the `adminspace-core` feature this is a signature-stable
    /// `Err(AdminSpaceError::Queryable(QueryableError::FeatureDisabled))`.
    pub fn declare_adminspace(
        &self,
        version: impl Into<String>,
        locators: Vec<String>,
    ) -> Result<AdminSpace<R, T>, AdminSpaceError>
    where
        SessionLinkActions<R, T>: Send + Sync + 'static,
        T: 'static,
    {
        #[cfg(feature = "adminspace-core")]
        {
            // Permissive default = zenoh's `PermissionsConf` default (read=true).
            self.declare_adminspace_with_permissions(
                version,
                locators,
                wz_admin::adminspace::AdminSpacePermissions::default(),
            )
        }
        #[cfg(not(feature = "adminspace-core"))]
        {
            let _ = (version, locators);
            Err(AdminSpaceError::Queryable(QueryableError::FeatureDisabled))
        }
    }

    /// §5.23 `adminspace-read` — the permission-gated form of
    /// [`Self::declare_adminspace`]: `permissions.read` gates the admin GET
    /// (zenoh `if !conf.adminspace.permissions().read { send ResponseFinal }`,
    /// `adminspace.rs:457-467`). With `read = false` (and the `adminspace-read`
    /// feature on) the admin queryable answers nothing — the querier receives
    /// only the terminating Final. Without `adminspace-read` the `read` field is
    /// a signature-stable no-op (the gate is compiled out, the queryable always
    /// serves). [`Self::declare_adminspace`] delegates here with the permissive
    /// default. This method exists only under `adminspace-core` (its parameter
    /// type does), so it carries no `FeatureDisabled` arm.
    ///
    /// R2860 — `permissions` SEEDS the live config rather than being captured.
    /// zenoh's gate is live — it re-reads `conf.adminspace.permissions()` from the
    /// runtime config on every request (`net/runtime/adminspace.rs:456-457`) — and
    /// the config it reads is the one its own `config/**` subscriber writes, so a
    /// permitted PUT to `adminspace/permissions/read` flips the gate for the next
    /// GET. This method now holds that same pair: one [`WzConfig`](crate::config::WzConfig)
    /// seeded from the handshake params and `permissions`, read per GET, written
    /// per PUT. Until R2860 it captured a constant, which was right only while
    /// nothing could write the config.
    #[cfg(feature = "adminspace-core")]
    pub fn declare_adminspace_with_permissions(
        &self,
        version: impl Into<String>,
        locators: Vec<String>,
        permissions: wz_admin::adminspace::AdminSpacePermissions,
    ) -> Result<AdminSpace<R, T>, AdminSpaceError>
    where
        SessionLinkActions<R, T>: Send + Sync + 'static,
        T: 'static,
    {
        self.declare_adminspace_with_config(
            version,
            locators,
            crate::config::WzConfig::from_init_params(&self.actions().params)
                .with_admin_permissions(permissions),
        )
    }

    /// §5.23 `adminspace-core` — the pair upstream's `AdminSpace::start` declares,
    /// answering from and writing into `config`, a config the HOST seeded.
    ///
    /// [`Self::declare_adminspace_with_permissions`] seeds the config from the
    /// handshake params and a permit, and nothing else; a node started from an
    /// operator's settings also carries what the operator set, `metadata` first,
    /// which upstream serves in `local_data` from the same runtime config its gate
    /// reads. Taking the config whole keeps one live instance behind the GET, the
    /// PUT and the host, rather than a second copy of the operator's values beside
    /// the one the admin space answers from.
    ///
    /// The role in every key is the session's own (`params.whatami`), whatever
    /// `config` says: a client hosts `@/<zid>/client/**` and a router
    /// `@/<zid>/router/**`, from this one method, as upstream's
    /// `AdminSpace::start` roots its keys at `runtime.state.whatami` in every mode.
    #[cfg(feature = "adminspace-core")]
    pub fn declare_adminspace_with_config(
        &self,
        version: impl Into<String>,
        locators: Vec<String>,
        config: crate::config::WzConfig,
    ) -> Result<AdminSpace<R, T>, AdminSpaceError>
    where
        SessionLinkActions<R, T>: Send + Sync + 'static,
        T: 'static,
    {
        let config = Arc::new(std::sync::Mutex::new(config));
        let get_config = Arc::clone(&config);
        let queryable = self
            .declare_adminspace_viewing(version, locators, move || {
                admin_space::AdminConfigView::of(&get_config)
            })
            .map_err(AdminSpaceError::Queryable)?;
        // ⚠ AFTER the queryable, and `?` drops it on refusal: a node must not be
        // left answering GETs about a config nothing can write when the caller
        // asked for both halves.
        #[cfg(feature = "adminspace-write")]
        let config_writer = self
            .declare_adminspace_config_writer(Arc::clone(&config), |intent| {
                // A Session holds no storage manager, ACL stack or plugin, so an
                // intent that needs one is decoded and not applied — said by
                // name, never dropped silently.
                log::warn!(
                    "adminspace config-write: intent {intent:?} decoded, but a Session-hosted \
                     adminspace holds nothing that applies it; ignored"
                )
            })
            .map_err(AdminSpaceError::ConfigWriter)?;
        Ok(AdminSpace::new(
            queryable,
            #[cfg(feature = "adminspace-write")]
            config_writer,
            config,
        ))
    }

    /// R2860 (§5.23 `adminspace-core` / `adminspace-write`) — declare this
    /// node's config-write subscriber on `@/<zid>/<whatami>/config/**`, the
    /// second declaration upstream's `AdminSpace::start` makes
    /// (`zenoh/src/net/runtime/adminspace.rs` @ `wire_expr: [&root_key, "/config/**"].concat().into(),`),
    /// applying each sample to `config` through
    /// [`apply_admin_config_write`]: the write permit read off `config` per PUT,
    /// config keys written into it, and every intent the library cannot apply
    /// handed to `on_intent`.
    ///
    /// [`Self::declare_adminspace`] calls this for a Session with nothing else
    /// to apply. A host that owns more — a storage manager, a plugin — calls it
    /// with the SAME `config` its queryable reads, and applies what arrives at
    /// `on_intent`.
    #[cfg(feature = "adminspace-write")]
    pub fn declare_adminspace_config_writer(
        &self,
        config: Arc<std::sync::Mutex<crate::config::WzConfig>>,
        mut on_intent: impl FnMut(wz_admin::adminspace::AdminConfigWrite) + Send + 'static,
    ) -> Result<Subscriber<R>, SubscribeError>
    where
        SessionLinkActions<R, T>: Send + Sync + 'static,
        T: 'static,
    {
        let zid_hex = wz_session_core::zid_hex::zid_to_zenoh_hex(&self.actions().params.zid);
        let space = wz_admin::adminspace::AdminConfigWriteSpace::new(
            &zid_hex,
            self.actions().params.whatami.to_str(),
        );
        let key = String::from(space.subscription_pattern());
        self.declare_subscriber(key, SubscribeOptions::default(), move |sample| {
            apply_admin_config_write(&space, &config, sample, &mut on_intent)
        })
    }

    /// §5.23 `adminspace-read` / `adminspace-write` — the LIVE-permit form of
    /// [`Self::declare_adminspace_with_permissions`]: `permissions` is a source the
    /// handler calls on EVERY admin GET, so a permit change takes effect on the very
    /// next request.
    ///
    /// This is what makes wz's gate match zenoh's. Upstream does not capture a
    /// permit at declare time at all — its admin `send_request` handler takes the
    /// runtime config lock and re-reads `conf.adminspace.permissions().read` per
    /// request (`net/runtime/adminspace.rs:456-457`), which is why a config change
    /// (including one performed by upstream's OWN admin `config/**` PUT) flips the
    /// gate live. A by-value permit cannot express that; a source can, and the
    /// production source is a shared
    /// [`WzConfig`](crate::config::WzConfig)'s
    /// [`admin_permissions()`](crate::config::WzConfig::admin_permissions).
    ///
    /// The source is called ONCE per GET, before any reply, so a single GET is
    /// answered under one consistent permit even if the value changes mid-dispatch.
    /// On a deny the handler emits the diagnostic zenoh logs inside its own gate
    /// (`adminspace.rs:458-461`) — reported here by
    /// [`AdminAnswerOutcome`](wz_admin::adminspace::AdminAnswerOutcome)
    /// rather than logged by the `no_std` answerer.
    ///
    /// R2860 — QUERYABLE ONLY, and that is the point of this form rather than a
    /// gap in it: the permit comes from a source the CALLER owns and the config
    /// leg is frozen at declare time, so there is no config here for a
    /// `config/**` write to land in. A caller that wants the pair upstream
    /// declares uses [`Self::declare_adminspace`]; one that owns its config
    /// declares the writer itself with [`Self::declare_adminspace_config_writer`]
    /// over that config.
    #[cfg(feature = "adminspace-core")]
    pub fn declare_adminspace_with_permissions_source(
        &self,
        version: impl Into<String>,
        locators: Vec<String>,
        permissions: impl Fn() -> wz_admin::adminspace::AdminSpacePermissions + Send + 'static,
    ) -> Result<Queryable<R, T>, QueryableError>
    where
        SessionLinkActions<R, T>: Send + Sync + 'static,
    {
        // R311y40/y45 — the typed WzConfig read-at-open mirror, serialized once at
        // declare time (the handshake params are fixed for the session's life).
        let mirror = crate::config::WzConfig::from_init_params(&self.actions().params);
        let config_json = mirror.to_admin_json();
        // §5.23 `adminspace-core` — off the SAME mirror as the config leg, so the
        // two fields of one reply cannot come from two sources. A session opened
        // from handshake params has no config document, so this is `null` — the
        // honest answer, and the value upstream serves for a config that sets no
        // `metadata`.
        let metadata_json = String::from(mirror.admin_metadata_json());
        self.declare_adminspace_viewing(version, locators, move || admin_space::AdminConfigView {
            permissions: permissions(),
            config_json: config_json.clone(),
            metadata_json: metadata_json.clone(),
        })
    }

    /// R2860 — the ONE implementation both fixed-input forms answer through:
    /// everything a Session-hosted GET reads that is not the caller's to choose
    /// (the compiled plugin registry, the one-session stats registry), plus a
    /// `view` of the config for what is.
    ///
    /// ⚠ `view` is called ONCE per GET, so the permit and the config a reply
    /// reports come from the same moment — the rule
    /// [`Self::declare_adminspace_with_live_inputs`] states for its own source.
    #[cfg(feature = "adminspace-core")]
    fn declare_adminspace_viewing(
        &self,
        version: impl Into<String>,
        locators: Vec<String>,
        view: impl Fn() -> admin_space::AdminConfigView + Send + 'static,
    ) -> Result<Queryable<R, T>, QueryableError>
    where
        SessionLinkActions<R, T>: Send + Sync + 'static,
    {
        let version: String = version.into();
        // R311y237 — the node's compiled-in plugin registry (the wz-native
        // subsystem set this binary carries; `Loaded` state). Empty vec without
        // the feature so the answerer's `plugins` param is signature-stable.
        #[cfg(feature = "adminspace-plugins-handlers")]
        let plugins = crate::compiled_plugins();
        #[cfg(not(feature = "adminspace-plugins-handlers"))]
        let plugins: Vec<wz_admin::adminspace::AdminPlugin> = Vec::new();
        // ⚠ GATED, not underscore-prefixed: this handle exists only for the build
        // that reports stats, and spelling that with a `#[cfg]` says so, where
        // `_stats_actions` would merely silence the compiler on every other build.
        // R2637 paid for this distinction once already.
        #[cfg(feature = "transport-stats")]
        let stats_actions = self.actions().clone();
        #[cfg(feature = "transport-stats")]
        let stats_version = version.clone();
        self.declare_adminspace_with_live_inputs(version, locators, move || {
            let config = view();
            wz_admin::adminspace::AdminLiveInputs {
                permissions: config.permissions,
                // R2843 — the one-session host's registry: this node and its one
                // transport, read per GET so a scrape reflects the traffic up to
                // the moment it was served.
                #[cfg(feature = "transport-stats")]
                stats: Some(stats_actions.session_stats_registry(&stats_version)),
                #[cfg(not(feature = "transport-stats"))]
                stats: None,
                // ⚠ CLONED per GET: a borrow cannot cross a `Fn()`, and the cost
                // is one vector clone on a path that already allocates its reply.
                plugins: plugins.clone(),
                config_json: config.config_json,
                metadata_json: config.metadata_json,
            }
        })
    }

    /// R2645 — declare the adminspace with a source for everything a hosting node
    /// RE-READS per GET: the permit, the rendered config, and the plugin registry.
    ///
    /// ## Why this exists rather than a third permissions-only declare
    ///
    /// [`Self::declare_adminspace_with_permissions_source`] takes ONE live input
    /// and freezes the rest, which is right for a session whose handshake params
    /// are fixed for its life. A node that HOSTS an adminspace is not that: its
    /// config can be rewritten over the wire, and a dynamic plugin registry
    /// reports whether its subsystem is actually live. Because the seam admitted
    /// only one live input, `wz-ap-demo`'s storage host could not use it and
    /// re-implemented the answer handler inline — and the library's per-GET
    /// witness (`declare_adminspace_live_permit_source_flips_the_gate_at_runtime`)
    /// cannot cover a re-implementation. This seam is what lets that host stop
    /// duplicating and inherit the witnessed behaviour instead.
    ///
    /// ⚠ ONE call to `inputs` per GET, never three closures: a reply must not pair
    /// a permit read at one instant with a config rendered at another.
    #[cfg(feature = "adminspace-core")]
    pub fn declare_adminspace_with_live_inputs(
        &self,
        version: impl Into<String>,
        locators: Vec<String>,
        inputs: impl Fn() -> wz_admin::adminspace::AdminLiveInputs + Send + 'static,
    ) -> Result<Queryable<R, T>, QueryableError>
    where
        SessionLinkActions<R, T>: Send + Sync + 'static,
    {
        use wz_admin::adminspace::{
            admin_queryable_key, answer_admin_query, AdminAnswerCtx, AdminAnswerOutcome,
            SessionAdminRow,
        };
        use wz_session_core::zid_hex::zid_to_zenoh_hex;

        let zid_hex = zid_to_zenoh_hex(&self.actions().params.zid);
        let whatami = self.actions().params.whatami.to_str();
        let queryable_key = admin_queryable_key(&zid_hex, whatami);
        let version: String = version.into();
        let actions = self.actions().clone();
        // R2690 (§5.23) — a handle to the introspection cache the dispatch SSOT
        // refreshes, cloned once at declare time.
        //
        // ## Why this is NOT an `AdminLiveInputs` field
        //
        // The live-input seam exists for what THE CALLER must choose — a mesh host
        // serving no stats, a node with a dynamic plugin registry. The declared
        // entities of a Session-hosted adminspace are not such a choice: every
        // caller of this method IS a Session, a Session holds exactly one face,
        // and that face's declarations are the answer with nothing to decide. Put
        // on the seam it would be a field every host had to remember to fill, and
        // the one that forgot would report an empty table as confidently as the
        // one with nothing to report. Resolved HERE it cannot be forgotten.
        #[cfg(feature = "adminspace-introspection-handlers")]
        let declarations_cache = Arc::clone(&self.admin_declarations);

        let handler = move |view: &QueryRef<'_>, out: &mut dyn ReplyOut| {
            // R2645 — ONE call to the source per GET, so the permit, the config
            // rendering and the registry this reply reports all come from the SAME
            // moment. Reading them through three separate closures would let a
            // reply pair a permit from one instant with a config from another,
            // which is the defect the storage host's own inline handler already
            // guarded against by rendering both off one captured handle.
            let live = inputs();
            // The LIVE permit read — the whole reason this handler takes a source.
            // Resolved through the `admin_read_permit` cfg site (ONE place decides
            // what "the gate compiled out" means), once per GET so the dispatch
            // below runs under a single consistent verdict.
            let read = crate::admin_read_permit(&live.permissions);
            // The connected peer is the session-centric `sessions[]` entry,
            // resolved LIVE per query off the captured bundle so a reconnect / peer
            // change is reflected (zenoh's `get_transports_unicast`,
            // adminspace.rs:664). A routing peer would enumerate its faces instead —
            // the forwarder-hosted §5.23 admin (R311y45) currently passes an EMPTY
            // `sessions[]` (the live forwarder-faces enumeration is a deferral).
            // R311y473 / R2415 / R2858 / R2860 — the session's REAL links (one
            // entry per physical link of an aggregating session), its negotiated
            // `shm` and its `region`, all resolved live per query off the same
            // captured bundle the peer zid comes from, by the one row reading every
            // host that lists its own sessions shares. R2637 — no link weight: a
            // weight is a ROUTER-tier graph value, and a Session holds no such graph.
            let sessions: Vec<_> = actions.admin_session_of_peer().into_iter().collect();
            // The match+reply SSOT (root local_data / metrics / config + the read
            // gate) — the SAME answerer a forwarder host calls, so a session and a
            // node emit byte-identical admin replies.
            // R311y810 — the cfg is on the VALUE, not on the struct field: gating
            // the field would force a matching `#[cfg]` on every construction
            // site, including crates that carry no such feature of their own.
            // R2645 — the CALLER decides, through the live source. A one-session
            // host serves the registry of its one transport (R2843); a mesh host
            // serves none until it keeps one registry across its N faces.
            // Resolving it here would force the second kind to re-implement the
            // answerer.
            let ctx = AdminAnswerCtx {
                zid_hex: &zid_hex,
                whatami,
                version: &version,
                locators: &locators,
                // §5.23 `adminspace-core` — off the live source, with the permit.
                metadata_json: &live.metadata_json,
                read,
                stats: live.stats.as_ref(),
                // R2859 — this host is a unicast Session: `declare_adminspace`
                // exists only on that typestate, so it is on no group and
                // lists no member.
                multicast_peers: &[],
            };
            // R2645 — the registry now comes from the LIVE source with the permit
            // and the config, rather than being rebuilt here from a compiled list.
            // A caller whose registry is compiled-in returns the same vec every
            // call; a caller hosting a dynamic subsystem returns its current state.
            let plugins = live.plugins;
            // R2690 — the per-entity introspection table. It was a literal `&[]`
            // here, so this host answered "nothing is declared" however much its
            // face had declared to it — §5.23's "the pure-Session admin host
            // serves NO introspection at all" residual.
            //
            // READ, not built: this handler runs INSIDE the observer lock,
            // mid-dispatch (`crates/wz-session-core/src/observer.rs` @
            // `self.queryables.dispatch_iteration_event`), so it can neither borrow the
            // declaration registries nor re-lock the observer to reach them. What
            // it can do is read a cache written under that same lock, which is
            // what `Session::refresh_admin_declarations` fills.
            //
            // ⚠ CLONED per GET for the reason `plugins` is: a `Fn()`-shaped
            // handler cannot hand out a borrow of state it does not own. The
            // clone is of a vector rebuilt at most once per drive-loop iteration,
            // on a path that already allocates its reply.
            #[cfg(feature = "adminspace-introspection-handlers")]
            let declarations = R::with_mutex_mut(&declarations_cache, |slot| slot.clone());
            #[cfg(not(feature = "adminspace-introspection-handlers"))]
            let declarations: Vec<wz_admin::adminspace::AdminDeclaration> = Vec::new();
            if answer_admin_query(
                view,
                out,
                &ctx,
                &sessions,
                &declarations,
                &plugins,
                &live.config_json,
            ) == AdminAnswerOutcome::DeniedRead
            {
                // zenoh's own deny diagnostic, at the same severity and naming the
                // same cause (`net/runtime/adminspace.rs:458-461`). Without it the
                // read gate was the one half of the pair that denied SILENTLY while
                // the config-write host logged — an asymmetry with itself.
                log::error!(
                    "{}",
                    wz_admin::adminspace::denied_read_diagnostic(view.keyexpr)
                );
            }
            // A peer answers the graph of its `north` region, as upstream's peer
            // hat does (`zenoh/src/net/runtime/adminspace.rs` @
            // `fn linkstate_data(prefix: &keyexpr, context: &AdminContext, query: Query) {`):
            // the single-hop graph of this node and the one node this session
            // links it to. A client's hat holds no graph and answers none.
            #[cfg(feature = "adminspace-router-linkstate")]
            if whatami == "peer" {
                let peer = actions.peer_zid().map(|zid| zid_to_zenoh_hex(&zid));
                let graph = wz_admin::adminspace::single_hop_graph_text(
                    core::iter::once(zid_hex.as_str()).chain(peer.as_deref()),
                );
                let linkstate = [(String::from("north"), graph)];
                let _ = wz_admin::adminspace::answer_router_admin_query(
                    view,
                    out,
                    &wz_admin::adminspace::AdminRouterCtx {
                        zid_hex: &zid_hex,
                        whatami,
                        linkstate: &linkstate,
                        successors: &[],
                        // A session routes through no router tables.
                        limits: &[],
                        read,
                    },
                );
            }
        };

        self.declare_queryable(
            queryable_key,
            QueryableOptions::default()
                .with_complete(wz_admin::adminspace::ADMIN_QUERYABLE_COMPLETE),
            handler,
        )
    }

    /// R246 — aliased-keyexpr counterpart of
    /// [`Self::declare_queryable`]. Resolves the
    /// `(mapping_id, inline_suffix)` pair through the outbound
    /// mapping table at declare time. Same one-shot-resolution
    /// contract as [`Self::declare_subscriber_aliased`]: subsequent
    /// `send_undeclare_kexpr` does NOT affect the Queryable handle.
    ///
    /// R311r — body cfg-gated on `query-queryable`; signature stays
    /// stable so the caller's `Result` branch on
    /// `QueryableAliasError::FeatureDisabled` handles the feature-OFF
    /// build uniformly. FeatureDisabled is checked FIRST in the OFF
    /// arm so the early-return preserves zero-side-effect semantics
    /// across all error variants.
    pub fn declare_queryable_aliased(
        &self,
        mapping_id: wz_session_core::wire_id::ExprId,
        inline_suffix: Option<&str>,
        options: QueryableOptions,
        callback: impl FnMut(&QueryRef<'_>, &mut dyn ReplyOut) + Send + 'static,
    ) -> Result<Queryable<R, T>, QueryableAliasError>
    where
        SessionLinkActions<R, T>: Send + Sync + 'static,
    {
        #[cfg(feature = "query-queryable")]
        {
            let base = self
                .actions()
                .resolve_outbound_mapping(mapping_id)
                .ok_or(QueryableAliasError::UnknownMapping(mapping_id))?;
            let resolved = match inline_suffix {
                None => base,
                Some(s) => {
                    let mut composed = base;
                    composed.push_str(s);
                    composed
                }
            };
            // R311ow — ONE routed SSOT with the literal declare, and the same
            // local-registration rollback on a gate reject.
            //
            // R2959 — local registration on the RESOLVED literal, announcement
            // on the ALIAS. It used to announce the resolved literal, which is
            // not what zenoh-pico sends for a queryable (see
            // `declare_queryable_on_wire`).
            self.declare_queryable_on_wire(resolved, mapping_id, inline_suffix, options, callback)
        }
        #[cfg(not(feature = "query-queryable"))]
        {
            let _ = (mapping_id, inline_suffix, options, callback);
            Err(QueryableAliasError::FeatureDisabled)
        }
    }

    /// R311ow — the wire-announce half of [`Self::declare_queryable`] (pico
    /// `_z_register_queryable` lines 348-362): emit `Declare(DeclQueryable)`
    /// through the transport send seam iff `allowed_origin.allows_remote()`,
    /// returning the matching type-erased retraction closure for the
    /// [`Queryable`] handle's `Drop`. `Ok(None)` for a session-local queryable
    /// (no router announce). On a build without the `declare-queryable` codec,
    /// `Ok(None)` — the local queryable stays valid for loopback /
    /// directly-connected delivery; only the router announce is elided
    /// (signature-stability: the routed-declare path is the cfg-gated half, the
    /// local registration is always available). The queryable sibling of
    /// [`Self::announce_subscriber`].
    ///
    /// R311ow — gated on `query-queryable` (not just the impl block's
    /// `transport-unicast`): the sole call site is [`Self::declare_queryable`]'s
    /// `query-queryable`-gated body, so a `transport-unicast` build WITHOUT
    /// `query-queryable` (the handshake-only subset lane) would otherwise carry
    /// this method as dead code. Unlike [`Self::announce_subscriber`], whose
    /// caller (`declare_subscriber`) is always compiled in the unicast impl, the
    /// queryable registry — and thus its declare entry — is `query-queryable`-gated.
    #[cfg(feature = "query-queryable")]
    fn announce_queryable(
        &self,
        id: QueryableId,
        mapping_id: wz_session_core::wire_id::ExprId,
        suffix: Option<&str>,
        options: &QueryableOptions,
    ) -> Result<Option<QueryableRetraction>, QueryableAliasError>
    where
        SessionLinkActions<R, T>: Send + Sync + 'static,
    {
        #[cfg(feature = "declare-queryable")]
        {
            // pico (`_z_register_queryable`, primitives.c:348): emit only when
            // the locality allows remote; a SessionLocal queryable is loopback
            // only.
            if !options.allowed_origin.allows_remote() {
                return Ok(None);
            }
            fn map_queryable_err(e: SendDeclareError) -> QueryableAliasError {
                match e {
                    SendDeclareError::Keyexpr(inner) => QueryableAliasError::InvalidKeyexpr(inner),
                    // W3 — literal keyexpr over MAX_KEYEXPR_BYTES, typed through.
                    // Both mean "too large to send; no wire bytes emitted, and
                    // nothing cached" — one bound is the codec's, the other the
                    // reassembly slot's.
                    SendDeclareError::Codec(_) | SendDeclareError::ExceedsReassemblyCap => {
                        QueryableAliasError::ExceedsCapacity
                    }
                    // R2238 — NOT folded in above: that group's shared claim
                    // includes "no wire bytes emitted", which this one breaks.
                    SendDeclareError::FragmentTxBudgetExhausted => {
                        QueryableAliasError::FragmentChainAbandoned
                    }
                    // F2 — reconnect-window reject, typed through.
                    SendDeclareError::TransportUnavailable => {
                        QueryableAliasError::TransportUnavailable
                    }
                    // R311g1 — reachable only in a feature combo where
                    // `declare-queryable` is ON but the send-seam codec
                    // (`codec-declare`) is OFF; honest projection.
                    SendDeclareError::FeatureDisabled => QueryableAliasError::FeatureDisabled,
                    // An aliased announce resolves its id through the outbound
                    // table; one retracted before this announce is unknown here.
                    SendDeclareError::UnknownMappingId(id) => {
                        QueryableAliasError::UnknownMapping(id)
                    }
                    // `declare_queryable` lives on `impl Session<R, T,
                    // Unicast>`, so the seam never returns RequiresUnicast; every
                    // caller hands a suffix for a literal, so neither the
                    // reserved-zero nor the missing-key arm is reachable. A
                    // declaration is reliable and blocking by its QoS, so no queue
                    // profile drops it at a held conduit, and no session of this
                    // crate asks its sends to try for room.
                    SendDeclareError::RequiresUnicast
                    | SendDeclareError::ReservedMappingIdZero
                    | SendDeclareError::MissingKeyexpr
                    | SendDeclareError::HeldConduit
                    | SendDeclareError::NoRoom => {
                        unreachable!("declare_queryable prepare/seam returned {e:?} unexpectedly")
                    }
                }
            }
            let actions = self.actions();
            // R311ow — pico parity: the wire queryable id IS the local
            // QueryableId (one entity id, mirroring `_z_get_entity_id`).
            let wire_id = id.as_u64();
            let declare = actions
                .with_outbound_key(mapping_id, suffix, |key| {
                    actions.prepare_declare_queryable(id.entity_id(), key, options.complete)
                })
                .map_err(map_queryable_err)?;
            // A4 — reconnect-replay cache (pico `_z_cache_declaration`) and the seam emit, as one
            // step, like declare_subscriber.
            actions
                .declare_queryable_recorded(
                    id.entity_id(),
                    mapping_id,
                    suffix,
                    options.complete,
                    || {
                        self.send_network_message(
                            wz_session_core::network_message::NetworkMessage::Declare(Box::new(
                                declare,
                            )),
                            /*reliable=*/ true,
                            /*express=*/ false,
                        )
                    },
                )
                .map_err(|e| map_queryable_err(SendDeclareError::from(e)))?;
            // The retraction captures the unicast actions Arc + the wire id;
            // type-erased so `Queryable` stays free of the wire-codec types.
            let actions_for_drop = actions.clone();
            // Id-only unless the declaring ABI asked for the key too — see
            // `QueryableOptions::with_retraction_naming`.
            let names = options.retraction_key().cloned();
            Ok(Some(Box::new(move || {
                // A drop has no caller to answer: a refusal is the link's, as a down link's is.
                let _ = match &names {
                    Some(key) => actions_for_drop.send_undeclare_queryable_naming(
                        wire_id,
                        key.mapping_id,
                        &key.suffix,
                    ),
                    None => actions_for_drop.send_undeclare_queryable(wire_id),
                };
            })))
        }
        #[cfg(not(feature = "declare-queryable"))]
        {
            let _ = (id, mapping_id, suffix, options);
            Ok(None)
        }
    }

    /// R311ou — declare a ROUTED [`Subscriber`] on `keyexpr` + `options` that
    /// fires `callback` on every matching inbound `Sample`, AND announces the
    /// subscription to the peer/router by emitting a `Declare(DeclSubscriber)`
    /// on the outbound link (when `options.allowed_origin` allows remote). The
    /// wz analogue of zenoh-pico's `z_declare_subscriber` /
    /// `_z_register_subscriber` (`vendor/zenoh-pico/src/net/primitives.c:210`):
    /// register the local callback table entry, then — iff
    /// `_z_locality_allows_remote(allowed_origin)` — emit the wire
    /// `DeclSubscriber` so a router routes matching Pushes back to this session.
    /// Verified end-to-end against `zenohd` v1.5.0 (the R311ou Layer Z interop
    /// test); the prior R311or "router-mode subscriber out of scope" finding was
    /// empirically falsified.
    ///
    /// Returns a [`Subscriber`] handle whose `Drop` (RAII) unregisters the local
    /// callback AND, for a routed subscriber, emits the matching
    /// `Declare(UndeclSubscriber)` retraction so the router stops routing. A
    /// session-local subscriber (`Locality::SessionLocal`) registers locally
    /// only and emits nothing, exactly as pico gates the emit on
    /// `_z_locality_allows_remote`.
    ///
    /// Fallible (pico `z_result_t` parity): the keyexpr now reaches the outbound
    /// wire, so it runs the R300 outbound pico-safety gate. A non-canonical /
    /// R299-bug-#3 keyexpr returns [`SubscribeError::InvalidKeyexpr`] with the
    /// local registration ROLLED BACK (pico unregisters on `_z_send_declare`
    /// failure, primitives.c:243), so a rejected declare leaves no orphan
    /// subscriber. `ExceedsCapacity` / `FeatureDisabled` / `TransportUnavailable`
    /// mirror the [`Self::declare_token`] reject family; there is no
    /// `RequiresUnicast` (this method lives on `impl Session<R, T, Unicast>`, so
    /// a multicast call is a compile error — the multicast `declare_subscriber`
    /// is the infallible local-only sibling).
    ///
    /// R311ou — the wire emit routes through the [`Self::send_network_message`]
    /// transport send seam (the B5b SSOT, uniform with [`Self::declare_token`]);
    /// the build half + reconnect-replay cache are the
    /// `SessionLinkActions::prepare_declare_subscriber` /
    /// `cache_subscriber_declaration` SSOTs shared with the
    /// `send_declare_subscriber` wrapper. The wire subscriber id IS the local
    /// [`SubscriptionId`] (one entity id for the local table key + the
    /// `DeclSubscriber` + the `UndeclSubscriber`), mirroring pico's single
    /// `_z_get_entity_id` — no separate wire-id counter.
    /// R2703 — declare a subscriber whose delivery applies BACKPRESSURE instead
    /// of dropping: samples are projected by `project`, queued to `capacity`,
    /// and handed to the returned receiver, and when that queue is full the
    /// drive loop WAITS rather than discarding the newest sample.
    ///
    /// This is the seam `declare_subscriber` cannot offer. Its callback runs
    /// inline on the drive loop, so a consumer that needs a queue has to drop on
    /// overflow — and dropping is what this tree already refused on the TX side
    /// (`writer_queue`: "the peer's backpressure IS the flow control"). Upstream
    /// subscribes its own SSE bridge through a blocking FIFO handler for the
    /// same reason.
    ///
    /// `project` runs ON the drive loop and must stay cheap: it exists because
    /// [`SampleRef`] borrows the frame, so the
    /// caller says what to keep rather than this seam inventing a type for it.
    ///
    /// ⚠ The waiting happens in [`Self::drain_buffered`], which a drive loop
    /// must await. A caller that declares a buffered subscriber and never drains
    /// gets a queue that fills and then stops being emptied — the samples stay
    /// staged rather than being lost, but nothing moves.
    ///
    /// # Panics
    ///
    /// If `capacity` is 0. A queue nothing can enter is not a smaller queue, it
    /// is a subscription the loop would wait on forever.
    pub fn declare_subscriber_buffered<I, P>(
        &self,
        keyexpr: impl Into<String>,
        options: SubscribeOptions,
        capacity: usize,
        mut project: P,
    ) -> Result<
        (
            Subscriber<R>,
            tokio::sync::mpsc::Receiver<I>,
            buffered::BufferedDrainStage,
        ),
        SubscribeError,
    >
    where
        I: Send + 'static,
        P: FnMut(&SampleRef<'_>) -> I + Send + 'static,
        wz_session_core::session_actions::SessionLinkActions<R, T>: Send + Sync,
        T: 'static,
        // R2708 (item 785) — the profile must offer the two SYNCHRONOUS things
        // a generic session needs of its per-iteration work. The awaiting is
        // the loop's, which knows the concrete type.
        <R as SessionRuntime>::IterationWork: buffered::BufferedWork,
    {
        let (mut deliver, rx, drain_stage) = self.buffered_delivery::<I>(capacity);
        let subscriber =
            self.declare_subscriber(keyexpr, options, move |sample| deliver(project(sample)))?;
        Ok((subscriber, rx, drain_stage))
    }

    /// R2819 — the staged delivery [`Self::declare_subscriber_buffered`] is
    /// built on, for a subscriber whose samples do not all come out of ONE
    /// plain subscription callback. The advanced subscriber is that case: it
    /// delivers from its live callback, from recovery and history replies and
    /// from a buffer flush, all through one `on_sample`, so the stage has to be
    /// a value that `on_sample` can be rather than a wrapper around a callback.
    ///
    /// Returns the deliverer, the consumer's receiver and the drain handle,
    /// the last two exactly as `declare_subscriber_buffered` returns them. The
    /// deliverer owns the drain, so the registry's weak handle dies with
    /// whatever owns the deliverer.
    ///
    /// # Panics
    ///
    /// If `capacity` is 0, for the reason `declare_subscriber_buffered` gives.
    pub(crate) fn buffered_delivery<I>(
        &self,
        capacity: usize,
    ) -> (
        impl FnMut(I) + Send + 'static,
        tokio::sync::mpsc::Receiver<I>,
        buffered::BufferedDrainStage,
    )
    where
        I: Send + 'static,
        <R as SessionRuntime>::IterationWork: buffered::BufferedWork,
    {
        let (stage, drain, rx) = buffered::buffered_pair::<I>(capacity);
        // R2708 (item 785) — REGISTERED ON THE KERNEL, not on this handle. The
        // drive loop holds `SessionLinkActions` and nothing else that means
        // "this session", so this is the one place a registration can be made
        // that the loop can find on its own. Registering on the handle is what
        // made delivery depend on the host wiring a stage.
        self.transport.core.iteration_work.register(&drain);
        // The deliverer STAGES and returns; it never waits, because it runs on
        // the drive loop. `drain` is moved in so its owner owns the drain and
        // the registry's weak handle dies with it.
        let deliver = move |item: I| {
            let _keepalive = &drain;
            buffered::stage_into(&stage, item);
        };
        // R2708 (item 785) — the third value is no longer an OBLIGATION, and
        // saying so is the point: this session's drains now hang off the kernel
        // and `drive_session_until_terminal*` awaits them every iteration, so a
        // host that wires nothing is correct. It stays as a HANDLE for the one
        // case that remains — an embedder driving through a loop of its own,
        // which wz's entries are not.
        (deliver, rx, self.transport.core.iteration_work.stage())
    }

    /// R2703 — move every buffered subscription's staged samples into its
    /// consumer's queue, AWAITING capacity. The drive loop calls this once per
    /// iteration; it is the only place a slow consumer can stop this session.
    ///
    /// A session with no buffered subscription walks an empty vector.
    ///
    /// R2708 (item 785) — `drive_session_until_terminal*` now awaits this on
    /// every iteration WITHOUT being asked, because the registry hangs off the
    /// kernel the loop already holds. It stays public for an embedder driving
    /// through a loop of its own; calling it from a `LoopStages::after_dispatch`
    /// on top of one of wz's entries is harmless and redundant — the second
    /// walk finds an empty registry.
    pub async fn drain_buffered(&self)
    where
        <R as SessionRuntime>::IterationWork: buffered::BufferedWork,
    {
        // Through the STAGE rather than the registry's inherent `drain_all`:
        // that keeps the trait's surface synchronous, so no future has to be
        // nameable by a profile that has no executor.
        self.transport.core.iteration_work.stage().drain().await;
    }

    pub fn declare_subscriber(
        &self,
        keyexpr: impl Into<String>,
        options: SubscribeOptions,
        callback: impl FnMut(&SampleRef<'_>) + Send + 'static,
    ) -> Result<Subscriber<R>, SubscribeError>
    where
        // R311ou — honest bound: a ROUTED subscriber's RAII `Drop` emits the
        // `Declare(UndeclSubscriber)` from the type-erased retraction closure,
        // which captures the `Arc<SessionLinkActions<R, T>>` behind the opaque
        // `R::Shared<_>` GAT. For that closure (and so the `Subscriber<R>`
        // handle) to be `Send` — droppable from any thread — the bundle must be
        // `Send + Sync` (concrete `TokioRuntime` `Shared = Arc` satisfies it
        // transparently). `T: 'static` so the captured `SessionLinkActions<R, T>`
        // outlives the `'static` retraction box. Propagated from
        // `announce_subscriber`.
        wz_session_core::session_actions::SessionLinkActions<R, T>: Send + Sync,
        T: 'static,
    {
        self.declare_subscriber_on_wire(
            keyexpr.into(),
            0,
            None,
            options,
            ExclusiveCallback(callback),
        )
        .map_err(literal_subscribe_error)
    }

    /// [`Self::declare_subscriber`] for a callback the session may call through a shared borrow
    /// from any thread (`Fn + Send + Sync`), as zenoh's own subscriber callbacks are. Its row holds
    /// the callback and the latch of its calls: a dispatch that matches it begins a call under the
    /// observer and makes it once the observer is let go, on its own thread and in the order it
    /// matched, with no deferred cell between the row and the call; what no dispatch owes it (a
    /// loopback publish) is staged on the deferred queue and begun when a drainer runs it.
    pub fn declare_subscriber_shared(
        &self,
        keyexpr: impl Into<String>,
        options: SubscribeOptions,
        callback: impl Fn(&SampleRef<'_>) + Send + Sync + 'static,
    ) -> Result<Subscriber<R>, SubscribeError>
    where
        wz_session_core::session_actions::SessionLinkActions<R, T>: Send + Sync,
        T: 'static,
    {
        self.declare_subscriber_on_wire(keyexpr.into(), 0, None, options, SharedCallback(callback))
            .map_err(literal_subscribe_error)
    }

    /// The row of a subscriber with a shared callback, registered in the application half this
    /// session reaches and told to no link: [`Self::announce_subscriber_row`] tells a link of
    /// it, on this session or on any other session over the same half. The one refusal is the
    /// subscriber table's.
    pub fn register_subscriber_row_shared(
        &self,
        keyexpr: impl Into<String>,
        options: SubscribeOptions,
        callback: impl Fn(&SampleRef<'_>) + Send + Sync + 'static,
    ) -> Result<SubscriberRow<R>, RegisterError> {
        let keyexpr = keyexpr.into();
        let (id, callback) =
            self.register_subscriber_local(&keyexpr, &options, SharedCallback(callback))?;
        Ok(SubscriberRow::new(
            self.observer.clone(),
            id,
            keyexpr,
            options,
            callback,
        ))
    }

    /// [`Self::register_subscriber_row_shared`], the row telling `watch` each sample it is
    /// offered, in the dispatch that offers it ([`OfferWatch`]): what a host that serves several
    /// links from one row reads the link a sample came over by, which the call, made after the
    /// dispatch or by another thread's drain, no longer knows.
    pub fn register_subscriber_row_watched(
        &self,
        keyexpr: impl Into<String>,
        options: SubscribeOptions,
        callback: impl Fn(&SampleRef<'_>) + Send + Sync + 'static,
        watch: OfferWatch,
    ) -> Result<SubscriberRow<R>, RegisterError> {
        let keyexpr = keyexpr.into();
        let (id, callback) = self.register_subscriber_local(
            &keyexpr,
            &options,
            subscriber::WatchedCallback { callback, watch },
        )?;
        Ok(SubscriberRow::new(
            self.observer.clone(),
            id,
            keyexpr,
            options,
            callback,
        ))
    }

    /// Tell this session's link of `row`, as `(mapping_id, suffix)` (the row's literal when
    /// `mapping_id` is `0`) and under the row's id, as [`Self::declare_subscriber_shared`]
    /// announces a subscriber it registers. A refusal sends nothing and leaves the row as it was.
    pub fn announce_subscriber_row(
        &self,
        row: &SubscriberRow<R>,
        mapping_id: wz_session_core::wire_id::ExprId,
        suffix: Option<&str>,
    ) -> Result<SubscriberAnnouncement<R>, SubscribeAliasError>
    where
        wz_session_core::session_actions::SessionLinkActions<R, T>: Send + Sync,
        T: 'static,
    {
        let suffix = if mapping_id == 0 {
            Some(row.keyexpr())
        } else {
            suffix
        };
        let retraction = self.announce_subscriber_aggregated(
            row.id(),
            row.keyexpr(),
            mapping_id,
            suffix,
            row.options(),
        )?;
        Ok(SubscriberAnnouncement::new(
            self.declaration_order.clone(),
            retraction,
        ))
    }

    /// The one routed subscriber declare: register the callback on `literal`
    /// locally, and announce it to the peer as `(mapping_id, suffix)` — the
    /// literal itself when `mapping_id == 0`.
    ///
    /// The two are separate because they answer different questions. The local
    /// registration decides which samples THIS session delivers, so it matches
    /// the resolved literal. The announcement decides what the peer reads, and a
    /// declaring ABI chooses that form: zenoh-pico announces a subscriber on
    /// the caller's own wire expression
    /// (`vendor/zenoh-pico/src/net/primitives.c` @
    /// `_z_wireexpr_t wire_expr = _z_declared_keyexpr_alias_to_wire(keyexpr, _Z_RC_IN_VAL(zn));`),
    /// which is an alias whenever the caller's key carries a declaration.
    fn declare_subscriber_on_wire(
        &self,
        literal: String,
        mapping_id: wz_session_core::wire_id::ExprId,
        suffix: Option<&str>,
        options: SubscribeOptions,
        callback: impl CallbackForm,
    ) -> Result<Subscriber<R>, SubscribeAliasError>
    where
        wz_session_core::session_actions::SessionLinkActions<R, T>: Send + Sync,
        T: 'static,
    {
        let keyexpr_string = literal;
        let (id, callback) = self
            .register_subscriber_local(&keyexpr_string, &options, callback)
            .map_err(SubscribeAliasError::Refused)?;
        let wire_suffix = if mapping_id == 0 {
            Some(keyexpr_string.as_str())
        } else {
            suffix
        };
        let retraction = match self.announce_subscriber_aggregated(
            id,
            &keyexpr_string,
            mapping_id,
            wire_suffix,
            &options,
        ) {
            Ok(retraction) => retraction,
            Err(e) => {
                // pico parity (`_z_register_subscriber`, primitives.c:243): roll
                // back the just-registered local entry when the wire announce
                // fails, so a gate-rejected keyexpr leaves no orphan local
                // subscriber. `stop` suppresses any sample matched between the
                // register and this rollback.
                callback.stop();
                R::with_mutex_mut(&self.observer, |observer| {
                    observer.unregister_subscriber(id)
                });
                return Err(e);
            }
        };
        Ok(Subscriber {
            observer: self.observer.clone(),
            declaration_order: self.declaration_order.clone(),
            id,
            keyexpr: keyexpr_string,
            options,
            callback,
            armed: true,
            retraction,
        })
    }

    /// [`Self::announce_subscriber`] under this session's aggregation: a subscriber on `literal`
    /// that an aggregate includes is announced as the aggregate, by the first subscriber under it
    /// and by no later one, and the declaration is retracted with the last
    /// ([`crate::declaration_aggregation`]). A subscriber no aggregate includes, and one local to
    /// the session, is announced as before.
    fn announce_subscriber_aggregated(
        &self,
        id: SubscriptionId,
        literal: &str,
        mapping_id: wz_session_core::wire_id::ExprId,
        suffix: Option<&str>,
        options: &SubscribeOptions,
    ) -> Result<Option<SubscriberRetraction>, SubscribeAliasError>
    where
        wz_session_core::session_actions::SessionLinkActions<R, T>: Send + Sync,
        T: 'static,
    {
        #[cfg(feature = "declare-subscriber")]
        if options.allowed_origin.allows_remote() {
            let aggregate = self
                .aggregation
                .read()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .subscriber_aggregate(literal)
                .map(String::from);
            if let Some(aggregate) = aggregate {
                return self.join_aggregated_subscriber(id, aggregate, options);
            }
        }
        #[cfg(not(feature = "declare-subscriber"))]
        let _ = literal;
        self.announce_subscriber(id, mapping_id, suffix, options)
    }

    /// Stand subscriber `id` on `aggregate`'s declaration, making it when no subscriber of this
    /// session stands on it yet. The table's lock is not held across the announce: sending takes
    /// the observer lock in a build with an egress policy, and a teardown holds the observer when
    /// it leaves the table.
    #[cfg(feature = "declare-subscriber")]
    fn join_aggregated_subscriber(
        &self,
        id: SubscriptionId,
        aggregate: String,
        options: &SubscribeOptions,
    ) -> Result<Option<SubscriberRetraction>, SubscribeAliasError>
    where
        wz_session_core::session_actions::SessionLinkActions<R, T>: Send + Sync,
        T: 'static,
    {
        let first = {
            let mut held = self
                .aggregated_subscribers
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            match held.get_mut(&aggregate) {
                Some(entry) => {
                    entry.holders += 1;
                    false
                }
                None => {
                    held.insert(
                        aggregate.clone(),
                        AggregatedSubscriber {
                            holders: 1,
                            retraction: None,
                        },
                    );
                    true
                }
            }
        };
        let leave =
            leave_aggregated_subscriber(self.aggregated_subscribers.clone(), aggregate.clone());
        if !first {
            return Ok(Some(leave));
        }
        let announced = self.announce_subscriber(id, 0, Some(aggregate.as_str()), options);
        let mut held = self
            .aggregated_subscribers
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        match announced {
            Ok(Some(retraction)) => {
                // This subscriber still holds the entry, so no leave can have removed it.
                if let Some(entry) = held.get_mut(&aggregate) {
                    entry.retraction = Some(retraction);
                }
                Ok(Some(leave))
            }
            // Nothing stands on the wire for the aggregate, so the entry goes and the next
            // subscriber under it announces again; one that joined meanwhile leaves nothing.
            other => {
                held.remove(&aggregate);
                other
            }
        }
    }

    /// R311ou — the wire-announce half of [`Self::declare_subscriber`] (pico
    /// `_z_register_subscriber` lines 235-246): emit `Declare(DeclSubscriber)`
    /// through the transport send seam iff `allowed_origin.allows_remote()`,
    /// returning the matching type-erased retraction closure for the
    /// [`Subscriber`] handle's `Drop`. `Ok(None)` for a session-local
    /// subscriber (no router announce). On a build without the
    /// `declare-subscriber` codec, `Ok(None)` — the local subscriber stays valid
    /// for loopback / directly-connected delivery; only the router announce is
    /// elided (signature-stability: the routed-declare path is the cfg-gated
    /// half, the local registration is always available).
    fn announce_subscriber(
        &self,
        id: SubscriptionId,
        mapping_id: wz_session_core::wire_id::ExprId,
        suffix: Option<&str>,
        options: &SubscribeOptions,
    ) -> Result<Option<SubscriberRetraction>, SubscribeAliasError>
    where
        // R311y205 (transport-multilink IMPL-2b-i) — the shared session kernel +
        // per-link state are held behind the opaque `R::Shared<_>` GAT, whose
        // auto-traits generic-`R` code cannot infer. The type-erased retraction
        // closure captures the actions handle (`Arc<SessionLinkActions>`), so it
        // needs `SessionLinkActions: Send + Sync`; concrete-`R` (`TokioRuntime`,
        // `Shared = Arc`) satisfies it transparently. One bound spells the whole
        // bundle.
        wz_session_core::session_actions::SessionLinkActions<R, T>: Send + Sync,
        T: 'static,
    {
        #[cfg(feature = "declare-subscriber")]
        {
            // pico (`_z_register_subscriber`, primitives.c:235): emit only when
            // the locality allows remote; a SessionLocal subscriber is loopback
            // only.
            if !options.allowed_origin.allows_remote() {
                return Ok(None);
            }
            fn map_subscribe_err(e: SendDeclareError) -> SubscribeAliasError {
                match e {
                    SendDeclareError::Keyexpr(inner) => SubscribeAliasError::InvalidKeyexpr(inner),
                    // W3 — literal keyexpr over MAX_KEYEXPR_BYTES, typed through.
                    // Both mean "too large to send; no wire bytes emitted, and
                    // nothing cached" — one bound is the codec's, the other the
                    // reassembly slot's.
                    SendDeclareError::Codec(_) | SendDeclareError::ExceedsReassemblyCap => {
                        SubscribeAliasError::ExceedsCapacity
                    }
                    // R2238 — NOT folded in above: that group's shared claim
                    // includes "no wire bytes emitted", which this one breaks.
                    SendDeclareError::FragmentTxBudgetExhausted => {
                        SubscribeAliasError::FragmentChainAbandoned
                    }
                    // F2 — reconnect-window reject, typed through.
                    SendDeclareError::TransportUnavailable => {
                        SubscribeAliasError::TransportUnavailable
                    }
                    // R311g1 — reachable only in a feature combo where
                    // `declare-subscriber` is ON but the send-seam codec
                    // (`codec-declare`) is OFF; honest projection.
                    SendDeclareError::FeatureDisabled => SubscribeAliasError::FeatureDisabled,
                    // An aliased announce resolves its id through the outbound
                    // table; one retracted between the caller's declare and this
                    // announce is unknown here.
                    SendDeclareError::UnknownMappingId(id) => {
                        SubscribeAliasError::UnknownMapping(id)
                    }
                    // `declare_subscriber` lives on `impl Session<R, T,
                    // Unicast>`, so the seam takes the unicast arm and never
                    // returns RequiresUnicast; every caller hands a suffix for a
                    // literal, so neither the reserved-zero nor the missing-key
                    // arm is reachable. A declaration is reliable and blocking by
                    // its QoS, so no queue profile drops it at a held conduit, and
                    // no session of this crate asks its sends to try for room.
                    SendDeclareError::RequiresUnicast
                    | SendDeclareError::ReservedMappingIdZero
                    | SendDeclareError::MissingKeyexpr
                    | SendDeclareError::HeldConduit
                    | SendDeclareError::NoRoom => {
                        unreachable!("declare_subscriber prepare/seam returned {e:?} unexpectedly")
                    }
                }
            }
            let actions = self.actions();
            // R311ou — pico parity: the wire subscriber id IS the local
            // SubscriptionId (one entity id, mirroring `_z_get_entity_id`).
            let wire_id = id.as_u64();
            let declare = actions
                .with_outbound_key(mapping_id, suffix, |key| {
                    actions.prepare_declare_subscriber(id.entity_id(), key)
                })
                .map_err(map_subscribe_err)?;
            // A4 — reconnect-replay cache (pico `_z_cache_declaration`) and the seam emit, as one
            // step: a declaration made while a paced replay is walking the cache is replayed in its
            // turn and not sent ahead of what it depends on.
            actions
                .declare_subscriber_recorded(id.entity_id(), mapping_id, suffix, || {
                    self.send_network_message(
                        wz_session_core::network_message::NetworkMessage::Declare(Box::new(
                            declare,
                        )),
                        /*reliable=*/ true,
                        /*express=*/ false,
                    )
                })
                .map_err(|e| map_subscribe_err(SendDeclareError::from(e)))?;
            // The retraction captures the unicast actions Arc + the wire id;
            // type-erased so `Subscriber<R>` stays free of the `T` clock param.
            let actions_for_drop = actions.clone();
            // Id-only unless the declaring ABI asked for the key too — see
            // `SubscribeOptions::with_retraction_naming`.
            let names = options.retraction_key().cloned();
            Ok(Some(Box::new(move || {
                // A drop has no caller to answer: a refusal is the link's, as a down link's is.
                let _ = match &names {
                    Some(key) => actions_for_drop.send_undeclare_subscriber_naming(
                        wire_id,
                        key.mapping_id,
                        &key.suffix,
                    ),
                    None => actions_for_drop.send_undeclare_subscriber(wire_id),
                };
            })))
        }
        #[cfg(not(feature = "declare-subscriber"))]
        {
            let _ = (id, mapping_id, suffix, options);
            Ok(None)
        }
    }

    /// R248 — declare a [`LivelinessToken`] on `keyexpr` + `options`,
    /// emitting a `Declare(DeclToken)` on the outbound link so the
    /// peer's liveliness-token table can fan the declaration out to
    /// any subscribers that intersect the keyexpr. Mirrors
    /// zenoh-pico's `_z_declare_liveliness_token`
    /// (`vendor/zenoh-pico/src/net/liveliness.c:52-95`):
    /// `_z_get_entity_id` allocation → `_z_liveliness_send_declare_token`.
    ///
    /// Wire-side semantics: a fresh `token_id` is allocated via
    /// [`SessionLinkActions::alloc_next_token_id`] (independent
    /// counter from subscriber / queryable / request id spaces, see
    /// the field comment on
    /// `SessionLinkActions::next_outbound_token_id`) and embedded
    /// in both the `Declare(DeclToken)` emitted here and the
    /// `Declare(UndeclToken)` emitted by the returned handle's
    /// `Drop` (or explicit [`LivelinessToken::undeclare`]). The
    /// keyexpr is sent in inline-literal form
    /// (`mapping_id = 0, suffix = Some(literal)`); for the
    /// previously-declared-keyexpr alias form use
    /// [`Self::declare_token_aliased`].
    ///
    /// Like [`Self::declare_subscriber`] / [`Self::declare_queryable`] (R311ou /
    /// R311ow routed those declares), the Liveliness Token emits a `Declare` at
    /// declare time. The distinction is in what the declaration MEANS and in the
    /// undeclare semantics: a `DeclSubscriber` / `DeclQueryable` registers
    /// ROUTING INTEREST on the router (so matching Pushes / Queries route back to
    /// this session, retracted by the handle's `Drop` only when remote-local),
    /// whereas a `DeclToken` drives the liveliness fan-out — it MUST emit wire on
    /// both declare AND undeclare so the peer's liveliness subscribers receive
    /// PUT + DELETE samples (per zenoh-pico's `z_liveliness_declare_token`
    /// doc-comment: "subscribers on an intersecting key expression will receive a
    /// PUT sample when connectivity is achieved, and a DELETE sample if it's
    /// lost").
    ///
    /// Returns a [`LivelinessToken`] handle whose `Drop` emits
    /// `Declare(UndeclToken)` (RAII), retracting the token from the
    /// peer. The token stays alive on the peer for as long as this
    /// handle is alive on the local session.
    ///
    /// Returns `Err(LivelinessAliasError::InvalidKeyexpr(_))` (R300)
    /// when `keyexpr` fails the outbound pico-safety gate — either
    /// non-canonical per the zenoh keyexpr grammar or matching the
    /// R299 bug #3 SIGABRT pattern family. The gate rejects pre-emit,
    /// so the wire bytes never leave and the token id allocator state
    /// is unchanged (the id is *consumed* but with no token-id
    /// bookkeeping leak: `alloc_next_token_id` is a pure counter, and a
    /// skipped id has no protocol meaning on either side per zenoh-pico's
    /// entity-id contract).
    ///
    /// Returns `Err(LivelinessAliasError::IdsExhausted)` once the session
    /// has handed out every `u32` token id; no wire bytes are emitted.
    ///
    /// Returns `Err(LivelinessAliasError::FeatureDisabled)` (R311o)
    /// when the `liveliness-token` feature is disabled on this
    /// `wz-runtime-tokio` build. The method signature stays available
    /// regardless of the feature gate (R311o type-ungating cascade);
    /// the body cfg-gates the wire-emit path and returns the
    /// `FeatureDisabled` variant on a feature-off build so callers do
    /// not need to mirror the cfg-gate at their call site.
    pub fn declare_token(
        &self,
        keyexpr: impl Into<String>,
        options: LivelinessOptions,
    ) -> Result<LivelinessToken<R, T>, LivelinessAliasError> {
        #[cfg(feature = "liveliness-token")]
        {
            let keyexpr_string = keyexpr.into();
            // B5b-2b — the declare family needs the unicast action bundle;
            // a multicast session has none, so reject honestly here (before
            // the seam) rather than letting the multicast send arm's
            // UnsupportedVariant reach map_decl_err's `other => unreachable!`.
            let actions = self.actions();
            let token_id = actions
                .alloc_next_token_id()
                .ok_or(LivelinessAliasError::IdsExhausted)?;
            // declare_token always builds in literal mode (mapping_id = 0,
            // suffix = Some(_)), so the alias-resolution reject variants
            // cannot fire; the `unreachable!()` guards future refactors that
            // change the call shape. The seam's `SendWireError` folds into the
            // same `SendDeclareError` projection via `From`, so the error
            // mapping is shared (and unchanged) across the build + emit halves.
            fn map_decl_err(e: SendDeclareError) -> LivelinessAliasError {
                match e {
                    SendDeclareError::Keyexpr(inner) => LivelinessAliasError::InvalidKeyexpr(inner),
                    // W3 — a literal keyexpr longer than MAX_KEYEXPR_BYTES
                    // is a reachable caller-data condition (not a
                    // protocol invariant), so it projects to the typed
                    // public reject rather than the unreachable guard.
                    // The reassembly-cap refusal is named here rather than
                    // left to the `other` arm below: a DECLARE is bounded by
                    // MAX_KEYEXPR_BYTES, far under any configured cap, so it
                    // should not arise — but "should not" is the wrong thing
                    // to back with a panic when the honest projection costs
                    // one arm.
                    SendDeclareError::Codec(_) | SendDeclareError::ExceedsReassemblyCap => {
                        LivelinessAliasError::ExceedsCapacity
                    }
                    // R2238 — NOT folded in above: that group's shared claim
                    // includes "no wire bytes emitted", which this one breaks.
                    SendDeclareError::FragmentTxBudgetExhausted => {
                        LivelinessAliasError::FragmentChainAbandoned
                    }
                    // A link that is released or reconnecting is a condition of the network and
                    // not of the call: the declare is refused, nothing left the session, and the
                    // caller declares again once the session is established. It is reached when
                    // a token is declared as a link goes down, which a node with a router
                    // dialled to it does as a matter of course.
                    SendDeclareError::TransportUnavailable => {
                        LivelinessAliasError::TransportUnavailable
                    }
                    SendDeclareError::RequiresUnicast => LivelinessAliasError::RequiresUnicast,
                    other => unreachable!(
                        "declare_token literal-mode prepare/seam returned \
                         {other:?} unexpectedly"
                    ),
                }
            }
            // R311mw (B5b-2b-3) — build the `Declare(DeclToken)` via the
            // prepare SSOT (resolve + R300 pico-safety gate + envelope) and
            // route the emit through the [`Self::send_network_message`] send
            // seam instead of `self.actions().send_declare_token` — the Declare
            // family lifted onto the seam (after the Push + Request families,
            // R311ms/mt/mu). The token-id alloc (above) + the reconnect-replay
            // cache + the declarer-side registry register (below) stay
            // session-level: the seam emits the wire Declare only, mirroring
            // zenoh-pico keeping `_z_cache_declaration` / the liveliness
            // registration outside `_z_send_n_msg`. reliable=true / express=false
            // match the prior `send_declare_token` (dispatch_declare reliable,
            // no flush — a Declare carries no express window).
            // The held-token registry admits the token before it is announced; a
            // failure below drops the place, which releases it.
            let place =
                liveliness::TokenPlace::take(self, u64::from(token_id), keyexpr_string.clone())
                    .map_err(LivelinessAliasError::Refused)?;
            let declare = wz_session_core::named_key::NamedKey::literal(&keyexpr_string)
                .ok_or(SendDeclareError::MissingKeyexpr)
                .and_then(|key| actions.prepare_declare_token(token_id, key))
                .map_err(map_decl_err)?;
            // A4 — record for post-reconnect replay (pico `_z_cache_declaration` on `_Z_RES_OK`)
            // and send through the seam, as one step.
            actions
                .declare_token_recorded(
                    token_id,
                    /*mapping_id=*/ 0,
                    Some(&keyexpr_string),
                    || {
                        self.send_network_message(
                            wz_session_core::network_message::NetworkMessage::Declare(Box::new(
                                declare,
                            )),
                            /*reliable=*/ true,
                            /*express=*/ false,
                        )
                    },
                )
                .map_err(|e| map_decl_err(SendDeclareError::from(e)))?;
            // R311mz — the held-token registration (R283) is the place
            // LivelinessToken::new_held, the sole constructor, takes, so the
            // literal and aliased declare paths register identically by
            // construction.
            Ok(LivelinessToken::new_held(
                place,
                (0, keyexpr_string),
                options,
            ))
        }
        #[cfg(not(feature = "liveliness-token"))]
        {
            let _ = (keyexpr, options);
            Err(LivelinessAliasError::FeatureDisabled)
        }
    }

    /// R248 — aliased-keyexpr counterpart of
    /// [`Self::declare_token`]. Resolves `(mapping_id,
    /// inline_suffix)` to the literal form via the outbound mapping
    /// table at declare time (the literal is stored on the returned
    /// handle for introspection symmetry with R245/R246 aliased
    /// flows) AND emits `Declare(DeclToken)` carrying the alias on
    /// the wire (`send_declare_token(token_id, mapping_id,
    /// inline_suffix)` — the more bandwidth-efficient form
    /// zenoh-pico picks natively when the caller hands a previously
    /// `z_declared_keyexpr_t`-form keyexpr to
    /// `z_liveliness_declare_token`).
    ///
    /// Subsequent retraction of `mapping_id` via
    /// [`SessionLinkActions::send_undeclare_kexpr`] does NOT affect
    /// this handle's bookkeeping — the wire frame already left the
    /// session and the peer resolved + stored the literal at
    /// receive time. Same R245/R246 one-shot-resolution contract.
    ///
    /// Returns `Err(LivelinessAliasError::UnknownMapping(id))` when
    /// the mapping is absent at declare time, or
    /// `Err(LivelinessAliasError::InvalidKeyexpr(_))` (R300) when
    /// the reconstructed keyexpr (`prefix || inline_suffix`) fails
    /// the outbound pico-safety gate. Mirror of
    /// [`SubscribeAliasError`] / [`QueryableAliasError`] /
    /// [`QueryAliasError`] / [`PublishAliasError`] on the token
    /// side.
    pub fn declare_token_aliased(
        &self,
        mapping_id: wz_session_core::wire_id::ExprId,
        inline_suffix: Option<&str>,
        options: LivelinessOptions,
    ) -> Result<LivelinessToken<R, T>, LivelinessAliasError> {
        #[cfg(feature = "liveliness-token")]
        {
            // B5b-2b — bind the unicast action bundle once (a multicast
            // session has none, so reject honestly before resolving the
            // outbound mapping table the alias needs).
            let actions = self.actions();
            let base = actions
                .resolve_outbound_mapping(mapping_id)
                .ok_or(LivelinessAliasError::UnknownMapping(mapping_id))?;
            let resolved = match inline_suffix {
                None => base,
                Some(s) => {
                    let mut composed = base;
                    composed.push_str(s);
                    composed
                }
            };
            let token_id = actions
                .alloc_next_token_id()
                .ok_or(LivelinessAliasError::IdsExhausted)?;
            // R311mw (B5b-2b-3) — aliased Declare onto the send seam; same
            // shape as `Session::declare_token`, routed by (mapping_id,
            // inline_suffix) instead of (0, literal). The seam's
            // `SendWireError` folds into the same `SendDeclareError` projection
            // via `From` so the error mapping is shared across the build + emit
            // halves (`liveliness::token_declare_error`).
            // As `declare_token`: admitted before it is announced, released if the
            // announce fails.
            let place = liveliness::TokenPlace::take(self, u64::from(token_id), resolved)
                .map_err(LivelinessAliasError::Refused)?;
            let declare = actions
                .with_outbound_key(mapping_id, inline_suffix, |key| {
                    actions.prepare_declare_token(token_id, key)
                })
                .map_err(liveliness::token_declare_error)?;
            // A4 — record for post-reconnect replay (pico `_z_cache_declaration` on `_Z_RES_OK`)
            // and send through the seam, as one step.
            actions
                .declare_token_recorded(token_id, mapping_id, inline_suffix, || {
                    self.send_network_message(
                        wz_session_core::network_message::NetworkMessage::Declare(Box::new(
                            declare,
                        )),
                        /*reliable=*/ true,
                        /*express=*/ false,
                    )
                })
                .map_err(|e| liveliness::token_declare_error(SendDeclareError::from(e)))?;
            // R311mz — new_held takes the place the RESOLVED literal holds in the
            // declarer-side LocalTokenRegistry. The prior code constructed the
            // handle WITHOUT registering, so an aliased-declared token was
            // never replayed to a peer that subscribed later (the asymmetry
            // with the literal declare_token path; pico always registers —
            // net/liveliness.c:77). The shared constructor makes the two paths
            // register identically by construction.
            Ok(LivelinessToken::new_held(
                place,
                (mapping_id, inline_suffix.unwrap_or_default().to_string()),
                options,
            ))
        }
        #[cfg(not(feature = "liveliness-token"))]
        {
            let _ = (mapping_id, inline_suffix, options);
            Err(LivelinessAliasError::FeatureDisabled)
        }
    }

    /// The row of liveliness token `token_id` on the literal `keyexpr`, held in the application half
    /// this session reaches and told to no link: [`Self::announce_token_row`] tells a link of it,
    /// on this session or on any other session over the same half.
    ///
    /// The id is the caller's and not this session's counter: the node that owns the half issues
    /// each token id once, so that every link is told a token under the one id the half answers
    /// interests with. It is not `0`, the id a router propagates a token under. Holding an id
    /// held already changes nothing, as `LocalTokenRegistry::register` says, so the caller
    /// issues each id once.
    ///
    /// The one refusal is the held-token registry's ([`LivelinessAliasError::Refused`]); a build
    /// without `liveliness-token` refuses with [`LivelinessAliasError::FeatureDisabled`].
    pub fn register_token_row(
        &self,
        token_id: wz_session_core::wire_id::EntityId,
        keyexpr: impl Into<String>,
        options: LivelinessOptions,
    ) -> Result<LivelinessTokenRow<R>, LivelinessAliasError> {
        #[cfg(feature = "liveliness-token")]
        {
            let keyexpr = keyexpr.into();
            R::with_mutex_mut(&self.observer, |observer| {
                observer.with_app(|app| {
                    app.local_tokens
                        .register_linked(u64::from(token_id), &keyexpr, options.links())
                })
            })
            .map_err(LivelinessAliasError::Refused)?;
            Ok(LivelinessTokenRow::new(
                self.observer.clone(),
                token_id,
                keyexpr,
                options,
            ))
        }
        #[cfg(not(feature = "liveliness-token"))]
        {
            let _ = (token_id, keyexpr, options);
            Err(LivelinessAliasError::FeatureDisabled)
        }
    }

    /// Tell this session's link of `row`, as `(mapping_id, suffix)` (the row's literal when
    /// `mapping_id` is `0`) and under the row's id, as [`Self::declare_token_aliased`] announces a
    /// token it holds: recorded for the reconnect replay and sent as one step. A refusal sends
    /// nothing and leaves the row as it was; a build without `liveliness-token` refuses with
    /// [`LivelinessAliasError::FeatureDisabled`].
    pub fn announce_token_row(
        &self,
        row: &LivelinessTokenRow<R>,
        mapping_id: wz_session_core::wire_id::ExprId,
        suffix: Option<&str>,
    ) -> Result<LivelinessTokenAnnouncement<R, T>, LivelinessAliasError> {
        #[cfg(feature = "liveliness-token")]
        {
            let suffix = if mapping_id == 0 {
                Some(row.keyexpr())
            } else {
                suffix
            };
            let actions = self.actions();
            let declare = actions
                .with_outbound_key(mapping_id, suffix, |key| {
                    actions.prepare_declare_token(row.id(), key)
                })
                .map_err(liveliness::token_declare_error)?;
            actions
                .declare_token_recorded(row.id(), mapping_id, suffix, || {
                    self.send_network_message(
                        wz_session_core::network_message::NetworkMessage::Declare(Box::new(
                            declare,
                        )),
                        /*reliable=*/ true,
                        /*express=*/ false,
                    )
                })
                .map_err(|e| liveliness::token_declare_error(SendDeclareError::from(e)))?;
            Ok(LivelinessTokenAnnouncement::new(
                self.downgrade(),
                row.id(),
                (mapping_id, suffix.unwrap_or_default().to_string()),
                row.options().retraction_names_the_key(),
            ))
        }
        #[cfg(not(feature = "liveliness-token"))]
        {
            let _ = (row, mapping_id, suffix);
            Err(LivelinessAliasError::FeatureDisabled)
        }
    }

    /// R280 — declare a liveliness subscriber on a literal `keyexpr`
    /// pattern, registering a `LivelinessSampleSink` that fires
    /// for every peer `Decl*Token` whose resolved keyexpr matches the
    /// pattern. Returns a [`LivelinessSubscriber`] RAII handle whose
    /// `Drop` emits `Interest(Final)` on the outbound link and
    /// removes the slot from the local
    /// [`crate::declare::LivelinessSubscriberRegistry`].
    ///
    /// Mirrors zenoh-pico's `z_liveliness_declare_subscriber`
    /// (`vendor/zenoh-pico/src/net/liveliness.c:220-235`):
    /// `_z_register_liveliness_subscriber` allocates the entity id and
    /// inserts the slot; `_z_n_interest_encode` emits the Interest
    /// frame; the optional `history` flag in zenoh-pico's
    /// `z_liveliness_subscriber_options_t` becomes the `CURRENT` bit
    /// on the outbound Interest header and gates the peer's
    /// `_z_liveliness_subscription_trigger_history` replay
    /// (interest.c:198).
    ///
    /// ## Wire side
    ///
    /// One `Interest` frame on the reliable channel with body
    /// `flags = KEYEXPRS | TOKENS | RESTRICTED | FUTURE [| CURRENT]`
    /// carrying the literal keyexpr. The peer registers the
    /// subscription against its remote-interests table; subsequent
    /// `Declare(DeclToken)` / `Declare(UndeclToken)` records that the
    /// peer emits for matching keyexprs arrive here through the
    /// session loop and surface to the application as
    /// [`LivelinessSample`] callbacks with kind `Put` / `Delete`.
    ///
    /// ## Registration ordering
    ///
    /// The local slot register runs BEFORE the wire emit so any
    /// racing inbound dispatch (the peer responding to an earlier
    /// session-arming Interest, an out-of-order DeclToken that
    /// arrives before our Interest is processed by the peer) finds
    /// the slot ready and fires the callback instead of silently
    /// dropping. Same ordering rule as
    /// [`crate::pubsub::SubscriberRegistry::register`].
    ///
    /// ## Aliased counterpart
    ///
    /// For previously-declared-keyexpr alias form use
    /// [`Self::declare_liveliness_subscriber_aliased`] (R282) — same
    /// one-shot-resolution contract as
    /// [`Self::declare_subscriber_aliased`] /
    /// [`Self::declare_token_aliased`], plus the wire-side
    /// bandwidth-efficient alias-form `Interest` emit. The literal
    /// form on this method stays the entry point when the caller has
    /// no prior `send_declare_keyexpr` mapping for the pattern.
    ///
    /// ## Established gate — asymmetric with the aliased counterpart
    ///
    /// R283 added a session-FSM `Established` gate to
    /// [`Self::declare_liveliness_subscriber_aliased`] (the aliased
    /// version already returned `Result`, so adding a `NotEstablished`
    /// variant was non-breaking). This non-aliased version
    /// **does NOT yet enforce the gate** — it remains best-effort
    /// against pre-Established state, relying on the driver-side
    /// buffer + SN-window ordering to land the Interest once
    /// handshake completes. The peer may discard a pre-Established
    /// Interest (`remote-interests` table empty) and the local slot
    /// then waits without ever firing a callback.
    ///
    /// Callers that want the explicit-gate contract can either:
    /// - poll [`Self::is_established`] before calling this method, or
    /// - call [`Self::declare_liveliness_subscriber_aliased`] with a
    ///   prior `send_declare_keyexpr` of the literal pattern.
    ///
    /// R311q — signature switched to
    /// `Result<LivelinessSubscriber, LivelinessSubscriberAliasError>`
    /// for surface parity with [`Self::declare_subscriber_aliased`]
    /// and the sibling aliased entry point. The Result form lets a
    /// feature-OFF build return
    /// `Err(LivelinessSubscriberAliasError::FeatureDisabled)` without
    /// breaking the call signature (signature-stability principle per
    /// `feedback_signature_stability`). The legacy non-aliased path
    /// did NOT enforce the R283 `NotEstablished` gate; that asymmetry
    /// is preserved — pre-Established Interests stay best-effort here
    /// and only the aliased surface returns `NotEstablished` — so the
    /// only NEW Result variant a caller hits on this method is
    /// `FeatureDisabled` (default-build paths still observe `Ok(...)`).
    /// R2369 — the CHANNEL form: deliver samples to a receiver instead of to a
    /// callback. zenoh's `with(handler)`
    /// (`zenoh/src/api/builders/liveliness.rs` @ `pub fn with<Handler>`) beside
    /// its `callback` / `callback_mut`; this crate's callback declare above is
    /// the `callback_mut` of that pair, and this is the other one.
    ///
    /// A THIN ADAPTER over that declare, not a second declare. Everything the
    /// callback form does — the interest-id alloc, the register-before-emit
    /// order, the R311ll rollback, the deferred-fire cell — is behaviour a
    /// second body would have to keep in lock-step by hand, which is what
    /// R311lo's shared `teardown` exists to avoid on the retract side. So the
    /// channel is built from a callback and the real work stays in one place.
    ///
    /// The channel is UNBOUNDED, and that is the deliberate half. A bounded one
    /// would have to decide what happens when it fills, and every answer is
    /// wrong here: blocking would stall the drive loop that fires the deferred
    /// cell (the R311lf lock-free invariant), and dropping would lose a
    /// `Delete` whose `Put` the receiver has already seen, leaving it believing
    /// a withdrawn token is alive — the same stale-liveliness defect R311y521
    /// paid off on the reconnect path. A receiver that cannot keep up grows
    /// memory instead, which is at least visible.
    ///
    /// Dropping the receiver does NOT retract the subscriber: the returned
    /// handle owns that, exactly as in the callback form. The send failure a
    /// dropped receiver produces is discarded for the same reason the callback
    /// form has no error channel.
    pub fn declare_liveliness_subscriber_with_channel(
        &self,
        keyexpr: impl Into<String>,
        options: LivelinessSubscriberOptions,
    ) -> Result<
        (
            LivelinessSubscriber<R, T>,
            tokio::sync::mpsc::UnboundedReceiver<crate::session::liveliness::OwnedLivelinessSample>,
        ),
        LivelinessSubscriberAliasError,
    > {
        let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
        let subscriber = self.declare_liveliness_subscriber(keyexpr, options, move |sample| {
            // A closed receiver is not an error here; see the doc above.
            let _ =
                tx.send(crate::session::liveliness::OwnedLivelinessSample::from_borrowed(&sample));
        })?;
        Ok((subscriber, rx))
    }

    pub fn declare_liveliness_subscriber(
        &self,
        keyexpr: impl Into<String>,
        options: LivelinessSubscriberOptions,
        callback: impl FnMut(LivelinessSample<'_>) + Send + 'static,
    ) -> Result<LivelinessSubscriber<R, T>, LivelinessSubscriberAliasError> {
        #[cfg(feature = "liveliness-subscriber")]
        {
            let keyexpr_string = keyexpr.into();
            let interest_id = u64::from(
                self.actions()
                    .alloc_next_interest_id()
                    .ok_or(LivelinessSubscriberAliasError::IdsExhausted)?,
            );
            // R311y1 — the CURRENT-state-replay request gate, consolidated
            // into LivelinessSubscriberOptions::effective_history (the SSOT;
            // was a 4-line `#[cfg]` block duplicated per declare path,
            // R311cl's "per-call gate, not field gate"). Off -> future-only;
            // options.history / with_history() stay signature-stable no-ops.
            let history = options.effective_history();
            // R311lg — DEFERRED FIRE (the R311lf lock-free callback
            // invariant on the liveliness-sample plane): the registry
            // stores a staging sink that copies each matched sample out
            // and stages it on the session's deferred-fire queue; the
            // drive loop's dispatch SSOT runs `callback` AFTER the
            // observer lock drops, so the callback may re-enter any
            // observer-locking session API (declares, publishes with
            // local loopback, queries, even its own handle's
            // `undeclare`) without self-deadlocking.
            let (cell, sink) = self.deferred_liveliness_sample_sink(callback);
            // Register first, emit Interest second — the order matters for
            // races against an inbound DeclToken whose Interest reached
            // the peer earlier (e.g. a re-declared subscriber after a
            // session-layer Reconnect, R267+ topology). The wire-emit
            // panic-free invariant from `send_declare_token` applies
            // equally to `send_interest_liveliness_subscriber`.
            //
            // R311dh — observer access via R::with_mutex_mut closure form. A
            // subscriber the table refuses is registered nowhere and no
            // Interest is emitted for it.
            R::with_mutex_mut(&self.observer, |observer| {
                observer.with_parts(|app, face| {
                    app.liveliness_subscribers.register(
                        face.remote.tokens(),
                        interest_id,
                        &keyexpr_string,
                        history,
                        sink,
                    )
                })
            })
            .map_err(LivelinessSubscriberAliasError::Refused)?;
            // R311ll (Finding B) — roll the slot back if the wire emit
            // fails. Register-first guards the race against an inbound
            // DeclToken (the slot matches by keyexpr, so a proactive peer
            // declaration can fire it before our Interest lands), but a
            // FAILED send means no Interest reached the peer: the slot
            // would be a permanent orphan firing a callback the caller
            // got no handle to retract. Kill the cell first (suppress any
            // sample staged in the register->send window, the same
            // suppression order as `undeclare`), drop the orphaned slot,
            // and surface the error. No Interest(Final) wire retract —
            // nothing was ever declared to the peer.
            // R311mx (B5b-2b-4) — build the liveliness subscriber Interest and
            // route the emit through the [`Self::send_network_message`] send
            // seam instead of
            // `self.actions().send_interest_liveliness_subscriber` — the
            // Interest family lifted onto the seam after the Push / Request /
            // Declare families. The interest-id alloc + slot register (above) +
            // the Finding-B rollback (below) + the reconnect-replay cache stay
            // session-level; the seam emits the wire Interest only. reliable=true
            // / express=false match the prior wrapper (dispatch_interest
            // reliable, no flush); the builder's CodecError maps to
            // SendWireError::Codec, and both fold into the same
            // `SendWireError -> LivelinessSubscriberAliasError` projection the
            // prior `.into()` used.
            // A4 — record for post-reconnect replay and send through the seam, as one step: the
            // interest is cached only when it was sent (or is owed to a paced replay), and a
            // rejected one is taken out of the cache again.
            let emit = self.actions().declare_interest_recorded(
                interest_id,
                wz_session_core::session_actions::InterestAsk::tokens(history, true),
                /*keyexpr_mapping_id=*/ 0,
                Some(&keyexpr_string),
                || {
                    wz_session_core::interest_build::build_interest_asked(
                        interest_id,
                        wz_session_core::session_actions::InterestAsk::tokens(history, true),
                        self.actions().interest_form(),
                        /*keyexpr_mapping_id=*/ 0,
                        Some(&keyexpr_string),
                    )
                    .map_err(SendWireError::Codec)
                    .and_then(|interest| {
                        self.send_network_message(
                            wz_session_core::network_message::NetworkMessage::Interest(interest),
                            /*reliable=*/ true,
                            /*express=*/ false,
                        )
                    })
                },
            );
            if let Err(e) = emit {
                cell.kill();
                R::with_mutex_mut(&self.observer, |observer| {
                    observer.with_app(|app| app.liveliness_subscribers.unregister(interest_id));
                });
                return Err(e.into());
            }
            Ok(LivelinessSubscriber {
                session: self.clone(),
                interest_id,
                keyexpr: keyexpr_string,
                options,
                cell,
                // R311lo — armed: Drop/undeclare teardown frees this handle.
                armed: true,
            })
        }
        #[cfg(not(feature = "liveliness-subscriber"))]
        {
            let _ = (keyexpr, options, callback);
            Err(LivelinessSubscriberAliasError::FeatureDisabled)
        }
    }

    /// R282 — aliased-keyexpr counterpart of
    /// [`Self::declare_liveliness_subscriber`]. Resolves `mapping_id` +
    /// `inline_suffix` to the literal form *at declare time* via the
    /// outbound mapping table and registers the slot against the
    /// resolved literal; the outbound `Interest` frame carries the
    /// alias form (`mapping_id` + optional `inline_suffix`) on the
    /// wire so the peer's `_z_n_interest_decode` can pick the
    /// bandwidth-efficient form natively — same rationale as
    /// [`Self::declare_token_aliased`].
    ///
    /// ## One-shot resolution
    ///
    /// Resolution runs once at declare time. A subsequent
    /// [`SessionLinkActions::send_undeclare_kexpr`] retracting
    /// `mapping_id` does NOT affect this handle's bookkeeping:
    ///
    /// - the local slot already captured the resolved literal pattern
    ///   so callback dispatch (which matches inbound `Decl*Token`
    ///   resolved keyexprs against the slot's stored pattern) keeps
    ///   firing;
    /// - the wire frame already left the session, so the peer's
    ///   `remote-interests` table already holds the resolved
    ///   subscription.
    ///
    /// Same contract as [`Self::declare_subscriber_aliased`] /
    /// [`Self::declare_queryable_aliased`] /
    /// [`Self::declare_token_aliased`] on their respective sides.
    ///
    /// ## Registration ordering
    ///
    /// Slot register precedes wire emit, identical to
    /// [`Self::declare_liveliness_subscriber`] — the race against an
    /// inbound `DeclToken` arriving before our `Interest` is processed
    /// by the peer (or against a re-declared subscriber after a
    /// session-layer Reconnect, R267+ topology) needs the slot ready
    /// at callback-dispatch time.
    ///
    /// ## Errors
    ///
    /// - `Err(LivelinessSubscriberAliasError::UnknownMapping(id))`
    ///   (R282) when the mapping is absent at declare time. Mirror of
    ///   [`SubscribeAliasError`] / [`QueryableAliasError`] /
    ///   [`QueryAliasError`] / [`PublishAliasError`] /
    ///   [`LivelinessAliasError`] on the liveliness subscriber side.
    /// - `Err(LivelinessSubscriberAliasError::NotEstablished)` (R283)
    ///   when the session-FSM has not yet entered `Established`. A
    ///   pre-Established Interest is silently dropped by the peer (no
    ///   `remote-interests` table entry yet); rejecting at the API
    ///   boundary surfaces the bug to the caller. Poll
    ///   [`Self::is_established`] (or wire a session-layer
    ///   Established signal at the higher tier) before retrying.
    ///
    /// Variant ordering: `UnknownMapping` first (mapping resolution is
    /// FSM-state-independent and cheaper), then `NotEstablished`. A
    /// pre-Established call with an unknown mapping returns
    /// `UnknownMapping`, surfacing the bug-class error before the
    /// session-state-dependent retry loop. No slot register, no
    /// interest-id allocation, no wire emit on either early-return
    /// path.
    ///
    /// R311q — body cfg-gated under the `liveliness-subscriber`
    /// feature; the signature stays stable so the caller's `Result`
    /// branch on `LivelinessSubscriberAliasError::FeatureDisabled`
    /// handles the feature-OFF build uniformly (R311 signature-
    /// stability principle). FeatureDisabled is checked FIRST in the
    /// feature-OFF arm so the early-return preserves zero-side-effect
    /// semantics across all error variants.
    pub fn declare_liveliness_subscriber_aliased(
        &self,
        mapping_id: wz_session_core::wire_id::ExprId,
        inline_suffix: Option<&str>,
        options: LivelinessSubscriberOptions,
        callback: impl FnMut(LivelinessSample<'_>) + Send + 'static,
    ) -> Result<LivelinessSubscriber<R, T>, LivelinessSubscriberAliasError> {
        #[cfg(feature = "liveliness-subscriber")]
        {
            // Mapping check first — FSM-state-independent, surfaces a
            // bug-class error (caller forgot send_declare_keyexpr) before
            // the state-dependent retry loop. R282 + R283 ordering rule.
            let base = self
                .actions()
                .resolve_outbound_mapping(mapping_id)
                .ok_or(LivelinessSubscriberAliasError::UnknownMapping(mapping_id))?;
            // R283 Established gate. Done after mapping resolution so a
            // pre-Established call with a bad mapping surfaces the bad
            // mapping (the bug) rather than the transient state. No
            // interest-id is burned on the early-return path.
            if !self.actions().is_established() {
                return Err(LivelinessSubscriberAliasError::NotEstablished);
            }
            let resolved = match inline_suffix {
                None => base,
                Some(s) => {
                    let mut composed = base;
                    composed.push_str(s);
                    composed
                }
            };
            let interest_id = u64::from(
                self.actions()
                    .alloc_next_interest_id()
                    .ok_or(LivelinessSubscriberAliasError::IdsExhausted)?,
            );
            // R311y1 — CURRENT-state-replay request gate via the
            // effective_history SSOT (mirror of the literal path).
            let history = options.effective_history();
            // R311lg — deferred staging sink; same lock-free callback
            // contract as `declare_liveliness_subscriber`.
            let (cell, sink) = self.deferred_liveliness_sample_sink(callback);
            // Register first against the resolved literal so any racing
            // inbound dispatch (peer responding to an earlier
            // session-arming Interest, an out-of-order DeclToken that
            // arrives before our Interest is processed by the peer) finds
            // the slot ready and fires the callback. Same ordering rule
            // as `declare_liveliness_subscriber`.
            //
            // R311dh — observer access via R::with_mutex_mut closure form. A
            // refusal registers nothing and emits nothing, as the literal
            // path's does.
            R::with_mutex_mut(&self.observer, |observer| {
                observer.with_parts(|app, face| {
                    app.liveliness_subscribers.register(
                        face.remote.tokens(),
                        interest_id,
                        &resolved,
                        history,
                        sink,
                    )
                })
            })
            .map_err(LivelinessSubscriberAliasError::Refused)?;
            // Wire emit carries the alias form so the peer pays the
            // mapping_id + optional inline_suffix cost rather than the
            // full literal each time — bandwidth parity with
            // `declare_token_aliased`'s aliased wire emit.
            // R311ll (Finding B) — same wire-emit rollback as the literal
            // `declare_liveliness_subscriber`: a failed alias-form Interest
            // leaves no peer subscription, so the keyexpr-matched slot must
            // not survive as an orphan. Kill the cell (suppress a sample
            // staged in the register->send window), drop the slot, surface
            // the error; no Interest(Final) retract (nothing was declared).
            // R311mx (B5b-2b-4) — aliased liveliness subscriber Interest onto
            // the send seam; same shape as `declare_liveliness_subscriber`,
            // routed by (mapping_id, inline_suffix) instead of (0, literal). The
            // wire frame carries the alias form; the slot register + rollback +
            // reconnect-replay cache stay session-level.
            // A4 — record for post-reconnect replay and send through the seam, as one step.
            let emit = self.actions().declare_interest_recorded(
                interest_id,
                wz_session_core::session_actions::InterestAsk::tokens(history, true),
                mapping_id,
                inline_suffix,
                || {
                    wz_session_core::interest_build::build_interest_asked(
                        interest_id,
                        wz_session_core::session_actions::InterestAsk::tokens(history, true),
                        self.actions().interest_form(),
                        mapping_id,
                        inline_suffix,
                    )
                    .map_err(SendWireError::Codec)
                    .and_then(|interest| {
                        self.send_network_message(
                            wz_session_core::network_message::NetworkMessage::Interest(interest),
                            /*reliable=*/ true,
                            /*express=*/ false,
                        )
                    })
                },
            );
            if let Err(e) = emit {
                cell.kill();
                R::with_mutex_mut(&self.observer, |observer| {
                    observer.with_app(|app| app.liveliness_subscribers.unregister(interest_id));
                });
                return Err(e.into());
            }
            Ok(LivelinessSubscriber {
                session: self.clone(),
                interest_id,
                keyexpr: resolved,
                options,
                cell,
                // R311lo — armed: Drop/undeclare teardown frees this handle.
                armed: true,
            })
        }
        #[cfg(not(feature = "liveliness-subscriber"))]
        {
            let _ = (mapping_id, inline_suffix, options, callback);
            Err(LivelinessSubscriberAliasError::FeatureDisabled)
        }
    }
    /// The row of liveliness subscriber `id` on the pattern `keyexpr`, registered in the
    /// application half this session reaches and asked of no link:
    /// [`Self::announce_liveliness_subscriber_row`] asks a link for it, on this session or on any
    /// other session over the same half. The id is the caller's, issued once by the node that owns
    /// the half; a token's news reaches the row by its key. With `history`, the row is replayed a
    /// `Put` of each key some face's peer holds a token on (the half's presence,
    /// `wz_session_core::slot_observer::TokenPresence`), once per key and with `token_id` `0`;
    /// the session's own tokens are its holder's to tell, as its policy says. `callback` runs
    /// outside the observer lock, from the session's deferred queue.
    ///
    /// The one refusal is the table's ([`LivelinessSubscriberAliasError::Refused`]); a build
    /// without `liveliness-subscriber` refuses with
    /// [`LivelinessSubscriberAliasError::FeatureDisabled`].
    pub fn register_liveliness_subscriber_row(
        &self,
        id: wz_session_core::wire_id::EntityId,
        keyexpr: impl Into<String>,
        options: LivelinessSubscriberOptions,
        callback: impl FnMut(LivelinessSample<'_>) + Send + 'static,
    ) -> Result<LivelinessSubscriberRow<R>, LivelinessSubscriberAliasError> {
        #[cfg(feature = "liveliness-subscriber")]
        {
            let keyexpr = keyexpr.into();
            let history = options.effective_history();
            let (cell, sink) = self.deferred_liveliness_sample_sink(callback);
            R::with_mutex_mut(&self.observer, |observer| {
                observer.with_app(|app| -> Result<(), RegisterError> {
                    let registered = app.liveliness_subscribers.register_unreplayed_linked(
                        u64::from(id),
                        &keyexpr,
                        history,
                        options.links(),
                        sink,
                    )?;
                    // The keys alive in the half, whichever face's peer holds each: one face's
                    // tokens are not the node's once the faces share the half.
                    if registered && history {
                        app.token_presence.replay_to(
                            &mut *app.liveliness_subscribers,
                            &mut (),
                            u64::from(id),
                        );
                    }
                    Ok(())
                })
            })
            .map_err(LivelinessSubscriberAliasError::Refused)?;
            Ok(LivelinessSubscriberRow::new(
                self.observer.clone(),
                id,
                keyexpr,
                options,
                cell,
            ))
        }
        #[cfg(not(feature = "liveliness-subscriber"))]
        {
            let _ = (id, keyexpr, options, callback);
            Err(LivelinessSubscriberAliasError::FeatureDisabled)
        }
    }

    /// Ask this session's link for the tokens `row` matches: an `Interest` under the row's id
    /// (the node issues it from the space its links take their interest ids from,
    /// `SessionLinkActions::share_node_ids`), naming the key as `(mapping_id, suffix)` (the
    /// row's pattern when `mapping_id` is `0`), recorded for the reconnect replay and sent as one step, as
    /// [`Self::declare_liveliness_subscriber`] asks. An aliased form is refused before anything
    /// is sent when the mapping is unknown (`UnknownMapping`) or the session is not established
    /// (`NotEstablished`), as [`Self::declare_liveliness_subscriber_aliased`] refuses; a refused
    /// send leaves the row as it was. A build without `liveliness-subscriber` refuses with
    /// [`LivelinessSubscriberAliasError::FeatureDisabled`].
    pub fn announce_liveliness_subscriber_row(
        &self,
        row: &LivelinessSubscriberRow<R>,
        mapping_id: wz_session_core::wire_id::ExprId,
        suffix: Option<&str>,
    ) -> Result<LivelinessSubscriberAnnouncement<R, T>, LivelinessSubscriberAliasError> {
        #[cfg(feature = "liveliness-subscriber")]
        {
            let suffix = if mapping_id == 0 {
                Some(row.keyexpr())
            } else {
                if self
                    .actions()
                    .resolve_outbound_mapping(mapping_id)
                    .is_none()
                {
                    return Err(LivelinessSubscriberAliasError::UnknownMapping(mapping_id));
                }
                if !self.actions().is_established() {
                    return Err(LivelinessSubscriberAliasError::NotEstablished);
                }
                suffix
            };
            // The row's id, which the node issued from the space this link's own interest ids
            // come from: a link's `DeclFinal` then names the row, whose `history_complete` it
            // marks, and the same id is asked on every link.
            let interest_id = u64::from(row.id());
            let history = row.options().effective_history();
            self.actions()
                .declare_interest_recorded(
                    interest_id,
                    wz_session_core::session_actions::InterestAsk::tokens(history, true),
                    mapping_id,
                    suffix,
                    || {
                        wz_session_core::interest_build::build_interest_asked(
                            interest_id,
                            wz_session_core::session_actions::InterestAsk::tokens(history, true),
                            self.actions().interest_form(),
                            mapping_id,
                            suffix,
                        )
                        .map_err(SendWireError::Codec)
                        .and_then(|interest| {
                            self.send_network_message(
                                wz_session_core::network_message::NetworkMessage::Interest(
                                    interest,
                                ),
                                /*reliable=*/ true,
                                /*express=*/ false,
                            )
                        })
                    },
                )
                .map_err(LivelinessSubscriberAliasError::from)?;
            Ok(LivelinessSubscriberAnnouncement::new(
                self.downgrade(),
                interest_id,
            ))
        }
        #[cfg(not(feature = "liveliness-subscriber"))]
        {
            let _ = (row, mapping_id, suffix);
            Err(LivelinessSubscriberAliasError::FeatureDisabled)
        }
    }

    /// R311y533 — the LIVELINESS-GET twin of [`Self::sweep_expired_queries`].
    ///
    /// `Session::liveliness_get` arms every snapshot with a deadline
    /// (`timeout_ms == 0` resolves to `DEFAULT_QUERY_TIMEOUT_MS`, mirroring
    /// pico's `api/liveliness.c:131-133`), and its own doc says the host sweeps
    /// it. Until this method existed the only host that did was `wz-ap-demo`'s
    /// `sweep_task`, reaching INTO the observer to do it by hand — so every
    /// other host, the C ABI included, armed a deadline nothing enforced. The
    /// measured consequence: upstream's `z_get_liveliness.c` on wz blocked in
    /// `z_recv` indefinitely whenever the peer's snapshot never terminated,
    /// because the C reply closure's `drop` — which is what closes the channel —
    /// only runs when the pending entry's sink is dropped.
    ///
    /// The prune drain runs in the SAME lock window as the sweep, which is the
    /// registry's airtight-capacity contract (every staging site drains where it
    /// stages); the deferred `on_timeout` / `on_final` fires are drained after
    /// the lock is released, which is the standing drain-after-dispatch pairing.
    /// Both halves are the `sweep_task` body, moved to where every host can
    /// reach them rather than reproduced per host.
    ///
    /// Idempotent and cheap when nothing is expired. Returns entries swept.
    #[cfg(feature = "liveliness-get")]
    pub fn sweep_expired_liveliness_gets(&self) -> usize {
        self.sweep_expired_liveliness_gets_at(self.clock.now_monotonic_ms())
    }

    /// [`Self::sweep_expired_liveliness_gets`] as of `now_ms` on this Session's monotonic
    /// scale, which is what a test reads a deadline's end at, on no wall clock.
    #[cfg(feature = "liveliness-get")]
    fn sweep_expired_liveliness_gets_at(&self, now_ms: u64) -> usize {
        let swept = self.sweep_expired_liveliness_gets_staged_at(now_ms);
        self.drain_deferred_fires();
        swept
    }

    /// [`Self::sweep_expired_liveliness_gets`] without the drain; see
    /// [`Self::sweep_expired_queries_staged`]. The prune of the finalized
    /// interests still runs in the sweep's own lock window.
    #[cfg(feature = "liveliness-get")]
    pub fn sweep_expired_liveliness_gets_staged(&self) -> usize {
        self.sweep_expired_liveliness_gets_staged_at(self.clock.now_monotonic_ms())
    }

    /// [`Self::sweep_expired_liveliness_gets_staged`] as of `now_ms`.
    #[cfg(feature = "liveliness-get")]
    fn sweep_expired_liveliness_gets_staged_at(&self, now_ms: u64) -> usize {
        let actions = self.actions();
        R::with_mutex_mut(&self.observer, |observer| {
            let swept = observer.face().liveliness_gets.sweep_timed_out(now_ms);
            for interest_id in observer.face().liveliness_gets.take_finalized() {
                wz_session_core::response_sink::LivelinessGetPrune::prune_liveliness_get_interest(
                    &actions,
                    interest_id,
                );
            }
            swept
        })
    }

    /// R311y533 — when the earliest pending liveliness snapshot is due, or
    /// `None` when none carries a deadline.
    ///
    /// The wake-arm companion to [`Self::sweep_expired_liveliness_gets`], and
    /// the exact mirror of [`Self::next_reply_deadline_ms`]. A driver folds both
    /// into its deadline `min`, so a snapshot expires on its own deadline rather
    /// than on whatever unrelated cadence the driver's other wakes impose —
    /// which for a silent face is no cadence at all.
    #[cfg(feature = "liveliness-get")]
    pub fn next_liveliness_get_deadline_ms(&self) -> Option<u64> {
        R::with_mutex_mut(&self.observer, |observer| {
            observer.face().liveliness_gets.next_deadline_ms()
        })
    }

    /// liveliness-get — one-shot snapshot of the peer's currently-alive
    /// liveliness tokens matching `keyexpr`. Emits a single CURRENT
    /// liveliness `Interest` (C=1, F=0); the peer replies with one
    /// `on_reply` invocation per matching live token (the reply's
    /// keyexpr is the token's keyexpr; a liveliness reply carries no
    /// payload), terminated by exactly one `on_final`. Mirrors
    /// zenoh-pico's `z_liveliness_get`
    /// (`vendor/zenoh-pico/src/api/liveliness.c:119`).
    ///
    /// Wire = the declaration plane, NOT the query (Request/Response)
    /// plane: the request is an `Interest`, the replies are
    /// `Declare(DeclToken)` records, the terminator a
    /// `Declare(DeclFinal)` — all `interest_id`-correlated. The
    /// application *surface* is reply-shaped (the same `on_reply` +
    /// `on_final` seam as [`Self::query`]), matching zenoh's reply-stream
    /// get API, but there is no `Request(Query)` on the wire and no
    /// dependency on the query plane.
    ///
    /// R311y326 — `options.timeout_ms == 0` selects the platform default
    /// (`LivelinessGetOptions::effective_timeout_ms` resolves it to
    /// `DEFAULT_QUERY_TIMEOUT_MS`), so EVERY snapshot get arms a deadline the
    /// host sweeps via `LivelinessGetRegistry::sweep_timed_out` (the wz-ap-demo
    /// sweep ticker drives it alongside the reply registry; F3), terminating the
    /// get if the peer never terminates the snapshot so the pending slot cannot
    /// leak. This doc previously said `0` registered "no deadline ... stays
    /// pending until the peer's `DeclFinal`" — that was the liveliness twin of
    /// the R311y325 §LEG A never-expire defect; pico's `z_liveliness_get`
    /// likewise rewrites `0` to the default before issuing
    /// (`api/liveliness.c:132-133`). R311y323 — the sweep delivers a synthetic
    /// `Err("Timeout")` reply BEFORE that final, so a caller can tell an
    /// expired snapshot from one the peer really closed. Because a get is one-shot (unlike a
    /// re-fireable subscription) this surface enforces the
    /// [`Self::is_established`] gate — an Interest emitted mid-handshake
    /// is silently discarded by the peer and the snapshot would hang
    /// until timeout — returning [`LivelinessGetError::NotEstablished`]
    /// rather than best-effort emitting (the asymmetry with the literal
    /// `declare_liveliness_subscriber` is deliberate: a lost subscription
    /// Interest can be re-declared, a lost one-shot get cannot).
    ///
    /// R2674 — the CHANNEL form of the snapshot get: take replies through a
    /// receiver instead of a callback. zenoh's handler form
    /// (`zenoh/src/api/builders/liveliness.rs` @ `pub fn with<Handler>`) sits
    /// beside its callback form on the same builder; this is that pair's other
    /// half, and the reply-plane twin of
    /// [`Self::declare_liveliness_subscriber_with_channel`].
    ///
    /// A THIN ADAPTER over the callback get, not a second get — the same
    /// reason R2369 gives on the subscriber side: the establishment gate, the
    /// interest-id alloc, the deadline arming and the rollback are behaviour a
    /// second body would have to keep in lock-step by hand.
    ///
    /// THE CHANNEL CLOSES WHEN THE SNAPSHOT ENDS, and it needs no `on_final`
    /// handling to do it. The registry removes the pending entry when the
    /// terminating `Declare(DeclFinal)` arrives (and when the deadline sweep
    /// reaps it), which drops both callbacks and with them the only sender, so
    /// the receiver observes end-of-stream. That is upstream's handler
    /// semantics — the channel ends with the query — reached without a shared
    /// cell between the two closures, which matters because the R311lf
    /// invariant keeps this path lock-free.
    ///
    /// The item is [`InboundReply`], the owned retention form of the borrowed
    /// `&ReplyRef<'_>` the callback sees, materialised through
    /// `InboundReply::from_record`. That projection is LOSSLESS across the whole
    /// record — payload, attachment, encoding, `source_info`
    /// and `timestamp` — so a receiver is not handed a narrower reply than a
    /// callback would have seen. The `Err` arm carries no attachment, stamp or
    /// source because its wire form has no slot for them, not because this
    /// copy drops them.
    ///
    /// UNBOUNDED, for the reason the subscriber form states: a bounded channel
    /// would have to decide what happens when it fills, and both answers are
    /// wrong here — blocking stalls the drive loop that fires the deferred
    /// cell, and dropping loses a reply the caller can never ask for again,
    /// since a get is one-shot.
    ///
    /// Dropping the receiver does not cancel the get; the snapshot runs to its
    /// final or its deadline exactly as the callback form does, and the sends
    /// are discarded.
    /// R2674 — AND IT REAPS ITSELF. zenoh spawns a task per query to close it
    /// on timeout — `zenoh/src/api/session.rs` @
    /// `Timeout on query {}!`
    /// — where wz's sweep existed but had no library-level caller,
    /// so a snapshot expired only if the application happened to drive one —
    /// the demo's ticker or the C ABI. This form spawns the missing caller, so
    /// an AP consumer gets upstream's behaviour without driving anything.
    ///
    /// ⚠ THE BOUNDS SIT ON THIS METHOD, NOT ON THE IMPL BLOCK, which is
    /// R311y503's rule from `add_storage`: only the path that actually spawns
    /// pays for `Send + 'static`, so the generic `liveliness_get` and every
    /// no_std-shaped caller keep their signatures. That asymmetry is the
    /// profile's shape rather than a gap — a driver-run profile has no executor
    /// to spawn into, and `sweep_expired_liveliness_gets` remains its seam.
    ///
    /// The task sleeps the get's effective timeout and then sweeps once. It is
    /// detached because its lifetime is bounded by that sleep, and the sweep is
    /// idempotent: a snapshot that already finalised leaves nothing to reap.
    /// ⚠ FEATURE-GATED AT THE SIGNATURE, unlike the callback
    /// [`Self::liveliness_get`], which keeps a stable signature and answers
    /// [`LivelinessGetError::FeatureDisabled`] when the feature is off (R311g1).
    /// That option is not open here: this signature NAMES `InboundReply`, whose
    /// module is gated, so there is no feature-off spelling of it to keep
    /// stable. The gate is the same one `sweep_expired_liveliness_gets` carries
    /// for the same reason.
    #[cfg(feature = "liveliness-get")]
    pub fn liveliness_get_with_channel(
        &self,
        keyexpr: impl Into<String>,
        options: LivelinessGetOptions,
    ) -> Result<(u64, tokio::sync::mpsc::UnboundedReceiver<InboundReply>), LivelinessGetError>
    where
        R: 'static,
        T: Send + Sync,
        Session<R, T, Unicast>: Clone + Send + 'static,
    {
        // Fail fast & clear if off-runtime, BEFORE the get registers: the
        // reaper below is a `tokio::spawn` that PANICS without a runtime, and
        // checking after the register would leave a pending snapshot behind
        // whose timeout nothing would ever reap. `group.rs`'s watchdog takes
        // the same order for the same reason.
        tokio::runtime::Handle::try_current().map_err(|_| LivelinessGetError::NoRuntime)?;
        let timeout_ms = u64::from(options.effective_timeout_ms());
        let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
        let rid = self.liveliness_get(
            keyexpr,
            options,
            move |view: &wz_session_core::reply_sink::ReplyRef<'_>| {
                // A closed receiver is not an error here; see the doc above.
                let _ = tx.send(InboundReply::from_record(view));
            },
            // The final needs no body: the entry's removal is what closes the
            // channel, and taking the sender here would race the last replies.
            |_rid| {},
        )?;
        // Spawned only after the get REGISTERED: a task armed before the
        // register would sweep a pending set this call never joined, and a
        // failed register returns above with no task to leak.
        self.spawn_liveliness_get_reaper(timeout_ms);
        Ok((rid, rx))
    }

    /// R2674 — spawn the timeout reaper for a pending snapshot: upstream's
    /// per-query task — `zenoh/src/api/session.rs` @
    /// `Timeout on query {}!`
    /// — in the shape wz's sweep already has.
    ///
    /// ⭐ A METHOD OF ITS OWN, not a step folded into one get form, because
    /// upstream reaps for BOTH its callback and its handler form and wz cannot
    /// make it automatic on the generic [`Session::liveliness_get`]: the spawn
    /// needs `Send + 'static`, and putting those on the generic method would
    /// break every driver-run caller. So the capability is exposed once and the
    /// channel form calls it for you; a callback-form caller on an AP session
    /// calls it explicitly, and a driver-run profile keeps reaping through
    /// [`Session::sweep_expired_liveliness_gets`] as it always has.
    ///
    /// The sweep it calls is the one that already matches upstream's "send
    /// error and close": an expired snapshot delivers a synthetic `Err` and
    /// then its final (R311y323). `timeout_ms` is the get's
    /// `effective_timeout_ms`; the task sleeps it once and exits, and the sweep
    /// is idempotent, so a snapshot that finalised first leaves nothing to reap.
    ///
    /// ⚠ PANICS off-runtime, like any spawn. The channel form checks
    /// `Handle::try_current()` before registering and refuses with
    /// [`LivelinessGetError::NoRuntime`]; a direct caller is already inside the
    /// runtime it is spawning into.
    ///
    /// THE SUBSYSTEM IS `Net`, AND UPSTREAM CHOSE IT: zenoh spawns this exact
    /// task with `ZRuntime::Net` (`zenoh/src/api/session.rs` @
    /// `.spawn_with_rt(zenoh_runtime::ZRuntime::Net, {`), so the reaper draws
    /// against the same ceiling there. Naming it at all is what makes
    /// `WZ_RUNTIME` able to pace a running node -- an unnamed production spawn
    /// lands on whichever runtime is ambient, which is the defect
    /// the gate `subsystem_spawn_gate` exists to stop coming back.
    #[cfg(feature = "liveliness-get")]
    pub fn spawn_liveliness_get_reaper(&self, timeout_ms: u64) -> tokio::task::JoinHandle<()>
    where
        R: 'static,
        T: Send + Sync,
        Session<R, T, Unicast>: Clone + Send + 'static,
    {
        let reaper = self.clone();
        crate::runtime_pool::WzRuntime::Net.spawn(async move {
            // On the session's clock, which the snapshot's deadline is of.
            reaper.clock.sleep(timeout_ms).await;
            reaper.sweep_expired_liveliness_gets();
        })
    }

    /// R311g1 — signature-stability: body cfg, signature stable. Returns
    /// [`LivelinessGetError::FeatureDisabled`] when `liveliness-get` is
    /// off (both the wire-emit and observer-dispatch paths are elided).
    pub fn liveliness_get(
        &self,
        keyexpr: impl Into<String>,
        options: LivelinessGetOptions,
        on_reply: impl FnMut(&ReplyRef<'_>) + Send + 'static,
        on_final: impl FnMut(wz_session_core::wire_id::RequestId) + Send + 'static,
    ) -> Result<u64, LivelinessGetError> {
        self.liveliness_get_on_wire(None, keyexpr.into(), options, on_reply, on_final)
    }

    /// [`Self::liveliness_get`] whose Interest names the key by the declaration `mapping_id`
    /// this session sent the peer, and `inline_suffix` after it, as zenoh-pico's liveliness get
    /// names a declared key (`vendor/zenoh-pico/src/net/liveliness.c` @
    /// `_z_wireexpr_t wireexpr = _z_declared_keyexpr_alias_to_wire(keyexpr, zn);`).
    /// `keyexpr` is the literal the pair names, which the tokens the snapshot hands on are
    /// read against; the caller states it, as [`Self::query_aliased`]'s does.
    pub fn liveliness_get_aliased(
        &self,
        mapping_id: wz_session_core::wire_id::ExprId,
        inline_suffix: Option<&str>,
        keyexpr: impl Into<String>,
        options: LivelinessGetOptions,
        on_reply: impl FnMut(&ReplyRef<'_>) + Send + 'static,
        on_final: impl FnMut(wz_session_core::wire_id::RequestId) + Send + 'static,
    ) -> Result<u64, LivelinessGetError> {
        self.liveliness_get_on_wire(
            Some((mapping_id, inline_suffix)),
            keyexpr.into(),
            options,
            on_reply,
            on_final,
        )
    }

    /// The one issue of a liveliness get: its Interest names `keyexpr` whole, or by `aliased`,
    /// a declaration of this session's and the suffix after it.
    fn liveliness_get_on_wire(
        &self,
        aliased: Option<(wz_session_core::wire_id::ExprId, Option<&str>)>,
        keyexpr_string: String,
        options: LivelinessGetOptions,
        on_reply: impl FnMut(&ReplyRef<'_>) + Send + 'static,
        on_final: impl FnMut(wz_session_core::wire_id::RequestId) + Send + 'static,
    ) -> Result<u64, LivelinessGetError> {
        #[cfg(feature = "liveliness-get")]
        {
            // R311nf — `liveliness_get` lives on `impl Session<R, T, Unicast>`,
            // so `actions()` is the infallible unicast bundle borrow and the
            // establishment gate is the sole precondition. The R311ne
            // transport-first reject ordering (which front-ran a multicast
            // `RequiresUnicast` projection ahead of the misleading
            // NotEstablished gate) is retired: a multicast session is a
            // distinct type with no `liveliness_get` method, so the transport
            // mismatch is a compile error, not a runtime reject to order.
            let actions = self.actions();
            if !actions.is_established() {
                return Err(LivelinessGetError::NotEstablished);
            }
            let interest_id = u64::from(
                actions
                    .alloc_next_interest_id()
                    .ok_or(LivelinessGetError::IdsExhausted)?,
            );
            // R262 — absolute monotonic-ms deadline (same epoch contract
            // as `Session::query`: the application threads one `Arc<T>`
            // clock through both `Session::new` and
            // `drive_session_until_terminal`).
            //
            // R311y326 — read through `effective_timeout_ms`, not the raw
            // `options.timeout_ms`. The raw read treated `0` as never-expire;
            // the accessor resolves it to `DEFAULT_QUERY_TIMEOUT_MS`, mirroring
            // pico's `z_liveliness_get` (0 -> default before issuing) and
            // zenoh's `queries_default_timeout()`. A default snapshot get now
            // always arms a deadline, so it cannot hang on a silent peer — the
            // liveliness twin of the R311y325 §LEG A client-default fix. This is
            // `liveliness-get`'s own leg (§LEG B), so it uses that atom's
            // accessor, not `QueryOptions`'.
            let deadline_ms =
                Some(self.clock.now_monotonic_ms() + options.effective_timeout_ms() as u64);
            // Register the pending get first, emit the Interest second —
            // the order matters against a peer reply whose Interest
            // reached it before we recorded the pending entry (same race
            // reasoning as `declare_liveliness_subscriber`).
            // R311lk — install a DEFERRED reply sink (the same staging
            // seam z_get uses since R311lg) rather than the raw user
            // closures: `on_reply` / `on_final` then run at the
            // post-dispatch drain OUTSIDE the observer lock, not inside
            // `LivelinessGetRegistry::dispatch_*` / `sweep_timed_out`
            // under it, so a get callback may re-enter any
            // observer-locking session API (e.g. issue another get).
            // Both fire paths already drain `fires` after releasing the
            // lock: the inbound DeclToken/DeclFinal dispatch via
            // `dispatch_iteration_event{_with}`, the timeout sweep via
            // the host sweep task's trailing `drain_deferred_fires`. The
            // sink is built before the lock (a pure construction over the
            // cloned `fires` handle; it never touches the observer).
            // The tokens the snapshot hands on: every one where the session reads reply keys as
            // zenoh does, only those under the asked key where it reads them as zenoh-pico does.
            let gate = (self.reply_keys.snapshot_accepts()
                == wz_session_core::reply_acceptance::ReplyKeyExpr::MatchingQuery)
                .then(|| keyexpr_string.clone());
            let mut on_reply = on_reply;
            let on_reply = move |reply: &ReplyRef<'_>| {
                if wz_session_core::reply_acceptance::admits_reply(gate.as_deref(), reply) {
                    on_reply(reply);
                }
            };
            let sink = self.deferred_reply_sink(on_reply, on_final, options.deadline_told);
            // A get the registry refuses is registered nowhere and its Interest is not emitted.
            R::with_mutex_mut(&self.observer, |observer| {
                observer
                    .face()
                    .liveliness_gets
                    .register(interest_id, deadline_ms, sink)
            })
            .map_err(LivelinessGetError::Refused)?;
            // R311ll (Finding B) — roll the pending get back if the wire
            // emit fails. Unlike the keyexpr-matched subscriber slot, a
            // get correlates by FRESH interest_id, so no solicited reply
            // can exist before this Interest is sent: nothing could have
            // staged in the register->send window, and `unregister` alone
            // is a complete rollback (it drops the entry, and with it the
            // deferred sink's cell). Without this the orphaned entry leaks
            // — or, with a deadline, fires a spurious sweep on_final for a
            // get the caller got no success from.
            // R311mx (B5b-2b-4) — build the one-shot CURRENT liveliness get
            // Interest and route the emit through the
            // [`Self::send_network_message`] send seam instead of
            // `self.actions().send_interest_liveliness_get`. The interest-id
            // alloc + pending-get register (above) + the unregister-only
            // rollback (below) + the reconnect-replay cache stay session-level;
            // the seam emits the wire Interest only.
            // A4 — record for post-reconnect replay and send through the seam, as one step (reuses
            // the `actions` bound above).
            let (mapping_id, suffix) = aliased.unwrap_or((0, Some(keyexpr_string.as_str())));
            let emit = actions.declare_interest_recorded(
                interest_id,
                wz_session_core::session_actions::InterestAsk::tokens(true, false),
                mapping_id,
                suffix,
                || {
                    wz_session_core::interest_build::build_interest_liveliness_get(
                        interest_id,
                        mapping_id,
                        suffix,
                    )
                    .map_err(SendWireError::Codec)
                    .and_then(|interest| {
                        self.send_network_message(
                            wz_session_core::network_message::NetworkMessage::Interest(interest),
                            /*reliable=*/ true,
                            /*express=*/ false,
                        )
                    })
                },
            );
            if let Err(e) = emit {
                R::with_mutex_mut(&self.observer, |observer| {
                    observer.face().liveliness_gets.unregister(interest_id);
                });
                return Err(e.into());
            }
            // R311y575 — the interest id is RETURNED rather than kept internal,
            // so a caller can later [`Self::cancel_pending_liveliness_get`] it.
            // The sibling [`Self::query`] already returns its `ReplyHandle` for
            // exactly this purpose, and this plane's own `on_final` already
            // hands the interest id to the caller as a bare `u64`, so no new
            // currency is introduced. Without it the C ABI's cancellation token
            // could stop a `z_get` and not a `z_liveliness_get`, which would be a
            // divergence invented by an accessor rather than by a decision.
            Ok(interest_id)
        }
        #[cfg(not(feature = "liveliness-get"))]
        {
            let _ = (aliased, keyexpr_string, options, on_reply, on_final);
            Err(LivelinessGetError::FeatureDisabled)
        }
    }
}

#[cfg(test)]
mod tests;

#[cfg(all(
    test,
    feature = "session-extshm",
    feature = "query-get",
    feature = "query-value",
    feature = "declare-keyexpr"
))]
mod shm_query_value_tests;

#[cfg(all(
    test,
    feature = "session-extshm",
    feature = "query-get",
    feature = "query-queryable",
    feature = "codec-response-final"
))]
mod shm_reply_tests;

#[cfg(all(test, feature = "transport-unicast", feature = "codec-push"))]
mod probe_tests;

#[cfg(all(test, feature = "transport-unicast", feature = "codec-push"))]
mod reserve_tests;

#[cfg(all(test, feature = "transport-multicast", feature = "codec-push"))]
mod group_reserve_tests;
