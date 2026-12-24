// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The demo's peer mode does not depend on the host's default stack.
//!
//! A process's first thread has a stack the host chose: 8 MiB on Linux and macOS, 1 MiB on
//! Windows. `--peer` polls its whole mesh future, and an unoptimised build spends more than a
//! quarter of a mebibyte of stack before its first subscriber is declared, more on Windows, where a
//! run once overflowed the first thread's. The demo runs its work on a thread of its own, sized by
//! the demo (`DEMO_STACK_BYTES`), so the first thread's stack no longer matters.
//!
//! The peer is run here on a first thread of 256 KiB and declares its subscriber to a node the test
//! holds. It is a Unix case because the limit is `ulimit -s`; Windows has no equivalent for a
//! child, so the interop crate's data rows are that host's witness.

#![cfg(all(unix, feature = "routing-peer"))]

use wz::runtime_tokio::session_glue::WhatAmI;

use crate::met::Met;
use crate::program::{on_a_stack_of, Demo, Taken};

const FIRST_THREAD_KIB: &str = "256";

/// The control: the limit set is the limit the child sees, without which the case below would say
/// nothing of the stack the demo ran on.
#[test]
fn the_limit_the_case_sets_is_the_limit_the_child_sees() {
    let out = on_a_stack_of(FIRST_THREAD_KIB, "sh", &["-c", "ulimit -s"])
        .output()
        .expect("sh runs");
    assert_eq!(
        String::from_utf8_lossy(&out.stdout).trim(),
        FIRST_THREAD_KIB
    );
}

#[test]
fn a_peer_declares_its_subscriber_on_a_small_first_thread_stack() {
    let other = Taken::new();
    let mut peer = Demo::on_a_stack_of(
        FIRST_THREAD_KIB,
        &[
            "--peer",
            "tcp/127.0.0.1:0",
            "--connect",
            &other.locator(),
            "--subscribe",
            "demo/stack",
        ],
    )
    .start();
    let link = peer.owes("its dial", || other.dialled());
    let met = Met::taken_in(link, WhatAmI::Peer)
        .unwrap_or_else(|why| panic!("the session opens: {why:?}"))
        .publishing("demo/stack");
    peer.owes("its subscriber", || met.is_asked_for());
}
