// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a session declares or asks while its group's socket has no room for the whole wait of it:
//! the group is told it once the socket takes datagrams again (`GroupNotes::tell_untold`), so no
//! member lives on without a declaration that stands, nor a subscriber without what it asked.

/// The group on the world's sockets, its send hold on: it keeps the first datagram the full socket
/// refuses, so each test tells one more than those it means to be dropped.
#[cfg(feature = "multicast-send-hold")]
mod held {
    use std::net::{IpAddr, Ipv4Addr};
    use std::sync::{Arc, Mutex};

    use wz_capi_port::{ListenerAsk, LivelinessSink, PeerLists, SessionDrive, WireKey};
    use wz_runtime_coop::ClockSource;
    use wz_session_core::declare::liveliness_sample::{LivelinessSample, LivelinessSampleKind};

    use super::super::{each_seed, hold_member_of, open_member_under, Sim, GROUP_AT};
    use crate::tests::world_group::MemberEngine;
    use crate::EngineHold;

    /// The keys a liveliness subscriber heard alive, in the order it heard them.
    type Alive = Arc<Mutex<Vec<String>>>;

    /// The other member of the group, on a host of its own.
    fn open_other(sim: &Sim) -> EngineHold<MemberEngine> {
        let at = IpAddr::V4(Ipv4Addr::new(10, 0, 0, 5));
        open_member_under(sim, at, 0xb2, |_| {}, |_| {})
    }

    /// Declare a token on `key` of `member`.
    fn token(member: &MemberEngine, key: &str) {
        member
            .declare_entity_on_wire(key, WireKey::literal(), None, ListenerAsk::token(()))
            .expect("the token is declared");
    }

