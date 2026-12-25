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

/// The hub on [`becoming_config`], and the address it is bound to.
fn becoming_hub(sim: &Sim) -> (HandedSession, SocketAddr) {
    let (hub, at) = handed_hub(sim, sim.open_ip_on(hub_host(), becoming_config()));
    let at = at.trim_start_matches("tcp/").parse();
    (hub, at.expect("the hub's endpoint names its address"))
}

/// A peer that runs no engine, up on the hub at `at`, which declares a subscriber on [`KEY`].
fn peer_beside(sim: &Sim, hub: &IpEngine, at: SocketAddr) -> StandIn {
    let a = sim.tcp_stand_in_dialling_with(host(3), at, 0xb2, WhatAmI::Peer, CatchAll::Held);
    sim.turns_until("the hub to hold A", || {
        hub.faces_up() == 1 && a.established()
    });
    a.send(Command::DeclareSubscriber(1, KEY));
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
/// each told once: an id told twice fails here.
#[cfg(feature = "liveliness")]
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
            self.0.lock().unwrap().1 = true;
        }
    }
    let answered = Answered::default();
    let end = End(answered.clone());
    hub.issue_get(
        &wz_capi_port::GetOrder::plain(key, &WireKey::literal(), what),
        None,
        wz_capi_port::ReplyCallback::shared(move |reply: &ReplyRef<'_>| {
            let mut answered = end.0.lock().unwrap();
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
    use wz_session_core::query_options::QueryOptions;
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (hub, at) = becoming_hub(&sim);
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
        assert_eq!(*get.lock().unwrap(), (vec![], false), "CONTROL: not yet");
        let rid = asked().expect("A holds the query");
        a.send(Command::ReplyBatch(rid, "demo/asked", 1));
        a.send(Command::EndReplies(rid));
        sim.turns_until("the get to end", || get.lock().unwrap().1);
        assert_eq!(get.lock().unwrap().0, ["demo/asked"], "answered once");
    });
}

/// A liveliness get the hub asked A before its first client came is answered after it, once, and
/// ends. Turned red by a router not told of it (`Session::move_gets` without the snapshots'
/// case): the token A answers reaches no get, which ends by its deadline.
#[cfg(all(feature = "query", feature = "liveliness-get"))]
#[test]
fn a_liveliness_get_out_as_the_first_client_comes_is_answered_and_ends() {
    use wz_session_core::reply_sink::DeadlineTold;
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (hub, at) = becoming_hub(&sim);
        let a = peer_beside(&sim, &hub, at);
        a.send(Command::HoldToken(7, "demo/alive/a"));
        sim.turns_to_rest();
        a.freeze();
        let get = asking(
            &hub,
            "demo/alive/**",
            wz_capi_port::GetOf::tokens(60_000, DeadlineTold::Reply),
        );
        let _c = client_beside(&sim, at);
        sim.turns_until("the hub to be a node", || hub.links_routed() == 2);
        assert_eq!(*get.lock().unwrap(), (vec![], false), "CONTROL: not yet");
        a.thaw();
        sim.turns_until("the get to end", || get.lock().unwrap().1);
        assert_eq!(get.lock().unwrap().0, ["demo/alive/a"], "answered once");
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
