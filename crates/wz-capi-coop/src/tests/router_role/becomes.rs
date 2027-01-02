// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A peer that becomes a node as its first client comes (`CoopConfig::node_at_south`,
//! `engine::router_role::becomes`): a hub with a peer, A, up beside it, which C, a client, dials.

use super::super::sim::StandIn;
use super::super::CatchAll;
use super::super::Command;
use super::*;

/// [`hub_config`] of a peer that becomes a node at its first link to a remote south of it.
fn becoming_config() -> crate::tests::Stated {
    hub_config().with(|config| CoopConfig {
        node_at_south: Some(node_ask()),
        initial_final: crate::InitialFinal::EVERY_PEER_LINK,
        ..config
    })
}

/// The hub on `config`, which answers its peers' Interests where the build carries the answer, as
/// zenoh's session does, and the address it is bound to.
fn answering_hub(sim: &Sim, config: crate::tests::Stated) -> (HandedSession, SocketAddr) {
    hub_stating(sim, config, |_| {})
}

/// [`answering_hub`] of a session whose policies are what `state` makes of them.
fn hub_stating(
    sim: &Sim,
    config: crate::tests::Stated,
    state: impl FnOnce(&mut wz_session_core::policy::SessionPolicy),
) -> (HandedSession, SocketAddr) {
    let mut policy = crate::engine::resolve_policy(&config);
    let answers = policy.select_interest_answer(wz_session_core::policy::InterestAnswer::On);
    assert_eq!(answers.is_ok(), cfg!(feature = "interest-answer"));
    state(&mut policy);
    let engine = sim
        .open_ip_keyed(hub_host(), config, policy, crate::OpenKeyIds::none())
        .expect("the hub opens");
    let (hub, at) = handed_hub(sim, engine);
    let at = at.trim_start_matches("tcp/").parse();
    (hub, at.expect("the hub's endpoint names its address"))
}

/// The hub on [`becoming_config`], and the address it is bound to.
fn becoming_hub(sim: &Sim) -> (HandedSession, SocketAddr) {
    answering_hub(sim, becoming_config())
}

/// A peer that runs no engine, up on the hub at `at`, which declares a subscriber on [`KEY`] and says that
/// it told all: a node sends one that did not what it may still declare.
fn peer_beside(sim: &Sim, hub: &IpEngine, at: SocketAddr) -> StandIn {
    let a = sim.tcp_stand_in_dialling_with(host(3), at, 0xb2, WhatAmI::Peer, CatchAll::Held);
    sim.turns_until("the hub to hold A", || {
        hub.faces_up() == 1 && a.established()
    });
    a.send(Command::DeclareSubscriber(1, KEY));
    a.send(Command::FinishInitial);
    sim.turns_to_rest();
    a
}

/// A client that runs no engine, dialling the hub at `at`.
fn client_beside(sim: &Sim, at: SocketAddr) -> StandIn {
    sim.tcp_stand_in_dialling_with(host(4), at, 0xc3, WhatAmI::Client, CatchAll::Held)
}

/// What `node` was sent of `payload`: how often.
fn times(node: &StandIn, payload: &[u8]) -> usize {
    node.seen(|seen| {
        let heard = seen.samples.iter();
        heard.filter(|(_, got)| got == payload).count()
    })
}

/// The ids of the subscribers `node` holds of the hub, each it was told and not told the end of,
/// each told once: an id told twice fails here, and the end of one it was not told.
fn held_subscribers(node: &StandIn) -> Vec<u64> {
    node.seen(|seen| {
        let mut held = seen.subscribers.clone();
        held.sort_unstable();
        let told = held.len();
        held.dedup();
        assert_eq!(held.len(), told, "a subscriber is told once");
        for gone in &seen.undeclared_subscribers {
            let at = held.iter().position(|id| id == gone);
            held.remove(at.expect("the end told is of a subscriber told"));
        }
        held
    })
}

/// A session that paces its declarations becomes a node, which tells a peer that comes what the
/// session declared, one an interval, and the end of it with the last; one that paces none tells it all
/// at once (the CONTROL). Turned red by a node that tells everything at once
/// (`OnTables::begin_replay` of wz-router-core), or by turns the engine's own due does not come for
/// (`Session::router_turn`: the second waits for a tick).
#[test]
fn a_node_tells_a_peer_what_it_holds_in_turns() {
    use super::super::declaration_pace::{snapshots, INTERVAL_MS};
    use wz_session_core::policy::{DeclarationSyncFinalInBurst, DeclarationSyncPacing};
    const HELD: [&str; 3] = ["pace/1", "pace/2", "pace/3"];
    for value in [DeclarationSyncPacing::Off, DeclarationSyncPacing::On] {
        let (_, limits) = snapshots(value, DeclarationSyncFinalInBurst::Off);
        each_seed(|seed| {
            let sim = Sim::new(seed);
            let (hub, at) = hub_stating(&sim, becoming_config().under(limits), |policy| {
                policy
                    .select_declaration_sync_pacing(value)
                    .expect("a test build keeps each value of the pacing");
            });
            let _held = HELD.map(|key| hearing(&hub, key));
            let c = client_beside(&sim, at);
            sim.turns_until("C to be up on the hub", || {
                hub.faces_up() == 1 && c.established()
            });
            sim.turns_to_rest();
            assert!(hub.router_made(), "{value:?}: the hub routes");
            let b = sim.tcp_stand_in_dialling(host(5), at, 0xd4, WhatAmI::Peer);
            sim.turns_until("B to be up on the hub", || {
                hub.faces_up() == 2 && b.established()
            });
            sim.turns_to_rest();
            let mut told = Vec::new();
            for _ in 0..=HELD.len() {
                let ends = b.seen(|seen| seen.initial_finals.len());
                told.push((held_subscribers(&b).len(), ends));
                sim.advance_ms(INTERVAL_MS);
                sim.turns_to_rest();
            }
            let turns = match value {
                DeclarationSyncPacing::Off => [(3, 1); 4],
                DeclarationSyncPacing::On => [(1, 0), (2, 0), (3, 1), (3, 1)],
            };
            assert_eq!(told, turns, "{value:?}: seed {seed:#x}");
        });
    }
}

/// What a client sends a peer is sent on to the others from the first client on, its first put
/// among it, and once to each; the peer routes nothing while its remotes are peers (the CONTROL).
/// Turned red by a hub left plain at its first client (`Session::hold_first_south`: A hears nothing
/// of C's).
#[test]
fn a_peer_routes_from_its_first_client_on() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (hub, at) = becoming_hub(&sim);
        let at_hub = hearing(&hub, KEY);
        let a = peer_beside(&sim, &hub, at);
        let b = sim.tcp_stand_in_dialling(host(5), at, 0xd4, WhatAmI::Peer);
        sim.turns_until("the hub to hold A and B", || {
            hub.faces_up() == 2 && b.established()
        });
        b.push(KEY, b"of a peer");
        sim.turns_to_rest();
        assert!(
            !hub.router_made(),
            "CONTROL: a peer among peers routes none"
        );
        assert_eq!(times(&a, b"of a peer"), 0, "CONTROL: nor sends on");
        let c = client_beside(&sim, at);
        sim.turns_until("C's session to open", || c.established());
        c.push(KEY, b"of a client");
        sim.turns_to_rest();
        assert!(hub.router_made());
        c.send(Command::DeclareSubscriber(1, KEY));
        sim.turns_to_rest();
        assert_eq!(times(&a, b"of a client"), 1, "A hears it once");
        let of_c = |got: &Vec<u8>| got == b"of a client";
        assert_eq!(heard(&at_hub).iter().filter(|got| of_c(got)).count(), 1);
        put(&hub, KEY, b"of the hub");
        sim.turns_to_rest();
        assert_eq!(times(&a, b"of the hub"), 1, "the hub's own reaches A once");
        assert_eq!(times(&c, b"of the hub"), 1, "and C once");
    });
}

