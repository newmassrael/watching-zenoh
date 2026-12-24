// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The tests of this crate whose subject is the host itself, as one executable: the links the
//! sessions open on it and the threads they run. Each waits for what the sessions tell, through
//! `wz_host_test_support::stall::until` alone, and judges no time. A test of a file is
//! `files::<name>::<test>`.

mod files;
