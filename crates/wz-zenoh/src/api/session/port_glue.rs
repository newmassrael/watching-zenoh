// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a session of this crate hands an engine through the port (`wz-capi-port`) and reads back
//! from it, in either engine's build: a publication made into the engine's options and the name the
//! wire gives its key, a subscription's sink, and a sample the engine delivers made into this
//! crate's. The engines name the same types (`wz-session-core`, `wz-capi-port`), so the one
//! reading serves both.

use wz_capi_port::{FanoutError, SubscriberSink, WireKey};
use wz_open_plan::session_defaults::PublicationQos;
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

use super::Publication;
use crate::api::{
    bytes::ZBytes,
    cancellation::SyncGroupNotifier,
    encoding::Encoding,
    handlers::{Callback, Ordered},
    key_expr::KeyExpr,
    sample::{Locality, QoS, Sample, SampleKind},
};
#[cfg(feature = "unstable")]
use crate::api::{sample::SourceInfo, timestamp_stack::TimestampSource};
#[cfg(feature = "unstable")]
use std::sync::Arc;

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
    // The priority is the protocol's byte; the engine reads it the same way.
    .with_priority(EnginePriority::from_wire(publication.priority as u8))
    .with_congestion_control(match publication.congestion_control {
        CongestionControl::Drop => EngineCongestion::Drop,
        CongestionControl::Block => EngineCongestion::Block,
        #[cfg(feature = "unstable")]
        CongestionControl::BlockFirst => EngineCongestion::BlockFirst,
    })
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
pub(super) fn encoding_of_parts(parts: Option<(u32, Option<&[u8]>)>) -> Encoding {
    parts
        .and_then(|(packed_id, schema)| {
            let id = u16::try_from(packed_id >> 1).ok()?;
            let schema = schema
                .filter(|_| packed_id & 1 == 1)
                .map(|schema| zenoh_buffers::ZSlice::from(schema.to_vec()));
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
        .with_priority(EnginePriority::from_wire(qos.priority() as u8))
        .with_congestion(match qos.congestion_control() {
            CongestionControl::Drop => EngineCongestion::Drop,
            CongestionControl::Block => EngineCongestion::Block,
            #[cfg(feature = "unstable")]
            CongestionControl::BlockFirst => EngineCongestion::BlockFirst,
        })
        .with_express(qos.express())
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

/// The sample the engine's view of a frame is.
///
/// The payload is copied out of the frame: handing it over as the frame's own bytes is the
/// zero-copy payload of slice Z2 that no engine offers yet.
/// The payload of a sample the engine hands up: the buffer of shared memory it is when the
/// reader of this crate made it (`crate::api::shm::transport`), the bytes copied out of the
/// frame otherwise.
pub(super) fn payload_of_sample(sample: &SampleRef<'_>) -> ZBytes {
    #[cfg(all(feature = "shared-memory", feature = "engine-tokio"))]
    if let Some(shared) = sample
        .payload_shared
        .and_then(crate::api::shm::transport::payload_of)
    {
        return shared;
    }
    ZBytes::from(sample.payload.to_vec())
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
