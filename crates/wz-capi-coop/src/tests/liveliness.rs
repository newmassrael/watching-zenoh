// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The liveliness plane: the session's tokens reach the router and go when retracted or with
//! their link, and come back over a new one; its liveliness subscribers hear the router's tokens
//! appear and go, are told the ones alive when they ask for history, and hear the tokens of a lost
//! link go. Each test runs in the simulated world (`tests::sim`) under each seed of its list.

use std::sync::Arc;

use wz_capi_port::{EntityRow, LivelinessSink, SessionApi, SessionDrive, WireKey};
use wz_host_sync::Mutex;
use wz_session_core::declare::liveliness_sample::{LivelinessSample, LivelinessSampleKind};
use wz_session_core::declare_form::RetractionKey;

use super::sim::{each_seed, IpEngine, Sim};
use super::{CatchAll, Command};
use crate::CoopConfig;

/// What a liveliness subscriber heard: each sample as its kind and key.
pub(super) type Heard = Arc<Mutex<Vec<(LivelinessSampleKind, String)>>>;

/// Subscribe to the tokens on `keyexpr`, with `history` as given: the subscriber's row and what
/// it hears.
pub(super) fn subscribe(engine: &IpEngine, keyexpr: &str, history: bool) -> (EntityRow, Heard) {
    let heard: Heard = Arc::default();
    let into = heard.clone();
    let sink = LivelinessSink::shared(move |sample: LivelinessSample<'_>| {
        into.lock().push((sample.kind, sample.keyexpr.to_owned()));
    });
    let id = engine
        .declare_entity_on_wire(
            keyexpr,
            WireKey::literal(),
            None,
            wz_capi_port::ListenerAsk::liveliness_subscriber(history, sink),
        )
        .expect("the engine has liveliness")
        .id;
    (id, heard)
}

/// The id the wire names the entity `row` names by, at the router's width: read off its row.
fn on_wire(engine: &IpEngine, row: EntityRow) -> u64 {
    u64::from(engine.entity_id_of(row).expect("the row stands"))
}

fn put(key: &str) -> (LivelinessSampleKind, String) {
    (LivelinessSampleKind::Put, key.to_owned())
}

fn delete(key: &str) -> (LivelinessSampleKind, String) {
    (LivelinessSampleKind::Delete, key.to_owned())
}

/// A token reaches the router under the id the engine gave it, and goes when it is retracted,
/// with its retraction naming its key as zenoh-pico's does; a second token, retracted by id
/// alone, goes too.
#[test]
fn a_token_reaches_the_router_and_goes_when_retracted() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open_ip(sim.config());
        let named = engine
            .declare_entity_on_wire(
                "demo/alive/a",
                WireKey::literal(),
                Some(RetractionKey::literal()),
                wz_capi_port::ListenerAsk::token(()),
            )
            .map(|declared| declared.id)
            .expect("the engine has liveliness");
        let bare = engine
            .declare_entity_on_wire(
                "demo/alive/b",
                WireKey::literal(),
                None,
                wz_capi_port::ListenerAsk::token(()),
            )
            .map(|declared| declared.id)
            .expect("the engine has liveliness");
        // The session hands out its entity ids in a u32 space; the router reads a declared id at
        // wire width, so the comparison widens what the session handed out.
        let (named_on_wire, bare_on_wire) = (on_wire(&engine, named), on_wire(&engine, bare));
        sim.reads_until(&engine, "the router to hold both tokens", || {
            router.seen(|s| {
                s.tokens
                    .contains(&(named_on_wire, "demo/alive/a".to_owned()))
                    && s.tokens
                        .contains(&(bare_on_wire, "demo/alive/b".to_owned()))
            })
        });

        engine.undeclare_entity(named);
        sim.reads_until(&engine, "the named retraction to reach the router", || {
            router.seen(|s| s.tokens == [(bare_on_wire, "demo/alive/b".to_owned())])
        });
        engine.undeclare_entity(bare);
        sim.reads_until(&engine, "the bare retraction to reach the router", || {
            router.seen(|s| s.tokens.is_empty())
        });
        // Retracting one already retracted does nothing.
        engine.undeclare_entity(bare);
    });
}

/// A token named by a key expression the program declared holds that declaration while it stands:
/// the program letting go of the key leaves it declared, and the token's retraction takes it with
/// it, after the token. The CONTROL is the declaration held by the program alone, which goes as
/// soon as it is let go of.
#[test]
fn a_token_holds_the_declaration_its_key_is_named_by() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open_ip(sim.config());
        let declared = |engine: &IpEngine| -> Vec<String> {
            engine
                .keyexpr_declarations()
                .into_iter()
                .map(|(_, key)| key)
                .collect()
        };
        let alone = engine.acquire_keyexpr("demo/alone").expect("a row is free");
        alone.release(&*engine);
        assert!(declared(&engine).is_empty(), "CONTROL: let go of, it goes");

        let held = engine.acquire_keyexpr("demo/alive").expect("a row is free");
        let prefix = crate::tests::held_mapping(&held);
        let token = engine
            .declare_entity_on_wire(
                "demo/alive/x",
                WireKey::aliased(prefix, Some("/x".to_owned())),
                Some(RetractionKey::declared(prefix, "/x")),
                wz_capi_port::ListenerAsk::token(()),
            )
            .map(|declared| declared.id)
            .expect("the engine has liveliness");
        let id = on_wire(&engine, token);
        sim.reads_until(&engine, "the router to hold the token", || {
            router.seen(|s| s.tokens == [(id, "demo/alive/x".to_owned())])
        });
        held.release(&*engine);
        assert_eq!(
            declared(&engine),
            ["demo/alive".to_owned()],
            "the token holds the declaration"
        );
        engine.undeclare_entity(token);
        assert!(
            declared(&engine).is_empty(),
            "and lets go of it with itself"
        );
        sim.reads_until(&engine, "the retraction to reach the router", || {
            router.seen(|s| s.tokens.is_empty())
        });
    });
}

/// What a session of zenoh-pico's wire tells the peer of its first transport of a token, in the
/// one order it arrives, as zenoh-pico tells it: the whole key declared before the token
/// (`vendor/zenoh-pico/src/net/liveliness.c` @ `_Z_RETURN_IF_ERR(_z_declared_keyexpr_declare(zn, &ke, keyexpr));`),
/// the token's retraction, then the key's, which its declaration lets go of after it
/// (`vendor/zenoh-pico/src/net/liveliness.c` @ `ret = _z_liveliness_send_undeclare_token(zn, token->_id, ke);`),
/// no `DeclareFinal`, as zenoh-pico opens its first transport with no push
/// (`vendor/zenoh-pico/src/transport/manager.c` @ `ret = _z_transport_peer_unicast_add(&zt->_transport._unicast, &tp_param, *_z_link_get_socket(zl),`),
/// and nothing at the close, which lets the session's declarations go with no word to the peer
/// (`vendor/zenoh-pico/src/session/utils.c` @ `_z_flush_local_resources(zn);`). A peer that dialled
/// a peer and a client of a router are told the same, and a token the close finds alive is not
/// retracted on the wire. Turned red by a key retracted twice or before its token, a Final over
/// the first transport, or a retraction sent by the close.
#[cfg(any(feature = "push", feature = "listen", wz_initial_final))]
#[test]
fn a_pico_sessions_token_is_told_its_first_transport_in_zenoh_picos_order() {
    use super::sim::{SESSION_HOST, STAND_IN_AT};
    use super::{client_config, config_zid, ROUTER_ZID};
    use crate::InitialFinal;
    use wz_capi_port::OwnPrefix;
    use wz_session_core::link_restriction::EntityLinks;
    use wz_session_core::session_tables::own_key::{KeyStated, RowAsk};
    use wz_session_core::session_tables::ListenerAsk;
    use wz_session_core::wire_dialect::WireDialect;
    use wz_session_core::WhatAmI;

    let cases = [
        (
            "a peer that dialled a peer, the token retracted",
            WhatAmI::Peer,
            WhatAmI::Peer,
            true,
        ),
        (
            "a client of a router, the token retracted",
            WhatAmI::Client,
            WhatAmI::Router,
            true,
        ),
        (
            "a peer that dialled a peer, the token alive at the close",
            WhatAmI::Peer,
            WhatAmI::Peer,
            false,
        ),
    ];
    each_seed(|seed| {
        for (what, role, remote_role, retracted) in cases {
            let sim = Sim::new(seed);
            let remote =
                sim.tcp_stand_in_announcing(STAND_IN_AT, ROUTER_ZID, remote_role, CatchAll::None);
            let session = sim.open_handed(
                SESSION_HOST,
                client_config()
                    .with(|config| CoopConfig {
                        whatami: role,
                        initial_final: InitialFinal::BESIDE_THE_FIRST_TRANSPORT,
                        ..config
                    })
                    .asking(|asks| crate::OpenAsks {
                        zid: config_zid(0xa7),
                        ..asks
                    })
                    .dial(vec![format!("tcp/{STAND_IN_AT}")])
                    .spoken_in(WireDialect::Pico),
            );
            sim.turns_until("the session to hold its face", || session.faces_up() == 1);
            let key = KeyStated {
                cut: OwnPrefix::Whole,
                held: None,
                retracts: true,
                announced: false,
                gated: true,
                needs_link: false,
                owner: core::ptr::null(),
            };
            let mut order = Some(ListenerAsk::token(()));
            let (token, _) = session
                .declare_row(
                    "demo/alive/pico",
                    key,
                    EntityLinks::ANY,
                    RowAsk::Listener(&mut order),
                )
                .expect("the engine has liveliness");
            let order = || remote.seen(|seen| seen.declaration_order.clone());
            sim.turns_until("the peer to be told the token", || {
                order().contains(&"token")
            });
            if retracted {
                session.undeclare_entity(token);
                sim.turns_until("the token's retraction", || {
                    order().contains(&"undeclare-token")
                });
            }
            sim.turns_to_rest();
            let before_close = order();
            drop(session);
            sim.turns_to_rest();
            let told: &[&str] = if retracted {
                &["keyexpr", "token", "undeclare-token", "undeclare-keyexpr"]
            } else {
                &["keyexpr", "token"]
            };
            assert_eq!(before_close, told, "{what}: what the open session told");
            assert_eq!(order(), told, "{what}: the close told nothing more");
        }
    });
}

