// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The router the tokio engine runs: the router core's ([`wz_router_core::router_forward`]) over
//! this engine's faces ([`TokioFace`]) and locks ([`PlainLocks`](crate::sync::PlainLocks)), at the paths it had in this
//! crate. What the core leaves to an engine is answered here: the face a session is routed
//! through, the locks and the wake of the loop, and the accept loop's seam. The crates above this
//! one hold it as a [`RouterForwarder`], whose methods are compiled here once (`forwarder`).

pub use wz_router_core::router_forward::*;

mod engine_face;
mod face_forwarder;
#[cfg(all(test, feature = "transport-batching"))]
mod fanout_io_tests;
mod forwarder;
#[cfg(all(test, feature = "transport-multilink"))]
mod joined_link_tests;
mod router_engine;

pub use engine_face::TokioFace;
#[cfg(all(
    feature = "adminspace-introspection-handlers",
    feature = "adminspace-router-linkstate"
))]
pub use forwarder::RouterAdmin;
#[cfg(feature = "adminspace-introspection-handlers")]
pub use forwarder::RouterDeclarations;
#[cfg(feature = "adminspace-core")]
pub use forwarder::RouterSessions;
#[cfg(feature = "adminspace-router-linkstate")]
pub use forwarder::RouterTableLimits;
pub use forwarder::{HeldQuery, RouterBuild, RouterForwarder, TokioRouter, WeakRouterForwarder};
pub use router_engine::router_clock;
/// The ids a host of the router numbers what it hosts on it by: the router holds each entity under
/// the id its host gives and numbers none itself, as upstream's routing core takes the id its
/// runtime numbered (`zenoh/src/api/session.rs` @ `let id = self.0.runtime.next_id();`).
pub use wz_session_core::entity_ids::NodeIds;
pub use wz_session_core::wire_id::EntityId;
