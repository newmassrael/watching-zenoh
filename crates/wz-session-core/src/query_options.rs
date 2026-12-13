// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What one query asks for, independent of the runtime that sends it: `QueryOptions`, the
//! platform default timeout (`DEFAULT_QUERY_TIMEOUT_MS`) and the consolidation a requester
//! puts on the wire and installs at its sink (`wire_consolidation`, `resolved_consolidation`).
//!
//! Moved down from `wz-runtime-tokio` (`session::querier` and `query`, which re-export it), so
//! a session on any runtime reads one set of rules: the C ABI's cooperative engine asks its
//! queries with the same options, deadlines, consolidation and wire metadata as the tokio
//! engine. The three request slots a build may not honour (`query-target`, `query-timeout`,
//! `query-consolidation`) and asking at all (`query-get`) are this crate's features now; the
//! runtime's same-named features forward to them, so every gate below means what it meant
//! there.

use alloc::borrow::Cow;
use alloc::vec::Vec;

use crate::link_restriction::LinkRestriction;
use crate::locality::Locality;
#[cfg(feature = "query-get")]
use crate::metadata::QueryMetadata;
use crate::qos::{CongestionControl, Priority};
use crate::query_mode::{ConsolidationMode, QueryTarget};
#[cfg(feature = "query-get")]
use crate::query_parts::QueryAsk;
// The two consumers are `with_accept_replies` (`query-selector-parameters`) and
// `effective_accept_replies` (`query-get`); with neither composed the name is unused, which is
// the cfg-gated-import shape Layer C1cf exists to catch.
#[cfg(any(feature = "query-get", feature = "query-selector-parameters"))]
use crate::reply_acceptance::ReplyKeyExpr;
use crate::sample::{CarriedEncoding, EncodingHint, EncodingRef, QosLevel, SourceInfo};
use crate::session_zid::SessionZid;

/// R311y326 — the platform default per-query timeout, in milliseconds.
///
/// Mirrors zenoh-pico's `Z_GET_TIMEOUT_DEFAULT`
/// (`vendor/zenoh-pico/include/zenoh-pico/config.h.in:208`) and zenoh's
/// `queries_default_timeout` (`zenoh-config-1.5.0/src/defaults.rs:151`). Both
/// upstreams apply it at EVERY query-issuing surface and NEITHER offers a
/// never-expire client query: pico rewrites `timeout_ms == 0` to this value
/// before it builds the message (`z_get` `api/api.c:1762-1763`, `z_querier`
/// `:1830-1831`, `z_liveliness_get` `api/liveliness.c:132-133`), and zenoh
/// eagerly fills `GetBuilder::timeout: Duration` from config and then emits
/// `ext_timeout: Some(..)` unconditionally (`api/session.rs:2314`).
///
/// Deliberately NOT inside either `effective_timeout_ms` accessor: the z_get
/// accessor is `query-get`-gated and the liveliness leg composes WITHOUT
/// `query-get` (the `liveliness-get-only` subset), so a constant scoped to one
/// atom's gate would be absent on the other's lane. One constant, one resolution
/// site per atom — the same split zenoh has, where `queries_default_timeout()` is
/// a shared defaulting convenience consulted by three otherwise-independent
/// surfaces (R311y325 §LEG B).
///
/// NOT unified with the router relay's identical 10s
/// (`wz-runtime-tokio`'s `RouterForwarder::DEFAULT_QUERY_TIMEOUT`). zenoh keeps
/// ONE config key for both legs (`tables.rs` router-side, `conf` client-side), so
/// two constants for one concept IS a divergence — a NAMED residual, because
/// unifying them means deciding whether wz grows a client config plane.
///
/// Gated to the union of its two consumers — the z_get accessor
/// (`QueryOptions::effective_timeout_ms`, `query-timeout`) and the liveliness
/// accessor (`wz-runtime-tokio`'s `LivelinessGetOptions::effective_timeout_ms`,
/// `liveliness-get`). A `query-get`-only build (both atoms off) has no reader, so
/// an ungated const would be `-D dead-code`.
#[cfg(any(feature = "query-timeout", feature = "liveliness-get"))]
pub const DEFAULT_QUERY_TIMEOUT_MS: u32 = 10_000;

/// Round 2442 (open-debt item 675) — WHAT A REQUESTER PUTS ON THE WIRE for
/// consolidation, as a free function its callers share.
///
/// # Why this is public and not a method
///
/// R311y836/y837 built the resolution and put it behind
/// `QueryOptions::wire_consolidation`, which only a caller that HAS a
/// `QueryOptions` reaches. `wz-ap-demo`'s `--query` hand-builds a
/// `metadata::QueryMetadata` and calls
/// `send_request_query_with_meta` directly, so it rode the `Option::None`
/// default and transmitted no consolidation byte at all — measured, and named
/// as a residual on this atom since R311y837.
///
/// The fix is not for the demo to resolve the mode itself. Both upstreams keep
/// this rule in exactly one place (zenoh inside `get()`, pico inside
/// `_z_query_encode`'s caller), and a second copy in a demo is the shape this
/// workspace spends rounds removing. So the judgement lives HERE and
/// `QueryOptions` is one of its callers.
///
/// # The feature gate is INSIDE, deliberately
///
/// `query-consolidation` is the consolidation capability, and R311y317 settled
/// where its gate belongs: the last hop that knows. A caller that had to write
/// `#[cfg(feature = "query-consolidation")]` itself would be a second place the
/// OFF-arm decision is made — and `wz-ap-demo` cannot write it at all, because
/// the key is not in that crate's manifest. Callers pass their inputs and get
/// the honest answer for the build they are in.
///
/// `None` out means ELIDE the field, which both upstreams' decoders read as
/// `Auto`. On an OFF build that is the truthful statement: this binary
/// consolidates nothing, so it must not claim a mode it cannot honour.
pub fn wire_consolidation(
    requested: Option<ConsolidationMode>,
    parameters: Option<&[u8]>,
) -> Option<ConsolidationMode> {
    #[cfg(feature = "query-consolidation")]
    {
        Some(resolved_consolidation(requested, parameters))
    }
    #[cfg(not(feature = "query-consolidation"))]
    {
        let _ = (requested, parameters);
        None
    }
}

/// Round 2442 (open-debt item 675) — the same resolution, for the LOCAL sink.
///
/// The wire and the sink must be told the same thing or a query consolidates
/// one way and reports another, which is why they share this function rather
/// than each calling [`ConsolidationMode::resolve_auto`] with their own idea of
/// the inputs. zenoh does the same thing for the same reason: it resolves `Auto`
/// ONCE and feeds both.
///
/// Differs from [`wire_consolidation`] only in the OFF arm, and the difference
/// is not cosmetic: the wire ELIDES (no claim), while the sink must still be
/// handed a mode, and on a build with no consolidation capability that mode is
/// `None` — pass everything through.
pub fn resolved_consolidation(
    requested: Option<ConsolidationMode>,
    parameters: Option<&[u8]>,
) -> ConsolidationMode {
    #[cfg(feature = "query-consolidation")]
    {
        let params = parameters
            .and_then(|bytes| core::str::from_utf8(bytes).ok())
            .unwrap_or("");
        ConsolidationMode::resolve_auto(requested, params)
    }
    #[cfg(not(feature = "query-consolidation"))]
    {
        let _ = (requested, parameters);
        ConsolidationMode::None
    }
}

