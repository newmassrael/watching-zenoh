// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The session lifecycle queries over the engine's own links (`crate::lifecycle`), in the
//! simulated world: a commander's session asks them of a session that listens, and what the
//! listener's faces come to is read there. Which hosts prove a key is the world's
//! (`Sim::prove`).

use std::net::{IpAddr, Ipv4Addr};
use std::sync::{Arc, Mutex};

use wz_capi_port::{QueryableSink, ReplyCallback, WireKey};
use wz_session_core::lifecycle_query::{
    Answered, CloseVerdict, CommanderGrant, HeapGrants, MapSeed, RefusedReason, ResetVerdict,
    SessionLinks, StatusVerdict,
};
use wz_session_core::locality::Locality;
use wz_session_core::query_options::QueryOptions;
use wz_session_core::query_sink::QueryRef;
use wz_session_core::reply_sink::ReplyRef;
use wz_session_core::zid_hex::zid_to_zenoh_hex;
use wz_session_core::WhatAmI;

use super::listen::{world_client, world_listening, world_listening_on};
use super::sim::{each_seed, HandedSession, Sim};
use crate::lifecycle::{SessionLifecycle, COMPLETE};
use crate::tests::Stated;

/// The commander's host and zid byte, and those of the peer it commands about.
const COMMANDER: (u8, u8) = (3, 0xc1);
const TARGET: (u8, u8) = (4, 0xc2);

/// The host `10.0.0.{last}` of the world.
fn host(last: u8) -> IpAddr {
    IpAddr::V4(Ipv4Addr::new(10, 0, 0, last))
}

/// The zid of a test session, padded as a key's zid is.
fn padded(byte: u8) -> [u8; 16] {
    let mut zid = [0u8; 16];
    zid[..4].fill(byte);
    zid
}

/// The session's lifecycle queries hosted by `session`, a node of role `whatami` that grants the
/// commander every verb: what each query was answered with, in the order they came.
fn hosting(session: &HandedSession, whatami: WhatAmI) -> Arc<Mutex<Vec<Answered>>> {
    let grant = format!(
        "{}=close,open,reset,status",
        zid_to_zenoh_hex(&padded(COMMANDER.1))
    );
    let grants =
        HeapGrants::new(vec![CommanderGrant::parse(&grant).expect("a grant")]).expect("one grant");
    let lifecycle = Arc::new(SessionLifecycle::new(
        session.holder(),
        whatami,
        grants,
        MapSeed::new([7; 16]),
    ));
    let answered = Arc::new(Mutex::new(Vec::new()));
    for pattern in lifecycle.patterns() {
        let (lifecycle, into) = (Arc::clone(&lifecycle), Arc::clone(&answered));
        session
            .declare_entity_on_wire(
                &pattern,
                WireKey::literal(),
                None,
                wz_capi_port::ListenerAsk::queryable(
                    Locality::Any,
                    COMPLETE,
                    false,
                    QueryableSink::shared(move |query: &QueryRef<'_>, row, _queryable| {
                        let answer = lifecycle.answer(query, row).expect("the session is open");
                        into.lock().unwrap().push(answer);
                    }),
                ),
            )
            .expect("the session declares the queryable");
    }
    answered
}

/// The body of the one reply to `tail`, asked by `asker` of the listener's lifecycle keys.
fn ask(sim: &Sim, asker: &HandedSession, whatami: WhatAmI, tail: &str) -> String {
    struct End(Arc<Mutex<bool>>);
    impl Drop for End {
        fn drop(&mut self) {
            *self.0.lock().unwrap() = true;
        }
    }
    let key = format!(
        "@/{}/{}/session/{tail}",
        zid_to_zenoh_hex(&padded(0xa1)),
        whatami.to_str()
    );
    let replies = Arc::new(Mutex::new(Vec::new()));
    let ended = Arc::new(Mutex::new(false));
    let end = End(ended.clone());
    let into = replies.clone();
    asker
        .issue_get(
            &wz_capi_port::GetOrder::plain(
                &key,
                &WireKey::literal(),
                wz_capi_port::GetOf::Query(QueryOptions::get().ask()),
            ),
            None,
            ReplyCallback::shared(move |reply: &ReplyRef<'_>| {
                let _held = &end;
                let body = String::from_utf8(reply.payload.to_vec()).expect("a text");
                into.lock().unwrap().push(body);
            }),
        )
        .expect("the engine asks a get");
    sim.turns_until("the get to end", || *ended.lock().unwrap());
    let mut replies = replies.lock().unwrap();
    assert_eq!(replies.len(), 1, "{key}: one reply, {replies:?}");
    replies.remove(0)
}

