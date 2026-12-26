// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a peer's open waits for once a link of it is up (`start_window`): the declarations of
//! the peers it reached and the nodes its gossip names. A subscriber without history declared as the
//! start conditions are met is told no token that stood before the session. The sessions are the
//! engine against itself in the simulated world (`tests::sim`), under each seed of its list, so the
//! moment the conditions are met is a turn of the world and not of the wall clock.

use std::net::{IpAddr, Ipv4Addr};
use std::sync::{Arc, Mutex};

use wz_capi_port::{ListenerAsk, LivelinessSink, WireKey};
use wz_router_core::gossip::GossipPolicy;
use wz_session_core::declare::liveliness_sample::LivelinessSample;
use wz_session_core::WhatAmI;

use super::sim::{each_seed, HandedSession, IpEngine, Sim, STAND_IN_AT};
use super::{client_config, config_zid, CatchAll, Command};
use crate::start_window::StartWindow;
use crate::{CoopConfig, GossipAsk, InitialFinal};

/// The config of the node `id` of `role` as a document opens it: a peer ends what it sends a new
/// peer with the initial interest's Final, and its dials wait for no node its gossip names.
fn node(role: WhatAmI, id: u8, dial: Option<&str>) -> super::Stated {
    client_config()
        .with(|config| CoopConfig {
            whatami: role,
            zid: config_zid(id),
            initial_final: InitialFinal::EVERY_PEER_LINK,
            gossip: Some(GossipAsk {
                policy: GossipPolicy::shipped(role),
                start_window_ms: 0,
            }),
            ..config
        })
        .dial(dial.map(|at| vec![at.to_owned()]).unwrap_or_default())
}

/// The node `id` of `role` on the host `10.0.0.{last}`, listening there and dialling `dial`,
/// holding a token on `key`: handed to the world, with the endpoint it is bound to.
fn holding(
    sim: &Sim,
    role: WhatAmI,
    (last, id): (u8, u8),
    dial: Option<&str>,
    key: &str,
) -> (HandedSession, String) {
    let at = IpAddr::V4(Ipv4Addr::new(10, 0, 0, last));
    let engine = sim.open_ip_on(at, node(role, id, dial).listen(vec![format!("tcp/{at}:0")]));
    let endpoint = super::listened(&engine).pop().expect("one port is bound");
    alive(&engine, key);
    (sim.hand(engine), endpoint)
}

/// A token of `session` on `key`.
fn alive(session: &IpEngine, key: &str) {
    session
        .declare_entity_on_wire(key, WireKey::literal(), None, ListenerAsk::token(()))
        .expect("the token stands");
}

/// The turn a test declares its subscriber at.
#[derive(Clone, Copy)]
enum At {
    /// The first link of the session came up.
    FirstFace,
    /// The start conditions of its open are met.
    Started,
}

/// What a subscriber without history of the session `asked` opens is told, declared `at`, a hub of `hub_role` dialled and a peer the hub names
/// to it each holding a token before: of the two, once the world rests, and of a token the peer
/// declares after.
fn told_once_started(
    seed: u64,
    hub_role: WhatAmI,
    at: At,
    asked: impl Fn(super::Stated) -> super::Stated,
) -> (Vec<String>, Vec<String>) {
    let sim = Sim::new(seed);
    let (hub, hub_at) = holding(&sim, hub_role, (2, 0xa1), None, "held/hub");
    let (far, _) = holding(&sim, WhatAmI::Peer, (3, 0xb2), Some(&hub_at), "held/far");
    sim.turns_until("the hub to hold the far peer", || hub.faces_up() == 1);
    sim.turns_to_rest();

    let opened = sim.open_ip_on(
        IpAddr::V4(Ipv4Addr::new(10, 0, 0, 4)),
        asked(node(WhatAmI::Peer, 0xc3, Some(&hub_at))),
    );
    let session = sim.hand(opened);
    let conditions = StartWindow::of_a_peer(true);
    sim.turns_until("the turn the subscriber is declared at", || match at {
        At::FirstFace => session.faces_up() > 0,
        At::Started => conditions.started(&*session),
    });
    let told = Arc::new(Mutex::new(Vec::new()));
    let into = Arc::clone(&told);
    session
        .declare_entity_on_wire(
            "held/*",
            WireKey::literal(),
            None,
            ListenerAsk::liveliness_subscriber(
                false,
                LivelinessSink::shared(move |change: LivelinessSample<'_>| {
                    into.lock().unwrap().push(change.keyexpr.to_owned());
                }),
            ),
        )
        .expect("the subscriber stands");
    sim.turns_to_rest();
    let before = std::mem::take(&mut *told.lock().unwrap());
    alive(&far, "held/late");
    sim.turns_to_rest();
    let after = std::mem::take(&mut *told.lock().unwrap());
    (before, after)
}