/// R239 — the options of one query. Mirrors zenoh-pico's `z_get_options_t`
/// (`vendor/zenoh-pico/include/zenoh-pico/api/types.h` 487-497, defaulted by
/// `z_get_options_default` `vendor/zenoh-pico/src/api/api.c:1723`).
///
/// The *load-bearing* knob is `allowed_destination`: it selects which branches
/// of a session's query actually run (wire, loopback, or both). R240 wired the
/// layered `RequestQueryBuilder` through `QueryOptions::query_metadata` ->
/// `build_request_query_with_meta`, so `target` / `consolidation` /
/// `attachment` / `parameters` / `source_info` / `timeout_ms` propagate on the
/// outbound Query. R311y250 extended that threading to `payload` / `encoding`:
/// they collapse into the [`QueryMetadata::value`](crate::metadata::QueryMetadata::value)
/// wire unit (`RequestQueryBuilder::query_value`, value ext 0x03; codec landed
/// R311y248), so a querier's attached value propagates on the outbound Query.
/// R311y252 closed the last gap: the loopback path's in-process
/// `QueryableRegistry::local_query` surfaces `parameters` / `attachment` /
/// `source_info` / `value` to a SessionLocal queryable identically to the wire
/// path — the runtime's `build_loopback_query` reuses the same
/// `build_request_query_with_meta` SSOT and lifts out its Query body, so both
/// origins carry the same ext chain. `consolidation` is applied at the
/// requester's sink, on both origins; `target` is applied to the loopback's
/// queryables as zenoh applies it (see the field).
///
/// `#[non_exhaustive]` so future rounds add fields without breaking callers.
/// Construct via [`QueryOptions::get`] (or `default`) plus optional `with_*`
/// setters — never struct-literal externally.
///
/// R311o — type-ungated per `feedback_signature_stability`. Struct + builders
/// are always defined regardless of the `query-get` family; the per-feature
/// setters (`with_target`, `with_consolidation`, `with_timeout_ms`) keep their
/// signature stable across builds via body cfg-gates that silently no-op when
/// the underlying feature is off (the field stays at its `None` / zero sentinel
/// which is the equivalent wire-elision shape).
#[derive(Debug, Clone, Default)]
#[non_exhaustive]
pub struct QueryOptionsOf<'a> {
    /// Query-side locality predicate. `Any` (default) routes both
    /// wire and loopback; `Remote` to wire only; `SessionLocal` to
    /// loopback only. Mirrors zenoh-pico's `opt.allowed_destination`
    /// in `z_get_with_parameters_substr`.
    pub allowed_destination: Locality,
    /// The links the query may go out on (policy `entity-link-restriction`). `Any` (the
    /// default, and upstream's behaviour) asks every link; a restricted set asks only the
    /// links of its slots. The loopback leg is not a link and is not restricted by it.
    pub links: LinkRestriction,
    /// How a face is read against [`Self::links`] (`entity-link-rules`): a querier's rule, which
    /// every get of it states. No rule by default, either name of a face admitting it.
    #[cfg(feature = "entity-link-rules")]
    pub link_rule: crate::link_restriction::LinkRule,
    /// The one node the query is addressed to (policy `targeted-query`), by the identity its
    /// link's handshake gave it. `None` (the default, and upstream's behaviour) asks every link;
    /// a node goes out on that node's link only, with no session-local leg, and a node with no
    /// link is not asked and the query is not widened ([`crate::peer_target`]). A zid by its type,
    /// as a publish's target is, so a query that names a node holds no heap for it.
    pub target_peer: Option<SessionZid>,
    /// How a query addressed to [`Self::target_peer`] is asked when no link reaches that node:
    /// [`crate::peer_target::NodeFallback::Nothing`] (the default) asks nobody. Read only with a
    /// node named.
    pub node_fallback: crate::peer_target::NodeFallback,
    /// The caller's report of what became of each send of the query, link by link
    /// ([`crate::link_report`]): `None` (the default, and upstream's behaviour) reports nothing.
    /// Lent for the call: options kept past it ([`Self::into_owned`]) keep none.
    #[cfg(feature = "link-report")]
    pub link_report: Option<&'a dyn crate::link_report::LinkReport>,
    /// Reply target hint propagated to the peer. `None` (default)
    /// elides the wire byte → zenoh-pico decodes
    /// `Z_QUERY_TARGET_DEFAULT` = `BEST_MATCHING`. `Some(target)`
    /// sets the Q_T flag and emits the target byte per [`QueryTarget`].
    ///
    /// R311y321 — the claim "Loopback ignores target (single-host
    /// fan-out has no selection axis)" is REFUTED, by direct read of
    /// zenoh 1.5.0 rather than by argument: `Session::handle_query`
    /// applies `(queryable.complete || target != AllComplete)`
    /// UNCONDITIONALLY — its `local` flag gates only the LOCALITY leg —
    /// and the SessionLocal call site passes the caller's real target,
    /// not a default. So the selection axis exists on a single host:
    /// `AllComplete` means "only queryables that declared themselves
    /// complete", which is a property of the queryable, not of the
    /// topology.
    ///
    /// R311y334 — that divergence is now CLOSED. The loopback applies the
    /// completeness filter: the runtime's query paths pass the target into
    /// `QueryableRegistry::local_query`, which runs zenoh's
    /// `(queryable.complete || target != AllComplete)` on the SessionLocal
    /// queryables. Critically, the loopback reads the GATED
    /// `Self::effective_target`, NOT this raw `pub` field: with `query-target`
    /// OFF the field is a bypassable pub write (R311y317), so reading it directly
    /// on the local path would re-arm the selection axis in a build that cannot
    /// emit a target. Never read `self.target` on a dispatch path; go through
    /// `effective_target()`.
    pub target: Option<QueryTarget>,
    /// Reply consolidation hint. `None` (default) elides → zenoh-pico
    /// decodes `Z_CONSOLIDATION_MODE_AUTO`. `Some(mode)` sets the Q_C
    /// flag and emits the consolidation byte per [`ConsolidationMode`].
    ///
    /// R311y321 — RETRACTED: "Loopback ignores consolidation
    /// (single-source replies have no duplicate to fold)". Both halves
    /// were wrong. The mode is APPLIED on receive (the `ConsolidatingSink`
    /// decorator wraps the pending's sink, which serves BOTH origins), and a
    /// single local queryable can perfectly well answer one keyexpr with
    /// several versions — that is what a `History::All` storage does, and it
    /// is the case consolidation exists for.
    pub consolidation: Option<ConsolidationMode>,
    /// Optional Query-body payload — the querier's attached VALUE (with the
    /// optional `encoding` below). `query_metadata` collapses the `payload`
    /// and `encoding` slots into the value unit routed through
    /// `build_request_query_with_meta`. Set via [`QueryOptions::with_payload`], or lent for
    /// the call via [`Self::with_payload_lent`].
    pub payload: Option<Cow<'a, [u8]>>,
    /// Optional encoding metadata for the Query body VALUE. Mirror of
    /// `z_get_options_t.encoding`; rides the value ext beside `payload`. An
    /// encoding-only value (no payload) is valid. Set via
    /// [`QueryOptions::with_encoding`], or lent via [`Self::with_encoding_ref`].
    pub encoding: Option<CarriedEncoding<'a>>,
    /// Optional Query-level attachment blob. Mirror of
    /// `z_get_options_t.attachment`. Propagated on the outbound Query
    /// since R240 (`build_request_query_with_meta` ->
    /// `RequestQueryBuilder::query_attachment`); an empty blob elides
    /// the ext. Owned, or lent for the call.
    pub attachment: Option<Cow<'a, [u8]>>,
    /// Optional Query selector parameters (the `_sn=START..&_max=N`
    /// URL-style selector after `?`). `None` (or empty) elides the `Q_P`
    /// flag + params slice on the outbound Query body. What an
    /// `ext-pubsub-advanced-subscriber` recovery / history GET carries so
    /// the advanced cache's `answer_from_ring` filters its ring. Mirror of
    /// zenoh's `z_get(keyexpr, parameters, ..)`. Owned, or lent for the call.
    pub parameters: Option<Cow<'a, [u8]>>,
    /// Optional Query-level source-info (querier identity: zid / eid /
    /// sn) stamped on the outbound Query body (ext 0x01 ZBUF). `None`
    /// elides the ext. Symmetric to
    /// [`PublishOptions::source_info`](crate::publish_options::PublishOptions::source_info),
    /// and foreign-proven on the QUERY carrier — R311y244
    /// (`wz_query_source_info_to_pico_zqueryable`, pico
    /// `z_query_source_info` decodes `eid: 77 sn: 88`).
    pub source_info: Option<SourceInfo>,
    /// Query timeout in milliseconds (`0` = default = use
    /// `Z_GET_TIMEOUT_DEFAULT`). Loopback is synchronous so the timeout never
    /// trips on the loopback branch.
    ///
    /// The runtime's expired-query sweep cancels the pending entry once the
    /// deadline passes, delivering a synthetic `Err("Timeout")` and THEN its
    /// final, and a relay hop honours the wire ext through
    /// `read_request_timeout_ms`. Do NOT read this field directly —
    /// `QueryOptions::effective_timeout_ms` is the gate; a raw read is what
    /// let a `query-timeout`-off build arm the deadline (R311y317).
    pub timeout_ms: u32,
    /// Request-level QoS — priority + congestion-control + express packed into
    /// the single `_z_n_qos_create` byte carried by the Request outer extension
    /// `_Z_MSG_EXT_ENC_ZINT | 0x01`. The query-side twin of
    /// [`PublishOptions::qos`](crate::publish_options::PublishOptions::qos), and
    /// the mirror of zenoh-c's `z_get_options_t.{priority, congestion_control,
    /// is_express}` / zenoh-pico's identically-named fields.
    ///
    /// `None` asks at the request default of the options' dialect
    /// ([`Self::effective_qos`]), which waits for room as upstream's does, so a
    /// default query carries the ext. A value equal to [`QosLevel::DEFAULT`],
    /// a stated `Drop`, is the one the wire leaves out: the suppression lives
    /// in `build_request_query_with_meta`. Set via [`Self::with_priority`] /
    /// [`Self::with_congestion_control`] / [`Self::with_express`], which merge
    /// per-field through [`QosLevel`]'s SSOT masks, or wholesale via
    /// [`Self::with_qos`].
    ///
    /// UNGATED, like the field it mirrors: there is no `query-qos` cargo atom
    /// because the Request outer QoS ext is part of the Request envelope every
    /// query build emits into, not a separately composable codec vertical.
    pub qos: Option<QosLevel>,
    /// The timestamp stack the query has for the session's own queryables, on the loopback leg: the
    /// interceptions of the node that asks, which the node that answers adds to. `None` (default)
    /// is a query that is not instrumented.
    #[cfg(feature = "pubsub-ts-stack")]
    pub ts_stack: Option<crate::ts_stack::TsStack>,
    /// The timestamp stack the query leaves with, as extension `0x7` of the Request, when it is not
    /// the one of the loopback leg: the node records one more interception on a message it routes
    /// out. `None` is the same stack as [`Self::ts_stack`].
    #[cfg(feature = "pubsub-ts-stack")]
    pub wire_ts_stack: Option<crate::ts_stack::TsStack>,
    /// What the node records on the timestamp stack of each reply as it arrives: see
    /// [`Self::with_reply_arrival`].
    #[cfg(feature = "pubsub-ts-stack")]
    reply_arrival: Option<crate::reply_sink::ReplyArrival>,
    /// Whether the callback sees the timestamp of the replies: see [`Self::with_expose_timestamp`].
    expose_timestamp: crate::timestamp_visibility::ExposeTimestamp,
    /// Whether the matching status of a querier made with these options counts a queryable of a
    /// peer only when its key includes the querier's: see [`Self::with_remote_inclusion`].
    remote_inclusion: bool,
    /// Whether the reply-keyexpr-any flag is sent after [`Self::parameters`], written where they
    /// are written so that lent parameters are not copied to append it
    /// (`with_parameters_lent_anyke`). The parameters the get sends are [`Self::sent_parameters`].
    anyke: bool,
    /// How the get tells its caller that its deadline passed before its answer did: see
    /// [`Self::with_deadline_told`].
    deadline_told: crate::reply_sink::DeadlineTold,
}

/// The options a holder keeps past the call they were made for: every slot its own
/// ([`QueryOptionsOf::into_owned`]).
pub type QueryOptions = QueryOptionsOf<'static>;

impl<'a> QueryOptionsOf<'a> {
    /// These options with every slot their own: what a holder that keeps them past the call they
    /// were made for keeps. Lent slots are copied; owned ones move.
    pub fn into_owned(self) -> QueryOptions {
        // An owned holder keeps the parameters as they are sent, the flag written into them.
        let parameters = self.sent_parameters().map(Cow::into_owned);
        let Self {
            allowed_destination,
            links,
            #[cfg(feature = "entity-link-rules")]
            link_rule,
            target_peer,
            node_fallback,
            #[cfg(feature = "link-report")]
                link_report: _,
            target,
            consolidation,
            payload,
            encoding,
            attachment,
            parameters: _,
            source_info,
            timeout_ms,
            qos,
            #[cfg(feature = "pubsub-ts-stack")]
            ts_stack,
            #[cfg(feature = "pubsub-ts-stack")]
            wire_ts_stack,
            #[cfg(feature = "pubsub-ts-stack")]
            reply_arrival,
            expose_timestamp,
            remote_inclusion,
            anyke: _,
            deadline_told,
        } = self;
        QueryOptionsOf {
            allowed_destination,
            links,
            #[cfg(feature = "entity-link-rules")]
            link_rule,
            target_peer,
            node_fallback,
            #[cfg(feature = "link-report")]
            link_report: None,
            target,
            consolidation,
            payload: payload.map(|payload| Cow::Owned(payload.into_owned())),
            encoding: encoding.map(CarriedEncoding::into_owned),
            attachment: attachment.map(|attachment| Cow::Owned(attachment.into_owned())),
            parameters: parameters.map(Cow::Owned),
            source_info,
            timeout_ms,
            qos,
            #[cfg(feature = "pubsub-ts-stack")]
            ts_stack,
            #[cfg(feature = "pubsub-ts-stack")]
            wire_ts_stack,
            #[cfg(feature = "pubsub-ts-stack")]
            reply_arrival,
            expose_timestamp,
            remote_inclusion,
            anyke: false,
            deadline_told,
        }
    }

