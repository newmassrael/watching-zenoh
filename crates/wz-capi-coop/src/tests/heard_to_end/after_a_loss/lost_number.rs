// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A datagram link that lost the declaration of a key's number: the peer is asked for the key of that
//! number, and what it sends on the key is heard from its answer on. A peer that answers no such ask
//! has a link it can be heard on again closed for a new one, once.

use wz_capi_port::{GetOf, GetOrder, KeyHold, ListenerAsk, LivelinessSink, ReplyCallback};
use wz_session_core::declare::liveliness_sample::{LivelinessSample, LivelinessSampleKind};
use wz_session_core::network_message::NetworkMessage;
use wz_session_core::reask::key_ask;
use wz_session_core::reply_sink::ReplyRef;
use wz_session_core::wire_id::ExprId;
use wz_session_core_test_support as fx;

use super::super::super::get::remote_get;
use super::super::super::sim::Beside;
use super::super::super::warnings;
use super::*;

/// The number a stand-in gives a key of its own, in no dictionary of a session here.
const NUMBER: ExprId = 7;

/// How long an ask for a key waits for its answer at the defaults.
const ANSWER_MS: u64 = 1_000;

/// Past every ask of a peer that answers none.
const LONG_MS: u64 = 3 * ROUTER_LEASE_MS;

/// The payload of a sample and the key it came on.
type Samples = Arc<Mutex<Vec<(String, u8)>>>;

/// A subscriber of `engine` on `demo/**`, and what it is handed.
fn hears(engine: &IpEngine) -> Samples {
    let heard = Samples::default();
    let into = Arc::clone(&heard);
    engine
        .declare_entity_on_wire(
            "demo/**",
            WireKey::literal(),
            None,
            ListenerAsk::subscriber(
                Locality::Any,
                SubscriberSink::shared(move |sample: &SampleRef<'_>| {
                    let said = (sample.keyexpr.to_owned(), sample.payload[0]);
                    into.lock().unwrap().push(said);
                }),
            ),
        )
        .expect("the session declares the subscriber");
    heard
}

/// What `heard` holds, taken out of it.
fn taken(heard: &Samples) -> Vec<(String, u8)> {
    core::mem::take(&mut *heard.lock().unwrap())
}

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
        let node = |host: IpAddr, zid: u8, whatami: WhatAmI, dials: bool| {
            let config = client_config().with(|config| crate::CoopConfig {
                whatami,
                zid: super::super::super::config_zid(zid),
                ..config
            });
            let at = format!("udp/{LISTENER}");
            let config = if dials {
                config.dial(vec![at])
            } else {
                config.listen(vec![at])
            };
            let engine = sim
                .open_ip_keyed(host, config, policy_of(gap), crate::OpenKeyIds::none())
                .expect("the session opens");
            let turned = sim.beside(&engine);
            (engine, turned)
        };
        let (listener, dialler) = if hears_dials { (1, 0) } else { (0, 1) };
        let of = [(0xb1, roles.0), (0xc7, roles.1)];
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

/// A number the peer never said a key of is asked for once, however often it names it: its answer
/// says that it stands for none. Turned red by an answer that says nothing of it
/// (`replay::answer_key`), after which the link is closed, or by an ask at each message.
#[test]
fn a_number_never_declared_is_asked_for_once() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let roles = (WhatAmI::Peer, WhatAmI::Peer);
        let two = Two::open(&sim, ReliableGapReconnect::Off, roles, true);
        sim.keep_datagrams();
        for value in 0..8 {
            two.puts(KEY, NUMBER, value);
            world_passes(&sim, 2 * ANSWER_MS);
        }
        assert_eq!(taken(&two.heard), [], "(seed {seed:#x})");
        assert_eq!(asked_in(&sim, |_| true, NUMBER), 1, "(seed {seed:#x})");
        assert_eq!(two.hears.faces_up(), 1, "(seed {seed:#x})");
        two.close(Vec::new());
    });
}

