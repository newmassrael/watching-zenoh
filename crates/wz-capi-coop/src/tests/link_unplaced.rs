// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What the log says, at either end, of a link that arrives at a listener with no face free for it:
//! the listener names the peer and the bound it holds, at the first such link and at each doubling,
//! and the node that dialled tells each of its tries by its endpoint and by how the handshake ended.
//! A link past the count its address states is told as one past the faces is, and no end of a link the
//! node did not dial is told as one of an endpoint it dials.

use wz_session_core::policy::LinkRefusal;

use super::listen::{
    closed_by_peer, host, raw_dial, refusing, world_client, world_listener_under,
    world_listening_on,
};
use super::sim::{each_seed, HandedSession, Sim, SESSION_HOST};
use super::{client_config, config_zid, warnings};
use crate::{CoopConfig, OpenPersistence, OpenRetry};

/// A listener of the world that holds one face at most and refuses a link past it as `value` says,
/// that face held by the client handed back, and the endpoint it listens on; nothing of either is
/// told from here on.
fn full_listener(sim: &Sim, value: LinkRefusal) -> (HandedSession, HandedSession, String) {
    warnings::keep();
    let (full, endpoint) = world_listener_under(
        sim,
        SESSION_HOST,
        |config| config.max_faces = 1,
        |config| refusing(config, value),
    );
    let full = sim.hand(full);
    let held = world_client(sim, &endpoint, 3, 0xc1);
    sim.turns_until("the one face to be up", || full.faces_up() == 1);
    drop((warnings::take(), warnings::take_of_links()));
    (full, held, endpoint)
}

/// The lines of the links the session took no face for since the last look.
fn told_of_unplaced() -> Vec<String> {
    let mut told = warnings::take();
    told.retain(|line| line.contains("the session does not take it"));
    told
}

/// Each link past the one face a listener may hold is closed, and told by its peer's locator and by
/// `max_faces` at the first, the second and the fourth, whichever way the peer is refused; once the
/// face is free a link is taken and nothing is told. Turned red by a refusal told of nowhere or at
/// every link (`Session::refuse_unplaced`), or one that names no peer (`tell_unplaced`).
#[test]
fn a_link_past_max_faces_is_told_at_each_doubling_with_its_peer() {
    each_seed(|seed| {
        for value in [LinkRefusal::Fin, LinkRefusal::CloseWithReason] {
            let sim = Sim::new(seed);
            let (full, held, endpoint) = full_listener(&sim, value);
            for refusals in 1..=5 {
                let over = raw_dial(&endpoint, 4);
                sim.turns_until("the listener, full, to close the link", || {
                    closed_by_peer(&over)
                });
                let told = told_of_unplaced();
                if ![1, 2, 4].contains(&refusals) {
                    assert_eq!(told, [""; 0], "{value:?}, link {refusals}");
                    continue;
                }
                let [line] = told.as_slice() else {
                    panic!("{value:?}, link {refusals}: {told:?}");
                };
                assert!(
                    line.starts_with(&format!("link from tcp/{}:", host(4))),
                    "{value:?}: {line}"
                );
                assert!(
                    line.ends_with(&format!(
                        ": the session does not take it: none of the 1 links it takes is free; \
                         {refusals} so far"
                    )),
                    "{value:?}: {line}"
                );
            }
            drop(held);
            sim.turns_until("the face to be free", || full.faces_up() == 0);
            let _taken = world_client(&sim, &endpoint, 5, 0xc2);
            sim.turns_until("the next link to be up", || full.faces_up() == 1);
            assert_eq!(told_of_unplaced(), [""; 0], "{value:?}: a link it took");
        }
    });
}