    /// Subscribe to the tokens under `demo/untold` of `member`, those that stand among them.
    fn alive_on(member: &MemberEngine) -> Alive {
        let alive: Alive = Arc::default();
        let into = Arc::clone(&alive);
        let sink = LivelinessSink::shared(move |sample: LivelinessSample<'_>| {
            assert_eq!(sample.kind, LivelinessSampleKind::Put, "no token goes");
            into.lock().unwrap().push(sample.keyexpr.to_owned());
        });
        member
            .declare_entity_on_wire(
                "demo/untold/**",
                WireKey::literal(),
                None,
                ListenerAsk::liveliness_subscriber(true, sink),
            )
            .expect("the subscriber is declared");
        alive
    }

    /// The tokens a session declares while its group has no room for them, by a call of the program's
    /// or inside a callback of the session's read, reach the other member once the group has room,
    /// each heard once, and those the group is owed are counted dropped only where each waited for its
    /// room. The CONTROLs are a token told while the group has room and nothing sent while it has none.
    /// Turned red by a group told nothing again (`GroupNotes::tell_untold`), by a refusal that leaves
    /// nothing owed (`GroupTx::owe_telling`), or by a try counted as a wait (`GroupTx::tells`).
    #[cfg(feature = "push")]
    #[test]
    fn a_token_a_full_group_had_no_room_for_is_told_once_it_has() {
        use wz_capi_port::SubscriberSink;
        use wz_session_core::locality::Locality;
        use wz_session_core::publish_options::PublishOptions;
        use wz_session_core::sink::SampleRef;

        use super::super::counted;

        /// How many of them the link counts dropped as they are told: each that waited for its room,
        /// in a build that tells each as it is made (`wz_told_at_once`), and none that is tried once.
        const COUNTED: usize = if cfg!(wz_told_at_once) { 2 } else { 0 };
        /// The keys of the tokens told the full group: the first is held, the others owed to it.
        const TOLD: [&str; 3] = ["demo/untold/a", "demo/untold/b", "demo/untold/c"];
        const CALL: &str = "demo/untold-call";
        for in_callback in [false, true] {
            each_seed(|seed| {
                let sim = Sim::new(seed);
                let member = hold_member_of(&sim);
                let other = open_other(&sim);
                let other_turned = sim.beside(&other);
                let member_turned = sim.beside(&member);
                let alive = alive_on(&other);
                let heard = |keys: &[&str]| {
                    let alive = alive.lock().unwrap();
                    keys.iter().all(|key| alive.iter().any(|told| told == key))
                };
                token(&member, "demo/untold/before");
                sim.turns_with_time(10, "CONTROL: a token told with room", || {
                    heard(&["demo/untold/before"])
                });
                let drops = member.group_congestion_drops();
                let called = Arc::new(Mutex::new(false));
                if in_callback {
                    let (declares, called) = (member.clone(), Arc::clone(&called));
                    member
                        .declare_entity_on_wire(
                            CALL,
                            WireKey::literal(),
                            None,
                            ListenerAsk::subscriber(
                                Locality::Any,
                                SubscriberSink::shared(move |_: &SampleRef<'_>| {
                                    TOLD.iter().for_each(|key| token(&declares, key));
                                    *called.lock().unwrap() = true;
                                }),
                            ),
                        )
                        .expect("the subscriber is declared");
                }
                sim.turns_to_rest();
                // The member's read stands still while the other's put comes, and the group then fills.
                drop(member_turned);
                if in_callback {
                    other
                        .publish_on_wire_all(
                            CALL,
                            &WireKey::literal(),
                            b"call",
                            &PublishOptions::put().with_locality(Locality::Remote),
                        )
                        .expect("the put is sent");
                }
                sim.fill_group(GROUP_AT);
                let sent = sim.sent_to_group(GROUP_AT);
                let member_turned = sim.beside(&member);
                if in_callback {
                    sim.turns_until("the callback", || *called.lock().unwrap());
                } else {
                    TOLD.iter().for_each(|key| token(&member, key));
                }
                assert_eq!(
                    sim.sent_to_group(GROUP_AT),
                    sent,
                    "CONTROL: nothing was sent, in a callback: {in_callback}"
                );
                assert_eq!(
                    member.group_congestion_drops(),
                    drops.and_then(|drops| counted(drops + COUNTED)),
                    "what is told as it is made is counted once its wait ends, and what is told \
                     again is not, in a callback: {in_callback}"
                );
                sim.drain_group(GROUP_AT);
                sim.turns_with_time(10, "each token of the full group", || heard(&TOLD));
                sim.turns_to_rest();
                let mut told = alive.lock().unwrap().split_off(1);
                told.sort();
                assert_eq!(told, TOLD, "each once, in a callback: {in_callback}");
                drop((member_turned, other_turned));
                SessionDrive::close(&*other);
                SessionDrive::close(&*member);
            });
        }
    }

    /// A token undeclared while its group has no room for it is heard dead by the other member once the
    /// group has room, once and before the token declared on its key after it, and the undeclaration
    /// waits for none of it. The CONTROLs are the token heard alive while the group has room, nothing
    /// sent while it has none, and a token that stands heard dead by nobody. Turned red by an end the
    /// full group refused left owed to nobody (`Session::tell_groups_ends`), by one told behind
    /// what stands (`GroupNotes::tell_untold`), or by the token declared again told ahead of it
    /// (`GroupFace::holds_back`).
    #[cfg(not(wz_told_at_once))]
    #[test]
    fn a_tokens_end_a_full_group_had_no_room_for_is_told_once_it_has() {
        const GOES: &str = "demo/untold/goes";
        const STANDS: &str = "demo/untold/stands";
        /// When the token is declared on its key again: while the group is full, or once it has room.
        #[derive(Clone, Copy, Debug, PartialEq)]
        enum Declared {
            Full,
            Room,
        }
        for again in [None, Some(Declared::Full), Some(Declared::Room)] {
            each_seed(|seed| {
                let sim = Sim::new(seed);
                let member = hold_member_of(&sim);
                let other = open_other(&sim);
                let turned = [&other, &member].map(|session| sim.beside(session));
                let heard: Arc<Mutex<Vec<(LivelinessSampleKind, String)>>> = Arc::default();
                let into = Arc::clone(&heard);
                let sink = LivelinessSink::shared(move |sample: LivelinessSample<'_>| {
                    let told = (sample.kind, sample.keyexpr.to_owned());
                    into.lock().unwrap().push(told);
                });
                other
                    .declare_entity_on_wire(
                        "demo/untold/**",
                        WireKey::literal(),
                        None,
                        ListenerAsk::liveliness_subscriber(true, sink),
                    )
                    .expect("the subscriber is declared");
                let of = |key: &str| -> Vec<LivelinessSampleKind> {
                    let heard = heard.lock().unwrap();
                    let on_key = heard.iter().filter(|(_, told)| told == key);
                    on_key.map(|(kind, _)| *kind).collect()
                };
                let goes = member
                    .declare_entity_on_wire(GOES, WireKey::literal(), None, ListenerAsk::token(()))
                    .expect("the token is declared")
                    .id;
                token(&member, STANDS);
                sim.turns_with_time(10, "CONTROL: the tokens told with room", || {
                    of(GOES).len() == 1 && of(STANDS).len() == 1
                });
                sim.turns_to_rest();
                sim.fill_group(GROUP_AT);
                // The hold keeps the first message the full socket refuses.
                token(&member, "demo/held");
                let sent = sim.sent_to_group(GROUP_AT);
                let before = sim.clock().now_us();
                member.undeclare_entity(goes);
                assert_eq!(
                    sim.clock().now_us(),
                    before,
                    "the undeclaration waits for no room"
                );
                if again == Some(Declared::Full) {
                    token(&member, GOES);
                }
                sim.turns_to_rest();
                assert_eq!(
                    sim.sent_to_group(GROUP_AT),
                    sent,
                    "CONTROL: nothing was sent"
                );
                assert_eq!(of(GOES).len(), 1, "CONTROL: nothing heard of it");
                sim.drain_group(GROUP_AT);
                // Ahead of the row's step, which tells the end.
                if again == Some(Declared::Room) {
                    token(&member, GOES);
                }
                let ends = 2 + usize::from(again.is_some());
                sim.turns_with_time(10, "the token's end", || of(GOES).len() >= ends);
                sim.turns_to_rest();
                let (put, delete) = (LivelinessSampleKind::Put, LivelinessSampleKind::Delete);
                assert_eq!(
                    of(GOES),
                    [put, delete, put][..ends],
                    "declared again: {again:?}"
                );
                assert_eq!(of(STANDS), [put], "CONTROL: what stands is not ended");
                assert!(!member.owes_retractions(), "its row is let go of once told");
                drop(turned);
                SessionDrive::close(&*other);
                SessionDrive::close(&*member);
            });
        }
    }

    /// A liveliness subscriber whose Interest its full group had no room for hears, once the group has
    /// room, the token the other member declared while it was alone in the group. The CONTROL is that
    /// the subscriber heard nothing while the group was full. Turned red by a walk that tells the
    /// group what stands and leaves out what the session asks (`replay::tell_group_again`).
    #[test]
    fn a_liveliness_ask_a_full_group_had_no_room_for_is_asked_once_it_has() {
        each_seed(|seed| {
            let sim = Sim::new(seed);
            let other = open_other(&sim);
            token(&other, "demo/untold/alone");
            let member = hold_member_of(&sim);
            let turned = [&other, &member].map(|session| sim.beside(session));
            let listed = || [&other, &member].map(|member| member.group_member_zids().len());
            sim.turns_with_time(10, "the members to list each other", || listed() == [1, 1]);
            sim.turns_to_rest();
            sim.fill_group(GROUP_AT);
            token(&member, "demo/held");
            let alive = alive_on(&member);
            assert!(alive.lock().unwrap().is_empty(), "CONTROL: nothing heard");
            sim.drain_group(GROUP_AT);
            sim.turns_with_time(10, "the token to be heard", || {
                !alive.lock().unwrap().is_empty()
            });
            assert_eq!(*alive.lock().unwrap(), ["demo/untold/alone"]);
            drop(turned);
            SessionDrive::close(&*other);
            SessionDrive::close(&*member);
        });
    }

    /// The tokens a session declared while its group had no room for them leave as it closes, each once
    /// and in their order, where the group has room again within the close's own wait for it: the close
    /// waits for that room as for a link's. Where none comes, it waits its whole wait and no longer, and
    /// they are lost. The CONTROL is that none was sent before. Turned red by a close that writes what
    /// a group has room for and waits for no more (`Session::write_rows_left`), or that waits with no end,
    /// and, where the session's read stepped between, by one that leaves what waits for the room to that
    /// read, which steps no more (`GroupNotes::waits_for_room`).
    #[test]
    fn a_close_waits_for_the_room_of_a_full_group_owed_declarations() {
        use super::super::FULL_FOR;
        use crate::tests::sim::SimUdpSocket;
        use std::net::SocketAddr;
        use wz_runtime_coop::udp_link::DatagramSocket;

        const TOLD: [&str; 4] = [
            "demo/untold/a",
            "demo/untold/b",
            "demo/untold/c",
            "demo/untold/d",
        ];
        /// The close's one bound (`Session::close_wait_us`).
        const LINGER_US: u64 = wz_session_core::caps::LINK_CLOSE_LINGER_US as u64;
        let cases = [(FULL_FOR, TOLD.len()), (2 * LINGER_US, 0)];
        for (stepped, (full_us, left)) in [false, true]
            .into_iter()
            .flat_map(|s| cases.map(|c| (s, c)))
        {
            each_seed(|seed| {
                let sim = Sim::new(seed);
                let member = hold_member_of(&sim);
                let host = IpAddr::V4(Ipv4Addr::new(192, 0, 2, 200));
                let mut reader = SimUdpSocket::bind(SocketAddr::new(host, GROUP_AT.port()))
                    .expect("a host of its own");
                reader.receive_group(GROUP_AT);
                // Each look of the close takes its millisecond of the clock, as a host's does.
                sim.waits_block();
                sim.spend_idle_waits();
                sim.fill_group_for(GROUP_AT, full_us);
                let sent = sim.sent_to_group(GROUP_AT);
                TOLD.iter().for_each(|key| token(&member, key));
                for _ in 0..usize::from(stepped) * 8 {
                    SessionDrive::step_once(&*member, 0).expect("the session steps");
                }
                assert_eq!(sim.sent_to_group(GROUP_AT), sent, "CONTROL");

                let began_us = sim.clock().now_us();
                SessionDrive::close(&*member);
                let took_us = sim.clock().now_us() - began_us;
                let mut buf = vec![0; usize::from(u16::MAX)];
                let mut named = Vec::new();
                while let Ok(Some(got)) = reader.try_recv(&mut buf) {
                    let texts = buf[..got.len].windows(TOLD[0].len());
                    named.extend(
                        texts.filter_map(|text| TOLD.iter().position(|key| key.as_bytes() == text)),
                    );
                }
                assert_eq!(
                    named,
                    (0..left).collect::<Vec<_>>(),
                    "full for {full_us} us, closed in {took_us} us, stepped: {stepped}"
                );
                if left == 0 {
                    assert!(
                        (LINGER_US..full_us).contains(&took_us),
                        "closed in {took_us} us"
                    );
                } else {
                    assert!(took_us < LINGER_US, "closed in {took_us} us");
                }
            });
        }
    }
}

