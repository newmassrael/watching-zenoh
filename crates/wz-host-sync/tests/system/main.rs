// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The tests of this crate whose subject is the host itself, as one executable: a word a real thread
//! sleeps on is woken by the system, a sleep and a park last by its clock, and a thread runs on
//! unjoined. The order of the threads around them is the model checker's (`tests/model_locks.rs`). A
//! test of a file is `files::<name>::<test>`.

use wz_test_panics as _;

mod files;
