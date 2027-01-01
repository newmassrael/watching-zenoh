// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What one publish asks for, independent of the engine that sends it:
//! [`PublishOptions`], the facts a plain Put is sent from
//! ([`PlainPutParams`]), and the typed refusal
//! ([`PublishError`]).
//!
//! ## Why it lives here
//!
//! Every field is a type of this crate (locality, reliability, sample kind, timestamp, encoding,
//! source info, attachment, QoS), and every derivation below (the conduit band, the reliable flag,
//! the wire metadata bundle) reads only those. It lived in `wz-runtime-tokio`'s session module,
//! the first engine that published, and moved down when the pico C ABI over the cooperative
//! engine (`docs/capi-pico-on-coop-engine.md`) had to describe a publish without the tokio engine.
//! `wz-runtime-tokio` re-exports these types, so its own paths are unchanged; what stays there is
//! the loopback leg, which is that engine's.
//!
//! ## The gates are this crate's own
//!
//! Each metadata field reaches the wire only when its feature is composed (`pubsub-timestamp`,
//! `pubsub-encoding`, `pubsub-source-info`, `pubsub-attachment`, `pubsub-qos`), and the plain-put
//! lane exists only with `codec-push` and without `transport-stats` and `routing-namespace`. Those
//! are features of this crate; the runtime's features of the same names forward to them, so the
//! answer in a tokio build is the answer it always was. What a publish may state beside what it
//! sends (a set of links, a retry, the all-or-none form) is `publish-statements`'s, and a build
//! without it holds none of them ([`PublishOptions::statement`]).

#[cfg(feature = "publish-statements")]
use crate::admission_retry::AdmissionRetry;
use crate::declare_refusal::StatementNotHonoured;
#[cfg(feature = "publish-statements")]
use crate::link_restriction::LinkRestriction;
use crate::locality::Locality;
use crate::metadata::PushMetadata;
use crate::peer_target::{Target, TargetNodes};
#[cfg(feature = "pubsub-qos")]
use crate::qos::CongestionControl;
use crate::qos::Priority;
// A hint is the owned encoding the setters of a build with `pubsub-encoding` take.
#[cfg(feature = "pubsub-encoding")]
use crate::sample::EncodingHint;
use crate::sample::{
    EncodingRef, QosLevel, Reliability, SampleKind, SourceInfo, SourceRef, TimestampHint,
};
use crate::send_wire_error::SendWireError;
#[cfg(feature = "publish-statements")]
use crate::session_zid::SessionZid;

/// Options bundle for a publish. Carries the locality routing predicate
/// (`allowed_destination`), the reliability and the [`SampleKind`] discriminator that selects Put
/// vs Del dispatch.
///
/// Construct via [`PublishOptions::put`] / [`PublishOptions::del`] plus optional `with_*`
/// setters; defaults to a Put publish that fans both branches (`Locality::Any`) with
/// `Reliability::Reliable` matching zenoh-pico's `Z_RELIABILITY_DEFAULT`.
///
/// Future-additive: this struct is `#[non_exhaustive]` so later rounds can add metadata fields
/// without breaking external callers. The five R229+ metadata fields (`qos`, `attachment`,
/// `timestamp`, `encoding`, `source_info`) have since landed (R232/R233) and ARE carried on the
/// wire — the remote leg routes them through `build_push_literal_with_meta`, each foreign-proven
/// wz->pico (encoding R311y207 / timestamp y208 / attachment y209 / qos y240+y242 / source_info
/// y243). Construct through the builder API rather than struct-literal so the future-additive
/// contract holds.
#[derive(Debug, Clone, Default)]
#[non_exhaustive]
pub struct PublishOptions<'a> {
    /// Publisher-side locality predicate (zenoh-pico `allowed_destination` parameter to
    /// `_z_write`). `Any` routes to both wire and loopback branches; `Remote` to wire only;
    /// `SessionLocal` to loopback only. Default: `Any`.
    pub allowed_destination: Locality,
    /// The links the publish may be sent on (policy `entity-link-restriction`). `Any` (the
    /// default, and upstream's behaviour) sends on every link that wants the key; a restricted
    /// set sends only on the links of its slots. An engine with one link per node applies it
    /// per face; the loopback leg is not a link and is not restricted by it.
    #[cfg(feature = "publish-statements")]
    pub links: LinkRestriction,
    /// The retry the publish makes when no link had room (policy `publisher-admission-retry`).
    /// `None` (the default, and upstream's behaviour) waits for room on every link as before; a
    /// retry offers the frame without waiting and, when some link had no room, again to those
    /// links alone, each on its own (see [`AdmissionRetry`]). An engine with one link per node applies it
    /// per face; the loopback leg is not a link and has no queue to lack room in.
    #[cfg(feature = "publish-statements")]
    pub admission_retry: Option<AdmissionRetry>,
    /// Whether the publish is delivered to all of the links it reaches or to none (policy
    /// `multi-route-atomic-tx`). `false` (the default, and upstream's behaviour) sends to each
    /// link on its own terms; `true` reserves room on every link first and sends only when every
    /// link has promised some (see [`crate::atomic_tx`]). An engine with one link per node applies
    /// it per face; the loopback leg is not a link, takes no reservation and is delivered to only
    /// when every link promised room.
    #[cfg(feature = "publish-statements")]
    pub atomic_tx: bool,
    /// The one node the publish is sent to (as `targeted-query` addresses a query): `None` (the
    /// default, and upstream's behaviour) sends to every link that wants it. A publish addressed
    /// to a node goes on the link that reaches that node and on no other, to no multicast group
    /// and not to the session's own subscribers; a node no link reaches is sent nothing, and the
    /// publish is never widened to the others. The identity is the node's as the handshake gave
    /// the link ([`crate::peer_target`]). Held by value, so options kept past their call keep it.
    #[cfg(feature = "publish-statements")]
    pub target_peer: Option<SessionZid>,
    /// The nodes the publish is sent to, all of them or none (`crate::peer_target`): `None` (the
    /// default) for every node. A publish addressed to a set goes on the link of each node it
    /// names and on no other, to no multicast group, and to the session's own subscribers only
    /// where the set names the session itself; where a named node is reached by no link it may use
    /// when it is decided, it is sent to none, unless the set is a list sent to the nodes of it
    /// that are reached (`TargetNodes::reached`). Borrowed for the publish: options kept past their
    /// call keep no set ([`Self::lend_apart`]).
    #[cfg(feature = "publish-targets")]
    pub target_nodes: Option<TargetNodes<'a>>,
    /// How the publish reaches its one node ([`Self::target_peer`]) where no link it may use
    /// reaches it: `NodeFallback::Nothing` (the default, and upstream's behaviour) sends it
    /// nowhere; `NodeFallback::Groups` sends it on one multicast group whose members include the
    /// node ([`crate::peer_target::fallback_leg`]), whose other members take it too, as
    /// `NodeFallback::GroupsEveryMember` does. Read only with a node named. Held by value, so options kept past their call keep it.
    #[cfg(feature = "publish-fallback")]
    pub node_fallback: crate::peer_target::NodeFallback,
    /// The caller's report of what became of each send of the publish, link by link
    /// ([`crate::link_report`]): `None` (the default, and upstream's behaviour) reports nothing.
    /// Lent for the call: options kept past it hold none.
    #[cfg(feature = "link-report")]
    pub link_report: Option<crate::link_report::ReportRef<'a>>,
    /// The put the publish is among those left to the nodes that stand for links of its publisher, which
    /// passes over each link one of them keeps it for ([`WriteAsks::left_to_nodes`]).
    #[cfg(feature = "replay-cache")]
    pub left_to_nodes: Option<crate::after_answer::LeftPut>,
    /// The publisher the publish is made through, named by its write filter's id
    /// (`link-history-gate`): the publish is sent on no link that publisher's gate is closed on,
    /// and nowhere once the publisher is gone. `None` (the default, and upstream's behaviour) for a
    /// publish no gate holds. The key stays the caller's, lent for the call: one publisher's
    /// publish may run while another thread closes its session, which lets go of the filter.
    #[cfg(feature = "link-history-gate")]
    pub publisher: Option<u32>,
    /// Whether the publish says again what stands now, as a publisher's heartbeat does, so that it is
    /// worth nothing beside a newer one: made in the run of a periodic job, a link that holds a write
    /// still, or whose turn is another job's, may pass it over, and the job makes it again once the link
    /// has room. `false` (the default) for a publish that says something new, which no one makes again.
    pub restates: bool,
    /// Link-layer reliability hint propagated to (a) the wire frame's reliable-flag (zenoh-pico
    /// `FLAG_T_FRAME_R`) and (b) the loopback `Sample.reliability` field.
    pub reliability: Reliability,
    /// Sample discriminator. `Put` carries the caller payload; `Del` carries an empty payload
    /// (the keyexpr is the entire payload). Default: `Put`.
    pub kind: SampleKind,
    /// R232 — body-level timestamp propagated to subscribers via `Sample.timestamp`. On the
    /// loopback branch the value lands verbatim. On the wire branch (R233) it encodes into the
    /// `MsgPut`/`MsgDel` body (`gated_timestamp_field`, gated `pubsub-timestamp`; the header
    /// T-flag `0x20` rides with it) and is foreign-decoded — R311y208 proves a real zenoh-pico
    /// `z_sub_attachment` reads it (`wz_timestamp_to_pico_zsub`). `None` (default) means no
    /// timestamp attached.
    pub timestamp: Option<TimestampHint>,
    /// R232 — body-level encoding propagated to Put-kind subscribers via `Sample.encoding`.
    /// Del-kind ignores this field (zenoh-pico `_z_msg_del_t` has no encoding slot). Wire-side
    /// propagation is built (R233, `gated_encoding_field` on the Put body, gated
    /// `pubsub-encoding`) and foreign-proven — R311y207 (`wz_encoding_to_pico_zsub`,
    /// `text/plain` decoded by pico); loopback honours it from R232. Lent by a holder that keeps
    /// it for the publish (a publisher's declared encoding, `Self::with_encoding_lent`, an
    /// encoding object of a C ABI, `Self::with_encoding_ref`), or owned
    /// (`Self::with_encoding`).
    pub encoding: Option<PublishEncoding<'a>>,
    /// R232 — body-level source identification propagated to `Sample.source_info`. Cooperates
    /// with the R231 self-echo dedup: when the dispatcher fires on a wire-arrived Push whose
    /// `source_info.zid` matches the session's own zid, the dedup suppresses the duplicate fire so
    /// a `Locality::Any` publish only invokes any-locality subscribers once. Wire-side propagation
    /// is built (R233, body ext `0x01` via `build_body_extensions`, gated `pubsub-source-info`;
    /// an empty zid prefix emits no ext) and foreign-proven on BOTH the Put and Del kinds —
    /// R311y243 (`wz_source_info_to_pico_zsub`, a Put; pico decodes the (zid, eid, sn) triple and
    /// `z_sample_source_info` surfaces `eid: 66 sn: 153`) and R311y246
    /// (`wz_del_source_info_to_pico_zsub`, a Delete decoded with `with kind: 1` +
    /// `eid: 44 sn: 55`; the field feeds `del()` publishes via `build_msg_del_with_meta`). The
    /// pico getter is `Z_FEATURE_UNSTABLE_API`-gated, which the CLI build now enables. The
    /// wz-internal unit test `build_msg_put_with_meta_attaches_source_info_ext_and_sets_z_flag`
    /// still pins the byte layout. Loopback honours it from R232.
    pub source_info: Option<SourceInfo>,
    /// R232 — body-level attachment blob propagated to `Sample.attachment`. Wire-side
    /// propagation is built (R233, via `build_body_extensions`, gated `pubsub-attachment`) at the
    /// ext id of the body that carries it — `0x03` for the `put()` arm, `0x02` for the `del()`
    /// one, which is R2370's repair; this field feeds BOTH, so the single id this comment used to
    /// name was wrong for one of them and foreign-proven — R311y209
    /// (`wz_attachment_to_pico_zsub`, ze_serializer kv-pairs decoded by pico); loopback honours
    /// it from R232. Borrowed for the publish, as its payload is: the bytes are written into the
    /// slot the link lends, and a holder that keeps the options past the call keeps the bytes
    /// itself ([`Self::into_owned_parts`]).
    pub attachment: Option<&'a [u8]>,
    /// R232 — outer-level QoS metadata propagated to `Sample.qos`. zenoh-pico mirror: the Push
    /// outer `_Z_MSG_EXT_ENC_ZINT | 0x01` extension carrying priority + congestion-control +
    /// express packed into one byte. Wire-side propagation is built (R233,
    /// `build_push_outer_extensions`, gated on `pubsub-qos`; the ext is suppressed when the byte
    /// equals `QosLevel::DEFAULT`). All three sub-fields are foreign-proven: PRIORITY — R311y240
    /// (`wz_priority_to_pico_zsub`, pico `z_sample_priority`); CONGESTION + EXPRESS — R311y242
    /// (`wz_qos_congestion_express_to_pico_zsub`, pico `z_sample_congestion_control` /
    /// `z_sample_express`). Loopback honours all three from R232.
    pub qos: Option<QosLevel>,
    /// The timestamp stack the publication has for the session's own subscribers, on the loopback
    /// leg: the interceptions of the node that sends it, which the node that delivers it adds to.
    /// `None` (default) is a message that is not instrumented.
    #[cfg(feature = "pubsub-ts-stack")]
    pub ts_stack: Option<crate::ts_stack::TsStack>,
    /// The timestamp stack the publication leaves with, as extension `0x7` of the Push, when it
    /// is not the one of the loopback leg: the node records one more interception on a message
    /// it routes out. `None` is the same stack as [`Self::ts_stack`].
    #[cfg(feature = "pubsub-ts-stack")]
    pub wire_ts_stack: Option<crate::ts_stack::TsStack>,
}

/// The encoding a publish carries: read where a holder keeps it for as long as the publish runs,
/// or the options' own, which options kept past the call they were made for hold. The one carried
/// encoding of the crate, which a query's options carry too.
pub type PublishEncoding<'a> = crate::sample::CarriedEncoding<'a>;

impl<'a> PublishOptions<'a> {
    /// These options without their attachment, and the attachment they borrowed: what a holder
    /// that keeps the options past the call they were made for keeps, the bytes copied by it. An
    /// encoding they were lent is copied into what is kept.
    pub fn into_owned_parts(self) -> (PublishOptions<'static>, Option<&'a [u8]>) {
        let (mut kept, encoding, attachment) = self.apart();
        kept.encoding = encoding.map(PublishEncoding::into_owned);
        (kept, attachment)
    }

