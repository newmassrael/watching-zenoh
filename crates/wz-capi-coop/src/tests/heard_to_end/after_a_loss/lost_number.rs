// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A datagram link that lost the declaration of a key's number: the peer is asked for the key of that
//! number, and what it sends on the key is heard from its answer on, or from the declaration on where
//! that only came late. A peer that answers no such ask keeps its link, and what it sends on the key is
//! dropped and told of.

use wz_capi_port::{GetOf, GetOrder, KeyHold, ReplyCallback};
#[cfg(feature = "interest-answer")]
use wz_capi_port::{ListenerAsk, LivelinessSink};
#[cfg(feature = "interest-answer")]
use wz_session_core::declare::liveliness_sample::{LivelinessSample, LivelinessSampleKind};
use wz_session_core::network_message::NetworkMessage;
use wz_session_core::reask::key_ask;
use wz_session_core::reply_sink::ReplyRef;
use wz_session_core::wire_id::ExprId;
use wz_session_core_test_support as fx;

use super::super::super::get::remote_get;
use super::super::super::sim::Beside;
use super::super::super::warnings;
use super::by_a_number::{
    asked, by_number, dialled_a_silent, hears, passes, says, silent_at, taken, Samples, NUMBER,
};
use super::*;

/// How long an ask for a key waits for its answer at the defaults.
const ANSWER_MS: u64 = 1_000;

/// Past every ask of a peer that answers none.
const LONG_MS: u64 = 3 * ROUTER_LEASE_MS;

/// Two sessions of this library with one link over datagrams, both turned by the world.
struct Two {
    hears: EngineHold<IpEngine>,
    says: EngineHold<IpEngine>,
    heard: Samples,
    _turned: [Beside; 2],
}

impl Two {
    /// The one that hears of the role `roles.0` and the one that says of `roles.1`, the first the end
    /// that dials where `hears_dials`, each under `gap`.
    fn open(
        sim: &Sim,
        gap: ReliableGapReconnect,
        roles: (WhatAmI, WhatAmI),
        hears_dials: bool,
    ) -> Self {
        Self::open_under(sim, policy_of(gap), roles, hears_dials)
    }

    /// [`Self::open`], each under `policy`.
    fn open_under(
        sim: &Sim,
        policy: SessionPolicy,
        roles: (WhatAmI, WhatAmI),
        hears_dials: bool,
    ) -> Self {
        Self::open_stated(sim, policy, roles, hears_dials, |config| config)
    }

    /// [`Self::open_under`], the one that hears stated by `hears_as` beside.
    fn open_stated(
        sim: &Sim,
        policy: SessionPolicy,
        roles: (WhatAmI, WhatAmI),
        hears_dials: bool,
        hears_as: impl Fn(super::super::super::Stated) -> super::super::super::Stated,
    ) -> Self {
        const HEARS: u8 = 0xb1;
        let node = |host: IpAddr, zid: u8, whatami: WhatAmI, dials: bool| {
            let stated = client_config();
            let stated = if zid == HEARS {
                hears_as(stated)
            } else {
                stated
            };
            let config = stated
                .with(|config| crate::CoopConfig { whatami, ..config })
                .asking(|asks| crate::OpenAsks {
                    zid: super::super::super::config_zid(zid),
                    ..asks
                });
            let at = format!("udp/{LISTENER}");
            let config = if dials {
                config.dial(vec![at])
            } else {
                config.listen(vec![at])
            };
            let engine = sim
                .open_ip_keyed(host, config, policy, crate::OpenKeyIds::none())
                .expect("the session opens");
            let turned = sim.beside(&engine);
            (engine, turned)
        };
        let (listener, dialler) = if hears_dials { (1, 0) } else { (0, 1) };
        let of = [(HEARS, roles.0), (0xc7, roles.1)];
        let listens = node(SESSION_HOST, of[listener].0, of[listener].1, false);
        let dials = node(DIALLER, of[dialler].0, of[dialler].1, true);
        let ((hears, hears_turned), (says, says_turned)) = if hears_dials {
            (dials, listens)
        } else {
            (listens, dials)
        };
        sim.turns_until("the link of the two", || {
            hears.faces_up() == 1 && says.faces_up() == 1
        });
        let heard = self::hears(&hears);
        sim.turns_to_rest();
        Self {
            hears,
            says,
            heard,
            _turned: [hears_turned, says_turned],
        }
    }

    /// The number the one that says declares `key` under, the declaration lost by the network.
    fn loses_the_number_of(&self, sim: &Sim, key: &str) -> (KeyHold, ExprId) {
        sim.lose_datagram(0);
        let held = self
            .says
            .acquire_keyexpr(key)
            .expect("a session with ids left declares");
        let id = super::super::super::held_mapping(&held);
        sim.turns_to_rest();
        (held, id)
    }

    /// The one that says puts `value` on `key`, which it names by `id`.
    fn puts(&self, key: &str, id: ExprId, value: u8) {
        self.says
            .publish_on_wire_all(
                key,
                &WireKey::aliased(id, None),
                &[value],
                &PublishOptions::put().with_locality(Locality::Remote),
            )
            .expect("a put the link carries");
    }

    fn close(self, held: Vec<KeyHold>) {
        for held in held {
            held.release(&*self.says);
        }
        SessionDrive::close(&*self.says);
        SessionDrive::close(&*self.hears);
    }
}

/// The clock moves by `ms`, the world of handed sessions resting after each step of it.
fn world_passes(sim: &Sim, ms: u64) {
    const STEP_MS: u64 = 250;
    for _ in 0..ms / STEP_MS {
        sim.advance_ms(STEP_MS);
        sim.turns_to_rest();
    }
}

/// How often the peer of a kept network was asked for the key of `number` in a datagram `from`
/// answers true of.
fn asked_in(sim: &Sim, from: impl Fn(SocketAddr) -> bool, number: ExprId) -> usize {
    let mut id = Vec::new();
    let mut left = key_ask(number);
    while left > 0x7f {
        id.push(left as u8 | 0x80);
        left >>= 7;
    }
    id.push(left as u8);
    let ask = [&[0x39][..], &id].concat();
    sim.kept_datagrams()
        .iter()
        .filter(|kept| from(kept.from))
        .map(|kept| {
            let frames = kept.bytes.windows(ask.len());
            frames.filter(|part| *part == &ask[..]).count()
        })
        .sum()
}

const GAPS: [ReliableGapReconnect; 2] = [
    ReliableGapReconnect::Off,
    ReliableGapReconnect::UntilDeclarationsSynced,
];

