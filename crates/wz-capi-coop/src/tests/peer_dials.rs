// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Three peers that each listen and state the other two as endpoints to dial, each a peer of its
//! own (`DialSet::Every`), dialling them again while none has answered: the dials cross, and a
//! node is told of another by the link it dialled and by the one the other dialled. A stated
//! endpoint is dialled until a dial of it is answered, and once more only after the link that dial
//! made is lost, as zenoh's peer connector dials each configured endpoint
//! (`zenoh/src/net/runtime/orchestrator.rs` @ `async fn peers_connector_retry(`) and zenoh-pico's
//! peer adds each connect locator still pending (`vendor/zenoh-pico/src/transport/manager.c` @
//! `static z_result_t _z_add_peers_impl(`). The sessions are the engine against itself in the
//! simulated world (`tests::sim`), under each seed of its list.

use std::net::SocketAddr;

use wz_runtime_coop::ClockSource;
use wz_session_core::policy::{CrossingLinks, SessionPolicy};

use super::config_zid;
use super::listen::{host, world_listener_under};
use super::sim::{each_seed, DialCount, HandedSession, Sim};
use crate::{DialSet, OpenPersistence, OpenRetry};

/// The hosts of the three nodes, `10.0.0.{last}`.
const HOSTS: [u8; 3] = [3, 4, 5];

/// The lease of every link, short enough that a link the session cut goes within the watch.
const LEASE_MS: u64 = 2_000;

/// The gaps between the opens, in milliseconds of the session's clock: none, and around the
/// first waits between the tries of an endpoint that refused its dial.
const GAPS_MS: [u64; 6] = [0, 50, 100, 150, 250, 500];

/// How long the nodes are watched once all three are open, on the session's clock.
const WATCHED_US: u64 = 5_000_000;

/// The port the node on `10.0.0.{last}` listens on.
fn port_of(last: u8) -> SocketAddr {
    SocketAddr::new(host(last), 7447)
}

/// The default policies with `crossing-links` at `crossing`.
fn crossing(crossing: CrossingLinks) -> SessionPolicy {
    let mut policy = SessionPolicy::defaults();
    policy
        .select_crossing_links(crossing)
        .expect("a build that selects policies holds every value of crossing-links");
    policy
}

/// A peer on `10.0.0.{last}` that listens on [`port_of`] as the node `id` under `policy` and
/// dials the two other nodes of [`HOSTS`], each a peer of its own, while `connect` lasts, and
/// again a second after a round of them failed once a link was lost, as a peer of the pico ABI
/// does; handed to the world.
fn node(sim: &Sim, last: u8, id: u8, policy: SessionPolicy, connect: OpenRetry) -> HandedSession {
    let others: Vec<u8> = HOSTS.into_iter().filter(|other| *other != last).collect();
    node_dialling(sim, last, id, policy, connect, &others)
}

/// [`node`], dialling the nodes on the hosts `dials` alone.
fn node_dialling(
    sim: &Sim,
    last: u8,
    id: u8,
    policy: SessionPolicy,
    connect: OpenRetry,
    dials: &[u8],
) -> HandedSession {
    let (engine, _) = world_listener_under(
        sim,
        host(last),
        |config: &mut crate::tests::Stated| {
            config.asks.zid = config_zid(id);
            config.set_listen(vec![format!("tcp/{}", port_of(last))]);
            config.set_dial(dials.iter().map(|other| format!("tcp/{}", port_of(*other))));
            config.asks.dial_set = DialSet::Every;
            config.persistence = OpenPersistence {
                connect,
                ..OpenPersistence::default()
            };
            config.redial_ms = core::num::NonZeroU64::new(1_000);
            config.lease_ms = LEASE_MS;
        },
        |_| policy,
    );
    sim.hand(engine)
}