/// A group owed a declaration, whose program's socket refuses the telling too and keeps none of it, is
/// told it by the first step after the program says the socket has room, the clock standing, and its
/// row asks for no look of the socket before that. The CONTROLs are the token told as it was declared,
/// and nothing taken while the socket is full. Turned red by a row that is due again on its tick
/// while the socket has no room, or whose wait leaves the room out (`GroupPump::due_us`), or by a
/// refused JOIN that has the row due at once each time a telling takes it ahead (`GroupTx::join_met`),
/// whose reads look at the clock without rest.
#[cfg(feature = "app-transport")]
#[test]
fn a_telling_the_full_socket_refuses_again_is_told_at_its_room() {
    use std::sync::atomic::Ordering::SeqCst;
    use wz_capi_port::{ListenerAsk, SessionDrive, WireKey};
    use wz_runtime_coop::ClockSource;
    use wz_session_core::app_link_table::ProgramEvent;

    use super::{each_seed, Sim};

    /// The token told with room, and the one declared while there is none.
    const KEYS: [&str; 2] = ["demo/untold/standing", "demo/untold/refused"];
    // The interval of the group's JOINs (`super::open_on_program_socket`).
    const JOIN_MS: u64 = 60_000;
    // What the full socket refuses first: the telling, or the group's own JOIN, which each send after
    // it takes ahead of itself.
    for join_first in [false, true] {
        each_seed(|seed| {
            let sim = Sim::new(seed);
            let (socket, transport, member) = super::open_on_program_socket(&sim, false);
            // The session's read, as many times as leaves it nothing due at this reading of the clock.
            let step = || {
                for _ in 0..8 {
                    SessionDrive::step_once(&*member, 0).expect("the session steps");
                }
            };
            let told = || {
                let took = socket.took.lock().unwrap();
                KEYS.map(|key| {
                    let names = |datagram: &&Vec<u8>| {
                        let mut texts = datagram.windows(key.len());
                        texts.any(|bytes| bytes == key.as_bytes())
                    };
                    took.iter().filter(names).count()
                })
            };
            let declare = |key: &str| {
                member
                    .declare_entity_on_wire(key, WireKey::literal(), None, ListenerAsk::token(()))
                    .expect("the token is declared");
            };
            declare(KEYS[0]);
            step();
            assert_eq!(told(), [1, 0], "CONTROL: told as it was declared");
            let tick = u64::from(crate::engine::GROUP_TICK_MS) * 1_000;
            let due_on_tick = || {
                let due = member.group_row_due_us().expect("the group's row");
                due <= sim.clock().now_us() + tick
            };
            assert!(!due_on_tick(), "a row owed nothing");
            socket.full.store(true, SeqCst);
            if join_first {
                sim.advance_ms(JOIN_MS);
                step();
            }
            declare(KEYS[1]);
            step();
            assert_eq!(told(), [1, 0], "CONTROL: the full socket takes nothing");
            assert!(
                !due_on_tick(),
                "the row waits for the room, a JOIN first: {join_first}"
            );
            socket.full.store(false, SeqCst);
            let link = socket.link.lock().unwrap().expect("the group was joined");
            let _ = transport.event(link, ProgramEvent::Writable);
            step();
            // A silence of a JOIN's interval is past the lease: the members let go of the node, which
            // says all it holds behind the JOIN they know it anew by.
            let again = usize::from(join_first && cfg!(wz_group_tokens_first));
            assert_eq!(told(), [1 + again, 1], "told at the room");
            for _ in 0..3 {
                sim.advance_ms(tick / 1_000);
                step();
            }
            assert_eq!(told(), [1 + again, 1], "and none told again");
            SessionDrive::close(&*member);
        });
    }
}