/// A link past the handshakes a listener takes at once is closed under `accept-pending-close` and
/// told by its peer's locator and by `accept_pending` at each doubling. Turned red by a refusal told
/// of only where the session holds as many links as it may (`close_unplaced`).
#[cfg(feature = "accept-pending-close")]
#[test]
fn a_link_past_the_handshakes_under_way_is_told_as_it_is_closed() {
    use wz_session_core::policy::AcceptPendingClose;
    each_seed(|seed| {
        let sim = Sim::new(seed);
        warnings::keep();
        let (listener, endpoint) = world_listener_under(
            &sim,
            SESSION_HOST,
            |config| {
                config.accept_pending = 1;
                config.timeouts.accepting_inactivity_ms = 60_000;
            },
            |config| {
                let mut policy = crate::engine::resolve_policy(config);
                policy
                    .select_accept_pending_close(AcceptPendingClose::On)
                    .expect("a build carrying accept-pending-close admits both values");
                policy
            },
        );
        let _listener = sim.hand(listener);
        let _pending = raw_dial(&endpoint, 3);
        sim.turns_to_rest();
        assert_eq!(
            told_of_unplaced(),
            [""; 0],
            "CONTROL: one is inside the bound"
        );
        for closed in 1..=3 {
            let past = raw_dial(&endpoint, 4);
            sim.turns_until("the link past the bound to be closed", || {
                closed_by_peer(&past)
            });
            let told = told_of_unplaced();
            if closed == 3 {
                assert_eq!(told, [""; 0], "link {closed}");
                continue;
            }
            let [line] = told.as_slice() else {
                panic!("link {closed}: {told:?}");
            };
            assert!(
                line.starts_with(&format!("link from tcp/{}:", host(4)))
                    && line.ends_with(&format!(
                        "as many handshakes as its accept_pending admits are under way; \
                         {closed} so far"
                    )),
                "{line}"
            );
        }
    });
}

/// A `udp/` port that lets go of a source's `InitSyn` tells the log which source and why, at the
/// first and at each doubling: nothing else says so, as the source is not answered and its peer may
/// not ask again. CONTROL: a source the listener has room for is told of nowhere. Turned red by a
/// source let go of with no word of it (`UdpPort::tell_let_go`).
#[cfg(feature = "udp-listen")]
#[test]
fn a_udp_source_the_port_lets_go_of_is_told_with_its_cause() {
    use core::net::SocketAddr;
    use wz_session_core::{caps, WhatAmI};

    each_seed(|seed| {
        let sim = Sim::new(seed);
        warnings::keep();
        let listener = SocketAddr::new(SESSION_HOST, 7447);
        let engine = sim.open_ip(
            client_config()
                .with(|config| CoopConfig {
                    whatami: WhatAmI::Peer,
                    accept_pending: 1,
                    ..config
                })
                .listen(vec![format!("udp/{listener}")]),
        );
        let held = sim.udp_stand_in_dialling(host(3), listener, 0xc1, WhatAmI::Client);
        sim.reads_until(&engine, "the first peer's link", || held.established());
        sim.rest(&engine);
        assert_eq!(warnings::take_of_links(), [""; 0], "CONTROL: it had room");
        let mut sources = Vec::new();
        for _ in 0..caps::UDP_PORT_SLOTS + 2 {
            let source = sim.udp_stand_in_dialling(host(4), listener, 0xd0, WhatAmI::Client);
            sim.turn();
            source.freeze();
            sources.push(source);
            let _ = wz_capi_port::SessionDrive::read(&*engine, false);
        }
        let told = warnings::take_of_links();
        let lines: Vec<_> = told
            .iter()
            .filter(|line| line.starts_with("a port let go of a datagram from udp/"))
            .collect();
        let first = lines.first().expect("the first is told");
        assert!(
            first.contains(&format!("udp/{}:", host(4))) && first.ends_with("; 1 so far"),
            "{first}"
        );
        for (at, line) in lines.iter().enumerate() {
            assert!(line.ends_with(&format!("; {} so far", 1 << at)), "{line}");
        }
    });
}

