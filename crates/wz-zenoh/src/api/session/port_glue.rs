//
// Copyright (c) 2023 ZettaScale Technology
//
// This program and the accompanying materials are made available under the
// terms of the Eclipse Public License 2.0 which is available at
// http://www.eclipse.org/legal/epl-2.0, or the Apache License, Version 2.0
// which is available at https://www.apache.org/licenses/LICENSE-2.0.
//
// SPDX-License-Identifier: EPL-2.0 OR Apache-2.0
//
// Contributors:
//   ZettaScale Zenoh Team, <zenoh@zettascale.tech>
//
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
// Modified by newmassrael in 2026 for watching-zenoh. Derived from zenoh 1.10.2, file
// src/api/session.rs (https://github.com/eclipse-zenoh/zenoh, tag 1.10.2). This is a partial
// derivative and a modified one, a module of this crate's `session.rs`: what a session hands an
// engine and reads back from it in either engine's build, which was this crate's `session.rs`
// until it was read apart from the engines.

//! What a session of this crate hands an engine through the port (`wz-capi-port`) and reads back
//! from it, in either engine's build: a publication made into the engine's options and the name the
//! wire gives its key, a subscription's sink, and a sample the engine delivers made into this
//! crate's. The engines name the same types (`wz-session-core`, `wz-capi-port`), so the one
//! reading serves both.

use wz_capi_port::{
    FanoutError, FilterPlane, MatchingSink, SharedLivelinessFn, SubscriberSink, WireKey,
};
use wz_open_plan::session_defaults::PublicationQos;
use wz_session_core::declare::liveliness_sample::{LivelinessSample, LivelinessSampleKind};
use wz_session_core::declare_form::InterestAsk;
#[cfg(feature = "unstable")]
use wz_session_core::reliability::Reliability as EngineReliability;
#[cfg(feature = "unstable")]
use wz_session_core::sample::SourceInfo as EngineSourceInfo;
#[cfg(feature = "unstable")]
use wz_session_core::ts_stack::{Interception as EngineInterception, TsStack};
use wz_session_core::{
    locality::Locality as EngineLocality,
    publish_options::PublishOptions,
    qos::{CongestionControl as EngineCongestion, Priority as EnginePriority},
    sample::{EncodingHint, QosLevel, SampleKind as EngineSampleKind, TimestampHint},
    sink::SampleRef,
};
use zenoh_config::qos::PublisherQoSConfig;
use zenoh_protocol::core::{CongestionControl, ExprId};
#[cfg(feature = "unstable")]
use zenoh_protocol::network::timestamp_stack::interception_point;
use zenoh_result::ZResult;
#[cfg(feature = "unstable")]
use {
    crate::api::info::{Face, FaceSink, Link, Transport},
    wz_session_core::face::{FaceEventKind, FaceEventSink, FaceSnapshot, LinkSnapshot},
    zenoh_config::wrappers::ZenohId,
    zenoh_protocol::core::{
        Locator, Priority as WirePriority, Reliability as WireReliability, WhatAmI,
    },
};

use super::Publication;
use crate::api::{
    bytes::ZBytes,
    cancellation::SyncGroupNotifier,
    encoding::Encoding,
    handlers::{Callback, Ordered},
    key_expr::KeyExpr,
    matching::{MatchingStatus, MatchingStatusType},
    publisher::Priority,
    sample::{Locality, QoS, Sample, SampleKind},
};
#[cfg(feature = "unstable")]
use crate::api::{sample::SourceInfo, timestamp_stack::TimestampSource};
use std::sync::Arc;
#[cfg(feature = "declaration-watch")]
use {
    crate::api::declaration_watch::{DeclarationEvent, DeclarationKind},
    wz_capi_port::{DeclWatchSink, EntityRow},
    wz_session_core::decl_watch::{DeclPhase, DeclPlane, DeclWatchEvent, DeclWatchKey},
};