/// The world of each test: a listener of role `whatami` tuned by `tune`, the commander's session
/// and the target's up on it, and the queries it answered.
fn world(
    sim: &Sim,
    whatami: WhatAmI,
    tune: impl FnOnce(&mut Stated),
) -> (
    HandedSession,
    HandedSession,
    HandedSession,
    Arc<Mutex<Vec<Answered>>>,
) {
    let (listener, at) = world_listening(sim, tune);
    let answered = hosting(&listener, whatami);
    let commander = world_client(sim, &at, COMMANDER.0, COMMANDER.1);
    let target = world_client(sim, &at, TARGET.0, TARGET.1);
    sim.turns_until("the node to hold both", || listener.faces_up() == 2);
    sim.turns_to_rest();
    (listener, commander, target, answered)
}

/// `verb` about the target.
fn about_target(verb: &str) -> String {
    format!("{verb}/{}", zid_to_zenoh_hex(&padded(TARGET.1)))
}

/// Read what the listener holds of the target, close it, and read that its link went: what each
/// test of a role does.
fn a_commander_closes_the_target(whatami: WhatAmI, tune: impl Fn(&mut Stated)) {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        sim.prove(host(COMMANDER.0), padded(COMMANDER.1));
        let (listener, commander, _target, answered) = world(&sim, whatami, &tune);
        assert_eq!(
            ask(&sim, &commander, whatami, &about_target("status")),
            r#"{"verdict":"status","links":{"open":1,"closing":0},"intent":false,"machines":[]}"#
        );
        assert_eq!(listener.faces_up(), 2, "CONTROL: a status ends no link");
        // The target's end does not dial again before the clock is moved on.
        assert_eq!(
            ask(&sim, &commander, whatami, &about_target("close")),
            r#"{"verdict":"closing","links":1}"#
        );
        sim.turns_until("the target's link to end", || listener.faces_up() == 1);
        // The face the link was on keeps what it was opened with until another link takes it.
        assert_eq!(
            ask(&sim, &commander, whatami, &about_target("status")),
            r#"{"verdict":"status","links":{"open":0,"closing":0},"intent":false,"machines":[]}"#
        );
        assert_eq!(
            ask(&sim, &commander, whatami, &about_target("close")),
            r#"{"verdict":"not_found"}"#,
            "the commander's own link stands, and the target's is gone"
        );
        let status = |open| {
            Answered::Status(StatusVerdict::Status {
                links: SessionLinks { open, closing: 0 },
                intent: false,
                machines: 0,
            })
        };
        assert_eq!(
            *answered.lock().unwrap(),
            [
                status(1),
                Answered::Close(CloseVerdict::Closing { links: 1 }),
                status(0),
                Answered::Close(CloseVerdict::NotFound),
            ]
        );
    });
}

/// A commander whose link proved the granted zid reads the links a peer has and has them closed,
/// its own standing. Turned red by a query asked by nobody (`Dispatch::ask_as` left out), a
/// directory that orders no face (`Session::order_closed`), one that orders every face, or one that
/// counts the link a face held last (`standing`).
#[test]
fn a_granted_commander_reads_and_closes_a_peers_links() {
    a_commander_closes_the_target(WhatAmI::Peer, |_| {});
}

/// The same through a node's tables, whose router names who asked.
#[cfg(feature = "router")]
#[test]
fn a_granted_commander_closes_a_peers_links_on_a_node() {
    a_commander_closes_the_target(WhatAmI::Router, |config| {
        config.whatami = WhatAmI::Router;
        config.node = Some(super::router_role::node_ask());
    });
}