    /// These options without the parts they borrowed, and those parts: the encoding they were lent
    /// and the attachment. What a holder keeps that keeps the options past the call and holds the
    /// lent parts where they lie for as long (a C ABI's encoding object and the caller's bytes,
    /// copied into storage of its own): nothing is copied here. An encoding the options own stays
    /// in what is kept, since it is theirs and no holder's.
    pub fn into_kept_parts(
        self,
    ) -> (
        PublishOptions<'static>,
        Option<EncodingRef<'a>>,
        Option<&'a [u8]>,
    ) {
        let (mut kept, encoding, attachment) = self.apart();
        let lent = match encoding {
            Some(PublishEncoding::Lent(lent)) => Some(lent),
            Some(PublishEncoding::Owned(owned)) => {
                kept.encoding = Some(PublishEncoding::Owned(owned));
                None
            }
            None => None,
        };
        (kept, lent, attachment)
    }

    /// These options with neither an encoding nor an attachment, copied, and the two read where they
    /// lie: the encoding, the options' own or one they were lent, and the attachment. What a holder
    /// takes that keeps the options past the call in room of its own, copying the encoding and the
    /// attachment into it: nothing is allocated, since no field the copy keeps holds the heap and
    /// an owned encoding is read rather than cloned. The copy holds no set of nodes, which the
    /// options only borrow: a holder keeps no publish that states one.
    pub fn lend_apart(
        &self,
    ) -> (
        PublishOptions<'static>,
        Option<EncodingRef<'_>>,
        Option<&'a [u8]>,
    ) {
        let kept = PublishOptions {
            allowed_destination: self.allowed_destination,
            #[cfg(feature = "publish-statements")]
            links: self.links,
            #[cfg(feature = "publish-statements")]
            admission_retry: self.admission_retry,
            #[cfg(feature = "publish-statements")]
            atomic_tx: self.atomic_tx,
            #[cfg(feature = "publish-statements")]
            target_peer: self.target_peer,
            #[cfg(feature = "publish-targets")]
            target_nodes: None,
            #[cfg(feature = "publish-fallback")]
            node_fallback: self.node_fallback,
            #[cfg(feature = "link-report")]
            link_report: None,
            #[cfg(feature = "replay-cache")]
            left_to_nodes: self.left_to_nodes,
            #[cfg(feature = "link-history-gate")]
            publisher: self.publisher,
            restates: self.restates,
            reliability: self.reliability,
            kind: self.kind,
            timestamp: self.timestamp.clone(),
            encoding: None,
            source_info: self.source_info.clone(),
            attachment: None,
            qos: self.qos,
            #[cfg(feature = "pubsub-ts-stack")]
            ts_stack: self.ts_stack.clone(),
            #[cfg(feature = "pubsub-ts-stack")]
            wire_ts_stack: self.wire_ts_stack.clone(),
        };
        let encoding = self.encoding.as_ref().map(|encoding| encoding.view());
        (kept, encoding, self.attachment)
    }

    /// These options with neither an encoding nor an attachment, and the two apart: the one split
    /// both ways of keeping options past their call make.
    fn apart(
        self,
    ) -> (
        PublishOptions<'static>,
        Option<PublishEncoding<'a>>,
        Option<&'a [u8]>,
    ) {
        let Self {
            allowed_destination,
            #[cfg(feature = "publish-statements")]
            links,
            #[cfg(feature = "publish-statements")]
            admission_retry,
            #[cfg(feature = "publish-statements")]
            atomic_tx,
            #[cfg(feature = "publish-statements")]
            target_peer,
            #[cfg(feature = "publish-targets")]
                target_nodes: _,
            #[cfg(feature = "publish-fallback")]
            node_fallback,
            #[cfg(feature = "link-report")]
                link_report: _,
            #[cfg(feature = "replay-cache")]
            left_to_nodes,
            #[cfg(feature = "link-history-gate")]
            publisher,
            restates,
            reliability,
            kind,
            timestamp,
            encoding,
            source_info,
            attachment,
            qos,
            #[cfg(feature = "pubsub-ts-stack")]
            ts_stack,
            #[cfg(feature = "pubsub-ts-stack")]
            wire_ts_stack,
        } = self;
        (
            PublishOptions {
                allowed_destination,
                #[cfg(feature = "publish-statements")]
                links,
                #[cfg(feature = "publish-statements")]
                admission_retry,
                #[cfg(feature = "publish-statements")]
                atomic_tx,
                #[cfg(feature = "publish-statements")]
                target_peer,
                #[cfg(feature = "publish-targets")]
                target_nodes: None,
                #[cfg(feature = "publish-fallback")]
                node_fallback,
                #[cfg(feature = "link-report")]
                link_report: None,
                #[cfg(feature = "replay-cache")]
                left_to_nodes,
                #[cfg(feature = "link-history-gate")]
                publisher,
                restates,
                reliability,
                kind,
                timestamp,
                encoding: None,
                source_info,
                attachment: None,
                qos,
                #[cfg(feature = "pubsub-ts-stack")]
                ts_stack,
                #[cfg(feature = "pubsub-ts-stack")]
                wire_ts_stack,
            },
            encoding,
            attachment,
        )
    }

    /// Default Put-kind options: `allowed_destination = Any`, `reliability = Reliable`.
    pub fn put() -> Self {
        Self::default()
    }

    /// Default Del-kind options: `allowed_destination = Any`, `reliability = Reliable`,
    /// `kind = Del`. The payload argument to a publish is ignored for Del kind (zenoh-pico
    /// `_z_n_msg_make_push_del` does not carry payload).
    pub fn del() -> Self {
        Self {
            kind: SampleKind::Del,
            ..Self::default()
        }
    }

    /// Pin the publisher-side locality predicate.
    pub fn with_locality(mut self, locality: Locality) -> Self {
        self.allowed_destination = locality;
        self
    }

    /// Limit the publish to the links of `links`.
    #[cfg(feature = "publish-statements")]
    pub fn with_links(mut self, links: LinkRestriction) -> Self {
        self.links = links;
        self
    }

    /// Make the publish retry as `retry` says when no link had room. A session whose
    /// `publisher-admission-retry` policy is off refuses it where the engine reads it
    /// ([`crate::admission_retry::admit_by`]).
    #[cfg(feature = "publish-statements")]
    pub fn with_admission_retry(mut self, retry: AdmissionRetry) -> Self {
        self.admission_retry = Some(retry);
        self
    }

    /// Make the publish reach all of its links or none. A session whose `multi-route-atomic-tx`
    /// policy is off refuses it where the engine reads it
    /// ([`crate::atomic_tx::admit_by`]).
    #[cfg(feature = "publish-statements")]
    pub fn with_atomic_tx(mut self) -> Self {
        self.atomic_tx = true;
        self
    }

    /// Whether the publish states a set of links (`with_links`): never in a build without
    /// `publish-statements`, whose options hold none, so an engine reads it whatever the build.
    #[inline(always)]
    pub fn states_links(&self) -> bool {
        #[cfg(feature = "publish-statements")]
        {
            self.links.is_restricted()
        }
        #[cfg(not(feature = "publish-statements"))]
        {
            false
        }
    }

    /// Whether the publish states a retry (`with_admission_retry`): never in a build without
    /// `publish-statements`, whose options hold none, so an engine reads it whatever the build.
    #[inline(always)]
    pub fn states_admission_retry(&self) -> bool {
        #[cfg(feature = "publish-statements")]
        {
            self.admission_retry.is_some()
        }
        #[cfg(not(feature = "publish-statements"))]
        {
            false
        }
    }

    /// Whether the publish states the all-or-none form (`with_atomic_tx`): never in a build
    /// without `publish-statements`, whose options hold none, so an engine reads it whatever the
    /// build.
    #[inline(always)]
    pub fn states_atomic_tx(&self) -> bool {
        #[cfg(feature = "publish-statements")]
        {
            self.atomic_tx
        }
        #[cfg(not(feature = "publish-statements"))]
        {
            false
        }
    }

    /// Address the publish to the node `zid` names alone ([`Self::target_peer()`]). The entry point
    /// admits it by the session's policy before it reaches an engine, and an engine that cannot
    /// send to one node refuses it by name.
    #[cfg(feature = "publish-statements")]
    pub fn with_target_peer(mut self, zid: SessionZid) -> Self {
        self.target_peer = Some(zid);
        self
    }

    /// Address the publish to the nodes `nodes` names, all of them or none, or those reached
    /// ([`Self::target_nodes()`]). The entry point admits it by the session's policy before it
    /// reaches an engine, and an engine that cannot send to a set refuses it by name.
    #[cfg(feature = "publish-targets")]
    pub fn with_target_nodes(mut self, nodes: TargetNodes<'a>) -> Self {
        self.target_nodes = Some(nodes);
        self
    }

