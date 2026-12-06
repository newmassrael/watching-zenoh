// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The router the tokio engine runs: the router core's ([`wz_router_core::router_forward`]) over
//! this engine's faces ([`TokioFace`]) and locks ([`PlainLocks`]), at the paths it had in this
//! crate. What the core leaves to an engine is answered here: the face a session is routed
//! through, the locks and the wake of the loop, and the accept loop's seam.

pub use wz_router_core::router_forward::*;

use crate::sync::PlainLocks;

mod engine_face;
mod face_forwarder;
#[cfg(all(test, feature = "transport-batching"))]
mod fanout_io_tests;
#[cfg(all(test, feature = "transport-multilink"))]
mod joined_link_tests;
mod router_engine;

pub use engine_face::TokioFace;

/// The router the tokio engine runs: a [`FaceRouter`] over the engine's faces.
pub type RouterForwarder = FaceRouter<TokioFace, PlainLocks>;