/// A generation resets a peer's links once: asked again it is told as taken, by the one answerer
/// every query of the node shares. Turned red by an answerer made for each queryable.
#[test]
fn a_reset_is_taken_once_for_each_generation() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        sim.prove(host(COMMANDER.0), padded(COMMANDER.1));
        let (listener, commander, _target, answered) = world(&sim, WhatAmI::Peer, |_| {});
        let reset = about_target("reset/5");
        assert_eq!(
            ask(&sim, &commander, WhatAmI::Peer, &reset),
            r#"{"verdict":"resetting","links":1}"#
        );
        sim.turns_until("the target's link to end", || listener.faces_up() == 1);
        assert_eq!(
            ask(&sim, &commander, WhatAmI::Peer, &reset),
            r#"{"verdict":"duplicate","generation":5}"#
        );
        assert_eq!(
            *answered.lock().unwrap(),
            [
                Answered::Reset(ResetVerdict::Resetting { links: 1 }),
                Answered::Reset(ResetVerdict::Duplicate { last: 5 }),
            ]
        );
    });
}

/// A peer that states the commander's zid on a link no key proved it on is refused every verb and
/// ends no link; the verb list names what the node serves and asks for no commander. Turned red by
/// a requester read off the zid a peer claims.
#[test]
fn a_peer_that_only_claims_the_commanders_zid_is_refused() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        // The target's host proves the commander's key: no zid the target states.
        sim.prove(host(TARGET.0), padded(COMMANDER.1));
        let (listener, claims, target, answered) = world(&sim, WhatAmI::Peer, |_| {});
        for asker in [&claims, &target] {
            let body = ask(&sim, asker, WhatAmI::Peer, &about_target("close"));
            assert!(body.starts_with(r#"{"verdict":"refused""#), "{body}");
        }
        sim.turns_to_rest();
        assert_eq!(listener.faces_up(), 2, "a refused close ends no link");
        assert_eq!(
            ask(&sim, &claims, WhatAmI::Peer, "verbs"),
            r#"{"verbs":["close","reset","status"]}"#
        );
        let answered = answered.lock().unwrap();
        assert_eq!(
            answered[..2],
            [Answered::Close(CloseVerdict::Refused(RefusedReason::NotPermitted)); 2]
        );
        assert_eq!(answered[2], Answered::Verbs);
    });
}

/// What the world's clock is moved on by at a time, and how long a test that waits for a dial that
/// is not to come waits for it: past the longest wait before the next.
const STEP_MS: u64 = 100;
const LONG_MS: u64 = 10_000;

/// Move the world on by [`LONG_MS`], everything due on the way done.
fn a_long_while(sim: &Sim) {
    for _ in 0..LONG_MS / STEP_MS {
        sim.advance_ms(STEP_MS);
        sim.turns_to_rest();
    }
}

/// The endpoint a node on the host `10.0.0.{last}` listens on.
fn port_of(last: u8) -> String {
    format!("tcp/{}:7447", host(last))
}

/// The status of a peer the node has `open` links with and holds by the one machine `machine`.
fn held_by(open: usize, intent: bool, machine: &str) -> String {
    format!(
        r#"{{"verdict":"status","links":{{"open":{open},"closing":0}},"intent":{intent},"machines":[{{{machine}}}]}}"#
    )
}

