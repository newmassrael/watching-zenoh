// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The tests of this crate whose subject is the host itself, as one executable
//! (`docs/design/system-test-place.md`): the links a session opens on the host's sockets, the
//! multicast groups it joins there, the pages of the process a session's open and its faces write,
//! and the layout the host's C compiler gives the reference headers. A test of a file is
//! `files::<name>::<test>`, and opens with its program's permit (`programs::admit`) as the tests of
//! `tests/it` do.
//!
//! The files are of different builds. The links' needs the doors that give a session the time of its
//! test and the share of the pools the harness reserves before `main`; the pages' is read in builds
//! without those doors, where no share is reserved, so that what an open is read to write holds the
//! pools' part. So each module here carries the build it is of.

use wz_test_panics as _;

mod files;
// The programs' tables of the storage test, which the unit executable takes too.
#[cfg(all(
    feature = "app-transport",
    feature = "time-base",
    feature = "entropy-source",
    feature = "peer",
    feature = "link-tcp",
    feature = "multi-thread"
))]
#[allow(dead_code)]
#[path = "../it/storage.rs"]
mod storage;
// What the files that open sessions on the host's links share, in each build that has such a file.
#[cfg(all(
    target_os = "linux",
    feature = "object-pool",
    feature = "time-base",
    any(
        all(
            feature = "link-tcp",
            feature = "link-settings",
            feature = "app-transport",
            feature = "session-step",
            feature = "config-drive"
        ),
        all(feature = "peer", feature = "link-tcp", feature = "call-cause"),
        feature = "link-dtls",
        feature = "tls-mbedtls",
        feature = "transport-link-tls",
        feature = "transport-link-quic",
        feature = "transport-link-serial",
        feature = "transport-link-unixpipe",
        feature = "transport-link-ws"
    )
))]
mod links;
#[cfg(all(
    target_os = "linux",
    feature = "object-pool",
    feature = "time-base",
    any(
        all(
            feature = "link-tcp",
            feature = "link-settings",
            feature = "app-transport",
            feature = "session-step",
            feature = "config-drive"
        ),
        all(feature = "peer", feature = "link-tcp", feature = "call-cause"),
        feature = "link-dtls",
        feature = "tls-mbedtls",
        feature = "transport-link-tls",
        feature = "transport-link-quic",
        feature = "transport-link-serial",
        feature = "transport-link-unixpipe",
        feature = "transport-link-ws"
    )
))]
use links::programs;
#[cfg(not(all(
    target_os = "linux",
    feature = "object-pool",
    feature = "time-base",
    any(
        all(
            feature = "link-tcp",
            feature = "link-settings",
            feature = "app-transport",
            feature = "session-step",
            feature = "config-drive"
        ),
        all(feature = "peer", feature = "link-tcp", feature = "call-cause"),
        feature = "link-dtls",
        feature = "tls-mbedtls",
        feature = "transport-link-tls",
        feature = "transport-link-quic",
        feature = "transport-link-serial",
        feature = "transport-link-unixpipe",
        feature = "transport-link-ws"
    )
)))]
#[path = "unshared.rs"]
mod programs;
// The world the program's streams are of, by the name they know it by.
#[cfg(all(
    target_os = "linux",
    feature = "object-pool",
    feature = "time-base",
    feature = "link-tcp",
    feature = "link-settings",
    feature = "app-transport",
    feature = "session-step",
    feature = "config-drive"
))]
use links::world;