    /// The parameters as the get sends them: those stated, followed by the reply-keyexpr-any flag
    /// when `with_parameters_lent_anyke` asked for it. Only a reader that needs the two in one
    /// piece copies them here (an owned holder, the session's own queryables); a link's get writes
    /// them one after the other (`query_parts`).
    pub fn sent_parameters(&self) -> Option<Cow<'_, [u8]>> {
        let stated = self.parameters.as_deref();
        if !self.anyke {
            return stated.map(Cow::Borrowed);
        }
        let stated = stated.unwrap_or_default();
        let suffix = crate::selector_params::anyke_suffix(stated);
        let mut sent = Vec::with_capacity(stated.len().saturating_add(suffix.len()));
        sent.extend_from_slice(stated);
        sent.extend_from_slice(suffix);
        Some(Cow::Owned(sent))
    }

    /// A copy of these options with every slot its own, for an engine that keeps them past the
    /// call: the lent slots copied, as [`Self::into_owned`] does.
    pub fn to_owned_options(&self) -> QueryOptions {
        self.clone().into_owned()
    }

    /// Default `Locality::Any` options — fans both wire and loopback
    /// branches. Mirror of zenoh-pico's `z_get_options_default`
    /// in semantic intent (everything cleared / unset).
    pub fn get() -> Self {
        Self::default()
    }

    /// Whether the replies this query is answered with show their timestamp to the callback. When
    /// they do not, each reply reads as one with no timestamp and is the same in every other way;
    /// the consolidation of the replies still orders them by the timestamp, which is hidden only
    /// from the callback that is handed the result.
    ///
    /// What a query that does not say gets is the `entity-timestamp-opt-in` policy of the session
    /// it is made on ([`Self::expose_timestamp_by`]): they show it when the policy is off, which is
    /// upstream's behaviour.
    pub fn with_expose_timestamp(mut self, expose: bool) -> Self {
        self.expose_timestamp = crate::timestamp_visibility::ExposeTimestamp::Chosen(expose);
        self
    }

    /// What the query says about the timestamp, or `None` when it leaves it to the session.
    pub fn expose_timestamp(&self) -> Option<bool> {
        self.expose_timestamp.chosen()
    }

    /// Whether the callback sees the timestamp of the replies, for a query made on a session
    /// whose snapshot is `policy`: the session resolves it when the query is made.
    pub fn expose_timestamp_by(&self, policy: &crate::policy::SessionPolicy) -> bool {
        self.expose_timestamp.resolve(policy)
    }

    /// Count a queryable a PEER declared toward the matching status of a querier made with these
    /// options only when its key includes the querier's, as zenoh's router tables count them,
    /// and not when it merely intersects it, as zenoh-pico does and as is the default. See
    /// [`QuerierCriterion::remote_includes`](crate::declare::queryable::QuerierCriterion::remote_includes).
    pub fn with_remote_inclusion(mut self, includes: bool) -> Self {
        self.remote_inclusion = includes;
        self
    }

    /// See [`Self::with_remote_inclusion`].
    pub fn remote_inclusion(&self) -> bool {
        self.remote_inclusion
    }

    /// Tell the caller that the get's deadline passed as `told` says: zenoh's timeout reply
    /// before the end (the default, upstream zenoh's and zenoh-c's behaviour), or the end alone, as
    /// zenoh-pico's get ends. The engine that asks the get keeps it in the get's row, and reads it
    /// where the deadline ends the get.
    pub fn with_deadline_told(mut self, told: crate::reply_sink::DeadlineTold) -> Self {
        self.deadline_told = told;
        self
    }

    /// See [`Self::with_deadline_told`].
    pub fn deadline_told(&self) -> crate::reply_sink::DeadlineTold {
        self.deadline_told
    }

    /// Pin the query-side locality predicate.
    pub fn with_allowed_destination(mut self, locality: Locality) -> Self {
        self.allowed_destination = locality;
        self
    }

    /// Limit the query to the links of `links`.
    pub fn with_links(mut self, links: LinkRestriction) -> Self {
        self.links = links;
        self
    }

    /// Read [`Self::links`] by `rule` (`entity-link-rules`).
    #[cfg(feature = "entity-link-rules")]
    pub fn with_link_rule(mut self, rule: crate::link_restriction::LinkRule) -> Self {
        self.link_rule = rule;
        self
    }

    /// Address the query to the one node whose identity is `zid`.
    pub fn with_target_peer(mut self, zid: impl Into<SessionZid>) -> Self {
        self.target_peer = Some(zid.into());
        self
    }

    /// Ask the node [`Self::with_target_peer`] names as `fallback` says when no link reaches it.
    pub fn with_node_fallback(mut self, fallback: crate::peer_target::NodeFallback) -> Self {
        self.node_fallback = fallback;
        self
    }

    /// Have the engine note in `report` what became of each send of the query, link by link.
    #[cfg(feature = "link-report")]
    pub fn with_link_report(mut self, report: &'a dyn crate::link_report::LinkReport) -> Self {
        self.link_report = Some(report);
        self
    }

    /// Whether the query states a report of its sends, link by link: never in a build without
    /// `link-report`, whose options hold none. What an engine that cannot say what became of a
    /// send link by link refuses by name.
    pub fn states_link_report(&self) -> bool {
        #[cfg(feature = "link-report")]
        {
            self.link_report.is_some()
        }
        #[cfg(not(feature = "link-report"))]
        {
            false
        }
    }

    /// Set the whole packed Request QoS byte at once. The escape hatch for a
    /// caller that already holds a [`QosLevel`] (e.g. one relayed from an
    /// inbound message); prefer the three per-field setters below, which
    /// preserve the sub-fields they do not name.
    pub fn with_qos(mut self, qos: QosLevel) -> Self {
        self.qos = Some(qos);
        self
    }

    /// Give the query the timestamp stack `local` for the session's own queryables and `wire` for
    /// the Request that leaves (`None` for the same stack as `local`), so that the nodes it crosses
    /// record on it. `None` for both is a query that is not instrumented.
    #[cfg(feature = "pubsub-ts-stack")]
    pub fn with_ts_stack(
        mut self,
        local: Option<crate::ts_stack::TsStack>,
        wire: Option<crate::ts_stack::TsStack>,
    ) -> Self {
        self.ts_stack = local;
        self.wire_ts_stack = wire;
        self
    }

    /// Have the node complete the timestamp stack of each reply to the query when the reply
    /// arrives, with `arrival`: its routing and its receive are recorded then, ahead of the
    /// consolidation that may hold the reply back until the query is final, which is when
    /// upstream's node records them.
    #[cfg(feature = "pubsub-ts-stack")]
    pub fn with_reply_arrival(mut self, arrival: crate::reply_sink::ReplyArrival) -> Self {
        self.reply_arrival = Some(arrival);
        self
    }

    /// See [`Self::with_reply_arrival`].
    #[cfg(feature = "pubsub-ts-stack")]
    pub fn reply_arrival(&self) -> Option<&crate::reply_sink::ReplyArrival> {
        self.reply_arrival.as_ref()
    }

    /// Set the query's transmission priority, merging it into the low 3 bits of
    /// the packed QoS byte and PRESERVING any congestion / express bits a prior
    /// setter attached. Mirror of `z_get_options_t.priority`.
    pub fn with_priority(mut self, priority: Priority) -> Self {
        self.qos = Some(self.effective_qos().with_priority(priority));
        self
    }

    /// Set the query's congestion-control mode, merging it into the `nodrop`
    /// bit (3) and PRESERVING the priority / express bits. Mirror of
    /// `z_get_options_t.congestion_control`.
    pub fn with_congestion_control(mut self, congestion: CongestionControl) -> Self {
        self.qos = Some(self.effective_qos().with_congestion(congestion));
        self
    }

    /// Set the query's express flag, merging it into bit 4 and PRESERVING the
    /// priority / congestion bits. Mirror of `z_get_options_t.is_express`.
    pub fn with_express(mut self, express: bool) -> Self {
        self.qos = Some(self.effective_qos().with_express(express));
        self
    }

    /// The wire dialect these options are written in: zenoh's, whose request default they read
    /// for a QoS left unstated. An ABI of another dialect describes its query with parts of its
    /// own.
    pub const DIALECT: crate::wire_dialect::WireDialect = crate::wire_dialect::WireDialect::Zenoh;

    /// The QoS the query is asked at: the one stated, else the request default of
    /// [`Self::DIALECT`] ([`WireDialect::request_qos`](crate::wire_dialect::WireDialect::request_qos)),
    /// which blocks. The Final that ends the query is sent at the query's QoS, so a query asked
    /// at the wire's default (`Drop`) is one whose Final a full link may drop, and its asker is
    /// then never told its query ended. The three per-field setters merge into this, so a
    /// priority stated alone keeps the blocking congestion, as upstream's builder, which starts
    /// from `QoSType::REQUEST`, keeps it.
    pub fn effective_qos(&self) -> QosLevel {
        self.qos.unwrap_or(Self::DIALECT.request_qos())
    }

    /// Pin the reply target hint. `Some(target)` flips the Q_T flag
    /// on the outbound Query so the peer respects the selection.
    ///
    /// R311o — signature-stable per `feedback_signature_stability`:
    /// body cfg-gated on `feature = "query-target"`; silent no-op when
    /// the feature is off (the field stays at its `None` sentinel which
    /// elides the Q_T flag on the wire — same shape as the
    /// default-constructed QueryOptions, so callers can chain this
    /// builder unconditionally without per-feature cfg at the call site).
    pub fn with_target(mut self, target: QueryTarget) -> Self {
        self.set_target(target);
        self
    }

    /// [`Self::with_target`] on options in place, for a caller that sets it only on a condition
    /// and would otherwise move the whole options value through the setter and back.
    pub fn set_target(&mut self, target: QueryTarget) {
        #[cfg(feature = "query-target")]
        {
            self.target = Some(target);
        }
        #[cfg(not(feature = "query-target"))]
        {
            let _ = target;
        }
    }

    /// Pin the reply consolidation hint. `Some(mode)` flips the Q_C
    /// flag on the outbound Query so the peer applies the mode.
    ///
    /// R311o — signature-stable; body cfg-gated on
    /// `feature = "query-consolidation"`; silent no-op when off (field
    /// stays at `None`, Q_C elided — same wire shape as
    /// default-constructed).
    pub fn with_consolidation(mut self, consolidation: ConsolidationMode) -> Self {
        self.set_consolidation(consolidation);
        self
    }

    /// [`Self::with_consolidation`] on options in place.
    pub fn set_consolidation(&mut self, consolidation: ConsolidationMode) {
        #[cfg(feature = "query-consolidation")]
        {
            self.consolidation = Some(consolidation);
        }
        #[cfg(not(feature = "query-consolidation"))]
        {
            let _ = consolidation;
        }
    }

    /// Attach a Query-body payload — the querier's VALUE (paired with the
    /// optional [`Self::with_encoding`]), stamped on the outbound Query body
    /// VALUE ext (id 0x03 ENC_ZBUF, the "Q_B / Q_E" wire slot):
    /// `QueryOptions::query_metadata` collapses `payload` + `encoding` into
    /// one value unit, which `build_request_query_with_meta` stamps onto
    /// `RequestQueryBuilder::query_value` behind the `query-value` gate. The
    /// loopback path surfaces the value too, so a SessionLocal queryable
    /// observes it identically to a wire queryable.
    ///
    /// R311y250 — signature-stable (ungated) with an UNCONDITIONAL store.
    /// Three sibling setter shapes coexist on `QueryOptions`: hard-gated
    /// wire-data setters whose fn disappears when off (`with_source_info` /
    /// `with_attachment`); ungated setters whose store no-ops when off
    /// (`with_target` / `with_consolidation`); and this shape — ungated with
    /// an unconditional store. The unconditional store is REQUIRED because
    /// the `query_options_with_setters_chain` unit test exercises this setter
    /// in a feature set WITHOUT `query-value` and asserts capture. Consequence
    /// on a `query-value`-OFF build: the field is captured but inert — the
    /// gated wire threading elides it (a no-op, bytes unchanged); the only cost
    /// is that a value-only query forfeits the runtime's `is_empty()` fast path
    /// there (see `QueryOptions::query_metadata`).
    pub fn with_payload(mut self, payload: Vec<u8>) -> Self {
        self.payload = Some(Cow::Owned(payload));
        self
    }

    /// [`Self::with_payload`] with the bytes read where their holder keeps them for as long as
    /// the call runs: a get sends its value from the caller's bytes, and nothing is copied for it.
    pub fn with_payload_lent(mut self, payload: &'a [u8]) -> Self {
        self.set_payload_lent(payload);
        self
    }

    /// [`Self::with_payload_lent`] on options in place, for a caller that sets it only on a
    /// condition and would otherwise move the whole options value through the setter.
    pub fn set_payload_lent(&mut self, payload: &'a [u8]) {
        self.payload = Some(Cow::Borrowed(payload));
    }

    /// Attach Query-body encoding metadata — the content-type of the
    /// [`Self::with_payload`] value (an encoding-only value with no payload is
    /// valid; zenoh-pico's `_z_encoding_check` emits the ext for a non-default
    /// encoding). Mirror of `z_get_options_t.encoding`. Threaded onto the wire
    /// VALUE ext alongside `payload` (see [`Self::with_payload`] for the
    /// propagation path + the signature-stability rationale).
    pub fn with_encoding(mut self, encoding: EncodingHint) -> Self {
        self.encoding = Some(CarriedEncoding::Owned(encoding));
        self
    }

    /// [`Self::with_encoding`] with the encoding read where its holder keeps it for as long as
    /// the call runs.
    pub fn with_encoding_ref(mut self, encoding: EncodingRef<'a>) -> Self {
        self.set_encoding_ref(encoding);
        self
    }

    /// [`Self::with_encoding_ref`] on options in place.
    pub fn set_encoding_ref(&mut self, encoding: EncodingRef<'a>) {
        self.encoding = Some(CarriedEncoding::Lent(encoding));
    }

    /// Attach a Query-level attachment blob. Gated on `query-attachment`
    /// (wire-data helper): the get path threads this into the Query
    /// attachment ext only when query-attachment is composed, so the
    /// setter gates with it. The field stays (struct stability).
    #[cfg(feature = "query-attachment")]
    pub fn with_attachment(mut self, attachment: Vec<u8>) -> Self {
        self.attachment = Some(Cow::Owned(attachment));
        self
    }

    /// [`Self::with_attachment`] with the bytes read where their holder keeps them for as long
    /// as the call runs.
    #[cfg(feature = "query-attachment")]
    pub fn with_attachment_lent(mut self, attachment: &'a [u8]) -> Self {
        self.set_attachment_lent(attachment);
        self
    }

    /// [`Self::with_attachment_lent`] on options in place.
    #[cfg(feature = "query-attachment")]
    pub fn set_attachment_lent(&mut self, attachment: &'a [u8]) {
        self.attachment = Some(Cow::Borrowed(attachment));
    }

    /// Attach Query selector parameters (the `_sn=START..&_max=N` URL-style
    /// selector). Gated on `query-selector-parameters` (the same wire feature
    /// the receive side gates the inbound parameters projection on): the get
    /// path threads this onto the Query body's `Q_P` flag + params slice only
    /// when the feature is composed, so the setter gates with it. The field
    /// stays (struct stability). What an `ext-pubsub-advanced-subscriber`
    /// recovery GET carries so the advanced cache's `answer_from_ring` filters
    /// its ring.
    #[cfg(feature = "query-selector-parameters")]
    pub fn with_parameters(mut self, parameters: Vec<u8>) -> Self {
        self.parameters = Some(Cow::Owned(parameters));
        self
    }

    /// [`Self::with_parameters`] with the bytes read where their holder keeps them for as long
    /// as the call runs.
    #[cfg(feature = "query-selector-parameters")]
    pub fn with_parameters_lent(mut self, parameters: &'a [u8]) -> Self {
        self.parameters = Some(Cow::Borrowed(parameters));
        self
    }

    /// [`Self::with_parameters_lent`], and with `anyke` the reply-keyexpr-any flag sent after
    /// them, as [`Self::with_accept_replies`] would have written it into a copy: the flag is
    /// written where the parameters are, so nothing is copied. The caller has read that the
    /// parameters do not carry the flag already, as pico reads them before it adds the flag
    /// (`vendor/zenoh-pico/src/net/primitives.c` @
    /// `bool implicit_anyke = _anyke_option && !_anyke_in_parameters;`), so the get sends it
    /// once. The parameters are one state still: every reading of them goes through
    /// [`Self::sent_parameters`], `effective_accept_replies` or `query_parts`.
    #[cfg(feature = "query-selector-parameters")]
    pub fn with_parameters_lent_anyke(mut self, parameters: &'a [u8], anyke: bool) -> Self {
        self.set_parameters_lent_anyke(parameters, anyke);
        self
    }

    /// [`Self::with_parameters_lent_anyke`] on options in place.
    #[cfg(feature = "query-selector-parameters")]
    pub fn set_parameters_lent_anyke(&mut self, parameters: &'a [u8], anyke: bool) {
        self.parameters = Some(Cow::Borrowed(parameters));
        self.anyke = anyke;
    }

    /// R311y833 — opt out of (or back into) the matching-reply guarantee.
    ///
    /// zenoh: "By default, `get` guarantees that it will only receive replies
    /// whose key expressions intersect with the queried key expression. If
    /// allowed to through `accept_replies(ReplyKeyExpr::Any)`, queryables may
    /// also reply on key expressions that don't intersect with the query's."
    /// (`zenoh/src/api/builders/query.rs:281-287`.)
    ///
    /// [`ReplyKeyExpr::Any`] APPENDS the bare `_anyke` selector parameter, and
    /// that is the entire effect — the same single write zenoh's builder makes
    /// (`builders/query.rs:288-300`, via `Parameters::set_reply_key_expr_any`).
    /// It is what the responder reads to stop refusing such replies, and what
    /// `QueryOptions::effective_accept_replies` reads back to stop refusing
    /// them locally; one value, both sides. Idempotent: a parameter list that
    /// already carries the flag is left alone, mirroring pico's `implicit_anyke
    /// = _anyke_option && !_anyke_in_parameters`
    /// (`vendor/zenoh-pico/src/net/primitives.c:575-578`).
    ///
    /// [`ReplyKeyExpr::MatchingQuery`] is the default and this setter does NOT
    /// strip an `_anyke` a caller put in its own parameters — zenoh's builder
    /// has no such arm either, and removing a parameter the caller wrote would
    /// be a second, invisible edit of their selector.
    ///
    /// Gated on `query-selector-parameters` because the flag IS a selector
    /// parameter: on a build that cannot put parameters on the wire there is no
    /// honest way to ask a responder for this, so the knob does not exist
    /// rather than half-working. The local gate in
    /// `QueryOptions::effective_accept_replies` stays ungated — it must read
    /// whatever the `pub` field holds, on every build.
    #[cfg(feature = "query-selector-parameters")]
    pub fn with_accept_replies(mut self, accept: ReplyKeyExpr) -> Self {
        if accept == ReplyKeyExpr::MatchingQuery {
            return self;
        }
        let existing = self
            .parameters
            .take()
            .map(Cow::into_owned)
            .unwrap_or_default();
        // Non-UTF-8 parameters cannot spell the ASCII flag, so they cannot
        // already carry it; appending is still correct, and the `;` join keeps
        // the byte list a valid parameter list either way.
        let has_flag = core::str::from_utf8(&existing).is_ok_and(|params| {
            crate::selector_params::has_param(params, crate::selector_params::ANYKE_PARAM)
        });
        if has_flag {
            self.parameters = Some(Cow::Owned(existing));
            return self;
        }
        let mut next = existing;
        if !next.is_empty() {
            next.push(crate::selector_params::PARAM_LIST_SEPARATOR as u8);
        }
        next.extend_from_slice(crate::selector_params::ANYKE_PARAM.as_bytes());
        self.parameters = Some(Cow::Owned(next));
        self
    }

    /// Stamp the querier's source-info (zid / eid / sn) on the outbound
    /// Query body (ext 0x01 ZBUF). Gated on `query-source-info`
    /// (wire-data helper): the get path threads this into the Query
    /// source-info ext only when the feature is composed, so the setter
    /// gates with it. The field stays (struct stability). Symmetric to
    /// `PublishOptions::with_source_info`.
    #[cfg(feature = "query-source-info")]
    pub fn with_source_info(mut self, source_info: SourceInfo) -> Self {
        self.set_source_info(source_info);
        self
    }

    /// [`Self::with_source_info`] on options in place.
    #[cfg(feature = "query-source-info")]
    pub fn set_source_info(&mut self, source_info: SourceInfo) {
        self.source_info = Some(source_info);
    }

    /// Pin a per-query timeout in milliseconds. `0` leaves the default in
    /// place. Loopback ignores the value (synchronous round-trip).
    ///
    /// The runtime's expired-query sweep enforces it, and every relay hop
    /// honours the wire ext via `read_request_timeout_ms`.
    ///
    /// R311o — signature-stable; body cfg-gated on
    /// `feature = "query-timeout"`; a no-op when off, so the builder chain
    /// stays callable unconditionally.
    ///
    /// R311y317 RETRACTS this doc's prior claim that "this setter is the only
    /// user surface that can flip `timeout_ms` above zero". It is not: the
    /// field is `pub`, and `#[non_exhaustive]` does not block assignment. That
    /// claim is why the gate sat here alone; measured, a pub-field write put
    /// the timeout ext on the wire AND armed the local deadline with the atom
    /// off. Both consumers now read `QueryOptions::effective_timeout_ms`,
    /// which is the enforcement point — this setter is a convenience, not a
    /// gate.
    #[cfg_attr(not(feature = "query-timeout"), allow(unused_mut))]
    pub fn with_timeout_ms(mut self, timeout_ms: u32) -> Self {
        #[cfg(feature = "query-timeout")]
        {
            self.timeout_ms = timeout_ms;
        }
        #[cfg(not(feature = "query-timeout"))]
        {
            let _ = timeout_ms;
        }
        self
    }

    /// R239 — the number of Finals a query owes before it is over: what its
    /// pending entry is registered with. Mirrors zenoh-pico's
    /// `_z_pending_query_t._remaining_finals` initialisation in `_z_query`
    /// (`vendor/zenoh-pico/src/net/query.c`): one final per branch that will
    /// eventually emit a Final on this rid.
    ///
    /// `remote_targets` is how many peers the transport reaches, each of which owes one Final
    /// (`vendor/zenoh-pico/src/net/primitives.c` @
    /// `size_t remaining_finals = (allow_local ? 1 : 0) + remote_targets;`): one for a unicast
    /// session, the group's members for a multicast one.
    ///
    /// * `Locality::Remote` → `remote_targets` (peer Finals only).
    /// * `Locality::SessionLocal` → 1 (loopback Final only).
    /// * `Locality::Any` → `remote_targets` + 1.
    ///
    /// Gated on `query-get`, the capability its callers have.
    #[cfg(feature = "query-get")]
    pub fn expected_finals(&self, remote_targets: u32) -> u32 {
        self.remote_finals(remote_targets)
            .saturating_add(u32::from(self.allowed_destination.allows_local()))
    }

    /// The Finals the peers' branch of the query owes: `remote_targets` when its destination
    /// admits a peer, none when it does not. [`Self::expected_finals`] is this and the loopback's
    /// one; an engine that registers the session's own leg apart from the peers' registers each
    /// peer leg with this, so that both count a group's members by the one rule.
    #[cfg(feature = "query-get")]
    pub fn remote_finals(&self, remote_targets: u32) -> u32 {
        if self.allowed_destination.allows_remote() {
            remote_targets
        } else {
            0
        }
    }

    /// R311y317 — the three runtime-only atoms' slots as every consumer must
    /// read them: the field when the atom is on, its wire-elision sentinel when
    /// off. R311y326 — `timeout_ms`'s accessor
    /// ([`QueryOptions::effective_timeout_ms`]) additionally resolves its `0` to
    /// [`DEFAULT_QUERY_TIMEOUT_MS`] when the atom is on (a default query inherits
    /// the platform timeout, not never-expire); `target` / `consolidation` keep
    /// the plain field-or-None shape described here.
    ///
    /// WHY an accessor rather than the setter's body gate. `target` /
    /// `consolidation` / `timeout_ms` are `pub` fields, and `#[non_exhaustive]`
    /// blocks only struct-literal construction, NOT assignment onto a
    /// `QueryOptions::get()` value — so `with_target` & kin's body gates are
    /// bypassable. Measured, not argued: with each atom off, a pub-field write
    /// put Q_T (`0x34`), Q_C (`0x23`) and the timeout ext (`0x26`) on the wire.
    ///
    /// WHY HERE. `query-target` / `-consolidation` / `-timeout` were
    /// runtime-only features when this was written, which is why the accessor
    /// lived in the runtime as "the last hop that knows these three atoms
    /// exist". They are this crate's features now (the runtime's forward here),
    /// so the type that carries the slots is also the hop that knows.
    ///
    /// The query twin of the push side's `metadata_gated!` / `push_metadata`
    /// pair — an accessor rather than `metadata_gated!` because `timeout_ms` has
    /// a SECOND consumer that never touches [`Self::query_metadata`]: the pending
    /// entry's deadline. A `query_metadata`-local gate would fix the wire and
    /// leave the local deadline armed — with every wire-byte test green.
    #[cfg(feature = "query-get")]
    pub fn effective_target(&self) -> Option<QueryTarget> {
        #[cfg(feature = "query-target")]
        {
            self.target
        }
        #[cfg(not(feature = "query-target"))]
        {
            None
        }
    }

    /// R311y797 — whether a querier carrying these options demands
    /// COMPLETE responders, i.e. zenoh's
    /// `MatchingStatusType::Queryables(target == QueryTarget::AllComplete)`
    /// discriminant (`zenoh/src/api/querier.rs:225`). The single place the
    /// matching plane asks that question: the literal poll, the aliased
    /// poll and the watch registration all route here, and three copies of
    /// one comparison is exactly how a poll and its watch drift apart.
    ///
    /// It reads `effective_target` rather than the raw `pub target` field,
    /// for the reason that accessor exists: with `query-target` OFF the
    /// field is still writable and would otherwise select a matching
    /// semantic in a build that cannot put a target on the wire.
    ///
    /// UNGATED by `query-get`, unlike its two neighbours, and that is
    /// deliberate: the ALIASED matching poll compiles without `query-get`, so a
    /// `query-get`-gated helper is one that caller cannot reach. Without
    /// `query-get` there is no query to target at all, so `false` is the
    /// structural answer rather than a fallback.
    ///
    /// The gate is its CONSUMERS' own: both matching polls elide when
    /// neither queryable registry is compiled in, and under `-D warnings`
    /// a helper with no caller is an error.
    #[cfg(any(feature = "declare-queryable", feature = "query-queryable"))]
    pub fn matching_needs_complete(&self) -> bool {
        #[cfg(feature = "query-get")]
        {
            self.effective_target() == Some(QueryTarget::AllComplete)
        }
        #[cfg(not(feature = "query-get"))]
        {
            false
        }
    }

    /// R311y833 — which replies this get accepts: zenoh's `accept_replies`
    /// (`zenoh/src/api/builders/query.rs:287`), pico's
    /// `z_get_options_t.accept_replies`.
    ///
    /// THERE IS NO `accept_replies` FIELD, DELIBERATELY. Upstream keeps the
    /// state in the SELECTOR PARAMETERS and nowhere else: zenoh's builder
    /// writes `_anyke` into the parameters when asked for
    /// [`ReplyKeyExpr::Any`] (`builders/query.rs:288-300`) and its receive-side
    /// gate reads the parameters back (`session.rs:2846`), while pico spells
    /// the union out — `pq->_anyke = _anyke_in_parameters || _anyke_option`
    /// (`vendor/zenoh-pico/src/net/primitives.c:598`). Storing a second flag
    /// beside the parameters would make the two disagree, and it is the
    /// PARAMETERS that reach the responder.
    ///
    /// That also makes this accessor unbypassable for free. The `pub`
    /// `parameters` field is the state; a caller that writes `_anyke` by hand
    /// and one that asks for [`ReplyKeyExpr::Any`] are the same caller, which
    /// is exactly pico's rule rather than a wz simplification. Non-UTF-8
    /// parameters read as [`ReplyKeyExpr::MatchingQuery`]: the flag is an ASCII
    /// token, so bytes that cannot spell it do not carry it.
    ///
    /// GATED ON `query-get`, like its three `effective_*` siblings, and NOT on
    /// `query-selector-parameters` — that asymmetry is the point. The setter
    /// carries the selector-parameter gate because writing the flag is a wire
    /// act; this accessor must read whatever the `pub` field holds on any build
    /// that has a getter at all.
    ///
    /// The one bit kept beside the field, `anyke`, is not a second state: it is the flag's bytes,
    /// written after the lent parameters where they are sent (`with_parameters_lent_anyke`), and
    /// it is read here and in [`Self::sent_parameters`] as part of them.
    #[cfg(feature = "query-get")]
    pub fn effective_accept_replies(&self) -> ReplyKeyExpr {
        self.effective_accept_replies_in(crate::reply_acceptance::ReplyKeyDialect::Zenoh)
    }

    /// [`Self::effective_accept_replies`] read in `dialect`, the one the session that asks the
    /// get states ([`crate::reply_acceptance::ReplyKeyDialect`]).
    #[cfg(feature = "query-get")]
    pub fn effective_accept_replies_in(
        &self,
        dialect: crate::reply_acceptance::ReplyKeyDialect,
    ) -> ReplyKeyExpr {
        if self.anyke {
            return ReplyKeyExpr::Any;
        }
        ReplyKeyExpr::from_parameter_bytes_in(dialect, self.parameters.as_deref())
    }

    /// See [`Self::effective_target`]. THE CALLER'S READING: exactly what this
    /// get named, with `None` meaning it named nothing.
    ///
    /// R311y837 — this is not the wire reading. It is the INPUT to the two
    /// readings that are: [`Self::resolved_consolidation`] (local) and
    /// [`Self::wire_consolidation`] (wire), which agree, because zenoh resolves
    /// once and feeds the result to both (`zenoh/src/api/session.rs:2294` and
    /// `:2316`).
    ///
    /// GATED ON `query-consolidation` TOO: with the field's only two readers both
    /// short-circuiting on that feature, an accessor gated on `query-get` alone
    /// is dead code there. The gate is the honest shape rather than an `allow` —
    /// a build with no consolidation capability has no reading of the caller's
    /// slot to take.
    #[cfg(all(feature = "query-get", feature = "query-consolidation"))]
    pub fn effective_consolidation(&self) -> Option<ConsolidationMode> {
        self.consolidation
    }

    /// R311y836 — THE LOCAL READING: the mode this get's `ConsolidatingSink`
    /// is installed with, which for a caller who named none is zenoh's
    /// `Auto -> Latest` (`zenoh/src/api/session.rs:2247-2252`).
    ///
    /// It routes through [`resolved_consolidation`], the one place both readings
    /// resolve; this method's job is only to supply the two inputs. On a build
    /// with no consolidation capability there is no
    /// `Self::effective_consolidation` to call (it would be dead code there),
    /// so `None` is what the caller named and the resolution's OFF arm answers.
    #[cfg(feature = "query-get")]
    pub fn resolved_consolidation(&self) -> ConsolidationMode {
        #[cfg(feature = "query-consolidation")]
        let requested = self.effective_consolidation();
        #[cfg(not(feature = "query-consolidation"))]
        let requested = None;
        resolved_consolidation(requested, self.parameters.as_deref())
    }

    /// R311y837 — THE WIRE READING, which is the LOCAL one transmitted rather
    /// than a second, quieter policy.
    ///
    /// zenoh resolves `Auto` once and feeds the resolved mode to both its local
    /// cache (`zenoh/src/api/session.rs:2294`) and the outbound Query body
    /// (`:2316`), so a stock default get puts `Latest` on the wire.
    ///
    /// STILL AN `Option`, AND THE `None` ARM IS NOT A DEFAULT: it is the
    /// `query-consolidation`-OFF build, which has no consolidation capability at
    /// all and must not acquire zenoh's default through the wire when it cannot
    /// honour it locally. That arm elides the field, which both upstreams'
    /// decoders read as `Auto`. The OFF-arm elision is made in one place for
    /// every requester, [`wire_consolidation`].
    #[cfg(feature = "query-get")]
    pub fn wire_consolidation(&self) -> Option<ConsolidationMode> {
        #[cfg(feature = "query-consolidation")]
        let requested = self.effective_consolidation();
        #[cfg(not(feature = "query-consolidation"))]
        let requested = None;
        wire_consolidation(requested, self.parameters.as_deref())
    }

    /// See [`Self::effective_target`]. Resolves the `0` sentinel this type's
    /// field + setter docs have always specified — `0` = "use the default" —
    /// to [`DEFAULT_QUERY_TIMEOUT_MS`], so a caller who sets no timeout gets
    /// zenoh's and pico's 10s rather than a query that never expires.
    ///
    /// R311y326 — the two meanings of `0` (the wire-elision sentinel and
    /// "never expire") never coexist on pico's client path: its elision
    /// predicate is UNREACHABLE from `z_get` / `z_querier` / `z_liveliness_get`,
    /// because all three rewrite `0` to the default BEFORE building the message
    /// (`api/api.c:1762-1763`, `:1830-1831`, `api/liveliness.c:132-133`). The
    /// sentinel survives only for internally-generated requests, which in wz is
    /// the relay-forwarded meta, never `QueryOptions`.
    ///
    /// The `0` that remains is the OFF arm's, and it means what it always did
    /// on that build: no ext, no deadline. Never-expire is therefore
    /// unrepresentable when `query-timeout` is ON — matching both upstreams,
    /// neither of which can express it — and remains the ONLY behaviour when it
    /// is OFF. That OFF-build residual is real and this type does not close it.
    ///
    /// Shape precedent, not invention:
    /// [`SessionInitParams::effective_batch_size`](crate::session_init_params::SessionInitParams::effective_batch_size)
    /// already resolves a `0` sentinel to its real default in an `effective_*`
    /// accessor.
    #[cfg(feature = "query-get")]
    pub fn effective_timeout_ms(&self) -> u32 {
        #[cfg(feature = "query-timeout")]
        {
            match self.timeout_ms {
                0 => DEFAULT_QUERY_TIMEOUT_MS,
                n => n,
            }
        }
        #[cfg(not(feature = "query-timeout"))]
        {
            0
        }
    }

    /// R240 — extract the wire-encoder-facing metadata bundle, so a session's
    /// query can hand it to `send_request_query_with_meta` without the lower
    /// module learning about [`Locality`] / `allowed_destination` (those stay
    /// on the dispatch-time surface). R311y250 — the `payload` + `encoding`
    /// slots collapse into the single
    /// [`QueryMetadata::value`](crate::metadata::QueryMetadata::value) wire unit
    /// `(encoding, payload)` that `build_request_query_with_meta` stamps onto
    /// `RequestQueryBuilder::query_value` (the Q_B / Q_E value ext 0x03).
    ///
    /// Clones owned slots (attachment Vec), so the allocation cost is
    /// amortised against the wire frame's existing copies. A `Locality::Any`
    /// query extracts TWICE per query on the tokio runtime: once for the wire
    /// branch, and once inside its `build_loopback_query`, which trims the
    /// bundle to the queryable-observable Query-body slots before reusing the
    /// same `build_request_query_with_meta` SSOT.
    ///
    /// It reads the `effective_*` accessors above, as the push side's
    /// `push_metadata` reads `metadata_gated!` (R311y309, R311y317).
    #[cfg(feature = "query-get")]
    pub fn query_metadata(&self) -> QueryMetadata {
        QueryMetadata {
            target: self.effective_target(),
            // R311y837 — the RESOLVED mode, not the caller's raw slot. zenoh
            // transmits what it resolved (`api/session.rs:2316`).
            consolidation: self.wire_consolidation(),
            attachment: self.attachment.as_deref().map(<[u8]>::to_vec),
            parameters: self.sent_parameters().map(Cow::into_owned),
            source_info: self.source_info.clone(),
            // R311y250 — collapse the two ergonomic QueryOptions slots
            // (`payload` / `encoding`, each independently optional) into the
            // single wire VALUE unit `(encoding, payload)`. `(None, None)`
            // stays `None` so a default QueryOptions is `is_empty()` and takes
            // the no-meta fast path; any set slot yields a value with the
            // unset half defaulted (zero encoding / empty payload), and the
            // builder's `build()` `.body` predicate still elides a fully-empty
            // value on the wire. Population is ungated (mirroring
            // `push_metadata`); the `query-value` gate lives at the wire
            // threading in `build_request_query_with_meta`.
            value: match (&self.payload, &self.encoding) {
                (None, None) => None,
                _ => Some((
                    self.encoding
                        .as_ref()
                        .map(|encoding| encoding.view().to_hint())
                        .unwrap_or_default(),
                    self.payload
                        .as_deref()
                        .map(<[u8]>::to_vec)
                        .unwrap_or_default(),
                )),
            },
            timeout_ms: self.effective_timeout_ms(),
            // Ungated, like the field. Stated even where the caller left it, as
            // upstream's get states `QoSType::REQUEST`; a stated DEFAULT is left
            // off one layer down in `build_request_query_with_meta`, so both this
            // path and any direct `QueryMetadata` construction get it.
            qos: Some(self.effective_qos()),
            #[cfg(feature = "pubsub-ts-stack")]
            ts_stack: self.wire_ts_stack.clone().or_else(|| self.ts_stack.clone()),
        }
    }

    /// What this query asks of the peers, borrowed from the options: the description a link's
    /// `get` is written from with nothing copied. The slots are read as [`Self::query_metadata`]
    /// reads them, which the tests below hold slot for slot.
    #[cfg(feature = "query-get")]
    pub fn query_parts(&self) -> crate::query_parts::QueryParts<'_> {
        crate::query_parts::QueryParts {
            parameters: self.parameters.as_deref().unwrap_or(&[]),
            anyke: self.anyke,
            consolidation: self.wire_consolidation(),
            dialect: Self::DIALECT,
            target: self.effective_target(),
            timeout_ms: self.effective_timeout_ms(),
            qos: self.effective_qos(),
            value: match (&self.payload, &self.encoding) {
                (None, None) => None,
                (payload, encoding) => Some((
                    encoding.as_ref().map_or(
                        crate::reply_stage::EncodingParts {
                            packed_id: 0,
                            schema: None,
                        },
                        CarriedEncoding::view,
                    ),
                    payload.as_deref().unwrap_or(&[]),
                )),
            },
            source_info: self.source_info.as_ref(),
            attachment: self.attachment.as_deref().unwrap_or(&[]),
            #[cfg(feature = "pubsub-ts-stack")]
            ts_stack: self.wire_ts_stack.as_ref().or(self.ts_stack.as_ref()),
        }
    }

    /// The query these options state, as the engine that asks it reads it: what the peers are told
    /// ([`Self::query_parts`]) and what the session reads of it, borrowed from the options.
    #[cfg(feature = "query-get")]
    pub fn ask(&self) -> QueryAsk<'_> {
        QueryAsk {
            parts: self.query_parts(),
            allowed_destination: self.allowed_destination,
            links: self.links,
            #[cfg(feature = "entity-link-rules")]
            link_rule: self.link_rule,
            target_peer: self.target_peer,
            node_fallback: self.node_fallback,
            #[cfg(feature = "link-report")]
            link_report: self.link_report,
            expose_timestamp: self.expose_timestamp,
            deadline_told: self.deadline_told,
            #[cfg(feature = "pubsub-ts-stack")]
            own_ts_stack: self.ts_stack.as_ref(),
            #[cfg(feature = "pubsub-ts-stack")]
            reply_arrival: self.reply_arrival.as_ref(),
        }
    }

    /// The Query body a get delivers to the session's OWN queryables (zenoh-pico's
    /// `_z_session_deliver_query_locally`, `vendor/zenoh-pico/src/session/loopback.c`): the
    /// slots a queryable can observe (the selector's parameters, the value, the source info, the
    /// attachment), built by the wire builder, so a local queryable reads what a remote one
    /// would. Shared by every engine's loopback leg, as [`PublishOptions::loopback_sample`] is the
    /// publish side's.
    ///
    /// What a queryable cannot observe is not in the body: the target and the QoS ride the
    /// dispatch beside it (`QueryEnvelope`), the consolidation is applied at the requester's sink
    /// on both origins, and the timeout arms the pending entry's deadline.
    ///
    /// Only the body is built ([`crate::request_build::QueryBuilder`]): the loopback's request id
    /// and key ride the dispatch's arguments. Its caller-error asserts are the wire's too, so a
    /// selector longer than the wire's bound panics here as it would on the link: a selector that
    /// no wire queryable could receive is not one a local queryable should. A part the codec
    /// refuses (a source info that names no zid) is the builder's `CodecError`, answered as the
    /// wire's is, so each engine refuses that leg as it refuses a link's.
    ///
    /// [`PublishOptions::loopback_sample`]: crate::publish_options::PublishOptions::loopback_sample
    #[cfg(all(
        feature = "query-get",
        feature = "query-queryable",
        feature = "codec-request",
        feature = "alloc"
    ))]
    pub fn loopback_query(
        &self,
    ) -> Result<crate::wire::parts::QueryOwned, sce_forge_runtime::codec::CodecError> {
        let full = self.query_metadata();
        let meta = QueryMetadata {
            parameters: full.parameters,
            source_info: full.source_info,
            attachment: full.attachment,
            value: full.value,
            ..Default::default()
        };
        crate::request_build::QueryBuilder::from_meta(&meta).build()
    }
}

