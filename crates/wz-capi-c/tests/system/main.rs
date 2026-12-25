// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The tests of this crate whose subject is the host itself, as one executable: the links a session
//! opens on the host's sockets, FIFOs and lines, its groups, and the stock programs it meets. A test
//! of a file is `files::<name>::<test>`.
#![cfg(all(feature = "os-host", feature = "peer"))]

mod files;
#[cfg(any(feature = "transport_tls", feature = "transport_quic"))]
mod material;
// The owner of a session a test opened, which both test targets of the crate hold one in.
#[path = "../it/opened.rs"]
mod opened;
mod session;