/// The dials each node made to each other node, by the hosts' order in [`HOSTS`], once the
/// three opened in that order, `gap_ms` of the clock apart, and the world was watched for
/// [`WATCHED_US`]. A gap near the wait before a dial is tried again has the first node try its
/// endpoints again while the later ones dial it, so the dials cross in their handshakes.
fn three_peers(
    sim: &Sim,
    policy: SessionPolicy,
    connect: OpenRetry,
    gap_ms: u64,
) -> [[DialCount; 3]; 3] {
    let mut nodes: Vec<HandedSession> = Vec::new();
    for (last, id) in HOSTS.into_iter().zip([0x11, 0x55, 0x99]) {
        if !nodes.is_empty() {
            sim.advance_ms(gap_ms);
        }
        nodes.push(node(sim, last, id, policy, connect));
    }
    let since = sim.clock().now_us();
    sim.turns_with_time(10, "the nodes to be watched", || {
        sim.clock().now_us() - since >= WATCHED_US
    });
    let dialled = HOSTS.map(|from| HOSTS.map(|to| sim.dialled(host(from), port_of(to))));
    drop(nodes);
    dialled
}

/// The policies a node may hold two links to one node under.
fn policies() -> Vec<(&'static str, SessionPolicy)> {
    vec![
        ("defaults", SessionPolicy::defaults()),
        ("keep-each", crossing(CrossingLinks::KeepEach)),
        ("tie-by-zid", crossing(CrossingLinks::TieByZid)),
        #[cfg(feature = "link-admission")]
        ("admits", super::admitting()),
    ]
}

/// Three peers that dial each endpoint once at their open, as zenoh-pico's peer does by default,
/// opened one after the other: a node dials each other node once, at its open, whether or not
/// the other listened by then, and never again while it is watched, the links the later nodes
/// dialled to it among what it holds; itself it never dials. Turned red by an endpoint dialled
/// again once the open's dials were over, a node holding the node behind it or not.
#[test]
fn three_peers_that_dial_once_dial_each_endpoint_once() {
    each_seed(|seed| {
        for (named, policy) in policies() {
            for gap_ms in GAPS_MS {
                let sim = Sim::new(seed);
                let dialled = three_peers(&sim, policy, OpenRetry::Once, gap_ms);
                assert!(
                    dialled.iter().flatten().all(|dials| dials.begun <= 1),
                    "seed {seed:#x}, {named}, gap {gap_ms} ms: dials, from by to: {dialled:?}"
                );
            }
        }
    });
}

/// Three peers that dial their endpoints again while none answered, opened one after the
/// other: a node makes at most one link to each other node, whichever answered first, and never
/// another while the link that dial made stands. Turned red by a dial of a stated endpoint made
/// again while the session holds the link its first dial made.
#[test]
fn three_peers_that_dial_until_answered_link_each_endpoint_once() {
    each_seed(|seed| {
        for (named, policy) in policies() {
            for gap_ms in GAPS_MS {
                let sim = Sim::new(seed);
                let dialled = three_peers(&sim, policy, OpenRetry::For { ms: 10_000 }, gap_ms);
                assert!(
                    dialled.iter().flatten().all(|dials| dials.made <= 1),
                    "seed {seed:#x}, {named}, gap {gap_ms} ms: dials, from by to: {dialled:?}"
                );
            }
        }
    });
}

/// How long after the later two nodes opened the first node's dials of them are answered.
const ANSWERED_AFTER_MS: [u64; 5] = [0, 100, 300, 1_000, 2_500];

/// How the later nodes answer the first node's dials once they answer them.
#[derive(Clone, Copy, Debug)]
enum Answer {
    /// The node runs the dial's handshake as it runs any.
    Whole,
    /// The node sends its InitAck and closes the link without a Close
    /// (`Sim::end_dials_after_answer`): the way a node that holds one session with each node
    /// refuses a second link to the first.
    Cut,
}

/// The three nodes, the first opened before the other two with its dials of them ended
/// unanswered (`Sim::end_dials_unanswered`) until `answered_after_ms` past the open of the two
/// others, `gap_ms` after its own, and answered as `answer` says after, once watched for
/// [`WATCHED_US`]: the two dial it, and are held by it, before a dial of its is answered.
fn open_first_dials_unanswered(
    sim: &Sim,
    policy: SessionPolicy,
    gap_ms: u64,
    answered_after_ms: u64,
    answer: Answer,
) -> Vec<HandedSession> {
    let [first, rest @ ..] = HOSTS;
    let ids = [0x11, 0x55, 0x99];
    for to in rest {
        sim.end_dials_unanswered(host(first), port_of(to));
        if let Answer::Cut = answer {
            sim.end_dials_after_answer(host(first), port_of(to));
        }
    }
    let connect = OpenRetry::For { ms: 10_000 };
    let mut nodes = vec![node(sim, first, ids[0], policy, connect)];
    sim.advance_ms(gap_ms);
    for (last, id) in rest.into_iter().zip(&ids[1..]) {
        nodes.push(node(sim, last, *id, policy, connect));
    }
    let since = sim.clock().now_us();
    sim.turns_with_time(10, "the dials to be answered", || {
        sim.clock().now_us() - since >= answered_after_ms * 1_000
    });
    for to in rest {
        sim.answer_dials(host(first), port_of(to));
    }
    let since = sim.clock().now_us();
    sim.turns_with_time(10, "the nodes to be watched", || {
        sim.clock().now_us() - since >= WATCHED_US
    });
    nodes
}

