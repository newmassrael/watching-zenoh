// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The group of a node of this library (`router-node`) and zenoh-ext's own `Group`.
//!
//! The engine's `group` tests hold a node and members of this library that dial it, and
//! `router_node_zenohd_interop` puts a stock zenohd between a node and a client of this library: in
//! both every member is wz, so a record, a keep-alive or an announcement spelled wrongly would be
//! read back by the same wrong reader. Here the other member is upstream's group, the `z_view_size`
//! example of the pinned zenoh-ext, which dials the node as a client of its south, waits for its view
//! to reach the size it was asked for, and prints that view.
//!
//! No leg holds a `Leave`: no group, upstream's or wz's, sends one, and a member leaves a view by its
//! lease (`wz_group_membership_zenoh_ext_interop` of `wz-integration-tests`, which also holds the
//! election against upstream's).
//!
//! `#[ignore]` (binary-dep e2e): needs the zenoh-ext example `z_view_size` that
//! `scripts/build-zenohd.sh` builds beside zenohd (or `WZ_ZENOH_EXT_EXAMPLES_DIR`). Run via
//! Layer Z / `--ignored`.

use std::io::Read as _;
use std::process::{Child, Stdio};
use std::sync::mpsc::{channel, Receiver};

use wz_host_test_support::stall::until;

use crate::group::{Beacon, Joined, HOUR_MS};
use crate::node::{only_link, south_of_clients, Publisher, HERE};
use crate::opened::Opened;
use crate::session::{dialled, listening, locator_of, zid_of};
use crate::stock::example;

const GROUP: &str = "wz/router-node/zenoh-ext/group";

const NODE: &str = "a-node";
const CLIENT: &str = "wz-client";
const ORACLE: &str = "oracle";

/// The lease the oracle states (`zenoh-ext/examples/examples/z_view_size.rs` @
/// `.lease(Duration::from_secs(3))`), in milliseconds.
const ORACLE_LEASE_MS: u64 = 3_000;

/// The head of the view the oracle prints, a member a line behind it, before it ends
/// (`zenoh-ext/examples/examples/z_view_size.rs` @ `Established view size of`). It is read once the
/// oracle is over, so no wait names it.
const ESTABLISHED: &str = "Established view size of";

/// A node that keeps a south for its clients.
fn node() -> Opened {
    listening(HERE, &[south_of_clients()])
}

/// A `z_view_size` that joins [`GROUP`] as [`ORACLE`], killed when dropped.
struct Oracle {
    child: Child,
    /// All it wrote, told once it has ended.
    wrote: Receiver<String>,
}

impl Oracle {
    /// One that dials `node` alone, and waits for a view of `size` members.
    fn dialling(node: &Opened, size: usize) -> Self {
        let mut command = example(
            "WZ_ZENOH_EXT_EXAMPLES_DIR",
            "z_view_size",
            &[
                "--mode",
                "client",
                "-e",
                &locator_of(node),
                "--group",
                GROUP,
                "--size",
                &size.to_string(),
                "--timeout",
                &(HOUR_MS / 1_000).to_string(),
                "--id",
                ORACLE,
            ],
        );
        let mut child = command
            .stdout(Stdio::piped())
            .spawn()
            .expect("z_view_size spawns");
        let mut out = child.stdout.take().expect("the output is the test's");
        let (tell, wrote) = channel();
        // The thread ends with the output, which ends with the program.
        std::thread::spawn(move || {
            let mut all = String::new();
            let read = out.read_to_string(&mut all);
            read.expect("what the program wrote is text");
            // A test that killed the program reads nothing of it.
            let _ = tell.send(all);
        });
        Self { child, wrote }
    }

    /// The ids of the view it printed, which it does before it ends, once it has the size it was
    /// asked for.
    fn view(self) -> Vec<String> {
        let wrote = until("the oracle's end", || self.wrote.try_recv().ok());
        let Some((_, view)) = wrote.split_once(ESTABLISHED) else {
            panic!("z_view_size ended without a view:\n{wrote}");
        };
        // The rest of the head's line first.
        let mut ids: Vec<String> = view
            .lines()
            .skip(1)
            .map(|line| line.trim().trim_start_matches("- ").to_owned())
            .collect();
        ids.sort();
        ids
    }
}