/// The quality of service `qos/publication` sets for a publication on `key_expr`, from `rules`,
/// the engine's one reading of the key as the open compiled it: the settings of the first rule
/// written whose key expression includes the key, or none set, in the form this crate's builders
/// write over what the application states (`PublisherBuilder::apply_qos_overwrites`). When
/// several include it, the others are said, as upstream's session says them
/// (`zenoh/src/api/session.rs` @
/// `pub(crate) fn get_publisher_qos_overwrite(&self, key_expr: &keyexpr) -> PublisherQoSConfig {`).
pub(super) fn publisher_qos_overwrite(
    rules: &PublicationQos,
    key_expr: &str,
) -> PublisherQoSConfig {
    use zenoh_config::qos::{CongestionControlConf, PriorityConf};
    // A function rather than a closure: with `unstable` every policy has a configuration word and
    // without it one has none, so the mapping is total in one build and partial in the other, and
    // one body serves both.
    fn congestion_conf(congestion: EngineCongestion) -> Option<CongestionControlConf> {
        match congestion {
            EngineCongestion::Drop => Some(CongestionControlConf::Drop),
            EngineCongestion::Block => Some(CongestionControlConf::Block),
            #[cfg(feature = "unstable")]
            EngineCongestion::BlockFirst => Some(CongestionControlConf::BlockFirst),
            // Without `unstable` the configuration of this crate cannot state it.
            #[cfg(not(feature = "unstable"))]
            EngineCongestion::BlockFirst => None,
        }
    }
    let Some(found) = rules.find(key_expr) else {
        return PublisherQoSConfig::default();
    };
    if !found.also_including.is_empty() {
        tracing::warn!(
            "Publisher declared on `{}` which is included by multiple key_exprs in qos config ({}). Using qos config for `{}`",
            key_expr,
            found.also_including.join(", "),
            found.key_expr,
        );
    }
    let defaults = found.defaults;
    PublisherQoSConfig {
        congestion_control: defaults.congestion_control.and_then(congestion_conf),
        priority: defaults.priority.and_then(|priority| match priority {
            // The configuration names no control band.
            EnginePriority::Control => None,
            EnginePriority::RealTime => Some(PriorityConf::RealTime),
            EnginePriority::InteractiveHigh => Some(PriorityConf::InteractiveHigh),
            EnginePriority::InteractiveLow => Some(PriorityConf::InteractiveLow),
            EnginePriority::DataHigh => Some(PriorityConf::DataHigh),
            EnginePriority::Data => Some(PriorityConf::Data),
            EnginePriority::DataLow => Some(PriorityConf::DataLow),
            EnginePriority::Background => Some(PriorityConf::Background),
        }),
        express: defaults.express,
        #[cfg(feature = "unstable")]
        reliability: defaults.reliability.map(|reliability| match reliability {
            EngineReliability::BestEffort => zenoh_config::qos::ReliabilityConf::BestEffort,
            EngineReliability::Reliable => zenoh_config::qos::ReliabilityConf::Reliable,
        }),
        #[cfg(feature = "unstable")]
        allowed_destination: defaults
            .allowed_destination
            .map(|destination| match destination {
                EngineLocality::Any => zenoh_config::qos::PublisherLocalityConf::Any,
                EngineLocality::SessionLocal => {
                    zenoh_config::qos::PublisherLocalityConf::SessionLocal
                }
                EngineLocality::Remote => zenoh_config::qos::PublisherLocalityConf::Remote,
            }),
    }
}

/// The bytes of the attachment `publication` carries, read where they lie when it is one
/// slice, which [`publish_options`] borrows.
pub(super) fn attachment_bytes<'p>(
    publication: &'p Publication<'_>,
) -> Option<std::borrow::Cow<'p, [u8]>> {
    publication
        .attachment
        .as_ref()
        .map(|attachment| attachment.to_bytes())
}

/// The options of the engine's publication that `publication` asks for, carrying
/// `attachment`, the bytes of its attachment, which the caller holds while the publish
/// borrows them ([`attachment_bytes`]).
///
/// The engine stamps a publication that carries no time with the node's clock when the node
/// holds one, as upstream's session does, so an absent timestamp is left absent.
pub(super) fn publish_options<'a>(
    publication: &Publication<'_>,
    attachment: Option<&'a [u8]>,
) -> PublishOptions<'a> {
    let mut options = match publication.kind {
        SampleKind::Put => PublishOptions::put(),
        SampleKind::Delete => PublishOptions::del(),
    }
    .with_locality(engine_locality(publication.destination))
    .with_links(publication.links)
    .with_priority(engine_priority(publication.priority))
    .with_congestion_control(engine_congestion(publication.congestion_control))
    .with_express(publication.is_express);
    if let Some(retry) = publication.retry {
        options = options.with_admission_retry(retry);
    }
    if publication.atomic {
        options = options.with_atomic_tx();
    }
    #[cfg(feature = "unstable")]
    {
        options = options.with_reliability(match publication.reliability {
            zenoh_protocol::core::Reliability::BestEffort => EngineReliability::BestEffort,
            zenoh_protocol::core::Reliability::Reliable => EngineReliability::Reliable,
        });
    }
    if publication.kind == SampleKind::Put {
        if let Some(hint) = encoding_hint_of(&publication.encoding) {
            options = options.with_encoding(hint);
        }
    }
    if let Some(timestamp) = &publication.timestamp {
        options = options.with_timestamp(timestamp_hint_of(timestamp));
    }
    #[cfg(feature = "unstable")]
    if let Some(info) = &publication.source_info {
        options = options.with_source_info(source_info_hint_of(info));
    }
    if let Some(attachment) = attachment {
        options = options.with_attachment(attachment);
    }
    #[cfg(feature = "unstable")]
    if publication.ts_stack.is_some() {
        options = options.with_ts_stack(
            publication.ts_stack.as_ref().map(engine_stack_of),
            publication.wire_ts_stack.as_ref().map(engine_stack_of),
        );
    }
    options
}