/// The dials the first node made to the second and the third so far.
fn first_nodes_dials(sim: &Sim) -> [DialCount; 2] {
    let [first, rest @ ..] = HOSTS;
    rest.map(|to| sim.dialled(host(first), port_of(to)))
}

/// The dials the first node of [`open_first_dials_unanswered`] made to the second and the third.
fn first_dials_unanswered(
    sim: &Sim,
    policy: SessionPolicy,
    gap_ms: u64,
    answered_after_ms: u64,
    answer: Answer,
) -> [DialCount; 2] {
    let nodes = open_first_dials_unanswered(sim, policy, gap_ms, answered_after_ms, answer);
    let dialled = first_nodes_dials(sim);
    drop(nodes);
    dialled
}

/// A node whose first dials of two peers were made and ended unanswered, the peers dialling it
/// and held by it meanwhile, dials each again until a dial of it is answered, and not past that
/// answer, whether the node behind it runs the handshake or answers its InitSyn and closes the
/// link: the dial answered reaches a node the session holds, and is joined to that session or
/// cut there, and either way the endpoint has had its answer, as the session with the node
/// stands. Turned red by a dial of an endpoint begun after one of it was answered, or by two of
/// it answered.
#[test]
fn a_peer_whose_first_dials_ended_unanswered_dials_no_endpoint_past_its_answer() {
    each_seed(|seed| {
        for (named, policy) in policies() {
            for answer in [Answer::Whole, Answer::Cut] {
                for gap_ms in GAPS_MS {
                    for answered_after_ms in ANSWERED_AFTER_MS {
                        let sim = Sim::new(seed);
                        let dialled =
                            first_dials_unanswered(&sim, policy, gap_ms, answered_after_ms, answer);
                        assert!(
                            dialled
                                .iter()
                                .all(|dials| dials.made <= 1 && dials.after_made == 0),
                            "seed {seed:#x}, {named}, {answer:?}, gap {gap_ms} ms, answered \
                             after {answered_after_ms} ms: the first node's dials of the second \
                             and the third: {dialled:?}"
                        );
                    }
                }
            }
        }
    });
}

/// A node that dials two peers, one of which never dials it and answers each of its dials with
/// an InitAck and a close (`Sim::end_dials_after_answer`): the session holds no link to that
/// node, so a cut there is no answer of a node the session holds, and the node dials that
/// endpoint again while its retry lasts; the other peer's endpoint, whose node the session holds,
/// it dials up to the answer and not past it. Turned red by a reading that takes every cut at a
/// node as an answer, held or not (`LinkSupervisor::read_node`), which leaves a node that
/// lost or never had its session with a peer dialling it no more.
#[test]
fn a_peer_dials_again_an_endpoint_whose_node_it_does_not_hold() {
    each_seed(|seed| {
        for (named, policy) in policies() {
            let sim = Sim::new(seed);
            let [first, second, third] = HOSTS;
            sim.end_dials_after_answer(host(first), port_of(third));
            let connect = OpenRetry::For { ms: 10_000 };
            let nodes = [
                node(&sim, first, 0x11, policy, connect),
                node_dialling(&sim, second, 0x55, policy, connect, &[first]),
                node_dialling(&sim, third, 0x99, policy, connect, &[]),
            ];
            let since = sim.clock().now_us();
            sim.turns_with_time(10, "the nodes to be watched", || {
                sim.clock().now_us() - since >= WATCHED_US
            });
            let [held, unheld] = [second, third].map(|to| sim.dialled(host(first), port_of(to)));
            drop(nodes);
            assert!(
                unheld.made >= 2,
                "seed {seed:#x}, {named}: the node no link holds is dialled again: {unheld:?}"
            );
            assert!(
                held.made <= 1 && held.after_made == 0,
                "seed {seed:#x}, {named}: the node the session holds is dialled up to its answer: \
                 {held:?}"
            );
        }
    });
}

