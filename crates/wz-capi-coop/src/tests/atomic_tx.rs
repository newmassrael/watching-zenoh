// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A publish that states the all-or-none form (policy `multi-route-atomic-tx`), on a build that
//! carries it out (`atomic-tx`): sent under its face's promise on a session whose policy admits
//! it, refused by name with nothing sent on one whose policy is off. The order of the asking, the
//! sending and the giving back is `engine::atomic`'s, tested there without a link.
//!
//! The router is the world's stand-in (`tests::sim`), under each seed of its list.

use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use wz_capi_port::{FanoutError, StatementNotHonoured, SubscriberSink, WireKey};
use wz_runtime_coop::ClockSource;
use wz_session_core::locality::Locality;
use wz_session_core::publish_options::PublishOptions;
use wz_session_core::qos::CongestionControl;
use wz_session_core::sink::SampleRef;
use wz_session_core::WhatAmI;

use super::sim::{
    beside_the_next_withheld_room, each_seed, HandedSession, SetClock, Sim, SESSION_HOST,
};
use super::{client_config, config_zid, longer_than_a_ring, CatchAll, SHORT_BATCH};
use crate::{CoopConfig, CoopLinks, Session};

#[cfg(all(
    feature = "group",
    any(feature = "multicast-beside-unicast", feature = "multicast-send-hold")
))]
mod on_a_group;

/// The policies of a build's defaults, with `multi-route-atomic-tx` on.
fn atomic_policy() -> wz_session_core::policy::SessionPolicy {
    let mut policy = wz_session_core::policy::SessionPolicy::defaults();
    policy
        .select_multi_route_atomic_tx(wz_session_core::policy::MultiRouteAtomicTx::On)
        .expect("the test build's domain holds every value");
    policy
}

/// On a session whose policy admits the form, an all-or-none publish reaches the router's face;
/// the same publish on a session whose policy is off is refused by name and reaches no face, and
/// the plain publish after it is the one the second router sees. Turned red by an engine that
/// still refuses the form, by a publish of the form sent to no face though its one face had room,
/// or by a refusal that reads the build and not the session's policy.
#[test]
fn an_all_or_none_publish_reaches_the_face_of_a_session_that_admits_it() {
    let atomic = PublishOptions::put()
        .with_locality(Locality::Remote)
        .with_atomic_tx();
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::Held);
        let engine = sim.open_under(sim.config(), atomic_policy());
        assert_eq!(
            engine.publish_on_wire_all("demo/atomic/a", &WireKey::literal(), b"all", &atomic),
            Ok(0),
            "the session admits the form"
        );
        sim.turns_until("the router to receive the publish", || {
            router.seen(|s| s.samples.iter().any(|(_, v)| v == b"all"))
        });
    });
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let refusing = sim.stand_in(CatchAll::Held);
        let off = sim.open(sim.config());
        assert_eq!(
            off.publish_on_wire_all("demo/atomic/b", &WireKey::literal(), b"refused", &atomic),
            Err(FanoutError::NotHonoured(StatementNotHonoured::AtomicTx))
        );
        off.publish_on_wire_all(
            "demo/atomic/b",
            &WireKey::literal(),
            b"plain",
            &PublishOptions::put().with_locality(Locality::Remote),
        )
        .expect("a publish that states nothing is sent");
        sim.turns_until("the second router to receive the plain put", || {
            refusing.seen(|s| s.samples.iter().any(|(_, v)| v == b"plain"))
        });
        assert_eq!(
            refusing.seen(|s| s.samples.iter().map(|(_, v)| v.clone()).collect::<Vec<_>>()),
            vec![b"plain".to_vec()],
            "the refused publish went out on no link"
        );
    });
}

/// More puts than a link's ring holds records (`RING_RECORDS`), so the ring of a link whose
/// stream takes nothing is full after them.
const FILLS: usize = 2 * wz_session_core::tx_ring::RING_RECORDS;

/// How long a blocking put of the listener's waits for room in all, in microseconds.
const WAIT_US: u64 = 200_000;

/// A listener on the session's host whose policy admits the all-or-none form, writing each
/// message as it is sent (no batching), so a link whose stream takes nothing fills its ring with
/// one frame a put, and kept past a send that finds no room: handed to the world, with the
/// address its port is bound to.
fn writing_each_put(sim: &Sim) -> (HandedSession, SocketAddr) {
    let (session, endpoints) = writing_each_put_on(sim, vec![format!("tcp/{SESSION_HOST}:0")]);
    let at = endpoints[0]
        .trim_start_matches("tcp/")
        .parse()
        .expect("a tcp endpoint names an address");
    (session, at)
}

/// [`writing_each_put`] on `endpoints`, with the endpoints its ports are bound to.
fn writing_each_put_on(sim: &Sim, endpoints: Vec<String>) -> (HandedSession, Vec<String>) {
    writing_each_put_under(sim, endpoints, atomic_policy())
}

/// [`writing_each_put_on`] under `policy`.
fn writing_each_put_under(
    sim: &Sim,
    endpoints: Vec<String>,
    policy: wz_session_core::policy::SessionPolicy,
) -> (HandedSession, Vec<String>) {
    let mut config = client_config()
        .with(|config| CoopConfig {
            whatami: WhatAmI::Peer,
            ..config
        })
        .asking(|asks| crate::OpenAsks {
            zid: config_zid(0xa1),
            ..asks
        })
        .listen(endpoints);
    config.batch_size = u16::try_from(SHORT_BATCH).expect("a batch a wire length holds");
    config.tx_queue.wait_before_close_us = WAIT_US;
    config.tx_queue.batching = false;
    config.tx_queue.no_progress_us = None;
    config.tx_queue.expiry_keeps_session = true;
    let engine = sim
        .open_ip_keyed(SESSION_HOST, config, policy, crate::OpenKeyIds::none())
        .expect("the session opens");
    let bound = crate::tests::listened(&engine);
    (sim.hand(engine), bound)
}