/// A publisher the session gated by its history while it was a peer keeps its gates as its first
/// client has it become a node, whose router sends its puts: the link that stood is sent each, a
/// client's link none until the history's callback returned for a query that came over it, and the
/// other client's none until the wait passed. A put named by the filter's row, one that names its
/// publisher in its options and one addressed to a client alone are held back alike, and one that
/// names a publisher undeclared since is refused and sent nowhere. The CONTROLs are A, whose link
/// stood, and a put that names no publisher, which each of the three hears. Turned red by a router
/// asked for each face with no gate (`Session::gate_admits`), by one that is asked nothing for a put
/// to one node (`route_local_push_to`), by a routed query that names no link (`RoutedTo::link`: C's
/// gate opens by the wait), and by a put of a publisher that is gone sent on or answered as sent
/// (`Session::gate_of`).
#[cfg(all(feature = "link-history-gate", feature = "queryable"))]
#[test]
fn a_publisher_gated_as_a_peer_is_gated_as_the_node_it_becomes() {
    use super::super::history_gate::{
        history, publisher, put_sent, wait, ASKED, HISTORY, KEY as LIVE, WAIT_MS,
    };
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (hub, at) = becoming_hub(&sim);
        let a = peer_beside(&sim, &hub, at);
        a.send(Command::DeclareSubscriber(2, LIVE));
        let queryable = history(&hub, HISTORY, || {});
        let gated = publisher(&hub);
        assert_eq!(
            hub.gate_write_filter_links(gated, queryable, wait()),
            Ok(())
        );
        let c = client_beside(&sim, at);
        let d = sim.tcp_stand_in_dialling_with(host(6), at, 0xe5, WhatAmI::Client, CatchAll::Held);
        sim.turns_until("C and D to be up on the hub", || {
            hub.faces_up() == 3 && c.established() && d.established()
        });
        for client in [&c, &d] {
            client.send(Command::DeclareSubscriber(2, LIVE));
        }
        sim.turns_to_rest();
        assert!(hub.router_made(), "CONTROL: the hub is a node");

        let nodes = [&a, &c, &d];
        let heard = |put: &dyn Fn()| {
            let before = nodes.map(|node| node.seen(|seen| seen.pushes));
            put();
            sim.turns_to_rest();
            let mut heard = nodes.map(|node| node.seen(|seen| seen.pushes));
            for (heard, before) in heard.iter_mut().zip(before) {
                *heard -= before;
            }
            heard
        };
        let by_options = |opts: &PublishOptions<'_>| {
            let sent = hub.publish_on_wire_all(LIVE, &WireKey::literal(), b"live", opts);
            assert!(sent.is_ok(), "seed {seed:#x}: {sent:?}");
        };
        let remote = PublishOptions::put().with_locality(Locality::Remote);
        let named = remote.clone().with_publisher(gated);
        assert_eq!(
            heard(&|| by_options(&remote)),
            [1, 1, 1],
            "CONTROL, seed {seed:#x}: a put that names no publisher"
        );
        assert_eq!(
            heard(&|| put_sent(&hub, gated)),
            [1, 0, 0],
            "seed {seed:#x}: the clients' links are closed to the filter's put"
        );
        assert_eq!(
            heard(&|| by_options(&named)),
            [1, 0, 0],
            "seed {seed:#x}: and to one that names the publisher"
        );
        #[cfg(feature = "publish-target")]
        {
            let c_is = wz_session_core::session_zid::SessionZid::from([0xc3; 4]);
            let to_c = named.clone().with_target_peer(c_is);
            assert_eq!(
                heard(&|| by_options(&to_c)),
                [0, 0, 0],
                "seed {seed:#x}: and to one addressed to C"
            );
        }
        c.send(Command::Query(7, ASKED));
        sim.turns_until("the history's final", || {
            c.seen(|seen| seen.answers.contains(&"final"))
        });
        assert_eq!(
            heard(&|| put_sent(&hub, gated)),
            [1, 1, 0],
            "seed {seed:#x}: C's gate alone opened"
        );
        sim.advance_ms(u64::from(WAIT_MS) + 1);
        assert_eq!(
            heard(&|| put_sent(&hub, gated)),
            [1, 1, 1],
            "seed {seed:#x}: the wait opened D's"
        );
        hub.undeclare_write_filter(gated);
        let refused = || {
            let sent = hub.publish_on_wire_all(LIVE, &WireKey::literal(), b"live", &named);
            assert_eq!(
                sent,
                Err(wz_capi_port::FanoutError::EntityGone),
                "seed {seed:#x}: the publisher the put names is gone"
            );
        };
        assert_eq!(
            heard(&refused),
            [0, 0, 0],
            "seed {seed:#x}: and its put is sent nowhere"
        );
    });
}

/// What a peer declared behind a query that waits for the room of its link is the node's, as the first
/// client has the hub become one: what that client puts reaches the peer. The CONTROL is that the query
/// waits as the client comes. Turned red by a router made while the session keeps the declaration
/// (`Session::become_node`), which would hand it to itself and never to the router.
#[cfg(all(feature = "queryable", wz_owes_answers))]
#[test]
fn what_a_peer_declared_behind_a_query_that_waits_is_the_nodes() {
    use super::super::queryable::{declare, reply_own};
    use std::sync::atomic::{AtomicU32, Ordering};
    /// The key of every query.
    const ASKED: &str = "demo/become/asked";
    /// More queries than any batch of the build holds.
    const MOST: u32 = 8192;
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (hub, at) = becoming_hub(&sim);
        let a = sim.tcp_stand_in_dialling_with(host(3), at, 0xb2, WhatAmI::Peer, CatchAll::Held);
        sim.turns_until("the hub to hold A", || {
            hub.faces_up() == 1 && a.established()
        });
        let handed = Arc::new(AtomicU32::new(0));
        let count = handed.clone();
        declare(hub.holder(), ASKED, move |engine, query, row| {
            count.fetch_add(1, Ordering::SeqCst);
            let _ = reply_own(engine, query, row, b"one");
        });
        sim.turns_to_rest();
        let from = sim.dialled_from(host(3), at).expect("A dialled the hub");
        sim.withhold_room(from);
        let mut asked = 0;
        while handed.load(Ordering::SeqCst) == asked {
            assert!(asked < MOST, "a link of no room has a query wait");
            asked += 1;
            a.send(Command::Query(asked, ASKED));
            for _ in 0..64 {
                sim.turn();
            }
        }
        a.send(Command::DeclareSubscriber(1, KEY));
        for _ in 0..64 {
            sim.turn();
        }
        let c = client_beside(&sim, at);
        sim.turns_with_time(1, "the hub to become a node", || hub.router_made());
        assert_eq!(
            handed.load(Ordering::SeqCst) + 1,
            asked,
            "CONTROL: seed {seed:#x}: the query waits"
        );
        sim.give_room(from);
        sim.turns_until("C's session to open", || c.established());
        sim.turns_to_rest();
        assert_eq!(handed.load(Ordering::SeqCst), asked, "each is handed");
        c.push(KEY, b"of a client");
        sim.turns_to_rest();
        assert_eq!(times(&a, b"of a client"), 1, "seed {seed:#x}");
    });
}