/// A node that closes while its sessions with the two others stand, over the links they dialled
/// to it, its own dials of them answered (run whole, or cut by the node), begins no dial from its
/// close on: the close ends each link, and with it the session with each node, but a closing
/// session dials nothing, as zenoh's runtime ends its tasks, its connectors among them, before it
/// closes its transports (`zenoh/src/net/runtime/mod.rs` @
/// `self.task_controller.terminate_all_async().await;`) and zenoh-pico's close stops its runtime
/// first (`vendor/zenoh-pico/src/session/utils.c` @
/// `_Z_RETURN_IF_ERR(_z_runtime_stop(&zn->_runtime));`). Turned red by a close whose ends of the links
/// read as sessions lost, so that a face dials their endpoints again while the session closes.
#[test]
fn a_closing_peer_dials_nothing_as_its_links_end() {
    each_seed(|seed| {
        for (named, policy) in policies() {
            for answer in [Answer::Whole, Answer::Cut] {
                let sim = Sim::new(seed);
                let nodes = open_first_dials_unanswered(&sim, policy, 0, 100, answer);
                let before = first_nodes_dials(&sim);
                nodes[0].close();
                let since = sim.clock().now_us();
                sim.turns_with_time(10, "the close to be watched", || {
                    sim.clock().now_us() - since >= WATCHED_US
                });
                let after = first_nodes_dials(&sim);
                drop(nodes);
                assert!(
                    before
                        .iter()
                        .zip(&after)
                        .all(|(before, after)| before.begun == after.begun),
                    "seed {seed:#x}, {named}, {answer:?}: the first node's dials of the second \
                     and the third before its close and after: {before:?}, {after:?}"
                );
            }
        }
    });
}

/// A node whose close has begun dials none of its endpoints as the sessions with the two others
/// end, the others closing while its own close is still under way: a closing session begins no
/// dial, whatever its faces' lives ask, as zenoh's runtime ends its connectors before it closes
/// anything (`zenoh/src/net/runtime/mod.rs` @ `self.task_controller.terminate_all_async().await;`)
/// and zenoh-pico's close stops its runtime first (`vendor/zenoh-pico/src/session/utils.c` @
/// `_Z_RETURN_IF_ERR(_z_runtime_stop(&zn->_runtime));`). CONTROL: a node whose close has not
/// begun dials an endpoint again once the session with its node ended. Turned red by a dial begun
/// past the mark of the close (`Session::begins_dials`).
#[test]
fn a_peer_whose_close_began_dials_no_endpoint_as_its_sessions_end() {
    each_seed(|seed| {
        for (named, policy) in policies() {
            for answer in [Answer::Whole, Answer::Cut] {
                for closing in [false, true] {
                    let sim = Sim::new(seed);
                    let mut nodes = open_first_dials_unanswered(&sim, policy, 0, 100, answer);
                    let before = first_nodes_dials(&sim);
                    if closing {
                        nodes[0].mark_closing();
                    }
                    for other in &nodes[1..] {
                        other.close();
                    }
                    nodes.truncate(1);
                    let since = sim.clock().now_us();
                    sim.turns_with_time(10, "the ends to be watched", || {
                        sim.clock().now_us() - since >= WATCHED_US
                    });
                    let after = first_nodes_dials(&sim);
                    drop(nodes);
                    let dialled_again = before
                        .iter()
                        .zip(&after)
                        .any(|(before, after)| after.begun > before.begun);
                    assert_eq!(
                        dialled_again, !closing,
                        "seed {seed:#x}, {named}, {answer:?}, closing {closing}: the first \
                         node's dials of the second and the third before the others closed and \
                         after: {before:?}, {after:?}"
                    );
                }
            }
        }
    });
}

