// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A session asks a node it stands north of for nothing: the Interest of a write filter and of a
//! liveliness subscriber, the Final that ends one and a liveliness snapshot go only to the links
//! of the nodes it does not stand north of (`SessionLinkActions::carries_interest`), as
//! upstream's peer asks only the faces whose remote holds it south, and a client sent an Interest
//! gives up (`zenoh/src/net/routing/hat/client/interests.rs` @
//! `unreachable!("south-bound client hat")`). A peer listens, handed to the simulated world, and a
//! client and a router dial it over streams of that world (`Sim::tcp_stand_in_dialling`). The
//! CONTROL of each test is the router, which the peer stands south of and asks each time. Every
//! test runs under each seed of its list. The keys are synthetic.

use std::net::{IpAddr, Ipv4Addr, SocketAddr};

use wz_capi_port::WireKey;
use wz_session_core::WhatAmI;

use super::sim::{each_seed, HandedSession, Sim, StandIn, SESSION_HOST};
use super::{client_config, config_zid};
use crate::CoopConfig;

/// Where the peer takes its links.
const LISTENER_AT: SocketAddr = SocketAddr::new(SESSION_HOST, 7447);

/// The client that dials the peer: its host and its zid.
pub(super) const CLIENT: (IpAddr, u8, WhatAmI) = (
    IpAddr::V4(Ipv4Addr::new(10, 0, 0, 3)),
    0xc1,
    WhatAmI::Client,
);

/// The router that dials the peer: its host and its zid.
pub(super) const ROUTER: (IpAddr, u8, WhatAmI) = (
    IpAddr::V4(Ipv4Addr::new(10, 0, 0, 4)),
    0xb1,
    WhatAmI::Router,
);

/// A peer listening at [`LISTENER_AT`] and a stand-in of each node of `dialling` that dialled
/// it, once the peer holds a face of each and the world rests.
pub(super) fn dialled_by(
    sim: &Sim,
    dialling: &[(IpAddr, u8, WhatAmI)],
) -> (HandedSession, Vec<StandIn>) {
    dialled_by_told(sim, dialling, None)
}

/// [`dialled_by`], the peer telling itself its own tokens as `to_self` states.
fn dialled_by_told(
    sim: &Sim,
    dialling: &[(IpAddr, u8, WhatAmI)],
    to_self: Option<crate::LivelinessToSelf>,
) -> (HandedSession, Vec<StandIn>) {
    let listener = sim.open_handed(
        SESSION_HOST,
        client_config()
            .with(|config| CoopConfig {
                whatami: WhatAmI::Peer,
                liveliness_to_self: to_self,
                ..config
            })
            .asking(|asks| crate::OpenAsks {
                zid: config_zid(0xa1),
                ..asks
            })
            .listen(vec![format!("tcp/{LISTENER_AT}")]),
    );
    let nodes: Vec<StandIn> = dialling
        .iter()
        .map(|&node| dial(sim, &listener, node))
        .collect();
    (listener, nodes)
}

/// A stand-in of the node `(host, zid, whatami)` that dialled `listener`, once the listener holds
/// its face and the world rests.
fn dial(
    sim: &Sim,
    listener: &HandedSession,
    (host, zid, whatami): (IpAddr, u8, WhatAmI),
) -> StandIn {
    let faces = listener.faces_up();
    let node = sim.tcp_stand_in_dialling(host, LISTENER_AT, zid, whatami);
    sim.turns_until("the peer to hold the node's face", || {
        listener.faces_up() == faces + 1
    });
    sim.turns_to_rest();
    node
}