/// A key whose number the link lost the declaration of is heard from the answer to one ask on, in
/// order, with no clock moved and the link kept, whichever end dialled, of whichever roles the two
/// are, and whether or not the session is told of a lost frame: the values that named the number
/// before the answer are lost and no other. Turned red by an answer nobody sends
/// (`DirectSink::answer_number`), by a message let go of that asks nothing (`Session::key_unread`),
/// and by an ask for each of them (`Reask::unread`).
#[test]
fn a_key_whose_number_was_lost_is_heard_from_the_answer_on() {
    use WhatAmI::{Client, Peer};
    each_seed(|seed| {
        for gap in GAPS {
            for (roles, hears_dials) in [
                ((Peer, Peer), false),
                ((Peer, Peer), true),
                ((Peer, Client), false),
                ((Client, Peer), true),
            ] {
                let what = format!("{gap:?} {roles:?} dials {hears_dials} (seed {seed:#x})");
                let sim = Sim::new(seed);
                let two = Two::open(&sim, gap, roles, hears_dials);
                let (held, id) = two.loses_the_number_of(&sim, KEY);
                sim.keep_datagrams();
                for value in 1..=3 {
                    two.puts(KEY, id, value);
                }
                sim.turns_to_rest();
                assert_eq!(taken(&two.heard), [], "CONTROL: the number is lost, {what}");
                for value in 4..=6 {
                    two.puts(KEY, id, value);
                    sim.turns_to_rest();
                }
                let after = [4, 5, 6].map(|value| (KEY.to_owned(), value));
                assert_eq!(taken(&two.heard), after, "{what}");
                assert_eq!(asked_in(&sim, |_| true, id), 1, "{what}");
                world_passes(&sim, LONG_MS);
                assert_eq!(asked_in(&sim, |_| true, id), 1, "{what}");
                assert_eq!(two.hears.faces_up(), 1, "{what}");
                two.puts(KEY, id, 7);
                sim.turns_to_rest();
                assert_eq!(taken(&two.heard), [(KEY.to_owned(), 7)], "{what}");
                two.close(vec![held]);
            }
        }
    });
}

/// The keys of the numbers next after the one asked for come with it: of three declarations lost
/// together, the first message by the first number costs the others nothing. Turned red by an answer
/// of the one key (`SessionTables::say_keys_from`).
#[test]
fn the_keys_lost_with_the_one_asked_for_come_with_it() {
    const KEYS: [&str; 3] = ["demo/lost/a", "demo/lost/b", "demo/lost/c"];
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let roles = (WhatAmI::Peer, WhatAmI::Peer);
        let two = Two::open(&sim, ReliableGapReconnect::Off, roles, false);
        let lost = KEYS.map(|key| two.loses_the_number_of(&sim, key));
        two.puts(KEYS[0], lost[0].1, 0);
        sim.turns_to_rest();
        assert_eq!(taken(&two.heard), [], "CONTROL: lost (seed {seed:#x})");
        for (at, key) in KEYS.into_iter().enumerate() {
            two.puts(key, lost[at].1, 1);
        }
        sim.turns_to_rest();
        let all = KEYS.map(|key| (key.to_owned(), 1));
        assert_eq!(taken(&two.heard), all, "(seed {seed:#x})");
        two.close(lost.map(|(held, _)| held).into());
    });
}

/// A session asked for the key of a number it told its peer none of says that it stands for none, and
/// the end of its answer; one it did tell, that key. Turned red by an answer that says nothing of an
/// unknown number (`replay::answer_key`), and by one that ends in silence.
#[test]
fn an_ask_for_a_number_is_answered_with_its_key_or_with_none() {
    each_seed(|seed| {
        let (sim, engine, peer) =
            dialled_by_under(ReliableGapReconnect::Off, seed, "udp", WhatAmI::Peer);
        let held = engine
            .acquire_keyexpr(KEY)
            .expect("a session with ids left declares");
        let id = super::super::super::held_mapping(&held);
        sim.rest(&engine);
        let answer = |number| {
            let before = peer.seen(|seen| seen.declaration_order.len());
            let ask = wz_session_core::interest_build::build_interest_in_key(9, number);
            let ask = NetworkMessage::Interest(ask.expect("an ask of a few bytes"));
            says(&sim, &engine, &peer, ask);
            peer.seen(|seen| seen.declaration_order[before..].to_vec())
        };
        assert_eq!(answer(id), ["keyexpr", "final"], "(seed {seed:#x})");
        assert_eq!(
            answer(id + 1),
            ["undeclare-keyexpr", "final"],
            "(seed {seed:#x})"
        );
        held.release(&*engine);
        SessionDrive::close(&*engine);
    });
}

/// A number the peer says stands for no key is asked for no more, however often it names it, and
/// closes no link; another is asked for. Turned red by an ask at each message
/// (`Reask::unread`), and by a link closed for it (`Reask::named`).
#[test]
fn a_number_never_declared_is_asked_for_once() {
    each_seed(|seed| {
        let what = format!("(seed {seed:#x})");
        let sim = Sim::new(seed);
        let (engine, peer) = dialled_a_silent(&sim, ReliableGapReconnect::Off, WhatAmI::Peer);
        let _heard = hears(&engine);
        says(&sim, &engine, &peer, by_number("push"));
        let none = fx::answering(
            fx::stamped(fx::declare(fx::undecl_kexpr(NUMBER.into()))),
            key_ask(NUMBER),
        );
        says(
            &sim,
            &engine,
            &peer,
            NetworkMessage::Declare(Box::new(none)),
        );
        for _ in 0..8 {
            says(&sim, &engine, &peer, by_number("push"));
            passes(&sim, &engine, 2 * ANSWER_MS);
        }
        assert_eq!(asked(&peer, NUMBER), 1, "{what}");
        assert_eq!(engine.faces_up(), 1, "{what}");
        peer.send(Command::PushById(NUMBER + 1, None, b"x"));
        sim.rest(&engine);
        assert_eq!(asked(&peer, NUMBER + 1), 1, "{what}");
        SessionDrive::close(&*engine);
    });
}