#[cfg(feature = "query-get")]
impl QueryAsk<'_> {
    /// Options of their own that ask what this query asks, for an engine that keeps them past the
    /// call: every slot copied, the parameters as they are sent. They state no report of the
    /// sends, which is the caller's for the call.
    pub fn to_owned_options(&self) -> QueryOptions {
        let parts = &self.parts;
        // No bytes under the zero encoding are no value ([`crate::query_parts::QueryParts::value`]).
        let value = parts.value.filter(|(encoding, payload)| {
            !payload.is_empty() || encoding.packed_id != 0 || encoding.schema.is_some()
        });
        let mut parameters = parts.parameters.to_vec();
        if parts.anyke {
            parameters.extend_from_slice(crate::selector_params::anyke_suffix(parts.parameters));
        }
        QueryOptionsOf {
            allowed_destination: self.allowed_destination,
            links: self.links,
            #[cfg(feature = "entity-link-rules")]
            link_rule: self.link_rule,
            target_peer: self.target_peer,
            node_fallback: self.node_fallback,
            #[cfg(feature = "link-report")]
            link_report: None,
            target: parts.target,
            consolidation: parts.consolidation,
            payload: value.map(|(_, payload)| Cow::Owned(payload.to_vec())),
            encoding: value.map(|(encoding, _)| CarriedEncoding::Owned(encoding.to_hint())),
            attachment: (!parts.attachment.is_empty())
                .then(|| Cow::Owned(parts.attachment.to_vec())),
            parameters: (!parameters.is_empty()).then_some(Cow::Owned(parameters)),
            source_info: parts.source_info.cloned(),
            timeout_ms: parts.timeout_ms,
            // Left unset only where it is the default the options read for none, so a query
            // that states `Drop` keeps it.
            qos: (parts.qos != QueryOptions::DIALECT.request_qos()).then_some(parts.qos),
            #[cfg(feature = "pubsub-ts-stack")]
            ts_stack: self.own_ts_stack.cloned(),
            #[cfg(feature = "pubsub-ts-stack")]
            wire_ts_stack: parts.ts_stack.cloned(),
            #[cfg(feature = "pubsub-ts-stack")]
            reply_arrival: self.reply_arrival.cloned(),
            expose_timestamp: self.expose_timestamp,
            remote_inclusion: false,
            anyke: false,
            deadline_told: self.deadline_told,
        }
    }
}

