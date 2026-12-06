// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What `zenoh-ext` hosts its advanced entities through (`zenoh::internal::advanced_host`): the
//! engine a session runs on, held as the hosts of `wz-ext-pubsub` hold an engine, its node clock,
//! and the readings between this crate's types and the engine's that a hosted put needs. The
//! entities are declared on the engine by those hosts, the ones the C ABIs run, so the ecosystem
//! crate copies none of their rules (docs/design/zenoh-ext-on-the-session-engine.md, section 3).

use wz_node_time::node_clock::NodeHlcRef;
use wz_session_core::publish_options::PublishOptions;
use wz_session_core::qos::{CongestionControl as EngineCongestion, Priority as EnginePriority};
use wz_session_core::sample::{EncodingHint, TimestampHint};
use wz_session_core::session_zid::SessionZid;
use zenoh_protocol::core::CongestionControl;
use zenoh_result::ZResult;

use super::{port_glue, Engine, Session, SessionClosedError};
use crate::api::{encoding::Encoding, publisher::Priority, sample::SourceInfo};

/// What holds the engine of this build's sessions: the port's object on the tokio engine, the
/// cooperative engine's own holder on the other. One type a build, as a build runs one engine.
#[cfg(feature = "engine-tokio")]
pub type EngineHold = std::sync::Arc<wz_capi_port::PortEngine>;
/// What holds the engine of this build's sessions: the port's object on the tokio engine, the
/// cooperative engine's own holder on the other. One type a build, as a build runs one engine.
#[cfg(wz_engine_coop)]
pub type EngineHold = super::coop_engine::Hold;

/// The engine a session runs on and the node clock its publications are stamped with, as an
/// entity hosted on the session holds them for its life.
pub struct SessionHost {
    engine: EngineHold,
    /// The tokio engine's node clock, which its registry or its node keeps beside the port; the
    /// cooperative engine lends its own through its holder.
    #[cfg(feature = "engine-tokio")]
    clock: wz_node_time::node_clock::NodeHlc,
}

impl SessionHost {
    /// The host of `session`, refused for a session that is closed. A node (a router, or a peer
    /// that others route through) lends itself as the port's engine, as the C ABIs host their
    /// advanced entities on a node.
    pub fn of(session: &Session) -> ZResult<Self> {
        if session.is_closed() {
            return Err(SessionClosedError.into());
        }
        match &*session.0.engine {
            #[cfg(feature = "engine-tokio")]
            Engine::Tokio(state) => Ok(Self {
                engine: state.shared.as_engine(),
                clock: state.shared.node_hlc().clone(),
            }),
            #[cfg(feature = "engine-tokio")]
            Engine::Router(router) => Ok(Self {
                engine: router.node.as_engine(),
                clock: router.node.node_hlc(),
            }),
            #[cfg(wz_engine_coop)]
            Engine::Coop(coop) => Ok(Self {
                engine: coop.engine_hold().clone(),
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
        #[cfg(wz_engine_coop)]
        {
            self.engine.node_clock().view()
        }
    }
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
            .and_then(port_glue::source_info_from),
    )
}

/// The engine's timestamp for `timestamp`: what a hosted put hands its block for a timestamp the
/// caller set, which the sample is sent and kept with.
pub fn timestamp_hint(timestamp: &uhlc::Timestamp) -> TimestampHint {
    port_glue::timestamp_hint_of(timestamp)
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
