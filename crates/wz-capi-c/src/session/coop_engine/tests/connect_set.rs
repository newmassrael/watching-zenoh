// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a session's `connect` states decides which endpoints it dials, how often and for how long,
//! and what becomes of the session where one refuses. The world refuses a dial as a host that is not
//! up yet does, and counts how often each locator was dialled.
//!
//! A session the program drives waits for no link in its open: an endpoint it is to dial again is
//! dialled by its steps, on the world's time, and a budget spent there ends the session where it
//! fails the open of one that waits for its link (`wz-capi-coop`'s `tests/dial_set.rs` and
//! `tests/sim.rs`). What a schedule and a budget buy is therefore read as the times of the dials.

use super::pair::{subscriber_of, undeclare_subscriber, Sender, Via};
use super::*;
use std::sync::atomic::Ordering::SeqCst;
use std::sync::Arc;

use crate::result::Z_ENETWORK;
#[cfg(feature = "time-base")]
use crate::result::Z_ESESSION_CLOSED;
use crate::sim_world::{Node, World};

const KEY: &str = "wz/connect/set";

/// A schedule that waits 100 ms, then twice as long each time up to 400 ms.
#[cfg(feature = "time-base")]
const DOUBLING: (&str, &str) = (
    "connect/retry",
    "{period_init_ms:100,period_max_ms:400,period_increase_factor:2}",
);

/// A multicast group, which no transport of the world carries.
const GROUP: &str = "udp/224.0.0.227:7455";

/// The world's locator `n`, as an endpoint a test lists.
pub(super) fn at(n: u16) -> String {
    World::locator(n)
}