/// A token the peer declared by a number the link lost is known once the peer was asked for what it
/// declares, the link kept; and a query that names its key by one is heard from the next on. Turned red by a declaration let
/// go of that asks nothing (`Session::declaration_unread`).
#[cfg(feature = "interest-answer")]
#[test]
fn what_is_declared_or_asked_by_a_lost_number_is_known_after_the_ask() {
    use wz_session_core::policy::InterestAnswer;
    each_seed(|seed| {
        for hears_dials in [false, true] {
            let what = format!("dials {hears_dials} (seed {seed:#x})");
            let sim = Sim::new(seed);
            let mut policy = policy_of(ReliableGapReconnect::Off);
            policy
                .select_interest_answer(InterestAnswer::On)
                .expect("a test build carries every value");
            let two = Two::open_under(&sim, policy, (WhatAmI::Peer, WhatAmI::Peer), hears_dials);
            let tokens: Arc<Mutex<Vec<(LivelinessSampleKind, String)>>> = Arc::default();
            let into = Arc::clone(&tokens);
            let sink = LivelinessSink::shared(move |sample: LivelinessSample<'_>| {
                let told = (sample.kind, sample.keyexpr.to_owned());
                into.lock().unwrap().push(told);
            });
            let asked = Arc::new(AtomicUsize::new(0));
            let into = Arc::clone(&asked);
            let queryable = super::super::super::answering(&two.hears, move |_, _| {
                into.fetch_add(1, Ordering::SeqCst);
            });
            for ask in [
                ListenerAsk::liveliness_subscriber(false, sink),
                ListenerAsk::queryable(Locality::Any, false, false, queryable),
            ] {
                two.hears
                    .declare_entity_on_wire("demo/**", WireKey::literal(), None, ask)
                    .expect("a row is free");
            }
            sim.turns_to_rest();
            let (held, id) = two.loses_the_number_of(&sim, KEY);
            two.says
                .declare_entity_on_wire(
                    KEY,
                    WireKey::aliased(id, None),
                    None,
                    ListenerAsk::token(()),
                )
                .expect("a row is free");
            world_passes(&sim, LONG_MS);
            let told = [(LivelinessSampleKind::Put, KEY.to_owned())];
            assert_eq!(*tokens.lock().unwrap(), told, "{what}");
            assert_eq!(two.hears.faces_up(), 1, "{what}");

            const ASKED: &str = "demo/asked";
            let (second, id) = two.loses_the_number_of(&sim, ASKED);
            for heard in 0..2 {
                let get = remote_get();
                let of = GetOf::Query(get.ask());
                two.says
                    .issue_get(
                        &GetOrder::plain(ASKED, &WireKey::aliased(id, None), of),
                        None,
                        ReplyCallback::shared(|_: &ReplyRef<'_>| {}),
                    )
                    .expect("a get the session issues");
                sim.turns_to_rest();
                assert_eq!(asked.load(Ordering::SeqCst), heard, "{what}");
            }
            two.close(vec![held, second]);
        }
    });
}

/// A subscriber a peer declared by a number whose key the link lost is judged by the ingress rules once
/// the key is known: one they deny is known to nobody, and one on a key no rule names is known, though
/// no rule could judge it as it came. The CONTROL is the same pair under no rule, which knows both.
/// Turned red by a declaration taken past the rules as its key comes, or by one the rules refused for
/// its number alone that is not asked for again (`Session::refused_unread`).
#[cfg(all(
    feature = "interceptors",
    feature = "interest-answer",
    feature = "remote-declaration-watch"
))]
#[test]
fn a_subscriber_ahead_of_its_key_is_judged_by_the_rules_once_the_key_is_known() {
    use super::super::super::access_rules::{denying, policy_of as rules};
    use wz_capi_port::DeclWatchSink;
    use wz_router_core::interceptor::{AclFlow, AclMessage, SubjectSelector};
    use wz_session_core::decl_watch::{DeclPlane, DeclWatchEvent, DeclWatchKey};
    use wz_session_core::policy::InterestAnswer;
    const SECRET: &str = "demo/secret";
    const OPEN: &str = "demo/open";
    each_seed(|seed| {
        for (denied, hears_dials) in [(false, false), (true, false), (false, true), (true, true)] {
            let what = format!("denied {denied}, dials {hears_dials} (seed {seed:#x})");
            let sim = Sim::new(seed);
            let mut policy = policy_of(ReliableGapReconnect::Off);
            policy
                .select_interest_answer(InterestAnswer::On)
                .expect("a test build carries every value");
            let two = Two::open_stated(
                &sim,
                policy,
                (WhatAmI::Peer, WhatAmI::Peer),
                hears_dials,
                |stated| {
                    stated.with(|config| crate::CoopConfig {
                        traffic_policy: denied.then(|| {
                            let (any, flow) = (SubjectSelector::Any, AclFlow::Ingress);
                            rules(denying(any, flow, AclMessage::DeclareSubscriber, SECRET))
                        }),
                        ..config
                    })
                },
            );
            let known: Arc<Mutex<Vec<String>>> = Arc::default();
            let into = Arc::clone(&known);
            two.hears
                .declare_decl_watch(
                    DeclPlane::Subscribers,
                    DeclWatchKey { keyexpr: None },
                    DeclWatchSink::Shared(Arc::new(move |event: DeclWatchEvent<'_>| {
                        if let DeclWatchEvent::Declared { keyexpr, .. } = event {
                            into.lock().unwrap().push(keyexpr.to_owned());
                        }
                    })),
                )
                .expect("a watch of a kind this build hears");
            sim.turns_to_rest();
            let mut held = Vec::new();
            for key in [SECRET, OPEN] {
                let (key_held, id) = two.loses_the_number_of(&sim, key);
                two.says
                    .declare_entity_on_wire(
                        key,
                        WireKey::aliased(id, None),
                        None,
                        wz_capi_port::ListenerAsk::subscriber(
                            Locality::Any,
                            SubscriberSink::shared(|_: &SampleRef<'_>| {}),
                        ),
                    )
                    .expect("a row is free");
                held.push(key_held);
            }
            world_passes(&sim, LONG_MS);
            let mut told = known.lock().unwrap().clone();
            told.sort();
            let both: &[&str] = if denied { &[OPEN] } else { &[OPEN, SECRET] };
            assert_eq!(told, both, "{what}");
            assert_eq!(two.hears.faces_up(), 1, "{what}");
            two.close(held);
        }
    });
}