/// The link that has the hub become a node is not read while another read steps a face still: what C
/// puts by then is the router's to send on, and the hub hears it once it is a node, a while after
/// that read is over. The CONTROL is a hub that is no node by then, C up on it. Turned red by a link
/// read on (`Session::hold_first_south` that gates nothing: the hub alone hears the put), or by a
/// session that asks for the face no more (`Session::become_node`).
#[test]
fn the_first_clients_put_waits_for_the_router() {
    use std::sync::atomic::Ordering;
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (hub, at) = becoming_hub(&sim);
        let at_hub = hearing(&hub, KEY);
        let a = peer_beside(&sim, &hub, at);
        hub.takes.lends_no_slot.store(true, Ordering::Relaxed);
        let c = client_beside(&sim, at);
        sim.turns_until("C to be up on the hub", || {
            hub.faces_up() == 2 && c.established()
        });
        c.push(KEY, b"of a client");
        for _ in 0..64 {
            sim.turn();
        }
        assert!(!hub.router_made(), "CONTROL: no node yet");
        assert_eq!(heard(&at_hub).len(), 0, "C is not read");
        hub.takes.lends_no_slot.store(false, Ordering::Relaxed);
        sim.advance_ms(2);
        sim.turns_until("A to hear C's put", || times(&a, b"of a client") > 0);
        sim.turns_to_rest();
        assert_eq!(times(&a, b"of a client"), 1, "A hears it once");
        assert_eq!(heard(&at_hub).len(), 1, "and the hub once");
    });
}

/// A first client whose link holds input of its own, as one over TLS does with the records its
/// channel took off the socket, has the hub become a node too: no pass steps the link for what it
/// may not read, so the turn that makes the router finds the link's read slot free. The CONTROL is
/// a hub that is no node by the time its link holds input. Turned red by a step owed to a face
/// for the input its session does not read (`Session::step_owed` that asks no gate: each pass
/// claims the face, and the hub stays plain).
#[test]
fn a_first_client_whose_link_holds_input_has_the_hub_become_a_node() {
    use std::sync::atomic::Ordering;
    use wz_session_core::policy::ConcurrentReads;
    each_seed(|seed| {
        let sim = Sim::new(seed);
        // A read that leads keeps the slots of the faces it claimed over the session's own turn.
        let (hub, at) = hub_stating(&sim, becoming_config(), |policy| {
            let leads = policy.select_concurrent_reads(ConcurrentReads::On);
            assert_eq!(leads.is_ok(), cfg!(feature = "concurrent-reads"));
        });
        let at_hub = hearing(&hub, KEY);
        hub.takes.lends_no_slot.store(true, Ordering::Relaxed);
        let c = client_beside(&sim, at);
        sim.turns_until("C to be up on the hub", || {
            hub.faces_up() == 1 && c.established()
        });
        c.push(KEY, b"of a client");
        assert!(!hub.router_made(), "CONTROL: no node yet");
        hub.takes.lends_no_slot.store(false, Ordering::Relaxed);
        // Told before each turn, as a channel no read empties says so after each step of its link.
        sim.turns_with_time(1, "the hub to become a node", || {
            let made = hub.router_made();
            if !made {
                hub.tell_input_held(true);
            }
            made
        });
        sim.turns_until("the hub to hear C", || heard(&at_hub).len() == 1);
    });
}

/// How a client's session with the node ends.
#[cfg(all(
    feature = "interest-answer",
    feature = "query",
    feature = "queryable",
    feature = "local-queryable"
))]
#[derive(Clone, Copy, Debug)]
enum End {
    /// By its Close.
    Closed,
    /// By its lease, the client silent.
    Silent,
    /// With its link.
    Lost,
}

/// A client that asked the node for the subscribers and the queryables to come is told the end of
/// those another client declared as that client's session ends, each once and by the id it was told
/// it by, whether the session closed, fell silent past its lease or lost its link. Turned red by a
/// node that lets go of a face's declarations untold (`OnTables::withdraw_held` in
/// `wz_router_core::router_forward` without its `untell`), or by an end the router is not told of.
#[cfg(all(
    feature = "interest-answer",
    feature = "query",
    feature = "queryable",
    feature = "local-queryable"
))]
#[test]
fn what_a_client_declared_is_taken_back_however_its_session_ends() {
    use wz_session_core::interest_build::InterestKinds;
    use wz_session_core::session_actions::InterestAsk;
    each_seed(|seed| {
        for end in [End::Closed, End::Silent, End::Lost] {
            let sim = Sim::new(seed);
            let (hub, at) = becoming_hub(&sim);
            let asks = client_beside(&sim, at);
            let goes =
                sim.tcp_stand_in_dialling_with(host(6), at, 0xe5, WhatAmI::Client, CatchAll::None);
            sim.turns_until("both clients to be up on the hub", || {
                hub.faces_up() == 2 && asks.established() && goes.established()
            });
            sim.turns_to_rest();
            assert!(hub.router_made(), "CONTROL: the hub is a node");
            let ask = InterestAsk {
                kinds: InterestKinds::SUBSCRIBERS | InterestKinds::QUERYABLES,
                current: true,
                future: true,
                aggregate: false,
            };
            asks.send(Command::Ask(9, ask, "demo/left/**"));
            goes.send(Command::DeclareSubscriber(1, "demo/left/s"));
            goes.send(Command::DeclareQueryable(2, "demo/left/q", true));
            sim.turns_to_rest();
            let told = asks.seen(|seen| (seen.subscribers.clone(), seen.queryables.clone()));
            assert_eq!((told.0.len(), told.1.len()), (1, 1), "CONTROL, {end:?}");
            let gone = || {
                asks.seen(|seen| {
                    let queryables = seen.undeclared_queryables.clone();
                    (seen.undeclared_subscribers.clone(), queryables)
                })
            };
            assert_eq!(gone(), (vec![], vec![]), "CONTROL, {end:?}");
            match end {
                End::Closed => goes.send(Command::Close),
                End::Silent => goes.freeze(),
                End::Lost => {
                    let dialled = sim.dialled_from(host(6), at);
                    sim.end_stream_at(dialled.expect("the client dialled the hub"));
                }
            }
            sim.turns_with_time(100, "the node to let the client go", || hub.faces_up() == 1);
            sim.turns_to_rest();
            assert_eq!(gone(), told, "{end:?}");
        }
    });
}

/// What a peer was told of the hub before its first client came is not told it again, and is
/// withdrawn as the hub undeclares it, under the ids it was told it under; what the hub declares
/// after is told it once; and the end of the initial declarations once. Turned red by faces the
/// router holds as new ones (`FaceRouter::take_over`: A is told each again), or by a router told
/// nothing of what the session told (`EngineState::held_by_peer`).
#[cfg(feature = "liveliness")]
#[test]
fn what_a_peer_was_told_before_the_first_client_is_told_it_once() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (hub, at) = becoming_hub(&sim);
        let (_, early) = hearing_from(&hub, "demo/early", Locality::Any);
        let _ = hearing(&hub, "demo/kept");
        let alive = super::routed_tokens::token(&hub, "demo/alive/early");
        let a = peer_beside(&sim, &hub, at);
        let before = held_subscribers(&a);
        assert_eq!(before.len(), 2, "CONTROL: the session told A both");
        let c = client_beside(&sim, at);
        sim.turns_until("the hub to be a node", || hub.links_routed() == 2);
        sim.turns_to_rest();
        assert_eq!(held_subscribers(&a), before, "A is told neither again");
        assert_eq!(a.seen(|seen| seen.tokens.len()), 1, "nor the token");
        let ends = |node: &StandIn| node.seen(|seen| seen.initial_finals.len());
        assert_eq!(ends(&a), 1, "the end is told once");
        assert!(ends(&c) <= 1, "and to a client once at the most");
        let _ = hearing(&hub, "demo/late");
        sim.turns_to_rest();
        assert_eq!(held_subscribers(&a).len(), 3, "what comes after is told");
        assert_eq!(
            hub.undeclare_entity(early),
            wz_capi_port::Retraction::Retracted
        );
        assert_eq!(
            hub.undeclare_entity(alive),
            wz_capi_port::Retraction::Retracted
        );
        sim.turns_to_rest();
        assert_eq!(held_subscribers(&a).len(), 2, "the early one is withdrawn");
        assert!(a.seen(|seen| seen.tokens.is_empty()), "and the token");
    });
}

