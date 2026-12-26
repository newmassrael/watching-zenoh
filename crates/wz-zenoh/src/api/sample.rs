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
// src/api/sample.rs (https://github.com/eclipse-zenoh/zenoh, tag 1.10.2).

//! Sample primitives
use std::{convert::TryFrom, fmt, mem};

use serde::{Deserialize, Serialize};
use zenoh_config::qos::PublisherLocalityConf;
#[cfg(feature = "unstable")]
use zenoh_config::wrappers::EntityGlobalId;
use zenoh_config::wrappers::ZenohId;
#[cfg(feature = "unstable")]
use zenoh_protocol::core::Reliability;
use zenoh_protocol::{
    core::{CongestionControl, Timestamp},
    network::{declare::ext::QoSType, push},
    zenoh::PushBody,
};
use zenoh_result::ZResult;

#[cfg(feature = "unstable")]
use crate::api::timestamp_stack::TimestampStack;
use crate::api::{
    builders::sample::QoSBuilderTrait, bytes::ZBytes, encoding::Encoding,
    handlers::CallbackParameter, key_expr::KeyExpr, publisher::Priority,
};

/// The sequence number of the [`Sample`] from the source.
#[zenoh_macros::unstable]
pub type SourceSn = u32;

/// The locality of samples/queries to be received by subscribers/queryables or targeted by publishers/queriers.
///
/// There are queryable's [`allowed_origin`](crate::query::QueryableBuilder::allowed_origin) and
/// subscriber's [`allowed_origin`](crate::pubsub::SubscriberBuilder::allowed_origin) settings and
/// publishers's [`allowed_destination`](crate::pubsub::PublisherBuilder::allowed_destination) and
/// querier's [`allowed_destination`](crate::query::QuerierBuilder::allowed_destination) settings
/// which allows to restrict the connection to only local or only remote entities.
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub enum Locality {
    /// Request / serve data only to entities in the same session
    SessionLocal,
    /// Request / serve data only to remote entities (not in the same session)
    Remote,
    #[default]
    /// Request / serve data to both local and remote entities
    Any,
}

impl From<PublisherLocalityConf> for Locality {
    fn from(value: PublisherLocalityConf) -> Self {
        match value {
            PublisherLocalityConf::SessionLocal => Self::SessionLocal,
            PublisherLocalityConf::Remote => Self::Remote,
            PublisherLocalityConf::Any => Self::Any,
        }
    }
}

impl From<Locality> for PublisherLocalityConf {
    fn from(value: Locality) -> Self {
        match value {
            Locality::SessionLocal => Self::SessionLocal,
            Locality::Remote => Self::Remote,
            Locality::Any => Self::Any,
        }
    }
}

/// The links an entity may use, beside its [`Locality`]: what the engine's link slots are
/// matched against. A build with no engine has no links to tell apart, so it carries none.
#[cfg(wz_engine)]
pub(crate) type Links = wz_session_core::link_restriction::LinkRestriction;

/// The links an entity may use. A build with no engine has no links to tell apart, so the one
/// value there is is "any".
#[cfg(not(wz_engine))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Links;

/// What an entity that states no links has: every link.
#[cfg(wz_engine)]
pub(crate) const ANY_LINKS: Links = Links::Any;

/// What an entity that states no links has: every link.
#[cfg(not(wz_engine))]
pub(crate) const ANY_LINKS: Links = Links;

/// The policies of the session an entity is declared on: the snapshot its engine was opened
/// with, which decides what an entity may state.
#[cfg(wz_engine)]
pub(crate) type Policy = wz_session_core::policy::SessionPolicy;

/// The policies of the session an entity is declared on. A build with no engine opens no
/// session, so there is no snapshot to hold.
#[cfg(not(wz_engine))]
pub(crate) type Policy = std::convert::Infallible;

/// Whether the session whose snapshot is `policy` lets an entity be limited to `links`: an
/// unrestricted set always, a restricted one only when its `entity-link-restriction` policy is
/// on. The refusal is the policy's own text, as an error of the call that stated the set.
#[cfg(wz_engine)]
pub(crate) fn admit_links(links: Links, policy: &Policy) -> ZResult<()> {
    if !links.is_restricted() {
        return Ok(());
    }
    links
        .admit_by(policy)
        .map(|_admitted| ())
        .map_err(|refusal| zerror!("{refusal}").into())
}

