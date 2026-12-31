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

#[cfg(feature = "listen-in-background")]
use super::listen::world_client;
use super::listen::{closed_by_peer, raw_dial, world_listener_on, world_listener_under};
use super::sim::{each_seed, HandedSession, Sim, SimStream, SESSION_HOST};
use super::{client_config, config_zid};
use crate::{
    CoopConfig, EndpointAt, EndpointRefusal, ListenShare, ListenShares, OpenError, OpenPersistence,
    OpenRetry, Refusal,
};
use wz_session_core::WhatAmI;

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

/// Two addresses that state one link each hold one each: a peer on the second is taken beside the
/// first's, and one more on the first is refused as it names itself, though the session holds
/// room for it. Turned red by a count of every address's links together, or by one port's links
/// counted on another's (`LinkBook::port_is_full`).
#[cfg(feature = "link-capacity")]
#[test]
fn each_address_holds_the_links_it_states_by_itself() {
    use super::listen::{init_syn, read_to_end};
    use wz_runtime_coop::stream_link::StreamSocket;
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (engine, _) = world_listener_on(&sim, SESSION_HOST, |config| {
            config.set_listen([
                format!("tcp/{SESSION_HOST}:0"),
                format!("tcp/{SESSION_HOST}:0"),
            ]);
            config.max_faces = 3;
            config.hold_at_most(Some(1));
        });
        let [first, second]: [String; 2] = super::listened(&engine)
            .try_into()
            .expect("both ports are bound, in their rows' order");
        let listener = sim.hand(engine);
        let _held = super::listen::world_client(&sim, &first, 3, 0xc1);
        let _beside = super::listen::world_client(&sim, &second, 4, 0xc2);
        sim.turns_until("a link on each address", || listener.faces_up() == 2);
        let past = raw_dial(&first, 5);
        past.write(&init_syn(0xc3)).expect("the InitSyn goes");
        let mut read = Vec::new();
        sim.turns_with_time(10, "the link past the count to be refused", || {
            read_to_end(&past, &mut read)
        });
        assert_eq!(listener.faces_up(), 2, "the two stand");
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
/// `accept_pending` would admit it where the build admits more than one handshake at once. Turned
/// red by an entry's rows counted each on its own, or, in such a build, by the session's budget
/// read for a row whose entry states one.
#[test]
fn the_addresses_of_one_entry_share_its_budget() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (_listener, [first, second]) = two_ports(
            &sim,
            &[share(0, 1), share(0, 1)],
            wz_session_core::caps::MAX_ACCEPT_PENDING.min(4),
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
                    listen_shares: ListenShares::of(&[share(0, 1), share(0, 1)])
                        .expect("one entry of two rows"),
                    ..config
                })
                .asking(|asks| crate::OpenAsks {
                    zid: super::config_zid(0x6d),
                    ..asks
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

/// The two ports a session of the tests below lists, the second held by another node.
const LISTED: [&str; 2] = ["tcp/10.0.0.2:7447", "tcp/10.0.0.2:7448"];

/// Another session of the world that holds the second port of [`LISTED`] until it is let go of.
fn holding_the_second(sim: &Sim) -> HandedSession {
    let (holder, held) = world_listener_on(sim, SESSION_HOST, |config| {
        config.asks.zid = config_zid(0xb1);
        config.set_listen([LISTED[1]]);
    });
    assert_eq!(held, LISTED[1], "CONTROL: the port is held");
    sim.hand(holder)
}

/// An open that requires its ports and finds the second of two held by another node fails naming
/// that one, and lets the first go: a session that lists the first alone opens on it at once. The
/// CONTROL is the second port, which another session holds. Turned red by an open that goes on with
/// the port it has (`LinkPlan::judge_ports`), or by a refused open that keeps the port it bound.
#[test]
fn a_required_port_held_elsewhere_fails_the_open_and_lets_the_port_before_it_go() {
    let sim = Sim::new(0x14_0001);
    let _holder = holding_the_second(&sim);
    let listing = |ports: &[&str]| {
        let config = client_config()
            .with(|config| CoopConfig {
                whatami: WhatAmI::Peer,
                persistence: OpenPersistence {
                    listen: OpenRetry::Once,
                    listen_required: true,
                    ..OpenPersistence::default()
                },
                ..config
            })
            .asking(|asks| crate::OpenAsks {
                zid: config_zid(0xa1),
                ..asks
            })
            .listen(ports.iter().copied());
        let policy = crate::engine::resolve_policy(&config);
        sim.open_ip_keyed(SESSION_HOST, config, policy, crate::OpenKeyIds::none())
    };
    assert!(
        matches!(
            listing(&LISTED).err(),
            Some(OpenError::Listen(EndpointRefusal {
                endpoint: EndpointAt::Listen(1),
                why: Refusal::Link(_),
                ..
            }))
        ),
        "the refusal names the second port"
    );
    let alone = listing(&LISTED[..1]).expect("the refused open let the first port go");
    assert_eq!(super::listened(&alone), LISTED[..1]);
}

/// Under `listen-in-background` an open that requires no port and finds the second of two held by
/// another node opens on the first, whose peer it takes, and listens on the second once the node
/// lets it go, whose peer it takes too. The CONTROL is the second port while it is held, which the
/// session does not list. Turned red by an open that fails for the port it could not bind, or by a
/// port never tried again (`LinkSupervisor::port_due_again`). The clock is moved 10 ms a turn.
#[cfg(feature = "listen-in-background")]
#[test]
fn a_port_held_at_the_open_is_listened_on_beside_the_port_that_opened_once_it_is_free() {
    use wz_session_core::policy::ListenInBackground;

    let sim = Sim::new(0x14_0002);
    let holder = holding_the_second(&sim);
    let (listener, first) = world_listener_under(
        &sim,
        SESSION_HOST,
        |config| {
            config.set_listen(LISTED);
            config.persistence = OpenPersistence {
                listen: OpenRetry::For { ms: 60_000 },
                listen_required: false,
                ..OpenPersistence::default()
            };
        },
        |config| {
            let mut policy = crate::engine::resolve_policy(config);
            policy
                .select_listen_in_background(ListenInBackground::On)
                .expect("a build carrying listen-in-background admits on");
            policy
        },
    );
    assert_eq!(first, LISTED[0]);
    let listener = sim.hand(listener);
    let _at_first = world_client(&sim, LISTED[0], 3, 0xc1);
    sim.turns_with_time(10, "the first port's peer", || listener.faces_up() == 1);
    assert_eq!(
        super::listened(&listener),
        LISTED[..1],
        "CONTROL: the second port is held"
    );
    drop(holder);
    sim.turns_with_time(10, "the second port to be listened on", || {
        super::listened(&listener) == LISTED
    });
    let _at_second = world_client(&sim, LISTED[1], 4, 0xc2);
    sim.turns_with_time(10, "a peer on each port", || listener.faces_up() == 2);
}