/// The hub on [`hub_config`], which tells a client the subscribers it asked for alone (its policy
/// `interest-answer` on), and its address.
#[cfg(feature = "interest-answer")]
fn telling_as_asked(sim: &Sim) -> (HandedSession, SocketAddr) {
    answering_hub(sim, hub_config())
}

/// A node answers a reply whose own bytes cannot be written as its session's `unwritable-reply`
/// says, though its router writes it: under `refuse` its queryable is refused it and the client reads
/// an Err that says the answer was cut, under `answer-err` the queryable is answered as sent and the
/// client reads the Err of the reply. The CONTROL is the reply made before it. Turned red by a router that drops the
/// reply and answers its queryable as sent whatever the policy
/// (`OnTables::send_queryable_reply`).
#[cfg(feature = "queryable")]
#[test]
fn a_node_answers_an_unwritable_reply_as_its_policy_says() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use wz_session_core::policy::UnwritableReply;
    use wz_session_core::query_sink::{AnswerParts, ReplyError};
    use wz_session_core::reply_stage::ReplyParts;
    for value in [UnwritableReply::Refuse, UnwritableReply::AnswerErr] {
        each_seed(|seed| {
            let sim = Sim::new(seed);
            let (hub, at) = hub_stating(&sim, becoming_config(), |policy| {
                policy
                    .select_unwritable_reply(value)
                    .expect("the test build holds both values");
            });
            let (answered, sent) = match value {
                UnwritableReply::Refuse => (
                    Err(ReplyError::Unwritable),
                    vec![None, Some(ReplyParts::CUT_PAYLOAD.to_vec())],
                ),
                UnwritableReply::AnswerErr => (
                    Ok(()),
                    vec![None, Some(ReplyParts::UNWRITABLE_PAYLOAD.to_vec())],
                ),
            };
            // The replies answered to their queryable as they are to be: the written one as sent,
            // the other as the policy says.
            let as_said = Arc::new(AtomicUsize::new(0));
            let counted = as_said.clone();
            let schema = "s".repeat(300);
            hub.declare_entity_on_wire(
                "demo/unwritable/**",
                WireKey::literal(),
                None,
                wz_capi_port::ListenerAsk::queryable(
                    Locality::Any,
                    false,
                    false,
                    crate::tests::answering(hub.holder(), move |query, out| {
                        let key = query.keyexpr;
                        let written = out.send(AnswerParts::keyed(key, b"written"));
                        let unwritable = out.send(AnswerParts::keyed_encoded_parts(
                            key,
                            b"answer",
                            (5 << 1) | 1,
                            Some(&schema),
                        ));
                        counted.fetch_add(
                            usize::from(written == Ok(())) + usize::from(unwritable == answered),
                            Ordering::SeqCst,
                        );
                    }),
                ),
            )
            .expect("the engine has queryables in this build");
            let c = client_beside(&sim, at);
            sim.turns_until("the hub to become a node", || {
                hub.router_gated_faces().is_some() && c.established()
            });
            c.send(Command::Query(44, "demo/unwritable/a"));
            sim.turns_until("the end of the query", || {
                c.seen(|seen| seen.answers.contains(&"final"))
            });
            assert_eq!(as_said.load(Ordering::SeqCst), 2, "{value:?}");
            assert_eq!(c.seen(|seen| seen.responses.clone()), sent, "{value:?}");
        });
    }
}

/// A peer that answers once what is asked again under an id whose answer is not done
/// (`repeated-current-interest`) becomes a node with its first client, and the node answers so:
/// of two Interests of one id in a frame, the same one is answered once and one of another key
/// is answered as the last, where a node under `answer-each` answers each. The client is sent
/// what the peer beside it declared. Turned red by a router that answers each as it reads it
/// (`PutOffAnswers` of `wz_router_core::router_forward`).
#[cfg(all(
    feature = "std",
    feature = "interest-answer",
    feature = "query",
    feature = "queryable",
    feature = "push",
    debug_assertions,
    wz_place_waits
))]
#[test]
fn a_node_answers_an_id_asked_twice_in_a_frame_as_its_policy_says() {
    use wz_session_core::policy::RepeatedCurrentInterest;
    const SAME: u64 = 41;
    const OTHER: u64 = 43;
    for value in [
        RepeatedCurrentInterest::AnswerEach,
        RepeatedCurrentInterest::AnswerOnce,
    ] {
        each_seed(|seed| {
            let sim = Sim::new(seed);
            let (hub, at) = hub_stating(&sim, becoming_config(), |policy| {
                policy
                    .select_repeated_current_interest(value)
                    .expect("a test build admits either value");
            });
            let _a = peer_beside(&sim, &hub, at);
            let c = client_beside(&sim, at);
            sim.turns_until("C to be up on the hub", || {
                hub.faces_up() == 2 && c.established()
            });
            sim.turns_to_rest();
            c.send(Command::AskInFrame(vec![(SAME, KEY), (SAME, KEY)]));
            c.send(Command::AskInFrame(vec![
                (OTHER, "none/of/it"),
                (OTHER, KEY),
            ]));
            sim.turns_to_rest();
            let answered = |id: u64| {
                c.seen(|seen| {
                    let count = |of: &[u64]| of.iter().filter(|asked| **asked == id).count();
                    (
                        count(&seen.subscriber_answers),
                        count(&seen.interest_finals),
                    )
                })
            };
            let (same, other) = match value {
                RepeatedCurrentInterest::AnswerEach => ((2, 2), (1, 2)),
                RepeatedCurrentInterest::AnswerOnce => ((1, 1), (1, 1)),
            };
            assert_eq!(answered(SAME), same, "{value:?}: the same twice");
            assert_eq!(answered(OTHER), other, "{value:?}: another key");
        });
    }
}