/// A token, a queryable and a subscriber the peer declared by a number the link lost are known once
/// it was asked, and a get that names its key by one is answered from the next on. Turned red by a
/// declaration let go of that asks nothing (`Session::declaration_unread`).
#[test]
fn what_is_declared_or_asked_by_a_lost_number_is_known_after_the_ask() {
    each_seed(|seed| {
        for gap in GAPS {
            let what = format!("{gap:?} (seed {seed:#x})");
            let sim = Sim::new(seed);
            let two = Two::open(&sim, gap, (WhatAmI::Peer, WhatAmI::Peer), false);
            let tokens: Arc<Mutex<Vec<(LivelinessSampleKind, String)>>> = Arc::default();
            let into = Arc::clone(&tokens);
            let sink = LivelinessSink::shared(move |sample: LivelinessSample<'_>| {
                let told = (sample.kind, sample.keyexpr.to_owned());
                into.lock().unwrap().push(told);
            });
            let queryable = super::super::super::answering(&two.hears, |_, _| {});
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

            let (second, id) = two.loses_the_number_of(&sim, "demo/asked");
            let replies = Arc::new(AtomicUsize::new(0));
            for asked in 0..2 {
                let into = Arc::clone(&replies);
                two.says
                    .issue_get(
                        &GetOrder::plain(
                            "demo/asked",
                            &WireKey::aliased(id, None),
                            GetOf::Query(remote_get().ask()),
                        ),
                        None,
                        ReplyCallback::shared(move |_: &ReplyRef<'_>| {
                            into.fetch_add(1, Ordering::SeqCst);
                        }),
                    )
                    .expect("a get the session issues");
                sim.turns_to_rest();
                let _ = asked;
            }
            assert!(two.hears.faces_up() == 1, "{what}");
            two.close(vec![held, second]);
        }
    });
}

/// A stand-in's messages that name their key by [`NUMBER`], of each kind that does.
fn by_number(kind: &str) -> NetworkMessage {
    let key = wz_session_core::wire_key::WireKey::from_parts(NUMBER, None).expect("an id");
    let declare = |declare| NetworkMessage::Declare(Box::new(fx::stamped(declare)));
    match kind {
        "push" => NetworkMessage::Push(Box::new(
            wz_session_core::push_build::build_push_aliased(NUMBER, None, &[1]).expect("a put"),
        )),
        "request" => NetworkMessage::Request(Box::new(
            wz_session_core::request_build::build_request_query(9, key).expect("a query"),
        )),
        "subscriber" => declare(fx::declare(fx::decl_subscriber(1, NUMBER, None))),
        "queryable" => declare(fx::declare(fx::decl_queryable(1, NUMBER, None))),
        _ => declare(fx::declare(fx::decl_token(1, NUMBER, None))),
    }
}

/// `peer`, which answers no Interest, sends `message`.
fn says(sim: &Sim, engine: &IpEngine, peer: &StandIn, message: NetworkMessage) {
    peer.send(Command::Say(Box::new(message)));
    sim.rest(engine);
}

/// The clock moves by `ms`, the world resting after each step of it.
fn passes(sim: &Sim, engine: &IpEngine, ms: u64) {
    const STEP_MS: u64 = 250;
    for _ in 0..ms / STEP_MS {
        sim.advance_ms(STEP_MS);
        sim.rest(engine);
    }
}