/// The session's own get as each of its own queryables is shown it, read where the options and the
/// key lie: what a Query of the same options carries ([`crate::query_parts::QueryParts::carried`]),
/// so a queryable of the session is shown what `QueryOptionsOf::loopback_query`'s body would
/// show it, with no body built and none read back.
#[cfg(all(feature = "query-get", feature = "storage-profile"))]
pub struct OwnQuery<'a> {
    keyexpr: &'a str,
    carried: crate::query_parts::CarriedQuery<'a>,
    /// The parameters in one piece: copied only where the flag follows stated ones.
    parameters: Option<Cow<'a, [u8]>>,
    rid: crate::wire_id::RequestId,
    qos: QosLevel,
    /// The stack of the loopback leg ([`QueryAsk::own_ts_stack`]): the node's own queryables are
    /// shown the query as it left the asker, and not the stack it leaves on a link with.
    #[cfg(feature = "pubsub-ts-stack")]
    ts_stack: Option<&'a crate::ts_stack::TsStack>,
}

#[cfg(all(feature = "query-get", feature = "storage-profile"))]
impl<'a> QueryAsk<'a> {
    /// The get `rid` of this query on `keyexpr`, as the session's own queryables are shown it.
    /// Refused as the wire refuses the Query, so a get no link could carry asks none of them.
    pub fn own_query(
        &self,
        rid: crate::wire_id::RequestId,
        keyexpr: &'a str,
    ) -> Result<OwnQuery<'a>, sce_forge_runtime::codec::CodecError> {
        let carried = self.parts.carried()?;
        let parameters = carried.parameters.map(|(stated, flag)| {
            if flag.is_empty() {
                Cow::Borrowed(stated)
            } else if stated.is_empty() {
                Cow::Borrowed(flag)
            } else {
                Cow::Owned([stated, flag].concat())
            }
        });
        Ok(OwnQuery {
            keyexpr,
            carried,
            parameters,
            rid,
            qos: self.parts.qos,
            #[cfg(feature = "pubsub-ts-stack")]
            ts_stack: self.own_ts_stack,
        })
    }
}