/// The tokens a session holds of its peer stand through an ask its rules let it make for no tokens, as
/// the answer says nothing of them, and the log says once over the link that none are asked for. The
/// CONTROL is the same pair under no rule, which asks for them and says no such thing. Turned red by an
/// answer read as one that names the tokens too (`Session::turn_reask`), which lets go of them, and by
/// a line for each such ask (`Reask::asks_anew`).
#[cfg(all(feature = "interceptors", feature = "interest-answer"))]
#[test]
fn the_tokens_held_stand_through_an_ask_the_rules_let_name_none() {
    use super::super::super::access_rules::{denying, policy_of as rules};
    use wz_router_core::interceptor::{AclFlow, AclMessage, SubjectSelector};
    use wz_session_core::policy::InterestAnswer;
    const TOKEN: &str = "demo/alive";
    each_seed(|seed| {
        for ruled in [false, true] {
            let what = format!("ruled {ruled} (seed {seed:#x})");
            let sim = Sim::new(seed);
            let mut policy = policy_of(ReliableGapReconnect::Off);
            policy
                .select_interest_answer(InterestAnswer::On)
                .expect("a test build carries every value");
            let two = Two::open_stated(
                &sim,
                policy,
                (WhatAmI::Peer, WhatAmI::Peer),
                false,
                |stated| {
                    stated.with(|config| crate::CoopConfig {
                        traffic_policy: ruled.then(|| {
                            let (any, flow) = (SubjectSelector::Any, AclFlow::Ingress);
                            rules(denying(any, flow, AclMessage::Put, "demo/secret"))
                        }),
                        ..config
                    })
                },
            );
            let tokens: Arc<Mutex<Vec<(LivelinessSampleKind, String)>>> = Arc::default();
            let into = Arc::clone(&tokens);
            let sink = LivelinessSink::shared(move |sample: LivelinessSample<'_>| {
                let told = (sample.kind, sample.keyexpr.to_owned());
                into.lock().unwrap().push(told);
            });
            two.hears
                .declare_entity_on_wire(
                    "demo/**",
                    WireKey::literal(),
                    None,
                    ListenerAsk::liveliness_subscriber(false, sink),
                )
                .expect("a row is free");
            two.says
                .declare_entity_on_wire(TOKEN, WireKey::literal(), None, ListenerAsk::token(()))
                .expect("a row is free");
            sim.turns_to_rest();
            let held = [(LivelinessSampleKind::Put, TOKEN.to_owned())];
            assert_eq!(*tokens.lock().unwrap(), held, "CONTROL: {what}");

            warnings::keep();
            let _ = warnings::take();
            let mut keys = Vec::new();
            for key in ["demo/first", "demo/second"] {
                let (key_held, id) = two.loses_the_number_of(&sim, key);
                let sink = SubscriberSink::shared(|_: &SampleRef<'_>| {});
                two.says
                    .declare_entity_on_wire(
                        key,
                        WireKey::aliased(id, None),
                        None,
                        ListenerAsk::subscriber(Locality::Any, sink),
                    )
                    .expect("a row is free");
                world_passes(&sim, LONG_MS);
                keys.push(key_held);
            }
            assert_eq!(*tokens.lock().unwrap(), held, "{what}");
            let warned = warnings::take();
            let said = warned.iter().filter(|line| line.contains("no tokens"));
            assert_eq!(said.count(), usize::from(ruled), "{what}: {warned:?}");
            assert_eq!(two.hears.faces_up(), 1, "{what}");
            two.close(keys);
        }
    });
}

/// Each message let go of for a number nobody said the key of is counted once, whatever its kind and
/// however often the number is named, whether or not anything of the session would have heard it, and
/// in no other count of what the session let go of; it is no message the session lost on its way out,
/// and the link's end takes nothing of the count. The
/// CONTROL is the number once its key is said, which counts nothing. Turned red by a message let go of
/// past the one place that counts it (`Session::number_unread`), or by a count of the link's.
#[cfg(feature = "session-counts")]
#[test]
fn each_message_of_a_number_nobody_said_is_counted_once() {
    use wz_capi_port::SessionApi;
    let counts = |engine: &IpEngine| {
        let counts = SessionApi::session_counts(engine).expect("the session is open");
        assert_eq!(counts.messages_dropped, 0, "{counts:?}");
        (counts.unread_key_dropped, counts.messages_lost)
    };
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (engine, peer) = dialled_a_silent(&sim, ReliableGapReconnect::Off, WhatAmI::Peer);
        assert_eq!(counts(&engine), (0, 0), "(seed {seed:#x})");
        let kinds = [
            "push",
            "push",
            "request",
            "subscriber",
            "queryable",
            "token",
        ];
        for (before, kind) in (0..).zip(kinds) {
            says(&sim, &engine, &peer, by_number(kind));
            assert_eq!(counts(&engine), (before + 1, 0), "{kind} (seed {seed:#x})");
        }
        let del = wz_session_core::push_build::build_push_del_aliased(NUMBER, None);
        let del = NetworkMessage::Push(Box::new(del.expect("a delete")));
        says(&sim, &engine, &peer, del);
        assert_eq!(counts(&engine), (7, 0), "a delete (seed {seed:#x})");
        let heard = hears(&engine);
        sim.rest(&engine);
        peer.send(Command::DeclareKeyexpr(NUMBER, KEY));
        says(&sim, &engine, &peer, by_number("push"));
        assert_eq!(taken(&heard), [(KEY.to_owned(), 1)], "(seed {seed:#x})");
        assert_eq!(counts(&engine), (7, 0), "CONTROL (seed {seed:#x})");
        peer.send(Command::Close);
        sim.rest(&engine);
        assert_eq!(engine.faces_up(), 0, "(seed {seed:#x})");
        assert_eq!(counts(&engine), (7, 0), "its link gone (seed {seed:#x})");
        SessionDrive::close(&*engine);
    });
}

/// A peer that answers no ask for a key, as zenoh-pico answers none, keeps its link whichever end
/// dialled it, though its key is heard no more: it is asked a few times and then no more, the log told
/// of the number, and a declaration it makes after all is heard. Turned red by a link closed for a key
/// (`Reask::named`), whose every other key would be lost with it, and by asks with no end.
#[test]
fn a_silent_peer_is_asked_a_few_times_and_keeps_its_link() {
    each_seed(|seed| {
        for (dialled, whatami) in [
            (true, WhatAmI::Peer),
            (true, WhatAmI::Client),
            (false, WhatAmI::Peer),
            (false, WhatAmI::Client),
        ] {
            let what = format!("dialled {dialled} {whatami:?} (seed {seed:#x})");
            warnings::keep();
            let gap = ReliableGapReconnect::Off;
            let (sim, engine, peer) = if dialled {
                let sim = Sim::new(seed);
                let (engine, peer) = dialled_a_silent(&sim, gap, whatami);
                (sim, engine, peer)
            } else {
                let (sim, engine, peer) = dialled_by_under(gap, seed, "udp", whatami);
                peer.send(Command::MuteInterests);
                (sim, engine, peer)
            };
            let heard = hears(&engine);
            sim.rest(&engine);
            let _ = warnings::take();
            says(&sim, &engine, &peer, by_number("push"));
            let warned = warnings::take();
            assert_eq!(warned.len(), 1, "{what}: {warned:?}");
            assert!(
                warned[0].contains("the values of number 7"),
                "{what}: {warned:?}"
            );
            for _ in 0..24 {
                passes(&sim, &engine, ROUTER_LEASE_MS / 2);
                says(&sim, &engine, &peer, by_number("push"));
            }
            assert!(!peer.seen(|seen| seen.read_a_close), "{what}");
            assert_eq!(engine.faces_up(), 1, "{what}");
            assert_eq!(asked(&peer, NUMBER), 6, "{what}");
            let deaf = warnings::take();
            let last = deaf
                .iter()
                .filter(|line| line.contains("did not say the key"));
            assert_eq!(last.count(), 1, "{what}: {deaf:?}");
            peer.send(Command::DeclareKeyexpr(NUMBER, KEY));
            says(&sim, &engine, &peer, by_number("push"));
            assert_eq!(taken(&heard), [(KEY.to_owned(), 1)], "{what}");
            warnings::take();
            SessionDrive::close(&*engine);
        }
    });
}

