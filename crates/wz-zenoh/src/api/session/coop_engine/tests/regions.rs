//
// Copyright (c) 2026 ZettaScale Technology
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
// tests/regions/gossip.rs (https://github.com/eclipse-zenoh/zenoh, tag 1.10.2). This is a partial
// derivative and a modified one: what is here are this crate's own tests of the gossip of a node whose regions are named
// on the cooperative engine, over the cases of upstream's file.

//! Nodes a gateway places by their region's name, on the cooperative engine: each learns the others
//! of its own region from the gateway's gossip and dials them, and none of another region. The nodes
//! meet in the simulated world (`crate::api::sim_world`).

use std::sync::Arc;

use zenoh_core::Wait;

use super::heard;
use super::queries::{answering, answers};
use crate::api::sim_world::{Node, World};

/// The zids of the nodes `session` holds a transport to, in order.
fn reached_by(session: &crate::Session) -> Vec<String> {
    let mut zids: Vec<String> = session
        .info()
        .transports()
        .wait()
        .map(|transport| transport.zid().to_string())
        .collect();
    zids.sort();
    zids
}

/// The zids of `sessions`, in order.
fn zids_of<const N: usize>(sessions: [&crate::Session; N]) -> Vec<String> {
    let mut zids = sessions.map(|session| session.zid().to_string()).to_vec();
    zids.sort();
    zids
}

