// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The open's handshake in the simulated world (`tests::sim`), read by the reads a program makes
//! (`Session::open_read`): the open returns once the dial role's face came up or rests, or
//! with why the session ended, and what the reads do meanwhile (a port's connection taken, a
//! record handed) is what they do after the open. Each test judges what the open came to.

use core::sync::atomic::Ordering;

use wz_runtime_coop::ClockSource;
use wz_session_core::transport_refusal::HandshakeLoss;

use super::sim::{answer_told_dials, DialPlan, Dials};
use super::sim::{each_seed, Sim};
use super::CatchAll;
use crate::{CoopConfig, EndpointAt, EndpointRefusal, OpenError, Refusal};

/// An open over a stand-in that answers its handshake returns with its link up, and waits for
/// nothing after the read that established it: with every wait at rest spending its bound of the
/// world's clock, the clock stands through the open. Turned red by an open that reads on past the
/// read that brought its link up: the stand-in, which declares nothing, sends nothing past its
/// OpenAck, so that read's wait finds the world at rest and spends its 10 s.
#[test]
fn an_open_returns_with_its_link_up_and_waits_for_nothing_after_it() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let _router = sim.stand_in(CatchAll::None);
        sim.spend_idle_waits();
        let start = sim.clock().now_us();
        let engine = sim.open(sim.config().with(|config| CoopConfig {
            idle_wait_ms: 10_000,
            ..config
        }));
        assert_eq!(engine.faces_up(), 1, "the open returns with its link up");
        assert_eq!(
            sim.clock().now_us() - start,
            0,
            "a wait of the open spent its bound of the world's clock"
        );
    });
}

/// An open whose dial the network answers while the open waits reads the answer as that wait
/// ends: the dial names its answer to the wait (`PendingDial::answer_wait`), so with every wait at
/// rest spending its bound of the world's clock, the clock stands through the open. The CONTROL is
/// the one dial the open began. Turned red by a wait that leaves the dial's answer out
/// (`LinkSupervisor::put_session_waits`), which spends the dial's paced look of the clock before the open
/// asks the dial again: on a clock the program moves, which stands while the program waits in its
/// open, that open waits for good.
#[test]
fn an_open_reads_a_dial_answered_inside_its_wait_with_no_time_spent() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let _router = sim.stand_in(CatchAll::None);
        let dials = Dials::new();
        dials.plan(DialPlan::MadeWhenTold);
        sim.spend_idle_waits();
        let begun = dials.clone();
        sim.beside_idle_wait(move || begun.count() >= 1, answer_told_dials);
        let start = sim.clock().now_us();
        let engine = sim.open_dialling(sim.config(), &dials);
        assert_eq!(dials.count(), 1, "CONTROL: the open began one dial");
        assert_eq!(engine.faces_up(), 1, "the open returns with its link up");
        assert_eq!(
            sim.clock().now_us() - start,
            0,
            "a wait of the open spent the clock before the dial's answer was read"
        );
    });
}

/// An open whose handshake no one answers ends, once its time is over, with the refusal of the
/// endpoint it dialled, as the look that ended the session read it: the reads that waited for the
/// handshake hand the open why. CONTROL: the open waited out its time. Turned red by a look that
/// ends the session and keeps no reason (`EngineHalf::ended_by`), which the open answers as no
/// endpoint.
#[test]
fn an_open_no_one_answers_ends_with_the_refusal_of_its_endpoint() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        router.freeze();
        sim.spend_idle_waits();
        let config = sim.config();
        let policy = crate::engine::resolve_policy(&config);
        let refused = crate::Session::<_, _>::open_stated_under(
            sim.links(),
            sim.clock(),
            sim.entropy(),
            config,
            policy,
        )
        .err();
        assert!(
            sim.clock().now_us() >= 5_000_000,
            "CONTROL: the open waited out its time of 5 s"
        );
        assert!(
            matches!(
                &refused,
                Some(OpenError::Unreachable(refusal)) if refusal.endpoint == EndpointAt::Dial(0)
            ),
            "the open ends with its endpoint's refusal: {refused:?}"
        );
    });
}

