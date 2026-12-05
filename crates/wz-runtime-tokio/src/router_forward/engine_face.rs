// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The tokio engine's face as the router holds it: the router core's face of a session
//! ([`SessionFace`](wz_router_core::session_face::SessionFace)) over this engine's runtime and
//! clock.

use crate::runtime_impl::{TokioRuntime, TokioTime};

/// A session of this engine as a router face.
pub type TokioFace = wz_router_core::session_face::SessionFace<TokioRuntime, TokioTime>;
