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
    #[cfg(not(wz_told_at_once))]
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
    /// each heard once. The CONTROLs are a token told while the group has room, the drops counted and
    /// nothing sent while it has none. Turned red by a group told nothing again
    /// (`GroupNotes::tell_untold`), or by a drop that leaves nothing owed (`GroupTx::owe_telling`).
    #[cfg(feature = "push")]
    #[test]
    fn a_token_a_full_group_had_no_room_for_is_told_once_it_has() {
        use wz_capi_port::SubscriberSink;
        use wz_session_core::locality::Locality;
        use wz_session_core::publish_options::PublishOptions;
        use wz_session_core::sink::SampleRef;

        use super::super::counted;

        /// The keys of the tokens told the full group: the first is held, the others dropped.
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
                    drops.and_then(|drops| counted(drops + 2)),
                    "CONTROL: all but the held one were dropped, in a callback: {in_callback}"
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
}

/// A group owed a declaration, whose socket refuses the telling too and keeps none of it, leaves its
/// row due on the row's tick, and is told it within that tick of the socket's room. The CONTROLs
/// are the row due later than the tick while its members are owed nothing, the token told as it was
/// declared, and nothing taken while the socket is full. Turned red by a row whose due leaves out
/// what its members are owed (`GroupPump::due_us`).
#[cfg(feature = "app-transport")]
#[test]
fn a_telling_the_full_socket_refuses_again_is_told_within_the_rows_tick() {
    use std::sync::atomic::Ordering::SeqCst;
    use wz_capi_port::{ListenerAsk, SessionDrive, WireKey};
    use wz_runtime_coop::ClockSource;
    use wz_session_core::app_link_table::ProgramEvent;

    use super::{each_seed, Sim};

    /// The token told with room, and the one declared while there is none.
    const KEYS: [&str; 2] = ["demo/untold/standing", "demo/untold/refused"];
    /// How far a turn moves the clock, in milliseconds.
    const STEP_MS: u64 = 10;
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
        assert!(!due_on_tick(), "CONTROL: a row owed nothing");
        socket.full.store(true, SeqCst);
        declare(KEYS[1]);
        step();
        assert_eq!(told(), [1, 0], "CONTROL: the full socket takes nothing");
        assert!(due_on_tick(), "the row is due while its members are owed");
        socket.full.store(false, SeqCst);
        let link = socket.link.lock().unwrap().expect("the group was joined");
        let _ = transport.event(link, ProgramEvent::Writable);
        let room = sim.clock().now_us();
        while told() == [1, 0] && sim.clock().now_us() - room <= tick {
            sim.advance_ms(STEP_MS);
            step();
        }
        assert_eq!(
            told(),
            [1, 1],
            "told within the row's tick, and none told again"
        );
        SessionDrive::close(&*member);
    });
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

/// The end of what a session asked its group, a liveliness subscriber's Interest, which its full
/// socket refuses and keeps none of, is told within the row's tick of the socket's room, once. The
/// CONTROLs are the same end told at once while the socket has room, and nothing taken while it has
/// none. Turned red by an end the socket refused taken as told (the `InterestEnds` arm of
/// `tell_group`), or by a row whose due leaves it out (`GroupFace::owe_ends`).
#[cfg(all(feature = "app-transport", not(wz_told_at_once)))]
#[test]
fn an_asks_end_the_full_socket_refuses_is_told_within_the_rows_tick() {
    use std::sync::atomic::Ordering::SeqCst;
    use wz_capi_port::{ListenerAsk, LivelinessSink, SessionDrive, WireKey};
    use wz_runtime_coop::ClockSource;
    use wz_session_core::app_link_table::ProgramEvent;
    use wz_session_core::declare::liveliness_sample::LivelinessSample;

    use super::{each_seed, Sim};

    /// How far a turn moves the clock, in milliseconds.
    const STEP_MS: u64 = 10;
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (socket, transport, member) = super::open_on_program_socket(&sim, false);
        let step = || {
            for _ in 0..8 {
                SessionDrive::step_once(&*member, 0).expect("the session steps");
            }
        };
        let took = || socket.took.lock().unwrap().len();
        let subscribe = || {
            member
                .declare_entity_on_wire(
                    "demo/untold/**",
                    WireKey::literal(),
                    None,
                    ListenerAsk::liveliness_subscriber(
                        false,
                        LivelinessSink::shared(|_: LivelinessSample<'_>| {}),
                    ),
                )
                .expect("the subscriber is declared")
                .id
        };
        let first = subscribe();
        let second = subscribe();
        step();
        let asked = took();
        member.undeclare_entity(first);
        step();
        assert_eq!(took(), asked + 1, "CONTROL: an end told with room");
        socket.full.store(true, SeqCst);
        member.undeclare_entity(second);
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
