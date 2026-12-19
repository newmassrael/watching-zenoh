// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The timers of a row of the transport as a session shows them on the wire: a peer gone silent
//! is held while its lease runs and lost within two, a link that speaks in every tick of its
//! keep-alive sends none and a quiet one does, and a group's JOIN leaves every beacon interval
//! whatever the group sends while its keep-alive leaves only when it is quiet. What each preset's
//! rule decides within those bounds is its own (`LeaseExpiry`, the keep-alive's tick); these hold
//! for every rule, so they hold as the rows move onto the one transport machine
//! (`sources/session/transport.scxml`), which holds the timers while the host answers the
//! instants its preset reads.
//!
//! Each runs on the simulated world's clock, under each seed of its list.

use std::sync::atomic::Ordering;

use wz_capi_port::WireKey;
use wz_runtime_coop::ClockSource;
use wz_session_core::locality::Locality;
use wz_session_core::publish_options::PublishOptions;

use super::sim::{each_seed, Sim, SimEngine};
use super::CatchAll;
use crate::CoopConfig;

/// The lease the session advertises, short so its ticks pass in a few moves of the clock.
const LEASE_MS: u64 = 600;

/// How far the clock moves on after each step.
const STEP_MS: u32 = 10;

/// What the session's links sent of KeepAlives so far.
fn keep_alives(engine: &SimEngine) -> usize {
    engine.takes.keep_alives.load(Ordering::SeqCst)
}

/// The world's clock in milliseconds.
fn now_ms(sim: &Sim) -> u64 {
    sim.clock().now_us() / 1_000
}

/// One put the session's face carries.
fn put(engine: &SimEngine) {
    let _ = engine.publish_on_wire_all(
        "demo/timers/put",
        &WireKey::literal(),
        b"v",
        &PublishOptions::put().with_locality(Locality::Remote),
    );
}

/// A peer that goes silent is held for at least half its lease and lost within two leases of
/// the last it was heard: the bounds of both of the presets' rules, one lease after the last
/// receipt and a judgment a lease apart from the open. The CONTROL is the face up before the peer
/// goes silent. Turned red by a lease armed on the keep-alive's interval or never re-armed past
/// a receipt (lost early), or one whose check is never made or never re-armed after the peer
/// went silent (held past two leases).
#[test]
fn a_silent_peer_is_held_through_half_its_lease_and_lost_within_two() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        // The router is silent here, so the session hears it by its keep-alives alone: a router of
        // the session's lease paces them for it under either `link-lease` rule.
        let router = sim.stand_in_leasing(LEASE_MS, CatchAll::None);
        // Dialled again once lost, so the session stays open past its one face.
        let engine = sim.open(sim.config().with(|config| CoopConfig {
            lease_ms: LEASE_MS,
            redial_ms: core::num::NonZeroU64::new(50),
            open_timeout_ms: 300,
            ..config
        }));
        assert_eq!(
            engine.faces_up(),
            1,
            "CONTROL: seed {seed:#x}: the face is up"
        );
        // Two leases of the peer heard first, so each judgment past the open has run.
        let began = now_ms(&sim);
        sim.steps_with_time(&engine, STEP_MS, "two leases heard", || {
            now_ms(&sim) - began >= 2 * LEASE_MS || engine.faces_up() != 1
        });
        assert_eq!(engine.faces_up(), 1, "seed {seed:#x}: a heard peer is held");
        router.freeze();
        let silent = now_ms(&sim);
        sim.steps_with_time(&engine, STEP_MS, "the lease to run out", || {
            engine.faces_up() == 0 || now_ms(&sim) - silent > 3 * LEASE_MS
        });
        let lost = now_ms(&sim) - silent;
        assert!(
            lost >= LEASE_MS / 2,
            "seed {seed:#x}: lost {lost} ms after the peer went silent, in a lease of {LEASE_MS}"
        );
        assert!(
            lost <= 2 * LEASE_MS + 2 * u64::from(STEP_MS),
            "seed {seed:#x}: still held {lost} ms after the peer went silent"
        );
    });
}