/// The start conditions are met once the peer dialled ended its initial declarations and the node
/// it names was dialled and ended its own, so the subscriber is told neither token; a hub that is
/// a router ends none, and its list is waited for, which names the far peer. CONTROLS: the token
/// that comes after is told, and a subscriber declared as the first link comes up is told the far
/// peer's, so the wait is what keeps it out. Turned red by conditions met as the first link comes up, or by
/// `AddedFaces::connectors_told` leaving out the declarations' end, the list or the nodes named.
#[test]
fn the_start_conditions_are_met_once_each_node_reached_told_what_it_holds() {
    each_seed(|seed| {
        let (before, after) = told_once_started(seed, WhatAmI::Peer, At::Started, |config| config);
        assert_eq!(before, Vec::<String>::new(), "seed {seed:#x}, a peer hub");
        assert_eq!(after, ["held/late"], "seed {seed:#x}: CONTROL");

        let (before, _) = told_once_started(seed, WhatAmI::Peer, At::FirstFace, |config| config);
        assert!(
            before.contains(&"held/far".to_owned()),
            "seed {seed:#x}: CONTROL, at the first link: {before:?}"
        );

        let (before, after) =
            told_once_started(seed, WhatAmI::Router, At::Started, |config| config);
        assert!(
            !before.contains(&"held/far".to_owned()),
            "seed {seed:#x}, a router hub: {before:?}"
        );
        assert_eq!(after, ["held/late"], "seed {seed:#x}: CONTROL");
    });
}

/// A peer that never ends its initial declarations holds the conditions where the document's open
/// waits for them (`open/return_conditions/declares`) and not where it does not, its gossip having
/// come. CONTROL: one that ends them holds neither. Turned red by conditions that read no
/// `declares`, or that take a peer's gossip for its declarations' end.
#[test]
fn a_peer_that_never_ends_its_declarations_holds_the_conditions_that_wait_for_them() {
    each_seed(|seed| {
        for (ends, met) in [
            (InitialFinal::NO_LINK, [false, true]),
            (InitialFinal::EVERY_PEER_LINK, [true, true]),
        ] {
            let sim = Sim::new(seed);
            let at = IpAddr::V4(Ipv4Addr::new(10, 0, 0, 2));
            let hub = sim.open_ip_on(
                at,
                node(WhatAmI::Peer, 0xa1, None)
                    .with(|config| CoopConfig {
                        initial_final: ends,
                        ..config
                    })
                    .listen(vec![format!("tcp/{at}:0")]),
            );
            let hub_at = super::listened(&hub).pop().expect("one port is bound");
            let _hub = sim.hand(hub);
            let session = sim.hand(sim.open_ip_on(
                IpAddr::V4(Ipv4Addr::new(10, 0, 0, 4)),
                node(WhatAmI::Peer, 0xc3, Some(&hub_at)),
            ));
            sim.turns_until("the hub to be reached", || session.faces_up() == 1);
            sim.turns_to_rest();
            assert_eq!(
                [true, false].map(|declares| StartWindow::of_a_peer(declares).started(&*session)),
                met,
                "seed {seed:#x}, {ends:?}: waiting for the declarations, and not"
            );
        }
    });
}

/// A session whose router reads its faces asks the router what each peer told
/// (`Session::routed_connectors_told`): its own tables hold nothing of theirs. Turned red by
/// conditions read off the session's tables, which are met never, or by ones that ask nobody.
#[cfg(feature = "router")]
#[test]
fn the_start_conditions_of_a_node_are_read_off_its_router() {
    each_seed(|seed| {
        let (before, after) = told_once_started(seed, WhatAmI::Peer, At::Started, routed);
        assert_eq!(before, Vec::<String>::new(), "seed {seed:#x}");
        assert_eq!(after, ["held/late"], "seed {seed:#x}: CONTROL");
    });
}