/// A number first named while the peer is asked for what it declares is asked for beside that ask, with
/// no clock moved, and others named with it are not: one ask, made again once the wait for the first is
/// over. The key heard from the peer meanwhile has the next value handed. Turned red by an ask for a
/// number that waits for the end of the other (`Reask::unread`), and by one for each message.
#[test]
fn a_number_first_named_beside_another_ask_is_asked_for_at_once() {
    each_seed(|seed| {
        for (gap, says_key) in [
            (ReliableGapReconnect::Off, true),
            (ReliableGapReconnect::Off, false),
            (ReliableGapReconnect::UntilDeclarationsSynced, true),
            (ReliableGapReconnect::UntilDeclarationsSynced, false),
        ] {
            let what = format!("{gap:?}, says {says_key} (seed {seed:#x})");
            let sim = Sim::new(seed);
            let (engine, peer) = dialled_a_silent(&sim, gap, WhatAmI::Peer);
            let heard = hears(&engine);
            sim.rest(&engine);
            let asks = || peer.seen(|seen| seen.interest_ids.len());
            let before = asks();
            if gap == ReliableGapReconnect::Off {
                // A declaration by a number nobody said the key of has all of them asked for.
                says(&sim, &engine, &peer, by_number("token"));
            } else {
                peer.send(Command::SkipReliable);
                peer.push("beside/key", b"\x09");
                sim.rest(&engine);
                for _ in 0..ROUTER_LEASE_MS / 250 {
                    if asks() == before {
                        passes(&sim, &engine, 250);
                    }
                }
            }
            assert_eq!(asks(), before + 1, "CONTROL: asked for all, {what}");
            for number in [NUMBER, NUMBER + 1, NUMBER, NUMBER + 2] {
                peer.send(Command::PushById(number, None, b"\x01"));
                sim.rest(&engine);
            }
            assert_eq!(asked(&peer, NUMBER), 1, "{what}");
            assert_eq!(asks(), before + 2, "no other, {what}");
            assert_eq!(taken(&heard), [], "CONTROL: {what}");
            if says_key {
                peer.send(Command::DeclareKeyexpr(NUMBER, KEY));
                says(&sim, &engine, &peer, by_number("push"));
                assert_eq!(taken(&heard), [(KEY.to_owned(), 1)], "{what}");
            } else {
                passes(&sim, &engine, ANSWER_MS + 250);
                says(&sim, &engine, &peer, by_number("push"));
                assert_eq!(asked(&peer, NUMBER), 2, "{what}");
            }
            assert_eq!(engine.faces_up(), 1, "{what}");
            SessionDrive::close(&*engine);
        }
    });
}

/// A declaration by the number a peer is asked the key of has the peer asked for what it declares too,
/// with no clock moved, where no lost frame is told of: a peer that answers for no number says its
/// declarations again no later for the message before them. The number is asked for once. Turned red by
/// an ask that waits for the number's to end (`Reask::unknown_number`).
#[test]
fn a_declaration_by_the_number_asked_for_is_asked_for_at_once() {
    each_seed(|seed| {
        for kind in ["subscriber", "queryable", "token"] {
            let what = format!("{kind} (seed {seed:#x})");
            let sim = Sim::new(seed);
            let (engine, peer) = dialled_a_silent(&sim, ReliableGapReconnect::Off, WhatAmI::Peer);
            let heard = hears(&engine);
            sim.rest(&engine);
            let asks = || peer.seen(|seen| seen.interest_ids.len());
            let before = asks();
            says(&sim, &engine, &peer, by_number("push"));
            assert_eq!(asks(), before + 1, "CONTROL: {what}");
            assert_eq!(asked(&peer, NUMBER), 1, "CONTROL: for the key, {what}");
            says(&sim, &engine, &peer, by_number(kind));
            says(&sim, &engine, &peer, by_number("push"));
            assert_eq!(asks(), before + 2, "for all it declares, {what}");
            assert_eq!(asked(&peer, NUMBER), 1, "{what}");
            assert_eq!(taken(&heard), [], "CONTROL: {what}");
            assert_eq!(engine.faces_up(), 1, "{what}");
            SessionDrive::close(&*engine);
        }
    });
}

/// A session that holds no dictionary and a silent peer that dialled it over datagrams, and what the
/// session's subscriber is handed.
fn beside_a_dialler(seed: u64) -> (Sim, EngineHold<IpEngine>, StandIn, Samples) {
    let (sim, engine, peer) =
        dialled_by_under(ReliableGapReconnect::Off, seed, "udp", WhatAmI::Peer);
    peer.send(Command::MuteInterests);
    let heard = hears(&engine);
    sim.rest(&engine);
    (sim, engine, peer, heard)
}

/// What `command` has `peer` send, held by the network: the one datagram, which no end reads until it
/// arrives (`Sim::arrive_again`).
fn held_back(
    sim: &Sim,
    engine: &IpEngine,
    peer: &StandIn,
    command: Command,
) -> super::super::super::sim::KeptDatagram {
    sim.keep_datagrams();
    sim.lose_datagram(0);
    peer.send(command);
    sim.rest(engine);
    let kept = sim.kept_datagrams();
    assert_eq!(kept.len(), 1, "CONTROL: one datagram");
    kept[0].clone()
}