/// An endpoint the session dials is a machine of the peer it reached. A reset ends the link and the
/// endpoint is dialled again; a close takes the peer out of what the node holds, so it is dialled no
/// more, whatever time passes, and the node goes on. Turned red by an endpoint not named by the
/// node it reached (`UnicastLink::reached_node`), by a close that leaves the endpoint dialled
/// (`Session::withdraw_node`), or by a node that ends with it.
#[test]
fn a_close_takes_the_endpoint_that_reached_the_peer_out_of_what_the_node_holds() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        sim.prove(host(COMMANDER.0), padded(COMMANDER.1));
        let (_target, _) = world_listening_on(&sim, host(TARGET.0), |config| {
            config.asks.zid = crate::tests::config_zid(TARGET.1);
            config.set_listen([port_of(TARGET.0)]);
        });
        let (node, at) = world_listening(&sim, |config| {
            config.redial_ms = core::num::NonZeroU64::new(1_000);
            config.set_dial([port_of(TARGET.0)]);
        });
        let _answered = hosting(&node, WhatAmI::Peer);
        let commander = world_client(&sim, &at, COMMANDER.0, COMMANDER.1);
        sim.turns_until("the node to hold both", || node.faces_up() == 2);
        sim.turns_to_rest();
        let ask = |verb: &str| ask(&sim, &commander, WhatAmI::Peer, &about_target(verb));
        let endpoint = port_of(TARGET.0);
        let machine = |state: &str| format!(r#""state":"{state}","endpoint":"{endpoint}""#);
        assert_eq!(ask("status"), held_by(1, true, &machine("established")));

        assert_eq!(ask("reset/1"), r#"{"verdict":"resetting","links":1}"#);
        sim.turns_until("the link to end", || node.faces_up() == 1);
        sim.turns_with_time(STEP_MS, "CONTROL: a reset peer is dialled again", || {
            node.faces_up() == 2
        });
        sim.turns_to_rest();

        assert_eq!(ask("close"), r#"{"verdict":"closing","links":1}"#);
        sim.turns_until("the link to end", || node.faces_up() == 1);
        a_long_while(&sim);
        assert_eq!(node.faces_up(), 1, "a closed peer is dialled no more");
        assert_eq!(ask("status"), held_by(0, false, &machine("idle")));
    });
}

/// The same peers held by a zid, by the node that routes.
#[cfg(feature = "router")]
mod by_zid {
    use super::*;
    use crate::tests::router_role::node_ask;

    /// The hub two nodes meet at, by its host and zid byte.
    const HUB: (u8, u8) = (5, 0xb1);

    /// A router of the world, the node `id` on the host `10.0.0.{last}`, that listens where
    /// `listens` and dials `hubs`.
    fn router(sim: &Sim, (last, id): (u8, u8), listens: bool, hubs: &[(u8, u8)]) -> HandedSession {
        let mut config = crate::tests::client_config()
            .with(|config| crate::CoopConfig {
                whatami: WhatAmI::Router,
                node: Some(node_ask()),
                ..config
            })
            .asking(|asks| crate::OpenAsks {
                zid: crate::tests::config_zid(id),
                ..asks
            })
            .dial(hubs.iter().map(|(hub, _)| port_of(*hub)));
        if listens {
            config.set_listen([port_of(last)]);
        }
        sim.open_handed(host(last), config)
    }

    /// The node that hosts its lifecycle queries, a router the hub is dialled by, and the
    /// commander's session on it. The node's host is the world's own of a listener.
    fn hosted(sim: &Sim) -> (HandedSession, HandedSession, HandedSession) {
        sim.prove(host(COMMANDER.0), padded(COMMANDER.1));
        let hub = router(sim, HUB, true, &[]);
        let node = router(sim, (2, 0xa1), true, &[HUB]);
        let _answered = hosting(&node, WhatAmI::Router);
        let commander = world_client(sim, &port_of(2), COMMANDER.0, COMMANDER.1);
        sim.turns_until("the node to hold both", || node.faces_up() == 2);
        sim.turns_to_rest();
        (hub, node, commander)
    }

    /// `verb` about the peer whose zid byte is `id`, asked of the node by `commander`.
    fn asked(sim: &Sim, commander: &HandedSession, verb: &str, id: u8) -> String {
        let tail = format!("{verb}/{}", zid_to_zenoh_hex(&padded(id)));
        ask(sim, commander, WhatAmI::Router, &tail)
    }

    const OPENING: &str = r#"{"verdict":"opening"}"#;