/// The declarations and interests each frame of each stream the host `sim` records wrote carries,
/// by kind, a frame that carries none of them left out, the streams in the order they were made.
#[cfg(all(feature = "listen", feature = "push", not(wz_told_at_once)))]
fn told_by_stream(sim: &Sim) -> Vec<Vec<Vec<&'static str>>> {
    use wz_codecs::declare::DeclareVariantIn as V;
    use wz_session_core::inbound::{parse_inbound_consuming, InboundFrame};
    use wz_session_core::interest_build::interest_body;
    use wz_session_core::network_message::{parse_frame_payload, NetworkMessage};
    let said = |message: &NetworkMessage| match message {
        NetworkMessage::Interest(asks) => match interest_body(&asks.header_c_or_f) {
            Some(_) => Some("interest"),
            None => Some("interest-end"),
        },
        NetworkMessage::Declare(declare) => Some(match &declare.body {
            V::CodecZenohDeclKexpr(_) => "keyexpr",
            V::CodecZenohUndeclKexpr(_) => "undeclare-keyexpr",
            V::CodecZenohDeclSubscriber(_) => "subscriber",
            V::CodecZenohDeclToken(_) => "token",
            V::CodecZenohUndeclToken(_) => "undeclare-token",
            _ => "other",
        }),
        _ => None,
    };
    let told_on = |stream: Vec<u8>| {
        let mut frames = Vec::new();
        let mut rest = stream.as_slice();
        while let Some((len, after)) = rest.split_first_chunk::<2>() {
            let (batch, next) = after.split_at(usize::from(u16::from_le_bytes(*len)));
            rest = next;
            if let Ok((InboundFrame::Frame { payload, .. }, _)) = parse_inbound_consuming(batch) {
                let messages = parse_frame_payload(&payload).expect("a frame the session wrote");
                let told: Vec<_> = messages.iter().filter_map(said).collect();
                if !told.is_empty() {
                    frames.push(told);
                }
            }
        }
        frames
    };
    sim.recorded_writes().into_iter().map(told_on).collect()
}

/// The frames of the one stream the host `sim` records wrote ([`told_by_stream`]).
#[cfg(all(feature = "listen", feature = "push", not(wz_told_at_once)))]
fn told_by_frame(sim: &Sim) -> Vec<Vec<&'static str>> {
    told_by_stream(sim).concat()
}

/// A frame of a build that tells an entity in one with its key's declaration, and two of one that
/// tells each apart: `first`, then `second`.
#[cfg(all(feature = "listen", feature = "push", not(wz_told_at_once)))]
fn frames_of(first: &'static str, second: &'static str) -> Vec<Vec<&'static str>> {
    if wz_session_core::session_tables::told::KEY_BESIDE {
        vec![vec![first, second]]
    } else {
        vec![vec![first], vec![second]]
    }
}

/// How an entity on a key declaration of its own, the whole key, states that key, as zenoh-pico's
/// does.
#[cfg(all(feature = "listen", feature = "push", not(wz_told_at_once)))]
fn on_its_own_key() -> wz_session_core::session_tables::own_key::KeyStated {
    wz_session_core::session_tables::own_key::KeyStated {
        cut: wz_capi_port::OwnPrefix::Whole,
        held: None,
        retracts: true,
        announced: false,
        gated: true,
        needs_link: false,
        owner: core::ptr::null(),
    }
}

/// An entity made on a key of its own is told in one frame with that key's declaration, and
/// retracted in one with the key's retraction, in the order a session that sends each apart tells
/// them; a build that sends each apart tells them in two. A token and a liveliness subscriber,
/// whose message is an Interest, are told alike, and so is a subscriber that asks for its history
/// whether it is handed a token first or the session knows none it hears. The key of a subscriber
/// that hears its own session alone, which is told to no peer, goes alone. The CONTROL is the peer,
/// which holds the token and lets go of it. Turned red by an engine that hands its link the two
/// apart (`Beside::on`, `Replays::tell_made`, `wz_session_control::owed::OwedWalk`) or in the
/// other order, by a key passed over with the entity that tells nothing (`Replays::tell_made`), and
/// by a key told ahead of the history its ask waits for (`Session::declare_row`'s `held_back`).
#[cfg(all(feature = "listen", feature = "push", not(wz_told_at_once)))]
#[test]
fn an_entity_and_its_own_key_are_told_in_one_frame() {
    tell_an_entity_and_its_own_key(wz_session_core::WhatAmI::Peer);
}

/// A client tells an entity and its key as a peer does, though a refusal of its one link takes the
/// declaration back. Turned red by a client whose key is written as it is decided, ahead of its
/// entity (`Replays::announce`).
#[cfg(all(feature = "listen", feature = "push", not(wz_told_at_once)))]
#[test]
fn a_clients_entity_and_its_own_key_are_told_in_one_frame() {
    tell_an_entity_and_its_own_key(wz_session_core::WhatAmI::Client);
}

/// The declarations [`an_entity_and_its_own_key_are_told_in_one_frame`] reads, of a session of role
/// `whatami`.
#[cfg(all(feature = "listen", feature = "push", not(wz_told_at_once)))]
fn tell_an_entity_and_its_own_key(whatami: wz_session_core::WhatAmI) {
    use super::sim::{SESSION_HOST, STAND_IN_AT};
    use super::{client_config, config_zid, ROUTER_ZID};
    use wz_capi_port::SubscriberSink;
    use wz_session_core::link_restriction::EntityLinks;
    use wz_session_core::locality::Locality;
    use wz_session_core::session_tables::own_key::RowAsk;
    use wz_session_core::session_tables::ListenerAsk;
    use wz_session_core::sink::SampleRef;
    use wz_session_core::wire_dialect::WireDialect;
    use wz_session_core::WhatAmI;

    each_seed(|seed| {
        let sim = Sim::new(seed);
        sim.record_writes_from(SESSION_HOST);
        let remote =
            sim.tcp_stand_in_announcing(STAND_IN_AT, ROUTER_ZID, WhatAmI::Peer, CatchAll::None);
        let session = sim.open_handed(
            SESSION_HOST,
            client_config()
                .with(|config| CoopConfig { whatami, ..config })
                .asking(|asks| crate::OpenAsks {
                    zid: config_zid(0xa7),
                    ..asks
                })
                .dial(vec![format!("tcp/{STAND_IN_AT}")])
                .spoken_in(WireDialect::Pico),
        );
        sim.turns_until("the session to hold its face", || session.faces_up() == 1);
        sim.turns_to_rest();
        let mut read = told_by_frame(&sim).len();
        let mut told = |what: &str, expected: Vec<Vec<&'static str>>| {
            sim.turns_to_rest();
            let frames = told_by_frame(&sim);
            assert_eq!(frames[read..], expected, "{what}");
            read = frames.len();
        };
        let key = on_its_own_key();
        let declare = |key_text: &str, ask: ListenerAsk<_>| {
            let mut ask = Some(ask);
            session
                .declare_row(key_text, key, EntityLinks::ANY, RowAsk::Listener(&mut ask))
                .expect("the engine has liveliness")
                .0
        };
        let token = declare("demo/alive/own", ListenerAsk::token(()));
        told("a token declared", frames_of("keyexpr", "token"));
        assert_eq!(remote.seen(|seen| seen.tokens.len()), 1, "CONTROL");
        session.undeclare_entity(token);
        told(
            "a token retracted",
            frames_of("undeclare-token", "undeclare-keyexpr"),
        );
        assert_eq!(remote.seen(|seen| seen.tokens.len()), 0, "CONTROL");
        let sink = SubscriberSink::shared(|_: &SampleRef<'_>| {});
        let own = declare(
            "demo/own",
            ListenerAsk::subscriber(Locality::SessionLocal, sink),
        );
        told(
            "a key whose entity tells its peer nothing",
            vec![vec!["keyexpr"]],
        );
        session.undeclare_entity(own);
        told("that key retracted alone", vec![vec!["undeclare-keyexpr"]]);
        let heard = Heard::default();
        let into = heard.clone();
        let watch = |history: bool| {
            let into = into.clone();
            let sink = LivelinessSink::shared(move |sample: LivelinessSample<'_>| {
                into.lock().push((sample.kind, sample.keyexpr.to_owned()));
            });
            declare(
                "demo/watched",
                ListenerAsk::liveliness_subscriber(history, sink),
            )
        };
        for history in [false, true] {
            let watcher = watch(history);
            told("a watcher declared", frames_of("keyexpr", "interest"));
            session.undeclare_entity(watcher);
            told(
                "a watcher ended",
                frames_of("interest-end", "undeclare-keyexpr"),
            );
        }
        assert!(heard.lock().is_empty(), "CONTROL: no token stands");
        remote.send(Command::DeclareToken(9, "demo/watched"));
        sim.turns_to_rest();
        watch(true);
        assert_eq!(*heard.lock(), [put("demo/watched")], "its history");
        // A client tells the key ahead of the history (`a_client_tells_the_key_of_a_history_ahead_of_it`).
        let handed = match whatami {
            WhatAmI::Client => vec![vec!["keyexpr"], vec!["interest"]],
            _ => frames_of("keyexpr", "interest"),
        };
        told("a watcher handed its history", handed);
    });
}

