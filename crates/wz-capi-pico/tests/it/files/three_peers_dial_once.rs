// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//
//! Three peers that each listen and each dial the other two declare a key expression and put on
//! it, and every dial is read where it crosses the network ([`Streams::dials`]) and not where the
//! session says it made it.
//!
//! A peer dials each endpoint its config states until a dial of it is answered, and again only
//! once the link that dial made is lost: zenoh's peer connector dials a configured endpoint until
//! a transport opens over it (`zenoh/src/net/runtime/orchestrator.rs` @
//! `async fn peers_connector_retry(`), a link to a node it already holds joining that transport
//! (`io/zenoh-transport/src/unicast/manager.rs` @ `self.init_existing_transport_unicast(`), and
//! zenoh-pico's peer marks a connect locator done once it was added
//! (`vendor/zenoh-pico/src/transport/manager.c` @ `peer->_state = _Z_PENDING_PEER_STATE_DONE;`).
//! So each node makes one connection to each other node, however the dials cross.
//!
//! The nodes are sessions of the simulated world (`crate::world`) over streams of the program's
//! transport (`crate::streams`), on the test's thread: when a dial is answered, and how, is the
//! test's to state, so each crossing is one the test makes and every wait is a count of turns. The
//! engine's own tests of the same dials run every policy and seed in its world
//! (`crates/wz-capi-coop/src/tests/peer_dials.rs`); what is held here is the session this ABI
//! opens from a config that lists the endpoints.
//!
//! ```text
//! cargo test -p wz-capi-pico --all-features --test wz_capi_pico_it files::three_peers_dial_once::
//! ```

// The connect timeout an endpoint is dialled again within is of the unstable surface.
#![cfg(all(
    feature = "link-tcp",
    feature = "peer",
    feature = "unstable-api",
    feature = "app-transport",
    feature = "time-base",
    feature = "session-step",
    feature = "config-drive",
    feature = "multi-thread"
))]

use std::ffi::CStr;
use std::sync::Arc;

use wz_capi_pico::{
    z_bytes_copy_from_str, z_bytes_move, z_config_default, z_config_loan_mut, z_owned_config_t,
    z_put, z_session_loan, z_view_keyexpr_from_str, z_view_keyexpr_loan, z_view_keyexpr_t,
    zp_config_insert, Z_CONFIG_CONNECT_KEY, Z_CONFIG_CONNECT_TIMEOUT_KEY, Z_CONFIG_LISTEN_KEY,
    Z_CONFIG_SESSION_ZID_KEY, Z_OK,
};

use crate::streams::{Answers, Dialled, Streams};
use crate::world::{Node, World};

/// The nodes' zids, in the order of their ports.
const ZIDS: [&CStr; 3] = [
    c"11000000-0000-0000-0000-000000000000",
    c"55000000-0000-0000-0000-000000000000",
    c"99000000-0000-0000-0000-000000000000",
];

/// The locator each node listens on.
const AT: [&CStr; 3] = [
    c"tcp/192.0.2.1:7447",
    c"tcp/192.0.2.1:7448",
    c"tcp/192.0.2.1:7449",
];

/// How long the nodes run once their dials are answered: past several of the second a session
/// waits before it dials a lost endpoint again.
const RUN_MS: u64 = 4_000;

/// How long the others run on once a node closed, past several of that second too.
const AFTER_CLOSE_MS: u64 = 2_500;

/// How long a node dials an endpoint that refuses again, as the program this stands for states it.
const RETRY_MS: &CStr = c"10000";

/// The policies a session's config states, each with its value.
type Policies = &'static [(&'static CStr, &'static CStr)];

/// The three nodes, each by its place in [`ZIDS`] whatever the order they opened in.
struct Three {
    world: World,
    streams: Arc<Streams>,
    policies: Policies,
    nodes: [Option<Node>; 3],
    /// The index of each node's transport, by which the streams name its dials.
    index: [usize; 3],
}

impl Three {
    fn new(policies: Policies) -> Self {
        Self {
            world: World::new(),
            streams: Streams::new(),
            policies,
            nodes: [None, None, None],
            index: [usize::MAX; 3],
        }
    }

