// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The guard of the tests whose subject is the host's threads, by the name this crate's tests take
//! it (`docs/deterministic-tests/counting-tests.md`, section 4.3): the one of every crate,
//! `wz_host_test_support::stall`. A test on the host waits for the event the step before brought
//! about, and a guard past its bound only names one that never comes: no verdict is a time. A count
//! of the engine's work is the simulated world's (`tests::sim`), never a host test's.

pub(super) use wz_host_test_support::stall::{until, STALL};