#[cfg(all(feature = "query-get", feature = "storage-profile"))]
impl OwnQuery<'_> {
    /// The record each of the session's own queryables is handed.
    pub fn record(&self) -> crate::query_sink::QueryRef<'_> {
        let carried = &self.carried;
        crate::query_sink::QueryRef {
            parameters: self.parameters.as_deref(),
            payload: carried.value.map(|(_, payload)| payload),
            encoding: carried
                .value
                .map(|(encoding, _)| (encoding.packed_id, encoding.schema)),
            attachment: carried.attachment,
            source_info: carried.source_info,
            is_local: true,
            #[cfg(feature = "pubsub-ts-stack")]
            ts_stack: self.ts_stack,
            ..crate::query_sink::QueryRef::new(self.rid, self.keyexpr, self.qos)
        }
    }
}

#[cfg(all(test, feature = "query-get"))]
mod tests {
    use super::*;

    /// A report is the call's: options state one while they hold one, and every copy an engine
    /// keeps past the call holds none, as the caller's report does not outlive the call. Turned red
    /// by `into_owned` keeping the field, or by `states_link_report` reading anything else.
    #[cfg(feature = "link-report")]
    #[test]
    fn a_link_report_is_stated_for_the_call_and_never_kept_past_it() {
        use crate::link_report::{LinkOutcome, LinkReport};
        use crate::link_restriction::LinkSlot;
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
        let report = Nothing;
        assert!(
            !QueryOptionsOf::get().states_link_report(),
            "CONTROL: none stated"
        );
        let stated = QueryOptionsOf::get().with_link_report(&report);
        assert!(stated.states_link_report());
        assert!(!stated.to_owned_options().states_link_report());
        assert!(!stated.into_owned().states_link_report());
    }