/// A build with no engine states no set of links, so there is nothing to admit.
#[cfg(not(wz_engine))]
pub(crate) fn admit_links(_links: Links, _policy: &Policy) -> ZResult<()> {
    Ok(())
}

/// What a publish may state for the case where no link had room: how often it is offered again,
/// and how long it waits between the offers. A build with no engine has no links to lack room,
/// so the one value there is is "none".
#[cfg(wz_engine)]
pub(crate) type Retry = Option<wz_session_core::admission_retry::AdmissionRetry>;

/// What a publish may state for the case where no link had room. A build with no engine has no
/// links to lack room, so the one value there is is "none".
#[cfg(not(wz_engine))]
pub(crate) type Retry = Option<std::convert::Infallible>;

/// What a publish that states no retry has: it waits for room, as upstream's does.
pub(crate) const NO_RETRY: Retry = None;

/// The one node a query is addressed to, by the identity its link's handshake gave it.
pub(crate) type TargetPeer = Option<ZenohId>;

/// What a query that names no node has: every link that has a matching queryable.
pub(crate) const NO_PEER: TargetPeer = None;

/// Whether the session whose snapshot is `policy` lets a publish state `retry`: none always, one
/// only when its `publisher-admission-retry` policy is on and its numbers are ones the policy
/// accepts. The refusal is the policy's own text, as an error of the call that stated the retry.
#[cfg(wz_engine)]
pub(crate) fn admit_retry(retry: Retry, policy: &Policy) -> ZResult<()> {
    wz_session_core::admission_retry::admit_by(retry, policy)
        .map_err(|refusal| zerror!("{refusal}").into())
}

/// A build with no engine states no retry, so there is nothing to admit.
#[cfg(not(wz_engine))]
pub(crate) fn admit_retry(_retry: Retry, _policy: &Policy) -> ZResult<()> {
    Ok(())
}

/// Whether a publish states that it reaches every link it may use or none.
pub(crate) type Atomic = bool;

/// What a publish that states nothing has: each link on its own terms, as upstream's does.
pub(crate) const NOT_ATOMIC: Atomic = false;

/// Whether the session whose snapshot is `policy` lets a publish state the all-or-none form:
/// unstated always, stated only when its `multi-route-atomic-tx` policy is on. The refusal is the
/// policy's own text, as an error of the call that stated it.
#[cfg(wz_engine)]
pub(crate) fn admit_atomic(atomic: Atomic, policy: &Policy) -> ZResult<()> {
    wz_session_core::atomic_tx::admit_by(atomic, policy)
        .map_err(|refusal| zerror!("{refusal}").into())
}

/// A build with no engine has no links to reach, so nothing is stated and nothing to admit.
#[cfg(not(wz_engine))]
pub(crate) fn admit_atomic(_atomic: Atomic, _policy: &Policy) -> ZResult<()> {
    Ok(())
}

/// What a publication states of the links it goes on, each member wz's own: the ones it may use, the
/// retry for the case where none had room, and whether it reaches every one or none. A publisher
/// keeps what its declaration stated, for every write of it.
#[derive(Clone, Copy, Debug)]
pub(crate) struct LinkTerms {
    pub(crate) links: Links,
    pub(crate) retry: Retry,
    pub(crate) atomic: Atomic,
}

impl LinkTerms {
    /// What a publication that states nothing has, as upstream's does.
    pub(crate) const UNSTATED: Self = Self {
        links: ANY_LINKS,
        retry: NO_RETRY,
        atomic: NOT_ATOMIC,
    };

    /// These terms, where the session whose snapshot is `policy` lets a publication state each: the
    /// refusal is the first policy's own that does not.
    pub(crate) fn admitted(self, policy: &Policy) -> ZResult<Self> {
        admit_links(self.links, policy)?;
        admit_retry(self.retry, policy)?;
        admit_atomic(self.atomic, policy)?;
        Ok(self)
    }
}

/// What becomes of the writes of a publisher that state a time of their own, settled when the
/// publisher is declared: the `entity-timestamp-opt-in` policy is bound to it there.
#[derive(Clone, Copy, Debug)]
pub(crate) enum TimedWrites {
    /// Each is sent with the time it states: the policy is off, or the publisher was declared to
    /// stamp (`advanced_host::declare_stamping`).
    Sent,
    /// Each is refused: the policy is on, and the publisher was not declared to stamp.
    #[cfg(wz_engine)]
    Refused,
}