/// The config of a node in `mode` that dials `endpoints`, and states `more`.
fn dialler(
    mode: &str,
    endpoints: &[String],
    more: &[(&'static str, &str)],
) -> Vec<(&'static str, String)> {
    let mut entries = vec![
        ("mode", format!("\"{mode}\"")),
        ("connect/endpoints", format!("{endpoints:?}")),
    ];
    entries.extend(more.iter().map(|&(key, value)| (key, value.to_owned())));
    entries
}

/// A peer that listens on the world's locator `n`.
fn listener(world: &Arc<World>, n: u16) -> Node {
    world.opened(
        &[
            ("mode", "\"peer\"".to_owned()),
            ("listen/endpoints", format!("{:?}", [at(n)])),
        ],
        "the listener opens",
    )
}

/// How many samples a subscriber of `to` is handed of one put of `from`.
fn crosses(world: &World, from: &z_owned_session_t, to: &z_owned_session_t) -> usize {
    let heard: &'static Heard = Box::leak(Box::default());
    let subscriber = subscriber_of(to, KEY, heard);
    world.turns_to_rest();
    Sender::new(from, Via::SessionPut, KEY).put(1);
    world.turns_to_rest();
    undeclare_subscriber(subscriber);
    world.turns_to_rest();
    heard.samples.load(SeqCst)
}

/// A client that states a budget dials its endpoint again, on the schedule it states, until its
/// listener answers. Turned red by a budget or a schedule not read from the config.
#[cfg(feature = "time-base")]
#[test]
fn a_client_dials_again_inside_its_budget_until_its_listener_answers() {
    let world = World::new();
    let hub = listener(&world, 0);
    world.refuse_dials(0, 2);
    let client = world.opened(
        &dialler(
            "client",
            &[at(0)],
            &[("connect/timeout_ms", "1000"), DOUBLING],
        ),
        "a client that dials again",
    );
    world.turns_until("the client's link is up", || world.streams().1 == 1);
    assert_eq!(world.dialled_at(0), [0, 100, 300]);
    assert_eq!(crosses(&world, &hub, &client), 1);
    world.end([client, hub]);
}

/// A client whose endpoint refuses it until its budget is spent is ended there: the waits double up
/// to the longest the schedule allows, and the last is cut to what the budget leaves, no dial made
/// at its end, as zenoh bounds the whole of a retry (`zenoh/src/net/runtime/orchestrator.rs` @
/// `let res = tokio::time::timeout(timeout, async {`). Turned red by a schedule that does not
/// lengthen or does not stop lengthening, by a wait past the budget or a dial at its end, and by a
/// client that never gives up.
#[cfg(feature = "time-base")]
#[test]
fn a_client_whose_budget_is_spent_is_ended() {
    let world = World::new();
    let client = world.opened(
        &dialler(
            "client",
            &[at(0)],
            &[("connect/timeout_ms", "1200"), DOUBLING],
        ),
        "a client that dials again",
    );
    assert_eq!(world.turns_until_ended(client), Z_ESESSION_CLOSED);
    assert_eq!(world.dialled_at(0), [0, 100, 300, 700, 1100]);
    assert_eq!(world.now_ms(), 1200);
    world.end([]);
}

/// A client that states no budget makes one attempt and fails its open, whatever
/// `connect/exit_on_failure` says: zenoh's client connect never reads that key and fails its open
/// when no endpoint connected. Turned red by a client that dials again under the shipped budget of
/// zero, or one opened with no node.
#[test]
fn a_client_without_a_budget_fails_its_open_on_its_one_attempt() {
    for more in [&[][..], &[("connect/exit_on_failure", "false")]] {
        let world = World::new();
        let (code, refused) = world.open(&dialler("client", &[at(0)], more));
        assert_eq!(code, Z_ENETWORK, "{more:?}");
        assert_eq!(world.dials(0), 1, "{more:?}");
        world.end([refused]);
    }
}

/// A client with a budget walks its endpoints in order and dials the first one it does not reach
/// again until the budget is spent, as zenoh-c's client connect does: the endpoint after it, which
/// a listener serves, is never dialled (`zenoh/src/net/runtime/orchestrator.rs` @
/// `.peers_connector_retry(peers_to_retry, false)`). The CONTROL is the served one first, which
/// opens and dials no other. Turned red by an open that goes on to its second endpoint.
#[cfg(all(feature = "connect-holds-endpoint", feature = "time-base"))]
#[test]
fn a_client_with_a_budget_holds_its_first_endpoint_until_the_budget_is_spent() {
    let world = World::new();
    let hub = listener(&world, 0);
    let budget = [("connect/timeout_ms", "1000"), DOUBLING];
    let client = world.opened(
        &dialler("client", &[at(0), at(1)], &budget),
        "CONTROL: the served endpoint first",
    );
    world.turns_until("CONTROL: its link is up", || world.streams().1 == 1);
    assert_eq!((world.dials(0), world.dials(1)), (1, 0), "CONTROL");
    let holding = world.opened(
        &dialler("client", &[at(1), at(0)], &budget),
        "a client that dials again",
    );
    assert_eq!(world.turns_until_ended(holding), Z_ESESSION_CLOSED);
    assert_eq!((world.dials(0), world.dials(1)), (1, 4));
    world.end([client, hub]);
}

/// A peer connects to every endpoint, each a face of its own: a put of either listener reaches the
/// peer's subscriber once. It gossips to nobody, so the listeners dial no one. Turned red by a peer
/// that stops at the first endpoint it reached.
#[test]
fn a_peer_connects_to_every_endpoint() {
    let world = World::new();
    let (one, other) = (listener(&world, 0), listener(&world, 1));
    let peer = world.opened(
        &dialler(
            "peer",
            &[at(0), at(1)],
            &[("scouting/gossip/enabled", "false")],
        ),
        "the peer opens",
    );
    world.turns_to_rest();
    assert_eq!((world.dials(0), world.dials(1)), (1, 1));
    assert_eq!(crosses(&world, &one, &peer), 1, "of the first listener");
    assert_eq!(crosses(&world, &other, &peer), 1, "of the second listener");
    world.end([peer, one, other]);
}

/// An endpoint's `#exit_on_failure=true` tail makes its refusal end a peer's open, over the peer's
/// default; without the tail the peer steps over it and opens. Each makes one attempt
/// (`connect/timeout_ms` 0), so the arm the tail picks is the whole difference. Turned red by an
/// open that reads no tail.
#[test]
fn an_endpoints_exit_on_failure_tail_decides_a_peers_open() {
    let world = World::new();
    let once = |endpoint: String| dialler("peer", &[endpoint], &[("connect/timeout_ms", "0")]);
    let (strict, refused) = world.open(&once(format!("{}#exit_on_failure=true", at(0))));
    assert_eq!(strict, Z_ENETWORK, "the tail makes the refusal the open's");
    let lenient = world.opened(
        &once(at(0)),
        "a peer steps over an endpoint that refuses it",
    );
    world.end([refused, lenient]);
}

/// A config that names no `mode` is a peer, zenoh's default, whose open comes up with its one
/// endpoint refusing it; the same config as a client's fails (the CONTROL). Turned red by an open
/// that reads an unnamed mode as a client.
#[test]
fn a_config_that_names_no_mode_opens_as_a_peer() {
    let world = World::new();
    let mut unnamed = dialler("client", &[at(0)], &[]);
    let (code, refused) = world.open(&unnamed);
    assert_eq!(code, Z_ENETWORK, "CONTROL");
    unnamed.remove(0);
    let peer = world.opened(&unnamed, "an unnamed mode is zenoh's peer");
    world.end([refused, peer]);
}

/// A peer opens though its endpoint refuses it, and connects behind its open once a listener is
/// there. Turned red by a peer that fails its open on the refusal, or never dials again.
#[cfg(all(feature = "time-base", feature = "listen-in-background"))]
#[test]
fn a_peer_opens_at_once_and_connects_behind_its_open() {
    let world = World::new();
    let peer = world.opened(
        &dialler("peer", &[at(0)], &[]),
        "a peer whose endpoint refuses it opens",
    );
    world.turns_to_rest();
    assert_eq!(world.streams(), (0, 0), "CONTROL: nobody listens yet");
    let hub = listener(&world, 0);
    world.turns_until("the peer's link is up", || world.streams().1 == 1);
    world.turns_to_rest();
    assert_eq!(crosses(&world, &hub, &peer), 1);
    world.end([peer, hub]);
}

/// A session whose link is lost dials it again, as zenoh dials a closed session's endpoints again:
/// the listener goes, another binds its place, and a subscriber declared before the loss is handed
/// what the new one puts. Turned red by a session that stays without its link, or one that does not
/// declare its subscriber again on the new one.
#[cfg(feature = "time-base")]
#[test]
fn a_session_that_lost_its_link_dials_it_again() {
    let world = World::new();
    let first = listener(&world, 0);
    let client = world.opened(&dialler("client", &[at(0)], &[]), "the client opens");
    let heard: &'static Heard = Box::leak(Box::default());
    let subscriber = subscriber_of(&client, KEY, heard);
    world.turns_to_rest();
    Sender::new(&first, Via::SessionPut, KEY).put(1);
    world.turns_to_rest();
    assert_eq!(heard.samples.load(SeqCst), 1, "over the first link");
    world.let_go([first]);
    world.turns_to_rest();
    assert_eq!(world.streams(), (1, 0), "CONTROL: the link is lost");
    let second = listener(&world, 0);
    world.turns_until("the client dials again", || world.streams().1 == 1);
    world.turns_to_rest();
    Sender::new(&second, Via::SessionPut, KEY).put(1);
    world.turns_to_rest();
    assert_eq!(heard.samples.load(SeqCst), 2, "over the link dialled again");
    undeclare_subscriber(subscriber);
    world.end([client, second]);
}

/// A peer told to dial a multicast group fails its open, as zenoh's peer does whatever else it is
/// told to dial (`zenoh/src/net/runtime/orchestrator.rs` @
/// `bail!("Forbidden multicast endpoint in connect list!")`). The CONTROL is the peer without the
/// group, which opens though its endpoint refuses it. Turned red by an open that drops the group.
#[cfg(feature = "listen-in-background")]
#[test]
fn a_peer_told_to_dial_a_group_fails_its_open() {
    let world = World::new();
    let alone = world.opened(&dialler("peer", &[at(0)], &[]), "CONTROL: no group");
    let (code, refused) = world.open(&dialler("peer", &[GROUP.to_owned(), at(0)], &[]));
    assert_eq!(code, Z_ENETWORK);
    world.end([alone, refused]);
}

/// A peer whose connect tries each endpoint once and goes on opens without the group it is told to
/// dial, as zenoh's peer does (`io/zenoh-transport/src/unicast/manager.rs` @
/// `"Can not open a unicast transport with a multicast endpoint: {}."`); told to fail on an
/// endpoint it does not reach, it fails its open. Turned red by a group dropped, or refused,
/// whatever the arm.
#[test]
fn a_peer_that_tries_its_group_once_opens_without_it() {
    let world = World::new();
    let once = |exit| {
        dialler(
            "peer",
            &[GROUP.to_owned()],
            &[
                ("connect/timeout_ms", "0"),
                ("connect/exit_on_failure", exit),
            ],
        )
    };
    let without = world.opened(&once("false"), "a peer that goes on without its group");
    let (code, refused) = world.open(&once("true"));
    assert_eq!(code, Z_ENETWORK);
    world.end([without, refused]);
}

/// A client tries a group as a link it never establishes: with nothing else to dial it fails its
/// open, and with an endpoint that answers it opens on that one. Turned red by a client refused its
/// group as a peer is.
#[test]
fn a_client_dials_past_a_group() {
    let world = World::new();
    let (code, refused) = world.open(&dialler("client", &[GROUP.to_owned()], &[]));
    assert_eq!(code, Z_ENETWORK);
    let hub = listener(&world, 0);
    let client = world.opened(
        &dialler("client", &[GROUP.to_owned(), at(0)], &[]),
        "a client its second endpoint answers",
    );
    world.turns_to_rest();
    assert_eq!(world.streams(), (1, 1));
    world.end([refused, client, hub]);
}
