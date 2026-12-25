//
// Copyright (c) 2023 ZettaScale Technology
//
// This program and the accompanying materials are made available under the
// terms of the Eclipse Public License 2.0 which is available at
// http://www.eclipse.org/legal/epl-2.0, or the Apache License, Version 2.0
// which is available at https://www.apache.org/licenses/LICENSE-2.0.
//
// SPDX-License-Identifier: EPL-2.0 OR Apache-2.0
//
// Contributors:
//   ZettaScale Zenoh Team, <zenoh@zettascale.tech>
//
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
// Modified by newmassrael in 2026 for watching-zenoh. Derived from zenoh 1.10.2, file
// tests/session.rs (https://github.com/eclipse-zenoh/zenoh, tag 1.10.2). This is a partial
// derivative and a modified one: what is here are this crate's own tests of
// sessions whose subject is the host itself;
// upstream has no file of them, and none of them is upstream's.

//! The tests of this crate whose subject is the host itself, as one executable: the sockets, the
//! threads and the interfaces the sessions of either engine run on. Each waits for what the
//! sessions tell, through `wz_host_test_support::stall::until` alone, and judges no time. A test of a
//! file is `files::<name>::<test>`.

#![cfg(all(
    any(feature = "engine-coop", feature = "engine-tokio"),
    feature = "unstable",
    feature = "transport_tcp"
))]

use wz_test_panics as _;

mod files;