/// A liveliness subscriber with no history is asked of the router, and its end told it, and of
/// the client neither: the client is sent no Interest at all. Turned red by `send_change` sending
/// a liveliness subscriber's Interest (`Delta::Ask`) or the Final of one (`Delta::InterestEnds`)
/// whatever the link's peer (`SessionLinkActions::carries_interest` not read).
#[cfg(feature = "liveliness")]
#[test]
fn a_liveliness_subscriber_asks_no_client_nor_tells_it_the_end() {
    use wz_capi_port::LivelinessSink;
    use wz_session_core::declare::liveliness_sample::LivelinessSample;

    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (listener, nodes) = dialled_by(&sim, &[CLIENT, ROUTER]);
        let (client, router) = (&nodes[0], &nodes[1]);
        let asked = router.seen(|s| s.interests);
        let row = listener
            .declare_entity_on_wire(
                "lab/alive/**",
                WireKey::literal(),
                None,
                wz_capi_port::ListenerAsk::liveliness_subscriber(
                    false,
                    LivelinessSink::shared(|_: LivelinessSample<'_>| {}),
                ),
            )
            .expect("the peer has liveliness")
            .id;
        sim.turns_until("CONTROL: the router to be asked", || {
            router.seen(|s| s.interests) == asked + 1
        });
        let _ = listener.undeclare_entity(row);
        sim.turns_until("CONTROL: the router to be told the Interest's end", || {
            router.seen(|s| s.interests) == asked + 2
        });
        sim.turns_to_rest();
        assert_eq!(
            client.seen(|s| s.interests),
            0,
            "the client is sent no Interest"
        );
    });
}

/// A publisher's write filter asks the router for its subscribers, and tells it the end, and the
/// client neither: the client is sent no Interest at all. Turned red by `send_change` sending a
/// write filter's Interest (`Delta::Interest`, `Delta::Filter` in a build with groups) or the
/// Final of one whatever the link's peer.
#[test]
fn a_write_filter_asks_no_client_nor_tells_it_the_end() {
    use wz_capi_port::FilterPlane;
    use wz_session_core::declare_form::InterestAsk;
    use wz_session_core::locality::Locality;

    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (listener, nodes) = dialled_by(&sim, &[CLIENT, ROUTER]);
        let (client, router) = (&nodes[0], &nodes[1]);
        let asked = router.seen(|s| s.interests);
        let key = "lab/filtered";
        let filter = listener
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
            .expect("a row is free")
            .id;
        sim.turns_until("CONTROL: the router to be asked", || {
            router.seen(|s| s.interests) == asked + 1
        });
        listener.undeclare_write_filter(filter);
        sim.turns_until("CONTROL: the router to be told the Interest's end", || {
            router.seen(|s| s.interests) == asked + 2
        });
        sim.turns_to_rest();
        assert_eq!(
            client.seen(|s| s.interests),
            0,
            "the client is sent no Interest"
        );
    });
}

/// A liveliness snapshot asks the client nothing: asked while the client alone is linked, it is
/// over at once, with no leg and its callback let go; asked once the router is linked too, it is
/// asked of the router alone. Turned red by `SessionLinkActions::send_interest_liveliness_get`
/// sending to a link that does not carry it, or by `GetSend::told` counting such a link's face
/// as a leg issued.
#[cfg(feature = "liveliness-get")]
#[test]
fn a_liveliness_snapshot_asks_no_client() {
    use std::sync::Arc;
    use wz_capi_port::ReplyCallback;
    use wz_session_core::reply_sink::ReplyRef;

    /// Ask a snapshot of the tokens on `lab/alive/**`: the legs it issued, and what its callback
    /// holds, which is let go of once the snapshot is over.
    fn snapshot(listener: &HandedSession) -> (Result<usize, wz_capi_port::Refusal>, Arc<()>) {
        let alive = Arc::new(());
        let held = alive.clone();
        let issued = listener.issue_get(
            &wz_capi_port::GetOrder::plain(
                "lab/alive/**",
                &WireKey::literal(),
                wz_capi_port::GetOf::tokens(0),
            ),
            None,
            ReplyCallback::shared(move |_: &ReplyRef<'_>| {
                let _ = &held;
            }),
        );
        (issued, alive)
    }

    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (listener, nodes) = dialled_by(&sim, &[CLIENT]);
        let client = &nodes[0];
        let (issued, alive) = snapshot(&listener);
        assert_eq!(issued, Ok(0), "no leg: the client is not asked");
        sim.turns_until("the snapshot to be over", || Arc::strong_count(&alive) == 1);
        let router = dial(&sim, &listener, ROUTER);
        let asked = router.seen(|s| s.interests);
        let (issued, _alive) = snapshot(&listener);
        assert_eq!(issued, Ok(1), "CONTROL: one leg, the router's");
        sim.turns_until("CONTROL: the router to be asked", || {
            router.seen(|s| s.interests) == asked + 1
        });
        sim.turns_to_rest();
        assert_eq!(
            client.seen(|s| s.interests),
            0,
            "the client is sent no Interest"
        );
    });
}

