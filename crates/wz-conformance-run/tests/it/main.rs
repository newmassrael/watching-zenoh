// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The tests of this crate that run a test case and reach nothing of the host, as one executable. A
//! test of a file is `files::<name>::<test>`.

use wz_test_panics as _;

#[path = "../case/mod.rs"]
mod case;
mod files;
