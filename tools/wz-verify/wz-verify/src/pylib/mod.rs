// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The ports of the `scripts/lib` modules the gate scripts import as helpers, each answering the
//! same question the same way for every gate that ports a script importing it. A helper is not a
//! gate: it has no command line of its own, and its `--selftest` fixtures are its cargo tests.

// A helper is written whole, for every port that imports its module; a function no port calls
// yet is the module's surface, not dead code.
#![allow(dead_code)]

pub mod artifact_root;
pub mod cargo_activation;
pub mod cargo_workspaces;
pub mod config_reader_source;
pub mod deepenable_audit;
pub mod feature_closure;
pub mod inventory_kinds;
pub mod layer_e_oracle_scope_gate;
pub mod retarget_test_refs;
pub mod row_table;
pub mod test_sources;
pub mod verify_plan;