/// The world of a liveliness subscriber with history on `demo/watched`, whose callback is `call`:
/// a session of role `whatami` that tells a key it declares as `announce` says, open to a peer at
/// each address of `peers`, the first of which holds a token on that key. `call` is handed the
/// session and the subscriber's row. What is answered is the session, the peers, and the frames
/// each peer was told from the subscriber's declaration on.
#[cfg(all(feature = "listen", feature = "push", not(wz_told_at_once)))]
fn watched_with_history(
    sim: &Sim,
    whatami: wz_session_core::WhatAmI,
    announce: wz_session_core::policy::DeclaredKeyAnnounce,
    peers: &[std::net::SocketAddr],
    call: impl Fn(&IpEngine, EntityRow) + Send + Sync + 'static,
) -> (
    super::sim::HandedSession,
    Vec<super::sim::StandIn>,
    Vec<Vec<Vec<&'static str>>>,
) {
    use super::sim::SESSION_HOST;
    use super::{client_config, config_zid, ROUTER_ZID};
    use std::sync::atomic::{AtomicUsize, Ordering};
    use wz_session_core::link_restriction::EntityLinks;
    use wz_session_core::session_tables::own_key::RowAsk;
    use wz_session_core::wire_dialect::WireDialect;
    use wz_session_core::WhatAmI;

    sim.record_writes_from(SESSION_HOST);
    let stand_ins: Vec<_> = peers
        .iter()
        .zip(ROUTER_ZID..)
        .map(|(at, zid)| sim.tcp_stand_in_announcing(*at, zid, WhatAmI::Peer, CatchAll::None))
        .collect();
    let config = client_config()
        .with(|config| CoopConfig { whatami, ..config })
        .asking(|asks| crate::OpenAsks {
            zid: config_zid(0xa7),
            ..asks
        })
        .dial(vec![format!("tcp/{}", peers[0])])
        .spoken_in(WireDialect::Pico);
    let mut policy = crate::engine::resolve_policy(&config);
    policy
        .select_declared_key_announce(announce)
        .expect("policy-selection keeps every value in the test build's domain");
    let engine = sim
        .open_ip_keyed(SESSION_HOST, config, policy, crate::OpenKeyIds::none())
        .expect("the session opens");
    let session = sim.hand(engine.clone());
    for at in &peers[1..] {
        session
            .attach_face(&format!("tcp/{at}"))
            .expect("the peer is dialled");
    }
    sim.turns_until("the session to hold a face of each peer", || {
        session.faces_up() == peers.len()
    });
    // The ids are handed out in order, so the subscriber is numbered past the probe; its callback
    // finds its row by that id, the declaration not having answered it yet.
    let (probe, _) = subscribe(&engine, "other/probe", false);
    let me = engine.entity_id_of(probe).expect("the probe stands") + 1;
    stand_ins[0].send(Command::DeclareToken(9, "demo/watched"));
    sim.turns_to_rest();
    let before: Vec<_> = told_by_stream(sim).iter().map(Vec::len).collect();
    let called = Arc::new(AtomicUsize::new(0));
    let sink = {
        let called = called.clone();
        LivelinessSink::shared(move |_: LivelinessSample<'_>| {
            called.fetch_add(1, Ordering::SeqCst);
            let row = engine
                .liveliness_subscriber_numbered(me)
                .expect("the subscriber stands while its history is handed");
            call(&engine, row);
        })
    };
    let mut ask = Some(wz_capi_port::ListenerAsk::liveliness_subscriber(true, sink));
    session
        .declare_row(
            "demo/watched",
            on_its_own_key(),
            EntityLinks::ANY,
            RowAsk::Listener(&mut ask),
        )
        .expect("the engine has liveliness");
    sim.turns_to_rest();
    assert_eq!(
        called.load(Ordering::SeqCst),
        1,
        "CONTROL: the history handed the callback the token the session knew"
    );
    let told = told_by_stream(sim)
        .into_iter()
        .zip(before)
        .map(|(frames, before)| frames[before..].to_vec())
        .collect();
    (session, stand_ins, told)
}

/// Every value of `declared-key-announce`, whose held-back keys go to the wire by one body
/// (`SessionTables::tell_keyexpr`).
#[cfg(all(feature = "listen", feature = "push", not(wz_told_at_once)))]
const ANNOUNCES: [wz_session_core::policy::DeclaredKeyAnnounce; 3] = [
    wz_session_core::policy::DeclaredKeyAnnounce::AtDeclare,
    wz_session_core::policy::DeclaredKeyAnnounce::AtFirstEntity,
    wz_session_core::policy::DeclaredKeyAnnounce::AtFirstMatch,
];

/// The callback of a history that declares a subscriber on the key its own subscriber watches: each
/// of `peers` is told the key, then the subscriber named by it, then the watcher's Interest, each
/// once, whatever `declared-key-announce` says.
#[cfg(all(feature = "listen", feature = "push", not(wz_told_at_once)))]
fn a_history_declares_on_its_own_key(peers: &'static [std::net::SocketAddr]) {
    use wz_capi_port::SubscriberSink;
    use wz_session_core::link_restriction::EntityLinks;
    use wz_session_core::locality::Locality;
    use wz_session_core::session_tables::own_key::RowAsk;
    each_seed(move |seed| {
        for announce in ANNOUNCES {
            let sim = Sim::new(seed);
            let (_session, stand_ins, told) = watched_with_history(
                &sim,
                wz_session_core::WhatAmI::Peer,
                announce,
                peers,
                |engine, _| {
                    let sink =
                        SubscriberSink::shared(|_: &wz_session_core::sink::SampleRef<'_>| {});
                    let mut ask = Some(wz_capi_port::ListenerAsk::subscriber(Locality::Any, sink));
                    engine
                        .declare_row(
                            "demo/watched",
                            on_its_own_key(),
                            EntityLinks::ANY,
                            RowAsk::Listener(&mut ask),
                        )
                        .expect("room for a subscriber");
                },
            );
            let mut expected = frames_of("keyexpr", "subscriber");
            expected.push(vec!["interest"]);
            assert_eq!(told.len(), peers.len());
            for (stand_in, told) in stand_ins.iter().zip(told) {
                assert_eq!(told, expected, "{announce:?}");
                stand_in.seen(|seen| {
                    let key = seen.keyexprs.last().copied().expect("the key was told");
                    let (named, rest) = seen.subscriber_names.last().expect("the subscriber was");
                    assert_eq!(
                        (u64::from(*named), rest.as_deref()),
                        (key, None),
                        "{announce:?}: named by the key told ahead of it"
                    );
                });
            }
        }
    });
}

/// A subscriber the history's callback declares on the watched key is told after the key, which it
/// names. Turned red by a key held back that the declaration takes for told
/// (`SessionTables::tell_keyexpr` answering `None` where the session tells a key as it is
/// declared), which leaves the subscriber named by the whole key, and by one told twice.
#[cfg(all(feature = "listen", feature = "push", not(wz_told_at_once)))]
#[test]
fn a_declaration_on_the_key_a_history_waits_with_tells_the_key_first() {
    const PEER: &[std::net::SocketAddr] = &[super::sim::STAND_IN_AT];
    a_history_declares_on_its_own_key(PEER);
}

/// The same with two peers, of which one alone holds the token: the other, which handed the history
/// nothing, is told the key first too. Turned red by a key held back or moved for one face alone.
#[cfg(all(feature = "listen", feature = "push", not(wz_told_at_once)))]
#[test]
fn a_second_peer_is_told_the_key_first_too() {
    const PEERS: &[std::net::SocketAddr] = &[
        super::sim::STAND_IN_AT,
        std::net::SocketAddr::new(
            std::net::IpAddr::V4(std::net::Ipv4Addr::new(10, 0, 0, 3)),
            7447,
        ),
    ];
    a_history_declares_on_its_own_key(PEERS);
}

/// A subscriber its own history's callback undeclares asks its peer nothing and names no key to it:
/// neither the key held back for its ask, nor that key's retraction. Its end alone goes, as
/// zenoh-pico's undeclaration sends one whatever its declaration asked
/// (`vendor/zenoh-pico/src/net/liveliness.c` @ `_z_undeclare_liveliness_subscriber`). Turned red by a key told ahead of the
/// history (`Session::declare_row`'s `held_back`), or told by an ask whose subscriber went
/// (`Declarations::ask_liveliness_subscriber`).
#[cfg(all(feature = "listen", feature = "push", not(wz_told_at_once)))]
#[test]
fn a_subscriber_gone_within_its_history_names_no_key() {
    each_seed(|seed| {
        for announce in ANNOUNCES {
            let sim = Sim::new(seed);
            let (_session, _peer, told) = watched_with_history(
                &sim,
                wz_session_core::WhatAmI::Peer,
                announce,
                &[super::sim::STAND_IN_AT],
                |engine, me| {
                    engine.undeclare_entity(me);
                },
            );
            assert_eq!(told, [vec![vec!["interest-end"]]], "{announce:?}");
        }
    });
}

/// The watched key the history's callback declares for the program is told as any the program
/// declares is, and stays told past the subscriber that held it back: at once under `at-declare`,
/// with its retraction once the program lets go of it, and with no entity on it not at all under
/// `at-first-entity`. Turned red by a program's declaration that takes a key held back for told
/// (`SessionTables::tell_held_keyexpr`), or that tells it with no entity on it.
#[cfg(all(feature = "listen", feature = "push", not(wz_told_at_once)))]
#[test]
fn a_key_the_program_takes_within_a_history_is_told_as_the_policy_says() {
    use wz_session_core::policy::DeclaredKeyAnnounce;
    each_seed(|seed| {
        for announce in ANNOUNCES {
            let sim = Sim::new(seed);
            let kept = Arc::new(Mutex::new(None));
            let keeps = kept.clone();
            let (session, peers, told) = watched_with_history(
                &sim,
                wz_session_core::WhatAmI::Peer,
                announce,
                &[super::sim::STAND_IN_AT],
                move |engine, me| {
                    let hold = engine
                        .acquire_keyexpr("demo/watched")
                        .expect("room for a holder of the key");
                    *keeps.lock() = Some(hold);
                    engine.undeclare_entity(me);
                },
            );
            let expected = match announce {
                DeclaredKeyAnnounce::AtDeclare => vec![vec!["keyexpr"], vec!["interest-end"]],
                DeclaredKeyAnnounce::AtFirstEntity | DeclaredKeyAnnounce::AtFirstMatch => {
                    vec![vec!["interest-end"]]
                }
            };
            let retracted = expected.len() - 1;
            assert_eq!(told, [expected], "{announce:?}");
            let gone = peers[0].seen(|seen| seen.undeclared_keyexprs.len());
            let hold = kept.lock().take().expect("the callback kept it");
            hold.release(&*session);
            sim.turns_to_rest();
            assert_eq!(
                peers[0].seen(|seen| seen.undeclared_keyexprs.len()) - gone,
                retracted,
                "{announce:?}: retracted where it was told"
            );
        }
    });
}

/// A client tells the key as the subscriber is declared, ahead of its history: its one link's
/// refusal of the key fails the declaration whole, which an ask made after the history could not.
/// Turned red by a client that holds the key back (`replay::fails_whole` in
/// `Session::declare_row`), in a build that tells the two in one frame.
#[cfg(all(feature = "listen", feature = "push", not(wz_told_at_once)))]
#[test]
fn a_client_tells_the_key_of_a_history_ahead_of_it() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (_session, _peer, told) = watched_with_history(
            &sim,
            wz_session_core::WhatAmI::Client,
            wz_session_core::policy::DeclaredKeyAnnounce::AtDeclare,
            &[super::sim::STAND_IN_AT],
            |_, _| {},
        );
        assert_eq!(told, [vec![vec!["keyexpr"], vec!["interest"]]]);
    });
}

