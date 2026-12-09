// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! One process holding TWO local sessions of different transport modes at the
//! same time, on the AP profile: a CLIENT session dialled to a stock zenohd,
//! and a PEER session that joined a UDP multicast group.
//!
//! ## The question this answers
//!
//! Whether a program may hold a client session towards a router and a
//! multicast peer session side by side, each with its own session state, was
//! answerable only by reading. The reading says yes on this profile — each
//! `zenoh::open` on the cooperative engine holds its own engine, its own links
//! and its own tables, and what the process shares between them (the host's
//! sockets, the group's port) is shared by design rather than owned by one
//! session. A reading is not a run, so this leg runs it.
//!
//! ## Topology
//!
//! ```text
//!   this process
//!   ├── session A: Client ──tcp──> zenohd        (query of zenohd's admin space)
//!   ├── session B: Peer, joined to 224.0.0.224:7466 (subscriber)
//!   └── session C: Peer, joined to the same group (publisher) ──> B
//! ```
//!
//! Each session is asked for something only its own transport can deliver,
//! twice, in alternation: A's reply can come only from zenohd over A's TCP
//! link, and B's sample only from the group over B's joined socket. The leg
//! fails if either goes unanswered within its budget.
//!
//! Then the router is killed. That is a fault of session A's alone, and the
//! leg asserts it stays A's: A lists no router any more and its next query is
//! answered by nobody, and B goes on receiving the group's samples from C.
//!
//! ## What it does not claim
//!
//! It is not a witness of the FIXED-MEMORY profile. The MCU session tier
//! cannot express this topology yet: its unicast session runs as a task on a
//! cooperative local set, while its multicast loop owns the thread and pumps
//! only the runtime's shared pool, never the local set — see
//! `wz-session-lwip/src/multicast_drive.rs` and
//! `wz-runtime-coop/src/local.rs`.
//!
//! Session C is in-process, a third session beside the two under test: the
//! engine binds a group's port so that members of one host share it, as it does
//! for the group tests of the zenoh crate's cooperative session.
//!
//! Opt-in (`#[ignore]`, run-ci Layer M): it needs zenohd and a host that
//! delivers multicast on loopback. The test NAME carries `zenohd` because
//! Layer E's skip filter is a name substring.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use wz_codegen_build::{enter_network, libtest_name, NetworkRun};

use wz_integration_tests::common::spawn_zenohd_on_ephemeral_tcp;
use zenoh::{Config, Session, Wait};

/// The group, on the host's loopback interface.
const GROUP: &str = "udp/224.0.0.224:7466#iface=127.0.0.1";
const GROUP_KEY: &str = "demo/two-sessions/group";
const ADMIN_SELECTOR: &str = "@/*/router";
const ROUNDS: usize = 2;
/// How long one round's answer may take: a member hears another only after its
/// beacon, and a query's last reply after zenohd's admin space answered.
const BUDGET: Duration = Duration::from_secs(10);

/// A peer joined to [`GROUP`] that looks for nobody by scouting, its beacons
/// every 50 ms so a member is heard soon after it joins.
fn member() -> Session {
    let config = format!(
        r#"{{ mode: "peer",
              listen: {{ endpoints: [{GROUP:?}] }},
              scouting: {{ multicast: {{ enabled: false }} }},
              transport: {{ multicast: {{ join_interval: 50 }} }} }}"#
    );
    zenoh::open(Config::from_json5(&config).expect("a configuration zenoh reads"))
        .wait()
        .expect("a member joins the group")
}

/// How many replies `session`'s query of the admin space of the routers got,
/// once the query ended, every reply asserted to come from a router's admin
/// space; `None` when the query did not end within [`BUDGET`].
fn admin_replies(session: &Session) -> Option<usize> {
    let replies = session
        .get(ADMIN_SELECTOR)
        .wait()
        .expect("the session sends its query");
    let deadline = Instant::now() + BUDGET;
    let mut count = 0;
    loop {
        match replies.recv_deadline(deadline) {
            Ok(Some(reply)) => {
                let sample = reply.result().expect("an answer, not an error");
                let key = sample.key_expr().as_str();
                assert!(
                    key.starts_with("@/") && key.ends_with("/router"),
                    "a reply from zenohd's admin space, got {key:?}"
                );
                count += 1;
            }
            // The query ended: the channel closes once its last reply is handed out.
            Err(_) => return Some(count),
            Ok(None) => return None,
        }
    }
}