    /// The nodes the publish is addressed to, all of them or none, or those reached; `None` for every node: always
    /// `None` in a build without `publish-targets`, which holds no set, so an engine reads it
    /// whatever the build.
    #[inline(always)]
    pub fn target_nodes(&self) -> Option<TargetNodes<'a>> {
        #[cfg(feature = "publish-targets")]
        {
            self.target_nodes
        }
        #[cfg(not(feature = "publish-targets"))]
        {
            None
        }
    }

    /// Who the publish is addressed to ([`Target`]): its set of nodes where it states one, else
    /// its one node, else every node.
    pub fn target(&self) -> Target<'_> {
        if let Some(nodes) = self.target_nodes() {
            return Target::Nodes(nodes);
        }
        self.target_peer().map_or(Target::Every, Target::Node)
    }

    /// The one node the publish is addressed to, `None` for every node: always `None` in a build
    /// without `publish-statements`, which holds no target, so an engine reads it whatever the
    /// build.
    #[inline]
    pub fn target_peer(&self) -> Option<&[u8]> {
        #[cfg(feature = "publish-statements")]
        {
            self.target_peer.as_ref().map(SessionZid::as_slice)
        }
        #[cfg(not(feature = "publish-statements"))]
        {
            None
        }
    }

    /// Have the publish, addressed to one node, reach that node as `fallback` says where no link it
    /// may use reaches it ([`Self::node_fallback()`]). The entry point admits it with the node, by
    /// the session's `targeted-publication` policy, and an engine that cannot send it so refuses it
    /// by name.
    #[cfg(feature = "publish-fallback")]
    pub fn with_node_fallback(mut self, fallback: crate::peer_target::NodeFallback) -> Self {
        self.node_fallback = fallback;
        self
    }

    /// How the publish reaches its one node where no link it may use does: what
    /// [`Self::with_node_fallback`] stated for a publish addressed to one node, and
    /// [`NodeFallback::Nothing`](crate::peer_target::NodeFallback::Nothing) for one addressed to
    /// every node or to a set of nodes, and in a build without `publish-fallback`, whose options hold
    /// no fallback, so an engine reads it whatever the build.
    #[inline]
    pub fn node_fallback(&self) -> crate::peer_target::NodeFallback {
        #[cfg(feature = "publish-fallback")]
        if self.target_nodes().is_none() && self.target_peer.is_some() {
            return self.node_fallback;
        }
        crate::peer_target::NodeFallback::Nothing
    }

    /// Make the publish through the publisher that holds write filter `filter`, so it goes on each
    /// link by that publisher's gate ([`Self::publisher`]).
    #[cfg(feature = "link-history-gate")]
    pub fn with_publisher(mut self, filter: u32) -> Self {
        self.publisher = Some(filter);
        self
    }

    /// Whether the publish names the publisher it is made through: never in a build without
    /// `link-history-gate`, whose options hold none.
    #[cfg(feature = "codec-push")]
    #[inline]
    fn names_publisher(&self) -> bool {
        #[cfg(feature = "link-history-gate")]
        {
            self.publisher.is_some()
        }
        #[cfg(not(feature = "link-history-gate"))]
        {
            false
        }
    }

    /// Have the engine note in `report` what became of each send of the publish, link by link.
    #[cfg(feature = "link-report")]
    pub fn with_link_report(mut self, report: &'a impl crate::link_report::LinkReport) -> Self {
        self.link_report = Some(crate::link_report::ReportRef::of(report));
        self
    }

    /// Whether the publish states a report of its sends, link by link: never in a build without
    /// `link-report`, whose options hold none. What an engine that cannot say what became of a
    /// send link by link refuses by name.
    #[inline]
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

    /// Whether the publish is refused for the report of its sends it states, by an engine that
    /// reports none of it, whether or not its legs are `noted`: a report its caller asked refuses it,
    /// and one the publish goes on without does not (`LinkReport::goes_without`).
    #[inline]
    pub fn report_refused(&self, noted: bool) -> bool {
        #[cfg(feature = "link-report")]
        {
            self.link_report
                .is_some_and(|report| !report.goes_without(noted))
        }
        #[cfg(not(feature = "link-report"))]
        {
            let _ = (self, noted);
            false
        }
    }

    /// Pin the reliability hint.
    pub fn with_reliability(mut self, reliability: Reliability) -> Self {
        self.reliability = reliability;
        self
    }

    /// Pin the Sample kind.
    pub fn with_kind(mut self, kind: SampleKind) -> Self {
        self.kind = kind;
        self
    }

    /// R232 — attach a body-level timestamp. The loopback branch propagates this into
    /// `Sample.timestamp` for the subscriber callback; the wire branch encodes it into the
    /// Put/Del body (R233, foreign-proven R311y208).
    // R311fx — gated on `pubsub-timestamp` (wire-data helper, mirrors `with_attachment`): the
    // send-side encode elides the timestamp when the feature is off, so offering the setter would
    // silently drop it. The `timestamp` field stays (struct stability); only the populator gates.
    #[cfg(feature = "pubsub-timestamp")]
    pub fn with_timestamp(mut self, timestamp: TimestampHint) -> Self {
        self.set_timestamp(timestamp);
        self
    }

    /// [`Self::with_timestamp`] on options in place.
    #[cfg(feature = "pubsub-timestamp")]
    pub fn set_timestamp(&mut self, timestamp: TimestampHint) {
        self.timestamp = Some(timestamp);
    }

    /// R232 — attach a body-level encoding (Put kind only; Del kind ignores the field per
    /// zenoh-pico `_z_msg_del_t` layout).
    ///
    /// Gated on `pubsub-encoding` (wire-data helper, mirrors `with_timestamp` /
    /// `with_attachment`): the send-side encode (`gated_encoding_field` in
    /// build_msg_put_with_meta) omits the inline encoding field + `_Z_FLAG_Z_P_E` header bit when
    /// the feature is off, so offering the setter would silently drop it. The `encoding` field
    /// stays (struct stability); only the populator gates.
    #[cfg(feature = "pubsub-encoding")]
    pub fn with_encoding(mut self, encoding: EncodingHint) -> Self {
        self.encoding = Some(PublishEncoding::Owned(encoding));
        self
    }

    /// [`Self::with_encoding`] with an encoding its holder keeps for as long as the publish runs:
    /// a publisher's declared encoding is lent to each put that names none, and copied nowhere.
    #[cfg(feature = "pubsub-encoding")]
    pub fn with_encoding_lent(mut self, encoding: &'a EncodingHint) -> Self {
        self.encoding = Some(PublishEncoding::Lent(encoding.view()));
        self
    }

    /// [`Self::with_encoding`] with an encoding read where its holder keeps it for as long as the
    /// publish runs, whatever holds it: an encoding object a program moved into the call is sent
    /// from its own bytes, and nothing is allocated for it.
    #[cfg(feature = "pubsub-encoding")]
    pub fn with_encoding_ref(mut self, encoding: EncodingRef<'a>) -> Self {
        self.set_encoding_ref(encoding);
        self
    }

    /// [`Self::with_encoding_ref`] on options in place.
    #[cfg(feature = "pubsub-encoding")]
    pub fn set_encoding_ref(&mut self, encoding: EncodingRef<'a>) {
        self.encoding = Some(PublishEncoding::Lent(encoding));
    }

    /// R232 — attach a body-level source identification. Pairs with the R231 self-echo dedup:
    /// when the wire receives a publish whose `source_info.zid` matches the session's own zid,
    /// the dispatch suppresses to avoid double-firing local subscribers in mesh / router-echo
    /// topologies.
    ///
    /// Gated on `pubsub-source-info` (wire-data helper, mirrors `with_attachment` /
    /// `with_timestamp`): the send-side encode (`build_body_extensions`) omits the source_info
    /// ext when the feature is off, so offering the setter would silently drop it. The
    /// `source_info` field stays (struct stability); only the populator gates.
    #[cfg(feature = "pubsub-source-info")]
    pub fn with_source_info(mut self, source_info: SourceInfo) -> Self {
        self.set_source_info(source_info);
        self
    }

    /// [`Self::with_source_info`] on options in place.
    #[cfg(feature = "pubsub-source-info")]
    pub fn set_source_info(&mut self, source_info: SourceInfo) {
        self.source_info = Some(source_info);
    }

    /// R232 — attach a body-level attachment blob. Gated on `pubsub-attachment` (wire-data
    /// helper): without it the wire + loopback encode paths carry no attachment, so offering the
    /// setter would silently drop the blob. The `attachment` field itself stays (struct
    /// stability); only the populator gates.
    #[cfg(feature = "pubsub-attachment")]
    pub fn with_attachment(mut self, attachment: &'a [u8]) -> Self {
        self.set_attachment(attachment);
        self
    }

    /// [`Self::with_attachment`] on options in place.
    #[cfg(feature = "pubsub-attachment")]
    pub fn set_attachment(&mut self, attachment: &'a [u8]) {
        self.attachment = Some(attachment);
    }

    /// R232 — attach outer-level QoS metadata (priority / congestion control / express byte).
    /// Mirrors zenoh-pico's `_Z_MSG_EXT_ENC_ZINT | 0x01` Push outer extension.
    ///
    /// R311y307 — gated on `pubsub-qos`, the ONE compile unit for the Push QoS ext: the single
    /// outer-ext byte packs priority / congestion / express, so they compose together or not at
    /// all. Feature-off, the send-side emits no QoS ext and the subscriber-side decode projects
    /// `Sample.qos = None`, so offering the setter would silently drop the byte. The `qos` field
    /// stays (struct stability); only the populator gates.
    ///
    /// Before y307 this was gated on the UNION `any(pubsub-priority, pubsub-congestion-control,
    /// pubsub-express)` while each sibling's per-field setter gated on itself — so composing any
    /// ONE of the three handed the caller this whole-byte setter and put all three sub-fields on
    /// the wire, falsifying each sibling's "without it the sub-field cannot ride the wire" claim
    /// in every mixed subset.
    #[cfg(feature = "pubsub-qos")]
    pub fn with_qos(mut self, qos: QosLevel) -> Self {
        self.qos = Some(qos);
        self
    }

    /// Give the publication the timestamp stack `local` for the session's own subscribers and
    /// `wire` for the Push that leaves (`None` for the same stack as `local`), so that the nodes it
    /// crosses record on it. `None` for both is a message that is not instrumented.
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

    /// R311y-item3 — set the typed [`Priority`] as the SINGLE priority source for the publish.
    /// Merges `p` into the priority sub-field (low 3 bits) of the packed QoS byte, PRESERVING any
    /// congestion (bit 3) / express (bit 4) bits a prior [`with_qos`](Self::with_qos) attached.
    /// This one value then drives EVERY leg — the app-observable Push qos ext + loopback
    /// `Sample.priority` (via `qos`, R232/R311y226) AND the transport frame conduit band (the
    /// engine reads it back through [`priority_band`](Self::priority_band), R311y232) — closing
    /// the y226/y232 two-input split where a caller had to set `with_qos` AND call `publish_qos`
    /// with matching bands. One `with_priority` cannot diverge, mirroring zenoh's single
    /// `QoSType` (`resolve_put`) and the already-unified peer path
    /// (`RouterForwarder::publish_qos` in `wz-runtime-tokio`).
    ///
    /// R311y307 — gated on `pubsub-qos` (the QoS-ext compile unit), NOT on a per-field
    /// `pubsub-priority` gate. The three sub-fields share ONE packed byte, one ext, one encode
    /// gate and one decode gate, and the app-facing `Sample` carries a single `Option<QosLevel>`
    /// in which a per-field "absent" is unrepresentable — so priority is not separately
    /// gateable. `pubsub-priority` survives as an ALIAS composing `pubsub-qos` (catalog atom,
    /// reserved + FOUNDATIONAL); this setter is its runtime knob.
    ///
    /// The pre-y307 doc claimed "without `pubsub-priority` the priority sub-field cannot ride
    /// the wire". That was FALSE in every mixed subset: [`with_qos`](Self::with_qos) gated on the
    /// sibling UNION and [`QosLevel::from_parts`] is ungated, so composing `pubsub-express` alone
    /// was enough to put priority bits on the wire. Without `pubsub-qos` the claim is now
    /// structurally true — there is no QoS encode path at all.
    ///
    /// A `pubsub-qos`-off build still drives the transport conduit band (the tokio engine's
    /// `Session::publish_qos`): the band is the independent `transport-qos` axis (`sn.rs`
    /// per-priority `RxSn` conduits), deliberately NOT gated here.
    ///
    /// R311y255 — the bit surgery moved to [`QosLevel::with_priority`]: this setter open-coded the
    /// `& !0x07` priority mask, which quietly falsified [`QosLevel::from_parts`]'s "the layout
    /// lives once" claim. It now merges through the SSOT, and its congestion / express siblings
    /// below do the same.
    #[cfg(feature = "pubsub-qos")]
    pub fn with_priority(mut self, p: Priority) -> Self {
        self.set_priority(p);
        self
    }

    /// [`Self::with_priority`] on options in place: a caller that builds its options where they
    /// lie sets each knob without moving the whole value through every setter.
    #[cfg(feature = "pubsub-qos")]
    pub fn set_priority(&mut self, p: Priority) {
        self.qos = Some(self.qos_base().with_priority(p));
    }

    /// R311y255 — set the typed [`CongestionControl`] for the publish, merging it into the
    /// `nodrop` bit (3) of the packed QoS byte and PRESERVING any priority / express bits a prior
    /// setter attached. The congestion sibling of [`with_priority`](Self::with_priority): both
    /// ride the SAME single outer-ext byte, and congestion is already foreign-proven end-to-end —
    /// R311y242 (`wz_qos_congestion_express_to_pico_zsub`) has a real zenoh-pico subscriber decode
    /// it off the wire.
    ///
    /// Before y255 this knob existed on the WIRE and was proven, but had no typed entry point: a
    /// caller wanting `Block` had to hand-assemble the whole byte via
    /// `with_qos(QosLevel::from_parts(..))`, which forces them to restate the priority and express
    /// they did not want to change. That asymmetry (a typed `with_priority` but no typed
    /// congestion / express) is what this closes.
    ///
    /// R311y307 — gated on `pubsub-qos`, the shared QoS-ext compile unit (see
    /// [`with_priority`](Self::with_priority) for why the three sub-fields are not separately
    /// gateable). `pubsub-congestion-control` survives as an alias composing it. The pre-y307
    /// "without it the bit cannot ride the wire" claim was false in mixed subsets.
    #[cfg(feature = "pubsub-qos")]
    pub fn with_congestion_control(mut self, c: CongestionControl) -> Self {
        self.set_congestion_control(c);
        self
    }

    /// [`Self::with_congestion_control`] on options in place.
    #[cfg(feature = "pubsub-qos")]
    pub fn set_congestion_control(&mut self, c: CongestionControl) {
        self.qos = Some(self.qos_base().with_congestion(c));
    }

    /// R311y255 — set the express flag for the publish, merging it into bit 4 of the packed QoS
    /// byte and PRESERVING any priority / congestion bits. The express sibling of
    /// [`with_priority`](Self::with_priority) /
    /// [`with_congestion_control`](Self::with_congestion_control); also foreign-proven by
    /// R311y242.
    ///
    /// R311y307 — gated on `pubsub-qos`, the shared QoS-ext compile unit (see
    /// [`with_priority`](Self::with_priority)); `pubsub-express` survives as an alias composing
    /// it.
    #[cfg(feature = "pubsub-qos")]
    pub fn with_express(mut self, express: bool) -> Self {
        self.set_express(express);
        self
    }

    /// [`Self::with_express`] on options in place.
    #[cfg(feature = "pubsub-qos")]
    pub fn set_express(&mut self, express: bool) {
        self.qos = Some(self.qos_base().with_express(express));
    }

    /// R311y255 — the base byte the three per-field QoS setters merge into: the QoS already
    /// attached by a prior setter, else the wire-DEFAULT ([`QosLevel::DEFAULT`] = 0x05 = Data /
    /// Drop / no-express) so the sub-fields the caller did NOT set match a DEFAULT publish rather
    /// than a zeroed `Control`-priority byte (`QosLevel::default()`, raw 0 — the trap R311y226
    /// named).
    ///
    /// Gated on the union of the three, matching the setters that call it.
    #[cfg(feature = "pubsub-qos")]
    fn qos_base(&self) -> QosLevel {
        self.qos.unwrap_or(QosLevel::DEFAULT)
    }

    /// R311y-item3 — the transport frame conduit band derived from the SINGLE priority source
    /// [`qos`](Self::qos): the priority sub-field of the packed byte, or [`Priority::DEFAULT`]
    /// when no QoS was attached. An engine reads this back so a `with_priority` (or raw
    /// `with_qos`) publish rides the matching per-priority conduit — the SAME value the app
    /// observes via `Sample.priority`, never a second source.
    ///
    /// Ungated: it reads only the always-present `qos` field plus the no_std value types
    /// [`QosLevel::priority`] / [`Priority`], so it compiles on every profile. A build without
    /// the `transport-qos` conduit split clamps the band back to DEFAULT downstream, so deriving it
    /// here is inert there.
    pub fn priority_band(&self) -> Priority {
        self.qos.map(|q| q.priority()).unwrap_or(Priority::DEFAULT)
    }

    /// Translate [`Reliability`] into the bool flag the `send_push_*` outbound API expects (it
    /// predates the typed enum), so an engine does the conversion in exactly one place.
    pub fn reliable_bool(&self) -> bool {
        matches!(self.reliability, Reliability::Reliable)
    }

    /// R233 — extract the wire-encoder-facing metadata bundle so an engine can hand it to the
    /// Push builder without the lower module learning about [`Locality`] / [`Reliability`] /
    /// [`SampleKind`] (those stay on the dispatch-time surface). The timestamp, the encoding and the
    /// attachment are lent from these options; only a timestamp stack, in a build that has one, is
    /// copied.
    ///
    /// R311y309 — every field is threaded through its OWN gate. The wire ENCODER already drops
    /// an un-composed field at its SSOT gate-point, so gating here is redundant for the bytes —
    /// but NOT for `qos`, and that is the point. [`PushMetadata`] is itself a consumer surface:
    /// `PushMetadata::is_express` reads the copied `qos` UNGATED, and the tokio engine feeds it to
    /// `send_network_message_qos`, where the `transport-batching` seam drains the open batch
    /// window immediately. So with `pubsub-qos` OFF, a `qos` written through the pub field
    /// produced NO wire QoS byte (correct) yet still changed the Frame count and SN sequence on
    /// the wire (wrong) — a wire-observable effect of an un-composed feature.
    ///
    /// The bundle is also what an engine's loopback leg surfaces, so the loopback carries
    /// exactly the fields the wire would compose (R311y308).
    ///
    /// `priority_band` deliberately still reads `self.qos` ungated — that is the independent
    /// `transport-qos` conduit axis (R311y307), whose real gate is the runtime-negotiated
    /// `is_qos()`, not a compile feature.
    // Out of line: the publish, its hand-off and the plain-put check each ask it, and inlined it
    // spread into every door that declares a publisher.
    #[inline(never)]
    pub fn push_metadata(&self) -> PushMetadata<'_> {
        PushMetadata {
            #[cfg(feature = "pubsub-ts-stack")]
            ts_stack: self.wire_ts_stack.clone().or_else(|| self.ts_stack.clone()),
            ..gated_metadata(
                self.timestamp.as_ref(),
                self.encoding.as_ref().map(PublishEncoding::view),
                self.source_info.as_ref(),
                self.attachment,
                gated_qos(self.qos),
            )
        }
    }

    /// The record a publish on `keyexpr` of `payload` hands the session's OWN subscribers
    /// (`vendor/zenoh-pico/src/session/loopback.c` @ `_z_session_deliver_push_locally`):
    /// a Put or a Del on the key, with every metadata field the options carry. Every part is a
    /// borrow of the call's key and payload or of these options, so handing it to the subscribers
    /// takes nothing from the heap: a subscriber that keeps the sample copies what it keeps
    /// ([`crate::sample::Sample::from_record`]), as it keeps a peer's. Shared by every engine's
    /// loopback leg, so the loopback carries what the wire would compose and no engine decides it
    /// for itself.
    ///
    /// Every field flows through the feature gate [`Self::push_metadata`] reads it through, the
    /// bundle the wire leg reads, so the two legs cannot gate a field differently (R311y308).
    /// Encoding is Put-only on the wire (a Del has no slot for it, as zenoh-pico's
    /// `_z_msg_del_t` has none), so a Del's loopback record has none either, and no payload.
    /// The timestamp stack is the loopback leg's, not the wire's: the session's own subscribers
    /// are not reached through the routing of the node.
    pub fn loopback_record<'r>(
        &'r self,
        keyexpr: &'r str,
        payload: &'r [u8],
    ) -> crate::sink::SampleRef<'r> {
        let put = self.kind == SampleKind::Put;
        crate::sink::SampleRef {
            timestamp: gated_timestamp(self.timestamp.as_ref())
                .map(|timestamp| (timestamp.time, timestamp.zid.as_slice())),
            encoding: gated_encoding(self.encoding.as_ref().map(PublishEncoding::view))
                .filter(|_| put)
                .map(|encoding| (encoding.packed_id, encoding.schema)),
            source_info: gated_source_info_lent(self.source_info.as_ref().map(SourceInfo::view)),
            attachment: gated_attachment(self.attachment),
            qos: gated_qos(self.qos),
            #[cfg(feature = "pubsub-ts-stack")]
            ts_stack: self.ts_stack.as_ref(),
            ..crate::sink::SampleRef::new(
                keyexpr,
                if put { payload } else { &[] },
                self.kind,
                self.reliability,
            )
        }
    }

    /// [`Self::loopback_record`] for a payload held in a shared value the caller owns, such as a
    /// chunk of shared memory as its subscribers view it: a subscriber that keeps the sample takes
    /// a second reference to the value rather than a copy of its bytes.
    pub fn loopback_record_shared<'r>(
        &'r self,
        keyexpr: &'r str,
        payload: &'r crate::link::RxBytes,
    ) -> crate::sink::SampleRef<'r> {
        crate::sink::SampleRef {
            payload_shared: Some(payload),
            ..self.loopback_record(keyexpr, payload)
        }
    }

    /// The sample [`Self::loopback_record`] hands the session's own subscribers, kept whole: for
    /// a leg that hands its subscribers an owned sample.
    pub fn loopback_sample(&self, keyexpr: &str, payload: &[u8]) -> crate::sample::Sample {
        crate::sample::Sample::from_record(&self.loopback_record(keyexpr, payload))
    }

    /// What a Put needs to be sent when it is plain apart from its QoS, worked out once: a holder
    /// of options that stay the same for a stream of messages (a declared publisher) keeps the
    /// answer and sends each message with the engine's plain declared publish, without cloning
    /// these options and reading them again per message.
    ///
    /// `None` when the options are not a plain Put (a Del, a timestamp, an encoding, a source, an
    /// attachment, a retry for a link with no room, a reservation on every link, a limit to some
    /// links), which then take
    /// the general publish. The answer holds the same facts the general publish derives from the options
    /// (`reliable_bool`, the express flag, `priority_band`), by the same code.
    ///
    /// Also `None` in a build with no Push codec, which sends no Put at all ([`SENDS_PLAIN_PUTS`]).
    /// Nothing else about the build decides it: what can stop a plain Put is a fact about the
    /// session that sends it, asked where it is sent. A session that judges its puts (the tokio
    /// engine's `Session::egress_policy_active`) or rewrites their keys (a routing namespace,
    /// `SessionLinkActions::send_plain_put_qos` answering `None`) sends
    /// the owned message; the network counters count a plain Put as its owned message, so a build
    /// that keeps them sends it plain too.
    pub fn plain_put_params(&self) -> Option<PlainPutParams> {
        #[cfg(feature = "codec-push")]
        {
            // The plain lane sends each frame with a wait for room and knows neither a retry nor
            // a reservation, and it writes to every face without reading which link a face is, so
            // a publish limited to some links would reach the others. It tells its caller nothing of
            // a link apart, so a publish that asks for a report of its sends takes the general one,
            // and one whose publisher may be gated on a link.
            if self.kind != SampleKind::Put
                || self.statement().is_some()
                || self.states_link_report()
                || self.names_publisher()
            {
                return None;
            }
            if !self.push_metadata().is_plain_apart_from_qos() {
                return None;
            }
            PlainPutParams::of_qos(self.allowed_destination, self.reliable_bool(), self.qos)
        }
        #[cfg(not(feature = "codec-push"))]
        {
            None
        }
    }

    /// The first statement these options make beside what they send, in the order a set of
    /// links, a retry, the all-or-none form, a target node, a set of nodes: `None` for a publish
    /// that states none, as the defaults do. What an engine that honours none of them refuses a
    /// publish by, and what keeps a publish off the plain lane ([`Self::plain_put_params`]).
    #[cfg(feature = "publish-statements")]
    pub fn statement(&self) -> Option<StatementNotHonoured> {
        if self.links.is_restricted() {
            Some(StatementNotHonoured::Links)
        } else if self.admission_retry.is_some() {
            Some(StatementNotHonoured::AdmissionRetry)
        } else if self.atomic_tx {
            Some(StatementNotHonoured::AtomicTx)
        } else if self.target_peer.is_some() {
            Some(StatementNotHonoured::TargetPeer)
        } else {
            #[cfg(feature = "publish-targets")]
            if self.target_nodes.is_some() {
                return Some(StatementNotHonoured::TargetNodes);
            }
            None
        }
    }

    /// A build without `publish-statements` holds none of the statements, so no publish states
    /// one, and what reads the answer is left with nothing to test.
    #[cfg(not(feature = "publish-statements"))]
    #[inline(always)]
    pub fn statement(&self) -> Option<StatementNotHonoured> {
        None
    }
}

