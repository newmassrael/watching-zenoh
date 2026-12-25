// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A session of this library whose link to a stock zenohd is lost dials it again, and its
//! declarations reach the new router, as zenoh's does
//! (`zenoh/src/net/runtime/orchestrator.rs` @
//! `.peers_connector_retry(peers, runtime.whatami() == WhatAmI::Client)`). The engine's own test
//! (`connect_set::a_session_that_lost_its_link_dials_it_again`) holds it against a listener of this
//! library, which is wz agreeing with itself.
//!
//! `#[ignore]` (binary-dep e2e): needs `target/zenohd/zenohd` (set `WZ_ZENOHD_BIN` or run
//! `scripts/build-zenohd.sh`). Run via Layer Z / `--ignored`. This file is in wz-capi-c because
//! wz-capi-c is no dependency of `wz-integration-tests`, whose zenoh-pico has its symbols.

use wz_host_test_support::stall::until;

use crate::place::Place;
use crate::session::{dialled, links_of, put, subscriber};
use crate::zenohd::router_at;

const KEY: &str = "wz/redial/zenohd";

/// Two clients of one zenohd, one that subscribes and one that puts, are both left without a router
/// when it ends, and a put crosses again once a fresh zenohd listens where it did: each has dialled
/// it, and the subscription was declared to it, since it holds nothing of the one that ended. Each
/// router is asked for a put of its own length, so one that crossed the first is not read as the
/// second's. Turned red by a session that does not dial again, or that dials and leaves its
/// declarations out: the test then waits for the link or the put.
#[test]
#[ignore = "binary-dep e2e (zenohd restart under two wz-capi-c clients); Layer Z runs via --ignored"]
fn two_clients_redial_a_restarted_zenohd_and_deliver_again() {
    let at = Place::new();
    let often = "{period_init_ms: 100, period_max_ms: 200}";
    let client = || dialled(&at.locator(), &[("connect/retry", often.to_owned())]);

    let first = router_at(&at.locator());
    let (subscribes, puts) = (client(), client());
    let subscriber = subscriber(&subscribes, KEY);
    let routers = |held: usize| {
        for session in [&subscribes, &puts] {
            until(format_args!("a client to hold {held} routers"), || {
                links_of(session)[0].len() == held
            });
        }
    };
    let crosses = |len| {
        until(format_args!("the put of {len} bytes"), || {
            put(&puts, KEY, len);
            subscriber.lens().contains(&len)
        });
    };
    routers(1);
    crosses(1);

    drop(first);
    routers(0);
    let _second = router_at(&at.locator());
    routers(1);
    crosses(2);
}