impl TimedWrites {
    /// Those of a publisher that is not declared to stamp, on the session whose snapshot is
    /// `policy`.
    #[cfg(wz_engine)]
    pub(crate) fn unasked(policy: &Policy) -> Self {
        use wz_session_core::timestamp_visibility::{exposed_by, HIDES};
        if HIDES && !exposed_by(policy) {
            Self::Refused
        } else {
            Self::Sent
        }
    }

    /// A build with no engine opens no session, so no publisher is declared.
    #[cfg(not(wz_engine))]
    pub(crate) fn unasked(_policy: &Policy) -> Self {
        Self::Sent
    }

    /// Whether a write that states `time` is sent: one that states none always. The refusal is the
    /// policy's own text, as an error of the write that stated the time.
    pub(crate) fn admit(self, time: Option<&uhlc::Timestamp>) -> ZResult<()> {
        match (self, time) {
            #[cfg(wz_engine)]
            (Self::Refused, Some(_)) => {
                Err(zerror!("{}", wz_capi_port::StatementNotHonoured::StampedPut).into())
            }
            _ => Ok(()),
        }
    }
}

/// The identity the engine names the node `zid` by, at the size it has.
#[cfg(wz_engine)]
pub(crate) fn peer_zid(zid: ZenohId) -> wz_session_core::session_zid::SessionZid {
    let zid = zenoh_protocol::core::ZenohIdProto::from(zid);
    wz_session_core::session_zid::SessionZid::new(&zid.to_le_bytes()[..zid.size()])
        .expect("a zenoh id is one to sixteen bytes and never zero")
}

/// Whether the session whose snapshot is `policy` lets a query name `peer`: no node always, one
/// only when its `targeted-query` policy is on. The refusal is the policy's own text, as an error
/// of the call that named the node.
#[cfg(wz_engine)]
pub(crate) fn admit_target(peer: TargetPeer, policy: &Policy) -> ZResult<()> {
    let Some(zid) = peer else {
        return Ok(());
    };
    wz_session_core::peer_target::admit_by(Some(peer_zid(zid).as_slice()), policy)
        .map_err(|refusal| zerror!("{refusal}").into())
}

/// A build with no engine names no node, so there is nothing to admit.
#[cfg(not(wz_engine))]
pub(crate) fn admit_target(_peer: TargetPeer, _policy: &Policy) -> ZResult<()> {
    Ok(())
}

/// Information on the source of a zenoh [`Sample`].
///
/// [`SourceInfo`] is metadata attached to a [`Sample`] or [`crate::query::Query`]. It contains
/// the unique identifier of the zenoh entity that published the sample or issued the query,
/// and a sequence number for the sample or query itself.
///
/// It is the sender's responsibility to include [`SourceInfo`] when desired and to
/// assign the entity identifier and sequence number. The entity
/// identifier [`EntityGlobalId`] can be obtained by the `id()` method of
/// each entity (e.g., [`Session::id()`](crate::session::Session::id()),
/// [`Publisher::id()`](crate::pubsub::Publisher::id()), etc.).
///
/// The base zenoh primitives only transmit [`SourceInfo`] without
/// any additional processing or validation.
/// The [`Advanced pub/sub`](https://docs.rs/zenoh-ext/latest/zenoh_ext/#advanced-pubsub)
/// uses it for missing sample detection, reordering, and duplicate detection.
#[zenoh_macros::unstable]
#[derive(Debug, Clone)]
pub struct SourceInfo {
    pub(crate) source_id: EntityGlobalId,
    pub(crate) source_sn: SourceSn,
}

#[zenoh_macros::unstable]
impl SourceInfo {
    #[zenoh_macros::unstable]
    /// Build a new [`SourceInfo`].
    pub fn new(source_id: EntityGlobalId, source_sn: SourceSn) -> Self {
        Self {
            source_id,
            source_sn,
        }
    }

    #[zenoh_macros::unstable]
    /// The [`EntityGlobalId`] of the zenoh entity that published the [`Sample`] in question.
    pub fn source_id(&self) -> &EntityGlobalId {
        &self.source_id
    }

    #[zenoh_macros::unstable]
    /// The sequence number of the [`Sample`] from the source.
    pub fn source_sn(&self) -> SourceSn {
        self.source_sn
    }
}

