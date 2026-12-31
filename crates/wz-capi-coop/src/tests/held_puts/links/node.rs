// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a program puts for one link, or holds for one that had no room, where a router sends the
//! session's puts: from the open, and from the first client of a peer that becomes one
//! (`CoopConfig::node_at_south`) while a node stands for a link of it.

use super::*;
use crate::tests::client_config;
use crate::tests::router_role::node_ask;
use crate::tests::sim::HandedSession;
use crate::CoopConfig;

/// Where the session listens.
fn hub_at() -> SocketAddr {
    SocketAddr::new(host(2), 7447)
}

/// A listening session, two nodes up on it that subscribe to its puts, where each one's stream is
/// bound, and the query its queryable keeps of the first.
struct Hub {
    sim: Sim,
    session: HandedSession,
    nodes: [(StandIn, SocketAddr); 2],
    row: QueryRow,
}

impl Hub {
    /// One of the configuration `state` makes of a peer's, whose nodes are of the role `whatami`.
    fn new(seed: u64, whatami: WhatAmI, state: impl FnOnce(CoopConfig) -> CoopConfig) -> Self {
        let sim = Sim::new(seed);
        let config = client_config()
            .with(|config| {
                state(CoopConfig {
                    whatami: WhatAmI::Peer,
                    ..config
                })
            })
            .asking(|asks| crate::OpenAsks {
                zid: config_zid(0xa3),
                ..asks
            })
            .listen(vec![format!("tcp/{}", hub_at())]);
        let engine = sim.open_ip_on(host(2), config);
        let kept = keeping(&engine);
        let session = sim.hand(engine);
        let nodes = [(3, 0xb1), (4, 0xb2)].map(|(last, zid)| joins(&sim, last, zid, whatami));
        assert_eq!(session.faces_up(), 2, "CONTROL: both faces");
        nodes[0].0.send(Command::Query(6, HISTORY));
        sim.turns_until("the queryable to be asked", || {
            kept.lock().unwrap().is_some()
        });
        sim.turns_to_rest();
        let row = kept.lock().unwrap().take().expect("the kept query");
        Self {
            sim,
            session,
            nodes,
            row,
        }
    }

    fn heard(&self) -> [Vec<Vec<u8>>; 2] {
        [heard(&self.nodes[0].0), heard(&self.nodes[1].0)]
    }

    /// Turn the world some, a link of the session's taking nothing: it does not rest then.
    fn turns(&self) {
        for _ in 0..16 {
            self.sim.turn();
        }
    }
}

/// A node of the role `whatami` up on the session, which subscribes to its puts, and where its stream
/// is bound.
fn joins(sim: &Sim, last: u8, zid: u8, whatami: WhatAmI) -> (StandIn, SocketAddr) {
    let node = sim.tcp_stand_in_dialling_with(host(last), hub_at(), zid, whatami, CatchAll::Held);
    sim.turns_until("the node to be up", || node.established());
    node.send(Command::DeclareSubscriber(1, "demo/**"));
    sim.turns_to_rest();
    let at = sim.dialled_from(host(last), hub_at());
    (node, at.expect("the node dialled"))
}