/// The tokens a client declared to the peer answer the peer's snapshot from the peer's own tables:
/// the client, which is asked nothing, declared them unasked as every client does, and upstream's
/// peer answers with what its tables hold (`zenoh/src/net/routing/dispatcher/interests.rs` @
/// `hats[region].send_current_tokens(`). Those on the asked key are handed before the get returns,
/// each once, whether the client is alone, where the snapshot is then over, or a router beside it
/// is asked and answers with its own; one the client retracted is handed no more. The CONTROLs are
/// the client's token on another key and the Interests it is sent, none. Turned red by a snapshot
/// that hands the tokens of the faces it asked alone (`answered_by_tables` answering none), by one
/// that asks the client, or by one that reads the tables for a face it asked too.
#[cfg(feature = "liveliness-get")]
#[test]
fn a_liveliness_snapshot_is_answered_with_the_tokens_of_a_client_it_does_not_ask() {
    use super::snapshot::{ask, keys};
    use super::Command;

    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (listener, nodes) = dialled_by(&sim, &[CLIENT]);
        let client = &nodes[0];
        client.send(Command::DeclareToken(1, "lab/alive/a"));
        client.send(Command::DeclareToken(2, "lab/alive/b"));
        client.send(Command::DeclareToken(3, "lab/other"));
        sim.turns_to_rest();
        let (issued, leg) = ask(&listener, "lab/alive/**", 0, None);
        assert_eq!(issued, Ok(0), "no leg: the client is not asked");
        assert_eq!(keys(&leg), ["lab/alive/a", "lab/alive/b"], "in the call");
        assert!(leg.lock().ended, "and over with them");

        let router = dial(&sim, &listener, ROUTER);
        router.send(Command::HoldToken(4, "lab/alive/r"));
        client.send(Command::UndeclareToken(2));
        sim.turns_until("the router to hold its token", || {
            router.seen(|s| s.held == 1)
        });
        sim.turns_to_rest();
        let (issued, leg) = ask(&listener, "lab/alive/**", 0, None);
        assert_eq!(issued, Ok(1), "one leg, the router's");
        assert_eq!(keys(&leg), ["lab/alive/a"], "the client's, in the call");
        assert!(!leg.lock().ended, "the router owes its Final");
        sim.turns_until("the router to end the snapshot", || leg.lock().ended);
        assert_eq!(keys(&leg), ["lab/alive/a", "lab/alive/r"], "each once");
        assert_eq!(
            client.seen(|s| s.interests),
            0,
            "CONTROL: the client is sent no Interest"
        );
    });
}

/// A snapshot addressed to one node (`GetOf::Tokens::target_peer`) is asked on the link to that
/// node alone and handed that node's tokens alone: a client's from the peer's tables, in the call,
/// with the router beside it asked nothing; the router's from its answer, with no client's token
/// handed; none for a node no link reaches, which ends with no leg. The CONTROL is the same
/// snapshot addressed to no node, handed all three. Turned red by a reach that drops the
/// snapshot's node (`Reach::of_snapshot`), or by tables read for a face of another node.
#[cfg(all(feature = "liveliness-get", feature = "get-to-peer"))]
#[test]
fn a_snapshot_addressed_to_one_node_is_handed_that_nodes_tokens_alone() {
    use super::snapshot::{ask, ask_node, keys};
    use super::Command;
    use wz_session_core::session_zid::SessionZid;

    /// A second client that dials the peer.
    const BESIDE: (IpAddr, u8, WhatAmI) = (
        IpAddr::V4(Ipv4Addr::new(10, 0, 0, 5)),
        0xc2,
        WhatAmI::Client,
    );

    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (listener, nodes) = dialled_by(&sim, &[CLIENT, BESIDE, ROUTER]);
        let [client, beside, router] = nodes.as_slice() else {
            unreachable!("three nodes dialled");
        };
        client.send(Command::DeclareToken(1, "lab/alive/a"));
        beside.send(Command::DeclareToken(1, "lab/alive/b"));
        router.send(Command::HoldToken(4, "lab/alive/r"));
        sim.turns_until("the router to hold its token", || {
            router.seen(|s| s.held == 1)
        });
        sim.turns_to_rest();
        let named = |node: u8| ask_node(&listener, "lab/alive/**", SessionZid::from([node; 4]));

        let asked = router.seen(|s| s.interests);
        for (node, token) in [(CLIENT.1, "lab/alive/a"), (BESIDE.1, "lab/alive/b")] {
            let (issued, leg) = named(node);
            assert_eq!(issued, Ok(0), "no leg: a client is not asked");
            assert_eq!(keys(&leg), [token], "that client's, in the call");
            assert!(leg.lock().ended, "and over with it");
        }
        let (issued, leg) = named(0xc9);
        assert_eq!(issued, Ok(0), "no link reaches the node");
        assert!(keys(&leg).is_empty() && leg.lock().ended);
        sim.turns_to_rest();
        assert_eq!(
            router.seen(|s| s.interests),
            asked,
            "the router is asked nothing of another node"
        );

        let (issued, leg) = named(ROUTER.1);
        assert_eq!(issued, Ok(1), "one leg, the router's");
        sim.turns_until("the router to end the snapshot", || leg.lock().ended);
        assert_eq!(keys(&leg), ["lab/alive/r"], "the router's alone");

        let (issued, leg) = ask(&listener, "lab/alive/**", 0, None);
        assert_eq!(issued, Ok(1), "CONTROL: one leg, the router's");
        sim.turns_until("CONTROL: the router to end the snapshot", || {
            leg.lock().ended
        });
        assert_eq!(
            keys(&leg),
            ["lab/alive/a", "lab/alive/b", "lab/alive/r"],
            "CONTROL: every node's"
        );
    });
}

