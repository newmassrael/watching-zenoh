// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The interceptors of the router core (`wz_router_core::interceptor`), at the path this runtime
//! has always named them by, and the compile of a node's document into their configuration
//! (`document`, with `zenoh-config`), which reads the document this runtime reads.
//!
//! The chain, its contexts and its enforcers name no engine; this runtime answers a context for
//! each of its faces, groups and client sessions, with the time from `interceptor_now`.

pub use wz_router_core::interceptor::*;

#[cfg(feature = "zenoh-config")]
pub mod document;