/// A close says in its one line the declarations its group was never told, each by its number and with
/// its bytes, as it says what its links left. The CONTROL is a group told both, which no line names.
/// Turned red by a group that counts what it owes and leaves it out of the close's line
/// (`GroupFace::count_untold`).
#[cfg(all(
    feature = "app-transport",
    feature = "link-facts",
    not(wz_told_at_once)
))]
#[test]
fn a_close_says_what_its_group_was_never_told() {
    use std::sync::atomic::Ordering::SeqCst;
    use wz_capi_port::{ListenerAsk, SessionDrive, WireKey};

    use super::{each_seed, Sim};
    use crate::tests::warnings;

    const KEYS: [&str; 2] = ["demo/untold/first", "demo/untold/second"];
    for full in [false, true] {
        each_seed(|seed| {
            warnings::keep();
            let sim = Sim::new(seed);
            let (socket, _transport, member) = super::open_on_program_socket(&sim, false);
            let step = || {
                for _ in 0..8 {
                    SessionDrive::step_once(&*member, 0).expect("the session steps");
                }
            };
            step();
            socket.full.store(full, SeqCst);
            for key in KEYS {
                member
                    .declare_entity_on_wire(key, WireKey::literal(), None, ListenerAsk::token(()))
                    .expect("the token is declared");
            }
            step();
            let _ = warnings::take_of_links();
            SessionDrive::close(&*member);
            let mut told = warnings::take_of_links();
            told.retain(|line| line.contains("never left"));
            let lost = member.messages_lost_on_the_books();
            if !full {
                assert_eq!((told, lost), (Vec::new(), 0), "CONTROL: seed {seed:#x}");
                return;
            }
            let [line] = told.as_slice() else {
                panic!("one line, seed {seed:#x}: {told:?}");
            };
            let mut numbers = line.split(' ').filter_map(|word| word.parse::<u64>().ok());
            let (messages, bytes) = (numbers.next(), numbers.next());
            assert_eq!(messages, Some(KEYS.len() as u64), "seed {seed:#x}: {line}");
            let least = KEYS.iter().map(|key| key.len() as u64).sum();
            assert!(bytes > Some(least), "seed {seed:#x}: {line}");
        });
    }
}

/// A token a session that no step of the program's drives declared while the program's stack was full
/// leaves once, as the session closes, where the program makes room while the close waits; where it
/// makes none the close ends all the same, and so of one whose session stepped between. No wait of it
/// is bounded at a look, as the program says when it has room. The CONTROLs are the token told with
/// room, and nothing taken while the stack is full. Turned red by a close that waits for the room of
/// its links and not of its groups (`Session::write_rows_left`), and by one that names no room of a
/// program's link (`Session::rest_for_room`).
#[cfg(feature = "app-transport")]
#[test]
fn a_close_waits_for_the_room_the_programs_stack_makes_for_its_group() {
    use std::sync::atomic::Ordering::SeqCst;
    use std::sync::Arc;
    use wz_capi_port::{ListenerAsk, SessionDrive, WireKey};
    use wz_runtime_coop::session_drive::LOOK_US;
    use wz_runtime_coop::ClockSource;
    use wz_session_core::app_link_table::ProgramEvent;

    use super::{each_seed, Sim};

    const KEYS: [&str; 2] = ["demo/untold/standing", "demo/untold/refused"];
    for (makes_room, stepped) in [(true, false), (false, false), (true, true), (false, true)] {
        each_seed(|seed| {
            let sim = Sim::new(seed);
            let (socket, transport, member) = super::open_on_program_socket(&sim, false);
            let step = || {
                for _ in 0..8 {
                    SessionDrive::step_once(&*member, 0).expect("the session steps");
                }
            };
            let told = || {
                let took = socket.took.lock().unwrap();
                KEYS.map(|key| {
                    let names = |datagram: &&Vec<u8>| {
                        let mut texts = datagram.windows(key.len());
                        texts.any(|bytes| bytes == key.as_bytes())
                    };
                    took.iter().filter(names).count()
                })
            };
            let declare = |key: &str| {
                member
                    .declare_entity_on_wire(key, WireKey::literal(), None, ListenerAsk::token(()))
                    .expect("the token is declared");
            };
            declare(KEYS[0]);
            step();
            assert_eq!(told(), [1, 0], "CONTROL: told as it was declared");
            socket.full.store(true, SeqCst);
            declare(KEYS[1]);
            if stepped {
                step();
            }
            assert_eq!(told(), [1, 0], "CONTROL: the full stack takes nothing");
            sim.spend_idle_waits();
            if makes_room {
                let socket = Arc::clone(&socket);
                sim.beside_idle_wait(
                    || true,
                    move || {
                        socket.full.store(false, SeqCst);
                        let link = socket.link.lock().unwrap().expect("the group was joined");
                        let _ = transport.event(link, ProgramEvent::Writable);
                    },
                );
            }
            let began_us = sim.clock().now_us();
            let _ = sim.take_waits();
            SessionDrive::close(&*member);
            // The close waited the lease out, so the members let go of the node, which says all it
            // holds behind the JOIN they know it anew by.
            let again = makes_room && cfg!(wz_group_tokens_first);
            assert_eq!(
                told(),
                [1 + usize::from(again), usize::from(makes_room)],
                "room: {makes_room}, stepped: {stepped}"
            );
            let waits = sim.take_waits();
            assert!(
                !waits.contains(&LOOK_US),
                "room: {makes_room}, stepped: {stepped}: {waits:?}"
            );
            assert!(sim.clock().now_us() > began_us, "CONTROL: the close waited");
        });
    }
}

