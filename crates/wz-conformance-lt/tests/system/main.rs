// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The tests of this crate whose subject is the host itself, as one executable: what a cancel ends
//! that waits in a thread or in a call of a socket, and what the links tell of the sockets they
//! are over. A test of a file is `files::<name>::<test>`.

use wz_test_panics as _;

mod files;
mod world;
