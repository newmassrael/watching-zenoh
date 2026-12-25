// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The upper tester of zenoh's Rust API above upstream's crate, held to the
//! suite's file of the upper testers.

use super::upper_tester::holds;

#[test]
fn each_primitive_on_zenoh() {
    holds("zenoh");
}