/// The end of what a session asked its group, a publisher's Interest, which its full socket refuses
/// and keeps none of, is told within the row's tick of the socket's room, once. The
/// CONTROLs are the same end told at once while the socket has room, and nothing taken while it has
/// none. A liveliness subscriber's ask has none (`docs/group-token-knowledge.md`, rule 4). Turned red by
/// an end the socket refused taken as told (the `InterestEnds` arm of `tell_group`), or by a row whose
/// due leaves it out (`GroupFace::owe_ends`).
#[cfg(all(feature = "app-transport", feature = "push", not(wz_told_at_once)))]
#[test]
fn an_asks_end_the_full_socket_refuses_is_told_within_the_rows_tick() {
    use std::sync::atomic::Ordering::SeqCst;
    use wz_capi_port::group::GroupDeclarations;
    use wz_capi_port::{FilterPlane, SessionDrive, WireKey};
    use wz_runtime_coop::ClockSource;
    use wz_session_core::app_link_table::ProgramEvent;
    use wz_session_core::declare_form::InterestAsk;
    use wz_session_core::locality::Locality;

    use super::{each_seed, Sim};

    /// How far a turn moves the clock, in milliseconds.
    const STEP_MS: u64 = 10;
    each_seed(|seed| {
        let sim = Sim::new(seed);
        // The members are asked what a publisher's filter counts in this dialect alone.
        let mut config =
            super::super::group_stack::member_config(1, super::super::group_stack::GROUP);
        config.groups[0].declarations = GroupDeclarations::Mapped;
        let (socket, transport, member) =
            super::open_on_program_socket_from(&sim, false, config, |_| {}, |_, _| {});
        let step = || {
            for _ in 0..8 {
                SessionDrive::step_once(&*member, 0).expect("the session steps");
            }
        };
        let took = || socket.took.lock().unwrap().len();
        let publisher_on = |key: &str| {
            member
                .declare_write_filter(
                    FilterPlane::Subscribers,
                    key,
                    &WireKey::literal(),
                    Some(InterestAsk {
                        mapping_id: 0,
                        suffix: Some(key),
                        aggregate: false,
                    }),
                    Locality::Remote,
                    None,
                )
                .expect("the publisher's filter is declared")
                .id
        };
        let first = publisher_on("demo/untold/1");
        let second = publisher_on("demo/untold/2");
        step();
        let asked = took();
        member.undeclare_write_filter(first);
        step();
        assert_eq!(took(), asked + 1, "CONTROL: an end told with room");
        socket.full.store(true, SeqCst);
        member.undeclare_write_filter(second);
        step();
        assert_eq!(took(), asked + 1, "CONTROL: the full socket takes nothing");
        socket.full.store(false, SeqCst);
        let link = socket.link.lock().unwrap().expect("the group was joined");
        let _ = transport.event(link, ProgramEvent::Writable);
        let tick = u64::from(crate::engine::GROUP_TICK_MS) * 1_000;
        let room = sim.clock().now_us();
        while took() == asked + 1 && sim.clock().now_us() - room <= tick {
            sim.advance_ms(STEP_MS);
            step();
        }
        assert_eq!(took(), asked + 2, "told within the row's tick");
        for _ in 0..3 {
            sim.advance_ms(tick / 1_000);
            step();
        }
        assert_eq!(took(), asked + 2, "and once");
        SessionDrive::close(&*member);
    });
}