/// The buffer of shared memory a put of `publication` is sent from (`query_glue::shm_buffer_of`,
/// promoted as a put), the one reading either engine's put asks.
#[cfg(feature = "shared-memory")]
pub(super) fn put_buffer(
    publication: &Publication<'_>,
    peer_shares_memory: impl FnOnce() -> bool,
) -> Option<wz_session_core::extshm::ShmSendHandle> {
    super::query_glue::shm_buffer_of(
        &publication.payload,
        #[cfg(feature = "unstable")]
        publication
            .shm_promoter
            .map(|promoter| (promoter, zenoh_config::DataMessage::Put)),
        peer_shares_memory,
    )
}

/// The engine's hint for `encoding`, or `None` for the default one: it is the absence of an
/// encoding on the wire, in both crates.
pub(super) fn encoding_hint_of(encoding: &Encoding) -> Option<EncodingHint> {
    let encoding: zenoh_protocol::core::Encoding = encoding.clone().into();
    if encoding == zenoh_protocol::core::Encoding::default() {
        return None;
    }
    // The schema's bytes as they are: zenoh holds a schema as bytes, and one
    // that is not UTF-8 crosses into the engine and onto the wire unchanged.
    let schema = encoding
        .schema
        .as_ref()
        .map(|schema| schema.as_slice().to_vec());
    Some(EncodingHint {
        packed_id: (u32::from(encoding.id) << 1) | u32::from(schema.is_some()),
        schema,
    })
}

/// The encoding the parts of a hint say, as a view of a reply borrows them: the packed id and
/// the schema; none is the default one.
pub(super) fn encoding_of_parts<'a>(
    parts: Option<(
        u32,
        Option<impl Into<wz_session_core::byte_run::RunRef<'a>>>,
    )>,
) -> Encoding {
    parts
        .and_then(|(packed_id, schema)| {
            let id = u16::try_from(packed_id >> 1).ok()?;
            let schema = schema
                .filter(|_| packed_id & 1 == 1)
                .map(|schema| zenoh_buffers::ZSlice::from(schema.into().to_vec()));
            Some(zenoh_protocol::core::Encoding { id, schema })
        })
        .map(Encoding::from)
        .unwrap_or_default()
}

/// The engine's hint for `timestamp`.
pub(super) fn timestamp_hint_of(timestamp: &uhlc::Timestamp) -> TimestampHint {
    let id = timestamp.get_id();
    TimestampHint::new(
        timestamp.get_time().as_u64(),
        &id.to_le_bytes()[..id.size()],
    )
    .expect("a uhlc id is at most sixteen bytes")
}

/// The timestamp a hint says, when its id is one.
pub(super) fn timestamp_from(hint: &TimestampHint) -> Option<uhlc::Timestamp> {
    timestamp_of_parts(hint.time, &hint.zid)
}

/// The timestamp its parts say, the time and the clock's id, when the id is one.
pub(super) fn timestamp_of_parts(time: u64, id: &[u8]) -> Option<uhlc::Timestamp> {
    let id = uhlc::ID::try_from(id).ok()?;
    Some(uhlc::Timestamp::new(uhlc::NTP64(time), id))
}

/// The quality of service a level of the engine says.
pub(super) fn qos_from(level: QosLevel) -> QoS {
    let priority =
        zenoh_protocol::core::Priority::try_from(level.priority() as u8).unwrap_or_default();
    let congestion = match level.congestion() {
        EngineCongestion::Drop => CongestionControl::Drop,
        EngineCongestion::Block => CongestionControl::Block,
        #[cfg(feature = "unstable")]
        EngineCongestion::BlockFirst => CongestionControl::BlockFirst,
        #[cfg(not(feature = "unstable"))]
        EngineCongestion::BlockFirst => CongestionControl::Block,
    };
    QoS::from(zenoh_protocol::network::push::ext::QoSType::new(
        priority,
        congestion,
        level.is_express(),
    ))
}

/// The level of the engine that says `qos`.
pub(super) fn qos_level_of(qos: QoS) -> QosLevel {
    QosLevel::from_raw(0)
        .with_priority(engine_priority(qos.priority()))
        .with_congestion(engine_congestion(qos.congestion_control()))
        .with_express(qos.express())
}

/// The engine's priority for `priority`: the protocol's byte, which the engine reads the same way.
pub(super) fn engine_priority(priority: Priority) -> EnginePriority {
    EnginePriority::from_wire(priority as u8)
}

/// The engine's congestion control for `congestion_control`.
pub(super) fn engine_congestion(congestion_control: CongestionControl) -> EngineCongestion {
    match congestion_control {
        CongestionControl::Drop => EngineCongestion::Drop,
        CongestionControl::Block => EngineCongestion::Block,
        #[cfg(feature = "unstable")]
        CongestionControl::BlockFirst => EngineCongestion::BlockFirst,
    }
}

