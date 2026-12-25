// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What the legs that run their programs as processes wait for: a line a program prints, a
//! program's end, and what a router knows of the entities declared to it.
//!
//! A program says it declared its subscriber, its queryable or its token when its own call
//! returned, and the declaration still has to reach the router: a put, a query or a liveliness get
//! sent in between is routed to nobody and lost. So a leg that sends once asks the router first,
//! through a client of its own whose publisher, querier or liveliness subscriber hears of the entity
//! only from the router's tables. What the router tells that client it routes by for every other
//! client too, so one send after it is enough.
//!
//! What a router knows is waited for with no time of its own: the wait ends at its event, or fails
//! where one of the processes the event comes from has ended without it.

use std::fs::File;
use std::process::ExitStatus;
use std::time::Duration;

use wz_host_test_support::stall::until;
use wz_integration_tests::common::{read_captured, wait_for_substring, ChildGuard};
use zenoh::liveliness::LivelinessToken;
use zenoh::{Config, Session, Wait};

/// The status `child` ended with, once it has.
pub(super) fn until_ended(child: &mut ChildGuard) -> ExitStatus {
    let what = format!("`{}` to end", child.label());
    until(what, || {
        child
            .child_mut()
            .try_wait()
            .expect("a child of this process is asked how it stands")
    })
}

/// The harness's wait has a time, and this one is far past any that a program takes to say its line:
/// it names a hang.
const SAID_WITHIN: Duration = Duration::from_secs(120);

/// What `child` wrote to `output` once `line` is in it.
pub(super) fn until_said(child: &ChildGuard, output: &mut File, line: &str) -> String {
    wait_for_substring(output, line, SAID_WITHIN)
        .unwrap_or_else(|said| panic!("`{}` never said {line:?}; it said:\n{said}", child.label()))
}

/// A client of the router at `router` that looks for nobody.
pub(super) fn client_of(router: &str) -> Session {
    zenoh::open(
        Config::from_json5(&format!(
            r#"{{ mode: "client",
                  connect: {{ endpoints: ["{router}"] }},
                  scouting: {{ multicast: {{ enabled: false }} }} }}"#
        ))
        .expect("a configuration the preset reads"),
    )
    .wait()
    .unwrap_or_else(|why| panic!("a client opens a session to the router at {router}: {why}"))
}

/// Fails where one of `of` has ended.
pub(super) fn all_run(of: &mut [&mut ChildGuard], what: &str) {
    for child in of {
        let status = child
            .child_mut()
            .try_wait()
            .expect("a child of this process is asked how it stands");
        if let Some(status) = status {
            panic!("`{}` ended ({status}) before {what}", child.label());
        }
    }
}

/// Wait until the router at `router` routes a put on `key` to a subscriber. `of` are the
/// processes it takes: the router and the one that declares.
pub(super) fn until_subscribed(router: &str, key: &str, of: &mut [&mut ChildGuard]) {
    let session = client_of(router);
    let publisher = session
        .declare_publisher(key)
        .wait()
        .expect("the client declares its publisher");
    let what = format!("the router at {router} knew a subscriber to {key}");
    until(&what, || {
        all_run(of, &what);
        publisher
            .matching_status()
            .wait()
            .expect("the matching status of a declared publisher")
            .matching()
    });
    publisher.undeclare().wait().expect("the client undeclares");
    session.close().wait().expect("the client closes");
}

/// Wait until the router at `router` routes a query on `key` to a queryable. `of` as
/// [`until_subscribed`] has it.
pub(super) fn until_queryable(router: &str, key: &str, of: &mut [&mut ChildGuard]) {
    let session = client_of(router);
    let querier = session
        .declare_querier(key)
        .wait()
        .expect("the client declares its querier");
    let what = format!("the router at {router} knew a queryable on {key}");
    until(&what, || {
        all_run(of, &what);
        querier
            .matching_status()
            .wait()
            .expect("the matching status of a declared querier")
            .matching()
    });
    querier.undeclare().wait().expect("the client undeclares");
    session.close().wait().expect("the client closes");
}

/// Wait until the router at `router` holds a liveliness token on `key`. `of` as
/// [`until_subscribed`] has it.
pub(super) fn until_alive(router: &str, key: &str, of: &mut [&mut ChildGuard]) {
    let session = client_of(router);
    // The token may be there already, so the subscriber asks for those alive now too.
    let tokens = session
        .liveliness()
        .declare_subscriber(key)
        .history(true)
        .wait()
        .expect("the client declares its liveliness subscriber");
    let what = format!("the router at {router} held a token on {key}");
    until(&what, || {
        all_run(of, &what);
        tokens
            .try_recv()
            .expect("the subscriber's channel is open")
            .is_some()
    });
    tokens.undeclare().wait().expect("the client undeclares");
    session.close().wait().expect("the client closes");
}

/// Wait until `hearer` writes `line` to `output`, which it does of a token on `key` declared after
/// its subscription, and return what it wrote. What the router had for the subscription itself, it
/// sent before that token on the same link: so a hearer that said nothing of an earlier token by
/// then is one the router told nothing of it.
///
/// The hearer's own word that it subscribed comes before the router knows, so a token declared once
/// could come too early. It is taken back and declared again until one is heard.
pub(super) fn until_a_later_token(
    router: &str,
    key: &str,
    hearer: &mut ChildGuard,
    output: &mut File,
    line: &str,
) -> String {
    let session = client_of(router);
    let mut held: Option<LivelinessToken> = None;
    let what = format!(
        "`{}` heard a token declared after it subscribed",
        hearer.label()
    );
    let heard = until(&what, || {
        all_run(&mut [&mut *hearer], &what);
        if let Some(token) = held.take() {
            token
                .undeclare()
                .wait()
                .expect("the client takes its token back");
        }
        held = Some(
            session
                .liveliness()
                .declare_token(key)
                .wait()
                .expect("the client declares its token"),
        );
        let captured = read_captured(output);
        captured.contains(line).then_some(captured)
    });
    drop(held);
    session.close().wait().expect("the client closes");
    heard
}