/// A subscriber on `key` of `session`, and how many samples it has heard.
fn counting<L: CoopLinks + 'static>(session: &Session<L, SetClock>, key: &str) -> Arc<AtomicUsize> {
    let heard = Arc::new(AtomicUsize::new(0));
    let count = heard.clone();
    session
        .declare_entity_on_wire(
            key,
            WireKey::literal(),
            None,
            wz_capi_port::ListenerAsk::subscriber(
                Locality::Any,
                SubscriberSink::shared(move |_sample: &SampleRef<'_>| {
                    count.fetch_add(1, Ordering::SeqCst);
                }),
            ),
        )
        .expect("the session declares the subscriber");
    heard
}

/// A subscriber on `key` of `session`, and how many samples of the bytes `payload` it has heard.
fn hearing<L: CoopLinks + 'static>(
    session: &Session<L, SetClock>,
    key: &str,
    payload: &[u8],
) -> Arc<AtomicUsize> {
    let heard = Arc::new(AtomicUsize::new(0));
    let (count, payload) = (heard.clone(), payload.to_vec());
    session
        .declare_entity_on_wire(
            key,
            WireKey::literal(),
            None,
            wz_capi_port::ListenerAsk::subscriber(
                Locality::Any,
                SubscriberSink::shared(move |sample: &SampleRef<'_>| {
                    if sample.payload == payload {
                        count.fetch_add(1, Ordering::SeqCst);
                    }
                }),
            ),
        )
        .expect("the session declares the subscriber");
    heard
}

/// A client on the host `10.0.0.host` that dialled `endpoint` of `listener`'s, whose `faces`th
/// face it is, up.
fn client_on<L: CoopLinks + 'static>(
    sim: &Sim,
    listener: &Session<L, SetClock>,
    endpoint: &str,
    host: u8,
    faces: usize,
) -> HandedSession {
    let client = sim.hand(
        sim.open_ip_on(
            IpAddr::V4(Ipv4Addr::new(10, 0, 0, host)),
            client_config()
                .asking(|asks| crate::OpenAsks {
                    zid: config_zid(0xc0 + host),
                    ..asks
                })
                .dial(vec![endpoint.to_owned()]),
        ),
    );
    sim.turns_until("the listener to hold the client's face", || {
        listener.faces_up() == faces
    });
    client
}

/// The two clients that dialled `listener` at `at`, on the hosts `10.0.0.3` and `10.0.0.4`, its
/// faces to them up.
fn two_clients(sim: &Sim, listener: &HandedSession, at: SocketAddr) -> Vec<HandedSession> {
    (0..2u8)
        .map(|n| {
            client_on(
                sim,
                listener,
                &format!("tcp/{at}"),
                3 + n,
                usize::from(n) + 1,
            )
        })
        .collect()
}

/// How many samples each subscriber of `counts` has heard.
fn heard_by(counts: &[Arc<AtomicUsize>]) -> Vec<usize> {
    counts.iter().map(|n| n.load(Ordering::SeqCst)).collect()
}

/// Run `act` inside the first wait for room withheld that begins once `clock` reads `at_us`: what
/// a test does to a send that waited that long.
fn beside_a_wait_past(clock: impl ClockSource + 'static, at_us: u64, act: impl FnOnce() + 'static) {
    beside_the_next_withheld_room(move || {
        if clock.now_us() < at_us {
            beside_a_wait_past(clock, at_us, act);
        } else {
            act();
        }
    });
}

/// The options of an all-or-none put, blocking where it is sent.
fn all_or_none() -> PublishOptions<'static> {
    PublishOptions::put()
        .with_locality(Locality::Remote)
        .with_congestion_control(CongestionControl::Block)
        .with_atomic_tx()
}

/// An all-or-none put of `listener`'s of `payload` on `key`, blocking where it is sent, and its
/// answer.
fn put_all_or_none<L: CoopLinks + 'static>(
    listener: &Session<L, SetClock>,
    key: &str,
    payload: &[u8],
) -> Result<usize, FanoutError> {
    listener.publish_on_wire_all(key, &WireKey::literal(), payload, &all_or_none())
}