/// The peers of two regions under one router and of one under another each hold a transport to
/// their router and to the peer of their region, and to no other node. Turned red by a peer that
/// does not announce the region its document names, or a gossip that names a node to a region it is
/// not of.
#[test]
fn the_peers_of_a_region_reach_each_other_and_none_of_another() {
    let south = |names: &[&str]| {
        let regions: Vec<String> = names
            .iter()
            .map(|name| format!(r#"{{ filters: [{{ region_names: ["{name}"] }}] }}"#))
            .collect();
        format!(
            r#"mode: "router", gateway: {{ south: [{}] }}"#,
            regions.join(",")
        )
    };
    let peer = |region: &str| format!(r#"mode: "peer", region_name: "{region}""#);
    let world = World::new();
    // Each node listens on a locator of its own, the `n`th of the world.
    let opened = |named: &str, node: &str, n: u16, dials: Option<u16>| -> Node {
        let dials = dials.map(|n| format!("{:?}", World::locator(n)));
        world.opened(
            &format!(
                r#"{{ listen: {{ endpoints: [{:?}] }}, connect: {{ endpoints: [{}] }}, {node} }}"#,
                World::locator(n),
                dials.unwrap_or_default()
            ),
            named,
        )
    };
    let one = opened("the first router", &south(&["region1", "region2"]), 0, None);
    let two = opened("the second router", &south(&["region3"]), 1, Some(0));
    let peers = [
        ("region1", 0, 2),
        ("region1", 0, 3),
        ("region2", 0, 4),
        ("region2", 0, 5),
        ("region3", 1, 6),
        ("region3", 1, 7),
    ]
    .map(|(region, router, n)| opened(region, &peer(region), n, Some(router)));
    world.turns_to_rest();
    let [a, b, c, d, e, f] = &peers;
    for (peer, reaches) in [
        (a, zids_of([&one, b])),
        (b, zids_of([&one, a])),
        (c, zids_of([&one, d])),
        (d, zids_of([&one, c])),
        (e, zids_of([&two, f])),
        (f, zids_of([&two, e])),
    ] {
        assert_eq!(reached_by(peer), reaches);
    }
}

/// A client that keeps a south apart hands on a publication of the router it dials to the peer that
/// dials it from that south, whose subscriber the peer told it unasked: a gateway asks the nodes
/// south of it for nothing. The peer listens nowhere, so it is the session alone and no node. The
/// CONTROL is the gateway's two links, without which no publication crosses it. Turned red by a peer that tells every client only what it asked for
/// (`SessionLinkActions::holds_client_south` reading the role alone).
#[test]
fn a_peer_south_of_a_client_gateway_tells_it_its_subscriber_unasked() {
    let world = World::new();
    let [router, _gateway, peer] = behind_a_client(&world);
    let (told, data) = heard();
    let _subscriber = peer
        .declare_subscriber("gateway/data")
        .callback(told)
        .wait()
        .expect("the subscriber stands");
    world.turns_to_rest();
    router
        .put("gateway/data", "north")
        .wait()
        .expect("the put is taken");
    world.turns_to_rest();
    assert_eq!(
        data.try_iter().collect::<Vec<_>>(),
        ["gateway/data Put north"]
    );
}

/// A get of a peer south of a client that keeps a south apart is asked of that client and answered by
/// a queryable north of it, though the client told the peer of none: it tells what its north holds
/// only where a querier asks for it, so its silence says nothing. The CONTROL is that get before the
/// queryable stands, which ends with no reply. Turned red by a client read as one that told all it
/// holds whichever end stands south (`told_whole`).
#[test]
fn a_get_south_of_a_client_gateway_is_answered_from_north_of_it() {
    let world = World::new();
    let [router, _gateway, peer] = behind_a_client(&world);
    let nobody: [&str; 0] = [];
    assert_eq!(answers(&world, &peer, "gateway/data"), nobody, "CONTROL");
    let _queryable = answering(&router, "gateway/data", "north");
    world.turns_to_rest();
    assert_eq!(answers(&world, &peer, "gateway/data"), ["north"]);
}

/// A router, a client that dials it and keeps a south apart, and a peer that dials the client from
/// that south: the world rests, and the client holds the two others.
fn behind_a_client(world: &Arc<World>) -> [Node; 3] {
    let at = |n: u16| format!("{:?}", World::locator(n));
    let router = world.opened(
        &format!(
            r#"{{ mode: "router", listen: {{ endpoints: [{}] }} }}"#,
            at(0)
        ),
        "the router",
    );
    let gateway = world.opened(
        &format!(
            r#"{{ mode: "client", listen: {{ endpoints: [{}] }}, connect: {{ endpoints: [{}] }},
                 gateway: {{ south: [{{ filters: [{{ modes: ["peer"] }}] }}] }} }}"#,
            at(1),
            at(0)
        ),
        "the gateway",
    );
    let peer = world.opened(
        &format!(
            r#"{{ mode: "peer", listen: {{ endpoints: [] }}, connect: {{ endpoints: [{}] }} }}"#,
            at(1)
        ),
        "the peer",
    );
    world.turns_to_rest();
    assert_eq!(
        reached_by(&gateway),
        zids_of([&router, &peer]),
        "CONTROL: the gateway holds the router north and the peer south"
    );
    [router, gateway, peer]
}

/// A put a peer makes as its transport to a gateway opens crosses to the north once, though two
/// gateways hold the peer: what each knows of the peer's links decides which of them carries it, so
/// the peer tells each of its links before a put can reach either
/// (`zenoh/src/net/protocol/gossip.rs` @ `// Send updated self linkstate on all existing links except new one`).
/// The CONTROL is the put made once the world rests, which one gateway carries. Turned red by a
/// peer that sends its links after the transport's opening is told.
#[test]
fn a_put_made_as_a_gateways_transport_opens_crosses_once() {
    let world = World::new();
    let opened = |named: &str, mode: &str, listens: Option<u16>, dials: &[u16]| -> Node {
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
    };
    let north = opened("the router north", "router", Some(0), &[]);
    let one = opened("the first gateway", "router", Some(1), &[0]);
    let two = opened("the second gateway", "router", Some(2), &[0, 1]);
    let (told, data) = heard();
    let _subscriber = north
        .declare_subscriber("regions/data")
        .callback(told)
        .wait()
        .expect("the subscriber stands");
    world.turns_to_rest();

    let peer = opened("the peer", "peer", None, &[1, 2]);
    let putting = crate::Session::clone(&peer);
    let listener = peer
        .info()
        .transport_events_listener()
        .callback(move |event| {
            let to = event.transport().zid().to_string();
            putting
                .put("regions/data", to)
                .wait()
                .expect("the put is taken");
        })
        .wait()
        .expect("the listener stands");
    world.turns_to_rest();
    listener
        .undeclare()
        .wait()
        .expect("the listener is let go of");
    assert_eq!(
        reached_by(&peer),
        zids_of([&one, &two]),
        "CONTROL: the peer holds both gateways"
    );
    let mut crossed: Vec<String> = data.try_iter().collect();
    crossed.sort();
    let once: Vec<String> = zids_of([&one, &two])
        .iter()
        .map(|zid| format!("regions/data Put {zid}"))
        .collect();
    assert_eq!(crossed, once, "each put crosses once");

    peer.put("regions/data", "at rest")
        .wait()
        .expect("the put is taken");
    world.turns_to_rest();
    assert_eq!(
        data.try_iter().collect::<Vec<_>>(),
        ["regions/data Put at rest"],
        "CONTROL"
    );
}