/// Whether this build sends a plain Put from borrowed bytes, which is the one answer
/// [`PublishOptions::plain_put_params`] gives for a plain Put in it: `Some` when this is `true`,
/// `None` when it is `false`. It is the build's Push codec and nothing more; a session that may
/// not send a given Put plain says so when it is asked to send it. A holder of the answer in a
/// crate that does not see this crate's features (the engine of the C ABIs, whose tests exercise
/// the plain lane) reads the build from here and not from a `cfg` of its own, which would be a
/// second copy of the condition.
pub const SENDS_PLAIN_PUTS: bool = cfg!(feature = "codec-push");

/// How a publication is sent (`session_actions::SessionLinkActions::send_plain_put_qos` and its
/// twins): on the reliable or the best-effort channel of `priority`'s conduit, and flushed at once
/// when `express`, past the batching window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SendAs {
    /// The reliable channel, or the best-effort one.
    pub reliable: bool,
    /// Sent at once, past the batching window.
    pub express: bool,
    /// The conduit's priority.
    pub priority: Priority,
}

impl SendAs {
    /// On `priority`'s conduit, for a sender that states its express flag in the message's own `qos`
    /// alone.
    pub const fn by_qos(qos: crate::sample::QosLevel, reliable: bool, priority: Priority) -> Self {
        Self {
            reliable,
            express: qos.is_express(),
            priority,
        }
    }
}

/// What a write of a declared entity brings of its own where all of it follows the key: its kind and
/// the fields of its body. None of it says where the write goes or how it rides, which are the
/// entity's, so a write that brings this alone is sent the way one that brings nothing is.
#[derive(Debug, Clone)]
pub struct WriteBody<'a> {
    /// A Put or a Del.
    pub kind: SampleKind,
    /// As [`PublishOptions::timestamp`].
    pub timestamp: Option<TimestampHint>,
    /// As [`PublishOptions::encoding`]; a Del's is not written.
    pub encoding: Option<EncodingRef<'a>>,
    /// As [`PublishOptions::source_info`].
    pub source_info: Option<SourceInfo>,
    /// As [`PublishOptions::attachment`].
    pub attachment: Option<&'a [u8]>,
}

impl<'a> WriteBody<'a> {
    /// The metadata of the write sent with `qos`, its entity's: every field through the gate
    /// [`PublishOptions::push_metadata`] reads it through, and no timestamp stack, which lies
    /// before the body.
    pub fn metadata(&self, qos: Option<QosLevel>) -> PushMetadata<'_> {
        gated_metadata(
            self.timestamp.as_ref(),
            self.encoding,
            self.source_info.as_ref(),
            self.attachment,
            qos,
        )
    }

    /// A write of `kind` that brings nothing beside.
    pub const fn of_kind(kind: SampleKind) -> Self {
        Self {
            kind,
            timestamp: None,
            encoding: None,
            source_info: None,
            attachment: None,
        }
    }

    /// The same write stated in `opts`, for a holder that sends it the general way: its kind, and
    /// each field it brings that they hold none of.
    pub fn lay_under(self, opts: &mut PublishOptions<'a>) {
        opts.kind = self.kind;
        opts.timestamp = opts.timestamp.take().or(self.timestamp);
        if opts.encoding.is_none() {
            opts.encoding = self.encoding.map(PublishEncoding::Lent);
        }
        if opts.source_info.is_none() {
            opts.source_info = self.source_info;
        }
        opts.attachment = opts.attachment.or(self.attachment);
    }
}

/// What one write of a declared entity brings of its own, which its entity's plan does not keep: the
/// one value a door hands down to what writes the Push, so that a thing a write may bring is added
/// here and read by the one writer. `Body` is what says its body: the fields, or for a write asked
/// of its entity's plan alone their bytes too ([`KeptOwn`]).
#[derive(Debug, Clone, Copy)]
pub struct WriteOwn<'a, Body = &'a WriteBody<'a>> {
    /// The levels it rides by, over its entity's.
    pub levels: crate::qos::OwnLevels,
    /// What follows its key beside its payload, `None` for a put of its payload alone.
    pub body: Option<Body>,
    /// What it asks of the faces it goes to, `None` for one that goes to every face its entity's
    /// writes go to and asks of none what became of it.
    pub asks: Option<&'a WriteAsks<'a>>,
}

/// [`WriteOwn`] of a write asked of its entity's plan (`SessionApi::publish_kept_own`).
pub type KeptOwn<'a> = WriteOwn<'a, KeptBody<'a>>;

/// The body of a write sent from its entity's plan, which writes it after the head it keeps.
#[derive(Debug, Clone, Copy)]
pub enum KeptBody<'a> {
    /// Its kind and its fields, laid out as the write is sent.
    Said(&'a WriteBody<'a>),
    /// A Put's, laid already, all of it before the payload's length
    /// ([`crate::lent_push::lay_put_fields`]): what an entity sends every put with, which it
    /// writes as it is given it and each put copies. Only where links read none of a write's
    /// fields as they send it ([`crate::lent_push::SENDS_LAID_BODIES`]).
    Laid(&'a [u8]),
}

impl<'a> WriteOwn<'a> {
    /// The same write, asked of its entity's plan.
    #[inline(always)]
    pub fn kept(self) -> KeptOwn<'a> {
        KeptOwn {
            levels: self.levels,
            body: self.body.map(KeptBody::Said),
            asks: self.asks,
        }
    }
}

impl<Body> WriteOwn<'_, Body> {
    /// A put of its payload alone, which rides by its entity's levels.
    pub const NONE: Self = Self {
        levels: crate::qos::OwnLevels::NONE,
        body: None,
        asks: None,
    };

    /// A put of its payload alone that rides by `levels`.
    pub const fn riding(levels: crate::qos::OwnLevels) -> Self {
        Self {
            levels,
            ..Self::NONE
        }
    }

    /// Whether the write is a put of its payload alone that rides by its entity's levels and asks
    /// nothing of the faces it goes to.
    pub fn is_none(&self) -> bool {
        self.body.is_none() && self.levels.bits().is_none() && self.asks.is_none()
    }
}

/// What one write of a declared entity asks of the faces it goes to: which of them it names by
/// their nodes, and what became of it on each. Lent by [`WriteOwn::asks`], so a write that asks
/// nothing hands down one empty word for all of it.
#[derive(Debug, Clone, Copy)]
pub struct WriteAsks<'a> {
    #[cfg(feature = "link-report")]
    link_report: Option<crate::link_report::ReportRef<'a>>,
    #[cfg(feature = "publish-targets")]
    nodes: Option<TargetNodes<'a>>,
    #[cfg(feature = "replay-cache")]
    left_to_nodes: Option<crate::after_answer::LeftPut>,
    _lent: core::marker::PhantomData<&'a ()>,
}

impl<'a> WriteAsks<'a> {
    /// Nothing asked.
    pub const NONE: Self = Self {
        #[cfg(feature = "link-report")]
        link_report: None,
        #[cfg(feature = "publish-targets")]
        nodes: None,
        #[cfg(feature = "replay-cache")]
        left_to_nodes: None,
        _lent: core::marker::PhantomData,
    };

    /// These asks of a write that passes over, as the put `left`, each link a node of its publisher
    /// keeps it for ([`LeftPut`](crate::after_answer::LeftPut)). A write that does not say so goes to
    /// every link it reaches, whatever stands for one.
    #[cfg(feature = "replay-cache")]
    #[must_use]
    pub const fn with_left_to_nodes(mut self, left: Option<crate::after_answer::LeftPut>) -> Self {
        self.left_to_nodes = left;
        self
    }

    /// The put the write is as one left to the nodes ([`Self::with_left_to_nodes`]), `None` for every
    /// other.
    #[cfg(feature = "replay-cache")]
    pub const fn left_to_nodes(&self) -> Option<crate::after_answer::LeftPut> {
        self.left_to_nodes
    }

    /// Whether the write is left to the nodes and asks nothing else: it is sent as one that asks
    /// nothing is.
    #[cfg(feature = "replay-cache")]
    pub const fn left_alone(&self) -> bool {
        self.left_to_nodes.is_some() && !self.states_link_report() && self.names_nodes().is_none()
    }

    /// These asks and `report` told what became of the write on each link, as
    /// [`PublishOptions::link_report`] is.
    #[cfg(feature = "link-report")]
    #[must_use]
    pub const fn with_link_report(
        mut self,
        report: Option<crate::link_report::ReportRef<'a>>,
    ) -> Self {
        self.link_report = report;
        self
    }

    /// These asks of a write sent to `nodes`, as [`PublishOptions::target_nodes`] is. A write of an
    /// entity addressed to one node names none: its door refuses it.
    #[cfg(feature = "publish-targets")]
    #[must_use]
    pub const fn with_nodes(mut self, nodes: Option<TargetNodes<'a>>) -> Self {
        self.nodes = nodes;
        self
    }

    /// The report the write is told in, `None` for one that asks none.
    #[cfg(feature = "link-report")]
    pub const fn link_report(&self) -> Option<crate::link_report::ReportRef<'a>> {
        self.link_report
    }

    /// The nodes the write names, `None` for one that goes wherever its entity's writes go.
    #[cfg(feature = "publish-targets")]
    pub const fn nodes(&self) -> Option<TargetNodes<'a>> {
        self.nodes
    }

    /// Whether the write asks what became of it on each link: never in a build without
    /// `link-report`.
    pub const fn states_link_report(&self) -> bool {
        #[cfg(feature = "link-report")]
        {
            self.link_report.is_some()
        }
        #[cfg(not(feature = "link-report"))]
        {
            false
        }
    }

    /// Whether the write names the nodes it goes to, and whether they are a set sent to all of its
    /// nodes or to none: `None` for one that names none, as in every build without
    /// `publish-targets`.
    pub const fn names_nodes(&self) -> Option<bool> {
        #[cfg(feature = "publish-targets")]
        {
            match self.nodes {
                Some(nodes) => Some(nodes.all_or_none()),
                None => None,
            }
        }
        #[cfg(not(feature = "publish-targets"))]
        {
            None
        }
    }
}

