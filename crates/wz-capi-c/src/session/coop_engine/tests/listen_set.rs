// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A session's `listen` is a set of endpoints: every endpoint of the row of its own role is bound,
//! one the host refuses fails the open or is passed by as the config says, and an open tries a
//! refused one again for as long as its budget lasts. The world refuses a listen as a port taken by
//! another program does and counts how often each locator was asked, so what the budget and the
//! schedule buy is a number of attempts, whatever time the host takes over them.
//!
//! An open's own waits between two attempts are the host's sleeps, counted against its budget by
//! what each was asked to last. Those of an endpoint left to the background are the session's
//! deadlines, on the world's time.

use super::pair::{subscriber_of, undeclare_subscriber, Sender, Via};
use super::*;
use std::sync::atomic::Ordering::SeqCst;
use std::sync::Arc;

use crate::result::Z_ENETWORK;
use crate::sim_world::World;

const KEY: &str = "wz/listen/set";

/// The endpoints of the world's locators `which`, as a config states them.
fn endpoints(which: &[u16]) -> String {
    let each: Vec<String> = which
        .iter()
        .map(|&n| format!("\"{}\"", World::locator(n)))
        .collect();
    format!("[{}]", each.join(","))
}

/// The config of a peer that listens as `listen` states, and states `more`.
fn hub(listen: String, more: &[(&'static str, &str)]) -> Vec<(&'static str, String)> {
    let mut entries = vec![
        ("mode", "\"peer\"".to_owned()),
        ("listen/endpoints", listen),
    ];
    entries.extend(more.iter().map(|&(key, value)| (key, value.to_owned())));
    entries
}

/// Whether `session` is reached at the world's locator `n`: a client that dials it alone puts once,
/// and a subscriber of `session` is handed the put.
fn reached_at(world: &Arc<World>, session: &z_owned_session_t, n: u16) -> bool {
    let heard: &'static Heard = Box::leak(Box::default());
    let subscriber = subscriber_of(session, KEY, heard);
    let (code, leaf) = world.open(&[
        ("mode", "\"client\"".to_owned()),
        ("connect/endpoints", endpoints(&[n])),
    ]);
    if code == Z_OK {
        world.turns_to_rest();
        Sender::new(&leaf, Via::SessionPut, KEY).put(1);
        world.turns_to_rest();
    }
    undeclare_subscriber(subscriber);
    world.let_go([leaf]);
    world.turns_to_rest();
    heard.samples.load(SeqCst) == 1
}

/// A session that states two endpoints is reached at each. Turned red by an open that binds the
/// first alone.
#[test]
fn a_session_that_states_two_listeners_is_reached_at_both() {
    let world = World::new();
    let session = world.opened(&hub(endpoints(&[0, 1]), &[]), "both endpoints are free");
    assert_eq!((world.asks(0), world.asks(1)), (1, 1));
    assert!(reached_at(&world, &session, 0), "at its first endpoint");
    assert!(reached_at(&world, &session, 1), "at its second endpoint");
    world.end([session]);
}

/// A taken endpoint fails the open on one attempt, though the one before it was bound, and what was
/// bound is let go of: a session that states the first alone binds it. Turned red by an open that
/// goes on without the endpoint, tries it again under the shipped budget of zero, or keeps the
/// first.
#[test]
fn a_taken_endpoint_fails_the_open_on_its_one_attempt() {
    let world = World::new();
    world.refuse_listens(1, 1);
    let (code, refused) = world.open(&hub(endpoints(&[0, 1]), &[]));
    assert_eq!(code, Z_ENETWORK);
    assert_eq!((world.asks(0), world.asks(1)), (1, 1));
    let session = world.opened(
        &hub(endpoints(&[0]), &[]),
        "the first endpoint is free again",
    );
    world.end([refused, session]);
}

/// With `listen/exit_on_failure` false a taken endpoint is passed by, whichever it is, and the
/// session listens on the other; with both taken it opens and listens on nothing. Turned red by an
/// open that ends at the first refusal.
#[test]
fn a_taken_endpoint_is_passed_by_when_the_config_says_to_go_on() {
    for taken in [&[1][..], &[0], &[0, 1]] {
        let world = World::new();
        for &n in taken {
            world.refuse_listens(n, u32::MAX);
        }
        let session = world.opened(
            &hub(endpoints(&[0, 1]), &[("listen/exit_on_failure", "false")]),
            "the open goes on past a taken endpoint",
        );
        for n in [0, 1] {
            assert_eq!(
                reached_at(&world, &session, n),
                !taken.contains(&n),
                "endpoint {n} with {taken:?} taken"
            );
        }
        world.end([session]);
    }
}

/// `listen/endpoints` stated as a table by role binds each endpoint of the row of the session's own
/// role and asks for none of another's. Turned red by a reading of the table that takes its first
/// endpoint, or every row.
#[test]
fn a_table_of_listeners_binds_the_row_of_the_sessions_role() {
    let world = World::new();
    let table = format!(
        "{{ peer: {}, router: {} }}",
        endpoints(&[0, 1]),
        endpoints(&[2])
    );
    let session = world.opened(&hub(table, &[]), "a peer opens under a table");
    assert_eq!(
        [0, 1, 2].map(|n| world.asks(n)),
        [1, 1, 0],
        "the peer's row alone"
    );
    world.end([session]);
}

/// An endpoint let go of inside the budget is bound by the retry that finds it free, and the open
/// answers for it. Turned red by an open that gives up at a refusal its budget outlasts.
#[test]
fn a_taken_endpoint_is_waited_for_inside_the_budget() {
    let world = World::new();
    world.refuse_listens(0, 2);
    let session = world.opened(
        &hub(
            endpoints(&[0]),
            &[
                ("listen/timeout_ms", "3000"),
                (
                    "listen/retry",
                    "{period_init_ms:1,period_max_ms:4,period_increase_factor:2}",
                ),
            ],
        ),
        "the third attempt finds the endpoint free",
    );
    assert_eq!(
        world.asks(0),
        3,
        "two refusals and the attempt that bound it"
    );
    assert!(reached_at(&world, &session, 0));
    world.end([session]);
}

/// An endpoint that stays taken fails the open when its budget is spent: the waits double up to the
/// longest the schedule allows, and the budget ends the last with nothing asked at its end, as zenoh
/// bounds the whole of a retry, its waits with it (`zenoh/src/net/runtime/orchestrator.rs` @
/// `let res = tokio::time::timeout(timeout, async {`). Turned red by a schedule that does not
/// lengthen, by an attempt at the budget's end or past it, or by an open that never gives up.
#[test]
fn an_endpoint_that_stays_taken_fails_the_open_when_its_budget_is_spent() {
    let world = World::new();
    world.refuse_listens(0, u32::MAX);
    let (code, refused) = world.open(&hub(
        endpoints(&[0]),
        &[
            ("listen/timeout_ms", "10"),
            (
                "listen/retry",
                "{period_init_ms:1,period_max_ms:4,period_increase_factor:2}",
            ),
        ],
    ));
    assert_eq!(code, Z_ENETWORK);
    assert_eq!(world.asks(0), 4, "at the open and after 1, 3 and 7 ms");
    world.end([refused]);
}

/// With `listen/exit_on_failure` false and a budget, the open answers at once and the endpoint is
/// tried again behind it, on the session's own schedule, until it is bound. Turned red by an open
/// that waits for the endpoint, or a session that never comes back to it.
#[cfg(feature = "time-base")]
#[test]
fn a_taken_endpoint_is_bound_behind_the_open_when_the_config_says_to_go_on() {
    let world = World::new();
    world.refuse_listens(0, 3);
    let session = world.opened(
        &hub(
            endpoints(&[0]),
            &[
                ("listen/timeout_ms", "-1"),
                ("listen/exit_on_failure", "false"),
                (
                    "listen/retry",
                    "{period_init_ms:100,period_max_ms:400,period_increase_factor:2}",
                ),
            ],
        ),
        "the open does not wait for an endpoint left to the background",
    );
    assert_eq!(world.asks(0), 1, "one attempt, and the open answered");
    // Each wait is run to 10 ms short of its end, then past it.
    for (attempts, wait) in [(1, 90), (2, 180), (3, 380)] {
        world.run_ms(wait);
        assert_eq!(world.asks(0), attempts, "before attempt {}", attempts + 1);
        world.run_ms(20);
        assert_eq!(world.asks(0), attempts + 1);
    }
    assert!(
        reached_at(&world, &session, 0),
        "the fourth attempt bound it"
    );
    world.end([session]);
}