/// A snapshot addressed to the session's own node is handed the session's own tokens and no
/// peer's, and one addressed to another node none of the session's, in a session told of its own
/// (`CoopConfig::liveliness_to_self`); a session that is not told of its own is handed none of
/// them when it names itself. The CONTROL is the snapshot addressed to no node, handed both.
/// Turned red by the own leg taken whatever node is named (`Reach::takes_own`), or not taken for
/// the session's own.
#[cfg(all(
    feature = "liveliness-get",
    feature = "liveliness-to-self",
    feature = "get-to-peer"
))]
#[test]
fn a_snapshot_addressed_to_the_session_itself_is_handed_its_own_tokens_alone() {
    use super::snapshot::{ask, ask_node, keys};
    use super::Command;
    use wz_session_core::session_zid::SessionZid;

    each_seed(|seed| {
        for to_self in [true, false] {
            let sim = Sim::new(seed);
            let told = to_self.then_some(crate::LivelinessToSelf::EachToken);
            let (listener, clients) = dialled_by_told(&sim, &[CLIENT], told);
            clients[0].send(Command::DeclareToken(1, "lab/alive/peer"));
            listener
                .declare_entity_on_wire(
                    "lab/alive/own",
                    WireKey::literal(),
                    None,
                    wz_capi_port::ListenerAsk::token(()),
                )
                .expect("the peer has liveliness");
            sim.turns_to_rest();
            let own: &[&str] = if to_self { &["lab/alive/own"] } else { &[] };
            let itself = config_zid(0xa1).expect("the peer states its zid");
            for (node, expected) in [
                (itself, own),
                (SessionZid::from([CLIENT.1; 4]), &["lab/alive/peer"]),
            ] {
                let (issued, leg) = ask_node(&listener, "lab/alive/**", node);
                assert_eq!(
                    issued,
                    Ok(usize::from(to_self && node == itself)),
                    "to_self {to_self}"
                );
                assert_eq!(keys(&leg), expected, "to_self {to_self}");
                assert!(leg.lock().ended, "to_self {to_self}: over");
            }
            let (_, leg) = ask(&listener, "lab/alive/**", 0, None);
            let every = [own, &["lab/alive/peer"]].concat();
            assert_eq!(keys(&leg), every, "CONTROL: to_self {to_self}");
        }
    });
}