/// An all-or-none put to two faces, one of whose links holds as many frames as its ring takes and
/// whose stream takes no more, is sent to neither face, and its caller is answered as a put
/// dropped (`Ok(0)`): a face's promise of room is the room its ring has, so the full face
/// promises none and the publish gives every promise back. The put is longer than a batch, so it
/// leaves in a chain of two frames, the first a whole batch, which the full ring has no room for
/// and the ring with room holds.
/// Once the full link's stream takes what it holds, the next all-or-none put reaches both faces,
/// which is the CONTROL that both links still carry the form. The put is lost once, on the full link
/// (`Session::count_short_of_whole`). Turned red by a link that promises
/// room its ring does not hold (`BoxedLinkDriver::try_reserve_rooms_for` left at the trivial
/// promise of a driver with no queue), under which the face with room hears the put, the full
/// face does not, and the caller is told of the full face's failed send.
#[test]
fn an_all_or_none_put_to_a_face_whose_link_is_full_reaches_no_face() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (listener, at) = writing_each_put(&sim);
        let clients = two_clients(&sim, &listener, at);
        let ready: Vec<Arc<AtomicUsize>> = clients
            .iter()
            .map(|client| counting(client, "lab/ready"))
            .collect();
        let heard: Vec<Arc<AtomicUsize>> = clients
            .iter()
            .map(|client| counting(client, "lab/all/x"))
            .collect();
        let ended: Vec<Arc<AtomicUsize>> = clients
            .iter()
            .map(|client| counting(client, "lab/all/end"))
            .collect();
        let _filled = counting(&clients[1], "lab/fill/**");
        // The listener learns of each client's subscribers over its link: it puts until both hear.
        sim.turns_until("both clients to hear the listener", || {
            let _ = put_all_or_none(&listener, "lab/ready", b"ready");
            ready.iter().all(|n| n.load(Ordering::SeqCst) > 0)
        });
        sim.turns_to_rest();
        let full = sim
            .dialled_from(IpAddr::V4(Ipv4Addr::new(10, 0, 0, 4)), at)
            .expect("the second client dialled the listener");
        sim.withhold_room(full);
        // Blocking puts, each one frame, until one finds the full link's ring with no room and
        // waits its bound out: the ring is full then. The listener sends each to both faces, and
        // the first face's link takes it, so that put is told as taken in part
        // (`SendWait::answer`).
        let clock = sim.clock();
        let filled = (0..FILLS).find_map(|n| {
            let began_us = clock.now_us();
            let sent = listener.publish_on_wire_all(
                &format!("lab/fill/{n}"),
                &WireKey::literal(),
                b"fill",
                &PublishOptions::put()
                    .with_locality(Locality::Remote)
                    .with_congestion_control(CongestionControl::Block),
            );
            (clock.now_us() - began_us >= WAIT_US).then_some(sent)
        });
        assert_eq!(
            filled,
            Some(Err(FanoutError::TookInPart)),
            "CONTROL: a put waited its bound for the full link's ring, told as taken in part where \
             the other face's link took it"
        );
        #[cfg(feature = "link-facts")]
        let lost =
            || wz_capi_port::SessionApi::session_link_counts(&*listener).messages_lost_this_life;
        #[cfg(feature = "link-facts")]
        let before = lost();
        let answer = put_all_or_none(
            &listener,
            "lab/all/x",
            &[b'x'; SHORT_BATCH + SHORT_BATCH / 2],
        );
        #[cfg(feature = "link-facts")]
        assert_eq!(lost() - before, 1, "lost on the full link alone");
        sim.give_room(full);
        sim.turns_until(
            "both clients to hear the put after the full link took its fill",
            || {
                let _ = put_all_or_none(&listener, "lab/all/end", b"end");
                ended.iter().all(|n| n.load(Ordering::SeqCst) > 0)
            },
        );
        sim.turns_to_rest();
        let heard: Vec<usize> = heard.iter().map(|n| n.load(Ordering::SeqCst)).collect();
        assert_eq!(
            (answer, heard),
            (Ok(0), vec![0, 0]),
            "the put to the full face reached no face, and was answered as dropped"
        );
    });
}

/// The key two peers of a session that tells its keys by link declare a subscriber around or on.
#[cfg(not(wz_told_at_once))]
const TOLD_KEY: &str = "lab/all/x";

/// A session of `at-first-match` whose writes go to the links whose peer declared their key alone,
/// with two peers, the ring of the second's link full: the session, the peers and where the second
/// is bound, with what `before` made of the session while both links had room.
#[cfg(not(wz_told_at_once))]
fn with_a_full_second_link<T>(
    sim: &Sim,
    before: impl FnOnce(&HandedSession) -> T,
) -> (HandedSession, [super::sim::StandIn; 2], SocketAddr, T) {
    use wz_session_core::policy::{DeclaredKeyAnnounce, WriteFilterScope};
    let mut policy = atomic_policy();
    policy
        .select_declared_key_announce(DeclaredKeyAnnounce::AtFirstMatch)
        .expect("the test build's domain holds every value");
    policy
        .select_write_filter_scope(WriteFilterScope::Link)
        .expect("the test build's domain holds every value");
    let (listener, endpoints) =
        writing_each_put_under(sim, vec![format!("tcp/{SESSION_HOST}:0")], policy);
    let at: SocketAddr = endpoints[0]
        .trim_start_matches("tcp/")
        .parse()
        .expect("a tcp endpoint names an address");
    let host = |last| IpAddr::V4(Ipv4Addr::new(10, 0, 0, last));
    let peers = [(3u8, 1usize), (4, 2)].map(|(last, faces)| {
        let zid = 0xc0 | last;
        let peer =
            sim.tcp_stand_in_dialling_with(host(last), at, zid, WhatAmI::Peer, CatchAll::None);
        sim.turns_until("the listener to hold the peer's face", || {
            listener.faces_up() == faces
        });
        peer
    });
    let made = before(&listener);
    sim.turns_to_rest();
    let full = sim
        .dialled_from(host(4), at)
        .expect("the second peer dialled the listener");
    sim.withhold_room(full);
    let clock = sim.clock();
    let waited = (0..FILLS).any(|n| {
        let began_us = clock.now_us();
        let _ = listener.publish_on_wire_all(
            &format!("lab/fill/{n}"),
            &WireKey::literal(),
            b"fill",
            &PublishOptions::put()
                .with_locality(Locality::Remote)
                .with_congestion_control(CongestionControl::Block),
        );
        clock.now_us() - began_us >= WAIT_US
    });
    assert!(waited, "CONTROL: the second peer's ring is full");
    (listener, peers, full, made)
}