#[zenoh_macros::unstable]
impl<const ID: u8> From<zenoh_protocol::zenoh::ext::SourceInfoType<ID>> for SourceInfo {
    fn from(value: zenoh_protocol::zenoh::ext::SourceInfoType<ID>) -> Self {
        SourceInfo {
            source_id: value.id.into(),
            source_sn: value.sn,
        }
    }
}

#[zenoh_macros::unstable]
impl<const ID: u8> From<SourceInfo> for zenoh_protocol::zenoh::ext::SourceInfoType<ID> {
    fn from(value: SourceInfo) -> Self {
        zenoh_protocol::zenoh::ext::SourceInfoType {
            id: value.source_id.into(),
            sn: value.source_sn,
        }
    }
}

/// The kind of a `Sample`.
#[repr(u8)]
#[derive(Debug, Default, Copy, Clone, PartialEq, Eq, Deserialize, Serialize)]
pub enum SampleKind {
    /// if the `Sample` was issued by a `put` operation.
    #[default]
    Put = 0,
    /// if the `Sample` was issued by a `delete` operation.
    Delete = 1,
}

impl fmt::Display for SampleKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SampleKind::Put => write!(f, "PUT"),
            SampleKind::Delete => write!(f, "DELETE"),
        }
    }
}

impl TryFrom<u64> for SampleKind {
    type Error = u64;
    fn try_from(kind: u64) -> Result<Self, u64> {
        match kind {
            0 => Ok(SampleKind::Put),
            1 => Ok(SampleKind::Delete),
            _ => Err(kind),
        }
    }
}

/// Structure with public fields for a sample. It allows destructuring a [`Sample`] into
/// variables without having to use `clone()` on the getter methods of the [`Sample`] struct.
///
/// # Example:
/// ```rust
/// # #[tokio::main]
/// # async fn main() {
/// use zenoh::sample::{Sample, SampleFields, SampleBuilder, SampleKind};
/// use zenoh::key_expr::KeyExpr;
/// let sample: Sample = SampleBuilder::put(KeyExpr::try_from("example/key").unwrap(), "Hello, World!")
///     .into();
/// let fields: SampleFields = sample.into();
/// let SampleFields {
///    key_expr,
///    payload,
///    kind,
///    ..
/// } = fields;
/// assert_eq!(key_expr.to_string(), "example/key");
/// assert_eq!(payload.try_to_string().unwrap(), "Hello, World!");
/// assert_eq!(kind, SampleKind::Put);
/// # }
/// ```
#[derive(Debug, Clone)]
pub struct SampleFields {
    pub key_expr: KeyExpr<'static>,
    pub payload: ZBytes,
    pub kind: SampleKind,
    pub encoding: Encoding,
    pub timestamp: Option<Timestamp>,
    pub express: bool,
    pub priority: Priority,
    pub congestion_control: CongestionControl,
    #[cfg(feature = "unstable")]
    pub reliability: Reliability,
    #[cfg(feature = "unstable")]
    pub source_info: Option<SourceInfo>,
    #[cfg(feature = "unstable")]
    pub timestamp_stack: Option<TimestampStack>,
    pub attachment: Option<ZBytes>,
}

impl From<Sample> for SampleFields {
    fn from(sample: Sample) -> Self {
        SampleFields {
            key_expr: sample.key_expr,
            payload: sample.payload,
            kind: sample.kind,
            encoding: sample.encoding,
            timestamp: sample.timestamp,
            express: sample.qos.express(),
            priority: sample.qos.priority(),
            congestion_control: sample.qos.congestion_control(),
            #[cfg(feature = "unstable")]
            reliability: sample.reliability,
            #[cfg(feature = "unstable")]
            source_info: sample.source_info,
            #[cfg(feature = "unstable")]
            timestamp_stack: sample.timestamp_stack,
            attachment: sample.attachment,
        }
    }
}