/// A node whose sessions with the two others stand over the links they dialled to it, its own
/// dials of them answered (run whole, or cut by the node), loses one of them as that node closes:
/// it does not dial the endpoint of the node whose session stands, as zenoh's runtime dials again
/// only the endpoints of the session that closed (`zenoh/src/net/runtime/orchestrator.rs` @
/// `peers.retain(|p| endpoints.contains(p));`) and zenoh-pico's peer dials no lost peer again
/// (`vendor/zenoh-pico/src/transport/unicast/rx.c` @ `// Peer will be dropped thanks to the error`).
/// Each node is lost in turn, so the one the dial role settled on is lost once. The endpoint of the
/// node lost is dialled again, whichever face stood by for it, in a build that paces redials past
/// its mode's. Turned red by a dial role woken by the loss that walks on to an endpoint dialled as
/// a face of its own (`DirectIo::dial`), or by a face added to an endpoint that went at the node
/// it reached held (`LinkSupervisor::stand_beside`).
#[test]
fn a_peer_that_loses_one_peer_dials_no_node_it_holds() {
    each_seed(|seed| {
        for (named, policy) in policies() {
            for answer in [Answer::Whole, Answer::Cut] {
                for lost in [1, 2] {
                    let sim = Sim::new(seed);
                    let nodes = open_first_dials_unanswered(&sim, policy, 0, 100, answer);
                    let before = first_nodes_dials(&sim);
                    nodes[lost].close();
                    let since = sim.clock().now_us();
                    sim.turns_with_time(10, "the loss to be watched", || {
                        sim.clock().now_us() - since >= WATCHED_US
                    });
                    let after = first_nodes_dials(&sim);
                    drop(nodes);
                    // The other node's place among the first node's dials of the second and the third.
                    let held = 2 - lost;
                    assert_eq!(
                        after[held].begun, before[held].begun,
                        "seed {seed:#x}, {named}, {answer:?}, node {lost} lost: the first node's \
                         dials of the second and the third before the loss and after: \
                         {before:?}, {after:?}"
                    );
                    #[cfg(feature = "reconnect-pace")]
                    assert!(
                        after[lost - 1].begun > before[lost - 1].begun,
                        "seed {seed:#x}, {named}, {answer:?}, node {lost} lost: its endpoint is \
                         dialled again: {before:?}, {after:?}"
                    );
                }
            }
        }
    });
}

/// A node that dialled two peers, neither of which dials it, holds a session with each again once
/// the one it lost is back at its port, whichever it was, as zenoh's runtime dials the endpoints
/// of a session that closed until one opens (`zenoh/src/net/runtime/orchestrator.rs` @
/// `pub(super) fn closed_session(session: &RuntimeSession) {`), and dials the other's endpoint no
/// more meanwhile. CONTROL: before the loss, and until the node is back, it is dialled once and
/// held by none. Turned red by a face added to an endpoint that goes with its lost link
/// (`UnicastLink::stays_beside`).
#[cfg(feature = "reconnect-pace")]
#[test]
fn a_peer_holds_each_endpoint_it_dialled_again_once_its_node_is_back() {
    each_seed(|seed| {
        for lost in [0, 1] {
            let sim = Sim::new(seed);
            let [first, rest @ ..] = HOSTS;
            let policy = SessionPolicy::defaults();
            let connect = OpenRetry::For { ms: 1_000 };
            let listening =
                |at: usize| node_dialling(&sim, rest[at], [0x55, 0x99][at], policy, connect, &[]);
            let mut others = [Some(listening(0)), Some(listening(1))];
            let dialling = node(&sim, first, 0x11, policy, connect);
            sim.turns_with_time(10, "a session with each peer", || dialling.faces_up() == 2);
            let watch = || {
                let since = sim.clock().now_us();
                sim.turns_with_time(10, "the nodes to be watched", || {
                    sim.clock().now_us() - since >= WATCHED_US
                });
                first_nodes_dials(&sim).map(|dials| dials.begun)
            };
            assert_eq!(watch(), [1, 1], "CONTROL: seed {seed:#x}, node {lost}");
            drop(others[lost].take());
            let apart = watch();
            assert_eq!(
                dialling.faces_up(),
                1,
                "CONTROL: seed {seed:#x}, node {lost}"
            );
            assert!(apart[lost] > 1, "seed {seed:#x}, node {lost}: {apart:?}");
            others[lost] = Some(listening(lost));
            sim.turns_with_time(10, "the session with the node that is back", || {
                dialling.faces_up() == 2
            });
            assert_eq!(watch()[1 - lost], 1, "seed {seed:#x}, node {lost}");
            drop(dialling);
            drop(others);
        }
    });
}