/// A group whose program's stack says it has no room, while its members are owed what stands of the
/// session's declarations told in turns, is waited for: with its row stepped each time it falls due and
/// at nothing else, the session reads the clock no more over seconds than its own dues have it, and what
/// is owed leaves at the instant the stack has room, then the rest in its turns, each once. The CONTROLs
/// are that the walk had begun as the stack filled, that the stack took nothing meanwhile, and that no
/// turn of it had ended the walk. The JOIN that stands for the KeepAlives there was no room for, or for
/// itself where one fell due, leaves once, ahead of what is owed. Turned red by a refused send that
/// wakes the session's own read (`GroupTx::join_met`), by a row due again after each refusal, on the
/// interval of the turns or on the group's tick (`GroupPump::due_us`), by a wait that names the
/// group's input alone (`GroupFace::input`), and by a KeepAlive or a JOIN refused and forgotten
/// (`GroupTx::own_sends`).
#[cfg(all(
    feature = "app-transport",
    feature = "interest-answer",
    feature = "push",
    feature = "query",
    any(
        feature = "threads",
        all(feature = "listen", feature = "multicast-beside-unicast")
    )
))]
#[test]
fn a_group_with_no_room_is_waited_for_and_not_looked_at() {
    use std::sync::atomic::Ordering::SeqCst;
    use wz_capi_port::{ListenerAsk, SessionDrive, SubscriberSink, WireKey};
    use wz_runtime_coop::ClockSource;
    use wz_session_core::app_link_table::ProgramEvent;
    use wz_session_core::locality::Locality;
    use wz_session_core::policy::DeclarationSyncPacing;
    use wz_session_core::sink::SampleRef;

    use super::{each_seed, Sim};
    use crate::tests::group_stack::source;
    use crate::tests::group_wire::beacon;

    const KEYS: [&str; 4] = [
        "demo/untold/one",
        "demo/untold/two",
        "demo/untold/three",
        "demo/untold/four",
    ];
    /// The member that arrives once they stand.
    const LATE: u8 = 7;
    /// Between two turns of what is told again, and how long the stack has no room, in milliseconds.
    const TURN_MS: u64 = 3;
    const FULL_MS: u64 = 3_400;
    /// The most readings of the clock the session's own dues of that time call for: its KeepAlives'.
    const READINGS: usize = 40;
    /// The interval of the group's JOINs (`super::open_on_program_socket`), and how long before the
    /// next the stack fills where one falls due meanwhile, in milliseconds.
    const JOIN_MS: u64 = 60_000;
    const AHEAD_MS: u64 = 1_500;
    for join_due in [false, true] {
        each_seed(|seed| {
            let sim = Sim::new(seed);
            let (socket, transport, member) =
                super::open_on_program_socket_under(&sim, false, |limits, policy| {
                    policy
                        .select_declaration_sync_pacing(DeclarationSyncPacing::On)
                        .expect("a test build keeps each value of the pacing");
                    limits
                        .select_declaration_sync_burst_messages(1)
                        .expect("a test build takes a burst of one");
                    limits
                        .select_declaration_sync_interval_ms(TURN_MS as usize)
                        .expect("a test build takes the interval");
                });
            let step = || SessionDrive::step_once(&*member, 0).expect("the session steps");
            let waits_room = || member.group_waits().iter().any(|wait| wait.room);
            // How often the stack took each key.
            let told = || {
                let took = socket.took.lock().unwrap();
                KEYS.map(|key| {
                    let names = |datagram: &&Vec<u8>| {
                        let mut texts = datagram.windows(key.len());
                        texts.any(|bytes| bytes == key.as_bytes())
                    };
                    took.iter().filter(names).count()
                })
            };
            let link = socket.link.lock().unwrap().expect("the group was joined");
            for key in KEYS {
                member
                    .declare_entity_on_wire(
                        key,
                        WireKey::literal(),
                        None,
                        ListenerAsk::subscriber(
                            Locality::Any,
                            SubscriberSink::shared(|_: &SampleRef<'_>| {}),
                        ),
                    )
                    .expect("the subscriber is declared");
            }
            (0..8).for_each(|_| step());
            assert_eq!(told(), [1; 4], "CONTROL: each told as it was declared");
            if join_due {
                sim.advance_ms(JOIN_MS - AHEAD_MS);
                (0..8).for_each(|_| step());
            }
            transport
                .received(link, &beacon(LATE), Some(&source(LATE)))
                .expect("the transport takes the beacon");
            let mut waited_ms = 0;
            while told() == [1; 4] {
                assert!(waited_ms < 1_000, "CONTROL: the member is told what stands");
                sim.advance_ms(1);
                waited_ms += 1;
                step();
            }
            let begun = told();
            assert_ne!(begun, [2; 4], "CONTROL: its walk goes on in turns");
            assert!(
                !waits_room(),
                "CONTROL: a stack with room is not waited for"
            );

            socket.full.store(true, SeqCst);
            let sent = socket.took.lock().unwrap().len();
            let clock = sim.clock();
            let (from_us, before) = (clock.now_us(), member.clock_reads());
            let until_us = from_us + FULL_MS * 1_000;
            // The session's read: it sleeps to its row's next due, or until its wake ends the wait.
            let mut steps = 0;
            loop {
                if !member.takes_wake() {
                    let due_us = member.group_row_due_us().expect("the group's row");
                    if due_us >= until_us {
                        break;
                    }
                    sim.advance_us(due_us.saturating_sub(clock.now_us()));
                }
                step();
                steps += 1;
                let readings = member.clock_reads() - before;
                assert!(
                steps.max(readings) <= READINGS,
                "seed {seed:#x}, a JOIN due {join_due}: {steps} steps and {readings} readings of the \
                 clock within {} ms of no room",
                (clock.now_us() - from_us) / 1_000
            );
            }
            sim.advance_us(until_us.saturating_sub(clock.now_us()));
            assert_eq!(
                socket.took.lock().unwrap().len(),
                sent,
                "CONTROL: the stack took nothing"
            );
            assert!(
                waits_room(),
                "seed {seed:#x}: a read's wait ends at the room"
            );

            socket.full.store(false, SeqCst);
            let _ = transport.event(link, ProgramEvent::Writable);
            step();
            assert_eq!(
                told().iter().sum::<usize>(),
                begun.iter().sum::<usize>() + 1,
                "seed {seed:#x}: the next leaves at the instant of the room"
            );
            let joins = || {
                let took = socket.took.lock().unwrap();
                let is_join = |datagram: &Vec<u8>| crate::tests::is_beacon(datagram);
                let after = &took[sent..];
                let first = after.first().is_some_and(is_join);
                (
                    first,
                    after.iter().filter(|datagram| is_join(datagram)).count(),
                )
            };
            assert_eq!(
                joins(),
                (true, 1),
                "seed {seed:#x}, a JOIN due {join_due}: a JOIN leaves first, and once"
            );
            for _ in 0..KEYS.len() * 2 {
                sim.advance_ms(TURN_MS);
                step();
            }
            assert_eq!(
                told(),
                [2; 4],
                "seed {seed:#x}: each once more, in its turn"
            );
            assert!(!waits_room(), "seed {seed:#x}: nothing is owed");
            SessionDrive::close(&*member);
        });
    }
}

/// Whatever a session owes a group whose program's stack has no room, its threads rest: the read
/// between its dues, and the thread that keeps the session's leases beside it between its turns. What
/// is owed comes while there is no room: a token declared, one undeclared, a member met and a member's
/// Interest. The CONTROL is that the stack took nothing meanwhile. Turned red by anything of the
/// group's that ends the read's wait with no room come (`GroupPump::due_us`, `GroupTx::join_met`).
#[cfg(all(
    feature = "app-transport",
    feature = "interest-answer",
    feature = "lease-beside-read",
    feature = "multicast-beside-unicast",
    feature = "push",
    feature = "query",
    feature = "queryable",
    feature = "threads"
))]
#[test]
fn a_session_that_owes_a_group_with_no_room_rests() {
    use std::sync::atomic::Ordering::SeqCst;
    use wz_capi_port::{ListenerAsk, SessionDrive, WireKey};
    use wz_runtime_coop::ClockSource;
    use wz_session_core::frame_encode::encode_frame_with_interest;
    use wz_session_core::interest_build::{build_interest_exact, InterestKinds};
    use wz_session_core::policy::LeaseBesideRead;

    use super::{each_seed, Sim};
    use crate::tests::group_stack::source;
    use crate::tests::group_wire::beacon;

    const MET: u8 = 7;
    const LATE: u8 = 8;
    /// How long the stack has no room, and the most steps and readings of the clock of that time.
    const FULL_MS: u64 = 8_000;
    const MOST: usize = 100;
    let owings = [
        "nothing",
        "a token",
        "an end",
        "a member met",
        "an Interest",
        "all",
    ];
    each_seed(|seed| {
        let mut restless = Vec::new();
        for owing in owings {
            for join_ms in [2_500, 60_000] {
                for beside in [false, true] {
                    let sim = Sim::new(seed);
                    let (socket, transport, member) = super::open_on_program_socket_stating(
                        &sim,
                        false,
                        |config| config.groups[0].profile.join_interval_ms = join_ms,
                        |_, policy| {
                            let beside = if beside {
                                LeaseBesideRead::On
                            } else {
                                LeaseBesideRead::Off
                            };
                            policy
                                .select_lease_beside_read(beside)
                                .expect("a test build keeps each value");
                        },
                    );
                    let step = || SessionDrive::step_once(&*member, 0).expect("the session steps");
                    let link = socket.link.lock().unwrap().expect("the group was joined");
                    let hand_in = |from: u8, datagram: &[u8]| {
                        transport
                            .received(link, datagram, Some(&source(from)))
                            .expect("the stack takes the datagram");
                    };
                    let declare = |key: &str| {
                        member
                            .declare_entity_on_wire(
                                key,
                                WireKey::literal(),
                                None,
                                ListenerAsk::token(()),
                            )
                            .expect("the token is declared")
                            .id
                    };
                    let stands = declare("demo/rest/standing");
                    hand_in(MET, &beacon(MET));
                    for _ in 0..8 {
                        step();
                        sim.advance_ms(crate::engine::GROUP_TICK_MS.into());
                    }
                    socket.full.store(true, SeqCst);
                    let sent = socket.took.lock().unwrap().len();
                    let is = |what: &str| owing == what || owing == "all";
                    if is("a token") {
                        declare("demo/rest/refused");
                    }
                    if is("an end") {
                        member.undeclare_entity(stands);
                    }
                    if is("a member met") {
                        hand_in(LATE, &beacon(LATE));
                    }
                    if is("an Interest") {
                        let asked = Some((0, Some("demo/rest/**")));
                        let interest =
                            build_interest_exact(5, InterestKinds::TOKENS, true, false, asked)
                                .expect("an Interest");
                        hand_in(MET, &encode_frame_with_interest(0, interest, true));
                    }
                    let clock = sim.clock();
                    let (from_us, before) = (clock.now_us(), member.clock_reads());
                    let until_us = from_us + FULL_MS * 1_000;
                    let (mut steps, mut turns, mut lease_us) = (0, 0, from_us);
                    while steps + turns < MOST * 4 {
                        let now_us = clock.now_us();
                        if beside && now_us >= lease_us {
                            let next_ms = member.own_lease_turn().expect("the session is open");
                            lease_us = now_us.saturating_add(next_ms.saturating_mul(1_000));
                            turns += 1;
                            continue;
                        }
                        let left_us = member.rests_us(now_us);
                        if left_us != 0 {
                            let next_us = now_us.saturating_add(left_us);
                            let next_us = if beside {
                                next_us.min(lease_us)
                            } else {
                                next_us
                            };
                            if next_us >= until_us {
                                break;
                            }
                            sim.advance_us(next_us - now_us);
                            if next_us != now_us + left_us {
                                continue;
                            }
                        }
                        step();
                        steps += 1;
                    }
                    let readings = member.clock_reads() - before;
                    assert_eq!(
                        socket.took.lock().unwrap().len(),
                        sent,
                        "CONTROL: the stack took nothing"
                    );
                    if steps.max(turns).max(readings) > MOST {
                        restless.push(format!(
                            "{owing}, JOINs each {join_ms} ms, leases beside {beside}: {steps} steps, \
                             {turns} turns, {readings} readings in {} ms",
                            (clock.now_us() - from_us) / 1_000
                        ));
                    }
                    SessionDrive::close(&*member);
                }
            }
        }
        assert!(restless.is_empty(), "seed {seed:#x}: {restless:#?}");
    });
}

