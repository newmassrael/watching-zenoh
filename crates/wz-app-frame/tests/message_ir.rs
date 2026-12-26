// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The paths `benches/message_ir.rs` counts run to their ends: a count of a path that stopped
//! early would read as a cheaper one.

use wz_test_panics as _;

#[path = "../benches/message_ir.rs"]
mod message_ir;

#[test]
fn every_counted_path_runs_to_its_end() {
    message_ir::main();
}