/// A session told its own tokens (`CoopConfig::liveliness_to_self`) hands a snapshot each key its
/// tables hold once, whichever of its clients and itself hold a token on it, as upstream's peer
/// answers from the set of the keys its tables hold
/// (`zenoh/src/net/routing/dispatcher/interests.rs` @ `.collect::<HashSet<_>>();`). The CONTROL is
/// a session told none of its own, which is handed each client's. Turned red by a walk that hands
/// every token (`registry::read_before` answering `false`), or one that passes over a key's
/// first.
#[cfg(all(feature = "liveliness-get", feature = "liveliness-to-self"))]
#[test]
fn a_session_told_its_own_tokens_hands_a_snapshot_each_key_its_tables_hold_once() {
    use super::snapshot::{ask, keys};
    use super::Command;

    /// A second client that dials the peer.
    const BESIDE: (IpAddr, u8, WhatAmI) = (
        IpAddr::V4(Ipv4Addr::new(10, 0, 0, 5)),
        0xc2,
        WhatAmI::Client,
    );

    each_seed(|seed| {
        for (to_self, expected) in [
            (true, vec!["lab/alive/both", "lab/alive/own"]),
            (false, vec!["lab/alive/both", "lab/alive/both"]),
        ] {
            let sim = Sim::new(seed);
            let told = to_self.then_some(crate::LivelinessToSelf::EachToken);
            let (listener, clients) = dialled_by_told(&sim, &[CLIENT, BESIDE], told);
            for client in &clients {
                client.send(Command::DeclareToken(1, "lab/alive/both"));
            }
            for key in ["lab/alive/both", "lab/alive/own"] {
                listener
                    .declare_entity_on_wire(
                        key,
                        WireKey::literal(),
                        None,
                        wz_capi_port::ListenerAsk::token(()),
                    )
                    .expect("the peer has liveliness");
            }
            sim.turns_to_rest();
            let (issued, leg) = ask(&listener, "lab/alive/**", 0, None);
            assert_eq!(issued, Ok(usize::from(to_self)), "to_self {to_self}");
            assert_eq!(keys(&leg), expected, "to_self {to_self}");
            assert!(leg.lock().ended, "to_self {to_self}: over");
        }
    });
}

/// A session closed from the callback of the first token its tables answer a snapshot with, no
/// link asked, answers the snapshot as closed, as it answers a query, hands no token after the one
/// that closed it and lets the callback go. The CONTROL is the same snapshot with no close, which
/// is handed both tokens and asked nobody. Turned red by an issue that answers with the legs it
/// issued without holding the session again (the round after `Session::hand_known_tokens`), or by
/// a walk that hands on past the close.
#[cfg(feature = "liveliness-get")]
#[test]
fn a_snapshot_whose_token_closes_the_session_is_answered_closed() {
    use std::sync::{Arc, Mutex};

    use wz_capi_port::{Refusal, ReplyCallback, SessionDrive};
    use wz_session_core::reply_sink::ReplyRef;

    use super::Command;
    use crate::EngineHold;

    each_seed(|seed| {
        for (closes, answer, handed) in [(false, Ok(0), 2), (true, Err(Refusal::Closed), 1)] {
            let sim = Sim::new(seed);
            let (listener, clients) = dialled_by(&sim, &[CLIENT]);
            clients[0].send(Command::DeclareToken(1, "lab/alive/a"));
            clients[0].send(Command::DeclareToken(2, "lab/alive/b"));
            sim.turns_to_rest();
            let keys = Arc::new(Mutex::new(Vec::<String>::new()));
            let session = EngineHold::downgrade(listener.holder());
            let into = keys.clone();
            let issued = listener.issue_get(
                &wz_capi_port::GetOrder::plain(
                    "lab/alive/**",
                    &WireKey::literal(),
                    wz_capi_port::GetOf::tokens(0),
                ),
                None,
                ReplyCallback::shared(move |reply: &ReplyRef<'_>| {
                    into.lock().unwrap().push(reply.keyexpr.to_owned());
                    if let Some(engine) = session.upgrade().filter(|_| closes) {
                        SessionDrive::close(&*engine);
                    }
                }),
            );
            assert_eq!(issued, answer, "closes {closes}");
            assert_eq!(keys.lock().unwrap().len(), handed, "closes {closes}");
            assert_eq!(
                Arc::strong_count(&keys),
                1,
                "closes {closes}: the callback let go of with the call"
            );
        }
    });
}