/// The close takes the session's tokens out of its tables with its other entities, by the walk
/// that lets go of every entity's row. The CONTROL is the session before its close, which holds
/// the token. Turned red by a close that leaves a token's row in the tables.
#[test]
fn the_close_takes_the_sessions_tokens_out_of_its_tables() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let _router = sim.stand_in(CatchAll::None);
        let engine = sim.open_ip(sim.config());
        engine
            .declare_entity_on_wire(
                "demo/closing/token",
                WireKey::literal(),
                None,
                wz_capi_port::ListenerAsk::token(()),
            )
            .expect("the engine has liveliness");
        assert_eq!(
            engine.tokens_left(),
            1,
            "CONTROL: the open session holds it"
        );
        SessionDrive::close(&*engine);
        assert_eq!(engine.tokens_left(), 0, "the close took it");
    });
}

/// A liveliness subscriber hears the router's token appear and go, and only on its key; once it
/// is retracted it hears nothing more, while the CONTROL subscriber on another key hears nothing
/// at all.
#[test]
fn a_liveliness_subscriber_hears_the_routers_tokens_on_its_key() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open_ip(sim.config());
        let (id, heard) = subscribe(&engine, "demo/**", false);
        let (_, elsewhere) = subscribe(&engine, "other/**", false);
        sim.reads_until(&engine, "the router to see both Interests", || {
            router.seen(|s| s.interests >= 2)
        });

        router.send(Command::DeclareToken(1, "demo/t"));
        sim.reads_until(&engine, "the token to be heard", || {
            *heard.lock() == [put("demo/t")]
        });
        router.send(Command::UndeclareToken(1));
        sim.reads_until(&engine, "its retraction to be heard", || {
            *heard.lock() == [put("demo/t"), delete("demo/t")]
        });

        engine.undeclare_entity(id);
        router.send(Command::DeclareToken(2, "demo/u"));
        // The CONTROL's key never matches, so once this token has been dispatched, the retracted
        // subscriber's silence is not that nothing arrived: the session holds it as a peer token.
        router.send(Command::DeclareToken(3, "other/v"));
        sim.reads_until(&engine, "the CONTROL's token to be heard", || {
            *elsewhere.lock() == [put("other/v")]
        });
        assert_eq!(
            heard.lock().len(),
            2,
            "a retracted subscriber hears nothing"
        );
    });
}

/// The token of each of `count` nodes, as the one router a client dials tells of them: under ids of
/// the router's own, in no order of the nodes'.
fn nodes_tokens(count: u32) -> Vec<(u32, &'static str)> {
    // A factor prime to the modulus gives each node an id no other has.
    const IDS: u32 = 1009;
    assert!(count < IDS, "an id for each node");
    (0..count)
        .map(|node| {
            let key = format!("fleet/n{node}/alive");
            (1 + node * 37 % IDS, &*Box::leak(key.into_boxed_str()))
        })
        .collect()
}

/// What `heard` was told of `kind`, the keys in their order.
fn heard_of(heard: &Heard, kind: LivelinessSampleKind) -> Vec<String> {
    let mut keys: Vec<String> = heard
        .lock()
        .iter()
        .filter(|(told, _)| *told == kind)
        .map(|(_, key)| key.clone())
        .collect();
    keys.sort_unstable();
    keys
}

/// The tokens of three hundred nodes come to a client over its one link, and a liveliness
/// subscriber hears each: one that stood before them as each is told, and one that comes after them
/// from its history; each hears every one go. The CONTROL is that the log is told of no refusal.
/// Turned red by a bound of one peer below what the session holds of them all.
#[test]
fn a_subscriber_hears_the_token_of_every_node_behind_one_link() {
    use LivelinessSampleKind::{Delete, Put};
    const NODES: u32 = 300;
    if !cfg!(feature = "host-pages") || wz_session_core::caps::MAX_REMOTE_DECLS < NODES as usize {
        // A build whose block is memory from the open on lays rows out for fewer of a peer.
        return;
    }
    super::warnings::keep();
    let sim = Sim::new(0x5eed_f1ee);
    let router = sim.stand_in(CatchAll::None);
    let engine = sim.open_ip(sim.config());
    let tokens = nodes_tokens(NODES);
    let mut every: Vec<String> = tokens.iter().map(|(_, key)| (*key).to_owned()).collect();
    every.sort_unstable();

    let (_, before) = subscribe(&engine, "fleet/*/alive", false);
    sim.reads_until(&engine, "the router to see the Interest", || {
        router.seen(|s| s.interests >= 1)
    });
    for (id, key) in &tokens {
        router.send(Command::DeclareToken(*id, key));
    }
    sim.reads_until(&engine, "every node's token to be heard", || {
        before.lock().len() >= tokens.len()
    });
    assert_eq!(heard_of(&before, Put), every, "it stood before them");

    let (_, after) = subscribe(&engine, "fleet/*/alive", true);
    sim.reads_until(&engine, "the history to be heard", || {
        after.lock().len() >= tokens.len()
    });
    assert_eq!(heard_of(&after, Put), every, "it came after them");

    for (id, _) in &tokens {
        router.send(Command::UndeclareToken(u64::from(*id)));
    }
    sim.reads_until(&engine, "every token to go", || {
        [&before, &after]
            .iter()
            .all(|heard| heard.lock().len() >= 2 * tokens.len())
    });
    assert_eq!(heard_of(&before, Delete), every);
    assert_eq!(heard_of(&after, Delete), every);
    assert_eq!(
        super::warnings::take(),
        [""; 0],
        "CONTROL: none was refused"
    );
}

/// A session held to twenty tokens, of one peer or of all of them, hears the twenty a router tells
/// it of, by a subscriber that stood before them and by one that comes after; the next is heard by
/// neither, and the log says so at once, naming the limits. One that goes leaves its place to it.
/// Turned red by a token refused with no word, one refused below the limit, or a row not given back.
#[test]
fn a_token_past_the_limit_is_told_in_the_log_and_the_ones_within_it_are_heard() {
    use wz_session_core::limit_binding::{OutsideLimitDomain, Quota};
    use wz_session_core::limits::SessionLimits;
    use LivelinessSampleKind::Put;
    const MOST: usize = 20;
    type States = fn(&mut SessionLimits) -> Result<(), OutsideLimitDomain>;
    let of_one_peer: States = |limits| limits.select_max_remote_decls(Quota::at_most(MOST));
    let of_all: States = |limits| limits.select_session_max_remote_decls(Quota::at_most(MOST));
    for states in [of_one_peer, of_all] {
        let mut limits = SessionLimits::defaults();
        if wz_session_core::caps::MAX_REMOTE_DECLS <= MOST || states(&mut limits).is_err() {
            // The build holds fewer, or its domain is one value.
            continue;
        }
        super::warnings::keep();
        let sim = Sim::new(0x5eed_1a57);
        let router = sim.stand_in(CatchAll::None);
        // Its one link's face alone, so no row is kept for another.
        let engine = sim.open_ip(sim.config().under(limits).with(|config| CoopConfig {
            max_faces: 0,
            ..config
        }));
        let tokens = nodes_tokens(MOST as u32 + 1);
        let ((past_id, past), within) = tokens.split_last().expect("one more than the limit");
        let mut every: Vec<String> = within.iter().map(|(_, key)| (*key).to_owned()).collect();
        every.sort_unstable();
        let (_, before) = subscribe(&engine, "fleet/*/alive", false);
        for (id, key) in within {
            router.send(Command::DeclareToken(*id, key));
        }
        sim.reads_until(&engine, "the tokens within the limit", || {
            before.lock().len() >= MOST
        });
        assert_eq!(super::warnings::take(), [""; 0], "CONTROL: within it");

        router.send(Command::DeclareToken(*past_id, past));
        let warned = std::cell::RefCell::new(Vec::new());
        sim.reads_until(&engine, "the log to be told of the next", || {
            warned.borrow_mut().extend(super::warnings::take());
            !warned.borrow().is_empty()
        });
        let warned = warned.into_inner();
        assert_eq!(warned.len(), 1, "{warned:?}");
        for named in [
            "kept no row of a peer's liveliness token (",
            "(MAX_REMOTE_DECLS, ",
            " SESSION_MAX_REMOTE_DECLS, ",
            "; 1 so far",
        ] {
            assert!(warned[0].contains(named), "{warned:?}");
        }
        assert_eq!(heard_of(&before, Put), every, "it stood before them");
        let (_, after) = subscribe(&engine, "fleet/*/alive", true);
        sim.reads_until(&engine, "the history to be heard", || {
            after.lock().len() >= MOST
        });
        assert_eq!(heard_of(&after, Put), every, "it came after them");

        router.send(Command::UndeclareToken(u64::from(within[0].0)));
        router.send(Command::DeclareToken(*past_id, past));
        sim.reads_until(&engine, "the place given back to be taken", || {
            before.lock().last() == Some(&put(past)) && after.lock().last() == Some(&put(past))
        });
        assert_eq!(super::warnings::take(), [""; 0], "it was kept");
    }
}

