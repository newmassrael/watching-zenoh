//
// Copyright (c) 2023 ZettaScale Technology
//
// This program and the accompanying materials are made available under the
// terms of the Eclipse Public License 2.0 which is available at
// http://www.eclipse.org/legal/epl-2.0, or the Apache License, Version 2.0
// which is available at https://www.apache.org/licenses/LICENSE-2.0.
//
// SPDX-License-Identifier: EPL-2.0 OR Apache-2.0
//
// Contributors:
//   ZettaScale Zenoh Team, <zenoh@zettascale.tech>
//
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
// Modified by newmassrael in 2026 for watching-zenoh. Derived from zenoh 1.10.2, file
// src/api/session.rs (https://github.com/eclipse-zenoh/zenoh, tag 1.10.2). This is a partial
// derivative and a modified one: what is here are this crate's own tests of the tokens a session
// knows, on the cooperative engine; upstream has no file of them, and none of them is upstream's.

//! The tokens a session knows without a subscriber that asked for them, on the cooperative engine.
//! The nodes meet in the simulated world (`crate::api::sim_world`).

use std::sync::Arc;

use wz_host_test_support::seeds::each_seed;
use zenoh_core::Wait;

use super::{heard, two_peers::told};
use crate::api::sim_world::{Node, World};

/// A node of `world` in `mode`, which listens at the first locator and dials the others.
fn opened(
    world: &Arc<World>,
    named: &str,
    mode: &str,
    listens: Option<u16>,
    dials: &[u16],
) -> Node {
    let locators = |ns: &[u16]| {
        ns.iter()
            .map(|&n| format!("{:?}", World::locator(n)))
            .collect::<Vec<_>>()
            .join(",")
    };
    world.opened(
        &format!(
            r#"{{ mode: "{mode}", listen: {{ endpoints: [{}] }}, connect: {{ endpoints: [{}] }} }}"#,
            locators(listens.as_slice()),
            locators(dials)
        ),
        named,
    )
}

/// A peer that comes to two peers which each hold a token of one key, dialling one and told by the
/// router of the other, hears the key's end only once neither holds it: a subscriber without
/// history is told nothing of the tokens it finds, and still counts them. Turned red by a peer
/// that tells its subscriber the end of one face's token while another face holds the key.
#[test]
fn a_token_two_faces_know_ends_with_the_last_of_them() {
    let world = World::new();
    let opened =
        |named: &str, mode, listens, dials: &[u16]| opened(&world, named, mode, listens, dials);
    let _router = opened("the router", "router", Some(0), &[]);
    let near = opened("the near peer", "peer", Some(1), &[0]);
    let near = near
        .liveliness()
        .declare_token("two/faces")
        .wait()
        .map(|token| (token, near))
        .expect("the near token stands");
    world.turns_to_rest();
    let far = opened("the far peer", "peer", Some(2), &[0]);
    let far_token = far
        .liveliness()
        .declare_token("two/faces")
        .wait()
        .expect("the far token stands");
    world.turns_to_rest();
    let hearer = opened("the hearer", "peer", None, &[0, 1]);
    world.turns_to_rest();
    let (told, tokens) = heard();
    let _subscriber = hearer
        .liveliness()
        .declare_subscriber("two/faces")
        .callback(told)
        .wait()
        .expect("the liveliness subscriber stands");
    world.turns_to_rest();
    assert_eq!(tokens.try_iter().count(), 0, "no history was asked for");

    let (near_token, _near) = near;
    near_token
        .undeclare()
        .wait()
        .expect("the near token is undeclared");
    world.turns_to_rest();
    assert_eq!(
        tokens.try_iter().collect::<Vec<_>>(),
        Vec::<String>::new(),
        "the far token stands still"
    );

    far_token
        .undeclare()
        .wait()
        .expect("the far token is undeclared");
    world.turns_to_rest();
    assert_eq!(tokens.try_iter().collect::<Vec<_>>(), ["two/faces Delete "]);
}