/// A snapshot the session's own tokens answer too, and the loss of a link, read the rows on each
/// token's key and no other: a peer numbers each token's key and declares the token by that number, as
/// zenoh-pico does (`vendor/zenoh-pico/src/net/liveliness.c` @
/// `_Z_RETURN_IF_ERR(_z_declared_keyexpr_declare(zn, &ke, keyexpr));`), so its key has a holder that
/// is no token, and another node says the same tokens beside it, under the same ids. So the rows read
/// do not grow with the square of the tokens. Turned red by a key taken for shared because a number
/// names it (`KeyRef::said_by_one`), or by a walk of the rows for a token (`still_said`,
/// `registry::read_before`).
#[cfg(all(
    feature = "std",
    feature = "push",
    feature = "declare",
    feature = "query",
    feature = "queryable",
    feature = "shared-key-ids",
    feature = "liveliness-get",
    feature = "liveliness-to-self"
))]
#[test]
fn the_tokens_a_peer_numbers_are_not_read_again_for_each_of_them() {
    numbered::reads_the_rows_on_each_key_alone(0);
}

#[cfg(all(
    feature = "std",
    feature = "push",
    feature = "declare",
    feature = "query",
    feature = "queryable",
    feature = "shared-key-ids",
    feature = "liveliness-get",
    feature = "liveliness-to-self"
))]
mod numbered {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    use wz_capi_port::LivelinessSink;
    use wz_session_core::declare::liveliness_sample::{LivelinessSample, LivelinessSampleKind};
    use wz_session_core::network_message::NetworkMessage;
    use wz_session_core_test_support as fx;

    use super::super::snapshot::{ask, keys};
    use super::super::{CatchAll, Command};
    use super::*;
    use crate::engine::{KEYS_SOUGHT, TOKEN_ROWS_READ};

    const TOKENS: u16 = 200;
    /// A second client that dials the peer.
    const BESIDE: (IpAddr, u8, WhatAmI) = (
        IpAddr::V4(Ipv4Addr::new(10, 0, 0, 5)),
        0xc2,
        WhatAmI::Client,
    );

    /// Two nodes declare a token on each of the same [`TOKENS`] keys, the second numbering its own
    /// `apart` past the first's, a snapshot reads them all, and then one link after the other is
    /// lost: each key's end is told once, at the second. The snapshot reads the two rows on a key for
    /// each of its two tokens, and the session's own once, by its row, and the first loss the row left
    /// on each key.
    pub(super) fn reads_the_rows_on_each_key_alone(apart: u16) {
        let sim = Sim::new(0x5eed_70c3);
        let told = Some(crate::LivelinessToSelf::EachToken);
        let (listener, clients) = dialled_by_told(&sim, &[CLIENT, BESIDE], told);
        let gone = Arc::new(AtomicUsize::new(0));
        let count = gone.clone();
        listener
            .declare_entity_on_wire(
                "lab/alive/**",
                WireKey::literal(),
                None,
                wz_capi_port::ListenerAsk::liveliness_subscriber(
                    false,
                    LivelinessSink::shared(move |sample: LivelinessSample<'_>| {
                        if sample.kind == LivelinessSampleKind::Delete {
                            count.fetch_add(1, Ordering::Relaxed);
                        }
                    }),
                ),
            )
            .expect("the peer has liveliness");
        listener
            .declare_entity_on_wire(
                "lab/alive/own",
                WireKey::literal(),
                None,
                wz_capi_port::ListenerAsk::token(()),
            )
            .expect("the peer has liveliness");
        for (client, apart) in clients.iter().zip([0, apart]) {
            let say = |declare| {
                let declare = NetworkMessage::Declare(Box::new(fx::stamped(declare)));
                client.send(Command::Say(Box::new(declare)));
            };
            for id in 1..=TOKENS {
                let key = format!("lab/alive/{id}");
                say(fx::declare(fx::decl_kexpr(id.into(), &key)));
                say(fx::declare(fx::decl_token((id + apart).into(), id, None)));
            }
            sim.turns_to_rest();
        }

        let tokens = usize::from(TOKENS);
        let before = TOKEN_ROWS_READ.get();
        let (_, leg) = ask(&listener, "lab/alive/**", 0, None);
        assert_eq!(keys(&leg).len(), tokens + 1, "each key once");
        let own = 1;
        assert_eq!(
            TOKEN_ROWS_READ.get() - before,
            4 * tokens + own,
            "apart {apart}"
        );