/// The `Sample` structure is the data unit received
/// by [`Subscriber`](crate::pubsub::Subscriber) or [`Querier`](crate::query::Querier)
/// or [`Session::get`](crate::session::Session::get).
/// It contains the payload and all metadata associated with the data.
#[non_exhaustive]
#[derive(Clone, Debug)]
pub struct Sample {
    pub(crate) key_expr: KeyExpr<'static>,
    pub(crate) payload: ZBytes,
    pub(crate) kind: SampleKind,
    pub(crate) encoding: Encoding,
    pub(crate) timestamp: Option<Timestamp>,
    pub(crate) qos: QoS,
    #[cfg(feature = "unstable")]
    pub(crate) reliability: Reliability,
    #[cfg(feature = "unstable")]
    pub(crate) source_info: Option<SourceInfo>,
    pub(crate) attachment: Option<ZBytes>,
    #[cfg(feature = "unstable")]
    pub(crate) timestamp_stack: Option<TimestampStack>,
}

impl Sample {
    /// Gets the key expression on which this Sample was published.
    #[inline]
    pub fn key_expr(&self) -> &KeyExpr<'static> {
        &self.key_expr
    }

    /// Gets the payload of this Sample.
    #[inline]
    pub fn payload(&self) -> &ZBytes {
        &self.payload
    }

    /// Gets the payload of this Sample.
    #[inline]
    pub fn payload_mut(&mut self) -> &mut ZBytes {
        &mut self.payload
    }

    /// Gets the kind of this Sample.
    #[inline]
    pub fn kind(&self) -> SampleKind {
        self.kind
    }

    /// Gets the encoding of this sample.
    #[inline]
    pub fn encoding(&self) -> &Encoding {
        &self.encoding
    }

    /// Gets the timestamp of this Sample.
    #[inline]
    pub fn timestamp(&self) -> Option<&Timestamp> {
        self.timestamp.as_ref()
    }

    /// Gets the [`CongestionControl`] applied when routing the data.
    pub fn congestion_control(&self) -> CongestionControl {
        self.qos.congestion_control()
    }

    /// Gets the [`Priority`] of this Sample.
    pub fn priority(&self) -> Priority {
        self.qos.priority()
    }

    /// Gets the reliability of this Sample.
    #[zenoh_macros::unstable]
    pub fn reliability(&self) -> Reliability {
        self.reliability
    }

    /// Gets the express flag value. If `true`, the message is not batched during transmission, in order to reduce latency.
    pub fn express(&self) -> bool {
        self.qos.express()
    }

    /// Gets info on the source of this Sample as an optional [`SourceInfo`].
    #[zenoh_macros::unstable]
    #[inline]
    pub fn source_info(&self) -> Option<&SourceInfo> {
        self.source_info.as_ref()
    }

    /// Gets the optional timestamp stack attached to this sample.
    ///
    /// The timestamp stack carries interception records (Send, Route, Receive)
    /// collected along the message's path through the network.
    #[zenoh_macros::unstable]
    #[inline]
    pub fn timestamp_stack(&self) -> Option<&TimestampStack> {
        self.timestamp_stack.as_ref()
    }

    /// Gets the optional sample attachment as bytes.
    #[inline]
    pub fn attachment(&self) -> Option<&ZBytes> {
        self.attachment.as_ref()
    }

    /// Gets a mutable reference to the optional sample attachment bytes.
    #[inline]
    pub fn attachment_mut(&mut self) -> Option<&mut ZBytes> {
        self.attachment.as_mut()
    }

    /// Constructs an uninitialized empty Sample.
    #[zenoh_macros::internal]
    pub fn empty() -> Self {
        Sample {
            key_expr: KeyExpr::dummy(),
            payload: ZBytes::new(),
            kind: SampleKind::Put,
            encoding: Encoding::default(),
            timestamp: None,
            qos: QoS::default(),
            #[cfg(feature = "unstable")]
            reliability: Reliability::default(),
            #[cfg(feature = "unstable")]
            source_info: None,
            attachment: None,
            #[cfg(feature = "unstable")]
            timestamp_stack: None,
        }
    }

    pub(crate) fn from_push(
        key_expr: KeyExpr<'static>,
        qos: push::ext::QoSType,
        body: &mut PushBody,
        #[cfg(feature = "unstable")] reliability: Reliability,
        #[cfg(feature = "unstable")] timestamp_stack: Option<
            zenoh_protocol::network::timestamp_stack::TimestampStack,
        >,
    ) -> Self {
        #[cfg(feature = "unstable")]
        let timestamp_stack = timestamp_stack.and_then(|ts| TimestampStack::try_from(&ts).ok());
        match body {
            PushBody::Put(put) => Self {
                key_expr,
                payload: mem::take(&mut put.payload).into(),
                kind: SampleKind::Put,
                encoding: mem::take(&mut put.encoding).into(),
                timestamp: put.timestamp,
                qos: qos.into(),
                #[cfg(feature = "unstable")]
                reliability,
                #[cfg(feature = "unstable")]
                source_info: put.ext_sinfo.map(Into::into),
                attachment: mem::take(&mut put.ext_attachment).map(Into::into),
                #[cfg(feature = "unstable")]
                timestamp_stack,
            },
            PushBody::Del(del) => Self {
                key_expr,
                payload: Default::default(),
                kind: SampleKind::Delete,
                encoding: Default::default(),
                timestamp: del.timestamp,
                qos: qos.into(),
                #[cfg(feature = "unstable")]
                reliability,
                #[cfg(feature = "unstable")]
                source_info: del.ext_sinfo.map(Into::into),
                attachment: mem::take(&mut del.ext_attachment).map(Into::into),
                #[cfg(feature = "unstable")]
                timestamp_stack,
            },
        }
    }
}