/// A peer's token taken while no liveliness subscriber stands is bound with no walk of the one
/// hand-out, and is there for all that reads it after: a subscriber with history is handed it as it
/// declares, one with none hears it go, and neither hears a token retracted before they came. The
/// CONTROL is the token declared while they stand, which each hears by a walk. Turned red by news
/// written with none to hear it (`TokenNews::heard`), by a token dropped with its news, or by a
/// session that says none hears while one stands (`SessionTables::hears_tokens`).
#[test]
fn a_token_no_subscriber_stands_to_hear_is_bound_with_no_walk() {
    each_seed(|seed| {
        use std::sync::atomic::Ordering;
        use wz_session_core::driver_loop::RecordKind;

        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open_ip(sim.config());
        let walks = || engine.takes.hand_outs.load(Ordering::SeqCst);
        let taken =
            || engine.takes.record_hands[RecordKind::Declare as usize].load(Ordering::SeqCst);
        let (walks_before, taken_before) = (walks(), taken());
        router.send(Command::DeclareToken(1, "demo/gone"));
        router.send(Command::UndeclareToken(1));
        router.send(Command::DeclareToken(2, "demo/stays"));
        sim.reads_until(&engine, "the three records to be taken", || {
            taken() - taken_before == 3
        });
        assert_eq!(walks(), walks_before, "none stands, and none is looked for");

        let (_, live) = subscribe(&engine, "demo/**", false);
        let (_, history) = subscribe(&engine, "demo/**", true);
        assert_eq!(
            *history.lock(),
            [put("demo/stays")],
            "the token bound unheard is the history's"
        );
        let walks_before = walks();
        router.send(Command::UndeclareToken(2));
        router.send(Command::DeclareToken(3, "demo/c"));
        sim.reads_until(
            &engine,
            "both to hear the one go and the other come",
            || live.lock().len() == 2 && history.lock().len() == 3,
        );
        assert_eq!(*live.lock(), [delete("demo/stays"), put("demo/c")]);
        assert_eq!(
            *history.lock(),
            [put("demo/stays"), delete("demo/stays"), put("demo/c")]
        );
        assert_eq!(walks() - walks_before, 2, "CONTROL: a walk for each heard");
    });
}

/// A session that names keys as declared opens under `liveliness-interest-keyexprs` = `omit`:
/// leaving the key expressions out of its liveliness Interests asks the peer for its tokens alone,
/// which the peer then names by their whole key, and the session reads a token named whole as it
/// reads any other. Turned red by an open that refuses `omit` where a link does not name keys by
/// a dictionary.
#[test]
fn under_omit_a_declared_session_opens_and_hears_tokens_named_whole() {
    use super::sim::SESSION_HOST;
    use wz_session_core::policy::{KeyWireForm, LivelinessInterestKeyexprs};
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let config = sim.config();
        let mut policy = crate::engine::resolve_policy(&config);
        assert_eq!(
            policy.key_wire_form(),
            KeyWireForm::Declared,
            "CONTROL: declared"
        );
        policy
            .select_liveliness_interest_keyexprs(LivelinessInterestKeyexprs::Omit)
            .expect("a host build allows every value");
        let engine = sim
            .open_ip_keyed(SESSION_HOST, config, policy, crate::OpenKeyIds::none())
            .expect("a declared session opens under omit");
        let (_, heard) = subscribe(&engine, "demo/**", false);
        sim.reads_until(&engine, "the router to see the Interest", || {
            router.seen(|s| s.interests >= 1)
        });
        router.send(Command::DeclareToken(1, "demo/whole"));
        sim.reads_until(&engine, "the token named whole to be heard", || {
            *heard.lock() == [put("demo/whole")]
        });
    });
}

/// A subscriber that asks for history is told the tokens alive when it asked, which the router
/// only answers and never announced; one that does not ask is told none of them, by session-core's
/// rule, which is zenoh's (`dispatch_declare_historical`: pico keeps no history bit and would tell
/// it too).
#[test]
fn a_history_subscriber_is_told_the_tokens_alive_when_it_asked() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open_ip(sim.config());
        router.send(Command::HoldToken(4, "demo/held"));
        sim.reads_until(&engine, "the router to hold its token", || {
            router.seen(|s| s.held == 1)
        });
        // The future-only subscriber is declared first, so the history one's answer comes after its
        // Interest reached the router.
        let (_, future) = subscribe(&engine, "demo/**", false);
        let (_, history) = subscribe(&engine, "demo/**", true);
        sim.reads_until(&engine, "the history subscriber to be told", || {
            *history.lock() == [put("demo/held")]
        });
        assert!(
            future.lock().is_empty(),
            "CONTROL: a subscriber that asked no history is told none"
        );
        // The same token, announced now, reaches both.
        router.send(Command::DeclareToken(5, "demo/new"));
        sim.reads_until(&engine, "the announced token to reach both", || {
            future.lock().contains(&put("demo/new")) && history.lock().contains(&put("demo/new"))
        });
    });
}

/// A subscriber declared with history is handed the tokens the session knows by one walk of the
/// one hand-out, each pinned and called as a live token is, and then a token announced after its
/// declaration, in that order. The CONTROL is the probe, which heard both known tokens first.
/// Turned red by a history handed by a loop of its own, which takes up the hand-out once a token.
#[test]
fn a_history_is_handed_by_one_walk_of_the_one_hand_out_before_a_live_token() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        use std::sync::atomic::Ordering;

        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open_ip(sim.config());
        let (_probe, heard) = subscribe(&engine, "demo/**", false);
        router.send(Command::DeclareToken(1, "demo/a"));
        router.send(Command::DeclareToken(2, "demo/b"));
        sim.reads_until(&engine, "the probe to hear the router's two tokens", || {
            *heard.lock() == [put("demo/a"), put("demo/b")]
        });
        let walks = engine.takes.hand_outs.load(Ordering::SeqCst);
        let (_, history) = subscribe(&engine, "demo/**", true);
        assert_eq!(
            *history.lock(),
            [put("demo/a"), put("demo/b")],
            "the history handed the tokens the session knew as its declaration returned"
        );
        assert_eq!(
            engine.takes.hand_outs.load(Ordering::SeqCst) - walks,
            1,
            "the history's two tokens were handed by one walk of the one hand-out"
        );
        router.send(Command::DeclareToken(3, "demo/c"));
        sim.reads_until(
            &engine,
            "the announced token to reach the history subscriber",
            || history.lock().len() == 3,
        );
        assert_eq!(
            *history.lock(),
            [put("demo/a"), put("demo/b"), put("demo/c")],
            "the live token followed the history"
        );
    });
}

/// A subscriber declared with history on a key no token the session knows is on is handed nothing
/// by its history's one walk, which alone meets the tokens' keys, and has asked the peers as its
/// declaration returns: it hears a token that comes alive after. The CONTROL is the session that
/// knows no token, whose history is walked by none. Turned red by a declaration that meets a
/// token's key ahead of the walk (`Declarations::walks_history`), and by a walk that finds none and
/// asks nothing.
#[cfg(not(wz_told_at_once))]
#[test]
fn a_history_with_no_token_on_its_key_is_walked_once_and_asks() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        use std::sync::atomic::Ordering;

        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open_ip(sim.config());
        let walks = || engine.takes.hand_outs.load(Ordering::SeqCst);
        let before = walks();
        let (_first, _) = subscribe(&engine, "demo/first", true);
        assert_eq!(walks(), before, "CONTROL: with no token known, none walks");
        let (_probe, other) = subscribe(&engine, "other/**", false);
        router.send(Command::DeclareToken(1, "other/a"));
        sim.reads_until(&engine, "the probe to hear the router's token", || {
            *other.lock() == [put("other/a")]
        });
        let before = walks();
        let (_, heard) = subscribe(&engine, "demo/a", true);
        assert_eq!(walks() - before, 1, "the tokens' keys are met by one walk");
        assert!(heard.lock().is_empty(), "none of them on its key");
        sim.reads_until(&engine, "the router to see the three Interests", || {
            router.seen(|s| s.interests >= 3)
        });
        router.send(Command::DeclareToken(2, "demo/a"));
        sim.reads_until(&engine, "the live token to be heard", || {
            *heard.lock() == [put("demo/a")]
        });
    });
}

/// A declaration and a retraction are told the router by what the tables say its face is owed, so
/// the plan each takes holds no leg and none is written; both reach the router. The CONTROL is a
/// keep-alive the program asks for, a message of the operation's own, whose plan's leg is written.
/// Turned red by a plan of no entry whose faces' legs are walked (`Session::finish_plan`).
#[cfg(wz_plans)]
#[test]
fn a_declaration_writes_no_leg_of_its_plan() {
    use std::sync::atomic::Ordering::SeqCst;

    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open_ip(sim.config());
        let counts = || {
            (
                engine.takes.plans_begun.load(SeqCst),
                engine.takes.plans_written.load(SeqCst),
            )
        };
        let (begun, written) = counts();
        let (watch, _) = subscribe(&engine, "demo/watched", false);
        sim.reads_until(&engine, "the router to see the Interest", || {
            router.seen(|s| s.interests >= 1)
        });
        engine.undeclare_entity(watch);
        let after = counts();
        assert!(after.0 > begun, "each decides through a plan");
        assert_eq!(after.1, written, "and none has a leg to write");
        assert_eq!(SessionDrive::send_keep_alive(&*engine), Ok(()));
        assert_eq!(
            counts().1,
            written + 1,
            "CONTROL: a message of the operation's own is a leg"
        );
    });
}