/// The key expressions each of `peers` was told, by their ids.
#[cfg(not(wz_told_at_once))]
fn keys_told(peers: &[super::sim::StandIn; 2]) -> [Vec<u64>; 2] {
    peers
        .each_ref()
        .map(|peer| peer.seen(|s| s.keyexprs.clone()))
}

/// Under `at-first-match` with each write sent to the links whose peer declared its key alone, an
/// all-or-none put on a key that one of its two links could not be told yet, its ring full, reaches
/// neither peer, though the other was told the key; once the link has room its peer is told the key
/// and the next put reaches both, each naming it by its id. The key's declaration is no part of the
/// put's promise, so it goes to the link with room alone. Turned red by a put that counts the link
/// told the key as promised (`Session::leg_of` read before the promise), by one that names the key by
/// its id to the link that was not told it (`Replays::names_to`), or by a full link whose telling is
/// not owed it.
#[cfg(not(wz_told_at_once))]
#[test]
fn an_all_or_none_put_on_a_key_a_full_link_was_not_told_reaches_no_face() {
    use super::Command;
    use wz_capi_port::SessionApi;
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (listener, peers, full, hold) = with_a_full_second_link(&sim, |listener| {
            listener
                .acquire_keyexpr(TOLD_KEY)
                .expect("a session with ids left declares")
        });
        let id = crate::tests::held_mapping(&hold);
        let wire = WireKey::aliased(id, None).at_row(hold.row());
        let told = || keys_told(&peers);
        // The puts on the key each peer was sent, by the id each named it by.
        let put_on = || {
            peers.each_ref().map(|peer| {
                peer.seen(|s| {
                    assert_eq!(
                        s.undeclared_pushes,
                        [] as [wz_session_core::wire_id::ExprId; 0],
                        "a put the peer cannot resolve"
                    );
                    let of_key = |(named, rest): &&(_, Option<String>)| {
                        *named == id || rest.as_deref() == Some(TOLD_KEY)
                    };
                    let ids = s.push_keys.iter().filter(of_key).map(|(named, _)| *named);
                    ids.collect::<Vec<_>>()
                })
            })
        };
        for peer in &peers {
            peer.send(Command::DeclareSubscriber(1, "lab/all/**"));
        }
        let key = vec![u64::from(id)];
        sim.turns_until("the first peer to be told the key", || told()[0] == key);
        let put = || listener.publish_on_wire_all(TOLD_KEY, &wire, b"x", &all_or_none());
        assert_eq!(put(), Ok(0), "answered as dropped");
        for _ in 0..FILLS {
            sim.turn();
        }
        assert_eq!(told(), [key.clone(), vec![]], "the full link holds no key");
        assert_eq!(put_on(), [vec![], vec![]], "the put reached neither");
        sim.give_room(full);
        sim.turns_until("the second peer to be told the key", || told()[1] == key);
        assert_eq!(put_on(), [vec![], vec![]], "nor later");
        assert_eq!(put(), Ok(0));
        sim.turns_until("both peers to be sent the put", || {
            put_on() == [vec![id], vec![id]]
        });
        sim.turns_to_rest();
        assert_eq!(told(), [key.clone(), key], "each told once");
    });
}

/// A publisher's puts sent while one of the links they go to was not told its key yet, its ring
/// full, name the key whole and are kept for no put after them; once that link was told, the puts
/// after are kept and name the key by its id on both. Turned red by a key sent whole read as one the
/// links name apart (`Session::keep_plan`), after which no put of the publisher is kept again.
#[cfg(all(not(wz_told_at_once), wz_prepared_puts, feature = "std"))]
#[test]
fn a_publishers_puts_are_kept_once_the_full_link_was_told_its_key() {
    use super::key_told_by_link::publishes;
    use super::{Command, DoorPut};
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (listener, peers, full, filter) =
            with_a_full_second_link(&sim, |listener| publishes(listener, TOLD_KEY));
        for peer in &peers {
            peer.send(Command::DeclareSubscriber(1, TOLD_KEY));
        }
        sim.turns_until("the first peer to be told the key", || {
            keys_told(&peers)[0].len() == 1
        });
        let first = |peer: &super::sim::StandIn| {
            peer.seen(|s| {
                s.push_keys
                    .iter()
                    .rfind(|(_, rest)| rest.is_some())
                    .cloned()
            })
        };
        let _ = listener.put_bare(filter, b"v");
        sim.turns_until("the first peer to be sent the put whole", || {
            first(&peers[0]).is_some_and(|(_, rest)| rest.as_deref() == Some(TOLD_KEY))
        });
        assert!(!listener.prepared_stands(filter), "a key sent whole");
        assert_eq!(
            keys_told(&peers)[1],
            [] as [u64; 0],
            "CONTROL: the full link"
        );
        sim.give_room(full);
        sim.turns_until("the second peer to be told the key", || {
            keys_told(&peers)[1].len() == 1
        });
        for _ in 0..2 {
            let _ = listener.put_bare(filter, b"v");
        }
        assert!(listener.prepared_stands(filter), "kept once each was told");
        sim.turns_to_rest();
        let id = keys_told(&peers)[0][0];
        for peer in &peers {
            let last = peer.seen(|s| s.push_keys.last().cloned());
            assert!(
                last.as_ref()
                    .is_some_and(|(named, rest)| u64::from(*named) == id && rest.is_none()),
                "{last:?}"
            );
        }
    });
}