/// The declaration of a number that comes behind what named it, or behind a message of another key
/// alone, is read though the reliable channel is past it: the values after it are heard, those before
/// it are lost, and the ask of a peer that answers none ends. Turned red by a late frame dropped whole
/// (`SessionLinkActions::brings_late_keys`), and by an ask that only its answer settles
/// (`Reask::said`).
#[test]
fn a_declaration_that_comes_late_is_read() {
    each_seed(|seed| {
        for (late_ms, named) in [(5, true), (60, true), (500, true), (60, false)] {
            let what = format!("{late_ms} ms, named {named} (seed {seed:#x})");
            let (sim, engine, peer, heard) = beside_a_dialler(seed);
            let declared = Command::DeclareKeyexpr(NUMBER, KEY);
            let late = held_back(&sim, &engine, &peer, declared);
            if named {
                says(&sim, &engine, &peer, by_number("push"));
                says(&sim, &engine, &peer, by_number("push"));
            } else {
                peer.push("beside/key", b"\x09");
            }
            sim.advance_ms(late_ms);
            sim.rest(&engine);
            assert_eq!(taken(&heard), [], "CONTROL: {what}");
            sim.arrive_again(&late);
            sim.rest(&engine);
            for _ in 0..2 {
                says(&sim, &engine, &peer, by_number("push"));
            }
            let after = [(KEY.to_owned(), 1), (KEY.to_owned(), 1)];
            assert_eq!(taken(&heard), after, "{what}");
            passes(&sim, &engine, LONG_MS);
            assert_eq!(asked(&peer, NUMBER), usize::from(named), "{what}");
            assert_eq!(engine.faces_up(), 1, "{what}");
            SessionDrive::close(&*engine);
        }
    });
}

/// Nothing but a key is read of a frame that comes late: a value in one is lost, as it was, and so is a
/// subscriber, which no filter is told of. Turned red by a late frame read whole (`takes_late_key`).
#[test]
fn a_late_frame_brings_its_keys_alone() {
    each_seed(|seed| {
        let what = format!("(seed {seed:#x})");
        let (sim, engine, peer, heard) = beside_a_dialler(seed);
        let filter = engine
            .declare_write_filter(
                FilterPlane::Subscribers,
                KEY,
                &WireKey::literal(),
                None,
                Locality::Remote,
                None,
            )
            .expect("a session with ids left declares")
            .id;
        peer.send(Command::DeclareKeyexpr(NUMBER, KEY));
        peer.send(Command::FinishInitial);
        sim.rest(&engine);
        for kind in ["push", "subscriber"] {
            let message = Command::Say(Box::new(by_number(kind)));
            let late = held_back(&sim, &engine, &peer, message);
            says(&sim, &engine, &peer, by_number("push"));
            assert_eq!(taken(&heard).len(), 1, "CONTROL: {kind} {what}");
            sim.arrive_again(&late);
            sim.rest(&engine);
            assert_eq!(taken(&heard), [], "{kind} {what}");
            assert!(engine.write_filter_active(filter), "{kind} {what}");
        }
        says(&sim, &engine, &peer, by_number("subscriber"));
        assert!(!engine.write_filter_active(filter), "CONTROL: {what}");
        SessionDrive::close(&*engine);
    });
}

/// A copy of a declaration the network brings again after its key was taken back, or its number given
/// to another key, declares nothing; a declaration the peer made after it last took a key back is
/// read. Turned red by a late key read whatever its peer took back
/// (`SessionLinkActions::note_key_taken_back`), and by none read again once it took back any.
#[test]
fn a_copy_of_a_declaration_brings_no_key_back() {
    const OTHER: &str = "demo/other";
    let takes_back = |number: ExprId| {
        let taken = fx::stamped(fx::declare(fx::undecl_kexpr(number.into())));
        Command::Say(Box::new(NetworkMessage::Declare(Box::new(taken))))
    };
    each_seed(|seed| {
        for again in [false, true] {
            let what = format!("numbered again {again} (seed {seed:#x})");
            let (sim, engine, peer, heard) = beside_a_dialler(seed);
            sim.keep_datagrams();
            peer.send(Command::DeclareKeyexpr(NUMBER, KEY));
            sim.rest(&engine);
            let copy = sim.kept_datagrams().remove(0);
            says(&sim, &engine, &peer, by_number("push"));
            assert_eq!(taken(&heard).len(), 1, "CONTROL: {what}");
            peer.send(takes_back(NUMBER));
            if again {
                peer.send(Command::DeclareKeyexpr(NUMBER, OTHER));
            }
            sim.rest(&engine);
            sim.arrive_again(&copy);
            sim.rest(&engine);
            says(&sim, &engine, &peer, by_number("push"));
            let other = [(OTHER.to_owned(), 1)];
            let expected = if again { &other[..] } else { &[] };
            assert_eq!(taken(&heard), expected, "{what}");
            SessionDrive::close(&*engine);
        }
        let (sim, engine, peer, heard) = beside_a_dialler(seed);
        peer.send(Command::DeclareKeyexpr(NUMBER + 1, OTHER));
        peer.send(takes_back(NUMBER + 1));
        sim.rest(&engine);
        let declared = Command::DeclareKeyexpr(NUMBER, KEY);
        let late = held_back(&sim, &engine, &peer, declared);
        says(&sim, &engine, &peer, by_number("push"));
        sim.arrive_again(&late);
        sim.rest(&engine);
        says(&sim, &engine, &peer, by_number("push"));
        assert_eq!(taken(&heard), [(KEY.to_owned(), 1)], "(seed {seed:#x})");
        SessionDrive::close(&*engine);
    });
}

/// Between two sessions of this library a declaration that comes after the answer to the ask for its
/// key changes nothing: each value after the answer is handed once and in order.
#[test]
fn a_declaration_later_than_the_answer_changes_nothing() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let roles = (WhatAmI::Peer, WhatAmI::Peer);
        let two = Two::open(&sim, ReliableGapReconnect::Off, roles, false);
        sim.keep_datagrams();
        let (held, id) = two.loses_the_number_of(&sim, KEY);
        let late = sim.kept_datagrams().remove(0);
        for value in 1..=3 {
            two.puts(KEY, id, value);
            sim.turns_to_rest();
        }
        sim.arrive_again(&late);
        sim.turns_to_rest();
        two.puts(KEY, id, 4);
        sim.turns_to_rest();
        let after = [2, 3, 4].map(|value| (KEY.to_owned(), value));
        assert_eq!(taken(&two.heard), after, "(seed {seed:#x})");
        two.close(vec![held]);
    });
}

