// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The tests of this crate whose subject is the host itself, as one executable: what the kernel says
//! of the sockets opened here, how its waits end, and the process's clock and entropy. A test of a
//! file is `files::<name>::<test>`.
//!
//! In the builds whose sockets name what a wait is made on, the heap profile's; no other build has
//! another host under it.

use wz_test_panics as _;

#[cfg(all(any(unix, windows), feature = "alloc", not(feature = "session-slot")))]
mod files;
