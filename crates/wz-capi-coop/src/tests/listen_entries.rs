// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The listener entries of a session that listens on two `tcp/` ports (`listen-set`): the
//! handshakes of the links taken on an entry's ports count against the budget the entry states,
//! and those of an entry that states none against the session's `accept_pending`, which every
//! such entry shares. A connection that arrives on a port whose budget is full waits on its port
//! (`AddedFaces::hold_ports_while_handshaking`, its port held apart), or under
//! `accept-pending-close` is taken and closed at once. Each test reads when a connection that
//! never speaks is let go at the bound a taken link is held to: one taken at once is let go with
//! the first, one that waited on its port a bound later. Run under each seed of `SEEDS`, the
//! clock moved 10 ms a turn.

use super::listen::{closed_by_peer, raw_dial, world_listener_under};
use super::sim::{each_seed, HandedSession, Sim, SimStream, SESSION_HOST};
use crate::{ListenShare, ListenShares};

/// How long a taken link is given for its handshake, in milliseconds: 30 turns of the clock.
const BOUND_MS: u64 = 300;

/// Turns past the first connection's end within which a connection taken beside it ends, and
/// short of which one taken only once the first ended does not.
const BESIDE_TURNS: usize = 15;

/// A peer of the world listening on two `tcp/` ports of its host, rows 0 and 1, whose budgets of
/// handshakes `shares` states, the session's `accept_pending` as given; handed to the world, with
/// the endpoints of the two rows in order.
fn two_ports(
    sim: &Sim,
    shares: &[ListenShare],
    accept_pending: usize,
    policy: impl FnOnce(&crate::CoopConfig) -> wz_session_core::policy::SessionPolicy,
) -> (HandedSession, [String; 2]) {
    let shares = ListenShares::of(shares).expect("the shares of two rows");
    let (engine, _) = world_listener_under(
        sim,
        SESSION_HOST,
        |config| {
            config.set_listen([
                format!("tcp/{SESSION_HOST}:0"),
                format!("tcp/{SESSION_HOST}:0"),
            ]);
            config.accept_pending = accept_pending;
            config.listen_shares = shares;
            config.timeouts.accepting_inactivity_ms = BOUND_MS;
        },
        policy,
    );
    let ports: [String; 2] = super::listened(&engine)
        .try_into()
        .expect("both ports are bound, in their rows' order");
    (sim.hand(engine), ports)
}

/// A share of the entry whose first address is row `entry`, of `accept_pending` handshakes.
fn share(entry: u8, accept_pending: u16) -> ListenShare {
    ListenShare {
        entry,
        accept_pending,
    }
}

/// The turns, each 10 ms of the clock, from the one that finds `first` closed to the one that
/// finds each of `others` closed.
fn ends_after(sim: &Sim, first: &SimStream, others: &[&SimStream]) -> Vec<usize> {
    sim.turns_with_time(10, "the first connection to be let go at its bound", || {
        closed_by_peer(first)
    });
    let mut ended = vec![None; others.len()];
    let mut turns = 0;
    sim.turns_with_time(
        10,
        "each other connection to be let go at its bound",
        || {
            for (end, other) in ended.iter_mut().zip(others) {
                if end.is_none() && closed_by_peer(other) {
                    *end = Some(turns);
                }
            }
            turns += 1;
            ended.iter().all(Option::is_some)
        },
    );
    ended.into_iter().flatten().collect()
}

/// Two entries that state no budget share the session's `accept_pending`, as zenoh's listeners
/// share its manager's one count: with one handshake admitted, a connection on the second port
/// waits there while the first port's runs, and is taken only once it ends. Turned red by a
/// session that counts an entry that states no budget apart (`ListenShares::share`), or holds
/// the second port by its own count (`AddedFaces::row_full`).
#[test]
fn two_entries_that_state_no_budget_share_the_sessions() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (_listener, [first, second]) = two_ports(&sim, &[], 1, crate::engine::resolve_policy);
        let pending = raw_dial(&first, 3);
        sim.turns_to_rest();
        let waiting = raw_dial(&second, 4);
        let ended = ends_after(&sim, &pending, &[&waiting]);
        assert!(
            ended[0] >= BESIDE_TURNS,
            "the second port's connection waited for the first handshake to end: {ended:?}"
        );
    });
}