/// The facts a plain Put is sent from ([`PublishOptions::plain_put_params`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PlainPutParams {
    /// Where the Put may go: the wire, this session's own subscribers, or both.
    pub destination: Locality,
    /// The QoS byte it carries, when it carries one.
    pub qos: Option<QosLevel>,
    /// How it is sent.
    pub send: SendAs,
}

impl PlainPutParams {
    /// The plain way of a Put that states nothing but where it may go, whether it is reliable and
    /// its QoS byte `qos` (`None` for a Put that sets none): what
    /// [`PublishOptions::plain_put_params`] answers for such a Put, for a holder that keeps these
    /// facts rather than options, such as a declared publisher. `None` in a build with no Push
    /// codec ([`SENDS_PLAIN_PUTS`]).
    pub fn of_qos(destination: Locality, reliable: bool, qos: Option<QosLevel>) -> Option<Self> {
        #[cfg(feature = "codec-push")]
        {
            let wire = gated_qos(qos);
            Some(Self {
                destination,
                qos: wire,
                send: SendAs {
                    reliable,
                    express: wire.is_some_and(|wire| wire.is_express()),
                    // The conduit is read off the byte the Put states even where the build
                    // composes no QoS byte onto the wire, as `PublishOptions::priority_band`
                    // reads it.
                    priority: qos.map_or(Priority::DEFAULT, |qos| qos.priority()),
                },
            })
        }
        #[cfg(not(feature = "codec-push"))]
        {
            let _ = (destination, reliable, qos);
            None
        }
    }

    /// Options that make this plain Put, for a holder that sends it the general way: a put with
    /// each fact laid over it, of which [`PublishOptions::plain_put_params`] answers these facts
    /// again. A Put that carries no QoS byte and rides another conduit than the default's (a
    /// build without `pubsub-qos`, whose byte never reaches the wire) keeps its conduit in a
    /// byte the wire leaves out, as the options it was read off kept it.
    pub fn options(&self) -> PublishOptions<'static> {
        let qos = self.qos.or_else(|| {
            (self.send.priority != Priority::DEFAULT)
                .then(|| QosLevel::DEFAULT.with_priority(self.send.priority))
        });
        PublishOptions {
            allowed_destination: self.destination,
            reliability: Reliability::from_reliable_bool(self.send.reliable),
            qos,
            ..PublishOptions::put()
        }
    }
}

/// The levels a declared entity sends every write with live beside the other QoS types, where a
/// build with no heap keeps them in its rows too.
pub use crate::qos::QosLevels;

impl QosLevels {
    /// The levels a plain Put sent from `params` rides with: its priority, congestion control and
    /// express flag read off its QoS byte, and where it carries none its own priority and express
    /// flag and the default byte's congestion control.
    pub fn of_plain(params: &PlainPutParams) -> Self {
        Self {
            congestion_control: params.qos.unwrap_or(QosLevel::DEFAULT).congestion(),
            priority: params
                .qos
                .map_or(params.send.priority, |qos| qos.priority()),
            is_express: params
                .qos
                .map_or(params.send.express, |qos| qos.is_express()),
            reliability: Reliability::from_reliable_bool(params.send.reliable),
            destination: params.destination,
        }
    }

    /// The levels `opts` send a write with: the priority, congestion control and express flag of
    /// their QoS byte, the default byte's where they carry none, their reliability and their
    /// destination. What a door declaring an entity keeps of the options it was declared with.
    pub fn of_options(opts: &PublishOptions<'_>) -> Self {
        let qos = opts.qos.unwrap_or(QosLevel::DEFAULT);
        Self {
            congestion_control: qos.congestion(),
            priority: qos.priority(),
            is_express: qos.is_express(),
            reliability: opts.reliability,
            destination: opts.allowed_destination,
        }
    }

    /// The plain way a write of these levels that brings nothing of its own is sent: read off them
    /// as a put they are laid over ([`Self::apply`]) states it, with no put made to read it from.
    /// `None` in a build with no Push codec, as [`PlainPutParams::of_qos`] answers.
    pub fn plain_params(self) -> Option<PlainPutParams> {
        Self::plain_params_in(self.to_bits())
    }

    /// [`Self::plain_params`] of the levels the low bits of `bits` hold ([`Self::to_bits`]): what a
    /// holder of the word asks, which then reads no level out of it.
    // Out of line: the declaration, a row's plain way and an engine's decision of a bare put read
    // it, and each copy inlined built the facts from the levels again.
    #[inline(never)]
    pub fn plain_params_in(bits: u32) -> Option<PlainPutParams> {
        PlainPutParams::of_qos(
            Self::destination_in(bits),
            bits & Self::RELIABLE != 0,
            // The byte lies in the word as it is sent.
            Some(QosLevel::from_raw((bits & Self::BYTE) as u8)),
        )
    }

    /// Lay these over `opts`, where they lie: one body for every door that sends with them, out
    /// of line so that none holds a copy of the five setters. A build with no QoS byte
    /// (`pubsub-qos`) lays its reliability and destination alone.
    #[inline(never)]
    pub fn apply(self, opts: &mut PublishOptions<'_>) {
        #[cfg(feature = "pubsub-qos")]
        {
            opts.set_priority(self.priority);
            opts.set_congestion_control(self.congestion_control);
            opts.set_express(self.is_express);
        }
        opts.reliability = self.reliability;
        opts.allowed_destination = self.destination;
    }
}

impl crate::qos::StatedLevels {
    /// Lay the stated levels over `opts`, where they lie, the others left as they are.
    pub fn apply(self, opts: &mut PublishOptions<'_>) {
        #[cfg(feature = "pubsub-qos")]
        if self.says_qos() {
            let word = self.over(u32::from(opts.qos_base().raw));
            opts.qos = Some(QosLevel::from_raw((word & QosLevels::BYTE) as u8));
        }
        if let Some(reliable) = self.reliable() {
            opts.reliability = Reliability::from_reliable_bool(reliable);
        }
    }
}

/// W3 (SCE pin 7a94d084a) — typed reject from the literal / direct-aliased publish path (the
/// tokio engine's `Session::publish` / `Session::publish_aliased` and its `Publisher` handles).
/// These paths do not resolve the outbound mapping table (so they cannot produce
/// `UnknownMapping`), and their remote leg is `codec-push`-gated (a build without the Push codec
/// elides the leg and runs loopback only), so the failure an engine's publish meets is a
/// caller-data overflow of the declared bounded-codec capacity. The type answers every refusal of
/// a send ([`SendWireError`]), the Push codec's absence included. Distinct from that engine's
/// `PublishAliasError` (ISP): its auto-resolving `Session::publish_aliased_auto` keeps the richer
/// `UnknownMapping` surface.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PublishError {
    /// The payload or keyexpr exceeded the declared bounded-codec capacity while being copied
    /// into the no-alloc owned Push mirror — the same bound the decode path enforces — or, on
    /// the lend-only profile, the frame is past the link's budget and there is no heap to build
    /// its fragments in. No wire bytes were emitted.
    ExceedsCapacity,
    /// F2 — the transport is not currently accepting data sends (link released or reconnecting;
    /// Established not re-entered) or, on the lend-only profile, the link lent no slot to build
    /// the frame in. No wire bytes were emitted; retry after the session re-establishes or the
    /// pool refills (zenoh-pico `_Z_ERR_TRANSPORT_NOT_AVAILABLE` parity).
    TransportUnavailable,
    /// B5b-2b (R311nc) — an ALIASED publish (`publish_aliased{,_auto}`, which resolves the
    /// unicast outbound keyexpr-mapping table) was attempted on a session whose transport is not
    /// unicast. A multicast session has no outbound mapping table; the `Session::actions()`
    /// projection rejects with `SendWireError::UnsupportedVariant`, surfaced here. No wire bytes
    /// were emitted. The transport-agnostic literal `Session::publish` does NOT raise this — it
    /// routes through the send seam and runs on either transport; only the unicast-mapping
    /// aliased path does.
    RequiresUnicast,
    /// R2238 (open-debt item 580) — the session's finite fragment TX budget ran out while this
    /// publish's `T_MID_FRAGMENT` chain was being emitted, so the message was ABANDONED.
    ///
    /// ⚠ Deliberately NOT folded into [`Self::ExceedsCapacity`], which the two size bounds share
    /// because both mean "too large to send; NO WIRE BYTES EMITTED". This one breaks that second
    /// half: when the budget ran out part-way, fragments ARE on the wire and a `0x3 Drop` stop
    /// fragment followed them telling the peer to discard the prefix. A caller that read this as
    /// `ExceedsCapacity` would believe nothing left the host and could not distinguish "resend the
    /// same bytes once there is budget" (true here) from "this message can never be sent as-is"
    /// (true there).
    FragmentChainAbandoned,
    /// A publication that carries a time of its session (an advanced publisher's sample) was
    /// refused because the session has no time left to give: it already gave the greatest one
    /// there is, and every time it gives is greater than the last. No wire bytes were emitted.
    /// zenoh-pico refuses the same put with the error of the timestamp it could not make
    /// (`vendor/zenoh-pico/src/api/advanced_publisher.c` @
    /// `_Z_CLEAN_RETURN_IF_ERR(z_timestamp_new(timestamp, &sess_rc), _z_session_rc_drop(&sess_rc));`).
    TimestampExhausted,
    /// A publication that carries a time of its session (an advanced publisher's sample) was
    /// refused because the `clock-quality-stamping` policy is `trusted-only` and the node's clock
    /// is not trusted: the node stamps no data with that clock, and the publication cannot go out
    /// without a time. No wire bytes were emitted; it may be sent once the host reports the clock
    /// synchronised.
    ClockUntrusted,
    /// The publication may be dropped, and was: another sender held its conduit, or its link had
    /// no room for it within its wait ([`SendWireError::HeldConduit`]), a congestion drop the
    /// session's queue profile reports to the caller, as zenoh-pico's put does. Under zenoh's
    /// profile a congestion drop is the publication's success, and this is never answered.
    HeldConduit,
    /// An advanced publisher's sample was refused because its cache was asked to refuse what it has
    /// no room for: a sample sent and not kept would leave a recovering subscriber's query empty.
    /// No wire bytes were emitted, and the sample took no time and no sequence number. Upstream
    /// keeps a cached sample of any size on the heap.
    ExceedsCacheRoom,
    /// The build has no Push codec (`codec-push` off), so a Push has no wire leg to go out on: what
    /// a send through the session's link actions answers in such a build
    /// ([`SendWireError::FeatureDisabled`]). No wire bytes were emitted. An engine's own publish
    /// runs its loopback leg alone in such a build and does not answer it.
    FeatureDisabled,
    /// The publication may not be dropped, its link took nothing within the deadline its queue
    /// states, and the `tx-expiry-keeps-session` policy kept the session: the message was dropped
    /// and the caller is told ([`SendWireError::Expired`]). No wire bytes of it were emitted. Kept
    /// apart from [`Self::TransportUnavailable`], which a fan-out reads as a link that is down and
    /// skips: read so, the put would be answered as sent and never reach the peer. Under upstream's
    /// behaviour the session closes instead, and this is never answered.
    Expired,
    /// The session's owner asks its sends to try for room and the Push's link had none now
    /// ([`SendWireError::NoRoom`]). No wire bytes were emitted and nothing was counted as a drop;
    /// the publication is its caller's to send again once the link has room.
    NoRoom,
}

impl core::fmt::Display for PublishError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            PublishError::ExceedsCapacity => write!(
                f,
                "PublishError: payload or keyexpr exceeded the declared codec \
                 capacity; the Push was not emitted"
            ),
            PublishError::TransportUnavailable => write!(
                f,
                "PublishError: transport not available (link released or \
                 reconnecting); the Push was not emitted — retry after the \
                 session re-establishes"
            ),
            PublishError::RequiresUnicast => write!(
                f,
                "PublishError: aliased publish requires a unicast transport \
                 (no outbound keyexpr-mapping table on a multicast session); \
                 the Push was not emitted"
            ),
            PublishError::FragmentChainAbandoned => write!(
                f,
                "PublishError: the session's fragment TX budget ran out while \
                 emitting this Push's chain, so it was abandoned — any \
                 fragments already on the wire were followed by a 0x3 Drop \
                 stop fragment; resend once the budget is refilled"
            ),
            PublishError::TimestampExhausted => write!(
                f,
                "PublishError: the session has no time left to give (it already \
                 gave the greatest one); the Push was not emitted"
            ),
            PublishError::ClockUntrusted => write!(
                f,
                "PublishError: the trusted-only clock policy holds back the time \
                 this publication carries until the clock is reported \
                 synchronised; the Push was not emitted"
            ),
            PublishError::HeldConduit => write!(
                f,
                "PublishError: this droppable Push was dropped, another sender \
                 holding its conduit or its link having no room within its wait"
            ),
            PublishError::ExceedsCacheRoom => write!(
                f,
                "PublishError: the sample's record is longer than its session's \
                 cache ring; the Push was not emitted"
            ),
            PublishError::FeatureDisabled => write!(
                f,
                "PublishError: this build has no Push codec (codec-push is off); \
                 the Push was not emitted"
            ),
            PublishError::Expired => write!(
                f,
                "PublishError: the link took nothing within the deadline and the \
                 session was kept; the Push was dropped"
            ),
            PublishError::NoRoom => write!(
                f,
                "PublishError: the session tries for room and the link had none \
                 now; the Push was not emitted"
            ),
        }
    }
}

impl core::error::Error for PublishError {}

impl From<SendWireError> for PublishError {
    fn from(e: SendWireError) -> Self {
        match e {
            SendWireError::Codec(_) => PublishError::ExceedsCapacity,
            SendWireError::FeatureDisabled => PublishError::FeatureDisabled,
            SendWireError::TransportUnavailable => PublishError::TransportUnavailable,
            SendWireError::UnsupportedVariant => PublishError::RequiresUnicast,
            // R2238 — kept SEPARATE from the codec's precisely because the "no wire bytes
            // emitted" half does not hold; see `PublishError::FragmentChainAbandoned`.
            SendWireError::FragmentTxBudgetExhausted => PublishError::FragmentChainAbandoned,
            // The lend-only profile's refusal: the link refused the frame before it was built,
            // so no bytes were emitted, and the session counted the cause (`tx_refusals`). It
            // folds into the two classes this type already distinguishes, as the codec's and
            // the reassembly slot's bounds do above, rather than adding a variant that only one
            // feature of this crate defines: an engine in another crate matches this type
            // exhaustively and cannot name that feature. A dry pool, a full buffer, a datagram the
            // host refused and a gone writer are moments the same send may get past (the pool refills, the buffer drains,
            // the session re-establishes); a frame past the link's budget is a message that can
            // never be sent as it is.
            #[cfg(feature = "tx-lend-only")]
            SendWireError::LinkRefused(cause) => match cause {
                crate::link::LinkDropCause::NoTxSlot
                | crate::link::LinkDropCause::NoRoom
                | crate::link::LinkDropCause::Refused
                | crate::link::LinkDropCause::WriterGone => PublishError::TransportUnavailable,
                crate::link::LinkDropCause::Oversize => PublishError::ExceedsCapacity,
            },
            SendWireError::HeldConduit => PublishError::HeldConduit,
            SendWireError::Expired => PublishError::Expired,
            SendWireError::NoRoom => PublishError::NoRoom,
            // Answered of a request or a liveliness get's Interest alone, never of a publication:
            // a link's gate that refuses one consumes it as sent.
            SendWireError::EgressRefused => PublishError::TransportUnavailable,
            // Answered of a liveliness get alone.
            SendWireError::NotCarried => PublishError::TransportUnavailable,
        }
    }
}