/// A link that speaks in every tick of its keep-alive sends no KeepAlive, and the same link quiet
/// sends one each tick: the line's speech, not the clock alone, decides a tick's KeepAlive, as
/// zenoh-pico's task does (`vendor/zenoh-pico/src/transport/unicast/lease.c` @
/// `if (ztu->_common._transmitted == false) {`). The CONTROL is the quiet leases after, in which
/// they leave. Turned red by a keep-alive sent at its due whatever the line said, or one whose
/// timer is not re-armed once a put spoke in its tick.
#[test]
fn a_link_that_speaks_every_tick_sends_no_keep_alive_and_a_quiet_one_does() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        // A quiet router of the session's lease, whose keep-alives come in time under either
        // `link-lease` rule.
        let _router = sim.stand_in_leasing(LEASE_MS, CatchAll::None);
        let engine = sim.open(sim.config().with(|config| CoopConfig {
            lease_ms: LEASE_MS,
            ..config
        }));
        let began = now_ms(&sim);
        sim.steps_with_time(&engine, STEP_MS, "a lease past the bring-up", || {
            now_ms(&sim) - began >= LEASE_MS
        });
        // A put before the first step, so the tick that runs as the puts begin has spoken.
        put(&engine);
        let (before, began) = (keep_alives(&engine), now_ms(&sim));
        sim.steps_with_time(&engine, STEP_MS, "three leases of puts", || {
            put(&engine);
            now_ms(&sim) - began >= 3 * LEASE_MS
        });
        assert_eq!(
            keep_alives(&engine) - before,
            0,
            "seed {seed:#x}: a KeepAlive left in a tick a put spoke in"
        );
        let (before, began) = (keep_alives(&engine), now_ms(&sim));
        sim.steps_with_time(&engine, STEP_MS, "three quiet leases", || {
            now_ms(&sim) - began >= 3 * LEASE_MS
        });
        assert!(
            keep_alives(&engine) - before >= 3,
            "CONTROL: seed {seed:#x}: {} KeepAlives in three quiet leases",
            keep_alives(&engine) - before
        );
        assert_eq!(engine.faces_up(), 1, "seed {seed:#x}: the face stays up");
    });
}

/// Under `keep-alive-pace = after-last-send`, zenoh's value, the KeepAlive leaves one interval
/// after the line last spoke, wherever the send fell: a put
/// half an interval after a KeepAlive holds the next back past the instant an interval after that
/// KeepAlive, and the next leaves an interval after the put, so the line is never silent for more
/// than an interval and no KeepAlive follows a send closer than one. The interval is read off the
/// quiet cadence before it, which is the CONTROL. Turned red by a keep-alive judged in ticks of
/// its own, which sends the next one two intervals after the KeepAlive, an interval and a half
/// after the put (`wz_session_core::drive::keepalive_deadlines` not reading the line's last
/// send).
#[cfg(feature = "keep-alive-after-send")]
#[test]
fn a_keep_alive_leaves_one_interval_after_the_last_send() {
    use wz_session_core::policy::KeepAlivePace;
    each_seed(|seed| {
        let sim = Sim::new(seed);
        // A quiet router of the session's lease, whose keep-alives come in time under either
        // `link-lease` rule.
        let _router = sim.stand_in_leasing(LEASE_MS, CatchAll::None);
        let config = sim.config().with(|config| CoopConfig {
            lease_ms: LEASE_MS,
            ..config
        });
        let mut policy = crate::engine::resolve_policy(&config);
        policy
            .select_keep_alive_pace(KeepAlivePace::AfterLastSend)
            .expect("a build of keep-alive-after-send holds after-last-send");
        let engine = sim.open_under(config, policy);
        // The instant of each KeepAlive, at the step that sees it leave.
        let mut sent_at = Vec::new();
        let mut seen = keep_alives(&engine);
        let began = now_ms(&sim);
        sim.steps_with_time(&engine, STEP_MS, "two quiet KeepAlives", || {
            if keep_alives(&engine) != seen {
                seen = keep_alives(&engine);
                sent_at.push(now_ms(&sim));
            }
            sent_at.len() >= 2 || now_ms(&sim) - began > 4 * LEASE_MS
        });
        assert!(
            sent_at.len() >= 2,
            "CONTROL: seed {seed:#x}: a quiet link keeps alive: {sent_at:?}"
        );
        let last = sent_at[sent_at.len() - 1];
        let interval = last - sent_at[sent_at.len() - 2];
        let slack = 2 * u64::from(STEP_MS);
        assert!(
            interval > 2 * slack,
            "CONTROL: seed {seed:#x}: an interval of {interval} ms is told from the steps"
        );
        sim.steps_with_time(&engine, STEP_MS, "half an interval", || {
            now_ms(&sim) - last >= interval / 2
        });
        put(&engine);
        let put_at = now_ms(&sim);
        let seen_at_put = keep_alives(&engine);
        let mut next = None;
        sim.steps_with_time(&engine, STEP_MS, "the KeepAlive after the put", || {
            if next.is_none() && keep_alives(&engine) != seen_at_put {
                next = Some(now_ms(&sim));
            }
            next.is_some() || now_ms(&sim) - put_at > 3 * interval
        });
        let next = next.expect("a KeepAlive after the put");
        assert!(
            next - put_at + slack >= interval,
            "seed {seed:#x}: a KeepAlive {} ms after a put, inside an interval of {interval} ms",
            next - put_at
        );
        assert!(
            next - put_at <= interval + slack,
            "seed {seed:#x}: the line was silent {} ms after the put, past an interval of \
             {interval} ms",
            next - put_at
        );
    });
}