impl CallbackParameter for Sample {
    #[cfg(feature = "unstable")]
    type Message<'a> = (
        KeyExpr<'static>,
        push::ext::QoSType,
        &'a mut PushBody,
        Reliability,
        Option<zenoh_protocol::network::timestamp_stack::TimestampStack>,
    );
    #[cfg(not(feature = "unstable"))]
    type Message<'a> = (KeyExpr<'static>, push::ext::QoSType, &'a mut PushBody);

    fn from_message(msg: Self::Message<'_>) -> Self {
        Self::from_push(
            msg.0,
            msg.1,
            msg.2,
            #[cfg(feature = "unstable")]
            msg.3,
            #[cfg(feature = "unstable")]
            msg.4,
        )
    }
}

/// Structure containing quality of service data
#[derive(Debug, Default, Copy, Clone, Eq, PartialEq)]
pub(crate) struct QoS {
    inner: QoSType,
}

#[derive(Debug)]
pub(crate) struct QoSBuilder(QoS);

impl From<QoS> for QoSBuilder {
    fn from(qos: QoS) -> Self {
        QoSBuilder(qos)
    }
}

impl From<QoSType> for QoSBuilder {
    fn from(qos: QoSType) -> Self {
        QoSBuilder(QoS { inner: qos })
    }
}

impl From<QoSBuilder> for QoS {
    fn from(builder: QoSBuilder) -> Self {
        builder.0
    }
}

#[zenoh_macros::internal_trait]
impl QoSBuilderTrait for QoSBuilder {
    /// Changes the [`CongestionControl`](crate::qos::CongestionControl) to apply when routing the data.
    fn congestion_control(self, congestion_control: CongestionControl) -> Self {
        let mut inner = self.0.inner;
        inner.set_congestion_control(congestion_control);
        Self(QoS { inner })
    }

    /// Changes the [`Priority`](crate::qos::Priority) to apply when routing the data.
    fn priority(self, priority: Priority) -> Self {
        let mut inner = self.0.inner;
        inner.set_priority(priority.into());
        Self(QoS { inner })
    }

    /// Changes the Express policy to apply when routing the data.
    ///
    /// When express is set to `true`, then the message will not be batched.
    /// This usually has a positive impact on latency but a negative impact on throughput.
    fn express(self, is_express: bool) -> Self {
        let mut inner = self.0.inner;
        inner.set_is_express(is_express);
        Self(QoS { inner })
    }
}

impl QoS {
    /// Get the [`Priority`] of the message.
    pub fn priority(&self) -> Priority {
        match Priority::try_from(self.inner.get_priority()) {
            Ok(p) => p,
            Err(e) => {
                tracing::trace!(
                    "Failed to convert priority: {}; replacing with default value",
                    e.to_string()
                );
                Priority::default()
            }
        }
    }

    /// Get the [`CongestionControl`] applied when routing the data.
    pub fn congestion_control(&self) -> CongestionControl {
        self.inner.get_congestion_control()
    }

    /// Gets the express flag value. If `true`, the message is not batched during transmission, in order to reduce latency.
    pub fn express(&self) -> bool {
        self.inner.is_express()
    }
}

impl From<QoSType> for QoS {
    fn from(qos: QoSType) -> Self {
        QoS { inner: qos }
    }
}

impl From<QoS> for QoSType {
    fn from(qos: QoS) -> Self {
        qos.inner
    }
}
