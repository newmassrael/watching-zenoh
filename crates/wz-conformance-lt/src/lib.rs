// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The lower tester's system adapter of the zenoh conformance test suite.
//!
//! In the coordinated test method (ISO/IEC 9646-2) the lower tester drives the implementation's
//! wire. Its test components send and receive values; this crate is the side of the test system
//! under them that owns the transport (docs/SCE_TEST_PROFILE.md section 12.2 of SCE, the system
//! adapter): the test link, and what a component asks of the link on its adapter control port,
//! which no message on the link says (docs/design/conformance-adapter-control.md).
//!
//! - [`stream_link`]: a link that does not keep message boundaries, framed by the length before
//!   each message, with the split write and the end it reports.
//! - [`clock`]: the run's logical clock on the wall clock.
//! - [`adapter`]: the system adapter of a live run over the test links, the channel of the test
//!   management protocol and the adapter control ports.

pub mod adapter;
pub mod clock;
pub mod stream_link;