/// An all-or-none put to a face on `tcp/` and one on `udp/` whose socket is full is sent to
/// neither, and answered as a put dropped: the promise of a datagram link, which keeps no frame, is
/// the room its socket says it has. Once the socket has room the next one reaches both, in one
/// frame and in a chain of several. Turned red by a datagram link that promises room it did not ask
/// its socket for (`StreamFlow::try_reserve_rooms_for`), under which the face on `tcp/` alone hears
/// the put.
#[cfg(feature = "udp-listen")]
#[test]
fn an_all_or_none_put_to_a_face_whose_datagram_socket_is_full_reaches_no_face() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (listener, endpoints) = writing_each_put_on(
            &sim,
            vec![
                format!("tcp/{SESSION_HOST}:0"),
                format!("udp/{SESSION_HOST}:0"),
            ],
        );
        assert!(endpoints[1].starts_with("udp/"), "CONTROL: {endpoints:?}");
        let clients = [
            client_on(&sim, &listener, &endpoints[0], 3, 1),
            client_on(&sim, &listener, &endpoints[1], 4, 2),
        ];
        let long = [b'x'; SHORT_BATCH + SHORT_BATCH / 2];
        let heard: Vec<_> = clients
            .iter()
            .map(|client| counting(client, "lab/all/x"))
            .collect();
        sim.turns_to_rest();
        for payload in [&b"short"[..], &long] {
            sim.fill_datagrams_of(SESSION_HOST);
            let answer = put_all_or_none(&listener, "lab/all/x", payload);
            sim.drain_datagrams_of(SESSION_HOST);
            sim.turns_to_rest();
            assert_eq!(
                (answer, heard_by(&heard)),
                (Ok(0), vec![0, 0]),
                "{} bytes reached no face",
                payload.len()
            );
        }
        for payload in [&b"short"[..], &long] {
            assert_eq!(put_all_or_none(&listener, "lab/all/x", payload), Ok(0));
        }
        sim.turns_until("both clients to hear both puts", || {
            heard_by(&heard) == [2, 2]
        });
        sim.turns_to_rest();
        assert_eq!(heard_by(&heard), [2, 2], "each client each put once");
    });
}

/// An all-or-none put longer than any link's ring holds, which leaves in a chain no link can promise
/// the whole of, reaches both faces whole: every link is asked for the room of the chain's first
/// frame, and the put goes on to the end of both chains once each promised it. Turned red by a
/// promise asked for every frame of the chain (`SessionLinkActions::promise_frames`), which no link
/// gives, so the put is answered as dropped however long its links are empty.
#[test]
fn an_all_or_none_put_longer_than_a_links_ring_reaches_every_face() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (listener, at) = writing_each_put(&sim);
        let clients = two_clients(&sim, &listener, at);
        let long = longer_than_a_ring();
        let heard: Vec<_> = clients
            .iter()
            .map(|client| hearing(client, "lab/long", &long))
            .collect();
        sim.turns_to_rest();
        assert_eq!(put_all_or_none(&listener, "lab/long", &long), Ok(0));
        sim.turns_until("both clients to hear the long put whole", || {
            heard_by(&heard) == [1, 1]
        });
        sim.turns_to_rest();
        assert_eq!(heard_by(&heard), [1, 1], "each client once");
    });
}

/// An all-or-none put longer than a link's ring whose link takes nothing more after the chain's
/// first write, until three of the put's waits are over, goes on to the end of the chain: it is
/// answered as sent, both clients hear it whole, and a put after it reaches both. CONTROL: the
/// second link's room came back only then. Turned red by a put whose deadline cuts a chain it
/// began (`SendWait::go_to_the_end` waiting as `SendWait::of` does), which the client whose link
/// stalled never hears.
#[test]
fn a_begun_all_or_none_put_outlasts_its_deadline() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (listener, at) = writing_each_put(&sim);
        let clients = two_clients(&sim, &listener, at);
        let long = longer_than_a_ring();
        let heard: Vec<_> = clients
            .iter()
            .map(|client| hearing(client, "lab/long", &long))
            .collect();
        let after: Vec<_> = clients
            .iter()
            .map(|client| counting(client, "lab/after"))
            .collect();
        sim.turns_to_rest();
        let stalls = sim
            .dialled_from(IpAddr::V4(Ipv4Addr::new(10, 0, 0, 4)), at)
            .expect("the second client dialled the listener");
        sim.cut_the_next_write(stalls, 2 * SHORT_BATCH);
        let clock = sim.clock();
        let over_us = clock.now_us() + 3 * WAIT_US;
        sim.room_again_at(stalls, over_us);
        assert_eq!(put_all_or_none(&listener, "lab/long", &long), Ok(0));
        assert!(
            clock.now_us() >= over_us && sim.rooms_on_the_clock() == 0,
            "CONTROL: the put still waited once its deadline was over"
        );
        assert_eq!(put_all_or_none(&listener, "lab/after", b"after"), Ok(0));
        sim.turns_until("both clients to hear both puts", || {
            (heard_by(&heard), heard_by(&after)) == (vec![1, 1], vec![1, 1])
        });
    });
}