/// A session whose ABI tells its own tokens to itself (`CoopConfig::liveliness_to_self`) tells
/// its own liveliness subscribers each of its tokens on their key as it is declared and as it is
/// retracted, on the thread that declares or retracts it, and a subscriber that asks for history
/// the ones alive when it asked; its token on another key reaches neither. The CONTROL is a session
/// whose ABI does not, zenoh-pico's, whose subscribers hear nothing of its own tokens. Turned red
/// by a declaration or a retraction that tells the session's own subscribers nothing, a history
/// that lists the peers' tokens alone, or a walk that reads past the subscriber's key.
#[cfg(feature = "liveliness-to-self")]
#[test]
fn a_session_that_tells_itself_tells_its_own_subscribers_its_own_tokens() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        for to_self in [
            Some(crate::LivelinessToSelf::EachToken),
            #[cfg(feature = "liveliness-by-key")]
            Some(crate::LivelinessToSelf::EachKey),
            None,
        ] {
            let _router = sim.stand_in(CatchAll::None);
            let engine = sim.open_ip(sim.config().with(|config| CoopConfig {
                liveliness_to_self: to_self,
                ..config
            }));
            let token = |key: &str| {
                engine
                    .declare_entity_on_wire(
                        key,
                        WireKey::literal(),
                        None,
                        wz_capi_port::ListenerAsk::token(()),
                    )
                    .expect("the engine has liveliness")
                    .id
            };
            let _held = token("demo/self/held");
            let (_, live) = subscribe(&engine, "demo/self/**", false);
            let (_, history) = subscribe(&engine, "demo/self/**", true);
            let fresh = token("demo/self/fresh");
            let _elsewhere = token("other/self");
            engine.undeclare_entity(fresh);

            let (told_live, told_history) = if to_self.is_some() {
                (
                    vec![put("demo/self/fresh"), delete("demo/self/fresh")],
                    vec![
                        put("demo/self/held"),
                        put("demo/self/fresh"),
                        delete("demo/self/fresh"),
                    ],
                )
            } else {
                (Vec::new(), Vec::new())
            };
            assert_eq!(*live.lock(), told_live, "liveliness_to_self {to_self:?}");
            assert_eq!(
                *history.lock(),
                told_history,
                "liveliness_to_self {to_self:?}"
            );
        }
    });
}

/// The close tells the session's own liveliness subscribers nothing of its tokens' going, on a
/// session that tells itself its tokens, as zenoh's close takes its liveliness subscribers out
/// before anything of the session goes (`zenoh/src/api/session.rs` @
/// `let _liveliness_subscribers = std::mem::take(&mut state.liveliness_subscribers);`): a
/// subscriber whose row the close's walk reaches after a token's hears no Delete of it. The
/// CONTROL is the Put the session told the subscriber of the token declared after it. Turned red
/// by a close that hands the session's own subscribers its tokens' Deletes
/// (`Session::hand_own_token` in `Session::let_go_of_rows`).
#[cfg(feature = "liveliness-to-self")]
#[test]
fn the_close_tells_its_own_subscribers_nothing_of_its_tokens() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let _router = sim.stand_in(CatchAll::None);
        let engine = sim.open_ip(sim.config().with(|config| CoopConfig {
            liveliness_to_self: Some(crate::LivelinessToSelf::EachToken),
            ..config
        }));
        let token = |key: &str| {
            engine
                .declare_entity_on_wire(
                    key,
                    WireKey::literal(),
                    None,
                    wz_capi_port::ListenerAsk::token(()),
                )
                .expect("the engine has liveliness")
                .id
        };
        let _first = token("demo/close/first");
        let (_, live) = subscribe(&engine, "demo/close/**", false);
        let _second = token("demo/close/second");
        assert_eq!(
            *live.lock(),
            vec![put("demo/close/second")],
            "CONTROL: the session told itself the token declared after the subscriber"
        );
        SessionDrive::close(&*engine);
        assert_eq!(
            *live.lock(),
            vec![put("demo/close/second")],
            "the close told no Delete"
        );
    });
}

/// A history subscriber that undeclares itself from inside its history, in a build whose read
/// steps its one link itself, is let go of as that call ends, before its declaration returns: no
/// delivery after the declaration is owed the row. The callback cannot be told its own id before
/// the declaration returns, so it undeclares the id the session hands out next after the probe's,
/// as the session numbers its entities in turn; the declaration's own id is checked to be that
/// one. The CONTROL is the call itself: the history handed the callback the token the probe
/// heard. Turned red by a history call whose end lets go of no row.
#[test]
fn a_history_subscriber_undeclared_from_its_history_is_let_go_of_before_its_declaration_returns() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

        /// Marks its own drop.
        struct Dropped(Arc<AtomicBool>);
        impl Drop for Dropped {
            fn drop(&mut self) {
                self.0.store(true, Ordering::SeqCst);
            }
        }

        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open_ip(sim.config());
        let (probe, heard) = subscribe(&engine, "demo/**", false);
        router.send(Command::DeclareToken(1, "demo/held"));
        sim.reads_until(&engine, "the probe to hear the router's token", || {
            *heard.lock() == [put("demo/held")]
        });
        // The ids are handed out in order, so the next subscriber is numbered past the probe; its
        // callback finds its row by that id, the declaration not having answered it yet.
        let me = engine.entity_id_of(probe).expect("the probe stands") + 1;
        let undeclared = Arc::new(Mutex::new(None));
        let dropped = Arc::new(AtomicBool::new(false));
        let called = Arc::new(AtomicUsize::new(0));
        let sink = {
            let guard = Dropped(dropped.clone());
            let called = called.clone();
            let undeclared = undeclared.clone();
            let undeclaring = engine.clone();
            LivelinessSink::shared(move |_sample: LivelinessSample<'_>| {
                let _held = &guard;
                called.fetch_add(1, Ordering::SeqCst);
                let row = undeclaring
                    .liveliness_subscriber_numbered(me)
                    .expect("the subscriber stands while its history is handed");
                *undeclared.lock() = Some(row);
                undeclaring.undeclare_entity(row);
            })
        };
        let id = engine
            .declare_entity_on_wire(
                "demo/**",
                WireKey::literal(),
                None,
                wz_capi_port::ListenerAsk::liveliness_subscriber(true, sink),
            )
            .expect("the engine has liveliness")
            .id;
        assert_eq!(
            *undeclared.lock(),
            Some(id),
            "the callback undeclared its own subscriber"
        );
        assert_eq!(
            called.load(Ordering::SeqCst),
            1,
            "CONTROL: the history handed the callback the token the session knew"
        );
        assert!(
            dropped.load(Ordering::SeqCst),
            "the callback was let go of as its history's call ended"
        );
        SessionDrive::close(&*engine);
    });
}

/// A router that goes takes its tokens with it, and the subscriber hears each go; a router on the
/// same endpoint after it is told the session's token again and hears its subscriber's Interest,
/// so its token is heard too.
#[test]
fn a_lost_link_takes_the_routers_tokens_and_a_new_one_is_told_the_sessions() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open_ip(sim.config().with(|config| CoopConfig {
            redial_ms: core::num::NonZeroU64::new(50),
            open_timeout_ms: 300,
            ..config
        }));
        let (_, heard) = subscribe(&engine, "demo/**", false);
        let token = engine
            .declare_entity_on_wire(
                "demo/mine",
                WireKey::literal(),
                None,
                wz_capi_port::ListenerAsk::token(()),
            )
            .map(|declared| declared.id)
            .expect("the engine has liveliness");
        let token = on_wire(&engine, token);
        router.send(Command::DeclareToken(6, "demo/theirs"));
        sim.reads_until(&engine, "the router's token to be heard", || {
            *heard.lock() == [put("demo/theirs")]
        });
        sim.reads_until(&engine, "the router to hold the session's token", || {
            router.seen(|s| s.tokens == [(token, "demo/mine".to_owned())])
        });

        router.send(Command::Close);
        drop(router);
        // The client's lost link writes its own Close and stands closing until its timeout before
        // the router's tokens go, so the clock moves on as the session is stepped.
        sim.steps_with_time(
            &engine,
            10,
            "the router's token to go with its link",
            || *heard.lock() == [put("demo/theirs"), delete("demo/theirs")],
        );

        let router = sim.stand_in(CatchAll::None);
        sim.steps_with_time(
            &engine,
            10,
            "the new router to be told the session's token",
            || router.seen(|s| s.tokens == [(token, "demo/mine".to_owned())]),
        );
        sim.steps_with_time(
            &engine,
            10,
            "the subscriber's Interest to reach the new router",
            || router.seen(|s| s.interests >= 1),
        );
        router.send(Command::DeclareToken(7, "demo/again"));
        sim.steps_with_time(&engine, 10, "the new router's token to be heard", || {
            heard.lock().last() == Some(&put("demo/again"))
        });
        SessionDrive::close(&*engine);
    });
}