    /// Open the node `at`, which listens on its locator and dials each of `connect`, a dial of each
    /// answered as `answers` says, dialling an endpoint that refuses again for `retry_ms` where one is
    /// named.
    fn open(&mut self, at: usize, connect: &[usize], answers: Answers, retry_ms: Option<&CStr>) {
        self.index[at] = self.streams.next_session();
        for to in connect {
            self.streams.answer_dials(self.index[at], AT[*to], answers);
        }
        // SAFETY: a fresh config, which the open consumes, and C strings that outlive each call.
        let node = unsafe {
            let mut config: z_owned_config_t = std::mem::zeroed();
            assert_eq!(z_config_default(&mut config), Z_OK);
            #[cfg(feature = "config-policy")]
            for (policy, value) in self.policies {
                assert_eq!(
                    wz_capi_pico::config_policy::zext_config_set_policy(
                        z_config_loan_mut(&mut config),
                        policy.as_ptr(),
                        value.as_ptr()
                    ),
                    Z_OK,
                    "the build's domain of {policy:?} holds {value:?}"
                );
            }
            #[cfg(not(feature = "config-policy"))]
            assert!(self.policies.is_empty(), "a build that states no policy");
            let retry = retry_ms.map(|ms| (Z_CONFIG_CONNECT_TIMEOUT_KEY, ms));
            for (key, value) in retry
                .into_iter()
                .chain([(Z_CONFIG_SESSION_ZID_KEY, ZIDS[at])])
            {
                assert_eq!(
                    zp_config_insert(z_config_loan_mut(&mut config), key, value.as_ptr()),
                    Z_OK
                );
            }
            let mut endpoints = vec![(Z_CONFIG_LISTEN_KEY, AT[at])];
            endpoints.extend(connect.iter().map(|to| (Z_CONFIG_CONNECT_KEY, AT[*to])));
            self.streams
                .open_with(&self.world, &mut config, &endpoints)
                .unwrap_or_else(|refused| panic!("the peer {at} opens, it answered {refused}"))
        };
        self.nodes[at] = Some(node);
    }

    /// Have the dials `from` makes of `to` answered as `answers` says, one under way among them.
    fn answer(&self, from: usize, to: usize, answers: Answers) {
        self.streams.answer_dials(self.index[from], AT[to], answers);
    }

    /// The dials `from` made of `to`, refused ones among them.
    fn dials(&self, from: usize, to: usize) -> Vec<Dialled> {
        self.streams.dials(self.index[from], AT[to])
    }

    /// Turn the world until the first node holds the links the two others dialled to it.
    fn until_the_first_holds_both(&self) {
        self.world
            .until("the first node to hold the two others", || {
                self.nodes[0]
                    .as_ref()
                    .is_some_and(|first| self.world.faces_up(first) == 2)
            });
    }

    /// Run the world for `ms` of its time, each open node putting on `demo/three` each 100 ms.
    fn run_ms(&self, ms: u64) {
        for _ in 0..ms / 100 {
            for node in self.nodes.iter().flatten() {
                put(node);
            }
            self.world.for_ms(100);
        }
    }

    /// Close the node `at` and let it go.
    fn close(&mut self, at: usize) {
        self.world
            .close(self.nodes[at].take().expect("a node still open"));
    }

    /// Close the nodes left.
    fn end(mut self) {
        for node in self.nodes.iter_mut().filter_map(Option::take) {
            self.world.close(node);
        }
    }
}

/// A put on `demo/three` of `session`.
fn put(session: &Node) {
    // SAFETY: an open session, and values of this frame the calls take or copy.
    unsafe {
        let mut ke: z_view_keyexpr_t = std::mem::zeroed();
        assert_eq!(
            z_view_keyexpr_from_str(&mut ke, c"demo/three".as_ptr()),
            Z_OK
        );
        let mut buf = std::mem::zeroed();
        assert_eq!(z_bytes_copy_from_str(&mut buf, c"payload".as_ptr()), Z_OK);
        assert_eq!(
            z_put(
                z_session_loan(&**session),
                z_view_keyexpr_loan(&ke),
                z_bytes_move(&mut buf),
                std::ptr::null(),
            ),
            Z_OK
        );
    }
}

/// Every order the three nodes can open in.
const ORDERS: [[usize; 3]; 6] = [
    [0, 1, 2],
    [0, 2, 1],
    [1, 0, 2],
    [1, 2, 0],
    [2, 0, 1],
    [2, 1, 0],
];