/// An all-or-none put longer than a link's ring whose link takes nothing more after the chain's
/// first write ends once a whole lease passed with nothing of the put leaving: the link is lost,
/// as its peer's lease would end it, so the put is told it was taken in part, by the faces left, and
/// the link is closed for congestion. Turned red by a put that waits on past the lease, which the wait's own
/// end at two leases ends the test on, or by a stalled link that ends the put for the others.
#[test]
fn a_begun_all_or_none_put_gives_a_link_up_after_a_lease_with_nothing_leaving() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (listener, at) = writing_each_put(&sim);
        let clients = two_clients(&sim, &listener, at);
        let long = longer_than_a_ring();
        let heard = hearing(&clients[0], "lab/long", &long);
        let _other = counting(&clients[1], "lab/long");
        sim.turns_to_rest();
        let stalls = sim
            .dialled_from(IpAddr::V4(Ipv4Addr::new(10, 0, 0, 4)), at)
            .expect("the second client dialled the listener");
        sim.cut_the_next_write(stalls, 2 * SHORT_BATCH);
        let clock = sim.clock();
        let (began_us, lease_us) = (clock.now_us(), client_config().lease_ms * 1_000);
        beside_a_wait_past(sim.clock(), began_us + 2 * lease_us, || {
            panic!("the put waits on past two leases")
        });
        assert_eq!(
            put_all_or_none(&listener, "lab/long", &long),
            Err(wz_capi_port::FanoutError::LostInPart)
        );
        assert!(
            clock.now_us() - began_us >= lease_us,
            "CONTROL: the put waited a lease for the link"
        );
        sim.turns_until("the first client to hear the put whole", || {
            heard.load(Ordering::SeqCst) == 1
        });
        sim.turns_until("the listener to give the stalled link up", || {
            listener.faces_up() < 2
        });
    });
}

/// An all-or-none publish on a build that carries a link's egress gate (`interceptors`): each
/// face's Push is asked of its link's gate before its room, a face the gate refuses takes no part
/// and the faces it admits are sent the Push, as upstream asks each face's interceptors before
/// its transport takes a message and goes on to the next face
/// (`zenoh/src/net/primitives/mux.rs` @
/// `self.can_schedule(&mut msg) && self.handler.schedule(msg).unwrap_or(false)`).
///
/// The links are the world's streams (`tests::sim`): a listener whose policy admits the form
/// and the clients that dial it, under each seed of its list.
#[cfg(all(feature = "interceptors", feature = "connectivity"))]
mod through_the_gate {
    use std::net::{IpAddr, Ipv4Addr};
    use std::sync::{Arc, Mutex};

    use wz_capi_port::WireKey;
    use wz_router_core::interceptor::{
        AclConfig, AclFlow, AclMessage, AclPolicy, AclRule, InterceptorConfig, Permission,
        SubjectSelector, Zid,
    };
    use wz_session_core::locality::Locality;
    use wz_session_core::publish_options::PublishOptions;

    use super::super::sim::{each_seed, HandedSession, Sim, SESSION_HOST};
    use super::super::transport_mode::hear;
    use super::super::{client_config, config_zid};
    use super::atomic_policy;
    use crate::CoopConfig;
    use wz_session_core::WhatAmI;

    /// What a subscriber heard: each sample's key and payload.
    type Heard = Arc<Mutex<Vec<(String, Vec<u8>)>>>;

    /// The zids of the two clients, each a byte four times.
    const FIRST: u8 = 0xc1;
    const SECOND: u8 = 0xc2;

    /// A listener on the session's host whose policy admits the all-or-none form, stating
    /// `policy`, handed to the world, and the endpoint it is bound to.
    fn listener(sim: &Sim, policy: Option<InterceptorConfig>) -> (HandedSession, String) {
        let engine = sim
            .open_ip_keyed(
                SESSION_HOST,
                client_config()
                    .with(|config| CoopConfig {
                        whatami: WhatAmI::Peer,
                        traffic_policy: policy,
                        ..config
                    })
                    .asking(|asks| crate::OpenAsks {
                        zid: config_zid(0xa1),
                        ..asks
                    })
                    .listen(vec![format!("tcp/{SESSION_HOST}:0")]),
                atomic_policy(),
                crate::OpenKeyIds::none(),
            )
            .expect("the session opens");
        let endpoint = crate::tests::listened(&engine)
            .pop()
            .expect("one port is bound");
        (sim.hand(engine), endpoint)
    }

    /// A client on host `10.0.0.host` whose zid is made of `byte`, dialling `endpoint`, handed to
    /// the world once `listener` holds `faces` faces.
    fn client(
        sim: &Sim,
        listener: &HandedSession,
        endpoint: &str,
        (byte, host): (u8, u8),
        faces: usize,
    ) -> HandedSession {
        let client = sim.hand(
            sim.open_ip_on(
                IpAddr::V4(Ipv4Addr::new(10, 0, 0, host)),
                client_config()
                    .asking(|asks| crate::OpenAsks {
                        zid: config_zid(byte),
                        ..asks
                    })
                    .dial(vec![endpoint.to_owned()]),
            ),
        );
        sim.turns_until("the listener to hold the client's face", || {
            listener.faces_up() == faces
        });
        client
    }

    fn has_heard(heard: &Heard, key: &str) -> bool {
        heard.lock().unwrap().iter().any(|(at, _)| at == key)
    }

    /// An all-or-none put of `listener`'s on `key`.
    fn put_all_or_none(listener: &HandedSession, key: &str) {
        let atomic = PublishOptions::put()
            .with_locality(Locality::Remote)
            .with_atomic_tx();
        listener
            .publish_on_wire_all(key, &WireKey::literal(), b"x", &atomic)
            .expect("the session admits the form");
    }

    /// A policy that allows what no rule names and denies, on egress, a put on a key under
    /// `lab/secret/` to the face of the peer whose zid is made of `byte`.
    fn denying_secret_puts_to(byte: u8) -> InterceptorConfig {
        InterceptorConfig::default().with_acl(AclPolicy::new(AclConfig {
            default_permission: Permission::Allow,
            rules: vec![AclRule {
                subject: SubjectSelector::Zid(Zid::try_from(vec![byte; 4]).expect("a zid")),
                key_exprs: vec!["lab/secret/**".to_owned()],
                messages: vec![AclMessage::Put],
                flow: AclFlow::Egress,
                permission: Permission::Deny,
                link_protocols: Vec::new(),
                interfaces: Vec::new(),
                usernames: Vec::new(),
                cert_common_names: Vec::new(),
            }],
        }))
    }