/// A node that dials a full listener, and again while its open's retry lasts, tells each try by its
/// endpoint and by how the handshake ended: closed by the peer where the listener says why, with what
/// it said, and its link lost where it ends the link alone; the last, which the open's end may cut, by that. The CONTROL is the listener's own line of the first.
/// Turned red by a try told of nowhere (`FaceUp::keep`), by one word for every end of a handshake
/// (`Refusal::cause`), or by a Close's reason left out (`EndpointRefusal::told`).
#[test]
fn a_dial_a_full_listener_refuses_is_told_at_each_try_by_how_it_ended() {
    each_seed(|seed| {
        for (value, how, said) in [
            (
                LinkRefusal::Fin,
                "handshake_link_lost",
                ": closed by the peer",
            ),
            (
                LinkRefusal::CloseWithReason,
                "handshake_closed_by_peer",
                ": the peer is full (native 4)",
            ),
        ] {
            // What the link was told of the end is read where a build tells causes.
            let said = if cfg!(feature = "call-cause") {
                said
            } else {
                ""
            };
            let how = &*format!("{how}{said}");
            let sim = Sim::new(seed);
            let (_full, _held, endpoint) = full_listener(&sim, value);
            // The open waits between two tries with nothing of the world due.
            sim.spend_idle_waits();
            let config = client_config()
                .with(|config| CoopConfig {
                    persistence: OpenPersistence {
                        connect: OpenRetry::For { ms: 1_000 },
                        ..config.persistence
                    },
                    ..config
                })
                .asking(|asks| crate::OpenAsks {
                    zid: config_zid(0xc2),
                    ..asks
                })
                .dial(vec![endpoint]);
            let policy = crate::engine::resolve_policy(&config);
            let opened = sim.open_ip_keyed(host(4), config, policy, crate::OpenKeyIds::none());
            assert!(opened.is_err(), "{value:?}: no face came free");
            let mut told = warnings::take_of_links();
            told.retain(|line| line.starts_with("dial "));
            assert!(told.len() > 1, "{value:?}: each try is told: {told:?}");
            // The open's own end cuts the try under way then, which no word had ended.
            let (last, ended) = told.split_last().expect("told of a try");
            assert!(
                ended.iter().all(|line| *line == format!("dial 0: {how}")),
                "{value:?}: {told:?}"
            );
            assert!(
                [how, "handshake_unanswered"].contains(&last.trim_start_matches("dial 0: ")),
                "{value:?}: {told:?}"
            );
            assert!(
                told_of_unplaced()
                    .first()
                    .is_some_and(|line| line.ends_with("; 1 so far")),
                "{value:?}: CONTROL: the listener told of the first"
            );
        }
    });
}

/// All the lines this thread's sessions told of their links and of what they went on without, since
/// the last look.
fn told_of_links() -> Vec<String> {
    let mut told = warnings::take();
    told.append(&mut warnings::take_of_links());
    told
}

/// The one line of `told`, which names the link by the peer on the host `10.0.0.{last}`.
fn one_link_from(told: &[String], last: u8, of: &str) -> String {
    let [line] = told else {
        panic!("{of}: {told:?}");
    };
    assert!(
        line.starts_with(&format!("link from tcp/{}:", host(last))),
        "{of}: {line}"
    );
    line.clone()
}

/// Each link past the count its address states is told by its peer's locator, by the address and by
/// `max_links` at the first, the second and the fourth, whichever way the peer is refused, and
/// nothing else is told of any of them: the node dialled none. Turned red by a refusal told as the
/// end of an endpoint dialled, by one told at every link (`LinkSupervisor::count_full`), or by one
/// that names no peer or no count (`tell_taken_ended`).
#[cfg(all(
    feature = "link-capacity",
    any(feature = "connectivity", feature = "listen-set")
))]
#[test]
fn a_link_past_the_count_of_its_address_is_told_at_each_doubling_with_its_peer() {
    use super::listen::init_syn;
    use wz_runtime_coop::stream_link::StreamSocket;
    each_seed(|seed| {
        for value in [LinkRefusal::Fin, LinkRefusal::CloseWithReason] {
            let sim = Sim::new(seed);
            warnings::keep();
            let (listener, endpoint) = world_listener_under(
                &sim,
                SESSION_HOST,
                |config| config.hold_at_most(Some(1)),
                |config| refusing(config, value),
            );
            let listener = sim.hand(listener);
            let _held = world_client(&sim, &endpoint, 3, 0xc1);
            sim.turns_until("the address's one link", || listener.faces_up() == 1);
            assert_eq!(told_of_links(), [""; 0], "CONTROL: {value:?}: a link taken");
            for refusals in 1..=5 {
                let of = format!("{value:?}, link {refusals}");
                let over = raw_dial(&endpoint, 4);
                over.write(&init_syn(0xd0)).expect("the InitSyn goes");
                sim.turns_until("the full address to close the link", || {
                    closed_by_peer(&over)
                });
                sim.turns_to_rest();
                let told = told_of_links();
                if ![1, 2, 4].contains(&refusals) {
                    assert_eq!(told, [""; 0], "{of}");
                    continue;
                }
                let line = one_link_from(&told, 4, &of);
                assert!(
                    line.ends_with(&format!(
                        ": the session does not take it: none of the max_links 1 of \
                         tcp/{SESSION_HOST}:0 is free; {refusals} so far"
                    )),
                    "{of}: {line}"
                );
            }
        }
    });
}