/// Two entries of a budget of one each count apart: a handshake on the first port neither holds
/// the second, whose connection is taken beside it, nor leaves room for a second connection on
/// the first, which waits on its port until the first handshake ends. Turned red by a budget
/// counted over both entries (`AddedFaces::entry_handshakes`), or a hold that holds every port
/// (`LinkSupervisor::hold_rows`).
#[test]
fn two_entries_that_state_a_budget_count_apart() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (_listener, [first, second]) = two_ports(
            &sim,
            &[share(0, 1), share(1, 1)],
            1,
            crate::engine::resolve_policy,
        );
        let pending = raw_dial(&first, 3);
        sim.turns_to_rest();
        let beside = raw_dial(&second, 4);
        let behind = raw_dial(&first, 5);
        let ended = ends_after(&sim, &pending, &[&beside, &behind]);
        assert!(
            ended[0] < BESIDE_TURNS,
            "the second entry's connection was taken beside the first: {ended:?}"
        );
        assert!(
            ended[1] >= BESIDE_TURNS,
            "a second connection on the first entry waited for its handshake: {ended:?}"
        );
    });
}

/// The two addresses of one entry share its budget: with a budget of one, a connection on the
/// entry's second address waits there while a handshake on its first runs, though the session's
/// `accept_pending` would admit it. Turned red by an entry's rows counted each on its own, or
/// by the session's budget read for a row whose entry states one.
#[test]
fn the_addresses_of_one_entry_share_its_budget() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (_listener, [first, second]) = two_ports(
            &sim,
            &[share(0, 1), share(0, 1)],
            4,
            crate::engine::resolve_policy,
        );
        let pending = raw_dial(&first, 3);
        sim.turns_to_rest();
        let waiting = raw_dial(&second, 4);
        let ended = ends_after(&sim, &pending, &[&waiting]);
        assert!(
            ended[0] >= BESIDE_TURNS,
            "the entry's second address waited for the handshake on its first: {ended:?}"
        );
    });
}

/// Under `accept-pending-close` a connection on a port whose entry's budget is full is taken and
/// closed at once, and one on a port of another entry with room is kept; with no entry stating a
/// budget, the session's one budget closes a connection on either port. CONTROL: the first
/// connection is inside its budget and kept. Turned red by a link past an entry's budget taken
/// into a face (`AddedFaces::take_face`), or by a session that refuses every port while one
/// entry is full (`AddedFaces::handshakes_full`).
#[cfg(feature = "accept-pending-close")]
#[test]
fn under_accept_pending_close_a_full_entry_closes_and_another_takes() {
    use wz_session_core::policy::{AcceptPendingClose, SessionPolicy};
    let close = |_: &crate::CoopConfig| {
        let mut policy = SessionPolicy::defaults();
        policy
            .select_accept_pending_close(AcceptPendingClose::On)
            .expect("a build carrying accept-pending-close admits on");
        policy
    };
    each_seed(|seed| {
        for (shares, second_kept) in [(vec![share(0, 1), share(1, 1)], true), (vec![], false)] {
            let sim = Sim::new(seed);
            let (_listener, [first, second]) = two_ports(&sim, &shares, 1, close);
            let pending = raw_dial(&first, 3);
            sim.turns_to_rest();
            assert!(
                !closed_by_peer(&pending),
                "CONTROL: {shares:?}: the first connection is inside its budget and kept"
            );
            let past = raw_dial(&first, 4);
            sim.turns_until("a connection past its entry's budget to be closed", || {
                closed_by_peer(&past)
            });
            let other = raw_dial(&second, 5);
            if second_kept {
                let mut turns = 0;
                sim.turns_until("a run of turns with the other entry's connection", || {
                    turns += 1;
                    turns > 50
                });
                assert!(
                    !closed_by_peer(&other),
                    "the other entry has room and keeps its connection"
                );
            } else {
                sim.turns_until(
                    "the session's one budget to close the second port's",
                    || closed_by_peer(&other),
                );
            }
            assert!(
                !closed_by_peer(&pending),
                "{shares:?}: the handshake under way is not disturbed"
            );
        }
    });
}

/// Every address of an entry is listed where the session's ports are reached, the one reading
/// the admin space and the Hello list them by (`crate::advertised`): an entry of two addresses
/// lists both, each as bound, in its rows' order. Turned red by a list of an entry's first
/// address alone.
#[cfg(feature = "host-locators")]
#[test]
fn every_address_of_an_entry_is_listed_where_the_session_is_reached() {
    use wz_capi_port::{SessionApi, SessionDrive};
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let engine = sim.open_ip(
            super::client_config()
                .with(|config| crate::CoopConfig {
                    whatami: wz_session_core::WhatAmI::Peer,
                    zid: super::config_zid(0x6d),
                    listen_shares: ListenShares::of(&[share(0, 1), share(0, 1)])
                        .expect("one entry of two rows"),
                    ..config
                })
                .listen(vec![
                    format!("tcp/{SESSION_HOST}:0"),
                    format!("tcp/{SESSION_HOST}:0"),
                ]),
        );
        let listed = SessionApi::listen_locators(&*engine);
        assert_eq!(listed, super::listened(&engine), "each port as bound");
        assert_eq!(listed.len(), 2, "{listed:?}");
        assert_ne!(listed[0], listed[1], "two ports: {listed:?}");
        SessionDrive::close(&*engine);
    });
}
