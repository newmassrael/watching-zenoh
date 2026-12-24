// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A `--peer` holds its application back for the peers it dials, up to `scouting/delay`, as
//! upstream's `start_peer` holds its open back under `open/return_conditions/connect_scouted`.
//!
//! When the window ends, and which faces count, is asked of its code on a clock the test moves
//! (`StartWindow` and `count_a_dial` in `runner.rs`). What the program shows is what its application
//! waits for. The delay here is an hour, so a subscriber the peer declares to the node the test
//! holds was let go by what the case is of and by no time.

#![cfg(feature = "routing-peer")]

use wz::runtime_tokio::session_glue::WhatAmI;

use crate::met::Met;
use crate::program::{Demo, Taken};

const HOUR_MS: &str = "3600000";

/// The peer of `args` and a subscriber on `demo/window` dials `other`, and declares it there.
fn declares_its_subscriber(args: &[&str], other: &Taken) {
    let args: Vec<&str> = args
        .iter()
        .copied()
        .chain(["--subscribe", "demo/window"])
        .collect();
    let mut peer = Demo::new(&args).start();
    let link = peer.owes("its dial", || other.dialled());
    let met = Met::taken_in(link, WhatAmI::Peer)
        .unwrap_or_else(|why| panic!("the session opens: {why:?}"))
        .publishing("demo/window");
    peer.owes("the subscriber its application declares", || {
        met.is_asked_for()
    });
}

/// The one peer it dials is up: the application starts, an hour before its window passes.
#[test]
fn a_peer_whose_target_is_up_starts_its_application() {
    let other = Taken::new();
    declares_its_subscriber(
        &[
            "--peer",
            "tcp/127.0.0.1:0",
            "--connect",
            &other.locator(),
            "--scouting-delay",
            HOUR_MS,
        ],
        &other,
    );
}

/// A document whose `connect_scouted` is false opens no window: the application starts although one
/// of the two peers it dials never answers.
#[cfg(feature = "zenoh-config")]
#[test]
fn a_document_that_waits_for_no_peer_starts_its_application_at_once() {
    let (dir, other) = (crate::program::Dir::new(), Taken::new());
    let dead = wz_runtime_tokio_test_support::refusing_port();
    let doc = dir.write(
        "z.json5",
        &format!(
            r#"{{ scouting: {{ delay: {HOUR_MS} }},
                  open: {{ return_conditions: {{ connect_scouted: false }} }} }}"#
        ),
    );
    let targets = format!("{},tcp/{}", other.locator(), dead.addr());
    declares_its_subscriber(
        &[
            "--peer",
            "tcp/127.0.0.1:0",
            "--connect",
            &targets,
            "--config",
            &doc,
        ],
        &other,
    );
}