/// The engine's source information for `info`.
#[cfg(feature = "unstable")]
pub(super) fn source_info_hint_of(info: &SourceInfo) -> EngineSourceInfo {
    let zid = info.source_id.zid();
    let size = zenoh_protocol::core::ZenohIdProto::from(zid).size();
    EngineSourceInfo::new(
        &zid.to_le_bytes()[..size],
        info.source_id.eid(),
        info.source_sn,
    )
}

/// The source information the engine's says.
#[cfg(feature = "unstable")]
pub(super) fn source_info_from(info: &EngineSourceInfo) -> Option<SourceInfo> {
    let zid = zenoh_protocol::core::ZenohIdProto::try_from(&info.zid[..usize::from(info.zid_len)])
        .ok()?;
    let id = zenoh_protocol::core::EntityGlobalIdProto { zid, eid: info.eid };
    Some(SourceInfo::new(id.into(), info.sn))
}

/// The name the wire gives the key of `publication`: the literal, or a declaration and what
/// follows it.
pub(super) fn wire_key(publication: &Publication<'_>) -> WireKey {
    wire_key_of(publication.scope, publication.suffix.clone())
}

/// The name the wire gives a key that is `suffix` after the declaration `scope`, `0` for none.
pub(super) fn wire_key_of(scope: ExprId, suffix: Option<String>) -> WireKey {
    if scope == 0 {
        WireKey::literal()
    } else {
        WireKey::aliased(scope, suffix)
    }
}

/// How the peers are asked for the entities matching the key of a publisher or a querier that is
/// `suffix` after the declaration `scope`, or `None` when it writes to the session itself and
/// nobody is asked. Upstream asks for the key as the wire names it, once and for the future, with
/// no aggregation.
pub(super) fn interest_ask(
    scope: ExprId,
    suffix: Option<&str>,
    destination: Locality,
) -> Option<InterestAsk<'_>> {
    (destination != Locality::SessionLocal).then_some(InterestAsk {
        mapping_id: scope,
        suffix,
        aggregate: false,
    })
}

/// The declarations a matching status of `kind` counts, as the engine names them.
pub(super) fn plane_of(kind: MatchingStatusType) -> FilterPlane {
    match kind {
        MatchingStatusType::Subscribers => FilterPlane::Subscribers,
        MatchingStatusType::Queryables(complete_required) => {
            FilterPlane::Queryables { complete_required }
        }
    }
}

/// What the engine hands the verdicts of a matching listener to: the callback, called with
/// the status each time it changes, from whichever thread the change is seen on. The notifier
/// is let go with the last hold on it (and with a call that is still running).
pub(super) fn matching_sink(
    callback: Callback<MatchingStatus>,
    notifier: Option<SyncGroupNotifier>,
) -> MatchingSink {
    let ordered = Ordered::new(callback, notifier);
    MatchingSink::shared(move |matching| ordered.deliver(MatchingStatus { matching }))
}

/// Declare on `engine` a watch of what the peers of the session's links declare and retract of
/// `kind`, on a key that intersects `key` (every key with none), told to `callback` in the order the
/// engine hands the events out; `notifier` is let go with the callback. The engine's word for the
/// watch, which [`undeclare_decl_watch`] names it by.
#[cfg(feature = "declaration-watch")]
pub(super) fn declare_decl_watch<E>(
    engine: &E,
    kind: DeclarationKind,
    key: Option<&str>,
    callback: Callback<DeclarationEvent>,
    notifier: Option<SyncGroupNotifier>,
) -> ZResult<u64>
where
    E: wz_capi_port::SessionApi<Callbacks = wz_capi_port::PortCallbacks> + ?Sized,
{
    let plane = match kind {
        DeclarationKind::Subscriber => DeclPlane::Subscribers,
        DeclarationKind::Queryable => DeclPlane::Queryables,
        DeclarationKind::Token => DeclPlane::Tokens,
    };
    let ordered = Ordered::new(callback, notifier);
    let sink = DeclWatchSink::shared(move |event| ordered.deliver(declaration_event_of(event)));
    engine
        .declare_decl_watch(plane, DeclWatchKey { keyexpr: key }, sink)
        .map(EntityRow::bits)
        .map_err(|refused| zerror!("the engine refused a declaration watch: {refused}").into())
}

/// Undeclare on `engine` the watch [`declare_decl_watch`] answered `row` for. It does not wait for
/// a call of the watch under way on another thread: the watch's own group waits for that where the
/// program asks it to, as the other entities of the session are undeclared.
#[cfg(feature = "declaration-watch")]
pub(super) fn undeclare_decl_watch<E>(engine: &E, row: u64)
where
    E: wz_capi_port::SessionApi<Callbacks = wz_capi_port::PortCallbacks> + ?Sized,
{
    engine.undeclare_entity_detached(EntityRow::from_bits(row));
}