    /// A build without `link-report` holds no report, so its options state none.
    #[cfg(not(feature = "link-report"))]
    #[test]
    fn a_build_without_link_report_states_no_report() {
        assert!(!QueryOptionsOf::get().states_link_report());
    }

    /// Options that say nothing tell a deadline by reply, and how a get tells it survives the copy
    /// an engine keeps past the call, whether the options were lent or owned. Turned red by
    /// `into_owned` dropping the field, or by a default that is not upstream zenoh's.
    #[test]
    fn how_a_deadline_is_told_is_kept_by_the_options_an_engine_keeps() {
        use crate::reply_sink::DeadlineTold;
        assert_eq!(QueryOptions::get().deadline_told(), DeadlineTold::Reply);
        let silent = QueryOptions::get().with_deadline_told(DeadlineTold::Silent);
        assert_eq!(silent.deadline_told(), DeadlineTold::Silent);
        assert_eq!(
            silent.to_owned_options().deadline_told(),
            DeadlineTold::Silent
        );
        let lent = QueryOptionsOf::get()
            .with_payload_lent(b"a=1")
            .with_deadline_told(DeadlineTold::Silent);
        assert_eq!(lent.into_owned().deadline_told(), DeadlineTold::Silent);
    }

    /// The peers' branch owes one Final a peer when the destination admits peers and none when
    /// it does not, and the whole query owes that and the loopback's one: a group of three
    /// members is owed three by its leg, whatever the session's own leg is owed.
    #[test]
    fn the_peers_branch_owes_a_final_a_peer_and_the_whole_adds_the_loopbacks() {
        for (destination, remote, whole) in [
            (Locality::Remote, 3, 3),
            (Locality::Any, 3, 4),
            (Locality::SessionLocal, 0, 1),
        ] {
            let mut opts = QueryOptions::get();
            opts.allowed_destination = destination;
            assert_eq!(opts.remote_finals(3), remote, "{destination:?}");
            assert_eq!(opts.expected_finals(3), whole, "{destination:?}");
        }
        let mut opts = QueryOptions::get();
        opts.allowed_destination = Locality::Remote;
        assert_eq!(opts.remote_finals(0), 0, "a group with no member owes none");
    }

    /// A setter on options in place stores what its builder stores, so a caller that sets one on
    /// a condition, with no move of the whole value, reads the same options; a slot the build does
    /// not carry stays unset either way. Turned red by an in-place setter that stores nothing, or
    /// another value, where the build carries the slot.
    #[test]
    fn the_setters_in_place_store_what_their_builders_store() {
        let built = QueryOptions::get()
            .with_target(QueryTarget::AllComplete)
            .with_consolidation(ConsolidationMode::Monotonic);
        let mut placed = QueryOptions::get();
        placed.set_target(QueryTarget::AllComplete);
        placed.set_consolidation(ConsolidationMode::Monotonic);
        assert_eq!(placed.target, built.target);
        assert_eq!(placed.consolidation, built.consolidation);
        assert_eq!(placed.target.is_some(), cfg!(feature = "query-target"));
        assert_eq!(
            placed.consolidation.is_some(),
            cfg!(feature = "query-consolidation")
        );
        #[cfg(feature = "query-source-info")]
        {
            let mut placed = QueryOptions::get();
            placed.set_source_info(SourceInfo::new(&[0x5a], 1, 2));
            assert_eq!(placed.source_info, Some(SourceInfo::new(&[0x5a], 1, 2)));
        }
    }

