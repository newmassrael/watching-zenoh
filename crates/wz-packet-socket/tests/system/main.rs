// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The tests of this crate whose subject is the host itself, as one executable: whether the kernel
//! grants a packet socket, and what it hands one. A test of a file is `files::<name>::<test>`.

use wz_test_panics as _;

mod files;