/// An open whose handshake no one answers is told so however late the read that gives it up comes:
/// the read's wait ends past every bound of the handshake at once, as a host's wait that ends a
/// moment after the time it was asked for, and the open names the endpoint unanswered, not closed
/// by its own end. CONTROL: the open came to its end after that wait. Turned red by a session machine
/// that holds the dialled handshake's bound beside the life of its face
/// (`TransportState::place_wire`): the link's step reads it before the life is looked at, and
/// closes the link itself.
#[test]
fn an_open_given_up_late_is_told_no_one_answered() {
    const PAST_EVERY_BOUND_US: u64 = 60_000_000;
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        router.freeze();
        sim.spend_idle_waits();
        let clock = sim.clock();
        sim.beside_idle_wait(
            || true,
            move || {
                clock.0.fetch_add(PAST_EVERY_BOUND_US, Ordering::SeqCst);
            },
        );
        let config = sim.config();
        let policy = crate::engine::resolve_policy(&config);
        let refused = crate::Session::<_, _>::open_stated_under(
            sim.links(),
            sim.clock(),
            sim.entropy(),
            config,
            policy,
        )
        .err();
        assert!(
            sim.clock().now_us() >= PAST_EVERY_BOUND_US,
            "CONTROL: the open's wait ended late"
        );
        assert_eq!(
            refused,
            Some(OpenError::Unreachable(EndpointRefusal::new(
                EndpointAt::Dial(0),
                Refusal::HandshakeEnded(HandshakeLoss::Unanswered),
            )))
        );
    });
}

/// What the tests of a port the open bound read: a peer that listens on `LISTEN_AT` and dials a
/// router the world holds frozen, opened while a client dials its port. Inside the open's first
/// wait at rest the client dials; at the first that finds the client's handshake done, where
/// `early` holds, the client pushes `demo/early`; at the one after, the router is thawed and
/// answers the open's handshake. How many reads the peer makes of a taken connection before it
/// answers it is the engine's, and differs by its form. With the client and the router, each held
/// by the world while the test holds it.
#[cfg(feature = "listen")]
mod port_during_open {
    use std::cell::RefCell;
    use std::net::{IpAddr, Ipv4Addr, SocketAddr};
    use std::rc::Rc;

    use wz_session_core::WhatAmI;

    use super::super::sim::{beside_a_later_idle_wait, IpEngine, Sim, StandIn, SESSION_HOST};
    use super::super::{client_config, config_zid, CatchAll};
    use crate::{CoopConfig, EngineHold};

    /// Where the opened peer listens.
    const LISTEN_PORT: u16 = 7448;

    /// The host `10.0.0.{last}` of the world, beside the session's.
    fn host(last: u8) -> IpAddr {
        IpAddr::V4(Ipv4Addr::new(10, 0, 0, last))
    }

