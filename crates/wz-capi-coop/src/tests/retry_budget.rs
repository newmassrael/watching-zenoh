// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! How long an open that tries again goes on, by whose rule paces its tries: a zenoh schedule's
//! (`PaceRule::of`), whose time ends the tries with it, as zenoh bounds its whole connect and its
//! whole listen by one timeout (`zenoh/src/net/runtime/orchestrator.rs` @
//! `let res = tokio::time::timeout(timeout, async {`), and zenoh-pico's, whose last wait is cut to
//! what is left and followed by one more try. The clock is the simulated world's, which moves by
//! the waits of the open alone.

use wz_capi_port::SessionDrive;
use wz_runtime_coop::ClockSource;
use wz_session_core::link_life::PaceRule;
use wz_session_core::retry_period::RetryPolicy;
use wz_session_core::WhatAmI;

use super::sim::{DialPlan, Dials, Sim, SESSION_HOST, STAND_IN_AT};
use super::{client_config, config_zid};
use crate::{CoopConfig, OpenPersistence, OpenRetry};

const PORT: &str = "tcp/node.lab:7447";

/// A schedule whose waits start at `first_ms` and double.
fn doubling(first_ms: u64) -> PaceRule {
    PaceRule::of(RetryPolicy {
        period_init_ms: first_ms,
        period_max_ms: 0,
        period_increase_factor: 2.0,
    })
}

const A_DAY_MS: u64 = 86_400_000;

/// An open whose dials are all refused dials again inside its time alone and fails once that time
/// is over: a wait over at the very end is followed by no dial. The CONTROL is zenoh-pico's rule,
/// which dials once more there. Turned red by a dial at the end of the time (the wait's end in
/// `UnicastLink::input`), counted by the dials, or an open that fails before it.
#[test]
fn an_open_dials_again_inside_its_time_alone() {
    for (pace, ms, dials_made) in [
        (doubling(A_DAY_MS), 600, 1),
        (doubling(200), 600, 2),
        (doubling(200), 601, 3),
        (PaceRule::PICO, 600, 4),
    ] {
        let sim = Sim::new(0x5eed_b0d6);
        sim.spend_idle_waits();
        let dials = Dials::new();
        dials.plan(DialPlan::HeldThenRefused(0));
        let config = sim
            .config()
            .with(|config| CoopConfig {
                persistence: OpenPersistence {
                    connect: OpenRetry::For { ms },
                    connect_pace: pace,
                    ..config.persistence
                },
                ..config
            })
            .dial(vec![format!("udp/{STAND_IN_AT}")]);
        let policy = crate::engine::resolve_policy(&config);
        let began = sim.clock().now_us();
        let opened = sim.open_dialling_under(
            config,
            wz_session_core::link_settings::LinkStatements::new(),
            policy,
            &dials,
        );
        assert!(opened.is_err(), "{pace:?}, {ms} ms");
        assert_eq!(
            (sim.clock().now_us() - began).div_ceil(1_000),
            ms,
            "{pace:?}: its whole time"
        );
        assert_eq!(dials.count(), dials_made, "{pace:?}, {ms} ms");
    }
}

/// A peer that listens on [`PORT`] under `persistence`, its host answered from the
/// `refusals + 1`th asking on, so an open or a listen that succeeds tried once more than that; how
/// long its open took, in milliseconds of the world's clock; and the session.
fn listening(
    sim: &Sim,
    refusals: usize,
    persistence: OpenPersistence,
    behind: bool,
) -> (
    Option<crate::EngineHold<crate::Session<super::sim::SimNamedLinks, super::sim::SetClock>>>,
    u64,
) {
    sim.spend_idle_waits();
    sim.waits_block();
    sim.name_host_after(refusals, "node.lab", &[SESSION_HOST]);
    let config = client_config()
        .with(|config| CoopConfig {
            whatami: WhatAmI::Peer,
            persistence,
            ..config
        })
        .asking(|asks| crate::OpenAsks {
            zid: config_zid(0x6e),
            ..asks
        })
        .listen(vec![PORT.to_owned()]);
    let mut policy = crate::engine::resolve_policy(&config);
    policy
        .select_listen_in_background(if behind {
            wz_session_core::policy::ListenInBackground::On
        } else {
            wz_session_core::policy::ListenInBackground::Off
        })
        .expect("a build carrying listen-in-background admits both values");
    let began = sim.clock().now_us();
    let opened = sim.open_over(
        sim.named_links(SESSION_HOST),
        SESSION_HOST,
        config,
        policy,
        crate::OpenKeyIds::none(),
    );
    (opened.ok(), (sim.clock().now_us() - began) / 1_000)
}