/// A link whose address fills while its handshake runs is refused as that ends, and told as one
/// refused at its first message is. Turned red by a refusal of the OpenSyn alone told otherwise
/// (`LinkBook::reserve`).
#[cfg(all(
    feature = "link-capacity",
    any(feature = "connectivity", feature = "listen-set")
))]
#[test]
fn a_link_refused_behind_its_answer_is_told_by_the_count_of_its_address() {
    use super::listen::{answer_init_ack, init_acked};
    if wz_session_core::caps::MAX_ACCEPT_PENDING < 2 {
        return;
    }
    each_seed(|seed| {
        let sim = Sim::new(seed);
        warnings::keep();
        let (listener, endpoint) = world_listener_under(
            &sim,
            SESSION_HOST,
            |config| {
                config.accept_pending = 2;
                config.hold_at_most(Some(1));
            },
            |config| refusing(config, LinkRefusal::Fin),
        );
        let listener = sim.hand(listener);
        let mut first = raw_dial(&endpoint, 3);
        let mut second = raw_dial(&endpoint, 4);
        let first_ack = init_acked(&sim, &mut first, 0xc1);
        let second_ack = init_acked(&sim, &mut second, 0xc2);
        answer_init_ack(&mut first, &first_ack);
        sim.turns_until("the first link to come up", || listener.faces_up() == 1);
        assert_eq!(told_of_links(), [""; 0], "CONTROL: a link taken");
        answer_init_ack(&mut second, &second_ack);
        sim.turns_until("the link past the count to be refused", || {
            closed_by_peer(&second)
        });
        sim.turns_to_rest();
        let line = one_link_from(&told_of_links(), 4, "refused at its OpenSyn");
        assert!(
            line.contains("none of the max_links 1 of tcp/") && line.ends_with("; 1 so far"),
            "{line}"
        );
    });
}

/// Two addresses count what they refuse apart: the first link past the second's count is its first,
/// behind two past the first's. Turned red by one count for the session.
#[cfg(all(feature = "link-capacity", feature = "listen-set"))]
#[test]
fn each_address_tells_the_links_past_its_count_by_itself() {
    use super::listen::{init_syn, world_listener_on};
    use wz_runtime_coop::stream_link::StreamSocket;
    each_seed(|seed| {
        let sim = Sim::new(seed);
        warnings::keep();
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
        let _held = world_client(&sim, &first, 3, 0xc1);
        let _beside = world_client(&sim, &second, 4, 0xc2);
        sim.turns_until("a link on each address", || listener.faces_up() == 2);
        drop(told_of_links());
        for (endpoint, so_far) in [(&first, 1), (&first, 2), (&second, 1)] {
            let past = raw_dial(endpoint, 5);
            past.write(&init_syn(0xd0)).expect("the InitSyn goes");
            sim.turns_until("the full address to close the link", || {
                closed_by_peer(&past)
            });
            sim.turns_to_rest();
            let line = one_link_from(&told_of_links(), 5, endpoint);
            assert!(
                line.ends_with(&format!("; {so_far} so far")),
                "{endpoint}: {line}"
            );
        }
    });
}

/// The end of a handshake of a link taken off a port is told by its peer, and not as one of an
/// endpoint the node dials: it dials none. Turned red by an end that names every link's endpoint one
/// to dial (`SessionState::carry`).
#[test]
fn a_taken_link_whose_handshake_ends_is_told_by_its_peer() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        warnings::keep();
        let (listener, endpoint) =
            world_listener_under(&sim, SESSION_HOST, |_| {}, crate::engine::resolve_policy);
        let listener = sim.hand(listener);
        let gone = raw_dial(&endpoint, 4);
        sim.turns_until("the listener to take the link", || {
            listener.links_held() == 1
        });
        drop(gone);
        sim.turns_until("the link that said nothing to go", || {
            listener.links_held() == 0
        });
        sim.turns_to_rest();
        let line = one_link_from(&told_of_links(), 4, "a peer that left");
        assert!(line.contains(": its handshake ended: handshake_"), "{line}");
    });
}