/// R311y308 / R311y309 — the per-field metadata gates [`PublishOptions::push_metadata`] threads
/// each field through. Each returns the staged value only when the SAME feature the wire path
/// gates is composed, else `None`.
///
/// The parity is per-FEATURE, not per-CONTENT: a `SessionLocal` publish surfaces the same fields
/// a `Remote` one would COMPOSE, but not necessarily the same values. The wire encoder
/// additionally suppresses a DEFAULT QoS byte (`build_push_outer_extensions`, mirroring pico's
/// `has_qos_ext`), so a staged `QosLevel::DEFAULT` surfaces as `Some(DEFAULT)` on loopback and
/// `None` through a wire round-trip.
///
/// Mirrors the Reply-side idiom (`crate::reply::loopback_put_attachment` /
/// `loopback_put_encoding`). Before R311y308 the loopback copied all five metadata fields
/// UNGATED, so with e.g. `pubsub-timestamp` off a `PublishOptions.timestamp` written through the
/// pub field (the gated `with_timestamp` setter is absent, but `#[non_exhaustive]` blocks only
/// struct-literal construction, not field assignment) reached the loopback `Sample` — falsifying
/// the manifest's "Feature-off: nothing is set nor written". R311y309 then routed the wire leg's
/// bundle through the same gates, which is what makes the inert claim true for both legs; the
/// wire encoder's three SSOT points (`gated_timestamp_field` / `gated_encoding_field` /
/// `build_body_extensions`) remain the byte-level backstop.
macro_rules! metadata_gated {
    ($name:ident, $feat:literal, $ty:ty) => {
        fn $name(v: Option<$ty>) -> Option<$ty> {
            #[cfg(feature = $feat)]
            {
                v
            }
            #[cfg(not(feature = $feat))]
            {
                let _ = v;
                None
            }
        }
    };
}

metadata_gated!(gated_timestamp, "pubsub-timestamp", &TimestampHint);
metadata_gated!(gated_encoding, "pubsub-encoding", EncodingRef<'_>);
metadata_gated!(gated_source_info, "pubsub-source-info", &SourceInfo);
metadata_gated!(gated_source_info_lent, "pubsub-source-info", SourceRef<'_>);
metadata_gated!(gated_attachment, "pubsub-attachment", &[u8]);
metadata_gated!(gated_qos, "pubsub-qos", QosLevel);

/// The metadata a write of these parts sends beside its body, each part but `qos` through its gate
/// above: no timestamp stack, and no number, which its session gives it.
#[inline]
fn gated_metadata<'a>(
    timestamp: Option<&'a TimestampHint>,
    encoding: Option<EncodingRef<'a>>,
    source_info: Option<&'a SourceInfo>,
    attachment: Option<&'a [u8]>,
    qos: Option<QosLevel>,
) -> PushMetadata<'a> {
    PushMetadata {
        timestamp: gated_timestamp(timestamp),
        encoding: gated_encoding(encoding),
        source_info: gated_source_info(source_info),
        attachment: gated_attachment(attachment),
        qos,
        #[cfg(feature = "pubsub-ts-stack")]
        ts_stack: None,
        #[cfg(feature = "group-link-once")]
        way_number: None,
    }
}

#[cfg(test)]
mod plain_put_tests {
    use super::*;

    /// The levels a write is sent with are read back off the bits they are kept in and off the
    /// plain facts they make and off the options they are laid over, and a plain Put that carries
    /// no QoS byte rides its own priority and express flag. Turned red by a `QosLevels::of_plain`
    /// or a `QosLevels::of_options` that reads a level apart from the QoS byte it carries, or by
    /// bits that lose a level.
    #[test]
    fn qos_levels_read_back_off_their_bits_and_their_plain_facts() {
        let levels = QosLevels {
            congestion_control: crate::qos::CongestionControl::Block,
            priority: Priority::from_wire(6),
            is_express: true,
            reliability: Reliability::BestEffort,
            destination: Locality::SessionLocal,
        };
        assert_eq!(QosLevels::of_bits(levels.to_bits()), levels, "bits");
        assert_eq!(levels.to_bits() & !QosLevels::MASK, 0, "within the mask");
        // Options carry the levels laid over them; without the QoS byte only the reliability and
        // the destination are laid, and the default byte's levels are read.
        let mut opts = PublishOptions::put();
        levels.apply(&mut opts);
        #[cfg(feature = "pubsub-qos")]
        assert_eq!(QosLevels::of_options(&opts), levels, "options");
        assert_eq!(
            QosLevels::of_options(&PublishOptions::put()),
            QosLevels {
                congestion_control: QosLevel::DEFAULT.congestion(),
                priority: QosLevel::DEFAULT.priority(),
                is_express: QosLevel::DEFAULT.is_express(),
                reliability: PublishOptions::put().reliability,
                destination: PublishOptions::put().allowed_destination,
            },
            "options with no QoS byte"
        );
        // Without the QoS byte on the wire only the reliability and the destination are sent.
        #[cfg(all(feature = "codec-push", feature = "pubsub-qos"))]
        assert_eq!(
            levels
                .plain_params()
                .map(|params| QosLevels::of_plain(&params)),
            Some(levels),
            "facts"
        );
        let bare = PlainPutParams {
            destination: Locality::Any,
            qos: None,
            send: SendAs {
                reliable: true,
                express: true,
                priority: Priority::from_wire(1),
            },
        };
        assert_eq!(
            QosLevels::of_plain(&bare),
            QosLevels {
                congestion_control: QosLevel::DEFAULT.congestion(),
                priority: Priority::from_wire(1),
                is_express: true,
                reliability: Reliability::Reliable,
                destination: Locality::Any,
            },
            "no QoS byte"
        );
        assert_eq!(levels.addressed(), None, "the session's own alone");
        assert_eq!(
            QosLevels {
                destination: Locality::Any,
                ..levels
            }
            .addressed()
            .map(|addressed| addressed.destination),
            Some(Locality::Remote),
            "addressed"
        );
    }

    /// A lent encoding is what the publish carries, read where its holder keeps it, and options
    /// kept past the call keep a copy of it: the holder's own is left as it was.
    #[cfg(feature = "pubsub-encoding")]
    #[test]
    fn a_lent_encoding_is_carried_and_copied_only_into_options_that_are_kept() {
        let declared = EncodingHint {
            packed_id: 4,
            schema: Some(alloc::vec![b's']),
        };
        let lent = PublishOptions::put().with_encoding_lent(&declared);
        assert!(matches!(lent.encoding, Some(PublishEncoding::Lent(_))));
        assert_eq!(lent.push_metadata().encoding, Some(declared.view()));
        let (kept, _) = lent.into_owned_parts();
        assert_eq!(
            kept.encoding,
            Some(PublishEncoding::Owned(declared.clone()))
        );
        let owned = PublishOptions::put().with_encoding(declared.clone());
        assert!(matches!(owned.encoding, Some(PublishEncoding::Owned(_))));
    }

    /// An encoding read where its holder keeps it is carried as it lies: the wire's metadata reads
    /// the holder's own bytes, and nothing is copied until the options are kept past the call.
    #[cfg(feature = "pubsub-encoding")]
    #[test]
    fn an_encoding_read_where_it_lies_is_sent_from_its_holders_bytes() {
        let schema = *b"held/schema";
        let held = EncodingRef {
            packed_id: 7,
            schema: Some(&schema),
        };
        let opts = PublishOptions::put().with_encoding_ref(held);
        let sent = opts
            .push_metadata()
            .encoding
            .expect("the encoding is carried");
        assert_eq!(sent, held);
        assert_eq!(
            sent.schema.map(<[u8]>::as_ptr),
            Some(schema.as_ptr()),
            "the metadata reads the holder's bytes, not a copy"
        );
        let (kept, _) = opts.into_owned_parts();
        assert_eq!(kept.encoding, Some(PublishEncoding::Owned(held.to_hint())));
    }

    /// Options kept past their call by a holder that keeps what they borrowed where it lies hand
    /// the lent encoding and the attachment back as they were lent, the holder's own bytes, and
    /// keep an encoding of their own. The CONTROL is the copy `into_owned_parts` makes of the same
    /// lent encoding.
    #[cfg(all(feature = "pubsub-encoding", feature = "pubsub-attachment"))]
    #[test]
    fn options_kept_with_their_lent_parts_copy_nothing_and_keep_their_own_encoding() {
        let schema = *b"held/schema";
        let held = EncodingRef {
            packed_id: 7,
            schema: Some(&schema),
        };
        let attached = *b"attached";
        let lent = PublishOptions::put()
            .with_encoding_ref(held)
            .with_attachment(&attached);
        let (kept, encoding, attachment) = lent.clone().into_kept_parts();
        assert_eq!(
            kept.encoding, None,
            "the lent encoding is not in what is kept"
        );
        assert_eq!(kept.attachment, None);
        assert_eq!(encoding, Some(held));
        assert_eq!(
            encoding.and_then(|e| e.schema).map(<[u8]>::as_ptr),
            Some(schema.as_ptr()),
            "the holder's own bytes, not a copy"
        );
        assert_eq!(attachment.map(<[u8]>::as_ptr), Some(attached.as_ptr()));
        let (copied, _) = lent.into_owned_parts();
        assert_eq!(
            copied.encoding,
            Some(PublishEncoding::Owned(held.to_hint())),
            "CONTROL: the owned split copies the lent encoding in"
        );
        let own = EncodingHint {
            packed_id: 4,
            schema: Some(alloc::vec![b's']),
        };
        let (kept, encoding, _) = PublishOptions::put()
            .with_encoding(own.clone())
            .into_kept_parts();
        assert_eq!(encoding, None, "an encoding the options own is no holder's");
        assert_eq!(kept.encoding, Some(PublishEncoding::Owned(own)));
    }

    /// Options read apart from where they lie copy their fixed fields and lend both the encoding,
    /// their own one included, and the attachment where they lie: the copy holds neither. Turned red
    /// by an owned encoding cloned into the copy, or a copy that drops a field it keeps.
    #[cfg(all(feature = "pubsub-encoding", feature = "pubsub-attachment"))]
    #[test]
    fn options_read_apart_lend_their_encoding_and_attachment_where_they_lie() {
        let own = EncodingHint {
            packed_id: 4,
            schema: Some(alloc::vec![b's', b'x']),
        };
        let attached = *b"attached";
        let options = PublishOptions::put()
            .with_encoding(own.clone())
            .with_attachment(&attached);
        let (kept, encoding, attachment) = options.lend_apart();
        assert_eq!(kept.encoding, None, "the copy holds no encoding");
        assert_eq!(kept.attachment, None, "the copy holds no attachment");
        assert_eq!(kept.kind, options.kind);
        assert_eq!(kept.qos, options.qos);
        let read = encoding.expect("the options' own encoding is lent");
        assert_eq!(read.packed_id, 4);
        assert_eq!(
            read.schema.map(<[u8]>::as_ptr),
            own_schema_ptr(&options),
            "the options' own schema, read where it lies"
        );
        assert_eq!(attachment.map(<[u8]>::as_ptr), Some(attached.as_ptr()));

        let schema = *b"held/schema";
        let held = EncodingRef {
            packed_id: 7,
            schema: Some(&schema),
        };
        let lending = PublishOptions::put().with_encoding_ref(held);
        let (_, lent, _) = lending.lend_apart();
        assert_eq!(lent, Some(held), "a lent encoding is lent on as it was");
        let plain = PublishOptions::put();
        let (_, none, nothing) = plain.lend_apart();
        assert_eq!((none, nothing), (None, None));
    }

    /// Where the schema of the encoding `options` own lies. Built with its one
    /// reader, the test above, and not in a build that has the encoding alone.
    #[cfg(all(feature = "pubsub-encoding", feature = "pubsub-attachment"))]
    fn own_schema_ptr(options: &PublishOptions<'_>) -> Option<*const u8> {
        match options.encoding.as_ref() {
            Some(PublishEncoding::Owned(own)) => own.schema.as_deref().map(<[u8]>::as_ptr),
            _ => None,
        }
    }

    /// The record a put hands the session's own subscribers lends the put's key and payload where
    /// they lie, and the metadata where the options hold it; a delete's carries no payload and no
    /// encoding; a shared payload is named so a keeper takes a reference to it. The kept sample is
    /// the record kept. Turned red by a record that copies a part, or a delete given the put's
    /// payload or encoding.
    #[test]
    fn the_loopback_record_lends_the_parts_of_the_publish() {
        let payload = b"payload";
        #[cfg_attr(not(feature = "pubsub-encoding"), allow(unused_mut))]
        let mut put = PublishOptions::put();
        #[cfg(feature = "pubsub-encoding")]
        {
            put = put.with_encoding(EncodingHint {
                packed_id: 7,
                schema: Some(alloc::vec![1, 2]),
            });
        }
        let record = put.loopback_record("demo/k", payload);
        assert_eq!(record.keyexpr, "demo/k");
        assert_eq!(record.kind, SampleKind::Put);
        assert_eq!(
            record.payload.as_ptr(),
            payload.as_ptr(),
            "the payload is lent"
        );
        assert!(record.payload_shared.is_none());
        #[cfg(feature = "pubsub-encoding")]
        {
            let schema = match put.encoding.as_ref() {
                Some(PublishEncoding::Owned(own)) => own.schema.as_deref().map(<[u8]>::as_ptr),
                _ => None,
            };
            assert_eq!(record.encoding.map(|(id, _)| id), Some(7));
            assert_eq!(
                record
                    .encoding
                    .and_then(|(_, schema)| schema)
                    .map(<[u8]>::as_ptr),
                schema,
                "the schema is lent where the options hold it"
            );
        }
        #[cfg(not(feature = "pubsub-encoding"))]
        assert!(
            record.encoding.is_none(),
            "a build without it carries no encoding"
        );
        let kept = put.loopback_sample("demo/k", payload);
        assert_eq!(kept.keyexpr, "demo/k");
        assert_eq!(
            kept.payload.as_ref(),
            payload,
            "the kept sample is the record kept"
        );

        let del = PublishOptions::del();
        let record = del.loopback_record("demo/k", payload);
        assert_eq!(record.kind, SampleKind::Del);
        assert!(record.payload.is_empty(), "a delete carries no payload");
        assert!(record.encoding.is_none(), "a delete carries no encoding");

        let shared = crate::link::RxBytes::from(payload.to_vec());
        let record = put.loopback_record_shared("demo/k", &shared);
        assert!(
            record
                .payload_shared
                .is_some_and(|named| core::ptr::eq(named, &shared)),
            "the shared payload is named for a keeper"
        );
        assert_eq!(record.payload, payload);
    }