        let before = TOKEN_ROWS_READ.get();
        for (client, retracted) in clients.iter().zip([0, tokens]) {
            client.send(Command::Close);
            sim.turns_to_rest();
            assert_eq!(gone.load(Ordering::Relaxed), retracted);
        }
        assert_eq!(TOKEN_ROWS_READ.get() - before, tokens, "apart {apart}");
    }

    /// A snapshot of a session that holds `own` tokens, which a router answers with as many, half of
    /// them on the session's own keys: each key is handed once. `told`: the router told its tokens
    /// before, so the session holds a row of each. How many rows of tokens the snapshot read, and how
    /// many keys it looked for by their text.
    fn reads_beside_own_tokens(own: usize, told: bool) -> (usize, usize) {
        let sim = Sim::new(0x5eed_70c4);
        let router = sim.stand_in(CatchAll::None);
        let engine = sim.open_ip(sim.config().with(|config| CoopConfig {
            liveliness_to_self: Some(crate::LivelinessToSelf::EachToken),
            ..config
        }));
        let both = own / 2;
        let held = |id: usize| -> &'static str { format!("lab/alive/{id}").leak() };
        for id in 0..own {
            engine
                .declare_entity_on_wire(
                    held(id),
                    WireKey::literal(),
                    None,
                    wz_capi_port::ListenerAsk::token(()),
                )
                .expect("the engine has liveliness");
        }
        for id in own - both..2 * own - both {
            let token = u64::try_from(id).expect("a small id");
            router.send(Command::HoldToken(token, held(id)));
        }
        let came = Arc::new(AtomicUsize::new(0));
        if told {
            let count = came.clone();
            engine
                .declare_entity_on_wire(
                    "lab/alive/**",
                    WireKey::literal(),
                    None,
                    wz_capi_port::ListenerAsk::liveliness_subscriber(
                        false,
                        LivelinessSink::shared(move |_: LivelinessSample<'_>| {
                            count.fetch_add(1, Ordering::Relaxed);
                        }),
                    ),
                )
                .expect("the engine has liveliness");
            for id in own - both..2 * own - both {
                let token = fx::decl_token(id.try_into().expect("a small id"), 0, Some(held(id)));
                let declare = NetworkMessage::Declare(Box::new(fx::stamped(fx::declare(token))));
                router.send(Command::Say(Box::new(declare)));
            }
            sim.reads_until(&engine, "the session to hold the router's tokens", || {
                came.load(Ordering::Relaxed) == own
            });
        }
        sim.reads_until(&engine, "the router to hold its tokens", || {
            router.seen(|seen| seen.held == own)
        });

        let before = (TOKEN_ROWS_READ.get(), KEYS_SOUGHT.get());
        let (_, leg) = ask(&engine, "lab/alive/**", 0, None);
        sim.reads_until(&engine, "the snapshot to end", || leg.lock().ended);
        assert_eq!(keys(&leg).len(), 2 * own - both, "each key once");
        (
            TOKEN_ROWS_READ.get() - before.0,
            KEYS_SOUGHT.get() - before.1,
        )
    }

    /// Each answer of a peer to a snapshot reads the rows on its key alone, however many tokens the
    /// session holds itself: one of them on the key says that the session answered it. Turned red by a
    /// look through the session's own tokens for each answer (`registry::own_token_stood`).
    #[test]
    fn an_answer_reads_the_sessions_own_tokens_on_its_key_alone() {
        let own = wz_session_core::caps::MAX_LOCAL_TOKENS.min(TOKENS.into());
        assert_eq!(
            reads_beside_own_tokens(own, false),
            (own + own / 2, own),
            "the session's own by its row, and an answer the rows on its key, which none of its own names"
        );
    }

    /// A snapshot answered by tokens the session was told of before looks for no key by its text, a
    /// search of every key it keeps: each token's row names the others on its key, so what it costs
    /// grows as the tokens do. Turned red by a token of the session's own, or an answer, whose key is
    /// looked for among the rest (`registry::read_before`, `registry::own_token_stood`).
    #[test]
    fn a_snapshot_of_known_tokens_looks_for_no_key() {
        for own in [25, 50, 100] {
            if own > wz_session_core::caps::MAX_LOCAL_TOKENS {
                continue;
            }
            assert_eq!(
                reads_beside_own_tokens(own, true),
                (own + 4 * (own / 2), 0),
                "{own}: the session's own by its row, and on each key two nodes say the two rows, for each"
            );
        }
    }

    /// The same where another node says the same keys under ids of its own: as a node that declared
    /// them in another order does.
    #[test]
    fn two_nodes_that_number_the_same_keys_apart_are_read_by_the_rows_on_each() {
        reads_the_rows_on_each_key_alone(TOKENS);
    }
}