/// A session whose read waits for the room of a group that owes a member met its JOIN is not woken by
/// what else the program says on that group: each token declared offers the JOIN first, which the full
/// stack refuses, and the read has nothing to do before the room comes. The CONTROLs are that the read
/// waits for the room, that the stack took nothing, and that it has each token once there is room.
/// Turned red by a JOIN refused (`GroupTx::join_met`) or a token owed (`GroupTx::owe_telling`) that
/// wakes the read each time.
#[cfg(all(
    feature = "app-transport",
    feature = "interest-answer",
    feature = "lease-beside-read",
    feature = "multicast-beside-unicast",
    feature = "push",
    feature = "query",
    feature = "queryable",
    feature = "threads"
))]
#[test]
fn a_read_that_waits_for_a_full_group_is_woken_by_no_join_refused() {
    use std::sync::atomic::Ordering::SeqCst;
    use wz_capi_port::{ListenerAsk, SessionDrive, WireKey};
    use wz_runtime_coop::ClockSource;
    use wz_session_core::app_link_table::ProgramEvent;

    use super::{each_seed, Sim};
    use crate::tests::group_stack::source;
    use crate::tests::group_wire::beacon;

    const LATE: u8 = 8;
    const TOKENS: usize = 16;
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (socket, transport, member) = super::open_on_program_socket(&sim, false);
        let step = || SessionDrive::step_once(&*member, 0).expect("the session steps");
        let link = socket.link.lock().unwrap().expect("the group was joined");
        let declare = |key: &str| {
            member
                .declare_entity_on_wire(key, WireKey::literal(), None, ListenerAsk::token(()))
                .expect("the token is declared");
        };
        let key_of = |at: usize| format!("demo/woken/{at:02}");
        socket.full.store(true, SeqCst);
        let sent = socket.took.lock().unwrap().len();
        transport
            .received(link, &beacon(LATE), Some(&source(LATE)))
            .expect("the stack takes the datagram");
        declare("demo/woken/first");
        for _ in 0..8 {
            step();
        }
        assert!(
            member.group_waits().iter().any(|wait| wait.room),
            "CONTROL: the read waits for the room, seed {seed:#x}"
        );
        let clock = sim.clock();
        let woken: Vec<usize> = (0..TOKENS)
            .filter(|&at| {
                declare(&key_of(at));
                let due = member.rests_us(clock.now_us()) == 0;
                if due {
                    step();
                }
                due
            })
            .collect();
        assert_eq!(
            socket.took.lock().unwrap().len(),
            sent,
            "CONTROL: the stack took nothing, seed {seed:#x}"
        );
        assert_eq!(
            woken, [0_usize; 0],
            "the tokens that woke it, seed {seed:#x}"
        );
        socket.full.store(false, SeqCst);
        let _ = transport.event(link, ProgramEvent::Writable);
        for _ in 0..64 {
            step();
            sim.advance_ms(crate::engine::GROUP_TICK_MS.into());
        }
        let took = socket.took.lock().unwrap();
        for at in 0..TOKENS {
            let key = key_of(at);
            assert!(
                took.iter().any(|datagram| datagram
                    .windows(key.len())
                    .any(|text| text == key.as_bytes())),
                "CONTROL: {key} was told, seed {seed:#x}"
            );
        }
        drop(took);
        SessionDrive::close(&*member);
    });
}