/// The end of a handshake of a link taken off a port says whether its peer left or did not answer:
/// one silent until the listener's own time for it is spent, before its first message or behind the
/// InitAck, is told unanswered, one that ends its stream there as a link lost, and one that sends a
/// Close as closed by the peer. Over `tcp/` and, where the build listens on it, over `udp/`, whose
/// peer has no end of a stream to tell and no link before its first message. Turned red by a deadline
/// of the accepted handshake that names no end of its own (`wz_session_core::drive`'s
/// `end_cause_of`), told then as whatever ends the link behind it.
#[test]
fn a_taken_links_end_tells_a_peer_that_left_from_one_that_did_not_answer() {
    use super::listen::{init_syn, waiting};
    use wz_runtime_coop::stream_link::StreamSocket;
    /// A Close of the session behind the stream's two bytes of length, its reason generic.
    const CLOSE: [u8; 4] = [2, 0, 0x23, 0];
    #[derive(Clone, Copy, Debug, PartialEq)]
    enum Peer {
        Silent,
        Ends,
        Closes,
    }
    let ends = [
        (Peer::Silent, "handshake_unanswered"),
        (Peer::Ends, "handshake_link_lost"),
        (Peer::Closes, "handshake_closed_by_peer"),
    ];
    let told_once_gone = |sim: &Sim, listener: &HandedSession, of: &str| {
        for _ in 0..100 {
            if listener.links_held() == 0 {
                break;
            }
            sim.advance_ms(100);
            sim.turns_to_rest();
        }
        assert_eq!(listener.links_held(), 0, "{of}: the link stands");
        sim.turns_to_rest();
        told_of_links()
    };
    each_seed(|seed| {
        for (peer, how) in ends {
            for asked in [false, true] {
                let of = format!("tcp, {peer:?}, asked: {asked}");
                let sim = Sim::new(seed);
                warnings::keep();
                let (listener, endpoint) =
                    world_listener_under(&sim, SESSION_HOST, |_| {}, crate::engine::resolve_policy);
                let listener = sim.hand(listener);
                let link = raw_dial(&endpoint, 4);
                if asked {
                    link.write(&init_syn(0xd0)).expect("the InitSyn goes");
                }
                sim.turns_until("the listener to take the link", || {
                    listener.links_held() == 1
                });
                sim.turns_to_rest();
                assert_eq!(waiting(&link) > 0, asked, "CONTROL: {of}: its InitAck");
                assert_eq!(told_of_links(), [""; 0], "CONTROL: {of}: under way");
                if peer == Peer::Closes {
                    link.write(&CLOSE).expect("the Close goes");
                }
                let link = (peer != Peer::Ends).then_some(link);
                let line = one_link_from(&told_once_gone(&sim, &listener, &of), 4, &of);
                assert!(
                    line.ends_with(&format!(": its handshake ended: {how}")),
                    "{of}: {line}"
                );
                drop(link);
            }
            #[cfg(feature = "udp-listen")]
            if peer != Peer::Ends {
                use core::net::SocketAddr;
                use wz_runtime_coop::udp_link::DatagramSocket;
                let of = format!("udp, {peer:?}");
                let sim = Sim::new(seed);
                warnings::keep();
                let at = SocketAddr::new(SESSION_HOST, 7447);
                let listener = sim.hand(
                    sim.open_ip(
                        client_config()
                            .with(|config| CoopConfig {
                                whatami: wz_session_core::WhatAmI::Peer,
                                ..config
                            })
                            .listen(vec![format!("udp/{at}")]),
                    ),
                );
                let mut link = super::sim::SimUdpSocket::bind(SocketAddr::new(host(4), 7449))
                    .expect("the peer's socket");
                link.send_to(at, &init_syn(0xd0)[2..])
                    .expect("the InitSyn goes");
                sim.turns_until("the listener to take the link", || {
                    listener.links_held() == 1
                });
                sim.turns_until("CONTROL: the listener's InitAck", || {
                    matches!(link.try_recv(&mut [0; 512]), Ok(Some(_)))
                });
                assert_eq!(told_of_links(), [""; 0], "CONTROL: {of}: under way");
                if peer == Peer::Closes {
                    link.send_to(at, &CLOSE[2..]).expect("the Close goes");
                }
                let told = told_once_gone(&sim, &listener, &of);
                assert_eq!(
                    told,
                    [format!(
                        "link from udp/{}:7449: its handshake ended: {how}",
                        host(4)
                    )],
                    "{of}"
                );
            }
        }
    });
}

