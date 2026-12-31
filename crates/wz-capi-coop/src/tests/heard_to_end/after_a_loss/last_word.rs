// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The last reliable frame of a node that says nothing more is lost: the keep-alives of the quiet
//! link repeat its number, by which its peer finds the loss and asks again. And how long a network may
//! lose everything a node says and its keep-alives still hold the link. The two nodes are sessions of
//! the simulated world, one end of a datagram link each.

use wz_capi_port::ListenerAsk;
#[cfg(feature = "keep-alive-after-send")]
use wz_session_core::policy::KeepAlivePace;
use wz_session_core::policy::{InterestAnswer, SessionPolicy};
use wz_session_core::reliability::Reliability;

use super::super::super::config_zid;
use super::super::super::sim::HandedSession;
use super::asked_again::{filtered, Matches};
use super::*;

/// How long the clock moves between two looks at the world.
const STEP_MS: u64 = 500;

/// Longer than every wait before an ask and the wait for its answer.
const LONG_MS: u64 = 3 * ROUTER_LEASE_MS;

/// The most bytes of a keep-alive that repeats a number: a frame's header and the widest number.
const NUMBERED_MOST: usize = 5;

/// The clock moves by `ms`, the world resting after each step of it.
fn passes(sim: &Sim, ms: u64) {
    for _ in 0..ms / STEP_MS {
        sim.advance_ms(STEP_MS);
        sim.turns_to_rest();
    }
}

/// The policies of a node under `gap` that answers its peer's Interests.
fn answers(gap: ReliableGapReconnect) -> SessionPolicy {
    let mut policy = policy_of(gap);
    policy
        .select_interest_answer(InterestAnswer::On)
        .expect("a build with the answers carries both values");
    policy
}

/// The node that listens and the one that dials it, both peers under `gap` that answer each other's
/// Interests, each read on the turns of the world.
fn nodes(sim: &Sim, gap: ReliableGapReconnect) -> [HandedSession; 2] {
    nodes_under(sim, answers(gap))
}

/// [`nodes`] under `policy`.
fn nodes_under(sim: &Sim, policy: SessionPolicy) -> [HandedSession; 2] {
    let open = |host, zid, config: crate::tests::Stated| {
        let config = config
            .with(|config| crate::CoopConfig {
                whatami: WhatAmI::Peer,
                ..config
            })
            .asking(|asks| crate::OpenAsks {
                zid: config_zid(zid),
                ..asks
            });
        let engine = sim
            .open_ip_keyed(host, config, policy, crate::OpenKeyIds::none())
            .expect("the session opens");
        sim.hand(engine)
    };
    let at = vec![format!("udp/{LISTENER}")];
    let listens = open(SESSION_HOST, 0xa1, client_config().listen(at.clone()));
    let dials = open(DIALLER, 0xc1, client_config().dial(at));
    sim.turns_until("both ends of the link", || {
        listens.faces_up() == 1 && dials.faces_up() == 1
    });
    sim.turns_to_rest();
    [listens, dials]
}

/// `node` declares a subscriber of [`KEY`].
fn subscribes(sim: &Sim, node: &HandedSession) -> wz_capi_port::EntityRow {
    subscribes_to(sim, node, KEY)
}