impl Drop for Oracle {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// Upstream's group finds a node that joined before it, and so whose announcement it never heard, by
/// the node's keep-alive and the record it then asks the node for (`zenoh-ext/src/group.rs` @
/// `let qres = format!`), and holds no member of another group the node joined. Turned red by a node
/// that sends no keep-alive or answers no query for its record: the oracle then waits.
#[test]
#[ignore = "binary-dep e2e (zenoh-ext z_view_size dials a node); Layer Z runs via --ignored"]
fn a_zenoh_ext_member_finds_a_node_that_joined_first_by_its_beacon_and_its_record() {
    let node = node();
    let _elsewhere = Joined::by(&node, "wz/router-node/other", "a-stranger", Beacon::Often);
    let _joined = Joined::by(&node, GROUP, NODE, Beacon::Often);
    assert_eq!(Oracle::dialling(&node, 2).view(), [NODE, ORACLE]);
}

/// Upstream's group, joined first, hears the announcement of a node, which is all that tells of it:
/// the node's first keep-alive is far off. The node joins once the oracle's subscriber of the group's
/// events is known to it, so the announcement, sent once, has where to go. Turned red by a node that
/// announces no join.
#[test]
#[ignore = "binary-dep e2e (zenoh-ext z_view_size dials a node); Layer Z runs via --ignored"]
fn a_zenoh_ext_member_that_joined_first_hears_the_announcement_of_a_node() {
    let node = node();
    let events = Publisher::of(&node, &format!("zenoh/ext/net/group/{GROUP}/evt"));
    let oracle = Oracle::dialling(&node, 2);
    until("the oracle's subscriber of the events", || events.matches());
    let _joined = Joined::by(&node, GROUP, NODE, Beacon::Never);
    assert_eq!(oracle.view(), [NODE, ORACLE]);
}

/// A node takes a member of upstream's group into its view with the lease that member stated, and
/// drops it once it is gone, though the node's own lease is an hour. Turned red by a node that reads
/// the lease wrongly, or times a member by its own: the test then waits for the member to go.
#[test]
#[ignore = "binary-dep e2e (zenoh-ext z_view_size dials a node); Layer Z runs via --ignored"]
fn a_node_finds_a_zenoh_ext_member_and_drops_it_on_the_lease_it_stated() {
    let node = node();
    let joined = Joined::by(&node, GROUP, NODE, Beacon::Never);
    // Of three members, which never come, so it runs until it is killed.
    let oracle = Oracle::dialling(&node, 3);
    let both = [
        (NODE.to_owned(), HOUR_MS),
        (ORACLE.to_owned(), ORACLE_LEASE_MS),
    ];
    until("the oracle in the node's view", || joined.view() == both);
    drop(oracle);
    until("the oracle gone from the node's view", || {
        joined.ids() == [NODE]
    });
}

/// A client of this library and upstream's group, two clients of one node, find each other through
/// it: the client's one link is the node's, and the oracle dials nothing else. The oracle waits for a
/// third member, which joins once the client holds the oracle, so neither ends before the other found
/// it. Turned red by a node that hands a client face no best-matching query: the oracle then waits.
#[test]
#[ignore = "binary-dep e2e (zenoh-ext z_view_size dials a node); Layer Z runs via --ignored"]
fn a_wz_client_and_a_zenoh_ext_member_meet_in_a_group_through_a_node() {
    let node = node();
    let client = dialled(&locator_of(&node), &[]);
    let joined = Joined::by(&client, GROUP, CLIENT, Beacon::Often);
    let oracle = Oracle::dialling(&node, 3);
    until("the oracle in the client's view", || {
        joined.ids() == [ORACLE, CLIENT]
    });
    let _third = Joined::by(&node, GROUP, NODE, Beacon::Often);
    assert_eq!(oracle.view(), [NODE, ORACLE, CLIENT]);
    assert_eq!(only_link(&client), zid_of(&node));
}