/// Put on [`GROUP_KEY`] from `from` until `heard` counts more than `before`:
/// whether it did within [`BUDGET`].
fn put_until_heard(from: &Session, heard: &AtomicUsize, before: usize, payload: &str) -> bool {
    let deadline = Instant::now() + BUDGET;
    while Instant::now() < deadline {
        from.put(GROUP_KEY, payload)
            .wait()
            .expect("the put is sent");
        std::thread::sleep(Duration::from_millis(50));
        if heard.load(Ordering::SeqCst) > before {
            return true;
        }
    }
    false
}

// The subject is wz holding two of its own sessions at once, not a behaviour
// graded against zenohd: zenohd is the client session's counterparty, and the
// group's is wz.
// wz-proves: none -- two sessions in one process; zenohd only answers session A
#[test]
#[ignore = "binary-dep e2e (zenohd) + multicast on loopback; set WZ_ZENOHD_BIN, run via Layer M / --ignored"]
fn a_client_session_to_zenohd_and_a_multicast_peer_session_run_in_one_process() {
    if enter_network(
        "multicast-loopback",
        &libtest_name!(a_client_session_to_zenohd_and_a_multicast_peer_session_run_in_one_process),
        &[
            wz_codegen_build::ZENOHD_FIXTURE,
            "wz-ap-demo",
            "wz-e2e-admin-probe",
        ],
    ) == NetworkRun::RanInChild
    {
        return;
    }
    // Session A — CLIENT, dialled to the router.
    let (mut zenohd, zenohd_port) = spawn_zenohd_on_ephemeral_tcp(|| {
        tempfile::tempfile().expect("tempfile for readiness probe stderr")
    });
    let config_a = format!(
        r#"{{ mode: "client",
              connect: {{ endpoints: ["tcp/127.0.0.1:{zenohd_port}"] }},
              scouting: {{ multicast: {{ enabled: false }} }} }}"#
    );
    let session_a =
        zenoh::open(Config::from_json5(&config_a).expect("a configuration zenoh reads"))
            .wait()
            .expect("session A reaches Established against zenohd");
    assert_eq!(
        session_a.info().routers_zid().wait().count(),
        1,
        "session A holds its router"
    );

    // Session B — PEER, joined to the group, and session C, the group's publisher.
    let session_b = member();
    let session_c = member();
    let group_samples = Arc::new(AtomicUsize::new(0));
    let _group_subscriber = {
        let group_samples = group_samples.clone();
        session_b
            .declare_subscriber(GROUP_KEY)
            .callback(move |sample| {
                assert_eq!(sample.key_expr().as_str(), GROUP_KEY);
                group_samples.fetch_add(1, Ordering::SeqCst);
            })
            .wait()
            .expect("session B declares its subscriber")
    };

    // Phase 1 — both sessions serve their own transport, in alternation.
    for round in 1..=ROUNDS {
        let replies = admin_replies(&session_a).unwrap_or_else(|| {
            panic!("round {round}: session A's query did not end within {BUDGET:?}")
        });
        assert!(
            replies >= 1,
            "round {round}: every query is answered by zenohd, not only finalised"
        );
        let before = group_samples.load(Ordering::SeqCst);
        assert!(
            put_until_heard(&session_c, &group_samples, before, "one-of-two"),
            "round {round}: session B heard none of session C's puts within {BUDGET:?}"
        );
    }

    // Phase 2 — FAULT CONTAINMENT. The router goes away under session A. A must
    // see it gone, and B and C must not end with it.
    let _ = zenohd.child_mut().kill();
    let _ = zenohd.child_mut().wait();
    let deadline = Instant::now() + Duration::from_secs(30);
    while session_a.info().routers_zid().wait().count() != 0 {
        assert!(
            Instant::now() < deadline,
            "session A did not notice its router was gone within 30s"
        );
        std::thread::sleep(Duration::from_millis(50));
    }
    // And the loss is visible at A's API: a query now reaches nobody, so it ends
    // with no reply rather than waiting on a dead link.
    assert_eq!(
        admin_replies(&session_a),
        Some(0),
        "a query on session A after its router died ends unanswered"
    );

    // Phase 3 — session B is still serving the group after its sibling lost its router.
    for round in 1..=ROUNDS {
        let before = group_samples.load(Ordering::SeqCst);
        assert!(
            put_until_heard(&session_c, &group_samples, before, "after-a"),
            "round {round}: session B heard none of session C's puts after session A lost \
             its router"
        );
    }

    let _ = session_c.close().wait();
    let _ = session_b.close().wait();
    let _ = session_a.close().wait();
}
