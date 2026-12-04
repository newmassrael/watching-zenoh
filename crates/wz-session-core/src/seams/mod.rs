// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The bodies of the two seams of the proposed transport machine, each over the interface SCE
//! generates from its document (`sources/session/proposed/transport_seam.scxml`, the frames and
//! the life of the row's link; `session_seam.scxml`, what the session keeps of the row), and each
//! declared in `docs/formal/transport/seams.json` for `sce-codegen formal seams` to prove
//! against the seam's contracts (SCE ADR 0170, D3 to D6).
//!
//! A body holds no lock, lane or runtime. Those belong to its world, the adapter a session gives
//! it, so what is proved is what the row does and not how the stack below runs. No runtime path
//! calls a body yet: the transport machine reaches them once it imports its seams, and the
//! runtime gives them their worlds when it switches to that machine.

// Generated code is held to the generator's lints, not this crate's: the same allowances as the
// machines included from `out/wz-session-core` in the crate root.
#[allow(non_snake_case)]
#[allow(unused_imports)]
#[allow(dead_code)]
#[allow(unused_variables)]
#[allow(unused_mut)]
#[allow(unused_labels)]
#[allow(unreachable_patterns)]
#[allow(unreachable_code)]
#[allow(clippy::all)]
pub mod transport_generated;

#[allow(non_snake_case)]
#[allow(unused_imports)]
#[allow(dead_code)]
#[allow(unused_variables)]
#[allow(unused_mut)]
#[allow(unused_labels)]
#[allow(unreachable_patterns)]
#[allow(unreachable_code)]
#[allow(clippy::all)]
pub mod session_generated;

pub mod session_body;
pub mod transport_body;
