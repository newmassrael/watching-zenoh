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
// Modified by newmassrael in 2026 for watching-zenoh. Derived from zenoh-ext 1.10.2, file
// tests/liveliness.rs (https://github.com/eclipse-zenoh/zenoh, tag 1.10.2). The steps of upstream's
// four tests and what they assert, as one for each topology that a querying and a fetching
// subscriber take together. The sessions are those of a simulated world, so where upstream sleeps a
// second the world is turned to its rest; each test's keys name it. Upstream's own file runs over
// this crate too (Layer Z8).

//! A querying and a fetching subscriber of tokens: each is told the token that was there before it,
//! once, then the one that comes after and the one that goes, between two peers and through a router.

#![allow(deprecated)]

use wz_host_test_support::seeds::each_seed;
use zenoh::{sample::SampleKind, test_support::World, Session, Wait};
use zenoh_ext::SubscriberBuilderExt;

use super::handed;

/// The steps of upstream's tests: `holder` declares a token on `{under}/1`, `asker` subscribes to
/// `{under}/*` in both ways, `later` declares one on `{under}/2` and the first is undeclared.
fn tokens_come_and_go(world: &World, asker: &Session, [holder, later]: [&Session; 2], under: &str) {
    let [first, second, all] = ["1", "2", "*"].map(|last| format!("{under}/{last}"));
    let token = holder
        .liveliness()
        .declare_token(&first)
        .wait()
        .expect("the first token is declared");
    world.turns_to_rest();
    let querying = asker
        .liveliness()
        .declare_subscriber(&all)
        .querying()
        .wait()
        .expect("a querying subscriber is declared");
    let fetching = asker
        .liveliness()
        .declare_subscriber(&all)
        .fetching(|hand| asker.liveliness().get(&all).callback(hand).wait())
        .wait()
        .expect("a fetching subscriber is declared");
    let told = |what: &str, kind: SampleKind, key: &str| {
        for (samples, way) in [(&querying, "querying"), (&fetching, "fetching")] {
            let told: Vec<_> = handed(world, samples)
                .iter()
                .map(|sample| (sample.kind(), sample.key_expr().to_string()))
                .collect();
            assert_eq!(told, [(kind, key.to_owned())], "{way}: {what}");
        }
    };
    told("the token that was there", SampleKind::Put, &first);
    let _later = later
        .liveliness()
        .declare_token(&second)
        .wait()
        .expect("the second token is declared");
    told("the token that came", SampleKind::Put, &second);
    token.undeclare().wait().expect("the token is undeclared");
    told("the token that went", SampleKind::Delete, &first);
}

/// Between two peers, the tokens the other's. Turned red by a subscriber that is not asked for the
/// history, or one that is handed a token twice.
#[test]
fn tokens_of_a_peer_are_told_to_a_subscriber_that_came_late() {
    each_seed(|seed| {
        let world = World::seeded(seed);
        let [asker, holder] = world.two_peers(["", ""]);
        tokens_come_and_go(
            &world,
            &asker,
            [&holder, &holder],
            "test/liveliness/late-subscriber/clique",
        );
    });
}

/// Between three clients of a router, each token another client's.
#[test]
fn tokens_of_a_routers_clients_are_told_to_a_client_that_came_late() {
    each_seed(|seed| {
        let world = World::seeded(seed);
        let at = World::locator(0);
        let _router = world.opened(
            &format!(r#"{{ mode: "router", listen: {{ endpoints: ["{at}"] }} }}"#),
            "the router opens",
        );
        let [asker, holder, later] = std::array::from_fn(|_| {
            world.opened(
                &format!(r#"{{ mode: "client", connect: {{ endpoints: ["{at}"] }} }}"#),
                "a client of the router opens",
            )
        });
        world.turns_to_rest();
        tokens_come_and_go(
            &world,
            &asker,
            [&holder, &later],
            "test/liveliness/late-subscriber/brokered",
        );
    });
}