/// The client that has the hub become a node is told as the hub's `interest-answer` says: under
/// `off` the subscriber A holds as it comes, and A's next as A declares it, with no answer to what
/// it asks; under `on` nothing before it asks, and then what it asked for alone. The hub's session
/// ended its own push to the client before there was a node (`initial-push-remote`), and the node
/// ends it no second time. What it puts reaches A under either. Turned red by a node
/// that answers whatever the policy says (`OnTables::answers_interests` of wz-router-core).
#[cfg(feature = "interest-answer")]
#[test]
fn a_client_is_told_unasked_what_its_node_answers_no_interest_for() {
    use wz_session_core::interest_build::InterestKinds;
    use wz_session_core::policy::InterestAnswer;
    const ASKED: u64 = 47;
    for value in [InterestAnswer::Off, InterestAnswer::On] {
        each_seed(|seed| {
            let sim = Sim::new(seed);
            let (hub, at) = hub_stating(&sim, becoming_config(), |policy| {
                policy
                    .select_interest_answer(value)
                    .expect("the build carries the answer");
            });
            let a = peer_beside(&sim, &hub, at);
            let c = client_beside(&sim, at);
            sim.turns_until("C to be up on the hub", || {
                hub.faces_up() == 2 && c.established()
            });
            sim.turns_to_rest();
            let unasked = value == InterestAnswer::Off;
            let held = usize::from(unasked);
            assert_eq!(held_subscribers(&c).len(), held, "{value:?}: as it came");
            let ends = c.seen(|seen| seen.initial_finals.len());
            assert_eq!(ends, 1, "{value:?}: one end of the initial interest");

            c.send(Command::Ask(
                ASKED,
                wz_session_core::session_actions::InterestAsk {
                    kinds: InterestKinds::SUBSCRIBERS,
                    current: true,
                    future: true,
                    aggregate: false,
                },
                KEY,
            ));
            sim.turns_to_rest();
            assert_eq!(held_subscribers(&c).len(), 1, "{value:?}: as it asked");
            let answered = c.seen(|seen| seen.interest_finals.contains(&ASKED));
            assert_eq!(answered, !unasked, "{value:?}: answered");

            a.send(Command::DeclareSubscriber(2, "demo/later"));
            sim.turns_to_rest();
            assert_eq!(held_subscribers(&c).len(), 1 + held, "{value:?}: later");
            c.push(KEY, b"of a client");
            sim.turns_to_rest();
            assert_eq!(times(&a, b"of a client"), 1, "{value:?}: the hub routes");
        });
    }
}

/// What the hub puts once it routes reaches a peer that declared nothing on the key under
/// `write-filter-scope = off`, and none under `session`; a client's put on it goes on under
/// neither. Turned red by a router that sends its own puts where the key is declared alone whatever
/// the scope says (`FaceRouter::writes_to_every_node` of wz-router-core).
#[test]
fn a_nodes_own_puts_go_where_its_write_filter_scope_says() {
    use wz_session_core::policy::WriteFilterScope;
    const UNDECLARED: &str = "demo/undeclared";
    for (scope, reached) in [(WriteFilterScope::Off, 1), (WriteFilterScope::Session, 0)] {
        each_seed(|seed| {
            let sim = Sim::new(seed);
            let (hub, at) = hub_stating(&sim, becoming_config(), |policy| {
                policy
                    .select_write_filter_scope(scope)
                    .expect("the build carries every scope");
            });
            let a = peer_beside(&sim, &hub, at);
            let c = client_beside(&sim, at);
            sim.turns_until("C to be up on the hub", || {
                hub.faces_up() == 2 && c.established()
            });
            c.push(KEY, b"of a client");
            c.push(UNDECLARED, b"undeclared, of a client");
            sim.turns_to_rest();
            assert_eq!(times(&a, b"of a client"), 1, "{scope:?}: the hub routes");
            assert_eq!(times(&a, b"undeclared, of a client"), 0, "{scope:?}");
            let options = PublishOptions::put().with_locality(Locality::Remote);
            hub.publish_on_wire_all(UNDECLARED, &WireKey::literal(), b"of the hub", &options)
                .expect("a put of the hub");
            sim.turns_to_rest();
            let heard = [&a, &c].map(|node| times(node, b"of the hub"));
            assert_eq!(heard, [reached, reached], "{scope:?}");
        });
    }
}

/// A client's put is passed on by the node its hub becomes where the key is of the hub's closed key
/// set and by every open one; a closed one that holds no set drops it and counts it, and tells the
/// client no subscriber on that key, as no message it takes reaches one. The put is made
/// once the hub routes both links. Turned red by a hub whose router is not handed the set the session holds
/// (`Session::router_of`), or by a router that asks no set of a sample (`TakenKeys::takes`) or of
/// what a face declares (`TakenKeys::admits_declared`).
#[cfg(all(feature = "key-set-closed", feature = "interest-answer"))]
#[test]
fn a_node_passes_on_what_its_key_set_takes() {
    use crate::open_source::OpenSource;
    use wz_session_core::key_catalogue::KeyCatalogue;
    use wz_session_core::policy::{InterestAnswer, KeySet};
    // One key and no entity on it: a key's cells are one more than the kinds an entity is of.
    const SET: KeyCatalogue<'static> =
        match KeyCatalogue::try_new(KEY, &[KEY.len() as u32], &[0; 6], &[], &[]) {
            Ok(set) => set,
            Err(_) => panic!("the set is a table"),
        };
    for (key_set, set, passed) in [
        (KeySet::Closed, Some(SET), 1),
        (KeySet::Closed, None, 0),
        (KeySet::Open, None, 1),
    ] {
        each_seed(|seed| {
            let sim = Sim::new(seed);
            let config = becoming_config();
            let mut policy = crate::engine::resolve_policy(&config);
            // Told unasked, the client hears A's subscriber with no Interest of its own.
            policy
                .select_interest_answer(InterestAnswer::Off)
                .expect("every build has a session that answers none");
            policy
                .select_key_set(key_set)
                .expect("the build carries both values");
            let storage = crate::arena::OpenStorage {
                memory: crate::arena::AnyMemory::of(&crate::arena::AllocatorMemory),
                plan: crate::arena::PlanFrom::config(),
            };
            let prepared = config.open_with(|input| {
                crate::Session::prepare_at(
                    crate::MadeLinks(sim.ip_links(hub_host())),
                    sim.clock(),
                    sim.entropy_on(hub_host()),
                    input.written_at(&mut core::mem::MaybeUninit::uninit()),
                    &policy,
                    crate::OpenKeyIds::none(),
                    storage,
                )
            });
            let mut prepared = prepared.expect("the hub is prepared");
            if let Some(set) = set {
                prepared.hold_key_set(set);
            }
            let engine = prepared.build().engine;
            let engine: crate::EngineHold<IpEngine> =
                crate::Session::open_assembled_until(engine, crate::OpenUntil::LinkUp)
                    .expect("the hub opens");
            crate::tests::sim::opened_on(&engine, hub_host());
            let (hub, at) = handed_hub(&sim, engine);
            let at = at.trim_start_matches("tcp/").parse().expect("an address");
            let a = peer_beside(&sim, &hub, at);
            let c = client_beside(&sim, at);
            sim.turns_until("C to be up on the hub", || {
                hub.faces_up() == 2 && c.established()
            });
            sim.turns_until("the hub to be a node", || hub.links_routed() == 2);
            c.push(KEY, b"of a client");
            sim.turns_to_rest();
            let case = format!("{key_set:?}, a set: {}", set.is_some());
            assert_eq!(times(&a, b"of a client"), passed, "{case}");
            assert_eq!(held_subscribers(&c).len(), passed, "{case}: told of");
            let dropped = hub.router_dropped_outside_key_set();
            assert_eq!(dropped, Some(1 - passed), "{case}: dropped");
        });
    }
}