    /// The keys each of two clients hears, past the puts that found them ready, of an all-or-none
    /// put on `lab/secret/a` and then one on `lab/open/end` from a listener stating `policy`:
    /// read once both heard the second, which each link carries after the first, in its order.
    fn heard_of_two_all_or_none_puts(
        seed: u64,
        policy: Option<InterceptorConfig>,
    ) -> [Vec<String>; 2] {
        let sim = Sim::new(seed);
        let (listener, endpoint) = listener(&sim, policy);
        let first = client(&sim, &listener, &endpoint, (FIRST, 3), 1);
        let second = client(&sim, &listener, &endpoint, (SECOND, 4), 2);
        let heard = [hear(&first, "lab/**"), hear(&second, "lab/**")];
        // The listener learns of each client's subscriber over its link: it puts until both hear.
        sim.turns_until("both clients to hear the listener", || {
            put_all_or_none(&listener, "lab/open/ready");
            heard.iter().all(|heard| has_heard(heard, "lab/open/ready"))
        });
        put_all_or_none(&listener, "lab/secret/a");
        put_all_or_none(&listener, "lab/open/end");
        sim.turns_until("both clients to hear the put after the secret one", || {
            heard.iter().all(|heard| has_heard(heard, "lab/open/end"))
        });
        heard.map(|heard| past_ready(&heard))
    }

    /// The keys `heard` holds, in the order heard, past the puts that found its session ready.
    fn past_ready(heard: &Heard) -> Vec<String> {
        heard
            .lock()
            .unwrap()
            .iter()
            .map(|(key, _)| key.clone())
            .filter(|key| key != "lab/open/ready")
            .collect()
    }

    /// An all-or-none put the egress rules deny to one face reaches the other face and not that
    /// one, and the put after it reaches both: the refused face takes no part in the promise, and
    /// is not a face short of room that would send the put to none. The CONTROLS are the same
    /// puts under no policy and under a rule naming a node that is neither client, which both
    /// clients hear. Turned red by a promise asked of no gate (`Session::atomic_on_faces`),
    /// under which the second client hears the secret put, or by a refusal read as a face short
    /// of room (`LegRoom::NoRoom`), under which neither does.
    #[test]
    fn an_all_or_none_put_reaches_every_face_but_the_one_its_gate_refuses() {
        each_seed(|seed| {
            let both = vec!["lab/secret/a".to_owned(), "lab/open/end".to_owned()];
            assert_eq!(
                heard_of_two_all_or_none_puts(seed, None),
                [both.clone(), both.clone()],
                "CONTROL: no policy"
            );
            assert_eq!(
                heard_of_two_all_or_none_puts(seed, Some(denying_secret_puts_to(0xd1))),
                [both.clone(), both.clone()],
                "CONTROL: a rule naming another node"
            );
            assert_eq!(
                heard_of_two_all_or_none_puts(seed, Some(denying_secret_puts_to(SECOND))),
                [both, vec!["lab/open/end".to_owned()]]
            );
        });
    }

    /// The size limits on the way out (`access-quota`), which a link's gate reads off the Push.
    #[cfg(feature = "access-quota")]
    mod size {
        use super::*;
        use wz_router_core::interceptor::InterceptorFlow;
        use wz_router_core::interceptor_rules::low_pass::{LowPassMessage, LowPassRule};

        /// A policy that refuses, on egress, a put on a key under `lab/size/` whose payload is
        /// above four bytes.
        fn at_most_four_bytes() -> InterceptorConfig {
            InterceptorConfig::default().with_low_pass(vec![LowPassRule {
                key_exprs: vec!["lab/size/**".to_owned()],
                max_payload_size: 4,
                messages: vec![LowPassMessage::Put],
                flows: vec![InterceptorFlow::Egress],
                link_protocols: Vec::new(),
                interfaces: Vec::new(),
            }])
        }

        /// An all-or-none put of `listener`'s of `payload` on `key`.
        fn put_all_or_none_of(listener: &HandedSession, key: &str, payload: &[u8]) {
            let atomic = PublishOptions::put()
                .with_locality(Locality::Remote)
                .with_atomic_tx();
            listener
                .publish_on_wire_all(key, &WireKey::literal(), payload, &atomic)
                .expect("the session admits the form");
        }

        /// The payloads a client hears on `lab/size/a` of an all-or-none put of five bytes and
        /// one of four there from a listener stating `policy`, once it heard the put after them.
        fn heard_under(seed: u64, policy: Option<InterceptorConfig>) -> Vec<Vec<u8>> {
            let sim = Sim::new(seed);
            let (listener, endpoint) = listener(&sim, policy);
            let first = client(&sim, &listener, &endpoint, (FIRST, 3), 1);
            let heard = hear(&first, "lab/**");
            sim.turns_until("the client to hear the listener", || {
                put_all_or_none(&listener, "lab/open/ready");
                has_heard(&heard, "lab/open/ready")
            });
            put_all_or_none_of(&listener, "lab/size/a", b"12345");
            put_all_or_none_of(&listener, "lab/size/a", b"1234");
            put_all_or_none(&listener, "lab/open/end");
            sim.turns_until("the client to hear the put after the two", || {
                has_heard(&heard, "lab/open/end")
            });
            payloads_on(&heard, "lab/size/a")
        }

