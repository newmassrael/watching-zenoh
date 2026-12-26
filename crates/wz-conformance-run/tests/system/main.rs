// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The tests of this crate whose subject is the host itself, as one executable: the run of a test
//! case over the sockets of an implementation and an upper tester. A test of a file is
//! `files::<name>::<test>`.

use wz_test_panics as _;

#[path = "../case/mod.rs"]
mod case;
mod files;
