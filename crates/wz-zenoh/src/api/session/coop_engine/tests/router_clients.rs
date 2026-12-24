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
// derivative and a modified one: what is here are this crate's own tests of a router of the
// cooperative engine between its clients; upstream has no file of them, and none of them is
// upstream's.

//! A router of the cooperative engine and its clients: a put and a get one client makes reach the
//! other through the router, and the router's own entities meet both. The sessions meet in the
//! simulated world (`crate::api::sim_world`), each test under each seed of the run.

use std::sync::Arc;

use wz_host_test_support::seeds::each_seed;
use zenoh_core::Wait;

use super::heard;
use super::queries::{answering, answers};
use super::two_peers::told;
use crate::api::sim_world::{Node, World};

/// A router, and `CLIENTS` clients of it, each stating `stated` beside its endpoint, JSON5 members
/// of a configuration or `""`; the world at rest.
fn router_and_clients<const CLIENTS: usize>(
    world: &Arc<World>,
    stated: &str,
) -> (Node, [Node; CLIENTS]) {
    let at = World::locator(0);
    let router = world.opened(
        &format!(r#"{{ mode: "router", listen: {{ endpoints: ["{at}"] }}, {stated} }}"#),
        "the router opens",
    );
    let clients = std::array::from_fn(|_| {
        world.opened(
            &format!(r#"{{ mode: "client", connect: {{ endpoints: ["{at}"] }}, {stated} }}"#),
            "a client of the router opens",
        )
    });
    world.turns_to_rest();
    (router, clients)
}

/// Each client of a router sees it as a router, and a put and a get of one client reach the
/// subscriber and the queryable of the other through it, once each. Turned red by an open that
/// refuses the role, or one that leaves the session's node unset (`CoopConfig::node`), which
/// forwards nothing between the two clients.
#[test]
fn a_router_routes_a_put_and_a_get_between_two_clients() {
    each_seed(|seed| {
        let world = World::seeded(seed);
        let (router, [asker, other]) = router_and_clients(&world, "");
        for session in [&asker, &other] {
            let routers: Vec<_> = session.info().routers_zid().wait().collect();
            assert_eq!(routers, [router.zid()]);
        }
        let (hears, received) = heard();
        let _subscriber = other
            .declare_subscriber("lab/routed/**")
            .callback(hears)
            .wait()
            .expect("declares");
        let _queryable = answering(&other, "lab/routed/ask", "answer");
        world.turns_to_rest();
        asker.put("lab/routed/a", "through").wait().expect("puts");
        world.turns_to_rest();
        assert_eq!(told(&received), ["lab/routed/a Put through"]);
        assert_eq!(answers(&world, &asker, "lab/routed/ask"), ["answer"]);
    });
}

/// The router's own subscriber hears a client's put, its own queryable answers a client's get, and
/// its own put reaches a client's subscriber. Turned red by a router whose session is not its local
/// face: the router then routes between the clients and the session's own entities meet nobody.
#[test]
fn a_routers_own_entities_meet_its_clients() {
    each_seed(|seed| {
        let world = World::seeded(seed);
        let (router, [client]) = router_and_clients(&world, "");
        let ((hears_up, up), (hears_down, down)) = (heard(), heard());
        let _up = router
            .declare_subscriber("lab/hub/in/**")
            .callback(hears_up)
            .wait()
            .expect("declares");
        let _queryable = answering(&router, "lab/hub/ask", "hub");
        let _down = client
            .declare_subscriber("lab/hub/out/**")
            .callback(hears_down)
            .wait()
            .expect("declares");
        world.turns_to_rest();
        client.put("lab/hub/in/a", "up").wait().expect("puts");
        router.put("lab/hub/out/a", "down").wait().expect("puts");
        world.turns_to_rest();
        assert_eq!(told(&up), ["lab/hub/in/a Put up"]);
        assert_eq!(told(&down), ["lab/hub/out/a Put down"]);
        assert_eq!(answers(&world, &client, "lab/hub/ask"), ["hub"]);
    });
}

/// A router and two clients of it, each handed the member's key ids under `shared`, route a put on
/// the key the dictionary names: the asker names it by its id, the router reads that id by the
/// dictionary its face's link holds and names the key by it again on the other face. Turned red by
/// an open that refuses a node the form or the dictionary, or one that does not hand the router's
/// session the member's key ids. The CONTROL is
/// `a_router_routes_a_put_and_a_get_between_two_clients`, the same world under `declared`.
#[cfg(feature = "shared-key-ids")]
#[test]
fn a_router_routes_a_key_named_by_its_id_between_two_clients() {
    each_seed(|seed| {
        let world = World::seeded(seed);
        let (_router, [asker, other]) = router_and_clients(
            &world,
            r#"zext: { policies: { "key-wire-form": "shared" },
                       "key-ids": { dictionary: [ { id: 40, key: "lab/rig" } ] } }"#,
        );
        let (hears, received) = heard();
        let _subscriber = other
            .declare_subscriber("lab/**")
            .callback(hears)
            .wait()
            .expect("declares");
        world.turns_to_rest();
        asker.put("lab/rig", "by id").wait().expect("puts");
        world.turns_to_rest();
        assert_eq!(told(&received), ["lab/rig Put by id"]);
    });
}