/// `config` of a session whose router reads its faces.
#[cfg(feature = "router")]
fn routed(config: super::Stated) -> super::Stated {
    config.with(|config| CoopConfig {
        node: Some(crate::NodeAsk {
            south: wz_session_core::region_partition::SouthPartition::Auto,
            timestamping: wz_node_time::node_clock::TimestampingEnabled::default(),
            runtime_limits: wz_session_core::limits::RuntimeLimits::BUILD,
            drop_future_timestamp: false,
            interest_timeout: None,
            link_weights: Default::default(),
        }),
        ..config
    })
}

/// What a test asks of the session it opens, beside what every node here states.
type Asked = fn(super::Stated) -> super::Stated;

/// The sessions whose start conditions are read: off the session's own tables, and off its
/// router's.
fn sessions() -> Vec<(&'static str, Asked)> {
    vec![
        ("of its own tables", |config| config),
        #[cfg(feature = "router")]
        ("of its router", routed),
    ]
}

/// Whether the start conditions of a peer that dialled a stand-in of `role` are met, waiting for
/// its declarations and not: once the link came up and the world rests, and once the stand-in
/// told `telling` and it rests again.
fn met_before_and_after(
    seed: u64,
    role: WhatAmI,
    asked: Asked,
    telling: Command,
) -> [[bool; 2]; 2] {
    let sim = Sim::new(seed);
    let far = sim.tcp_stand_in_announcing(STAND_IN_AT, 0xd4, role, CatchAll::None);
    let session = sim.hand(sim.open_ip_on(
        IpAddr::V4(Ipv4Addr::new(10, 0, 0, 4)),
        asked(node(
            WhatAmI::Peer,
            0xc3,
            Some(&format!("tcp/{STAND_IN_AT}")),
        )),
    ));
    let met = || [true, false].map(|declares| StartWindow::of_a_peer(declares).started(&*session));
    sim.turns_until("the stand-in to be reached", || session.faces_up() == 1);
    sim.turns_to_rest();
    let before = met();
    far.send(telling);
    sim.turns_to_rest();
    [before, met()]
}

/// A router's list meets the conditions by coming, whatever it names: zenoh ends the wait for a
/// node as its list is read (`zenoh/src/net/protocol/gossip.rs` @
/// `if (!self.wait_declares) || src_whatami != WhatAmI::Peer {`), and a zenoh router tells a peer
/// one of no entry. CONTROL: a router that told no list is waited for. Turned red by a list that
/// counts as told by the nodes it numbers.
#[test]
fn a_list_of_no_entry_meets_the_start_conditions() {
    each_seed(|seed| {
        for (whose, asked) in sessions() {
            assert_eq!(
                met_before_and_after(seed, WhatAmI::Router, asked, Command::TellList(&[0])),
                [[false; 2], [true; 2]],
                "seed {seed:#x}, a session {whose}"
            );
        }
    });
}

/// A peer's end of its declarations meets the conditions that do not wait for it too, though it
/// tells no list, as a peer that does not gossip tells none: zenoh ends the wait for a node by it
/// whatever the open waits for (`zenoh/src/net/routing/hat/peer/interests.rs` @
/// `.terminate_peer_connector_zid(ctx.src_face.zid)`). CONTROL: a peer's list meets those alone.
/// Turned red by conditions that wait for a list of a peer that ended its declarations.
#[test]
fn the_end_of_a_peers_declarations_meets_the_conditions_without_a_list() {
    each_seed(|seed| {
        for (whose, asked) in sessions() {
            for (telling, met) in [
                (Command::EndDeclarations, [true, true]),
                (Command::TellList(&[0]), [false, true]),
            ] {
                assert_eq!(
                    met_before_and_after(seed, WhatAmI::Peer, asked, telling),
                    [[false; 2], met],
                    "seed {seed:#x}, a session {whose}"
                );
            }
        }
    });
}