/// The event the program is told for `event`, which the engine lends for its call alone.
#[cfg(feature = "declaration-watch")]
fn declaration_event_of(event: DeclWatchEvent<'_>) -> DeclarationEvent {
    let peer = event
        .peer()
        .and_then(|zid| zenoh_config::wrappers::ZenohId::try_from(zid).ok());
    match event {
        DeclWatchEvent::Declared {
            id, keyexpr, phase, ..
        } => DeclarationEvent::Declared {
            id,
            key_expr: keyexpr.to_owned(),
            peer,
            initial: phase == DeclPhase::Initial,
        },
        DeclWatchEvent::Undeclared { id, keyexpr, .. } => DeclarationEvent::Undeclared {
            id,
            key_expr: (!keyexpr.is_empty()).then(|| keyexpr.to_owned()),
            peer,
        },
        DeclWatchEvent::Synced { .. } => DeclarationEvent::Synced { peer },
        DeclWatchEvent::Lost { count } => DeclarationEvent::Lost { count },
    }
}

/// The locality of the engine that is `locality`.
pub(super) fn engine_locality(locality: Locality) -> EngineLocality {
    match locality {
        Locality::Any => EngineLocality::Any,
        Locality::SessionLocal => EngineLocality::SessionLocal,
        Locality::Remote => EngineLocality::Remote,
    }
}

/// What the engine hands the samples of a subscription to: the callback, called once for each
/// sample, from whichever thread the engine delivers on, through a shared borrow. The notifier
/// is let go with the callback, after its last call.
pub(super) fn subscriber_sink(
    callback: Callback<Sample>,
    notifier: Option<SyncGroupNotifier>,
    #[cfg(feature = "unstable")] timestamps: Arc<TimestampSource>,
) -> SubscriberSink {
    let ordered = Ordered::new(callback, notifier);
    SubscriberSink::shared(move |view: &SampleRef<'_>| {
        match sample_of(
            view,
            #[cfg(feature = "unstable")]
            Some(&timestamps),
        ) {
            Ok(sample) => ordered.deliver(sample),
            Err(error) => tracing::error!("a sample could not be delivered: {error}"),
        }
    })
}

/// A payload the engine names the storage of (`SampleRef::payload_shared_owned`), held as a
/// slice: a reference to that storage, which goes home when the last slice of it drops, as
/// upstream's payload is a slice of the batch or the defragmented message it arrived in.
struct ReceivedPayload(wz_session_core::link::RxBytes);

impl std::fmt::Debug for ReceivedPayload {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.0.fmt(f)
    }
}