/// The six dials of three nodes, each by who dials and whom.
const CROSSING: [(usize, usize); 6] = [(0, 1), (0, 2), (1, 0), (1, 2), (2, 0), (2, 1)];

/// The three nodes, opened in `order`, every dial under way until all three listen and then answered
/// in the order of `answered`: the dials of nodes opened at one moment, each made before any is
/// answered. Run for [`RUN_MS`].
fn crossing_dials(order: [usize; 3], answered: impl Iterator<Item = (usize, usize)>) -> Three {
    let mut three = Three::new(&[]);
    for at in order {
        let others: Vec<usize> = (0..3).filter(|to| *to != at).collect();
        three.open(at, &others, Answers::Late, None);
    }
    for (from, to) in answered {
        three.answer(from, to, Answers::AtOnce);
    }
    three.run_ms(RUN_MS);
    three
}

/// Run `judge` on the three nodes of [`crossing_dials`] under each order of their opens, their dials
/// answered in each of the twelve orders that begin at one dial and go round, forward or back.
fn each_crossing(judge: impl Fn(Three, &str)) {
    for order in ORDERS {
        for first in 0..CROSSING.len() {
            for back in [false, true] {
                let answered = (0..CROSSING.len()).map(|nth| {
                    let nth = if back { CROSSING.len() - nth } else { nth };
                    CROSSING[(first + nth) % CROSSING.len()]
                });
                let run = format!("opened {order:?}, answered from {first}, back {back}");
                judge(crossing_dials(order, answered), &run);
            }
        }
    }
}

/// Each node makes one connection to each other node, whichever of the crossing dials completes
/// first. Turned red by a dial of a stated endpoint made again while the link its first dial made
/// stands, or after a link to its node came up another way.
#[test]
fn three_peers_that_dial_each_other_at_once_dial_each_node_once() {
    let _program = crate::programs::admit();
    each_crossing(|three, run| {
        for (from, to) in CROSSING {
            let dials = three.dials(from, to);
            assert!(
                matches!(dials[..], [Dialled { made: true, .. }]),
                "{run}: the dials of {to} by {from}: {dials:?}"
            );
        }
        three.end();
    });
}

/// The first node opens and dials the two others, each dial answered as `unanswered` says while they
/// open, dial it and are held by it; only then are its dials answered. Run for [`RUN_MS`].
fn first_dials_unanswered(unanswered: Answers) -> Three {
    let mut three = Three::new(&[]);
    three.open(0, &[1, 2], unanswered, Some(RETRY_MS));
    three.open(1, &[0, 2], Answers::Late, Some(RETRY_MS));
    three.open(2, &[0, 1], Answers::Late, Some(RETRY_MS));
    for (from, to) in [(1, 0), (2, 0), (1, 2), (2, 1)] {
        three.answer(from, to, Answers::AtOnce);
    }
    three.until_the_first_holds_both();
    for to in [1, 2] {
        three.answer(0, to, Answers::AtOnce);
    }
    three.run_ms(RUN_MS);
    three
}

/// A node whose first dials were refused dials each endpoint again until a dial of it is
/// answered, and that once: the nodes behind them are held by the links they dialled to it by
/// then, and the dial answered joins them or is cut, but the endpoint is not dialled again.
/// Turned red by a dial of an endpoint made again after a dial of it was answered, the node
/// behind it held.
#[test]
fn a_peer_whose_first_dials_were_refused_dials_each_endpoint_once_answered() {
    let _program = crate::programs::admit();
    let three = first_dials_unanswered(Answers::Refused);
    for to in [1, 2] {
        let dials = three.dials(0, to);
        let (last, refused) = dials.split_last().expect("the first node dials it");
        assert!(
            !refused.is_empty() && refused.iter().all(|dial| !dial.made),
            "CONTROL: the first dials of {to} were refused: {dials:?}"
        );
        assert!(
            last.made && last.back > 0,
            "the dial of {to} answered is the last: {dials:?}"
        );
    }
    three.end();
}

