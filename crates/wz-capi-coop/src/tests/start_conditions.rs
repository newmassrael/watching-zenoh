// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a peer's open waits for once a link of it is up (`start_window`): the declarations of
//! the peers it reached and the nodes its gossip names. A subscriber without history declared as the
//! start conditions are met is told no token that stood before the session. The sessions are the
//! engine against itself in the simulated world (`tests::sim`), under each seed of its list, so the
//! moment the conditions are met is a turn of the world and not of the wall clock.

use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::{Arc, Mutex};

use wz_capi_port::{ListenerAsk, LivelinessSink, WireKey};
use wz_router_core::gossip::GossipPolicy;
use wz_session_core::declare::liveliness_sample::LivelinessSample;
use wz_session_core::policy::SessionPolicy;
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
            initial_final: InitialFinal::EVERY_PEER_LINK,
            gossip: Some(GossipAsk {
                policy: GossipPolicy::shipped(role),
                start_window_ms: 0,
            }),
            ..config
        })
        .asking(|asks| crate::OpenAsks {
            zid: config_zid(id),
            ..asks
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

/// A session that dialled a hub, and the peer the hub names to it, each of the two holding a token
/// from before the session.
struct Reached {
    session: HandedSession,
    far: HandedSession,
    /// Up for as long as the session is judged.
    _hub: HandedSession,
}

/// The session `asked` opens in `sim` under the policies `state` makes of its config's, a hub of
/// `hub_role` dialled, run until `at`.
fn reached(
    sim: &Sim,
    hub_role: WhatAmI,
    at: At,
    asked: impl Fn(super::Stated) -> super::Stated,
    state: impl FnOnce(&mut SessionPolicy),
) -> Reached {
    let (hub, hub_at) = holding(sim, hub_role, (2, 0xa1), None, "held/hub");
    let (far, _) = holding(sim, WhatAmI::Peer, (3, 0xb2), Some(&hub_at), "held/far");
    sim.turns_until("the hub to hold the far peer", || hub.faces_up() == 1);
    sim.turns_to_rest();

    let config = asked(node(WhatAmI::Peer, 0xc3, Some(&hub_at)));
    let mut policy = crate::engine::resolve_policy(&config);
    state(&mut policy);
    let host = IpAddr::V4(Ipv4Addr::new(10, 0, 0, 4));
    let opened = sim
        .open_ip_keyed(host, config, policy, crate::OpenKeyIds::none())
        .expect("the session opens");
    let session = sim.hand(opened);
    let conditions = StartWindow::of_a_peer(true);
    sim.turns_until("the turn the subscriber is declared at", || match at {
        At::FirstFace => session.faces_up() > 0,
        At::Started => conditions.started(&*session),
    });
    Reached {
        session,
        far,
        _hub: hub,
    }
}

/// The keys a subscriber is told of, as it is told them.
type Told = Arc<Mutex<Vec<String>>>;

/// A liveliness subscriber of `session` on every token here, with `history` or without.
fn hearing(session: &IpEngine, history: bool) -> Told {
    let told = Told::default();
    let into = Arc::clone(&told);
    session
        .declare_entity_on_wire(
            "held/*",
            WireKey::literal(),
            None,
            ListenerAsk::liveliness_subscriber(
                history,
                LivelinessSink::shared(move |change: LivelinessSample<'_>| {
                    into.lock().unwrap().push(change.keyexpr.to_owned());
                }),
            ),
        )
        .expect("the subscriber stands");
    told
}

/// What `told` holds since it was last read, the keys in their order.
fn since(told: &Told) -> Vec<String> {
    let mut keys = std::mem::take(&mut *told.lock().unwrap());
    keys.sort_unstable();
    keys
}

/// What a subscriber without history of a session [`reached`] is told, declared `at`: of the two
/// tokens, once the world rests, and of a token the peer declares after.
fn told_once_started(
    seed: u64,
    hub_role: WhatAmI,
    at: At,
    asked: impl Fn(super::Stated) -> super::Stated,
) -> (Vec<String>, Vec<String>) {
    let sim = Sim::new(seed);
    let reached = reached(&sim, hub_role, at, asked, |_| {});
    let told = hearing(&reached.session, false);
    sim.turns_to_rest();
    let before = since(&told);
    alive(&reached.far, "held/late");
    sim.turns_to_rest();
    (before, since(&told))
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

/// The node an endpoint names is reached by whichever of the two nodes' links is kept. The hub
/// dials the session as the session dials the hub, and its link is the kept one, so the session's
/// own face stands by: the conditions are met then too, once the hub ended its declarations, whose
/// token the subscriber is not told. CONTROL: a later one is told. Turned red by an endpoint told
/// as reached by the session's own link alone (`Session::endpoint_up`), at which the turns run out,
/// or by a hub whose declarations are not waited for as the link is its own
/// (`AddedFaces::connectors_up`).
#[test]
fn a_node_whose_own_link_is_kept_meets_the_start_conditions_as_one_dialled() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let [hub_host, host] = [2, 4].map(|last| IpAddr::V4(Ipv4Addr::new(10, 0, 0, last)));
        let port = format!("tcp/{}", SocketAddr::new(host, 7447));
        // A session the hub reaches and loses, so its next dial is due as the one judged opens.
        let gone = sim.hand(sim.open_ip_on(
            host,
            node(WhatAmI::Peer, 0x55, None).listen(vec![port.clone()]),
        ));
        let hub = sim.open_ip_on(
            hub_host,
            node(WhatAmI::Peer, 0xa1, Some(&port))
                .with(|config| CoopConfig {
                    redial_ms: core::num::NonZeroU64::new(50),
                    ..config
                })
                .listen(vec![format!("tcp/{hub_host}:0")]),
        );
        let hub_at = super::listened(&hub).pop().expect("one port is bound");
        alive(&hub, "held/hub");
        let hub = sim.hand(hub);
        sim.turns_until("the first link", || {
            gone.faces_up() == 1 && hub.faces_up() == 1
        });
        drop(gone);
        sim.turns_until("the hub to lose its face", || hub.faces_up() == 0);
        sim.advance_ms(100);

        let session = sim.hand(sim.open_ip_on(
            host,
            node(WhatAmI::Peer, 0xc3, Some(&hub_at)).listen(vec![port]),
        ));
        let conditions = StartWindow::of_a_peer(true).connecting(&[0]);
        sim.turns_until("the start conditions", || conditions.started(&*session));
        let told = hearing(&session, false);
        sim.turns_to_rest();
        assert_eq!(since(&told), Vec::<String>::new(), "seed {seed:#x}");
        alive(&hub, "held/late");
        sim.turns_to_rest();
        assert_eq!(since(&told), ["held/late"], "seed {seed:#x}: CONTROL");
    });
}