    /// The loopback body answers a part the codec refuses as a value: a source info that names no
    /// zid is refused with the codec's length error, one that names a zid is carried in the body's
    /// extension chain, and options that set nothing make the bare header. Turned red by a body
    /// that panics on the refused part or carries it.
    #[cfg(all(
        feature = "query-queryable",
        feature = "codec-request",
        feature = "query-source-info"
    ))]
    #[test]
    fn a_loopback_body_the_codec_refuses_is_answered_as_a_value() {
        let refused = QueryOptions::get()
            .with_source_info(SourceInfo::default())
            .loopback_query();
        assert!(matches!(
            refused,
            Err(sce_forge_runtime::codec::CodecError::LengthOutOfRange)
        ));
        let carried = QueryOptions::get()
            .with_source_info(SourceInfo::new(&[0x5a], 1, 2))
            .loopback_query()
            .expect("a source info that names a zid is carried");
        assert_ne!(carried.header & 0x80, 0, "the body has its extension chain");
        let plain = QueryOptions::get()
            .loopback_query()
            .expect("a query with nothing set has a body");
        assert_eq!(plain.header, 0x03, "the bare Query header");
    }

    /// The mode a get's sink consolidates with is the one its Request states, read from the parts
    /// the Request is written from: with no parameters, with a time range, and with other
    /// parameters and the reply-keyexpr-any flag, the mode named or not. Where the build carries
    /// the slot, a time range with no mode named passes every reply and no parameters consolidate
    /// to the latest. Turned red by a sink mode resolved from other input than the parts', such as
    /// one that reads no time range.
    #[cfg(feature = "query-selector-parameters")]
    #[test]
    fn a_gets_sink_consolidates_as_its_request_states() {
        let cases: [&[u8]; 3] = [b"", b"_time=[..]", b"a=b;_anyke"];
        for params in cases {
            for named in [None, Some(ConsolidationMode::Monotonic)] {
                let mut opts = QueryOptionsOf::get().with_parameters_lent(params);
                opts.consolidation = named;
                let parts = opts.query_parts();
                assert_eq!(
                    parts.sink_consolidation(),
                    opts.resolved_consolidation(),
                    "{params:?} {named:?}"
                );
                assert_eq!(
                    parts.consolidation,
                    opts.wire_consolidation(),
                    "{params:?} {named:?}"
                );
            }
        }
        if cfg!(feature = "query-consolidation") {
            let ranged = QueryOptionsOf::get().with_parameters_lent(b"_time=[..]");
            assert_eq!(
                ranged.query_parts().sink_consolidation(),
                ConsolidationMode::None
            );
            assert_eq!(
                QueryOptionsOf::get().query_parts().sink_consolidation(),
                ConsolidationMode::Latest
            );
        }
    }

    /// Lent parameters with the reply-keyexpr-any flag appended are one state: the parts a link's
    /// get is written from carry the caller's bytes and the flag, and the metadata, the owned
    /// options and the reply acceptance read the parameters as sent, the bytes the owned setter
    /// writes. Turned red by a reader that leaves the flag out.
    #[cfg(feature = "query-selector-parameters")]
    #[test]
    fn lent_parameters_with_the_anyke_flag_read_as_sent() {
        let stated: &[u8] = b"_sn=7..";
        let joined: &[u8] = b"_sn=7..;_anyke";
        let opts = QueryOptionsOf::get().with_parameters_lent_anyke(stated, true);
        let parts = opts.query_parts();
        assert_eq!(parts.parameters, stated, "the caller's bytes, not a copy");
        assert!(parts.anyke);
        assert_eq!(opts.sent_parameters().as_deref(), Some(joined));
        assert_eq!(opts.query_metadata().parameters.as_deref(), Some(joined));
        assert_eq!(opts.effective_accept_replies(), ReplyKeyExpr::Any);
        let owned = opts.to_owned_options();
        assert_eq!(owned.parameters.as_deref(), Some(joined));
        assert!(
            !owned.query_parts().anyke,
            "an owned holder keeps the flag in its bytes"
        );
        assert_eq!(owned.effective_accept_replies(), ReplyKeyExpr::Any);
        let spelled = QueryOptions::get()
            .with_parameters(stated.to_vec())
            .with_accept_replies(ReplyKeyExpr::Any);
        assert_eq!(spelled.parameters.as_deref(), Some(joined));
        let bare = QueryOptionsOf::get().with_parameters_lent_anyke(&[], true);
        assert_eq!(bare.sent_parameters().as_deref(), Some(&b"_anyke"[..]));
        let plain = QueryOptionsOf::get().with_parameters_lent_anyke(stated, false);
        assert_eq!(plain.sent_parameters().as_deref(), Some(stated));
        assert_eq!(
            plain.effective_accept_replies(),
            ReplyKeyExpr::MatchingQuery
        );
    }

    /// The setters that set a lent slot in place leave the options as the builders that take the
    /// value and give it back do, slot for slot. Turned red by a setter that writes another slot or
    /// drops the flag.
    #[test]
    fn the_in_place_setters_leave_what_the_builders_leave() {
        let encoding = EncodingRef {
            packed_id: 0x0B,
            schema: Some(&b"json"[..]),
        };
        let built = QueryOptionsOf::get()
            .with_payload_lent(b"value")
            .with_encoding_ref(encoding);
        let mut set = QueryOptionsOf::get();
        set.set_payload_lent(b"value");
        set.set_encoding_ref(encoding);
        #[cfg(feature = "query-attachment")]
        let built = built.with_attachment_lent(b"att");
        #[cfg(feature = "query-attachment")]
        set.set_attachment_lent(b"att");
        #[cfg(feature = "query-selector-parameters")]
        let built = built.with_parameters_lent_anyke(b"_sn=7..", true);
        #[cfg(feature = "query-selector-parameters")]
        set.set_parameters_lent_anyke(b"_sn=7..", true);
        assert_eq!(alloc::format!("{set:?}"), alloc::format!("{built:?}"));
        assert_eq!(set.query_parts(), built.query_parts());
        assert_eq!(set.payload.as_deref(), Some(&b"value"[..]));
    }

    /// The parts a link's `get` is written from are the metadata the owned path is handed, slot
    /// for slot: for options that state nothing, a payload alone, an encoding alone, and every
    /// slot at once.
    #[test]
    fn the_query_parts_are_the_query_metadata_borrowed() {
        let mut every = QueryOptions::get()
            .with_target(QueryTarget::AllComplete)
            .with_consolidation(ConsolidationMode::Monotonic)
            .with_payload(b"value".to_vec())
            .with_encoding(EncodingHint {
                packed_id: 0x0B,
                schema: Some(b"json".to_vec()),
            })
            .with_qos(QosLevel::from_parts(
                Priority::RealTime,
                CongestionControl::Block,
                true,
            ));
        // Written past the setters, which only the builds that carry these slots have.
        every.attachment = Some(Cow::Owned(alloc::vec![1, 2]));
        every.parameters = Some(Cow::Owned(b"_time=[..]".to_vec()));
        every.source_info = Some(SourceInfo::new(&[4; 8], 3, 2));
        let cases = [
            QueryOptions::get(),
            QueryOptions::get().with_payload(b"only".to_vec()),
            QueryOptions::get().with_encoding(EncodingHint {
                packed_id: 0x0A,
                schema: None,
            }),
            every,
        ];
        for opts in &cases {
            let meta = opts.query_metadata();
            assert_eq!(
                opts.query_parts(),
                crate::query_parts::QueryParts::of_metadata(&meta),
                "{opts:?}"
            );
        }
    }

    /// A query asked with nothing stated is asked at the request default of the options' dialect,
    /// which blocks, and its Request carries that QoS, so the Final that ends it is sent blocking
    /// too and a full link holds it rather than dropping it. The CONTROL is the wire's default,
    /// which drops. Turned red by `effective_qos` reading the wire's default for an unset QoS,
    /// or by `query_metadata` or `query_parts` reading the field and not `effective_qos`.
    #[test]
    fn a_query_asked_with_default_options_blocks_and_its_request_says_so() {
        let request = QueryOptions::DIALECT.request_qos();
        assert_eq!(request.congestion(), CongestionControl::Block);
        assert_eq!(
            QosLevel::DEFAULT.congestion(),
            CongestionControl::Drop,
            "CONTROL: the wire's default drops"
        );
        let opts = QueryOptions::get();
        assert_eq!(opts.qos, None, "nothing is stated");
        assert_eq!(opts.effective_qos(), request);
        assert_eq!(opts.query_metadata().qos, Some(request));
        assert_eq!(opts.query_parts().qos, request);
        #[cfg(feature = "codec-request")]
        {
            let wire = crate::request_build::build_request_query_with_meta(
                9,
                crate::wire_key::WireKey::literal("demo/q").expect("a literal key"),
                &opts.query_metadata(),
            )
            .expect("the Request is built");
            assert_eq!(
                crate::declare_ext_qos::read_request_qos(&wire),
                request,
                "the Request carries the request default"
            );
        }
    }

    /// A query that states `Drop` is asked at `Drop`, on the Request and in the options an
    /// engine keeps of it, and a field stated alone keeps the rest of the request default. The
    /// CONTROL is the default, which the kept options leave unset. Turned red by kept options
    /// that read a stated `Drop` as the unset default, or by a setter merging into the wire's
    /// default.
    #[test]
    fn a_query_that_states_drop_is_asked_at_drop() {
        let dropped = QueryOptions::get().with_congestion_control(CongestionControl::Drop);
        assert_eq!(dropped.effective_qos(), QosLevel::DEFAULT);
        assert_eq!(dropped.query_parts().qos, QosLevel::DEFAULT);
        let kept = dropped.ask().to_owned_options();
        assert_eq!(kept.effective_qos(), QosLevel::DEFAULT, "the kept options");
        assert_eq!(
            QueryOptions::get().ask().to_owned_options().qos,
            None,
            "CONTROL: the default is kept unset"
        );
        assert_eq!(
            QueryOptions::get()
                .with_priority(Priority::RealTime)
                .effective_qos(),
            QosLevel::from_parts(Priority::RealTime, CongestionControl::Block, false),
            "a priority stated alone keeps the request's congestion"
        );
        #[cfg(feature = "codec-request")]
        {
            let wire = crate::request_build::build_request_query_with_meta(
                9,
                crate::wire_key::WireKey::literal("demo/q").expect("a literal key"),
                &dropped.query_metadata(),
            )
            .expect("the Request is built");
            assert_eq!(
                crate::declare_ext_qos::read_request_qos(&wire),
                QosLevel::DEFAULT,
                "the Request is read as one that drops"
            );
        }
    }

    /// What an engine is asked of options is what they state: the parts are theirs, the replies it
    /// accepts are read as they read them in each dialect, and the options an engine keeps past
    /// the call ask the same, with the flag in their own parameters and no report. Turned red by
    /// an ask that leaves a statement out, or by kept options that lose a slot.
    #[test]
    fn a_querys_ask_is_what_its_options_state_and_the_kept_options_ask_the_same() {
        use crate::reply_acceptance::ReplyKeyDialect;
        let mut every = QueryOptions::get()
            .with_allowed_destination(Locality::Remote)
            .with_links(LinkRestriction::only([1]).expect("one slot"))
            .with_target_peer([0xc3, 0x01])
            .with_node_fallback(crate::peer_target::NodeFallback::Groups)
            .with_expose_timestamp(false)
            .with_deadline_told(crate::reply_sink::DeadlineTold::Silent)
            .with_target(QueryTarget::AllComplete)
            .with_consolidation(ConsolidationMode::Monotonic)
            .with_timeout_ms(1_234)
            .with_payload(b"value".to_vec())
            .with_encoding(EncodingHint {
                packed_id: 0x0B,
                schema: Some(b"json".to_vec()),
            })
            .with_qos(QosLevel::from_parts(
                Priority::RealTime,
                CongestionControl::Block,
                true,
            ));
        // Written past the setters, which only the builds that carry these slots have.
        every.attachment = Some(Cow::Owned(alloc::vec![1, 2]));
        every.parameters = Some(Cow::Owned(b"_time=[..]".to_vec()));
        every.source_info = Some(SourceInfo::new(&[4; 8], 3, 2));
        let mut any_key = every.clone();
        any_key.anyke = true;
        for opts in [QueryOptions::get(), every, any_key] {
            let ask = opts.ask();
            assert_eq!(ask.parts, opts.query_parts(), "{opts:?}");
            for dialect in [ReplyKeyDialect::Zenoh, ReplyKeyDialect::Pico] {
                assert_eq!(
                    ask.parts.accepts_in(dialect),
                    opts.effective_accept_replies_in(dialect),
                    "{opts:?}"
                );
            }
            assert_eq!(ask.remote_finals(3), opts.remote_finals(3), "{opts:?}");
            let kept = ask.to_owned_options();
            // As metadata, whose parameters are in one piece: what both send.
            let (sent, keeps) = (opts.query_metadata(), kept.query_metadata());
            assert_eq!(
                crate::query_parts::QueryParts::of_metadata(&keeps),
                crate::query_parts::QueryParts::of_metadata(&sent),
                "{opts:?}"
            );
            let states = |opts: &QueryOptions| {
                (
                    opts.allowed_destination,
                    opts.links,
                    opts.target_peer,
                    opts.node_fallback,
                    opts.expose_timestamp(),
                    opts.deadline_told(),
                )
            };
            assert_eq!(states(&kept), states(&opts), "{opts:?}");
            assert!(!kept.anyke, "kept in its parameters: {opts:?}");
        }
    }

    /// A door that fills a query's slots itself states none the build composes no reading of, as
    /// options state none, and an ask given a payload keeps the encoding it states. The request
    /// QoS is the one slot options state where their caller states nothing, so the door states it
    /// too. Turned red by a slot `composed` leaves, or by a payload that drops the encoding.
    #[test]
    fn a_query_filled_by_hand_states_what_the_build_composes() {
        use crate::query_parts::{QueryAsk, QueryParts};
        let filled = QueryParts {
            target: Some(QueryTarget::All),
            consolidation: Some(ConsolidationMode::Monotonic),
            timeout_ms: 7,
            qos: QueryOptions::DIALECT.request_qos(),
            ..QueryParts::PLAIN
        }
        .composed();
        let stated = QueryOptions::get()
            .with_target(QueryTarget::All)
            .with_consolidation(ConsolidationMode::Monotonic)
            .with_timeout_ms(7);
        assert_eq!(filled, stated.query_parts());
        let json = EncodingRef {
            packed_id: 0x0A,
            schema: None,
        };
        let opts = QueryOptionsOf::get().with_encoding_ref(json);
        assert_eq!(
            opts.ask().with_payload(b"v").parts.value,
            Some((json, &b"v"[..]))
        );
        assert_eq!(
            QueryAsk::PLAIN
                .with_payload(b"v")
                .parts
                .value
                .map(|(_, payload)| payload),
            Some(&b"v"[..])
        );
    }

    /// A target is read, and carried on the wire, only where the build carries the slot
    /// (`query-target`). Elsewhere it is not read even when the field is written past the setter,
    /// so a build that cannot put a target on the wire does not select queryables by one either.
    #[test]
    fn a_pinned_target_is_read_only_where_the_build_carries_the_slot() {
        let pinned = QueryOptions::get().with_target(QueryTarget::AllComplete);
        let mut written = QueryOptions::get();
        written.target = Some(QueryTarget::AllComplete);
        let honoured = if cfg!(feature = "query-target") {
            Some(QueryTarget::AllComplete)
        } else {
            None
        };
        assert_eq!(pinned.effective_target(), honoured);
        assert_eq!(
            written.effective_target(),
            honoured,
            "the field written past the setter"
        );
        assert_eq!(
            pinned.query_metadata().target,
            honoured,
            "what goes on the wire"
        );
        assert_eq!(
            QueryOptions::get().effective_target(),
            None,
            "a get that names none"
        );
    }

    /// A timeout is honoured only where the build carries the slot (`query-timeout`), and there a
    /// get that names none waits the platform's default rather than for ever. Elsewhere no deadline
    /// is armed and none goes on the wire, whatever the field holds.
    #[test]
    fn a_timeout_is_resolved_and_carried_only_where_the_build_carries_the_slot() {
        let pinned = QueryOptions::get().with_timeout_ms(250);
        let named_none = QueryOptions::get();
        let mut written = QueryOptions::get();
        written.timeout_ms = 250;
        #[cfg(feature = "query-timeout")]
        {
            assert_eq!(pinned.effective_timeout_ms(), 250);
            assert_eq!(written.effective_timeout_ms(), 250);
            assert_eq!(named_none.effective_timeout_ms(), DEFAULT_QUERY_TIMEOUT_MS);
            assert_eq!(
                pinned.query_metadata().timeout_ms,
                250,
                "what goes on the wire"
            );
        }
        #[cfg(not(feature = "query-timeout"))]
        {
            assert_eq!(
                pinned.effective_timeout_ms(),
                0,
                "the setter stored nothing"
            );
            assert_eq!(written.effective_timeout_ms(), 0, "the field is not read");
            assert_eq!(named_none.effective_timeout_ms(), 0);
            assert_eq!(
                pinned.query_metadata().timeout_ms,
                0,
                "no timeout on the wire"
            );
        }
    }

    /// A consolidation is put on the wire and installed at the sink only where the build carries
    /// the slot (`query-consolidation`), and there a get that names none resolves to `Latest` on
    /// both. Elsewhere the wire field is elided and the sink passes every reply through.
    #[test]
    fn a_consolidation_is_put_on_the_wire_only_where_the_build_carries_the_slot() {
        let pinned = QueryOptions::get().with_consolidation(ConsolidationMode::Monotonic);
        let named_none = QueryOptions::get();
        if cfg!(feature = "query-consolidation") {
            assert_eq!(
                pinned.wire_consolidation(),
                Some(ConsolidationMode::Monotonic)
            );
            assert_eq!(
                pinned.resolved_consolidation(),
                ConsolidationMode::Monotonic
            );
            assert_eq!(
                named_none.wire_consolidation(),
                Some(ConsolidationMode::Latest)
            );
            assert_eq!(
                named_none.resolved_consolidation(),
                ConsolidationMode::Latest
            );
        } else {
            assert_eq!(pinned.wire_consolidation(), None, "the field is elided");
            assert_eq!(pinned.resolved_consolidation(), ConsolidationMode::None);
            assert_eq!(named_none.wire_consolidation(), None);
            assert_eq!(named_none.resolved_consolidation(), ConsolidationMode::None);
        }
        assert_eq!(
            pinned.query_metadata().consolidation,
            pinned.wire_consolidation(),
            "the wire carries the wire reading"
        );
    }

    /// The session's own queryables are shown the stack the query has for its loopback leg, and
    /// not the one it leaves on a link with; a query that is not instrumented shows them none.
    #[cfg(all(feature = "pubsub-ts-stack", feature = "storage-profile"))]
    #[test]
    fn the_own_queryables_are_shown_the_stack_of_the_loopback_leg() {
        use crate::ts_stack::{point, TsStack};
        let local = TsStack::new(point::SEND);
        let mut wire = TsStack::new(point::SEND | point::ROUTE);
        assert!(wire.record(point::ROUTE, alloc::vec![1], false));
        let opts = QueryOptions::get().with_ts_stack(Some(local.clone()), Some(wire.clone()));
        let own = opts
            .ask()
            .own_query(7, "demo/a")
            .expect("the options carry it");
        assert_eq!(own.record().ts_stack, Some(&local));
        assert_eq!(
            opts.query_parts().ts_stack,
            Some(&wire),
            "CONTROL: the leg on a link leaves with the wire stack"
        );
        let plain = QueryOptions::get();
        let own = plain
            .ask()
            .own_query(7, "demo/a")
            .expect("the options carry it");
        assert_eq!(own.record().ts_stack, None);
    }
}