/// A link that comes up after a liveliness subscriber was declared is asked again for what the
/// subscriber hears in zenoh's dialect, and in zenoh-pico's only by a client, whose reopen sends its
/// Interests again: a pico peer tells a new peer its declarations alone. The session's token tells
/// when the new link's replay has run. The CONTROL is the first router, up when the subscriber
/// was declared, which hears its Interest in every case. Turned red by a transfer that asks past
/// the dialect (`TransferTo::asks` in `replay.rs`), or one that does not ask where it does.
#[test]
fn a_new_link_is_asked_again_for_a_liveliness_subscriber_as_the_dialect_says() {
    each_seed(|seed| {
        use wz_capi_port::PeerLists;
        use wz_session_core::wire_dialect::WireDialect;
        use wz_session_core::WhatAmI;
        let cases = [
            (WireDialect::Zenoh, WhatAmI::Peer, 1),
            (WireDialect::Pico, WhatAmI::Peer, 0),
            (WireDialect::Pico, WhatAmI::Client, 1),
        ];
        for (dialect, whatami, asked) in cases {
            let sim = Sim::new(seed);
            let router = sim.stand_in(CatchAll::None);
            let engine = sim.open_ip(
                sim.config()
                    .with(|config| CoopConfig {
                        whatami,
                        redial_ms: core::num::NonZeroU64::new(50),
                        open_timeout_ms: 300,
                        ..config
                    })
                    .spoken_in(dialect),
            );
            let _subscriber = subscribe(&engine, "demo/**", false);
            let token = engine
                .declare_entity_on_wire(
                    "demo/mine",
                    WireKey::literal(),
                    None,
                    wz_capi_port::ListenerAsk::token(()),
                )
                .map(|declared| declared.id)
                .expect("the engine has liveliness");
            let token = on_wire(&engine, token);
            sim.reads_until(
                &engine,
                "CONTROL: the first router to hear the subscriber's Interest",
                || router.seen(|s| s.interests == 1),
            );
            router.send(Command::Close);
            drop(router);
            sim.reads_until(&engine, "the link to be lost", || {
                engine.peer_identities().is_empty()
            });
            let router = sim.stand_in(CatchAll::None);
            sim.steps_with_time(
                &engine,
                10,
                "the new router to be told the session's token",
                || router.seen(|s| s.tokens == [(token, "demo/mine".to_owned())]),
            );
            // What the replay sends is sent by the turn that told the token; a later read sends no
            // more of it.
            sim.rest(&engine);
            assert_eq!(
                router.seen(|s| s.interests),
                asked,
                "{dialect:?} as {whatami:?}: the Interests the new link was sent"
            );
            SessionDrive::close(&*engine);
        }
    });
}

/// A liveliness subscriber's Interest ends over the links whose peer was asked it alone: a link that
/// came up after the subscriber was declared, where the dialect asks a new link nothing, is told
/// neither the Interest nor its end. zenoh-pico sends the end to every peer, a preset defect fixed
/// here: the peer never held the Interest, and zenoh's drops the end. The CONTROL is a subscriber
/// declared over the new link, whose end it hears in every case. Turned red by an end told past
/// the link's asks (`Asks::asked` in `replay.rs`), or one held back where the link was asked.
#[test]
fn a_liveliness_subscribers_end_goes_where_it_was_asked_alone_a_preset_defect_fixed() {
    each_seed(|seed| {
        use wz_capi_port::PeerLists;
        use wz_session_core::wire_dialect::WireDialect;
        use wz_session_core::WhatAmI;
        let cases = [
            (WireDialect::Zenoh, WhatAmI::Peer, true),
            (WireDialect::Pico, WhatAmI::Peer, false),
            (WireDialect::Pico, WhatAmI::Client, true),
        ];
        for (dialect, whatami, asked) in cases {
            let sim = Sim::new(seed);
            let router = sim.stand_in(CatchAll::None);
            let engine = sim.open_ip(
                sim.config()
                    .with(|config| CoopConfig {
                        whatami,
                        redial_ms: core::num::NonZeroU64::new(50),
                        open_timeout_ms: 300,
                        ..config
                    })
                    .spoken_in(dialect),
            );
            let (before, _) = subscribe(&engine, "demo/**", false);
            let before_id = on_wire(&engine, before);
            sim.reads_until(
                &engine,
                "the first router to hear the subscriber's Interest",
                || router.seen(|s| s.interests == 1),
            );
            router.send(Command::Close);
            drop(router);
            sim.reads_until(&engine, "the link to be lost", || {
                engine.peer_identities().is_empty()
            });
            let router = sim.stand_in(CatchAll::None);
            sim.steps_with_time(&engine, 10, "the new link to come up", || {
                !engine.peer_identities().is_empty()
            });
            let (after, _) = subscribe(&engine, "demo/after/**", false);
            let after_id = on_wire(&engine, after);
            // An Interest and its end each carry the subscriber's id.
            let sent =
                |id: u64| router.seen(|s| s.interest_ids.iter().filter(|&&of| of == id).count());
            sim.steps_with_time(&engine, 10, "the new router to hear its Interests", || {
                sent(after_id) == 1 && sent(before_id) == usize::from(asked)
            });
            engine.undeclare_entity(before);
            engine.undeclare_entity(after);
            sim.steps_with_time(
                &engine,
                10,
                "CONTROL: the new router to hear the later subscriber's end",
                || sent(after_id) == 2,
            );
            sim.rest(&engine);
            assert_eq!(
                sent(before_id),
                if asked { 2 } else { 0 },
                "{dialect:?} as {whatami:?}: the earlier subscriber's Interest and end over the new link"
            );
            SessionDrive::close(&*engine);
        }
    });
}

/// A token that answers a pending snapshot is the snapshot's alone, and a token announced after it
/// is the liveliness subscribers': the read lends a declaration once, asking the snapshots first,
/// and the subscribers' table binds only a token no pending snapshot names. The CONTROL is the
/// announced token, which the subscriber hears. Turned red by a lend that tells a claimed token
/// to the subscribers too, or that claims a token no snapshot asked for.
#[cfg(feature = "liveliness-get")]
#[test]
fn a_token_answering_a_snapshot_is_the_snapshots_and_an_announced_one_the_subscribers() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        use wz_capi_port::ReplyCallback;
        use wz_session_core::reply_sink::ReplyRef;

        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open_ip(sim.config());
        router.send(Command::HoldToken(6, "demo/ls/held"));
        sim.reads_until(&engine, "the router to hold its token", || {
            router.seen(|s| s.held == 1)
        });
        let (_, heard) = subscribe(&engine, "demo/ls/**", false);
        sim.reads_until(
            &engine,
            "the router to see the subscriber's Interest",
            || router.seen(|s| s.interests >= 1),
        );
        let answered: Arc<Mutex<Vec<String>>> = Arc::default();
        let into = answered.clone();
        let issued = engine.issue_get(
            &wz_capi_port::GetOrder::plain(
                "demo/ls/**",
                &WireKey::literal(),
                wz_capi_port::GetOf::tokens(0),
            ),
            None,
            ReplyCallback::shared(move |view: &ReplyRef<'_>| {
                into.lock().push(view.keyexpr.to_owned());
            }),
        );
        assert_eq!(issued, Ok(1), "one leg: the link's peer");
        sim.reads_until(&engine, "the snapshot's answer", || {
            !answered.lock().is_empty()
        });
        router.send(Command::DeclareToken(7, "demo/ls/new"));
        sim.reads_until(&engine, "the announced token to be heard", || {
            !heard.lock().is_empty()
        });
        assert_eq!(
            *heard.lock(),
            [put("demo/ls/new")],
            "the snapshot's answer is told to no subscriber"
        );
        assert_eq!(
            *answered.lock(),
            ["demo/ls/held"],
            "the announced token answers no snapshot"
        );
    });
}

/// A zenoh-pico peer tells a peer it meets the tokens it holds as declarations of the initial
/// interest, ended by that interest's Final (`vendor/zenoh-pico/src/session/interest.c` @
/// `z_result_t _z_interest_push_declarations_to_peer(_z_session_t *zn, void *peer) {`), and
/// zenoh-pico hands each to every liveliness subscriber whatever its history
/// (`vendor/zenoh-pico/src/session/liveliness.c` @ `_z_liveliness_process_remote_token_declare(`):
/// a pico-dialect session's subscriber with no history hears its token as the history one does,
/// so an observer that waits for both asks its liveliness get while the link is up, and the get
/// asks the peer with an Interest of its own that the peer's token answers. The CONTROL is the
/// history subscriber, which hears its token either way. Turned red by reading the initial
/// interest's id as an answer to a CURRENT Interest (`answers_current_interest` in
/// session-core's `extbound`), which keeps the subscriber with no history deaf to the token
/// until it goes.
#[cfg(feature = "liveliness-get")]
#[test]
fn a_pico_peers_initial_tokens_reach_every_subscriber_before_a_get_asks_it() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        use wz_capi_port::ReplyCallback;
        use wz_session_core::reply_sink::ReplyRef;
        use wz_session_core::wire_dialect::WireDialect;
        use wz_session_core::WhatAmI;

        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open_ip(
            sim.config()
                .with(|config| CoopConfig {
                    whatami: WhatAmI::Peer,
                    ..config
                })
                .spoken_in(WireDialect::Pico),
        );
        let (_, ready) = subscribe(&engine, "demo/liveliness/ready", false);
        let (_, alive) = subscribe(&engine, "demo/liveliness/alive", true);
        sim.reads_until(
            &engine,
            "the router to see both subscribers' Interests",
            || router.seen(|s| s.interests >= 2),
        );
        router.send(Command::InitialTokens(&[
            (1, "demo/liveliness/alive"),
            (2, "demo/liveliness/ready"),
        ]));
        sim.reads_until(
            &engine,
            "CONTROL: the history subscriber to hear its token",
            || *alive.lock() == [put("demo/liveliness/alive")],
        );
        sim.reads_until(
            &engine,
            "the subscriber with no history to hear its token",
            || *ready.lock() == [put("demo/liveliness/ready")],
        );
        let asked_before = router.seen(|s| s.interests);
        let answered: Arc<Mutex<Vec<String>>> = Arc::default();
        let into = answered.clone();
        let issued = engine.issue_get(
            &wz_capi_port::GetOrder::plain(
                "demo/liveliness/alive",
                &WireKey::literal(),
                wz_capi_port::GetOf::tokens(0),
            ),
            None,
            ReplyCallback::shared(move |view: &ReplyRef<'_>| {
                into.lock().push(view.keyexpr.to_owned());
            }),
        );
        assert_eq!(issued, Ok(1), "one leg: the link's peer");
        sim.reads_until(&engine, "the get's answer", || !answered.lock().is_empty());
        assert_eq!(
            router.seen(|s| s.interests),
            asked_before + 1,
            "the get asks the peer with one Interest"
        );
        assert_eq!(*answered.lock(), ["demo/liveliness/alive"]);
    });
}