impl zenoh_buffers::ZSliceBuffer for ReceivedPayload {
    fn as_slice(&self) -> &[u8] {
        self.0.as_slice()
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
}

/// The payload of a sample the engine hands up: the buffer of shared memory it is when the
/// reader of this crate made it (`crate::api::shm::transport`), a reference to the storage it
/// lies in where the engine names that storage, a message rejoined from its fragments among
/// them, and the bytes copied out of the frame otherwise.
pub(super) fn payload_of_sample(sample: &SampleRef<'_>) -> ZBytes {
    #[cfg(all(feature = "shared-memory", wz_engine))]
    if let Some(shared) = sample
        .payload_shared
        .and_then(crate::api::shm::transport::payload_of)
    {
        return shared;
    }
    if let Some(received) = sample.payload_shared_owned() {
        let slice = zenoh_buffers::ZSlice::from(Arc::new(ReceivedPayload(received)));
        return ZBytes::from(zenoh_buffers::ZBuf::from(slice));
    }
    ZBytes::from(sample.payload.to_vec())
}

/// Whether `payload` is handed on as references to storage the engine received, every slice of
/// it, rather than as a copy.
#[cfg(all(test, feature = "engine-coop", not(feature = "engine-tokio")))]
pub(super) fn lies_in_received_storage(payload: &ZBytes) -> bool {
    let whole = zenoh_buffers::ZBuf::from(payload.clone());
    let mut slices = whole.zslices().peekable();
    slices.peek().is_some() && slices.all(|slice| slice.downcast_ref::<ReceivedPayload>().is_some())
}

pub(super) fn sample_of(
    sample: &SampleRef<'_>,
    #[cfg(feature = "unstable")] receive: Option<&TimestampSource>,
) -> ZResult<Sample> {
    let key_expr = KeyExpr::try_from(sample.keyexpr.to_owned())?;
    let kind = match sample.kind {
        EngineSampleKind::Put => SampleKind::Put,
        EngineSampleKind::Del => SampleKind::Delete,
    };
    let encoding = encoding_of_parts(sample.encoding);
    let timestamp = sample
        .timestamp
        .and_then(|(time, zid)| timestamp_of_parts(time, zid));
    let qos = sample.qos.map_or_else(QoS::default, qos_from);
    Ok(Sample {
        key_expr,
        payload: payload_of_sample(sample),
        kind,
        encoding,
        timestamp,
        qos,
        #[cfg(feature = "unstable")]
        reliability: match sample.reliability {
            EngineReliability::BestEffort => zenoh_protocol::core::Reliability::BestEffort,
            EngineReliability::Reliable => zenoh_protocol::core::Reliability::Reliable,
        },
        #[cfg(feature = "unstable")]
        source_info: sample.source_info.and_then(source_info_from),
        attachment: sample.attachment.map(|bytes| ZBytes::from(bytes.to_vec())),
        #[cfg(feature = "unstable")]
        timestamp_stack: sample
            .ts_stack
            .and_then(|stack| received_stack(stack, sample.routed, receive)),
    })
}

/// The timestamp stack of a message as the application is given it: what the nodes it crossed
/// recorded, and what this node records on delivering it when it is the point asked for.
/// `None` for a stack that cannot be read.
#[cfg(feature = "unstable")]
pub(super) fn received_stack(
    stack: &TsStack,
    routed: bool,
    receive: Option<&TimestampSource>,
) -> Option<crate::api::timestamp_stack::TimestampStack> {
    let mut stack = protocol_stack_of(stack);
    if let Some(source) = receive {
        // A message that came in over a link was routed by this node on its way, and one the
        // session published itself was not.
        if routed {
            source.record(&mut stack, interception_point::ROUTE);
        }
        source.record(&mut stack, interception_point::RECEIVE);
    }
    crate::api::timestamp_stack::TimestampStack::try_from(&stack).ok()
}

/// The stack of this crate's protocol types that the engine's stack says.
#[cfg(feature = "unstable")]
pub(super) fn protocol_stack_of(
    stack: &TsStack,
) -> zenoh_protocol::network::timestamp_stack::TimestampStack {
    zenoh_protocol::network::timestamp_stack::TimestampStack {
        conf_flags: stack.conf_flags,
        stack: stack
            .stack
            .iter()
            .map(
                |record| zenoh_protocol::network::timestamp_stack::Interception {
                    flags: record.flags,
                    timestamp: record.timestamp.clone(),
                },
            )
            .collect(),
    }
}

/// The engine's stack that a stack of this crate's protocol types says.
#[cfg(feature = "unstable")]
pub(super) fn engine_stack_of(
    stack: &zenoh_protocol::network::timestamp_stack::TimestampStack,
) -> TsStack {
    TsStack {
        conf_flags: stack.conf_flags,
        stack: stack
            .stack
            .iter()
            .map(|record| EngineInterception {
                flags: record.flags,
                timestamp: record.timestamp.clone(),
            })
            .collect(),
    }
}

/// A publication the engine refused.
pub(super) fn publish_error(
    refusal: FanoutError,
    publication: &Publication<'_>,
) -> zenoh_result::Error {
    match refusal {
        FanoutError::ExceedsCapacity => zerror!(
            "the publication on {} is larger than what the session can send (its key \
             or its payload exceeds the capacity of the codec)",
            publication.key
        )
        .into(),
        FanoutError::NotHonoured(statement) => zerror!(
            "the publication on {} states what the engine does not carry out, and nothing \
             was sent: {}",
            publication.key,
            statement
        )
        .into(),
        FanoutError::HeldConduit => zerror!(
            "the publication on {} was dropped: another sender held its conduit and the \
             session's queue profile drops such a publication at once and reports it",
            publication.key
        )
        .into(),
        FanoutError::Expired => zerror!(
            "the publication on {} was dropped: its link took nothing of it within the \
             deadline, and the session's tx-expiry-keeps-session policy kept the session",
            publication.key
        )
        .into(),
        FanoutError::RetriedChain => zerror!(
            "the publication on {} states a retry, and on a link it is a chain of \
             fragments longer than that link's queue holds, which only a send that waits \
             begins: it was not sent on that link",
            publication.key
        )
        .into(),
        FanoutError::NoRoom => zerror!(
            "the publication on {} was not sent: its link had no room for it, and its \
             sender, the session's reader, may not wait for room",
            publication.key
        )
        .into(),
    }
}

// What a liveliness subscription is handed by either engine: a callback minted for each leg the
// engine tells it through, and the sample a token coming or going is made into.

/// What the engine hands the changes of a liveliness subscription to: a callback minted for
/// each leg the engine tells the subscription through, called once for each token that comes
/// alive (a put) or is retracted (a delete) there, from whichever thread the engine delivers
/// on. The legs share what the subscription holds, and the notifier is let go with the last of
/// them.
pub(super) fn liveliness_legs(
    callback: Callback<Sample>,
    notifier: Option<SyncGroupNotifier>,
) -> impl Fn() -> Box<SharedLivelinessFn> + Send + Sync + 'static {
    struct Delivery {
        ordered: Arc<Ordered<Sample>>,
    }
    let delivery = Arc::new(Delivery {
        ordered: Ordered::new(callback, notifier),
    });
    let presence = Arc::new(std::sync::Mutex::new(Presence::default()));
    move || -> Box<SharedLivelinessFn> {
        let delivery = Arc::clone(&delivery);
        let leg = PresenceLeg::mint(&presence);
        Box::new(move |change: LivelinessSample<'_>| {
            let told = match change.kind {
                LivelinessSampleKind::Put => leg.arrives(change.keyexpr, change.token_id),
                LivelinessSampleKind::Delete => leg.leaves(change.keyexpr, change.token_id),
            };
            if !told {
                return;
            }
            match liveliness_sample_of(&change) {
                Ok(sample) => delivery.ordered.deliver(sample),
                Err(error) => {
                    tracing::error!("a liveliness change could not be delivered: {error}")
                }
            }
        })
    }
}