/// A node whose first dials were made and ended unanswered dials each endpoint again until a
/// dial of it is answered, and not after: the dial answered reaches a node held by the link it
/// dialled to the first, and is joined to that session or cut, so the endpoint has its answer.
/// Turned red by a dial of an endpoint made after a dial of it was answered (the node's `InitAck`
/// carried back), or by two dials of it answered.
#[test]
fn a_peer_whose_first_dials_ended_unanswered_dials_no_endpoint_past_its_answer() {
    let _program = crate::programs::admit();
    let three = first_dials_unanswered(Answers::EndedUnanswered);
    for to in [1, 2] {
        let dials = three.dials(0, to);
        let (last, ended) = dials.split_last().expect("the first node dials it");
        assert!(
            !ended.is_empty()
                && ended
                    .iter()
                    .all(|dial| dial.made && dial.out > 0 && dial.back == 0),
            "CONTROL: the first dials of {to} were made and ended unanswered: {dials:?}"
        );
        assert!(
            last.made && last.back > 0,
            "the dial of {to} answered is the last: {dials:?}"
        );
    }
    three.end();
}

/// Three peers that dial one another at once, the first of which closes while the other two run
/// on: the first makes one connection to each other node, before its close as after it, and each
/// of them one to it until it closes, so it holds as many links as nodes that dialled it and nodes
/// it dialled, as zenoh's runtime ends its connectors before it closes a transport
/// (`zenoh/src/net/runtime/mod.rs` @ `self.task_controller.terminate_all_async().await;`) and
/// zenoh-pico's close stops the tasks that add its peers first
/// (`vendor/zenoh-pico/src/session/utils.c` @ `_Z_RETURN_IF_ERR(_z_runtime_stop(&zn->_runtime));`).
/// The others may dial it again once it is gone, a node they lost. Turned red by a dial the closing
/// node begins as its links end, or by an endpoint dialled again while its node is held.
#[test]
fn a_peer_that_closes_first_dials_no_node_again() {
    let _program = crate::programs::admit();
    each_crossing(|mut three, run| {
        for (from, to) in [(1, 0), (2, 0)] {
            let dials = three.dials(from, to);
            assert_eq!(
                dials.len(),
                1,
                "{run}: the dials of the first by {from} before it closed: {dials:?}"
            );
        }
        three.close(0);
        three.run_ms(AFTER_CLOSE_MS);
        for to in [1, 2] {
            let dials = three.dials(0, to);
            assert_eq!(
                dials.len(),
                1,
                "{run}: the first node's dials of {to}, its close over: {dials:?}"
            );
        }
        three.end();
    });
}

/// A node whose dials are each answered by a node it holds already and cut before its `OpenSyn`
/// dials each endpoint that once, for its whole life and its close: the endpoint has had its
/// answer, a session with that node standing, as zenoh-pico's peer marks a connect locator done
/// once it was added (`vendor/zenoh-pico/src/transport/manager.c` @
/// `peer->_state = _Z_PENDING_PEER_STATE_DONE;`), and its close begins no dial. It holds the two
/// links the others dialled to it. Turned red by a cut handshake at a held node read as an end and
/// dialled again, or a dial begun while the node closes.
#[test]
fn a_peer_whose_dials_are_answered_and_cut_at_held_nodes_dials_each_once() {
    let _program = crate::programs::admit();
    let mut three = Three::new(&[]);
    // The first node's dials are under way until it holds the others by the links they dialled.
    three.open(0, &[1, 2], Answers::Late, Some(RETRY_MS));
    for at in [1, 2] {
        three.open(at, &[0], Answers::AtOnce, None);
    }
    three.until_the_first_holds_both();
    for to in [1, 2] {
        three.answer(0, to, Answers::EndedAfterAnswer);
    }
    three.run_ms(RUN_MS);
    for from in [1, 2] {
        let dials = three.dials(from, 0);
        assert_eq!(
            dials.len(),
            1,
            "the dials of the first by {from} before it closed: {dials:?}"
        );
    }
    three.close(0);
    three.run_ms(AFTER_CLOSE_MS);
    for to in [1, 2] {
        let dials = three.dials(0, to);
        assert!(
            matches!(
                dials[..],
                [Dialled {
                    made: true,
                    back: 1..,
                    ..
                }]
            ),
            "the first node's dials of {to}, one answered and cut: {dials:?}"
        );
    }
    three.end();
}

/// The policies a node is run under: the build's, and with its links admitted where the build
/// carries the admission and a config that states it.
fn admissions() -> Vec<Policies> {
    vec![
        &[],
        #[cfg(all(feature = "link-admission", feature = "config-policy"))]
        &[(c"link-admission", c"on")],
    ]
}