/// A node the gossip names is waited for whichever of the two dials is kept: a session that listens
/// is named to the far peer as the far peer is to it, each dials the other, and the far peer's link
/// is the kept one. Its token is not told the subscriber declared as the conditions are met, and a
/// later one is. Turned red by a node waited for only where the session's own dial reached it
/// (`AddedFaces::connectors_up`).
#[test]
fn a_node_the_gossip_names_is_waited_for_whichever_dial_is_kept() {
    each_seed(|seed| {
        for (whose, asked) in sessions() {
            let (before, after) = told_once_started(seed, WhatAmI::Peer, At::Started, |config| {
                asked(config).listen(vec!["tcp/10.0.0.4:0".to_owned()])
            });
            assert_eq!(
                before,
                Vec::<String>::new(),
                "seed {seed:#x}, a session {whose}"
            );
            assert_eq!(after, ["held/late"], "seed {seed:#x}, {whose}: CONTROL");
        }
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
/// conditions read off the session's tables, which are met never, or by ones that ask nobody; and,
/// where the node answers its faces no Interest, by a router that tells the session's own subscriber
/// the tokens that stand as ones that came alive (`OnTables::in_answer_to` of wz-router-core).
#[cfg(feature = "router")]
#[test]
fn the_start_conditions_of_a_node_are_read_off_its_router() {
    each_answer(|which, sim, reached| {
        let told = hearing(&reached.session, false);
        sim.turns_to_rest();
        assert_eq!(since(&told), Vec::<String>::new(), "{which}");
        alive(&reached.far, "held/late");
        sim.turns_to_rest();
        assert_eq!(since(&told), ["held/late"], "{which}: CONTROL");
    });
}

/// A subscriber with history of a session whose router reads its faces is told each token that
/// stands, and so is a second one, whatever the first was told; each is told a later one once.
/// Turned red, where the node answers its faces no Interest, by a router that leaves out what it
/// told the session before (`OnTables::leave_told_out` of wz-router-core).
#[cfg(feature = "router")]
#[test]
fn each_subscriber_with_history_of_a_node_is_told_the_tokens_that_stand() {
    each_answer(|which, sim, reached| {
        let subscribers = ["first", "second"].map(|name| {
            let told = hearing(&reached.session, true);
            sim.turns_to_rest();
            assert_eq!(since(&told), ["held/far", "held/hub"], "{which}, {name}");
            told
        });
        alive(&reached.far, "held/late");
        sim.turns_to_rest();
        for told in &subscribers {
            assert_eq!(since(told), ["held/late"], "{which}: later");
        }
    });
}

/// `judge` a session whose router reads its faces, its start conditions met, under each seed and
/// each value of `interest-answer` the build holds.
#[cfg(feature = "router")]
fn each_answer(judge: impl Fn(&str, &Sim, Reached)) {
    use wz_session_core::policy::InterestAnswer;
    let mut judged = 0;
    for answer in [InterestAnswer::Off, InterestAnswer::On] {
        if SessionPolicy::defaults()
            .select_interest_answer(answer)
            .is_err()
        {
            continue;
        }
        judged += 1;
        each_seed(|seed| {
            let sim = Sim::new(seed);
            let reached = reached(&sim, WhatAmI::Peer, At::Started, routed, |policy| {
                policy
                    .select_interest_answer(answer)
                    .expect("the build holds the value");
            });
            judge(&format!("seed {seed:#x}, {answer:?}"), &sim, reached);
        });
    }
    assert_ne!(judged, 0, "the build holds a value");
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

/// The Final of an answer ends the get it answers and nothing of the initial declarations, whichever
/// comes first: a peer that answers before it told the end of those leaves the get whole, each token
/// handed once, and the start conditions waiting for that end, which meets them as it comes. zenoh
/// reads each Final by its id (`zenoh/src/net/routing/hat/peer/interests.rs` @
/// `.get_mut(&interest_id)`) and sends a peer whose initial one has not come every message meanwhile
/// (`zenoh/src/net/routing/hat/peer/pubsub.rs` @ `dst.has_unfinalized_initial_interest = true`), and
/// zenoh-pico hands one to the Interest of its id alone (`vendor/zenoh-pico/src/session/interest.c` @
/// `_z_session_interest_rc_t *intr = __unsafe_z_get_interest_by_id(zn, id);`). Turned red by an
/// answer's Final read as the initial one.
#[cfg(feature = "liveliness-get")]
#[test]
fn an_answers_final_before_the_initial_one_ends_the_get_alone() {
    use super::snapshot::{ask, keys};

    const HELD: [&str; 2] = ["held/a", "held/b"];
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let far = sim.tcp_stand_in_announcing(STAND_IN_AT, 0xd4, WhatAmI::Peer, CatchAll::None);
        let session = sim.hand(sim.open_ip_on(
            IpAddr::V4(Ipv4Addr::new(10, 0, 0, 4)),
            node(WhatAmI::Peer, 0xc3, Some(&format!("tcp/{STAND_IN_AT}"))),
        ));
        for (id, key) in (1..).zip(HELD) {
            far.send(Command::HoldToken(id, key));
        }
        sim.turns_until("the stand-in to be reached", || session.faces_up() == 1);
        sim.turns_to_rest();
        let ended = || StartWindow::of_a_peer(true).started(&*session);
        assert!(!ended(), "CONTROL: the stand-in ended nothing");

        let (issued, leg) = ask(&*session, "held/*", 0, None);
        assert!(issued.is_ok(), "{issued:?}");
        sim.turns_to_rest();
        assert!(leg.lock().ended, "the get's own Final");
        assert_eq!(keys(&leg), HELD, "each token answers the get once");
        assert!(!ended(), "the initial Final is waited for still");

        far.send(Command::EndDeclarations);
        sim.turns_to_rest();
        assert!(ended(), "and meets the conditions as it comes");
    });
}