    /// The peer opened beside a client that dials its port during the open, and that client.
    pub(super) fn open_beside_a_dialler(
        sim: &Rc<Sim>,
        early: bool,
    ) -> (EngineHold<IpEngine>, Rc<StandIn>, Rc<StandIn>) {
        let router_at = SocketAddr::new(host(4), 7447);
        let listen_at = SocketAddr::new(SESSION_HOST, LISTEN_PORT);
        let router = Rc::new(sim.tcp_stand_in(router_at, 0xd1, CatchAll::None));
        router.freeze();
        sim.spend_idle_waits();
        let held = router.clone();
        let client: Rc<RefCell<Option<Rc<StandIn>>>> = Rc::default();
        let (world, dialled) = (sim.clone(), client.clone());
        beside_a_later_idle_wait(
            || true,
            move || {
                let dialler =
                    Rc::new(world.tcp_stand_in_dialling(host(3), listen_at, 0xc1, WhatAmI::Client));
                *dialled.borrow_mut() = Some(dialler.clone());
                let up = dialler.clone();
                let opened = move || up.established();
                let thaw = move || router.thaw();
                if early {
                    beside_a_later_idle_wait(opened, move || {
                        dialler.push("demo/early", b"e");
                        beside_a_later_idle_wait(|| true, thaw);
                    });
                } else {
                    beside_a_later_idle_wait(opened, thaw);
                }
            },
        );
        let engine = sim.open_ip_on(
            SESSION_HOST,
            client_config()
                .with(|config| CoopConfig {
                    whatami: WhatAmI::Peer,
                    ..config
                })
                .asking(|asks| crate::OpenAsks {
                    zid: config_zid(0xa1),
                    ..asks
                })
                .dial(vec![format!("tcp/{router_at}")])
                .listen(vec![format!("tcp/{listen_at}")]),
        );
        let client = client
            .borrow_mut()
            .take()
            .expect("the client dialled during the open");
        (engine, client, held)
    }
}

/// A connection that arrives at a port the open bound while the open's handshake is under way is
/// taken by the open's reads, and its face is up when the open returns, as upstream zenoh's
/// runtime accepts on its listeners while its open dials: the router the open dials answers only
/// once the world rested after the client's handshake. Turned red by an open that turns the dial
/// role's row alone until its link is up: the client's face is then taken by the first read after
/// the open.
#[cfg(feature = "listen")]
#[test]
fn a_port_the_open_bound_takes_a_connection_during_the_open() {
    each_seed(|seed| {
        let sim = std::rc::Rc::new(Sim::new(seed));
        let (engine, _client, _router) = port_during_open::open_beside_a_dialler(&sim, false);
        assert_eq!(
            engine.faces_up(),
            2,
            "the open returns with the router's face and the client's up"
        );
    });
}

/// No callback runs during the open: nothing is declared before the open returns, so a sample a
/// peer pushes while the open reads is handed to no entity, and no subscriber declared after the
/// open hears it. CONTROL: the push reached the session during its open, and a push after the
/// subscriber's declaration is heard. Turned red by a sample read during the open that is kept and
/// handed to a subscriber declared later.
#[cfg(feature = "listen")]
#[test]
fn no_callback_runs_during_the_open() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{Arc, Mutex};

    use wz_capi_port::{SubscriberSink, WireKey};
    use wz_session_core::driver_loop::RecordKind;
    use wz_session_core::locality::Locality;
    use wz_session_core::sink::SampleRef;

    each_seed(|seed| {
        let sim = std::rc::Rc::new(Sim::new(seed));
        let (engine, client, _router) = port_during_open::open_beside_a_dialler(&sim, true);
        assert!(
            engine.takes.record_hands[RecordKind::Push as usize].load(Ordering::SeqCst) >= 1,
            "CONTROL: the push reached the session during its open"
        );
        let heard = Arc::new(Mutex::new(Vec::<String>::new()));
        let calls = Arc::new(AtomicUsize::new(0));
        let (into, count) = (heard.clone(), calls.clone());
        engine
            .declare_entity_on_wire(
                "demo/**",
                WireKey::literal(),
                None,
                wz_capi_port::ListenerAsk::subscriber(
                    Locality::Any,
                    SubscriberSink::shared(move |sample: &SampleRef<'_>| {
                        count.fetch_add(1, Ordering::SeqCst);
                        into.lock().unwrap().push(sample.keyexpr.to_owned());
                    }),
                ),
            )
            .expect("the session declares the subscriber");
        let _handed = sim.hand(engine);
        client.push("demo/late", b"l");
        sim.turns_until(
            "CONTROL: the push after the declaration to be heard",
            || calls.load(Ordering::SeqCst) >= 1,
        );
        sim.turns_to_rest();
        assert_eq!(
            heard.lock().unwrap().as_slice(),
            ["demo/late".to_string()],
            "the subscriber hears only what came after its declaration"
        );
    });
}