/// An entity the full socket refused the declaration of, and which the answer to a member's Interest
/// named since, is told to end once it is undeclared: no member that heard the answer holds it for
/// good, whichever kind it is, and where the socket had room for a part of the answer alone. No end
/// is told of an entity no message named before, which ends a zenoh-pico member's transport
/// (`vendor/zenoh-pico/src/session/interest.c` @ `if (prev_decl == NULL) {`). The CONTROL is the
/// answer, which leaves the members with the entity. Turned red by an end owed to those held as told
/// alone (`Replays::hold_answered`), or by an answer that leaves no mark (`answer_at_once`).
#[cfg(all(
    feature = "app-transport",
    feature = "interest-answer",
    feature = "multicast-beside-unicast",
    feature = "queryable",
    not(wz_told_at_once)
))]
#[test]
fn an_entity_an_answer_named_while_its_declaration_was_owed_is_told_to_end() {
    use std::collections::BTreeSet;
    use std::sync::atomic::Ordering::SeqCst;
    use std::sync::Arc;
    use wz_capi_port::{ListenerAsk, QueryableSink, SessionDrive, SubscriberSink, WireKey};
    use wz_codecs::declare::DeclareVariantIn as V;
    use wz_session_core::app_link_table::ProgramEvent;
    use wz_session_core::frame_encode::encode_frame_with_interest;
    use wz_session_core::interest_build::{build_interest_exact, InterestKinds};
    use wz_session_core::locality::Locality;
    use wz_session_core::network_message::NetworkMessage;

    use super::{each_seed, ProgramSocket, Sim};
    use crate::tests::group_stack::source;
    use crate::tests::group_wire::{beacon, walk_datagram};

    const ASKING: u8 = 7;

    /// The entities a member that heard all `socket` took holds, each by its kind and id. Panics at
    /// the end of one it does not hold.
    fn held(socket: &ProgramSocket) -> BTreeSet<(u8, u64)> {
        let mut held = BTreeSet::new();
        for datagram in socket.took.lock().unwrap().iter() {
            walk_datagram(datagram, |message| {
                let Some(NetworkMessage::Declare(declare)) = message else {
                    return;
                };
                let (entity, stands) = match &declare.body {
                    V::CodecZenohDeclSubscriber(d) => ((0, d.id), true),
                    V::CodecZenohUndeclSubscriber(d) => ((0, d.id), false),
                    V::CodecZenohDeclQueryable(d) => ((1, d.id), true),
                    V::CodecZenohUndeclQueryable(d) => ((1, d.id), false),
                    V::CodecZenohDeclToken(d) => ((2, d.id), true),
                    V::CodecZenohUndeclToken(d) => ((2, d.id), false),
                    _ => return,
                };
                if stands {
                    held.insert(entity);
                } else {
                    assert!(held.remove(&entity), "the end of one not held: {entity:?}");
                }
            });
        }
        held
    }

    /// Fill `socket` as it is offered the datagram after the first that names an entity.
    fn fill_past_an_answer(socket: &Arc<ProgramSocket>) {
        let into = Arc::clone(socket);
        *socket.inside.lock().unwrap() = Some(Box::new(move || {
            if held(&into).is_empty() {
                fill_past_an_answer(&into);
            } else {
                into.full.store(true, SeqCst);
            }
        }));
    }

    let kinds = [
        ("subscriber", InterestKinds::SUBSCRIBERS),
        ("queryable", InterestKinds::QUERYABLES),
        ("token", InterestKinds::TOKENS),
    ];
    // One entity, and as many of long keys as no one datagram names.
    for (entities, rest) in [(1, 8), (24, 160)] {
        for (kind, asked) in kinds {
            each_seed(|seed| {
                let what = format!("{entities} of {kind}, seed {seed:#x}");
                let sim = Sim::new(seed);
                let (socket, transport, member) = super::open_on_program_socket(&sim, false);
                let step = || {
                    for _ in 0..8 {
                        SessionDrive::step_once(&*member, 0).expect("the session steps");
                    }
                };
                step();
                // The member is met, and hears this session's JOIN, before the socket fills.
                let link = socket.link.lock().unwrap().expect("the group was joined");
                let hand_in = |datagram: &[u8]| {
                    transport
                        .received(link, datagram, Some(&source(ASKING)))
                        .expect("the stack takes the datagram");
                };
                hand_in(&beacon(ASKING));
                for _ in 0..4 {
                    step();
                    sim.advance_ms(crate::engine::GROUP_TICK_MS.into());
                }
                step();
                socket.full.store(true, SeqCst);
                let declared: Vec<_> = (0..entities)
                    .map(|nth| {
                        let asks = match kind {
                            "subscriber" => ListenerAsk::subscriber(
                                Locality::Any,
                                SubscriberSink::shared(
                                    |_: &wz_session_core::sink::SampleRef<'_>| {},
                                ),
                            ),
                            "queryable" => ListenerAsk::queryable(
                                Locality::Any,
                                false,
                                false,
                                QueryableSink::shared(
                                    |_: &wz_session_core::query_sink::QueryRef<'_>,
                                     _: wz_capi_port::QueryRow,
                                     _: wz_capi_port::QblId| {},
                                ),
                            ),
                            _ => ListenerAsk::token(()),
                        };
                        let key = format!("demo/answered/{nth}/{}", "k".repeat(rest));
                        member
                            .declare_entity_on_wire(&key, WireKey::literal(), None, asks)
                            .expect("a session with ids left declares")
                            .id
                    })
                    .collect();
                assert_eq!(held(&socket), BTreeSet::new(), "CONTROL: {what}: none told");

                socket.full.store(false, SeqCst);
                fill_past_an_answer(&socket);
                let _ = transport.event(link, ProgramEvent::Writable);
                let interest = build_interest_exact(
                    5,
                    asked,
                    true,
                    false,
                    Some((0, Some("demo/answered/**"))),
                )
                .expect("an Interest");
                hand_in(&encode_frame_with_interest(0, interest, true));
                step();
                let named = held(&socket).len();
                assert!(named > 0, "CONTROL: {what}: the answer names one");
                assert_eq!(named == entities, entities == 1, "CONTROL: {what}: cut");
                for entity in declared {
                    member.undeclare_entity(entity);
                }

                *socket.inside.lock().unwrap() = None;
                socket.full.store(false, SeqCst);
                let _ = transport.event(link, ProgramEvent::Writable);
                for _ in 0..4 {
                    step();
                    sim.advance_ms(crate::engine::GROUP_TICK_MS.into());
                }
                assert_eq!(held(&socket), BTreeSet::new(), "{what}: each told to end");
                SessionDrive::close(&*member);
            });
        }
    }
}