/// The replies a node's own queryable makes to a client's query leave in the frame of the query's
/// Final under `query-replies-with-final` on, and each in a frame of its own under it off, in the
/// order they were made; a query asked after is answered so too, the hold of the first having
/// ended with it. Turned red by a hold ended before the query's last hold is let go of
/// (`AnswersRouted::end_with_replies`).
#[cfg(all(feature = "queryable", feature = "query-replies-with-final"))]
#[test]
fn a_nodes_replies_leave_with_their_final_as_its_policy_says() {
    use wz_session_core::policy::QueryRepliesWithFinal;
    use wz_session_core::query_sink::AnswerParts;
    for value in [QueryRepliesWithFinal::Off, QueryRepliesWithFinal::On] {
        each_seed(|seed| {
            let sim = Sim::new(seed);
            // A session's queue reads the policy as its links are made (`TxQueueConf::of_snapshot`).
            let config = becoming_config().with(|config| CoopConfig {
                tx_queue: wz_session_core::session_init_params::TxQueueConf {
                    replies_with_final: value == QueryRepliesWithFinal::On,
                    ..config.tx_queue
                },
                ..config
            });
            let (hub, at) = hub_stating(&sim, config, |policy| {
                policy
                    .select_query_replies_with_final(value)
                    .expect("a build carrying the capability admits either value");
            });
            hub.declare_entity_on_wire(
                "demo/two/**",
                WireKey::literal(),
                None,
                wz_capi_port::ListenerAsk::queryable(
                    Locality::Any,
                    false,
                    false,
                    crate::tests::answering(hub.holder(), |query, out| {
                        for payload in [b"one", b"two"] {
                            out.send(AnswerParts::keyed(query.keyexpr, payload))
                                .expect("a reply on the query's own key");
                        }
                    }),
                ),
            )
            .expect("the engine has queryables in this build");
            let a = peer_beside(&sim, &hub, at);
            let c = client_beside(&sim, at);
            sim.turns_until("C to be up on the hub", || {
                hub.faces_up() == 2 && c.established()
            });
            c.push(KEY, b"of a client");
            sim.turns_to_rest();
            assert_eq!(times(&a, b"of a client"), 1, "{value:?}: the hub routes");
            for rid in [51, 52] {
                c.send(Command::Query(rid, "demo/two/a"));
                sim.turns_to_rest();
                let (kinds, frames) = c.seen(|seen| {
                    let of = || {
                        seen.answer_ids
                            .iter()
                            .enumerate()
                            .filter(|(_, id)| **id == rid)
                    };
                    let kinds: Vec<_> = of().map(|(at, _)| seen.answers[at]).collect();
                    let mut frames: Vec<_> = of().map(|(at, _)| seen.answer_sns[at]).collect();
                    frames.dedup();
                    (kinds, frames.len())
                });
                assert_eq!(kinds, ["reply", "reply", "final"], "{value:?}");
                let held = value == QueryRepliesWithFinal::On;
                assert_eq!(frames, if held { 1 } else { 3 }, "{value:?}");
            }
        });
    }
}

/// The client that has the hub become a node asked for no subscriber. Where its link is sent no end
/// of a push it is told of none and of the end of none; where it is, it is told the subscriber
/// ahead of that end and once, and that it went when it goes: a peer that reads the end of one it
/// never held closes its session (`vendor/zenoh-pico/src/session/interest.c` @
/// `if (prev_decl == NULL) {`). The CONTROL is A, a peer, told it once by the session and told it
/// went as it goes. Turned red by a client's subscribers handed to the router as told where they
/// were not, or left out where they were (`EngineState::held_by_peer`).
#[cfg(feature = "interest-answer")]
#[test]
fn a_client_that_asked_nothing_is_told_the_end_of_what_it_was_told_alone() {
    for (initial_final, pushed) in [
        (crate::InitialFinal::NO_LINK, 0),
        (crate::InitialFinal::EVERY_PEER_LINK, 1),
    ] {
        each_seed(|seed| {
            let sim = Sim::new(seed);
            let config = becoming_config().with(|config| CoopConfig {
                initial_final,
                ..config
            });
            let (hub, at) = answering_hub(&sim, config);
            let (_, heard) = hearing_from(&hub, "demo/heard", Locality::Any);
            let a = peer_beside(&sim, &hub, at);
            let c = client_beside(&sim, at);
            sim.turns_until("the hub to be a node", || hub.links_routed() == 2);
            sim.turns_to_rest();
            assert_eq!(held_subscribers(&a).len(), 1, "CONTROL: A holds it");
            assert_eq!(held_subscribers(&c).len(), pushed);
            assert_eq!(
                hub.undeclare_entity(heard),
                wz_capi_port::Retraction::Retracted
            );
            sim.turns_to_rest();
            assert_eq!(held_subscribers(&a), Vec::<u64>::new(), "CONTROL");
            assert_eq!(held_subscribers(&c), Vec::<u64>::new());
        });
    }
}

/// Ask the hub, once `c` is up with it, for its subscribers on `key` as `c`: those declared later,
/// those held too where `current`, by one declaration where `aggregate`.
#[cfg(feature = "interest-answer")]
fn asked_by(
    sim: &Sim,
    hub: &IpEngine,
    c: &StandIn,
    key: &'static str,
    (current, aggregate): (bool, bool),
) {
    sim.turns_until("C to be up on the hub", || {
        hub.faces_up() == 1 && c.established()
    });
    c.send(Command::Ask(
        7,
        wz_session_core::session_actions::InterestAsk {
            kinds: wz_session_core::interest_build::InterestKinds::SUBSCRIBERS,
            current,
            future: true,
            aggregate,
        },
        key,
    ));
    sim.turns_to_rest();
}

/// A client that asked for the hub's subscribers before the hub routed is told the end of what the
/// session told it, a subscriber or the one its aggregated Interest is answered by, and of nothing
/// else: it holds each once, and none once the hub undeclares it. The CONTROL is that the session
/// told it what it asked for, and not the subscriber beside it. Turned red by what was not asked
/// handed to the router as told, or by an aggregate the client holds left out
/// (`EngineState::held_by_peer`).
#[cfg(feature = "interest-answer")]
#[test]
fn a_client_is_told_the_end_of_what_it_asked_for_alone() {
    for aggregate in [false, true] {
        each_seed(|seed| {
            let sim = Sim::new(seed);
            let (hub, at) = telling_as_asked(&sim);
            let (_, asked) = hearing_from(&hub, "demo/asked", Locality::Any);
            let _ = hearing(&hub, "demo/beside");
            let c = client_beside(&sim, at);
            asked_by(&sim, &hub, &c, "demo/asked", (true, aggregate));
            assert_eq!(held_subscribers(&c).len(), 1, "CONTROL: told as it asked");
            assert_eq!(hub.route_faces(), 1, "the router holds the face");
            sim.turns_to_rest();
            assert_eq!(held_subscribers(&c).len(), 1, "it holds the one still");
            assert_eq!(
                hub.undeclare_entity(asked),
                wz_capi_port::Retraction::Retracted
            );
            sim.turns_to_rest();
            assert_eq!(held_subscribers(&c), Vec::<u64>::new(), "and none after");
        });
    }
}

/// A client that asked for the subscribers declared later alone is told none held as it asked, by
/// the session, and its end neither: a peer that reads the end of one it never held closes its
/// session (`vendor/zenoh-pico/src/session/interest.c` @ `if (prev_decl == NULL) {`). Once the hub
/// is a node, whose router tells what stands to each Interest it holds, the client holds each once
/// and none once the hub undeclares them. The CONTROL is the subscriber declared after, told and
/// its end. Turned red by the end of the one held (`replay::tell_asked`), or by it
/// handed to the router as told (`EngineState::held_by_peer`).
#[cfg(feature = "interest-answer")]
#[test]
fn a_client_is_told_no_end_of_what_was_held_before_it_asked() {
    for routes in [false, true] {
        each_seed(|seed| {
            let sim = Sim::new(seed);
            let (hub, at) = telling_as_asked(&sim);
            let (_, early) = hearing_from(&hub, "demo/early", Locality::Any);
            let c = client_beside(&sim, at);
            asked_by(&sim, &hub, &c, "demo/**", (false, false));
            assert_eq!(held_subscribers(&c), Vec::<u64>::new(), "none held is told");
            let (_, late) = hearing_from(&hub, "demo/late", Locality::Any);
            sim.turns_to_rest();
            assert_eq!(held_subscribers(&c).len(), 1, "CONTROL: the later one");
            if routes {
                assert_eq!(hub.route_faces(), 1, "the router holds the face");
                sim.turns_to_rest();
            }
            for gone in [early, late] {
                assert_eq!(
                    hub.undeclare_entity(gone),
                    wz_capi_port::Retraction::Retracted
                );
                sim.turns_to_rest();
            }
            assert_eq!(held_subscribers(&c), Vec::<u64>::new(), "routes {routes}");
        });
    }
}