/// A node stands for its link while its session becomes a router beside it, as the link does: it is
/// told no end, the puts left to it pass its link over by the router's way as by the session's own, and
/// those of its run go to that link alone, wait for its room and lose nothing kept before the change or
/// after it. Each link is sent every put of its time once, in order, and the put behind the node goes
/// to all by itself. Turned red by a node the change ends, by a put the router sends the link that is
/// passed over, or by a run's put it sends another.
#[test]
fn a_node_stands_for_its_link_as_its_session_becomes_a_router() {
    const BEFORE: usize = 2;
    each_seed(|seed| {
        for door in DOORS {
            for congestion in [CongestionControl::Block, CongestionControl::Drop] {
                let hub = Hub::new(seed, WhatAmI::Peer, |config| CoopConfig {
                    node_at_south: Some(node_ask()),
                    initial_final: crate::InitialFinal::EVERY_PEER_LINK,
                    ..config
                });
                let (sim, engine) = (&hub.sim, hub.session.holder());
                let publisher = Publisher::on(engine, door, congestion);
                sim.turns_until("the filter to open", || {
                    !engine.write_filter_active(publisher.filter)
                });
                let program = Beside::on(engine, publisher);
                let node = program.node();
                let _closes = Closes(engine);
                // SAFETY: both stand until the session is closed.
                assert_eq!(unsafe { program.stands(engine, hub.row, &node) }, Ok(()));
                let waits = payloads(6, LONG);
                for payload in &waits[..BEFORE] {
                    program.put_beside(engine, payload);
                }
                sim.turns_to_rest();
                assert!(hub.heard() == [vec![], waits[..BEFORE].to_vec()]);
                assert!(!engine.router_made(), "CONTROL: a peer among peers");

                let (client, _) = joins(sim, 5, 0xc3, WhatAmI::Client);
                assert!(engine.router_made(), "CONTROL: its first client is up");
                assert_eq!(
                    program.runs(),
                    0,
                    "{door:?} {congestion:?}: the link stands"
                );
                for payload in &waits[BEFORE..] {
                    program.put_beside(engine, payload);
                }
                sim.turns_to_rest();
                let after = waits[BEFORE..].to_vec();
                assert!(
                    hub.heard() == [vec![], waits.clone()],
                    "{door:?} {congestion:?}: passed over"
                );
                assert!(heard(&client) == after, "{door:?} {congestion:?}");

                sim.withhold_room(hub.nodes[0].1);
                assert_eq!(engine.link_again(NonNull::from(&node)), Ok(()));
                assert_eq!(program.came_back(), 1, "it has no room");
                sim.give_room(hub.nodes[0].1);
                program.lets_go.set(true);
                engine.release_query(hub.row);
                sim.turns_until("every put to end", || program.waits.borrow().is_empty());
                sim.turns_to_rest();
                assert!(
                    hub.heard() == [waits.clone(), waits.clone()],
                    "{door:?} {congestion:?}: its link alone"
                );
                assert!(heard(&client) == after, "{door:?} {congestion:?}");
                assert!(publisher.put(engine, b"direct").is_ok());
                sim.turns_to_rest();
                let [a, b] = hub.heard();
                for (heard, puts) in [(a, waits.len()), (b, waits.len())]
                    .into_iter()
                    .chain([(heard(&client), after.len())])
                {
                    assert_eq!(heard.len(), puts + 1);
                    assert_eq!(heard[puts], b"direct");
                }
            }
        }
    });
}

/// What a program held for an answer waits for the room of each link a router sends it on, whether its
/// puts may be dropped or not: a link that had none is sent every one of them once it has, in order,
/// and the others are sent none twice. Turned red by a put the router sends as one that is dropped for
/// want of room, or to every link again.
#[test]
fn a_routers_put_comes_back_for_the_link_alone_that_did_not_take_it() {
    each_seed(|seed| {
        for congestion in [CongestionControl::Block, CongestionControl::Drop] {
            let waits = payloads(MANY, LONG);
            let hub = Hub::new(seed, WhatAmI::Client, |config| CoopConfig {
                whatami: WhatAmI::Router,
                node: Some(node_ask()),
                ..config
            });
            let (sim, engine) = (&hub.sim, hub.session.holder());
            assert!(engine.router_made(), "CONTROL: it routes");
            let program = Program::holding(engine, waits.clone(), congestion);
            let node = program.node();
            let _closes = Closes(engine);
            // SAFETY: both stand until the session is closed.
            let kept = unsafe { engine.after_answer(hub.row, NonNull::from(&node)) };
            assert_eq!(kept, Ok(()));
            let slow = hub.nodes[1].1;
            sim.withhold_room(slow);
            engine.release_query(hub.row);
            hub.turns();
            assert!(program.came_back() >= 1, "{congestion:?}: one has no room");
            let [taken, none] = hub.heard();
            assert!(!taken.is_empty() && waits.starts_with(&taken));
            assert!(none.is_empty(), "CONTROL: the slow link took nothing");
            sim.give_room(slow);
            sim.turns_until("every put to end", || program.waits.borrow().is_empty());
            sim.turns_to_rest();
            program.assert_all_sent(&waits);
            assert!(
                hub.heard() == [waits.clone(), waits.clone()],
                "{congestion:?}"
            );
        }
    });
}