/// Which tokens a liveliness subscription has been told of, by key: a token is alive on a key
/// while any source holds one there, and the subscriber hears of the key when the first comes
/// and of its going when the last is retracted. Upstream's routing tables do this between a
/// node's faces and its session (a key has one declaration toward the session however many
/// tokens sit on it, and the same session may declare several), and this engine's session is
/// told by each face directly. A source is a leg of the subscription (a face, or the session
/// itself) and the id the token has there.
#[derive(Default)]
struct Presence {
    next_leg: u64,
    alive: std::collections::HashMap<String, std::collections::HashSet<(u64, u64)>>,
}

/// One leg's view of the [`Presence`] its subscription shares.
struct PresenceLeg {
    presence: Arc<std::sync::Mutex<Presence>>,
    leg: u64,
}

impl PresenceLeg {
    fn mint(presence: &Arc<std::sync::Mutex<Presence>>) -> Self {
        let mut shared = presence
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let leg = shared.next_leg;
        shared.next_leg += 1;
        Self {
            presence: Arc::clone(presence),
            leg,
        }
    }

    /// Token `id` is alive on `key` at this leg: whether it is the first source of the key.
    fn arrives(&self, key: &str, id: u64) -> bool {
        let mut shared = self
            .presence
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let sources = shared.alive.entry(key.to_owned()).or_default();
        let first = sources.is_empty();
        sources.insert((self.leg, id));
        first
    }

    /// Token `id` is retracted on `key` at this leg: whether no source of the key is left. A
    /// retraction of a token this leg never told of (one a peer names by its key) is told when
    /// nothing else keeps the key alive.
    fn leaves(&self, key: &str, id: u64) -> bool {
        let mut shared = self
            .presence
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let Some(sources) = shared.alive.get_mut(key) else {
            return true;
        };
        sources.remove(&(self.leg, id));
        if sources.is_empty() {
            shared.alive.remove(key);
            true
        } else {
            false
        }
    }
}

impl Drop for PresenceLeg {
    /// A leg that goes (its face is down) holds no token alive any longer.
    fn drop(&mut self) {
        let mut shared = self
            .presence
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let leg = self.leg;
        shared.alive.retain(|_, sources| {
            sources.retain(|(source, _)| *source != leg);
            !sources.is_empty()
        });
    }
}

/// The sample a token coming alive or going is: its key, with no payload, as upstream makes
/// it.
fn liveliness_sample_of(change: &LivelinessSample<'_>) -> ZResult<Sample> {
    Ok(Sample {
        key_expr: KeyExpr::try_from(change.keyexpr.to_owned())?,
        payload: ZBytes::new(),
        kind: match change.kind {
            LivelinessSampleKind::Put => SampleKind::Put,
            LivelinessSampleKind::Delete => SampleKind::Delete,
        },
        encoding: Encoding::default(),
        timestamp: None,
        qos: QoS::default(),
        #[cfg(feature = "unstable")]
        reliability: zenoh_protocol::core::Reliability::Reliable,
        #[cfg(feature = "unstable")]
        source_info: None,
        attachment: None,
        #[cfg(feature = "unstable")]
        timestamp_stack: None,
    })
}

// What a face watch is handed by either engine: the face a snapshot of the engine describes, as
// the Rust API reports it.

/// The face a snapshot of the engine describes, as the Rust API reports it, or `None` for a
/// peer whose role the 2-bit wire form of the engine does not name.
#[cfg(feature = "unstable")]
pub(super) fn face_of(snapshot: &FaceSnapshot) -> Option<Face> {
    let whatami = match snapshot.whatami {
        0 => WhatAmI::Router,
        1 => WhatAmI::Peer,
        2 => WhatAmI::Client,
        _ => return None,
    };
    let transport = Transport {
        zid: ZenohId::try_from(snapshot.zid.as_slice()).ok()?,
        whatami,
        is_qos: snapshot.is_qos,
        is_multicast: snapshot.is_multicast,
        #[cfg(feature = "shared-memory")]
        is_shm: snapshot.is_shm,
    };
    let links = snapshot
        .links
        .iter()
        .filter_map(|link| link_of(&transport, link))
        .collect();
    Some(Face { transport, links })
}