/// `node` declares a subscriber of `key`.
fn subscribes_to(sim: &Sim, node: &HandedSession, key: &str) -> wz_capi_port::EntityRow {
    let row = node
        .declare_entity_on_wire(
            key,
            WireKey::literal(),
            None,
            ListenerAsk::subscriber(
                Locality::Any,
                SubscriberSink::shared(|_: &SampleRef<'_>| {}),
            ),
        )
        .expect("the session declares the subscriber");
    sim.turns_to_rest();
    row.id
}

/// What the listener of `told` was told, in order.
fn told_so_far(told: &Matches) -> Vec<bool> {
    told.lock().unwrap().clone()
}

/// A subscriber taken back as the last thing its node says is let go of by the peer, though the link
/// lost the one datagram that said so, and up to two keep-alives after it.
/// CONTROL: under `off`, which asks for nothing, it is read as it was. Turned red by a keep-alive
/// that says no number (`SessionLinkActions::repeated_number`), or an empty frame read as nothing
/// lost (`drive::admit_repeated`).
#[test]
fn the_last_word_of_a_quiet_link_is_asked_for_though_it_was_lost() {
    use ReliableGapReconnect::{Off, UntilDeclarationsSynced};
    each_seed(|seed| {
        for (gap, more, expected) in [
            (UntilDeclarationsSynced, 0, &[true, false][..]),
            (UntilDeclarationsSynced, 2, &[true, false]),
            (Off, 0, &[true]),
        ] {
            let what = format!("{gap:?}, {more} keep-alives lost (seed {seed:#x})");
            let sim = Sim::new(seed);
            let [listens, dials] = nodes(&sim, gap);
            let (_filter, told) = filtered(&listens);
            sim.turns_to_rest();
            let row = subscribes(&sim, &dials);
            passes(&sim, LONG_MS);
            assert_eq!(told_so_far(&told), [true], "CONTROL: it matches, {what}");
            sim.lose_datagram(0);
            dials.undeclare_entity(row);
            sim.turns_to_rest();
            assert!(sim.lost_it(), "CONTROL: one datagram said so, {what}");
            for _ in 0..more {
                sim.lose_datagram(0);
                while !sim.lost_it() {
                    passes(&sim, STEP_MS);
                }
            }
            assert_eq!(told_so_far(&told), [true], "CONTROL: it was lost, {what}");
            passes(&sim, LONG_MS);
            assert_eq!(told_so_far(&told), expected, "{what}");
            // One frame, whose number the keep-alives lost with it said again; under `off` they say
            // none, and nothing the node said after it shows the loss.
            #[cfg(feature = "session-counts")]
            assert_eq!(
                (listens.session_counts()).map(|counts| counts.frames_missed),
                Some(u64::from(gap != Off)),
                "{what}"
            );
            assert_eq!((listens.faces_up(), dials.faces_up()), (1, 1), "{what}");
        }
    });
}

/// The last word lost is asked for as well where the node goes on speaking on a lane that shows no
/// loss of it: values that may be lost, more often than a keep-alive is due, whatever paces the
/// keep-alives. Turned red by a frame of another lane that counts as the line speaking
/// (`LinkTx::speaks`).
#[test]
fn a_last_word_lost_under_best_effort_values_is_asked_for() {
    const OTHER: &str = "demo/other";
    let paces: &[fn(&mut SessionPolicy)] = &[
        |_| {},
        #[cfg(feature = "keep-alive-after-send")]
        |policy| {
            policy
                .select_keep_alive_pace(KeepAlivePace::AfterLastSend)
                .expect("a build with the pace carries both values");
        },
    ];
    each_seed(|seed| {
        for (at, pace) in paces.iter().enumerate() {
            let what = format!("pace {at} (seed {seed:#x})");
            let sim = Sim::new(seed);
            let mut policy = answers(ReliableGapReconnect::UntilDeclarationsSynced);
            pace(&mut policy);
            let [listens, dials] = nodes_under(&sim, policy);
            let (_filter, told) = filtered(&listens);
            sim.turns_to_rest();
            let _other = subscribes_to(&sim, &listens, OTHER);
            let row = subscribes(&sim, &dials);
            assert_eq!(told_so_far(&told), [true], "CONTROL: it matches, {what}");
            sim.lose_datagram(0);
            dials.undeclare_entity(row);
            sim.turns_to_rest();
            assert!(sim.lost_it(), "CONTROL: one datagram said so, {what}");
            for _ in 0..LONG_MS / STEP_MS {
                let _ = dials.publish_on_wire_all(
                    OTHER,
                    &WireKey::literal(),
                    b"x",
                    &PublishOptions::put()
                        .with_reliability(Reliability::BestEffort)
                        .with_locality(Locality::Remote),
                );
                passes(&sim, STEP_MS);
            }
            assert_eq!(told_so_far(&told), [true, false], "{what}");
            assert_eq!((listens.faces_up(), dials.faces_up()), (1, 1), "{what}");
        }
    });
}

/// A quiet link that loses one datagram in ten asks for nothing, as no loss of a keep-alive leaves a
/// number unsaid: as many datagrams go as under `off`, each of no more than [`NUMBERED_MOST`]
/// bytes, and the link stands. Turned red by a keep-alive that takes a number of its own, each loss
/// of which is a gap the peer asks about.
#[test]
fn a_quiet_link_that_loses_keep_alives_asks_for_nothing() {
    each_seed(|seed| {
        let said = [
            ReliableGapReconnect::UntilDeclarationsSynced,
            ReliableGapReconnect::Off,
        ]
        .map(|gap| {
            let sim = Sim::new(seed);
            let [listens, dials] = nodes(&sim, gap);
            let _row = subscribes(&sim, &dials);
            passes(&sim, LONG_MS);
            let before = sim.datagrams_sent();
            let mut lost = 0;
            sim.lose_datagram(9);
            for _ in 0..20 {
                passes(&sim, ROUTER_LEASE_MS);
                if sim.lost_it() {
                    lost += 1;
                    sim.lose_datagram(9);
                }
            }
            assert!(lost >= 5, "CONTROL: {lost} keep-alives lost, {gap:?}");
            assert_eq!((listens.faces_up(), dials.faces_up()), (1, 1), "{gap:?}");
            let after = sim.datagrams_sent();
            (after.0 - before.0, after.1 - before.1)
        });
        let [(numbered, numbered_bytes), (plain, plain_bytes)] = said;
        assert_eq!(numbered, plain, "datagrams (seed {seed:#x})");
        assert_eq!(
            plain_bytes, plain,
            "CONTROL: one byte each (seed {seed:#x})"
        );
        assert!(
            (2 * numbered..=NUMBERED_MOST * numbered).contains(&numbered_bytes),
            "{numbered_bytes} bytes in {numbered} datagrams (seed {seed:#x})"
        );
    });
}

/// A network that loses everything both ways for less than a lease ends no link, where what is left
/// of the lease is longer than one keep-alive interval: whatever a node said last while it was out,
/// it speaks again within an interval of the network's return. A session that states no pace holds
/// this wherever in an interval the outage falls. The CONTROL is the same outage under zenoh-pico's
/// `tick`, whose line is silent for up to two intervals past the value it said as the network came
/// back, and is lost. Turned red by a `keep-alive-pace` that defaults to `tick`, by a due counted
/// from anything but the last send (`drive::take_keepalive_due`), or by a lease judged short.
#[cfg(feature = "keep-alive-after-send")]
#[test]
fn an_outage_shorter_than_the_lease_less_an_interval_ends_no_link() {
    use super::super::super::sim::Carried;
    use std::sync::atomic::AtomicBool;
    use wz_session_core::session_init_params::KeepAliveConf;

    const TURN_MS: u64 = 100;
    const INTERVAL_MS: u64 = KeepAliveConf::PICO.interval_ms(ROUTER_LEASE_MS);
    /// Two turns under the bound: one for the turn the keep-alive's due falls in, one for the
    /// lease's.
    const OUTAGE_TURNS: u64 = (ROUTER_LEASE_MS - INTERVAL_MS) / TURN_MS - 2;

    /// What an outage that begins `after_ms` into the quiet link does: whether each end held it.
    fn outlives(seed: u64, policy: SessionPolicy, after_ms: u64) -> bool {
        let sim = Sim::new(seed);
        let nodes = nodes_under(&sim, policy);
        let _rows = nodes.each_ref().map(|node| subscribes(&sim, node));
        let says = || {
            for node in &nodes {
                node.publish_on_wire_all(
                    KEY,
                    &WireKey::literal(),
                    b"x",
                    &PublishOptions::put().with_locality(Locality::Remote),
                )
                .expect("a put on a link that is up is sent, though the network loses it");
            }
            sim.turns_to_rest();
        };
        let passes = |ms| {
            sim.advance_ms(ms);
            sim.turns_to_rest();
        };
        passes(after_ms);
        says();
        let (out, dialled) = <(Arc<AtomicBool>, Arc<AtomicBool>)>::default();
        sim.carry_by({
            let (out, dialled) = (out.clone(), dialled.clone());
            move |_, bytes| {
                if bytes[0] & 0x1f == wz_codecs::wire_const::T_MID_INIT {
                    dialled.store(true, Ordering::SeqCst);
                }
                if out.load(Ordering::SeqCst) {
                    Carried::Lost
                } else {
                    Carried::Once
                }
            }
        });
        out.store(true, Ordering::SeqCst);
        for _ in 0..OUTAGE_TURNS {
            passes(TURN_MS);
        }
        says();
        out.store(false, Ordering::SeqCst);
        (0..2 * ROUTER_LEASE_MS / TURN_MS).all(|_| {
            passes(TURN_MS);
            // A link lost is dialled again, and may be up again within the turn.
            !dialled.load(Ordering::SeqCst) && nodes.iter().all(|node| node.faces_up() == 1)
        })
    }

    let unstated = policy_of(ReliableGapReconnect::Off);
    let mut ticks = unstated;
    ticks
        .select_keep_alive_pace(KeepAlivePace::Tick)
        .expect("a build with the pace carries both values");
    each_seed(|seed| {
        let phases = || (0..INTERVAL_MS).step_by(5 * TURN_MS as usize);
        for after_ms in phases() {
            assert!(
                outlives(seed, unstated, after_ms),
                "an outage {after_ms} ms into the quiet link (seed {seed:#x})"
            );
        }
        assert!(
            phases().any(|after_ms| !outlives(seed, ticks, after_ms)),
            "CONTROL: under tick one of them ends it (seed {seed:#x})"
        );
    });
}
