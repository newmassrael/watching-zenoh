// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A run whose node clock was refused exits with the clock's reason.
//!
//! `UHLC_MAX_DELTA_MS` stating a bound the node clock does not honour (here `soon`, which is no
//! number of milliseconds) leaves a node that was to stamp without its clock. Each run mode that
//! builds one refuses to go on: it exits with status 1 and writes the reason, which names the
//! variable and the value, as upstream's node does not start on such a value. The control of each
//! is the same run with the variable unset, which goes on to the line written after the clock is
//! built.
//!
//! The variable is set on the demo process alone, so no other test sees it.

#![cfg(feature = "time-hlc")]

use wz::runtime_tokio::session_glue::WhatAmI;

use crate::met::Met;
use crate::program::{Demo, Ran, Taken};

/// The stated bound the clock refuses.
const REFUSED: &str = "soon";

/// `ran` stopped at its clock: status 1, the reason, and not `after_the_clock`.
fn stopped_at_its_clock(ran: Ran, after_the_clock: &str) {
    let Ran { code, stderr, .. } = ran;
    assert_eq!(code, Some(1), "{stderr}");
    assert!(
        stderr
            .lines()
            .any(|line| line.contains("UHLC_MAX_DELTA_MS") && line.contains(REFUSED)),
        "the reason names the variable and its value\n{stderr}"
    );
    assert!(!stderr.contains(after_the_clock), "{stderr}");
}

/// A one-shot client that stamps (`--timestamping true` for its role) builds its clock once its
/// session is open, with a node the test holds, which ends the session.
#[test]
fn a_client_whose_stated_clock_bound_is_refused_exits_with_the_reason() {
    const AFTER_THE_CLOCK: &str = "driving session FSM";
    let met_by_the_test = |bound: Option<&str>| -> Ran {
        let router = Taken::new();
        let demo = Demo::new(&[
            "--connect",
            &router.locator(),
            "--key",
            "demo/**",
            "--timestamping",
            "true",
        ]);
        let mut client = match bound {
            Some(bound) => demo.under_a_clock_bound(bound),
            None => demo,
        }
        .start();
        let link = client.owes("its dial", || router.dialled());
        Met::taken_in(link, WhatAmI::Peer)
            .unwrap_or_else(|why| panic!("the session opens: {why:?}"))
            .part();
        client.ended()
    };
    stopped_at_its_clock(met_by_the_test(Some(REFUSED)), AFTER_THE_CLOCK);
    let control = met_by_the_test(None);
    assert!(
        control.stderr.contains(AFTER_THE_CLOCK),
        "{}",
        control.stderr
    );
}

/// The run of `args`, a node that listens, stops at its clock under the refused bound, and goes on
/// past it, to the end of a connect phase nobody meets, with the variable unset.
#[cfg(any(feature = "routing-peer", feature = "router-hat-router"))]
fn is_refused_by_its_clock_alone(args: &[&str]) {
    use crate::program::{giving_up_on, run, GAVE_UP};

    const AFTER_THE_CLOCK: &str = "ADVERTISED SELF LOCATOR";
    let dead = wz_runtime_tokio_test_support::refusing_port();
    let args: Vec<String> = args
        .iter()
        .map(ToString::to_string)
        .chain(giving_up_on(&dead))
        .collect();
    stopped_at_its_clock(
        Demo::new(&args).under_a_clock_bound(REFUSED).run(),
        AFTER_THE_CLOCK,
    );

    let Ran { code, stderr, .. } = run(&args);
    assert_eq!(code, GAVE_UP, "{stderr}");
    assert!(stderr.contains(AFTER_THE_CLOCK), "{stderr}");
}

/// A peer that stamps builds its clock in its forwarder, after its listener is bound.
#[cfg(feature = "routing-peer")]
#[test]
fn a_peer_whose_stated_clock_bound_is_refused_exits_with_the_reason() {
    is_refused_by_its_clock_alone(&[
        "--peer",
        "tcp/127.0.0.1:0",
        "--subscribe",
        "demo/**",
        "--timestamping",
        "true",
    ]);
}

/// A router stamps by zenoh's shipped map, so it builds its clock with nothing stated.
#[cfg(feature = "router-hat-router")]
#[test]
fn a_router_whose_stated_clock_bound_is_refused_exits_with_the_reason() {
    is_refused_by_its_clock_alone(&["--router-hat", "tcp/127.0.0.1:0"]);
}