/// What the checker searches of a subscriber's history (`wz_host_sync::model`), every schedule of
/// the thread that declares the subscriber and of the one that reads the session beside it.
#[cfg(all(feature = "threads", feature = "model"))]
mod searches {
    use super::super::sim::every_schedule;
    use super::*;
    use wz_host_sync::model::scope;
    use wz_host_sync::Parker;

    /// The call of a history a thread stands in, while another reads the session.
    #[derive(Default)]
    struct Within {
        reached: Parker,
        goes_on: Parker,
    }

    /// Declare a subscriber of every token with history on `session`, which writes what it hears
    /// into `heard` and stands in `within` as it hears its token number `told`.
    fn declare_standing(session: &IpEngine, heard: &Heard, within: &Arc<Within>, told: usize) {
        let (into, within) = (heard.clone(), within.clone());
        let sink = LivelinessSink::shared(move |sample: LivelinessSample<'_>| {
            let count = {
                let mut heard = into.lock();
                heard.push((sample.kind, sample.keyexpr.to_owned()));
                heard.len()
            };
            if count == told {
                within.reached.unpark();
                within.goes_on.park();
            }
        });
        session
            .declare_entity_on_wire(
                "demo/*",
                WireKey::literal(),
                None,
                wz_capi_port::ListenerAsk::liveliness_subscriber(true, sink),
            )
            .expect("the engine has liveliness");
    }

    /// How often `heard` tells `key` alive.
    fn times(heard: &Heard, key: &str) -> usize {
        let heard = heard.lock();
        heard.iter().filter(|&told| *told == put(key)).count()
    }

    /// A token its peer declares while a history is handed is told once, as the news it is, though
    /// the history stands before it in the peer's table; the tokens the session knew are told once
    /// too. Turned red by a history that reads a token bound since its subscriber was declared
    /// (`RemoteTokens::next_known_token`).
    #[test]
    fn a_token_declared_within_a_history_is_told_once() {
        every_schedule(|sim| {
            let router = sim.stand_in(CatchAll::None);
            let engine = sim.open_ip(sim.config());
            let (_probe, known) = subscribe(&engine, "demo/*", false);
            router.send(Command::DeclareToken(3, "demo/first"));
            router.send(Command::DeclareToken(9, "demo/last"));
            sim.reads_until(&engine, "the tokens known", || known.lock().len() == 2);
            let (heard, within) = (Heard::default(), Arc::<Within>::default());
            scope(|threads| {
                let declaring = threads.spawn(|| declare_standing(&engine, &heard, &within, 1));
                within.reached.park();
                // Between the token the history told and the one it has yet to, and past both.
                router.send(Command::DeclareToken(5, "demo/between"));
                router.send(Command::DeclareToken(12, "demo/past"));
                sim.reads_until(&engine, "the news", || known.lock().len() == 4);
                within.goes_on.unpark();
                declaring.join();
            });
            for key in ["demo/first", "demo/last", "demo/between", "demo/past"] {
                assert_eq!(times(&heard, key), 1, "{key}: {:?}", *heard.lock());
            }
        });
    }

    /// A token read beside the declaration of a subscriber with history is told to it once, in
    /// every order of the two: as its history where the token was bound before the subscriber
    /// stood, as news where it was bound after. The probe, which stood before both, is the
    /// CONTROL. Turned red by a history that reads a token bound since its subscriber was declared
    /// (`RemoteTokens::next_known_token`), and by news pinned under a later hold than the one that
    /// bound the token (`Session::hand_peer_token`).
    #[test]
    fn a_token_read_beside_a_declaration_with_history_is_told_once() {
        every_schedule(|sim| {
            let router = sim.stand_in(CatchAll::None);
            let engine = sim.open_ip(sim.config());
            let (_probe, known) = subscribe(&engine, "demo/*", false);
            router.send(Command::DeclareToken(3, "demo/new"));
            let (heard, within) = (Heard::default(), Arc::<Within>::default());
            scope(|threads| {
                let declaring =
                    threads.spawn(|| declare_standing(&engine, &heard, &within, usize::MAX));
                sim.reads_until(&engine, "the news", || known.lock().len() == 1);
                declaring.join();
            });
            assert_eq!(times(&heard, "demo/new"), 1, "{:?}", *heard.lock());
        });
    }

    /// The session's own token declared beside a subscriber with history, in a session told of its
    /// own tokens, is told to the subscriber once, in every order of the two declarations: read by
    /// its history where the token stood first, and as news where the subscriber did. The CONTROL is
    /// the probe, which stood before both. Turned red by news of an own token handed to a subscriber
    /// declared since the token was (`Session::hand_own_token`), or by a history that reads an own
    /// token declared since its subscriber (`registry::next_known_token`).
    #[cfg(feature = "liveliness-to-self")]
    #[test]
    fn an_own_token_declared_beside_a_subscriber_with_history_is_told_once() {
        an_own_token_beside_a_history(crate::LivelinessToSelf::EachToken);
    }

    /// [`an_own_token_declared_beside_a_subscriber_with_history_is_told_once`] in a session told of
    /// keys, whose history is read as the subscriber is declared.
    #[cfg(feature = "liveliness-by-key")]
    #[test]
    fn an_own_key_declared_beside_a_subscriber_with_history_is_told_once() {
        an_own_token_beside_a_history(crate::LivelinessToSelf::EachKey);
    }

    #[cfg(feature = "liveliness-to-self")]
    fn an_own_token_beside_a_history(told: crate::LivelinessToSelf) {
        every_schedule(move |sim| {
            let _router = sim.stand_in(CatchAll::None);
            let engine = sim.open_ip(sim.config().with(|config| CoopConfig {
                liveliness_to_self: Some(told),
                ..config
            }));
            let (_probe, known) = subscribe(&engine, "demo/*", false);
            let (heard, within) = (Heard::default(), Arc::<Within>::default());
            scope(|threads| {
                let declaring =
                    threads.spawn(|| declare_standing(&engine, &heard, &within, usize::MAX));
                engine
                    .declare_entity_on_wire(
                        "demo/own",
                        WireKey::literal(),
                        None,
                        wz_capi_port::ListenerAsk::token(()),
                    )
                    .expect("the engine has liveliness");
                declaring.join();
            });
            assert_eq!(times(&known, "demo/own"), 1, "CONTROL: {:?}", *known.lock());
            assert_eq!(times(&heard, "demo/own"), 1, "{:?}", *heard.lock());
        });
    }

    /// A neighbour that takes the place another left while a history is handed is told of once: its
    /// token comes as news to the subscriber, which stands already, and the history, which goes on
    /// from the place it stood at, reads it nowhere. The place is the one the history reads, one it
    /// read, and one it has yet to read; every neighbour that stays is told once, too.
    ///
    /// Turned red by a history that reads a token bound since its subscriber was declared
    /// (`RemoteTokens::next_known_token`), which tells the new token twice, and by one that begins
    /// again at the first place where the face it stood at is gone, which tells the others twice.
    #[cfg(all(feature = "listen", feature = "query", feature = "queryable"))]
    #[test]
    fn a_neighbour_that_takes_a_place_left_within_a_history_is_told_once() {
        use super::super::listen::{host, world_listening};
        use wz_session_core::WhatAmI;
        const HELD: [&str; 3] = ["demo/first", "demo/second", "demo/third"];
        const NEW: &str = "demo/new";
        // How many tokens the history told before a neighbour leaves, and which one does.
        const LEAVES: [(usize, usize); 4] = [(1, 0), (1, 2), (2, 0), (2, 1)];

        for (told, leaver) in LEAVES {
            every_schedule(move |sim| {
                // As many faces as neighbours, so the one that comes takes the place of the one gone.
                let (listener, endpoint) =
                    world_listening(sim, |config| config.max_faces = HELD.len());
                let at: std::net::SocketAddr = endpoint
                    .trim_start_matches("tcp/")
                    .parse()
                    .expect("a tcp endpoint names an address");
                let mut neighbours = Vec::new();
                for (n, key) in (0_u8..).zip(HELD) {
                    let neighbour =
                        sim.tcp_stand_in_dialling(host(3 + n), at, 0xc1 + n, WhatAmI::Client);
                    sim.turns_until("the neighbour's face", || {
                        listener.faces_up() == usize::from(n) + 1
                    });
                    // The neighbour's own side is up a turn later, and declares nothing before.
                    sim.turns_to_rest();
                    neighbour.send(Command::DeclareToken(9, key));
                    sim.turns_to_rest();
                    neighbours.push(neighbour);
                }
                let gone = neighbours.remove(leaver);
                let session: &IpEngine = &listener;
                let (heard, within) = (Heard::default(), Arc::<Within>::default());
                let came = scope(|threads| {
                    let declaring =
                        threads.spawn(|| declare_standing(session, &heard, &within, told));
                    within.reached.park();
                    gone.send(Command::Close);
                    sim.turns_until("the neighbour goes", || {
                        session.faces_up() == HELD.len() - 1
                    });
                    let came = sim.tcp_stand_in_dialling(host(9), at, 0xd1, WhatAmI::Client);
                    sim.turns_until("another comes up", || session.faces_up() == HELD.len());
                    sim.turns_to_rest();
                    came.send(Command::DeclareToken(1, NEW));
                    sim.turns_to_rest();
                    within.goes_on.unpark();
                    declaring.join();
                    came
                });
                sim.turns_to_rest();
                drop(came);

                assert_eq!(
                    times(&heard, NEW),
                    1,
                    "{told} {leaver}: {:?}",
                    *heard.lock()
                );
                for (n, key) in HELD.into_iter().enumerate() {
                    let read = usize::from(n != leaver || n < told);
                    assert_eq!(
                        times(&heard, key),
                        read,
                        "{key}, {told} {leaver}: {:?}",
                        *heard.lock()
                    );
                }
            });
        }
    }
}