/// A subscriber undeclared while a client's link has no room, its end owed still as the hub
/// becomes a node, is ended at the client once by the router. The CONTROL is that the client held
/// it and read no end before the room came back. Turned red by an entity that went left out of
/// what the router goes on from (`EngineState::held_by_peer`).
#[cfg(feature = "interest-answer")]
#[test]
fn an_end_the_session_owed_a_client_is_told_by_the_router() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (hub, at) = telling_as_asked(&sim);
        let (_, asked) = hearing_from(&hub, "demo/asked", Locality::Any);
        let c = client_beside(&sim, at);
        asked_by(&sim, &hub, &c, "demo/**", (true, false));
        assert_eq!(held_subscribers(&c).len(), 1, "CONTROL: told as it asked");
        let from = sim.dialled_from(host(4), at).expect("C dialled the hub");
        sim.withhold_room(from);
        assert_eq!(
            hub.undeclare_entity(asked),
            wz_capi_port::Retraction::Retracted
        );
        assert_eq!(held_subscribers(&c).len(), 1, "CONTROL: its end is owed");
        assert_eq!(hub.route_faces(), 1, "the router holds the face");
        super::super::sim::room_again(from);
        sim.turns_to_rest();
        assert_eq!(held_subscribers(&c), Vec::<u64>::new(), "ended once");
    });
}

/// A key the session declared to a peer stays that peer's name for it once the hub is a node, for
/// the peer up before it and for the client that has it become one: a put that names it by the
/// hub's id reaches the hub, and a get is answered. The CONTROL is that each was told the id by the
/// session. Turned red by a router not told the names (`EngineState::held_by_peer` without the key
/// expressions, `Face::key_spaces` without them: the put is dropped, the get ends with no answer).
#[cfg(all(feature = "queryable", feature = "query"))]
#[test]
fn a_key_told_before_the_first_client_names_it_after() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (hub, at) = becoming_hub(&sim);
        let key = "demo/asked/named";
        let hold = wz_capi_port::SessionApi::acquire_keyexpr(&*hub, key).expect("room for the key");
        let id = crate::tests::held_mapping(&hold);
        let _answers = super::routed_queries::answering_as(&hub, "named", Locality::Any);
        let at_hub = hearing(&hub, key);
        let a = peer_beside(&sim, &hub, at);
        let c = client_beside(&sim, at);
        sim.turns_until("the hub to be a node", || hub.links_routed() == 2);
        sim.turns_to_rest();
        for (node, rid) in [(&a, 5), (&c, 6)] {
            let told = node.seen(|seen| seen.keyexprs.contains(&u64::from(id)));
            assert!(told, "CONTROL: the session told it the key's id");
            node.send(Command::PushReceiverAlias(id, b"by its id"));
            node.send(Command::QueryReceiverAlias(rid, id));
            sim.turns_until("the query to end", || {
                node.seen(|seen| seen.answers.last() == Some(&"final"))
            });
            let answers = node.seen(|seen| (seen.answers.clone(), seen.answer_ids.clone()));
            assert_eq!(answers, (vec!["reply", "final"], vec![rid, rid]));
        }
        assert_eq!(heard(&at_hub).len(), 2, "and the hub hears each put");
    });
}

/// What a get of the hub's was answered, and whether it ended.
#[cfg(feature = "query")]
type Answered = Arc<Mutex<(Vec<String>, bool)>>;

/// A get of `hub` on `key` of `what`, what it is answered recorded.
#[cfg(feature = "query")]
fn asking(hub: &IpEngine, key: &str, what: wz_capi_port::GetOf<'_>) -> Answered {
    use wz_session_core::reply_sink::ReplyRef;
    struct End(Answered);
    impl Drop for End {
        fn drop(&mut self) {
            self.0.lock().1 = true;
        }
    }
    let answered = Answered::default();
    let end = End(answered.clone());
    hub.issue_get(
        &wz_capi_port::GetOrder::plain(key, &WireKey::literal(), what),
        None,
        wz_capi_port::ReplyCallback::shared(move |reply: &ReplyRef<'_>| {
            let mut answered = end.0.lock();
            answered.0.push(reply.keyexpr.to_owned());
        }),
    )
    .expect("the engine asks a get");
    answered
}

/// A query the hub asked A before its first client came is answered after it, once, and ends with
/// A's Final, long before its deadline. Turned red by a router not told of it
/// (`Session::move_gets`): A's reply reaches no get.
#[cfg(feature = "query")]
#[test]
fn a_query_out_as_the_first_client_comes_is_answered_and_ends() {
    a_query_out_is_answered_as_the_first_client_comes(becoming_config);
}

/// A column's get the hub had no room to ask A before its first client came waits for that room after it,
/// and is told of it: the router is told of no question A never had. Turned red by the leg of a link with
/// no room moved to the router (`Session::move_gets`), whose Final then never comes.
#[cfg(all(wz_asks_again, feature = "push", feature = "queryable"))]
#[test]
fn a_columns_get_left_out_as_the_first_client_comes_is_told_of_the_room() {
    use crate::tests::unasked::{a_column, ended, of_a_column};
    use wz_capi_port::GetOutcome;
    use wz_session_core::publish_options::PublishOptions;
    use wz_session_core::session_init_params::TxQueueConf;
    each_seed(|seed| {
        // Each world's get has a tag of its own.
        let tag = seed;
        let sim = Sim::new(seed);
        let config = becoming_config().with(|config| CoopConfig {
            tx_queue: TxQueueConf {
                wait_before_close_us: 50_000,
                wait_before_drop_us: 50_000,
                no_progress_us: None,
                expiry_keeps_session: true,
                ..config.tx_queue
            },
            ..config
        });
        let (hub, at) = answering_hub(&sim, config);
        let _a = peer_beside(&sim, &hub, at);
        let column = a_column(&hub);
        sim.turns_to_rest();
        let from = sim.dialled_from(host(3), at).expect("A dialled");
        sim.withhold_room(from);
        let fill = || {
            let blocks = wz_session_core::qos::CongestionControl::Block;
            let options = PublishOptions::put().with_congestion_control(blocks);
            hub.publish_on_wire_all(KEY, &WireKey::literal(), &[b'f'; 512], &options)
        };
        let full = (0..4_096).any(|_| fill().is_err());
        assert!(full, "CONTROL: a put finds the link full");
        assert_eq!(
            of_a_column(&hub, &column, tag, 60_000),
            Ok(1),
            "seed {seed:#x}"
        );
        let _c = client_beside(&sim, at);
        sim.turns_until("the hub to be a node", || hub.links_routed() == 2);
        assert_eq!(ended(tag), None, "CONTROL: seed {seed:#x}: it waits");
        sim.give_room(from);
        sim.turns_with_time(1, "the get to end", || ended(tag).is_some());
        assert_eq!(ended(tag), Some(GetOutcome::UNASKED), "seed {seed:#x}");
    });
}