/// A group sends its JOIN every beacon interval whatever it sends, and its KeepAlive only in a
/// tick it was quiet in, the JOIN being speech in its tick: zenoh-pico's JOIN task wakes every
/// interval (`vendor/zenoh-pico/src/transport/multicast/lease.c` @
/// `return _z_fut_fn_result_wake_up_after(Z_JOIN_INTERVAL);`) beside its keep-alive task
/// (@ `if (ztm->_common._transmitted == false) {`). The same group quiet is the CONTROL, whose
/// KeepAlives leave between its JOINs. Turned red by a JOIN held back by the group's puts, or a
/// group keep-alive sent at its due whatever the group said.
#[cfg(all(feature = "group", feature = "app-transport", feature = "listen"))]
#[test]
fn a_group_joins_each_interval_whatever_it_sends_and_keeps_alive_only_when_quiet() {
    use std::sync::Arc;

    use wz_session_core::wire_const::{T_MID_JOIN, T_MID_KEEP_ALIVE};

    use super::group_stack::{member_config, Network, Turns, GROUP};

    /// The beacon interval, a third of the window counted.
    const JOIN_MS: u64 = 1_000;
    /// The group's lease: its keep-alive ticks fall between two JOINs, so a quiet tick follows
    /// each tick a JOIN spoke in.
    const LEASE_MS: u64 = 3 * JOIN_MS / 2;
    /// How far the clock moves on between two puts.
    const PUT_MS: u64 = 10;
    each_seed(|seed| {
        let sent_in_a_window = |speaks: bool| {
            let network = Arc::new(Network::default());
            let turns = Turns::new(seed);
            let mut config = member_config(1, GROUP);
            config.groups[0].profile.lease_ms = LEASE_MS;
            config.groups[0].profile.join_interval_ms = JOIN_MS;
            let policy = crate::engine::resolve_policy(&config);
            let member = turns
                .open_under(&network, 1, config, policy)
                .expect("the member joins");
            // Half an interval in, so each JOIN of the window falls inside it.
            turns.for_ms(JOIN_MS / 2);
            let from = network.datagrams.lock().unwrap().len();
            for _ in 0..(3 * JOIN_MS / PUT_MS) {
                if speaks {
                    let _ = member.publish_on_wire_all(
                        "demo/timers/group",
                        &WireKey::literal(),
                        b"v",
                        &PublishOptions::put().with_locality(Locality::Remote),
                    );
                }
                turns.for_ms(PUT_MS);
            }
            let datagrams = network.datagrams.lock().unwrap();
            let of = |kind: u8| {
                datagrams[from..]
                    .iter()
                    .filter(|(sender, bytes)| {
                        *sender == 1 && bytes.first().is_some_and(|header| header & 0x1f == kind)
                    })
                    .count()
            };
            (of(T_MID_JOIN), of(T_MID_KEEP_ALIVE))
        };
        let (quiet_joins, quiet_alive) = sent_in_a_window(false);
        assert_eq!(
            quiet_joins, 3,
            "CONTROL: seed {seed:#x}: a JOIN each interval"
        );
        assert!(
            quiet_alive > 0,
            "CONTROL: seed {seed:#x}: a quiet group keeps alive"
        );
        assert_eq!(
            sent_in_a_window(true),
            (3, 0),
            "seed {seed:#x}: (JOINs, KeepAlives) of a group that puts every {PUT_MS} ms"
        );
    });
}