/// The first node opens and dials the third's endpoint, then the second's, refused while its retry
/// lasts; the two open, dial it and are held by it, and only then are its dials taken, so they
/// reach nodes it holds. All run for [`RUN_MS`] under `policies`; then the node at `lost`, the second or
/// the third, closes while the other two run on for [`AFTER_CLOSE_MS`]. How many dials the first made
/// of the second and of the third before that node closed, and how many once the other two had run
/// on.
fn one_closes(policies: Policies, lost: usize) -> [[usize; 2]; 2] {
    let mut three = Three::new(policies);
    // The first dials the third's endpoint first, as the program this stands for lists them.
    three.open(0, &[2, 1], Answers::Refused, Some(RETRY_MS));
    for at in [1, 2] {
        three.open(at, &[0], Answers::AtOnce, None);
    }
    three.until_the_first_holds_both();
    for to in [1, 2] {
        three.answer(0, to, Answers::AtOnce);
    }
    let made = |three: &Three| [1, 2].map(|to| three.dials(0, to).len());
    three.run_ms(RUN_MS);
    let before = made(&three);
    three.close(lost);
    three.run_ms(AFTER_CLOSE_MS);
    let after = made(&three);
    three.end();
    [before, after]
}

/// A node that holds the two others over the links they dialled to it, its own dials of them
/// answered, loses one of them as it closes, each in turn: it does not dial the endpoint of the
/// other, whose session stands, under the build's policies and with its links admitted, as
/// zenoh's runtime dials again only the endpoints of the session that closed
/// (`zenoh/src/net/runtime/orchestrator.rs` @ `peers.retain(|p| endpoints.contains(p));`) and
/// zenoh-pico's peer dials no lost peer again (`vendor/zenoh-pico/src/transport/unicast/rx.c` @
/// `// Peer will be dropped thanks to the error`). The lost node's endpoint, dialled again, is
/// refused at once, so a walk past it reaches the other's at once. Turned red by a dial woken by the loss
/// that walks on to the endpoint of a node the session holds.
///
/// Whether the lost node is dialled again is the build's: where the dial role stands by for a
/// node another link holds (an admission compiled in refuses its link there whatever the policy
/// says, and `crossing-links` `tie-by-zid` ends it), the node it stood by for is dialled again
/// once lost; where each link is a face of its own and a peer dials nothing again (`keep-each`
/// and `reconnect` `as-mode`), none is, as zenoh-pico's peer marks a connect locator done once
/// it was added (`vendor/zenoh-pico/src/transport/manager.c` @
/// `peer->_state = _Z_PENDING_PEER_STATE_DONE;`).
#[test]
fn a_peer_that_loses_one_peer_dials_no_node_it_holds() {
    let _program = crate::programs::admit();
    use wz_session_core::policy::{CrossingLinks, Reconnect};
    use wz_session_core::policy_binding::PolicyValue;
    let read: Vec<_> = admissions()
        .into_iter()
        .flat_map(|policies| [1, 2].map(|lost| (policies, lost, one_closes(policies, lost))))
        .collect();
    assert!(
        read.iter()
            .all(|(_, lost, [before, after])| after[2 - lost] == before[2 - lost]),
        "under each policy and each node lost, the first node's connections to the second and \
         the third before the loss and after: {read:?}"
    );
    let stands_by = cfg!(feature = "link-admission")
        || <CrossingLinks as PolicyValue>::DEFAULT == CrossingLinks::TieByZid;
    let peer_dials_none_again = matches!(
        <Reconnect as PolicyValue>::DEFAULT,
        Reconnect::AsMode | Reconnect::None
    );
    for policies in admissions() {
        let under = || read.iter().filter(move |(stated, ..)| *stated == policies);
        if stands_by {
            // CONTROL: the node whose endpoint the dial role stood by for is dialled again.
            assert!(
                under().any(|(_, lost, [before, after])| after[lost - 1] > before[lost - 1]),
                "{policies:?}: a lost node is dialled again: {read:?}"
            );
        } else if peer_dials_none_again {
            assert!(
                under().all(|(_, _, [before, after])| after == before),
                "{policies:?}: no node is dialled again, the lost one included: {read:?}"
            );
        }
    }
}