        /// The payloads `heard` holds on `key`, in the order heard.
        fn payloads_on(heard: &Heard, key: &str) -> Vec<Vec<u8>> {
            heard
                .lock()
                .unwrap()
                .iter()
                .filter(|(at, _)| at == key)
                .map(|(_, payload)| payload.clone())
                .collect()
        }

        /// An all-or-none put above an egress size limit leaves on no link and the one at the
        /// limit after it is heard: the gate is handed the Push with its payload, and the face it
        /// refuses takes no part. The CONTROL is the same puts under no policy, both heard.
        /// Turned red by a promise asked of no gate (`Session::atomic_on_faces`), under which
        /// the client hears the five bytes, or by a gate handed the put without its payload.
        #[test]
        fn an_all_or_none_put_above_the_size_limit_leaves_on_no_link() {
            each_seed(|seed| {
                assert_eq!(
                    heard_under(seed, None),
                    [b"12345".to_vec(), b"1234".to_vec()],
                    "CONTROL: no policy"
                );
                assert_eq!(
                    heard_under(seed, Some(at_most_four_bytes())),
                    [b"1234".to_vec()]
                );
            });
        }
    }

    /// The QoS overwrite on the way out (`access-qos-overwrite`), which a link's gate gives the
    /// Push it admits.
    #[cfg(feature = "access-qos-overwrite")]
    mod qos {
        use super::*;
        use wz_capi_port::SubscriberSink;
        use wz_router_core::interceptor::InterceptorFlow;
        use wz_router_core::interceptor_rules::qos_overwrite::{
            PriorityUpdate, QosFilter, QosOverwriteMessage, QosOverwriteRule, QosOverwrites,
        };
        use wz_session_core::qos::Priority;
        use wz_session_core::sink::SampleRef;

        /// Each sample a client heard, by its key, with the band it was heard on.
        type Bands = Vec<(String, Option<Priority>)>;

        /// A policy that gives a put on a key under `lab/qos/`, on egress, the real-time band.
        fn real_time_out() -> InterceptorConfig {
            InterceptorConfig::default().with_qos_overwrite(vec![QosOverwriteRule {
                zids: Vec::new(),
                interfaces: Vec::new(),
                link_protocols: Vec::new(),
                messages: vec![QosOverwriteMessage::Put],
                key_exprs: vec!["lab/qos/**".to_owned()],
                overwrite: QosOverwrites {
                    priority: Some(PriorityUpdate::Set(Priority::RealTime)),
                    ..QosOverwrites::default()
                },
                flows: vec![InterceptorFlow::Egress],
                filter: QosFilter::default(),
                payload_size: None,
            }])
        }

        /// The band of each sample a client hears, past the puts that found it ready, of an
        /// all-or-none put on `lab/qos/a` and then one on `lab/open/a` from a listener stating
        /// `policy`, once it heard the second.
        fn bands_heard(seed: u64, policy: Option<InterceptorConfig>) -> Bands {
            let sim = Sim::new(seed);
            let (listener, endpoint) = listener(&sim, policy);
            let client = client(&sim, &listener, &endpoint, (FIRST, 3), 1);
            let heard: Arc<Mutex<Bands>> = Arc::default();
            let into = heard.clone();
            client
                .declare_entity_on_wire(
                    "lab/**",
                    WireKey::literal(),
                    None,
                    wz_capi_port::ListenerAsk::subscriber(
                        Locality::Any,
                        SubscriberSink::shared(move |sample: &SampleRef<'_>| {
                            into.lock().unwrap().push((
                                sample.keyexpr.to_owned(),
                                sample.qos.map(|qos| qos.priority()),
                            ));
                        }),
                    ),
                )
                .expect("the session declares");
            let heard_on = |key: &str| heard.lock().unwrap().iter().any(|(at, _)| at == key);
            sim.turns_until("the client to hear the listener", || {
                put_all_or_none(&listener, "lab/open/ready");
                heard_on("lab/open/ready")
            });
            put_all_or_none(&listener, "lab/qos/a");
            put_all_or_none(&listener, "lab/open/a");
            sim.turns_until(
                "the client to hear the put after the one overwritten",
                || heard_on("lab/open/a"),
            );
            let bands = heard
                .lock()
                .unwrap()
                .iter()
                .filter(|(key, _)| key != "lab/open/ready")
                .cloned()
                .collect();
            bands
        }

        /// An all-or-none put the egress overwrite governs is heard on the real-time band, and the
        /// put after it, on a key no rule names, on the band it was sent on. The CONTROL is the
        /// same puts under no policy, neither heard on the real-time band. Turned red by a promise
        /// made of the Push as it was built rather than as the gate left it
        /// (`Session::atomic_on_faces`).
        #[test]
        fn an_all_or_none_put_the_overwrite_governs_is_heard_on_the_band_it_gives() {
            each_seed(|seed| {
                let control = bands_heard(seed, None);
                let plain = control
                    .iter()
                    .find(|(key, _)| key == "lab/open/a")
                    .expect("CONTROL: the put on lab/open/a is heard")
                    .1;
                assert!(
                    control
                        .iter()
                        .all(|(_, band)| *band != Some(Priority::RealTime)),
                    "CONTROL: no policy, {control:?}"
                );
                assert_eq!(
                    bands_heard(seed, Some(real_time_out())),
                    [
                        ("lab/qos/a".to_owned(), Some(Priority::RealTime)),
                        ("lab/open/a".to_owned(), plain),
                    ]
                );
            });
        }
    }
}