/// The end of a handshake with an endpoint the node dials says the same: a node silent from the
/// first, or behind its InitAck, is told unanswered, in the log and as what the open is refused
/// with, whose cause is a time run out, over `tcp/` and over `udp/`. A dialled link its node ends is told
/// otherwise beside this (`a_dial_a_full_listener_refuses_is_told_at_each_try_by_how_it_ended`). Turned red by a deadline of the
/// dialled handshake that names no end of its own (`end_cause_of`).
#[cfg(feature = "link-times")]
#[test]
fn a_dialled_handshake_no_one_answers_is_told_so_by_the_log_and_the_open() {
    use super::CatchAll;
    use crate::OpenError;
    use wz_session_core::transport_refusal::{EndpointAt, EndpointRefusal, HandshakeLoss, Refusal};
    const ZID: u8 = 0xd2;
    each_seed(|seed| {
        for scheme in ["tcp", "udp"] {
            for answers_init in [false, true] {
                let of = format!("{scheme}, answers its Init: {answers_init}");
                let sim = Sim::new(seed);
                warnings::keep();
                let at = core::net::SocketAddr::new(host(7), 7447);
                let node = if scheme == "tcp" {
                    sim.tcp_stand_in(at, ZID, CatchAll::None)
                } else {
                    sim.stand_in_as(at, ZID, CatchAll::None)
                };
                if answers_init {
                    node.freeze_after_an_answer();
                } else {
                    node.freeze();
                }
                sim.spend_idle_waits();
                let refused = sim.refusal_of(
                    client_config()
                        .with(|config| CoopConfig {
                            open_timeout_ms: 2_000,
                            ..config
                        })
                        .dial(vec![format!("{scheme}/{at}")]),
                );
                let unanswered = EndpointRefusal::new(
                    EndpointAt::Dial(0),
                    Refusal::HandshakeEnded(HandshakeLoss::Unanswered),
                );
                #[cfg(feature = "call-cause")]
                assert_eq!(
                    unanswered.cause.kind,
                    wz_session_core::link::LinkCauseKind::Timeout,
                    "{of}"
                );
                assert_eq!(refused, Some(OpenError::Unreachable(unanswered)), "{of}");
                let mut told = warnings::take_of_links();
                told.retain(|line| line.starts_with("dial "));
                assert!(
                    !told.is_empty()
                        && told
                            .iter()
                            .all(|line| line == "dial 0: handshake_unanswered"),
                    "{of}: {told:?}"
                );
            }
        }
    });
}

/// The end of a handshake with an endpoint attached apart from the config is told as one named so,
/// and not as the first endpoint the config lists: the node here lists none. The CONTROL is the full
/// listener's own line. Turned red by an end that names every link's endpoint one to dial.
#[test]
fn an_attached_endpoint_whose_handshake_ends_is_told_as_named() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (_full, _held, endpoint) = full_listener(&sim, LinkRefusal::Fin);
        let (node, _) =
            world_listening_on(&sim, host(4), |config| config.asks.zid = config_zid(0xa3));
        node.attach_face(&endpoint).expect("the dial is begun");
        let mut told = Vec::new();
        sim.turns_until("the attached link's end to be told", || {
            told.append(&mut told_of_links());
            told.iter().any(|line| line.contains("handshake_"))
        });
        assert!(
            told.iter()
                .any(|line| line.starts_with("link from tcp/") && line.contains("links it takes")),
            "CONTROL: {told:?}"
        );
        assert!(
            told.iter()
                .any(|line| line.starts_with("named 0: handshake_")),
            "{told:?}"
        );
        assert!(
            !told.iter().any(|line| line.starts_with("dial ")),
            "{told:?}"
        );
    });
}