/// The same of a hub whose links agree on request ids of eight bits, where a query's id is not the
/// one its row makes. Turned red by a router told the row's (`Session::move_gets` by
/// `request_of`): A's reply reaches no get.
#[cfg(all(feature = "query", feature = "handshake-offer"))]
#[test]
fn a_query_out_under_a_narrow_id_as_the_first_client_comes_is_answered_and_ends() {
    a_query_out_is_answered_as_the_first_client_comes(|| {
        becoming_config().asking(|asks| crate::OpenAsks {
            handshake_offer: Some(
                crate::SessionHandshakeOffer::new()
                    .with_req_id_res(0)
                    .expect("a level the build carries"),
            ),
            ..asks
        })
    });
}

/// A query a hub on `config` asked A before its first client came, answered and ended after it.
#[cfg(feature = "query")]
fn a_query_out_is_answered_as_the_first_client_comes(config: impl Fn() -> crate::tests::Stated) {
    use wz_session_core::query_options::QueryOptions;
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (hub, at) = answering_hub(&sim, config());
        let a = peer_beside(&sim, &hub, at);
        a.send(Command::Silence);
        sim.turns_to_rest();
        let get = asking(
            &hub,
            "demo/asked",
            wz_capi_port::GetOf::Query(QueryOptions::get().with_timeout_ms(60_000).ask()),
        );
        let asked = || a.seen(|seen| seen.request_ids.last().copied());
        sim.turns_until("A to hold the query", || asked().is_some());
        let _c = client_beside(&sim, at);
        sim.turns_until("the hub to be a node", || hub.links_routed() == 2);
        assert_eq!(*get.lock(), (vec![], false), "CONTROL: not yet");
        let rid = asked().expect("A holds the query");
        a.send(Command::ReplyBatch(rid, "demo/asked", 1));
        a.send(Command::EndReplies(rid));
        sim.turns_until("the get to end", || get.lock().1);
        assert_eq!(get.lock().0, ["demo/asked"], "answered once");
    });
}

/// A liveliness get the hub asked A before its first client came is answered after it, once, and
/// ends. Turned red by a router not told of it (`Session::move_gets` without the snapshots'
/// case): the token A answers reaches no get, which ends by its deadline.
#[cfg(all(feature = "query", feature = "liveliness-get"))]
#[test]
fn a_liveliness_get_out_as_the_first_client_comes_is_answered_and_ends() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (hub, at) = becoming_hub(&sim);
        let a = peer_beside(&sim, &hub, at);
        a.send(Command::HoldToken(7, "demo/alive/a"));
        sim.turns_to_rest();
        a.freeze();
        let get = asking(&hub, "demo/alive/**", wz_capi_port::GetOf::tokens(60_000));
        let _c = client_beside(&sim, at);
        sim.turns_until("the hub to be a node", || hub.links_routed() == 2);
        assert_eq!(*get.lock(), (vec![], false), "CONTROL: not yet");
        a.thaw();
        sim.turns_until("the get to end", || get.lock().1);
        assert_eq!(get.lock().0, ["demo/alive/a"], "answered once");
    });
}

/// What the program does on another thread beside the turns that bring the first client up and make
/// the hub a node, in every order they meet in.
#[cfg(all(feature = "model", feature = "liveliness"))]
mod searches {
    use super::super::super::sim::{every_schedule, recorded_beside};
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use wz_host_sync::model::scope;
    use wz_host_sync::Parker;

    /// `beside` on a thread of its own while C comes up on `hub`, begun once C answered the hub's
    /// first message, the last the hub waits for before C is up; then the world at rest.
    fn as_the_first_client_comes(
        sim: &Sim,
        hub: &IpEngine,
        at: SocketAddr,
        beside: impl FnOnce() + Send,
    ) -> StandIn {
        sim.record_writes_from(hub_host());
        let answered = Arc::new(Parker::new());
        let mut since_the_hub_spoke = 0;
        sim.beside_stream_writes({
            let answered = Arc::clone(&answered);
            move || {
                if !recorded_beside().is_empty() {
                    since_the_hub_spoke += 1;
                }
                if since_the_hub_spoke == 2 {
                    answered.unpark();
                }
            }
        });
        let c = scope(|threads| {
            let doing = threads.spawn(move || {
                answered.park();
                beside();
            });
            let c = client_beside(sim, at);
            sim.turns_until("the hub to be a node", || hub.links_routed() == 2);
            doing.join();
            c
        });
        sim.turns_to_rest();
        c
    }

    /// A put beside the hub's becoming a node reaches A exactly once: it is the session's whole or
    /// the router's whole. The CONTROL is that among the schedules it was made before the router
    /// and after it. Turned red by a router set before the faces are its own (`Session::set_router`
    /// before `Session::hand_faces_over`: a put the router sends to no face), or by a put that asks
    /// twice who sends it.
    #[test]
    fn a_put_beside_the_first_client_reaches_a_peer_once() {
        let seen: Arc<[AtomicUsize; 2]> = Arc::default();
        let counted = Arc::clone(&seen);
        every_schedule(move |sim| {
            let (hub, at) = becoming_hub(sim);
            let hub: &IpEngine = &hub;
            let a = peer_beside(sim, hub, at);
            let counted = &counted;
            let _c = as_the_first_client_comes(sim, hub, at, move || {
                counted[usize::from(hub.router_made())].fetch_add(1, Ordering::Relaxed);
                put(hub, KEY, b"beside");
            });
            assert_eq!(times(&a, b"beside"), 1, "A hears the put once");
        });
        for (at, when) in ["before the router", "after it"].iter().enumerate() {
            assert!(
                seen[at].load(Ordering::Relaxed) > 0,
                "CONTROL: a schedule's put was made {when}"
            );
        }
    }

    /// What the program declares and undeclares beside the hub's becoming a node is told A once
    /// each, with nothing lost: A ends holding what stands and no more. The CONTROL is that among
    /// the schedules the declaration was made before the router and after it. Turned red by what is
    /// declared while the faces are taken over left untold (`Session::host_session_entities` read
    /// before the router is set), by the undeclared left held (its look at what stands left out, or
    /// `FaceRouter::settle`), or by the session telling a face as the router reads what it told
    /// (`EngineHalf::hushed` left out: A is told the new ones twice).
    #[test]
    fn what_is_declared_beside_the_first_client_is_told_a_peer_once() {
        let seen: Arc<[AtomicUsize; 2]> = Arc::default();
        let counted = Arc::clone(&seen);
        every_schedule(move |sim| {
            let (hub, at) = becoming_hub(sim);
            let hub: &IpEngine = &hub;
            let (_, gone) = hearing_from(hub, "demo/gone", Locality::Any);
            let _ = hearing(hub, "demo/kept");
            let a = peer_beside(sim, hub, at);
            assert_eq!(
                held_subscribers(&a).len(),
                2,
                "CONTROL: told by the session"
            );
            let counted = &counted;
            let _c = as_the_first_client_comes(sim, hub, at, move || {
                counted[usize::from(hub.router_made())].fetch_add(1, Ordering::Relaxed);
                let _ = hearing(hub, "demo/new");
                super::super::routed_tokens::token(hub, "demo/alive/new");
                let retracted = hub.undeclare_entity(gone);
                assert_eq!(retracted, wz_capi_port::Retraction::Retracted);
            });
            assert_eq!(
                held_subscribers(&a).len(),
                2,
                "A holds the kept and the new"
            );
            assert_eq!(a.seen(|seen| seen.undeclared_subscribers.len()), 1);
            let tokens = a.seen(|seen| seen.tokens.clone());
            assert_eq!(tokens.len(), 1, "the token is told once: {tokens:?}");
        });
        for (at, when) in ["before the router", "after it"].iter().enumerate() {
            assert!(
                seen[at].load(Ordering::Relaxed) > 0,
                "CONTROL: a schedule's declaration was made {when}"
            );
        }
    }
}
