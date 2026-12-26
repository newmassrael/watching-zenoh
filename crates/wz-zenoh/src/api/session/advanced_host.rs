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
// derivative and a modified one: none of that file's text is here. Upstream's `zenoh-ext` reaches a
// session's clock through that file (`Session::hlc`) and its runtime through the crate's
// `internal`; this crate's `zenoh-ext` reaches the clock and the engine the session runs on through
// what is here.

//! What `zenoh-ext` hosts its advanced entities through (`zenoh::internal::advanced_host`): the
//! engine a session runs on, held as the hosts of `wz-ext-pubsub` hold an engine, its node clock,
//! and the readings between this crate's types and the engine's that a hosted put needs. The
//! entities are declared on the engine by those hosts, the ones the C ABIs run, so the ecosystem
//! crate copies none of their rules (docs/design/zenoh-ext-on-the-session-engine.md, section 3).

use std::sync::Arc;

use wz_capi_port::{EngineHolder, SessionApi};
use wz_node_time::node_clock::NodeHlcRef;
use wz_node_time::timestamp_source::wall_clock_ntp64;
use wz_session_core::locality::Locality as EngineLocality;
use wz_session_core::publish_options::PublishOptions;
use wz_session_core::qos::{CongestionControl as EngineCongestion, Priority as EnginePriority};
use wz_session_core::sample::{EncodingHint, EntityGlobalId as EngineEntityId, TimestampHint};
use wz_session_core::session_zid::SessionZid;
use wz_session_core::sink::SampleRef;
use zenoh_config::wrappers::{EntityGlobalId, ZenohId};
use zenoh_core::Wait;
use zenoh_protocol::core::CongestionControl;
use zenoh_result::ZResult;

use super::{port_glue, Engine, Session, SessionClosedError, WeakSession};
use crate::api::{
    builders::publisher::PublisherBuilder,
    cancellation::SyncGroup,
    encoding::Encoding,
    key_expr::KeyExpr,
    publisher::{Priority, Publisher},
    sample::{Locality, Sample, SourceInfo, TimedWrites},
    subscriber::{HostRetraction, Subscriber, SubscriberInner, SubscriberKind},
    timestamp_stack::TimestampSource,
};

/// What holds the engine of this build's sessions: the port's object on the tokio engine, the
/// cooperative engine's own holder on the other. One type a build, as a build runs one engine.
#[cfg(feature = "engine-tokio")]
pub type EngineHold = std::sync::Arc<wz_capi_port::PortEngine>;
/// What holds the engine of this build's sessions: the port's object on the tokio engine, the
/// cooperative engine's own holder on the other. One type a build, as a build runs one engine.
#[cfg(all(feature = "engine-coop", not(feature = "engine-tokio")))]
pub type EngineHold = super::coop_engine::Hold;

/// The engine a session runs on and the node clock its publications are stamped with, as an
/// entity hosted on the session holds them for its life.
pub struct SessionHost {
    engine: EngineHold,
    /// The tokio engine's node clock, which its registry or its node keeps beside the port; the
    /// cooperative engine lends its own through its holder.
    #[cfg(feature = "engine-tokio")]
    clock: wz_node_time::node_clock::NodeHlc,
    /// What the session records on an instrumented sample it delivers.
    timestamps: Arc<TimestampSource>,
}

impl SessionHost {
    /// The host of `session`, refused for a session that is closed. A node (a router, or a peer
    /// that others route through) lends itself as the port's engine, as the C ABIs host their
    /// advanced entities on a node.
    pub fn of(session: &Session) -> ZResult<Self> {
        if session.is_closed() {
            return Err(SessionClosedError.into());
        }
        let timestamps = session.0.timestamps.clone();
        match &*session.0.engine {
            #[cfg(feature = "engine-tokio")]
            Engine::Tokio(state) => Ok(Self {
                engine: state.shared.as_engine(),
                clock: state.shared.node_hlc().clone(),
                timestamps,
            }),
            #[cfg(feature = "engine-tokio")]
            Engine::Router(router) => Ok(Self {
                engine: router.node.as_engine(),
                clock: router.node.node_hlc(),
                timestamps,
            }),
            #[cfg(all(feature = "engine-coop", not(feature = "engine-tokio")))]
            Engine::Coop(coop) => Ok(Self {
                engine: coop.engine_hold().clone(),
                timestamps,
            }),
        }
    }

    /// What holds the session's engine, which a host declares its entities on.
    pub fn engine(&self) -> &EngineHold {
        &self.engine
    }

    /// The session's zid as the engine stamps it: the id of the timestamps and the source info a
    /// hosted publisher's samples carry, and the one its `@adv` key names.
    pub fn zid(&self) -> SessionZid {
        self.engine.session_zid()
    }

    /// The node clock the session's publications are stamped with, lent for one use.
    pub fn clock(&self) -> NodeHlcRef<'_> {
        #[cfg(feature = "engine-tokio")]
        {
            self.clock.view()
        }
        #[cfg(all(feature = "engine-coop", not(feature = "engine-tokio")))]
        {
            self.engine.node_clock().view()
        }
    }

    /// The wall clock's time as the session reads it, an NTP64 word: what a hosted publisher stamps
    /// a sample with on a node that holds no clock.
    pub fn wall_ntp64(&self) -> u64 {
        SessionApi::wall_ntp64(&*self.engine).unwrap_or_else(wall_clock_ntp64)
    }

    /// What reads the samples a subscriber hosted on the session delivers, as the session's own
    /// subscribers read theirs. It holds nothing of the engine, so a callback the engine keeps may
    /// hold it.
    pub fn sample_reader(&self) -> SampleReader {
        SampleReader {
            timestamps: self.timestamps.clone(),
        }
    }
}