/// Each message let go of for a number nobody said the key of is counted once, whatever its kind and
/// however often the number is named, whether or not anything of the session would have heard it; it is
/// no message the session lost on its way out, and the link's end takes nothing of the count. The
/// CONTROL is the number once its key is said, which counts nothing. Turned red by a message let go of
/// past the one place that counts it (`Session::number_unread`), or by a count of the link's.
#[cfg(feature = "link-facts")]
#[test]
fn each_message_of_a_number_nobody_said_is_counted_once() {
    use wz_capi_port::SessionApi;
    let counts = |engine: &IpEngine| {
        let counts = SessionApi::session_link_counts(engine);
        (counts.unread_key_lost, counts.messages_lost_since_open)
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

/// How often `peer` was asked for the key of `number`.
fn asked(peer: &StandIn, number: ExprId) -> usize {
    peer.seen(|seen| {
        let ids = seen.interest_ids.iter();
        ids.filter(|id| **id == key_ask(number)).count()
    })
}

/// A session that dialled the peer of [`STAND_IN_AT`] as `whatami`, the peer answering no Interest.
fn dialled_a_silent(
    sim: &Sim,
    gap: ReliableGapReconnect,
    whatami: WhatAmI,
) -> (EngineHold<IpEngine>, StandIn) {
    let peer = silent_at(sim);
    let config = client_config()
        .with(|config| crate::CoopConfig { whatami, ..config })
        .dial(vec![format!("udp/{STAND_IN_AT}")]);
    let engine = sim.open_ip_under(config, policy_of(gap));
    sim.rest(&engine);
    (engine, peer)
}

/// The peer [`dialled_a_silent`] dials.
fn silent_at(sim: &Sim) -> StandIn {
    let peer = sim.stand_in_announcing(STAND_IN_AT, 0xc1, WhatAmI::Peer, CatchAll::None);
    peer.send(Command::MuteInterests);
    peer
}

/// A peer that answers no ask for a key has the link the session dialled closed for a new one after
/// one answer's wait, once: what it declares over the new link is heard, and a number still unknown
/// there closes no other. Turned red by a link that is kept, whose key is heard no more
/// (`Reask::named`), and by one closed at each such number.
#[test]
fn a_silent_peer_is_dialled_again_once() {
    each_seed(|seed| {
        for gap in GAPS {
            for whatami in [WhatAmI::Peer, WhatAmI::Client] {
                for declares in [true, false] {
                    let what = format!("{gap:?} {whatami:?} {declares} (seed {seed:#x})");
                    let sim = Sim::new(seed);
                    let (engine, peer) = dialled_a_silent(&sim, gap, whatami);
                    let heard = hears(&engine);
                    says(&sim, &engine, &peer, by_number("push"));
                    says(&sim, &engine, &peer, by_number("push"));
                    assert_eq!(asked(&peer, NUMBER), 1, "{what}");
                    passes(&sim, &engine, ANSWER_MS / 2);
                    assert_eq!(engine.faces_up(), 1, "within the answer's wait, {what}");
                    let mut waited = ANSWER_MS / 2;
                    while !peer.seen(|seen| seen.read_a_close) {
                        assert!(waited < 2 * ANSWER_MS, "the link stands, {what}");
                        passes(&sim, &engine, 250);
                        waited += 250;
                    }
                    drop(peer);
                    let peer = silent_at(&sim);
                    let mut waited = 0;
                    while !peer.established() || engine.faces_up() == 0 {
                        assert!(waited < LONG_MS, "not dialled again, {what}");
                        passes(&sim, &engine, 250);
                        waited += 250;
                    }
                    if declares {
                        peer.send(Command::DeclareKeyexpr(NUMBER, KEY));
                    }
                    says(&sim, &engine, &peer, by_number("push"));
                    let after = [(KEY.to_owned(), 1)];
                    let expected = if declares { &after[..] } else { &[] };
                    assert_eq!(taken(&heard), expected, "{what}");
                    for _ in 0..8 {
                        passes(&sim, &engine, ROUTER_LEASE_MS);
                        says(&sim, &engine, &peer, by_number("push"));
                    }
                    assert_eq!(engine.faces_up(), 1, "closed once, {what}");
                    assert!(!peer.seen(|seen| seen.read_a_close), "closed once, {what}");
                    let asks = asked(&peer, NUMBER);
                    assert!(asks <= 6, "{asks} asks, {what}");
                    SessionDrive::close(&*engine);
                }
            }
        }
    });
}

/// A peer that dialled the session and dials no link again keeps its link, though its key is heard no
/// more: it is asked a few times and then no more, the log told of the number, and a declaration it
/// makes after all is heard. A client that dialled, which dials again, has its link closed. Turned
/// red by a link closed whoever dialled it (`Session::turn_reask`), and by asks with no end.
#[test]
fn the_link_a_silent_peer_dialled_is_kept() {
    each_seed(|seed| {
        for whatami in [WhatAmI::Peer, WhatAmI::Client] {
            let what = format!("{whatami:?} (seed {seed:#x})");
            warnings::keep();
            let (sim, engine, peer) =
                dialled_by_under(ReliableGapReconnect::Off, seed, "udp", whatami);
            peer.send(Command::MuteInterests);
            let heard = hears(&engine);
            sim.rest(&engine);
            let _ = warnings::take();
            says(&sim, &engine, &peer, by_number("push"));
            let warned = warnings::take();
            assert_eq!(warned.len(), 1, "{what}: {warned:?}");
            assert!(warned[0].contains("key number 7"), "{what}: {warned:?}");
            for _ in 0..8 {
                passes(&sim, &engine, ROUTER_LEASE_MS / 2);
                if peer.ended() || peer.seen(|seen| seen.read_a_close) {
                    break;
                }
                says(&sim, &engine, &peer, by_number("push"));
            }
            if whatami == WhatAmI::Client {
                assert!(peer.seen(|seen| seen.read_a_close), "{what}");
                assert_eq!(asked(&peer, NUMBER), 1, "{what}");
            } else {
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
            }
            warnings::take();
            SessionDrive::close(&*engine);
        }
    });
}

/// A message that overtook the declaration of its number closes no link: the declaration that comes
/// after it settles the ask. Turned red by an ask that only its own answer settles
/// (`Reask::said`).
#[test]
fn a_value_ahead_of_its_declaration_closes_no_link() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (engine, peer) = dialled_a_silent(&sim, ReliableGapReconnect::Off, WhatAmI::Peer);
        let heard = hears(&engine);
        says(&sim, &engine, &peer, by_number("push"));
        passes(&sim, &engine, ANSWER_MS / 4);
        peer.send(Command::DeclareKeyexpr(NUMBER, KEY));
        says(&sim, &engine, &peer, by_number("push"));
        assert_eq!(taken(&heard), [(KEY.to_owned(), 1)], "(seed {seed:#x})");
        passes(&sim, &engine, LONG_MS);
        assert_eq!(engine.faces_up(), 1, "(seed {seed:#x})");
        assert_eq!(asked(&peer, NUMBER), 1, "(seed {seed:#x})");
        SessionDrive::close(&*engine);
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

/// A number of the dictionary the session holds stands for the dictionary's key, declared or not:
/// nothing is asked for it. Turned red by an ask for each number no peer declared.
#[test]
fn a_number_of_the_dictionary_is_not_asked_for() {
    each_seed(|seed| {
        let mut policy = policy_of(ReliableGapReconnect::Off);
        policy
            .select_key_wire_form(wz_session_core::policy::KeyWireForm::Shared)
            .expect("a test build carries every value");
        let ids = wz_session_core::shared_key_ids::KeyIds::new([(NUMBER, KEY)]);
        let ids = crate::OpenKeyIds::shared(ids.expect("a valid dictionary"));
        let (sim, engine, peer) = dialled_by_keyed(policy, ids, seed, "udp", WhatAmI::Peer);
        peer.send(Command::MuteInterests);
        let heard = hears(&engine);
        sim.rest(&engine);
        says(&sim, &engine, &peer, by_number("push"));
        assert_eq!(taken(&heard), [(KEY.to_owned(), 1)], "(seed {seed:#x})");
        passes(&sim, &engine, 2 * ANSWER_MS);
        assert_eq!(asked(&peer, NUMBER), 0, "(seed {seed:#x})");
        SessionDrive::close(&*engine);
    });
}