    /// Each part of a publish written past its setter is carried, on the wire and to the session's
    /// own subscribers alike, only where the build carries it, and there both carry it. The express
    /// bit goes with the QoS that holds it: an engine reads it off the bundle to end a batch, so a
    /// build without the QoS would else change its frames by a part it does not carry. Turned red
    /// by a part read past its gate (`metadata_gated!`) in either.
    #[test]
    fn a_part_of_a_publish_is_carried_only_where_the_build_carries_it() {
        let mut opts = PublishOptions::put();
        opts.timestamp = Some(TimestampHint::new(0x1122_3344_5566_7788, &[0xAA]).expect("an id"));
        opts.encoding = Some(PublishEncoding::Owned(crate::sample::EncodingHint {
            packed_id: 13,
            schema: Some(b"application/json".to_vec()),
        }));
        opts.source_info = Some(SourceInfo::new(&[1, 2, 3, 4], 7, 42));
        opts.attachment = Some(b"meta");
        let express = QosLevel::from_raw(1 << 4);
        opts.qos = Some(express);
        let built = [
            cfg!(feature = "pubsub-timestamp"),
            cfg!(feature = "pubsub-encoding"),
            cfg!(feature = "pubsub-source-info"),
            cfg!(feature = "pubsub-attachment"),
            cfg!(feature = "pubsub-qos"),
        ];

        let wire = opts.push_metadata();
        assert_eq!(
            [
                wire.timestamp.is_some(),
                wire.encoding.is_some(),
                wire.source_info.is_some(),
                wire.attachment.is_some(),
                wire.qos.is_some(),
            ],
            built,
            "on the wire: timestamp, encoding, source, attachment, QoS"
        );
        assert_eq!(wire.is_express(), cfg!(feature = "pubsub-qos"));

        let own = opts.loopback_record("demo/k", b"v");
        assert_eq!(
            [
                own.timestamp.is_some(),
                own.encoding.is_some(),
                own.source_info.is_some(),
                own.attachment.is_some(),
                own.qos.is_some(),
            ],
            built,
            "to the session's own subscribers"
        );
    }

    /// The constant the engine's tests read the build from is the answer of the function it
    /// stands for, and a Put that is not plain is no plain Put in any build.
    #[cfg(feature = "pubsub-ts-stack")]
    #[test]
    fn the_wire_and_the_loopback_leg_each_have_their_own_timestamp_stack() {
        use crate::ts_stack::{point, TsStack};

        let mut local = TsStack::new(point::SEND | point::ROUTE);
        local.record(point::SEND, alloc::vec![1], false);
        let mut wire = local.clone();
        wire.record(point::ROUTE, alloc::vec![2], false);
        let options = PublishOptions::put().with_ts_stack(Some(local.clone()), Some(wire.clone()));
        // The Push that leaves has the stack with the route; the session's own subscribers the one
        // without.
        assert_eq!(options.push_metadata().ts_stack, Some(wire.clone()));
        let sample = options.loopback_sample("demo/k", b"v");
        assert_eq!(sample.ts_stack, Some(local.clone()));
        // With no stack of its own for the wire, the Push leaves with the loopback leg's.
        let same = PublishOptions::put().with_ts_stack(Some(local.clone()), None);
        assert_eq!(same.push_metadata().ts_stack, Some(local));
        // A message with no stack carries none, and is a plain Put apart from its QoS.
        assert_eq!(PublishOptions::put().push_metadata().ts_stack, None);
        assert!(PublishOptions::put()
            .loopback_sample("demo/k", b"v")
            .ts_stack
            .is_none());
        // The plain lane has no room for the extension: an instrumented Put takes the general one.
        // (`plain_put_params` is `None` in a build with no plain lane, which would not tell.)
        assert!(PublishOptions::put()
            .push_metadata()
            .is_plain_apart_from_qos());
        assert!(
            !PublishOptions::put()
                .with_ts_stack(Some(wire), None)
                .push_metadata()
                .is_plain_apart_from_qos(),
            "an instrumented Put is not a plain one"
        );
    }

    /// A send refused because the build has no Push codec is a publish refused for the same
    /// reason, not a panic and not another refusal. Turned red by an arm that maps it elsewhere.
    #[test]
    fn a_send_without_the_push_codec_is_a_publish_refused_for_it() {
        assert_eq!(
            PublishError::from(SendWireError::FeatureDisabled),
            PublishError::FeatureDisabled
        );
        assert_eq!(
            PublishError::from(SendWireError::TransportUnavailable),
            PublishError::TransportUnavailable,
            "CONTROL: another refusal keeps its own answer"
        );
        let text = alloc::format!("{}", PublishError::FeatureDisabled);
        assert!(text.contains("codec-push"), "{text}");
    }

    /// A blocking send that expired on a session the policy kept is a publish refused as expired,
    /// not as a link that is down, which a fan-out skips and answers as sent. Turned red by an arm
    /// that folds the expiry into `TransportUnavailable`.
    #[test]
    fn an_expired_send_is_a_publish_refused_as_expired() {
        assert_eq!(
            PublishError::from(SendWireError::Expired),
            PublishError::Expired
        );
        assert_ne!(
            PublishError::from(SendWireError::Expired),
            PublishError::from(SendWireError::TransportUnavailable),
            "CONTROL: a link that is down keeps its own answer"
        );
    }

    /// A send a session that tries for room found none for is a publish and a declaration that
    /// found none, each still its caller's, not a refusal of another kind. Turned red by an arm of
    /// either projection that maps it elsewhere.
    #[test]
    fn a_send_that_found_no_room_is_a_publish_and_a_declaration_that_found_none() {
        assert_eq!(
            PublishError::from(SendWireError::NoRoom),
            PublishError::NoRoom
        );
        assert_eq!(
            crate::send_declare_error::SendDeclareError::from(SendWireError::NoRoom),
            crate::send_declare_error::SendDeclareError::NoRoom
        );
    }

    /// The QoS knobs set in place merge into the one packed byte as the builder's do: each keeps
    /// what the others set, and the knobs left alone read as a default publish's. Turned red by
    /// an in-place setter that writes the whole byte from a zeroed or default base.
    #[cfg(feature = "pubsub-qos")]
    #[test]
    fn qos_knobs_set_in_place_keep_each_other() {
        let mut opts = PublishOptions::put();
        opts.set_express(true);
        opts.set_congestion_control(CongestionControl::Block);
        opts.set_priority(Priority::RealTime);
        let qos = opts.qos.expect("a knob set attaches the QoS");
        assert_eq!(qos.priority(), Priority::RealTime);
        assert!(qos.is_express(), "the express flag set first is kept");
        assert_eq!(qos.congestion(), CongestionControl::Block);
        let mut alone = PublishOptions::put();
        alone.set_express(true);
        let qos = alone.qos.expect("a knob set attaches the QoS");
        assert_eq!(
            qos.priority(),
            Priority::DEFAULT,
            "an unset priority is the default"
        );
        assert_eq!(qos.congestion(), CongestionControl::Drop);
    }