/// The link a snapshot describes under `transport`. A locator the Rust API cannot hold leaves
/// the link out and says so: it is a link the engine reports in words no zenoh peer reads.
#[cfg(feature = "unstable")]
fn link_of(transport: &Transport, link: &LinkSnapshot) -> Option<Link> {
    let locator = |text: &str| match Locator::try_from(text) {
        Ok(locator) => Some(locator),
        Err(error) => {
            tracing::warn!(
                "a link of the engine has the locator {text:?}, which is no locator: {error}"
            );
            None
        }
    };
    let is_qos = transport.is_qos;
    Some(Link {
        zid: transport.zid,
        src: locator(&link.src)?,
        dst: locator(&link.dst)?,
        group: match &link.group {
            Some(group) => Some(locator(&group.locator)?),
            None => None,
        },
        mtu: link.mtu,
        is_streamed: link.is_streamed(),
        // Upstream reads a lookup that failed as no interface at all, and so does this.
        interfaces: link.interfaces.clone().unwrap_or_default(),
        auth_identifier: link.auth_identifier().map(str::to_owned),
        // A transport that negotiated QoS reports the priorities its links carry, all of them
        // when the endpoint names none, from the highest priority, the lowest number
        // (`zenoh/src/api/info.rs` @ `lowest numerical value`), and whether the link delivers
        // reliably.
        // The band and the class the handshake negotiated for the link, when the endpoint
        // named them (`prio=` and `rel=`), else every priority and what the protocol is.
        priorities: is_qos.then(|| {
            link.priorities
                .unwrap_or((WirePriority::MAX as u8, WirePriority::MIN as u8))
        }),
        reliability: is_qos.then(|| match link.reliable.or_else(|| link.is_reliable()) {
            Some(true) => WireReliability::Reliable,
            Some(false) | None => WireReliability::BestEffort,
        }),
    })
}

/// `sink` as the sink of the engine's face watch: a face that comes up is a `Put` and one that
/// goes down a `Delete`. A link of a face that stands is no face that came or went: the tokio
/// engine tells none, and one told is passed over.
#[cfg(feature = "unstable")]
pub(super) fn face_sink(sink: FaceSink) -> FaceEventSink {
    FaceEventSink::of_arc(Arc::new(
        move |event: FaceEventKind, snapshot: &FaceSnapshot| {
            if !event.of_face() {
                return;
            }
            if let Some(face) = face_of(snapshot) {
                let kind = if event.is_arrival() {
                    SampleKind::Put
                } else {
                    SampleKind::Delete
                };
                sink(kind, &face);
            }
        },
    ))
}

#[cfg(test)]
mod interest_tests {
    use super::*;

    /// The peers are asked for the entities of the key as the wire names it, with no aggregation,
    /// unless the entity writes to the session itself. Turned red by an ask made for a session-local
    /// publisher, or one that renames the key or aggregates.
    #[test]
    fn the_peers_are_asked_for_a_key_unless_the_entity_stays_in_the_session() {
        for destination in [Locality::Any, Locality::Remote] {
            let ask = interest_ask(7, Some("leaf"), destination).expect("the peers are asked");
            assert_eq!(ask.mapping_id, 7);
            assert_eq!(ask.suffix, Some("leaf"));
            assert!(!ask.aggregate, "upstream asks for no aggregation");
        }
        assert!(
            interest_ask(7, None, Locality::SessionLocal).is_none(),
            "nobody is asked for an entity that writes to the session itself"
        );
    }
}

#[cfg(test)]
mod presence_tests {
    use super::*;

    fn legs(n: usize) -> Vec<PresenceLeg> {
        let presence = Arc::new(std::sync::Mutex::new(Presence::default()));
        (0..n).map(|_| PresenceLeg::mint(&presence)).collect()
    }

    #[test]
    fn a_key_is_told_when_its_first_token_comes_and_its_last_goes() {
        let leg = legs(1).remove(0);
        assert!(leg.arrives("a/b", 1));
        assert!(!leg.arrives("a/b", 2), "a second token on the key");
        assert!(!leg.leaves("a/b", 1), "one of two is retracted");
        assert!(leg.leaves("a/b", 2), "the last one");
        assert!(leg.arrives("a/b", 3), "the key is alive again");
    }

    #[test]
    fn tokens_of_two_faces_on_one_key_keep_it_alive_together() {
        let mut all = legs(2);
        let (first, second) = (all.remove(0), all.remove(0));
        // The same id at two faces is two tokens.
        assert!(first.arrives("k", 7));
        assert!(!second.arrives("k", 7));
        assert!(!first.leaves("k", 7));
        assert!(second.leaves("k", 7));
    }

    #[test]
    fn a_retraction_of_a_key_nobody_told_of_is_told() {
        let leg = legs(1).remove(0);
        assert!(leg.leaves("sourced/key", 0));
    }

    #[test]
    fn a_leg_that_goes_keeps_nothing_alive() {
        let mut all = legs(2);
        let (first, second) = (all.remove(0), all.remove(0));
        assert!(first.arrives("k", 1));
        assert!(!second.arrives("k", 1));
        drop(first);
        assert!(second.leaves("k", 1), "the other face's token was the last");
    }
}