/// The wall clock a session reads, for a callback the engine keeps: it holds nothing of the engine,
/// and reads the host's clock on a session whose wall clock that is.
pub struct WallClock(Option<<EngineHold as EngineHolder>::Handle>);

impl WallClock {
    /// The wall clock `session` reads.
    pub fn of(session: &Session) -> Self {
        let told = SessionHost::of(session)
            .ok()
            .filter(|host| SessionApi::wall_ntp64(&*host.engine).is_some());
        Self(told.map(|host| EngineHolder::downgrade(&host.engine)))
    }

    /// Its time now.
    pub fn now(&self) -> uhlc::NTP64 {
        let told = self.0.as_ref().and_then(EngineHold::upgrade);
        uhlc::NTP64(
            told.and_then(|engine| SessionApi::wall_ntp64(&*engine))
                .unwrap_or_else(wall_clock_ntp64),
        )
    }
}

/// The reading of the engine's view of a sample into this crate's that a subscriber hosted on a
/// session delivers ([`SessionHost::sample_reader`]): the payload, the stamps and the source
/// info, and the session's record on an instrumented sample.
#[derive(Clone)]
pub struct SampleReader {
    timestamps: Arc<TimestampSource>,
}

impl SampleReader {
    /// The sample `view` is, or why it is none (a key this crate does not read).
    pub fn sample_of(&self, view: &SampleRef<'_>) -> ZResult<Sample> {
        port_glue::sample_of(view, Some(&self.timestamps))
    }
}

/// The identity `id` is in this crate's type: what a hosted subscriber's id and the source of a
/// miss it tells are given as. Refused for a zid no session has.
pub fn entity_global_id(id: &EngineEntityId) -> ZResult<EntityGlobalId> {
    Ok(EntityGlobalId::new(ZenohId::try_from(id.zid())?, id.eid()))
}

/// A subscriber of this crate that stands for the entity `id` hosted on `session` and is
/// undeclared by `retract`, the host's undeclaration of it, where the session's own would run:
/// what a hosted subscriber's undeclaration resolves through, as upstream's advanced subscriber's
/// resolves through its plain subscriber's (`zenoh-ext/src/advanced_subscriber.rs` @
/// `pub fn undeclare(self) -> SubscriberUndeclaration<()> {`). Dropped unresolved, it undeclares,
/// as a subscriber does.
pub fn hosted_subscriber(
    session: &WeakSession,
    id: &EntityGlobalId,
    key_expr: KeyExpr<'static>,
    retract: impl FnOnce() -> ZResult<()> + Send + 'static,
) -> Subscriber<()> {
    Subscriber {
        inner: SubscriberInner {
            session: session.clone(),
            id: id.eid(),
            key_expr,
            kind: SubscriberKind::Subscriber,
            undeclare_on_drop: true,
            retraction: Some(HostRetraction::new(retract)),
        },
        handler: (),
        callback_sync_group: SyncGroup::default(),
    }
}

/// The engine's locality for `locality`.
pub fn engine_locality(locality: Locality) -> EngineLocality {
    port_glue::engine_locality(locality)
}

/// The timestamp and the source info `options` carry, in this crate's types: what a hosted put
/// hands the builder of its publication, as the host stamped it.
pub fn stamps_of(options: &PublishOptions<'_>) -> (Option<uhlc::Timestamp>, Option<SourceInfo>) {
    (
        options
            .timestamp
            .as_ref()
            .and_then(port_glue::timestamp_from),
        options
            .source_info
            .as_ref()
            .map(wz_session_core::sample::SourceInfo::view)
            .and_then(port_glue::source_info_from),
    )
}

/// The engine's timestamp for `timestamp`: what a hosted put hands its block for a timestamp the
/// caller set, which the sample is sent and kept with.
pub fn timestamp_hint(timestamp: &uhlc::Timestamp) -> TimestampHint {
    port_glue::timestamp_hint_of(timestamp)
}

/// Declare the publisher `declaration` asks for as one that stamps what it writes, as an advanced
/// publisher's plain one does with its host's stamps: its writes may state a time on a session
/// whose `entity-timestamp-opt-in` policy is on, where any other publisher's are refused. Said
/// once, by the declaration, and internal: a program that declares a publisher has no such door.
pub fn declare_stamping<'b>(declaration: PublisherBuilder<'_, 'b>) -> ZResult<Publisher<'b>> {
    let mut publisher = declaration.wait()?;
    publisher.timed_writes = TimedWrites::Sent;
    Ok(publisher)
}

/// The engine's hint for `encoding`, or `None` for the default one, as a publication of this
/// crate carries it.
pub fn encoding_hint(encoding: &Encoding) -> Option<EncodingHint> {
    port_glue::encoding_hint_of(encoding)
}

/// The engine's priority for `priority`.
pub fn engine_priority(priority: Priority) -> EnginePriority {
    port_glue::engine_priority(priority)
}

/// The engine's congestion control for `congestion_control`.
pub fn engine_congestion(congestion_control: CongestionControl) -> EngineCongestion {
    port_glue::engine_congestion(congestion_control)
}

#[cfg(test)]
mod tests;