/// Each kind of message that names its key by a number the peer did not say asks for it. Turned red
/// by one whose way out asks nothing.
#[test]
fn every_message_by_an_unread_number_asks() {
    each_seed(|seed| {
        for kind in ["push", "request", "subscriber", "queryable", "token"] {
            let what = format!("a {kind} (seed {seed:#x})");
            let (sim, engine, peer) =
                dialled_by_under(ReliableGapReconnect::Off, seed, "udp", WhatAmI::Peer);
            peer.send(Command::MuteInterests);
            let _heard = hears(&engine);
            sim.rest(&engine);
            let before = peer.seen(|seen| seen.interest_ids.len());
            says(&sim, &engine, &peer, by_number(kind));
            let asked = peer.seen(|seen| seen.interest_ids[before..].to_vec());
            assert_eq!(asked.len(), 1, "{what}: {asked:x?}");
            let of_number = asked[0] == key_ask(NUMBER);
            assert_eq!(of_number, matches!(kind, "push" | "request"), "{what}");
            SessionDrive::close(&*engine);
        }
        let what = format!("a reply (seed {seed:#x})");
        let (sim, engine, peer) =
            dialled_by_under(ReliableGapReconnect::Off, seed, "udp", WhatAmI::Peer);
        peer.send(Command::MuteInterests);
        peer.send(Command::Silence);
        sim.rest(&engine);
        engine
            .issue_get(
                &GetOrder::plain(KEY, &WireKey::literal(), GetOf::Query(remote_get().ask())),
                None,
                ReplyCallback::shared(|_: &ReplyRef<'_>| {}),
            )
            .expect("a get the session issues");
        sim.rest(&engine);
        let rid = peer.seen(|seen| *seen.request_ids.last().expect("the query"));
        let key = wz_session_core::wire_key::WireKey::from_parts(NUMBER, None).expect("an id");
        let reply = wz_session_core::response_build::build_response_reply(rid, key, b"answer")
            .expect("a reply");
        says(
            &sim,
            &engine,
            &peer,
            NetworkMessage::Response(Box::new(reply)),
        );
        assert_eq!(asked(&peer, NUMBER), 1, "{what}");
        SessionDrive::close(&*engine);
    });
}

/// A stream brings what its peer said, so a number it did not say is the peer's own doing: nothing is
/// asked, and the link stands. Turned red by an ask over any link.
#[test]
fn a_stream_asks_for_no_number() {
    each_seed(|seed| {
        let (sim, engine, peer) =
            dialled_by_under(ReliableGapReconnect::Off, seed, "tcp", WhatAmI::Peer);
        peer.send(Command::MuteInterests);
        let _heard = hears(&engine);
        sim.rest(&engine);
        for kind in ["push", "request", "subscriber", "queryable", "token"] {
            says(&sim, &engine, &peer, by_number(kind));
        }
        passes(&sim, &engine, 2 * ANSWER_MS);
        assert_eq!(asked(&peer, NUMBER), 0, "(seed {seed:#x})");
        assert_eq!(engine.faces_up(), 1, "(seed {seed:#x})");
        SessionDrive::close(&*engine);
    });
}

/// The dictionary of a session that holds one, whose ids are the first numbers any peer gives keys
/// of its own.
const DICTIONARY: [(ExprId, &str); 3] = [
    (1, "demo/dictionary/one"),
    (2, "demo/dictionary/two"),
    (NUMBER, "demo/dictionary/seven"),
];

/// The policy of a session that names keys by its dictionary, and that dictionary.
fn of_dictionary() -> (SessionPolicy, wz_session_core::shared_key_ids::KeyIds) {
    let mut policy = policy_of(ReliableGapReconnect::Off);
    policy
        .select_key_wire_form(wz_session_core::policy::KeyWireForm::Shared)
        .expect("a test build carries every value");
    let ids = wz_session_core::shared_key_ids::KeyIds::new(DICTIONARY);
    (policy, ids.expect("a valid dictionary"))
}

/// A peer that announced the dictionary the session holds names keys by its numbers with no
/// declaration: each is read, and none asked for. Turned red by an ask for each number no peer
/// declared.
#[test]
fn a_number_of_a_dictionary_both_hold_is_not_asked_for() {
    each_seed(|seed| {
        let (policy, ids) = of_dictionary();
        let sim = Sim::new(seed);
        sim.stand_ins_hold(ids.clone());
        let config = client_config()
            .with(|config| crate::CoopConfig {
                whatami: WhatAmI::Peer,
                ..config
            })
            .listen(vec![format!("udp/{LISTENER}")]);
        let engine = sim
            .open_ip_keyed(SESSION_HOST, config, policy, crate::OpenKeyIds::shared(ids))
            .expect("the session opens");
        let peer = dials(&sim, &engine, "udp", WhatAmI::Peer);
        peer.send(Command::MuteInterests);
        let heard = hears(&engine);
        sim.rest(&engine);
        peer.send(Command::SkipReliable);
        says(&sim, &engine, &peer, by_number("push"));
        let read = [(DICTIONARY[2].1.to_owned(), 1)];
        assert_eq!(taken(&heard), read, "(seed {seed:#x})");
        assert_eq!(asked(&peer, NUMBER), 0, "(seed {seed:#x})");
        SessionDrive::close(&*engine);
    });
}

/// A node of this library with no dictionary numbers its keys from 1, as the dictionary of the one
/// that hears it does: a number whose declaration the link lost, its first or a later one, is no key
/// of that dictionary, and its values are heard on its own key from the answer on. Turned red by a
/// value read in the dictionary over a link that may lose a declaration
/// (`LinkKeys::dictionary_read`).
#[test]
fn a_lost_number_is_no_key_of_the_dictionary() {
    each_seed(|seed| {
        for (hears_dials, lost) in [(false, 0), (false, 1), (true, 0), (true, 1)] {
            let what = format!("dials {hears_dials}, {lost} before (seed {seed:#x})");
            let sim = Sim::new(seed);
            let (policy, ids) = of_dictionary();
            let node = |host, zid, dials: bool, policy, ids| {
                let config = client_config()
                    .with(|config| crate::CoopConfig {
                        whatami: WhatAmI::Peer,
                        ..config
                    })
                    .asking(|asks| crate::OpenAsks {
                        zid: super::super::super::config_zid(zid),
                        ..asks
                    });
                let at = vec![format!("udp/{LISTENER}")];
                let config = match dials {
                    true => config.dial(at),
                    false => config.listen(at),
                };
                let engine = sim
                    .open_ip_keyed(host, config, policy, ids)
                    .expect("the session opens");
                let turned = sim.beside(&engine);
                (engine, turned)
            };
            let holds = |host, dials| {
                let ids = crate::OpenKeyIds::shared(ids.clone());
                node(host, 0xb1, dials, policy, ids)
            };
            let numbers = |host, dials| {
                let policy = policy_of(ReliableGapReconnect::Off);
                node(host, 0xc7, dials, policy, crate::OpenKeyIds::none())
            };
            let ((hears, hears_turned), (says, says_turned)) = if hears_dials {
                let says = numbers(SESSION_HOST, false);
                (holds(DIALLER, true), says)
            } else {
                (holds(SESSION_HOST, false), numbers(DIALLER, true))
            };
            sim.turns_until("the link of the two", || {
                hears.faces_up() == 1 && says.faces_up() == 1
            });
            let two = Two {
                heard: self::hears(&hears),
                hears,
                says,
                _turned: [hears_turned, says_turned],
            };
            sim.turns_to_rest();
            let mut held = Vec::new();
            for before in 0..lost {
                let key = two
                    .says
                    .acquire_keyexpr(&format!("demo/before/{before}"))
                    .expect("a session with ids left declares");
                held.push(key);
            }
            sim.turns_to_rest();
            let (key, id) = two.loses_the_number_of(&sim, KEY);
            assert_eq!(id, DICTIONARY[lost].0, "CONTROL: of both, {what}");
            held.push(key);
            two.puts(KEY, id, 0);
            sim.turns_to_rest();
            assert_eq!(taken(&two.heard), [], "{what}");
            for value in 1..=3 {
                two.puts(KEY, id, value);
                sim.turns_to_rest();
            }
            let after = [1, 2, 3].map(|value| (KEY.to_owned(), value));
            assert_eq!(taken(&two.heard), after, "{what}");
            two.close(held);
        }
    });
}

/// A session that holds a dictionary and the silent peer it dialled, or that dialled it, over
/// datagrams.
fn beside_a_silent(seed: u64, dialled: bool) -> (Sim, EngineHold<IpEngine>, StandIn) {
    let (policy, ids) = of_dictionary();
    let ids = crate::OpenKeyIds::shared(ids);
    if !dialled {
        let (sim, engine, peer) = dialled_by_keyed(policy, ids, seed, "udp", WhatAmI::Peer);
        peer.send(Command::MuteInterests);
        sim.rest(&engine);
        return (sim, engine, peer);
    }
    let sim = Sim::new(seed);
    let peer = silent_at(&sim);
    let config = client_config()
        .with(|config| crate::CoopConfig {
            whatami: WhatAmI::Peer,
            ..config
        })
        .dial(vec![format!("udp/{STAND_IN_AT}")]);
    let engine = sim
        .open_ip_keyed(SESSION_HOST, config, policy, ids)
        .expect("the session opens");
    sim.rest(&engine);
    (sim, engine, peer)
}

/// The values of a peer that answers no ask and whose first or second number the link lost are heard
/// on no key of the dictionary, whichever end dialled, and on their own from its declaration on where
/// that comes late. Turned red as the test above.
#[test]
fn a_silent_peers_lost_number_is_no_key_of_the_dictionary() {
    each_seed(|seed| {
        for (dialled, second) in [(false, false), (false, true), (true, false), (true, true)] {
            let what = format!("dialled {dialled}, second {second} (seed {seed:#x})");
            let (sim, engine, peer) = beside_a_silent(seed, dialled);
            let heard = hears(&engine);
            if second {
                peer.send(Command::DeclareKeyexpr(1, "demo/first"));
            }
            sim.rest(&engine);
            let declared = Command::DeclareKeyexpr(NUMBER, KEY);
            let late = held_back(&sim, &engine, &peer, declared);
            for _ in 0..3 {
                says(&sim, &engine, &peer, by_number("push"));
            }
            assert_eq!(asked(&peer, NUMBER), 1, "{what}");
            passes(&sim, &engine, 8 * ANSWER_MS);
            assert_eq!(taken(&heard), [], "{what}");
            sim.arrive_again(&late);
            sim.rest(&engine);
            says(&sim, &engine, &peer, by_number("push"));
            assert_eq!(taken(&heard), [(KEY.to_owned(), 1)], "{what}");
            assert_eq!(engine.faces_up(), 1, "{what}");
            SessionDrive::close(&*engine);
        }
    });
}

/// A node of the dictionary that never announces it declares its subscriber by the dictionary's
/// number and nothing else, and names each value whole, as this session declared its own: the
/// subscriber is read on the dictionary's key whether or not the link lost a frame before it, and
/// nothing is asked. A peer that declared a subscriber on a key of the dictionary by its text is no such
/// node, so a number it declares one by is asked for. Turned red by a link that reads no number of a
/// peer it does not know (`MappingSpaces::in_declarations`), and by one that goes on reading them after
/// (`LinkKeys::hear_key_whole`).
#[test]
fn a_node_of_the_dictionary_is_heard_by_its_numbers() {
    let filter_on = |engine: &IpEngine, key: &str| {
        engine
            .declare_write_filter(
                FilterPlane::Subscribers,
                key,
                &WireKey::literal(),
                None,
                Locality::Remote,
                None,
            )
            .expect("a session with ids left declares")
            .id
    };
    each_seed(|seed| {
        for (dialled, gap) in [(false, false), (false, true), (true, false), (true, true)] {
            let what = format!("dialled {dialled}, a gap {gap} (seed {seed:#x})");
            let (sim, engine, peer) = beside_a_silent(seed, dialled);
            let heard = hears(&engine);
            let on_key = filter_on(&engine, DICTIONARY[2].1);
            let beside = filter_on(&engine, KEY);
            let matches = || [on_key, beside].map(|filter| !engine.write_filter_active(filter));
            peer.send(Command::FinishInitial);
            sim.rest(&engine);
            let before = peer.seen(|seen| seen.interest_ids.len());
            if gap {
                peer.send(Command::SkipReliable);
            }
            says(&sim, &engine, &peer, by_number("subscriber"));
            assert_eq!(matches(), [true, false], "{what}");
            peer.push(DICTIONARY[2].1, b"\x05");
            sim.rest(&engine);
            let whole = [(DICTIONARY[2].1.to_owned(), 5)];
            assert_eq!(taken(&heard), whole, "{what}");
            let asks = || peer.seen(|seen| seen.interest_ids.len());
            assert_eq!(asks(), before, "{what}");

            peer.send(Command::DeclareSubscriber(2, DICTIONARY[0].1));
            sim.rest(&engine);
            let told = fx::declare(fx::decl_subscriber(3, DICTIONARY[1].0, None));
            let told = NetworkMessage::Declare(Box::new(fx::stamped(told)));
            says(&sim, &engine, &peer, told);
            assert!(asks() > before, "a number of its own, {what}");
            SessionDrive::close(&*engine);
        }
    });
}