    /// An open names a peer the node reaches through another alone: it is dialled where the graph
    /// says it listens, and held by its zid. A reset ends its link and it is dialled again after the
    /// session's wait; a close ends its link and it is dialled no more, until it is opened again.
    /// Each query reads what stands now. Turned red by an open that dials nothing
    /// (`Session::locators_of`), a machine told of no loss (`Peers::settle`), or a close that
    /// leaves the peer held (`Peers::withdraw`).
    #[test]
    fn an_open_dials_a_peer_a_graph_names_and_dials_it_again_until_a_close() {
        each_seed(|seed| {
            let sim = Sim::new(seed);
            let (_hub, node, commander) = hosted(&sim);
            let _target = router(&sim, TARGET, true, &[HUB]);
            sim.turns_to_rest();
            assert_eq!(
                ask(&sim, &commander, WhatAmI::Router, "verbs"),
                r#"{"verbs":["close","reset","status","open"]}"#
            );
            let asked = |verb: &str| asked(&sim, &commander, verb, TARGET.1);
            assert_eq!(
                asked("status"),
                r#"{"verdict":"status","links":{"open":0,"closing":0},"intent":false,"machines":[]}"#,
                "CONTROL: the node dials no router its graph names of itself"
            );
            let established = held_by(1, true, r#""state":"established""#);

            assert_eq!(asked("open"), OPENING);
            sim.turns_until("the peer to be held", || node.faces_up() == 3);
            sim.turns_to_rest();
            assert_eq!(asked("status"), established);

            assert_eq!(asked("reset/1"), r#"{"verdict":"resetting","links":1}"#);
            sim.turns_until("the link to end", || node.faces_up() == 2);
            sim.turns_to_rest();
            assert_eq!(asked("status"), held_by(0, true, r#""state":"backoff""#));
            sim.turns_with_time(STEP_MS, "the peer to be dialled again", || {
                node.faces_up() == 3
            });
            sim.turns_to_rest();
            assert_eq!(asked("status"), established);

            assert_eq!(asked("close"), r#"{"verdict":"closing","links":1}"#);
            sim.turns_until("the link to end", || node.faces_up() == 2);
            a_long_while(&sim);
            assert_eq!(node.faces_up(), 2, "a closed peer is dialled no more");
            assert_eq!(asked("status"), held_by(0, false, r#""state":"idle""#));

            assert_eq!(asked("open"), OPENING);
            sim.turns_until("the peer to be held again", || node.faces_up() == 3);
        });
    }

    /// A peer no graph names, and one a graph names that listens nowhere, are taken and wait for a
    /// locator; the first is dialled once one is learned, with no second open. Turned red by an open
    /// refused for want of a locator, or a machine left where it was as the graph learned one
    /// (`Peers::settle`).
    #[test]
    fn a_peer_opened_before_it_can_be_reached_is_dialled_once_a_locator_is_learned() {
        const SILENT: (u8, u8) = (6, 0xc5);
        each_seed(|seed| {
            let sim = Sim::new(seed);
            let (_hub, node, commander) = hosted(&sim);
            let _silent = router(&sim, SILENT, false, &[HUB]);
            sim.turns_to_rest();
            let waiting = held_by(0, true, r#""state":"refused","cause":"no_locator""#);
            for id in [TARGET.1, SILENT.1] {
                assert_eq!(asked(&sim, &commander, "open", id), OPENING);
                assert_eq!(asked(&sim, &commander, "status", id), waiting, "{id:#x}");
            }
            let _target = router(&sim, TARGET, true, &[HUB]);
            sim.turns_with_time(STEP_MS, "the peer to be dialled", || node.faces_up() == 3);
            sim.turns_to_rest();
            assert_eq!(
                asked(&sim, &commander, "status", TARGET.1),
                held_by(1, true, r#""state":"established""#)
            );
            assert_eq!(asked(&sim, &commander, "status", SILENT.1), waiting);
        });
    }

    /// A passive open dials nothing and holds the session the peer opens, where the key of its link
    /// proved its zid: lost, it is waited for again. A peer that only states the zid is not the one
    /// waited for. Turned red by a passive open that dials, or by a session claimed by the zid its
    /// peer states (`Session::face_with`).
    #[test]
    fn a_passive_open_holds_the_session_a_proved_peer_opens() {
        for proved in [true, false] {
            each_seed(|seed| {
                let sim = Sim::new(seed);
                let (_hub, node, commander) = hosted(&sim);
                let asked = |verb: &str| asked(&sim, &commander, verb, TARGET.1);
                assert_eq!(asked("open/passive"), OPENING);
                let waiting = |links| held_by(links, true, r#""state":"passive""#);
                assert_eq!(asked("status"), waiting(0));
                if proved {
                    sim.prove(host(TARGET.0), padded(TARGET.1));
                }
                let target = world_client(&sim, &port_of(2), TARGET.0, TARGET.1);
                sim.turns_until("the peer to come", || node.faces_up() == 3);
                sim.turns_to_rest();
                let held = held_by(1, true, r#""state":"established","cause":"passive""#);
                assert_eq!(
                    asked("status"),
                    if proved { held } else { waiting(1) },
                    "{proved}"
                );
                drop(target);
                sim.turns_until("the peer to go", || node.faces_up() == 2);
                sim.turns_to_rest();
                assert_eq!(asked("status"), waiting(0));
            });
        }
    }

    /// A peer that goes from where it listened is dialled there again, and another node that answers
    /// is none of it: its session is not made, and the machine says so. The peer had left the graph
    /// with its links by then. Turned red by a dial made for no node, by a locator let go of with the
    /// graph's (`Peers::learn`), or by the mismatch read as a dial nobody answered
    /// (`OtherNodes`).
    #[test]
    fn a_peer_another_node_answers_for_is_refused_by_its_zid() {
        each_seed(|seed| {
            let sim = Sim::new(seed);
            let (_hub, node, commander) = hosted(&sim);
            let target = router(&sim, TARGET, true, &[HUB]);
            sim.turns_to_rest();
            let asked = |verb: &str| asked(&sim, &commander, verb, TARGET.1);
            assert_eq!(asked("open"), OPENING);
            sim.turns_until("the peer to be held", || node.faces_up() == 3);
            sim.turns_to_rest();
            drop(target);
            sim.turns_until("the peer to go", || node.faces_up() == 2);
            let _other = router(&sim, (TARGET.0, 0xc4), true, &[]);
            a_long_while(&sim);
            assert_eq!(node.faces_up(), 2, "no session to the other node");
            assert_eq!(
                asked("status"),
                held_by(0, true, r#""state":"refused","cause":"identity_mismatch""#)
            );
        });
    }

    /// Each end an open can come to is its own: a target that is no zid, a node with no row left
    /// for the job that looks at its peers, a session that is closed, and an open taken. Turned red
    /// by one told as another.
    #[test]
    fn an_open_that_is_not_taken_says_why() {
        use crate::lifecycle::peers::{Opener, Peers};
        use wz_capi_port::Tick;
        use wz_session_core::lifecycle_query::{OpenMode, OpenOutcome, PeerOpener};

        each_seed(|seed| {
            let sim = Sim::new(seed);
            let node = router(&sim, (2, 0xa1), true, &[]);
            let opener = |node: &HandedSession| {
                Opener(Arc::new(Peers::new(
                    crate::EngineHold::downgrade(node.holder()),
                    &padded(0xa1),
                )))
            };
            let peers = opener(&node);
            for mode in [OpenMode::Dial, OpenMode::Passive] {
                assert_eq!(peers.open(&[1; 17], mode), OpenOutcome::NotAZid);
                assert_eq!(peers.open(&padded(TARGET.1), mode), OpenOutcome::Accepted);
            }
            while node.start_ticker(LONG_MS, Tick::shared(|| true)).is_ok() {}
            let late = opener(&node);
            assert_eq!(
                late.open(&padded(TARGET.1), OpenMode::Dial),
                OpenOutcome::NoRoom
            );
            assert_eq!(
                peers.open(&padded(COMMANDER.1), OpenMode::Dial),
                OpenOutcome::Accepted,
                "CONTROL: the job that runs looks at one more"
            );
            drop(node);
            assert_eq!(
                peers.open(&padded(TARGET.1), OpenMode::Dial),
                OpenOutcome::OpenerGone
            );
        });
    }
}