    /// A plain way read off a Put's destination, reliability and QoS byte is the one its options
    /// state, for every QoS byte the three setters make and for none. Turned red by a fact
    /// `PlainPutParams::of_qos` reads apart from `PublishOptions::plain_put_params`, such as the
    /// express flag or the conduit taken from another byte than the one stated.
    #[test]
    fn a_plain_way_read_off_its_qos_is_the_one_its_options_state() {
        let bytes = [
            None,
            Some(QosLevel::DEFAULT),
            Some(QosLevel::from_parts(
                Priority::RealTime,
                crate::qos::CongestionControl::Block,
                true,
            )),
            Some(QosLevel::from_parts(
                Priority::Background,
                crate::qos::CongestionControl::Drop,
                false,
            )),
        ];
        for destination in [Locality::Any, Locality::Remote, Locality::SessionLocal] {
            for reliability in [Reliability::Reliable, Reliability::BestEffort] {
                for qos in bytes {
                    let mut options = PublishOptions::put()
                        .with_locality(destination)
                        .with_reliability(reliability);
                    options.qos = qos;
                    assert_eq!(
                        PlainPutParams::of_qos(destination, options.reliable_bool(), qos),
                        options.plain_put_params(),
                        "{destination:?} {reliability:?} {qos:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn the_build_says_what_a_plain_put_gets() {
        assert_eq!(
            PublishOptions::put().plain_put_params().is_some(),
            SENDS_PLAIN_PUTS
        );
        assert!(PublishOptions::del().plain_put_params().is_none());
    }

    /// The options a plain way makes are read back as that plain way, whatever it says of its
    /// destination, reliability, priority, congestion and express: a holder that sends a plain
    /// Put the general way sends the same Put. Turned red by a fact `PlainPutParams::options`
    /// leaves out.
    #[cfg(all(feature = "codec-push", feature = "pubsub-qos"))]
    #[test]
    fn the_options_of_a_plain_way_are_that_plain_way() {
        let made = [
            PublishOptions::put(),
            PublishOptions::put()
                .with_locality(Locality::Remote)
                .with_reliability(Reliability::BestEffort),
            PublishOptions::put()
                .with_priority(Priority::RealTime)
                .with_congestion_control(CongestionControl::Block)
                .with_express(true),
            PublishOptions::put()
                .with_locality(Locality::SessionLocal)
                .with_priority(Priority::Background),
        ];
        for options in made {
            let params = options.plain_put_params().expect("a plain put");
            assert_eq!(params.options().plain_put_params(), Some(params));
        }
    }

    #[cfg(feature = "publish-statements")]
    #[test]
    fn a_publish_states_no_retry_unless_asked_and_a_retry_leaves_the_plain_lane() {
        assert_eq!(PublishOptions::put().admission_retry, None);
        assert_eq!(PublishOptions::del().admission_retry, None);
        let retry = AdmissionRetry::new(2, 7).expect("both numbers set");
        let stated = PublishOptions::put().with_admission_retry(retry);
        assert_eq!(stated.admission_retry, Some(retry));
        // The plain lane waits for room and has no retry, so a publish that states one takes the
        // general publish whatever the build says a plain Put gets.
        assert!(stated.plain_put_params().is_none());
        // Stating it leaves what else the options say alone, and survives a clone.
        assert_eq!(stated.clone().admission_retry, Some(retry));
        assert_eq!(stated.kind, SampleKind::Put);
    }

    #[cfg(feature = "publish-statements")]
    #[test]
    fn a_publish_is_not_atomic_unless_asked_and_asking_leaves_the_plain_lane() {
        assert!(!PublishOptions::put().atomic_tx);
        assert!(!PublishOptions::del().atomic_tx);
        let stated = PublishOptions::put().with_atomic_tx();
        assert!(stated.atomic_tx);
        // The plain lane sends under no reservation, so the general publish carries the request
        // whatever the build says a plain Put gets.
        assert!(stated.plain_put_params().is_none());
        assert!(stated.clone().atomic_tx, "it survives a clone");
        assert_eq!(stated.kind, SampleKind::Put);
        assert_eq!(stated.admission_retry, None, "it states nothing else");
    }

    #[cfg(feature = "publish-statements")]
    #[test]
    fn a_publish_limited_to_some_links_leaves_the_plain_lane() {
        // The plain lane writes to every face and reads no slot, so a limit it took would be
        // ignored. Any (the default) keeps the lane, and a set of every slot does not: a set is
        // a statement, whatever it contains.
        let limited = PublishOptions::put()
            .with_links(LinkRestriction::only([0u8, 2]).expect("two slots in range"));
        assert!(limited.links.is_restricted());
        assert!(limited.plain_put_params().is_none());
        let everything = PublishOptions::put()
            .with_links(LinkRestriction::only(0u8..64).expect("every slot is in range"));
        assert!(everything.plain_put_params().is_none());
        assert_eq!(
            PublishOptions::put().plain_put_params().is_some(),
            SENDS_PLAIN_PUTS,
            "an unlimited publish keeps the plain lane the build gives it",
        );
    }

    /// Each statement a publish makes is named by itself, a set of links before a retry and a
    /// retry before the all-or-none form, and the defaults name none: what an engine that honours
    /// none refuses a publish by. Turned red by a statement named by another's name, or by one
    /// that goes unnamed.
    #[cfg(feature = "publish-statements")]
    #[test]
    fn each_statement_a_publish_makes_is_named_in_its_order() {
        let retry = AdmissionRetry::new(2, 7).expect("both numbers set");
        let one = LinkRestriction::only([1u8]).expect("one slot in range");
        assert_eq!(PublishOptions::put().statement(), None);
        assert_eq!(PublishOptions::del().statement(), None);
        assert_eq!(
            PublishOptions::put().with_links(one).statement(),
            Some(StatementNotHonoured::Links)
        );
        assert_eq!(
            PublishOptions::put()
                .with_admission_retry(retry)
                .statement(),
            Some(StatementNotHonoured::AdmissionRetry)
        );
        assert_eq!(
            PublishOptions::put().with_atomic_tx().statement(),
            Some(StatementNotHonoured::AtomicTx)
        );
        assert_eq!(
            PublishOptions::put()
                .with_atomic_tx()
                .with_admission_retry(retry)
                .statement(),
            Some(StatementNotHonoured::AdmissionRetry),
            "a retry is named before the all-or-none form"
        );
        assert_eq!(
            PublishOptions::put()
                .with_atomic_tx()
                .with_admission_retry(retry)
                .with_links(one)
                .statement(),
            Some(StatementNotHonoured::Links),
            "a set of links is named first"
        );
    }

    /// Each statement is read by itself, where `statement` names only the first: an engine that
    /// carries out some of them asks each in turn. Turned red by an accessor that answers another
    /// statement's field, or one that answers a statement the defaults do not make.
    #[cfg(feature = "publish-statements")]
    #[test]
    fn each_statement_a_publish_makes_is_read_by_itself() {
        let retry = AdmissionRetry::new(2, 7).expect("both numbers set");
        let one = LinkRestriction::only([1u8]).expect("one slot in range");
        let read = |opts: PublishOptions<'_>| {
            (
                opts.states_links(),
                opts.states_admission_retry(),
                opts.states_atomic_tx(),
            )
        };
        assert_eq!(
            read(PublishOptions::put()),
            (false, false, false),
            "CONTROL"
        );
        assert_eq!(read(PublishOptions::del()), (false, false, false));
        assert_eq!(
            read(PublishOptions::put().with_links(one)),
            (true, false, false)
        );
        assert_eq!(
            read(PublishOptions::put().with_admission_retry(retry)),
            (false, true, false)
        );
        assert_eq!(
            read(PublishOptions::put().with_atomic_tx()),
            (false, false, true)
        );
        assert_eq!(
            read(
                PublishOptions::put()
                    .with_links(one)
                    .with_admission_retry(retry)
                    .with_atomic_tx()
            ),
            (true, true, true),
            "each is read where an earlier one is stated too"
        );
    }

    /// A publish that names its publisher leaves the plain lane, which reads no gate, and keeps the
    /// publisher through the options kept past their call, by either way of keeping them, as one
    /// handed to a session's holder is sent later. The CONTROL is the same publish naming none.
    /// Turned red by a plain lane that takes it, or a kept copy that drops the publisher.
    #[cfg(feature = "link-history-gate")]
    #[test]
    fn a_publish_that_names_its_publisher_is_not_plain_and_keeps_it() {
        assert_eq!(PublishOptions::put().publisher, None);
        assert_eq!(
            PublishOptions::put().plain_put_params().is_some(),
            SENDS_PLAIN_PUTS,
            "CONTROL: a put that names none is plain where the build sends plain puts"
        );
        let named = PublishOptions::put().with_publisher(7);
        assert!(named.plain_put_params().is_none());
        let (kept, _, _) = named.lend_apart();
        assert_eq!(kept.publisher, Some(7), "a kept copy keeps it");
        let (owned, _, _) = named.into_kept_parts();
        assert_eq!(owned.publisher, Some(7), "an owned copy keeps it");
    }

    /// A publish addressed to one node names it as its statement, leaves the plain lane, which
    /// writes to every face, and keeps the node through a clone and through the options kept past
    /// their call. Turned red by a target that goes unnamed, or one a kept copy drops.
    #[cfg(feature = "publish-statements")]
    #[test]
    fn a_publish_addressed_to_one_node_names_it_and_keeps_it() {
        let node = SessionZid::new(&[0xc7, 0xd1]).expect("a zid");
        assert_eq!(PublishOptions::put().target_peer(), None);
        let addressed = PublishOptions::put().with_target_peer(node);
        assert_eq!(addressed.target_peer(), Some(&[0xc7, 0xd1][..]));
        assert_eq!(
            addressed.statement(),
            Some(StatementNotHonoured::TargetPeer)
        );
        assert!(addressed.plain_put_params().is_none());
        assert_eq!(
            addressed.clone().target_peer,
            Some(node),
            "it survives a clone"
        );
        let (kept, _, _) = addressed.lend_apart();
        assert_eq!(kept.target_peer, Some(node), "a kept copy keeps it");
        let (owned, _) = addressed.into_owned_parts();
        assert_eq!(owned.target_peer, Some(node), "an owned copy keeps it");
        assert_eq!(
            PublishOptions::put()
                .with_target_peer(node)
                .with_atomic_tx()
                .statement(),
            Some(StatementNotHonoured::AtomicTx),
            "a target is named after the all-or-none form"
        );
    }

    /// A publish addressed to a set of nodes names it as its statement, after a target node,
    /// leaves the plain lane, which writes to every face, and keeps the set through a clone and
    /// in no copy kept past its call, which borrows nothing. Turned red by a set that goes unnamed,
    /// or one a kept copy holds.
    #[cfg(feature = "publish-targets")]
    #[test]
    fn a_publish_addressed_to_a_set_of_nodes_names_it_and_keeps_it_for_its_call() {
        let ids = [[0xc1; 16], [0xc2; 16]];
        let nodes = TargetNodes::new(&ids).expect("two nodes");
        assert_eq!(PublishOptions::put().target_nodes(), None);
        let addressed = PublishOptions::put().with_target_nodes(nodes);
        assert_eq!(addressed.target_nodes(), Some(nodes));
        assert_eq!(addressed.target(), Target::Nodes(nodes));
        assert_eq!(PublishOptions::put().target(), Target::Every);
        let one = SessionZid::new(&[0xc3]).expect("a zid");
        assert_eq!(
            PublishOptions::put().with_target_peer(one).target(),
            Target::Node(one.as_slice())
        );
        assert_eq!(
            addressed.clone().with_target_peer(one).target(),
            Target::Nodes(nodes),
            "a set is read before a node of its own"
        );
        assert_eq!(
            addressed.statement(),
            Some(StatementNotHonoured::TargetNodes)
        );
        assert!(addressed.plain_put_params().is_none());
        assert_eq!(
            addressed.clone().target_nodes(),
            Some(nodes),
            "it survives a clone"
        );
        let (kept, _, _) = addressed.lend_apart();
        assert_eq!(kept.target_nodes(), None, "a kept copy holds no set");
        let (owned, _) = addressed.clone().into_owned_parts();
        assert_eq!(owned.target_nodes(), None, "an owned copy holds no set");
        let node = SessionZid::new(&[0xc1]).expect("a zid");
        assert_eq!(
            PublishOptions::put()
                .with_target_nodes(nodes)
                .with_target_peer(node)
                .statement(),
            Some(StatementNotHonoured::TargetPeer),
            "a set is named after a target node"
        );
    }

    /// A publish addressed to one node keeps the fallback it states, through a clone and the
    /// copies kept past its call, as it keeps its node; one addressed to every node, or to a set of
    /// nodes, reads no fallback whatever it stated. Turned red by `node_fallback()` answering a
    /// fallback with no one node named, or by a kept copy that drops it.
    #[cfg(feature = "publish-fallback")]
    #[test]
    fn a_publishs_fallback_is_read_with_its_one_node_alone() {
        use crate::peer_target::NodeFallback;
        let node = SessionZid::new(&[0xc7, 0xd1]).expect("a zid");
        assert_eq!(PublishOptions::put().node_fallback(), NodeFallback::Nothing);
        assert_eq!(
            PublishOptions::put()
                .with_node_fallback(NodeFallback::Groups)
                .node_fallback(),
            NodeFallback::Nothing,
            "no node to fall back from"
        );
        let addressed = PublishOptions::put()
            .with_target_peer(node)
            .with_node_fallback(NodeFallback::Groups);
        assert_eq!(addressed.node_fallback(), NodeFallback::Groups);
        assert_eq!(
            addressed.statement(),
            Some(StatementNotHonoured::TargetPeer)
        );
        assert_eq!(addressed.clone().node_fallback(), NodeFallback::Groups);
        let (kept, _, _) = addressed.lend_apart();
        assert_eq!(kept.node_fallback(), NodeFallback::Groups, "a kept copy");
        let (owned, _) = addressed.clone().into_owned_parts();
        assert_eq!(owned.node_fallback(), NodeFallback::Groups, "an owned copy");
        #[cfg(feature = "publish-targets")]
        {
            let ids = [[0xc1; 16]];
            let nodes = TargetNodes::new(&ids).expect("one node");
            assert_eq!(
                addressed.with_target_nodes(nodes).node_fallback(),
                NodeFallback::Nothing,
                "a set of nodes falls back to nothing"
            );
        }
    }

    /// A report of the sends is the call's: options state one while they hold one, a clone is the
    /// same call's, the plain lane takes none, and every copy kept past the call holds none.
    /// Turned red by a kept copy that keeps the field, or by a plain Put that takes a report it
    /// cannot fill.
    #[cfg(feature = "link-report")]
    #[test]
    fn a_publishs_link_report_is_stated_for_the_call_and_never_kept_past_it() {
        use crate::link_report::{LinkOutcome, LinkReport};
        use crate::link_restriction::LinkSlot;
        #[derive(Debug)]
        struct Nothing;
        impl LinkReport for Nothing {
            fn note(
                &self,
                _: Option<LinkSlot>,
                _: Option<&crate::session_zid::SessionZid>,
                _: LinkOutcome,
            ) -> Option<usize> {
                None
            }
            fn settle(&self, _: usize, _: LinkOutcome) {}
        }
        let report = Nothing;
        assert!(!PublishOptions::put().states_link_report(), "CONTROL");
        let stated = PublishOptions::put().with_link_report(&report);
        assert!(stated.states_link_report());
        assert!(stated.clone().states_link_report(), "a clone is the call's");
        assert!(stated.plain_put_params().is_none(), "no plain lane");
        let (kept, _, _) = stated.lend_apart();
        assert!(!kept.states_link_report(), "a kept copy holds none");
        let (owned, _) = stated.into_owned_parts();
        assert!(!owned.states_link_report(), "an owned copy holds none");
    }

    /// A write of a declared entity is its payload alone only where it brings no levels, no body and
    /// asks nothing: asks lent are read as asks, whatever they say, and an empty one says nothing.
    /// Turned red by a `WriteOwn::is_none` that passes over one of its parts, or by `WriteAsks::NONE`
    /// answering a part.
    #[test]
    fn a_write_that_asks_of_its_faces_is_not_its_payload_alone() {
        assert!(<WriteOwn>::NONE.is_none());
        #[cfg(feature = "publish-statements")]
        {
            let levels = crate::qos::OwnLevels::of(Some(QosLevels {
                congestion_control: crate::qos::CongestionControl::Block,
                priority: Priority::from_wire(2),
                is_express: false,
                reliability: Reliability::Reliable,
                destination: Locality::Any,
            }));
            assert!(!<WriteOwn>::riding(levels).is_none(), "levels");
            assert!(<WriteOwn>::riding(levels).asks.is_none());
        }
        let own: WriteOwn<'_> = WriteOwn {
            asks: Some(&WriteAsks::NONE),
            ..WriteOwn::NONE
        };
        assert!(!own.is_none(), "asks");
        assert!(!WriteAsks::NONE.states_link_report());
        assert_eq!(WriteAsks::NONE.names_nodes(), None);
    }

    /// What a write asks is read back as it was laid on: a set of nodes is told from a list, an
    /// empty list is a list, and each part is laid beside the other. Turned red by a `names_nodes`
    /// that answers a list as a set, or by one part laid over the other.
    #[cfg(feature = "publish-targets")]
    #[test]
    fn what_a_write_asks_reads_back_as_it_was_laid_on() {
        let two = [[1; crate::peer_target::MAX_PEER_ID_BYTES], [2; _]];
        let set = TargetNodes::new(&two).expect("a set of nodes");
        let asks = WriteAsks::NONE.with_nodes(Some(set));
        assert_eq!((asks.names_nodes(), asks.nodes()), (Some(true), Some(set)));
        assert_eq!(asks.with_nodes(None).names_nodes(), None);
        #[cfg(feature = "publish-reached-targets")]
        for ids in [&two[..], &[][..]] {
            let list = TargetNodes::reached(ids).expect("a list of nodes");
            let asks = WriteAsks::NONE.with_nodes(Some(list));
            assert_eq!(
                (asks.names_nodes(), asks.nodes()),
                (Some(false), Some(list))
            );
        }
        #[cfg(feature = "link-report")]
        {
            struct Unread;
            impl crate::link_report::LinkReport for Unread {
                fn note(
                    &self,
                    _: Option<crate::link_restriction::LinkSlot>,
                    _: Option<&crate::session_zid::SessionZid>,
                    _: crate::link_report::LinkOutcome,
                ) -> Option<usize> {
                    None
                }
                fn settle(&self, _: usize, _: crate::link_report::LinkOutcome) {}
            }
            let report = crate::link_report::ReportRef::of(&Unread);
            let both = asks.with_link_report(Some(report));
            assert!(both.states_link_report() && both.link_report().is_some());
            assert_eq!(both.nodes(), Some(set), "beside the nodes");
            assert!(!asks.states_link_report());
        }
    }

    /// A write is left to the nodes where it says so alone, and says it beside what else it asks; the
    /// options of a publish keep it past their call. Turned red by a write that says nothing read as
    /// one left to them, or by a report passed over as nothing asked.
    #[cfg(feature = "replay-cache")]
    #[test]
    fn a_write_is_left_to_the_nodes_only_where_it_says_so() {
        let put = crate::after_answer::LeftPut::of(core::ptr::null(), 7);
        assert!(put.is_some());
        assert!(WriteAsks::NONE.left_to_nodes().is_none() && !WriteAsks::NONE.left_alone());
        let left = WriteAsks::NONE.with_left_to_nodes(put);
        assert!(left.left_to_nodes() == put && left.left_alone());
        assert!(left.with_left_to_nodes(None).left_to_nodes().is_none());
        #[cfg(feature = "publish-targets")]
        {
            let ids = [[1; crate::peer_target::MAX_PEER_ID_BYTES]];
            let set = TargetNodes::new(&ids).expect("a set of nodes");
            let both = left.with_nodes(Some(set));
            assert!(
                both.left_to_nodes() == put && !both.left_alone(),
                "it names nodes"
            );
        }
        let mut options = PublishOptions::put();
        assert!(options.left_to_nodes.is_none());
        options.left_to_nodes = put;
        assert_eq!(options.lend_apart().0.left_to_nodes, put);
        assert_eq!(options.into_owned_parts().0.left_to_nodes, put);
    }

    /// Options kept past their call restate where the publish they were made for does, and a publish says
    /// something new unless it says otherwise. Turned red by a split that leaves the mark behind, which
    /// has a heartbeat kept for later go as a value does.
    #[test]
    fn a_publish_restates_only_where_it_says_so() {
        assert!(!PublishOptions::put().restates && !PublishOptions::del().restates);
        for restates in [false, true] {
            let mut options = PublishOptions::put();
            options.restates = restates;
            assert_eq!(options.lend_apart().0.restates, restates);
            assert_eq!(options.clone().into_kept_parts().0.restates, restates);
            assert_eq!(options.into_owned_parts().0.restates, restates);
        }
    }

    /// A build without sets of nodes holds none: no publish is addressed to one. Turned red by an
    /// accessor that answers a set where the options can hold none.
    #[cfg(not(feature = "publish-targets"))]
    #[test]
    fn a_build_without_sets_of_nodes_addresses_none() {
        assert_eq!(PublishOptions::put().target_nodes(), None);
        assert_eq!(PublishOptions::del().target_nodes(), None);
    }

    /// A build without the statements holds none of them: no publish states one, and a plain Put
    /// keeps the plain lane the build gives it. Turned red by a statement answered where the
    /// options can hold none.
    #[cfg(not(feature = "publish-statements"))]
    #[test]
    fn a_build_without_the_statements_states_none() {
        assert_eq!(PublishOptions::put().statement(), None);
        assert_eq!(PublishOptions::del().statement(), None);
        let put = PublishOptions::put();
        assert!(!put.states_links());
        assert!(!put.states_admission_retry());
        assert!(!put.states_atomic_tx());
        assert_eq!(
            PublishOptions::put().plain_put_params().is_some(),
            SENDS_PLAIN_PUTS
        );
    }
}