/// A node of a role hears a key it holds itself and a peer of its holds as one: its history tells
/// it once, neither end is told while the other holds it, and the last is told, whichever goes
/// last. A router's own token and its client's are held in two places, a peer's in one. Turned red
/// by a history that tells each token, by `EngineState::key_holders` not reading the session's own
/// tokens, by `Session::hand_own_token` not asking the router, or by the router's tokens handed
/// past the session's own.
#[test]
fn a_key_the_node_and_its_neighbour_hold_is_told_once_and_ends_with_the_last() {
    for (mode, own_first) in [
        ("peer", true),
        ("peer", false),
        ("router", true),
        ("router", false),
    ] {
        let case = format!("{mode}, own token first to go: {own_first}");
        let world = World::new();
        let node = opened(&world, "the node", mode, Some(0), &[]);
        let beside = opened(&world, "the neighbour", "client", None, &[0]);
        let alive = |of: &Node| {
            let token = of.liveliness().declare_token("one/key").wait();
            world.turns_to_rest();
            token.expect("the token stands")
        };
        let own = alive(&node);
        let theirs = alive(&beside);
        let (told, tokens) = heard();
        let _subscriber = node
            .liveliness()
            .declare_subscriber("one/key")
            .history(true)
            .callback(told)
            .wait()
            .expect("the liveliness subscriber stands");
        world.turns_to_rest();
        let since = || tokens.try_iter().collect::<Vec<_>>();
        assert_eq!(since(), ["one/key Put "], "{case}: the history");

        let (first, last) = if own_first {
            (own, theirs)
        } else {
            (theirs, own)
        };
        first.undeclare().wait().expect("the first token goes");
        world.turns_to_rest();
        assert_eq!(since(), Vec::<String>::new(), "{case}: one holds it still");
        let again = alive(if own_first { &node } else { &beside });
        assert_eq!(since(), Vec::<String>::new(), "{case}: a second holder");
        again.undeclare().wait().expect("the token goes again");
        world.turns_to_rest();
        assert_eq!(since(), Vec::<String>::new(), "{case}: one still");
        last.undeclare().wait().expect("the last token goes");
        world.turns_to_rest();
        assert_eq!(since(), ["one/key Delete "], "{case}: none holds it");
    }
}

/// Two clients of one peer hold a token on one key each: the end of the first is no news and the
/// end of the second is the key's, as upstream's suite asks of two holders
/// (`zenoh/tests/liveliness.rs` @ `async fn test_liveliness_regression_2(`). Two sessions opened
/// alike number their first token alike, so the two reach the peer under one id, each over its own
/// face. CONTROL: a second client whose first token is of another key, whose token on the key comes
/// under another id. Turned red by a node that pairs a retraction with the token it was told by the
/// token's id alone.
#[test]
fn a_key_two_clients_hold_goes_with_the_last_of_them() {
    for alike in [true, false] {
        each_seed(|seed| {
            let world = World::seeded(seed);
            let watcher = opened(&world, "the watcher", "peer", Some(0), &[]);
            let (told, tokens) = heard();
            let _subscriber = watcher
                .liveliness()
                .declare_subscriber("two/holders")
                .callback(told)
                .wait()
                .expect("the liveliness subscriber stands");
            let since = || {
                world.turns_to_rest();
                tokens.try_iter().collect::<Vec<_>>()
            };
            let first = opened(&world, "the first client", "client", None, &[0]);
            let first_token = first.liveliness().declare_token("two/holders").wait();
            let first_token = first_token.expect("the first token stands");
            assert_eq!(since(), ["two/holders Put "], "alike: {alike}");

            let second = opened(&world, "the second client", "client", None, &[0]);
            let _elsewhere = (!alike).then(|| {
                let token = second.liveliness().declare_token("two/elsewhere").wait();
                token.expect("a token of another key stands")
            });
            let second_token = second.liveliness().declare_token("two/holders").wait();
            let second_token = second_token.expect("the second token stands");
            let none = Vec::<String>::new();
            assert_eq!(since(), none, "alike: {alike}: a second holder");

            first_token.undeclare().wait().expect("the first goes");
            assert_eq!(since(), none, "alike: {alike}: the second holds it");

            second_token.undeclare().wait().expect("the second goes");
            assert_eq!(since(), ["two/holders Delete "], "alike: {alike}");
        });
    }
}

/// Two history subscribers of one client, on the key of a token another client of the same router
/// holds: the second is declared once the first was told the token, and each is told its `Put` once
/// and its `Delete`, as upstream's suite asks of a client (`zenoh/tests/liveliness.rs` @
/// `async fn test_liveliness_subscriber_double_client_history_before`). Turned red by a second
/// subscriber of a client that is replayed the token but not told it went, or by a replay handed to
/// the first as well.
#[test]
fn a_late_history_subscriber_of_a_client_hears_the_token_go() {
    each_seed(|seed| {
        let world = World::seeded(seed);
        let _router = opened(&world, "the router", "router", Some(0), &[]);
        let holder = opened(&world, "the holder", "client", None, &[0]);
        let token = holder.liveliness().declare_token("late/history").wait();
        let token = token.expect("the token stands");
        world.turns_to_rest();
        let listener = opened(&world, "the listener", "client", None, &[0]);
        let with_history = || {
            let (told, tokens) = heard();
            let subscriber = listener
                .liveliness()
                .declare_subscriber("late/history")
                .history(true)
                .callback(told)
                .wait()
                .expect("the liveliness subscriber stands");
            world.turns_to_rest();
            (subscriber, tokens)
        };
        let (_first, of_the_first) = with_history();
        assert_eq!(told(&of_the_first), ["late/history Put "]);
        let (_second, of_the_second) = with_history();
        assert_eq!(told(&of_the_second), ["late/history Put "]);
        assert_eq!(told(&of_the_first), Vec::<String>::new());

        token.undeclare().wait().expect("the token goes");
        world.turns_to_rest();
        for tokens in [&of_the_first, &of_the_second] {
            assert_eq!(told(tokens), ["late/history Delete "]);
        }
    });
}