/// A port the network refuses is listened on again inside the time of the open's retry alone: one
/// free at a try before its end is taken at that try, and one that would be free at a try the end
/// comes to fails the open at that end. The CONTROL is zenoh-pico's rule, which tries once more
/// there. Turned red by a try at the end of the time (`LinkPlan::listen_retrying`), which would
/// find the port free, or an open that fails before it.
#[test]
fn a_port_is_listened_on_again_inside_the_opens_time_alone() {
    for (pace, ms, refusals, listens, took_ms) in [
        (doubling(A_DAY_MS), 600, 1, false, 600),
        (doubling(200), 600, 1, true, 200),
        (doubling(200), 600, 2, false, 600),
        (doubling(200), 601, 2, true, 600),
        (PaceRule::PICO, 150, 2, true, 150),
    ] {
        let sim = Sim::new(0x5eed_b0d7);
        let persistence = OpenPersistence {
            listen: OpenRetry::For { ms },
            listen_pace: pace,
            ..OpenPersistence::default()
        };
        let (engine, open_ms) = listening(&sim, refusals, persistence, false);
        let case = format!("{pace:?}, {ms} ms, {refusals} refusals");
        assert_eq!(engine.is_some(), listens, "{case}");
        assert_eq!(open_ms, took_ms, "{case}");
        if let Some(engine) = engine {
            SessionDrive::close(&*engine);
        }
    }
}

/// A port whose schedule states no first wait is tried once, and refused then fails the open that
/// requires it, whatever time that open's listening has left. The CONTROL is the same port free at
/// that one try. zenoh's open goes on without the port: the time it bounds its listening by drops
/// what the listening answered (`zenoh/src/net/runtime/orchestrator.rs` @
/// `self.bind_listeners_impl(listeners).await.ok()`), and with it the `exit_on_failure` its
/// operator wrote, which is not followed here. Turned red by an open that passes over a required
/// port because its listening is timed (`LinkPlan::judge_ports`), or by a second try of the port
/// (`OpenPersistence::listen_next`).
#[test]
fn a_port_tried_once_fails_the_timed_open_that_requires_it() {
    for (refusals, listens) in [(1, false), (0, true)] {
        let sim = Sim::new(0x5eed_b0d9);
        let persistence = OpenPersistence {
            listen: OpenRetry::For { ms: 600 },
            listen_required: true,
            listen_pace: doubling(0),
            ..OpenPersistence::default()
        };
        let (engine, open_ms) = listening(&sim, refusals, persistence, false);
        assert_eq!(engine.is_some(), listens, "{refusals} refusals");
        assert_eq!(open_ms, 0, "{refusals} refusals: tried once");
        if let Some(engine) = engine {
            SessionDrive::close(&*engine);
        }
    }
}

/// A port listened on again behind the open is tried inside its time alone too, and let go of at
/// that time's end, the session going on without it: due at the end, it is not listened on though
/// it is free. The CONTROL is zenoh-pico's rule, which listens on it there. A session with nothing to
/// dial answers a write as one whose port waits for a peer until then, and as one with no link once
/// it has no port left. Turned red by a due port listened on whatever its pace says
/// (`LinkSupervisor::port_tries_at`), or by a session that goes on holding the transport of a port
/// let go of (`LinkPlan::settle_ports_alone`).
#[test]
fn a_port_retried_behind_the_open_is_let_go_of_at_the_end_of_its_time() {
    for (pace, listens) in [(doubling(A_DAY_MS), 0), (PaceRule::PICO, 1)] {
        let sim = Sim::new(0x5eed_b0d8);
        let persistence = OpenPersistence {
            listen: OpenRetry::For { ms: 100 },
            listen_required: false,
            listen_pace: pace,
            ..OpenPersistence::default()
        };
        let (engine, open_ms) = listening(&sim, 1, persistence, true);
        let engine = engine.expect("the open does not wait for the port");
        assert_eq!(open_ms, 0, "{pace:?}");
        // What a write answers of a session with no peer: sent to nobody while its port may still
        // listen, or does, and refused for want of a link once it has none left.
        #[cfg(feature = "push")]
        let put = || {
            engine.publish_on_wire_all(
                "demo/a",
                &wz_capi_port::WireKey::literal(),
                b"v",
                &wz_session_core::publish_options::PublishOptions::put()
                    .with_locality(wz_session_core::locality::Locality::Remote),
            )
        };
        #[cfg(feature = "push")]
        assert_eq!(
            put(),
            Ok(0),
            "{pace:?}: refused once and to be listened on again"
        );
        for (past_ms, listened) in [(99, 0), (1, listens), (A_DAY_MS, listens)] {
            sim.advance_ms(past_ms);
            assert_eq!(SessionDrive::step_once(&*engine, 0), Ok(()), "{pace:?}");
            assert_eq!(crate::tests::listened(&engine).len(), listened, "{pace:?}");
            #[cfg(feature = "push")]
            {
                let answered = if past_ms == 99 || listened == 1 {
                    Ok(0)
                } else {
                    Err(wz_capi_port::FanoutError::LinkLost)
                };
                assert_eq!(put(), answered, "{pace:?}: {past_ms} ms on");
            }
        }
        SessionDrive::close(&*engine);
    }
}
