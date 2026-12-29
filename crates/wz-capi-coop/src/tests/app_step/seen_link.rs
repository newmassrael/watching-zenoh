// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! From the moment a session shows a link to its program, a put goes to that link, whichever end
//! dialled it. The program reads that a link stands in more ways than one, each of them here: the
//! lists and the counts it asks for in a callback of what the peer sent right behind the last message
//! of its handshake, the event of the link, and a matching listener that answers a declaration sent
//! there.
//!
//! The peer is the test's own bytes, so what it sends behind its OpenSyn, or its OpenAck, lies in the
//! link's queue before the session reads that message, and the read that takes it hands out the rest.

use wz_capi_port::{FilterPlane, MatchingSink};
use wz_session_core::declare_form::InterestAsk;

use super::*;

/// The key the peer puts on, one the session subscribes to.
const FROM_PEER: &str = "seq/sub";
/// The key the session puts on once it sees the link, and the peer subscribes to.
const TO_PEER: &str = "seq/out";
/// What the session puts there.
const FIRST: &[u8] = b"the first value";
/// The InitSyn of a client, behind the stream's two bytes of length.
const INIT_SYN: &[u8] = &[7, 0, 0x01, 0x09, 0x32, 0xc1, 0xc1, 0xc1, 0xc1];
/// The InitAck of a peer that answers a dial, its batches 2048 bytes, with a cookie of one byte.
const INIT_ACK: &[u8] = &[
    12, 0, 0x61, 0x09, 0x31, 0xb1, 0xb1, 0xb1, 0xb1, 0x0a, 0x00, 0x08, 0x01, 0x6b,
];
/// The number the peer's Open states for its first frame.
const FIRST_SN: u8 = 0;
/// The OpenAck of the peer that answers a dial: the lease and the number of [`open_syn`].
const OPEN_ACK: &[u8] = &[4, 0, 0x22, 0x90, 0x4e, FIRST_SN];

/// How the session's program comes to see the link.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Sees {
    /// It lists its peers and counts its links in the callback of the peer's put.
    Listed,
    /// It is told the event of the link.
    #[cfg(feature = "connectivity")]
    Event,
    /// Its matching listener is told that the peer subscribes.
    Matching,
}

/// `unit` behind the two bytes a stream gives its length.
fn batch(unit: &[u8]) -> Vec<u8> {
    let mut framed = u16::try_from(unit.len())
        .expect("a short message")
        .to_le_bytes()
        .to_vec();
    framed.extend_from_slice(unit);
    framed
}

/// A frame of the peer's first number that carries `message` and then `key`, whose length goes ahead
/// of it, and `rest`.
fn frame(message: &[u8], key: &str, rest: &[u8]) -> Vec<u8> {
    let mut unit = vec![0x25, FIRST_SN];
    unit.extend_from_slice(message);
    unit.push(u8::try_from(key.len()).expect("a short key"));
    unit.extend_from_slice(key.as_bytes());
    unit.extend_from_slice(rest);
    batch(&unit)
}

/// The OpenSyn that answers the InitAck `acked`, a client's, whose cookie it echoes: a lease of ten
/// seconds and [`FIRST_SN`].
fn open_syn(acked: &[u8]) -> Vec<u8> {
    let unit = &acked[2..];
    let sizes = if unit[0] & 0x40 != 0 { 3 } else { 0 };
    let at = 3 + usize::from(unit[2] >> 4) + 1 + sizes;
    let cookie = &unit[at + 1..][..usize::from(unit[at])];
    let mut syn = vec![0x02, 0x90, 0x4e, FIRST_SN];
    syn.push(u8::try_from(cookie.len()).expect("a short cookie"));
    syn.extend_from_slice(cookie);
    batch(&syn)
}

/// Whether `bytes` hold `part`.
fn holds(bytes: &[u8], part: &[u8]) -> bool {
    bytes.windows(part.len()).any(|window| window == part)
}

/// How many peers `engine` lists, and how many links it counts up.
fn shown_by(engine: &Engine) -> (usize, usize) {
    let mut from = 0;
    let mut peers = 0;
    while let Some((at, _)) = engine.next_peer(from) {
        peers += 1;
        from = at + 1;
    }
    #[cfg(feature = "link-facts")]
    let links = {
        let counts = engine.session_link_counts();
        counts.accepted + counts.dialled
    };
    #[cfg(not(feature = "link-facts"))]
    let links = peers;
    (peers, links)
}

/// Put [`FIRST`] to every link of `engine`'s.
fn puts_first(engine: &Engine) {
    let remote = PublishOptions::put().with_locality(Locality::Remote);
    let sent = engine.publish_on_wire_all(TO_PEER, &WireKey::literal(), FIRST, &remote);
    assert!(sent.is_ok(), "a put to a link the session shows: {sent:?}");
}

/// Have the program of the session `engine` put once as it `sees` its link, and read how many peers
/// and links it is shown then.
fn puts_as_it_sees(engine: &EngineHold<Engine>, sees: Sees) -> Arc<Mutex<Vec<(usize, usize)>>> {
    let shown: Arc<Mutex<Vec<(usize, usize)>>> = Arc::default();
    let into = Arc::clone(&shown);
    let session = EngineHold::downgrade(engine);
    let puts = move || {
        let engine = session.upgrade().expect("the session that calls");
        into.lock().unwrap().push(shown_by(&engine));
        puts_first(&engine);
    };
    match sees {
        Sees::Listed => {
            engine
                .declare_entity_on_wire(
                    FROM_PEER,
                    WireKey::literal(),
                    None,
                    wz_capi_port::ListenerAsk::subscriber(
                        Locality::Any,
                        SubscriberSink::shared(move |_: &SampleRef<'_>| puts()),
                    ),
                )
                .expect("the session declares the subscriber");
        }
        #[cfg(feature = "connectivity")]
        Sees::Event => {
            use wz_session_core::face::{FaceEventKind, FaceEventSink, FaceSnapshot};
            engine
                .watch_faces(FaceEventSink::of_arc(Arc::new(
                    move |kind: FaceEventKind, _: &FaceSnapshot| {
                        if kind == FaceEventKind::Up {
                            puts();
                        }
                    },
                )))
                .expect("an open session watches its faces");
        }
        Sees::Matching => {
            let filter = engine
                .declare_write_filter(
                    FilterPlane::Subscribers,
                    TO_PEER,
                    &WireKey::literal(),
                    Some(InterestAsk {
                        mapping_id: 0,
                        suffix: Some(TO_PEER),
                        aggregate: false,
                    }),
                    Locality::Remote,
                    None,
                )
                .expect("the session declares the filter")
                .id;
            engine
                .declare_filter_matching_listener(
                    filter,
                    MatchingSink::shared(move |matching| {
                        if matching {
                            puts();
                        }
                    }),
                )
                .expect("the session declares the listener");
        }
    }
    shown
}

/// What a peer sends right behind the last message of its handshake for the program to come to see
/// the link as `sees` says.
fn sent_behind(sees: Sees) -> Vec<u8> {
    match sees {
        // A subscriber of the peer's, its first.
        Sees::Matching => frame(&[0x3e, 0x00, 0x22, 0x01, 0x00], TO_PEER, &[]),
        _ => frame(&[0x7d, 0x00], FROM_PEER, &[0x01, 0x02, b'p', b'1']),
    }
}

/// Every way of [`Sees`] in this build.
const EACH: &[Sees] = &[
    Sees::Listed,
    #[cfg(feature = "connectivity")]
    Sees::Event,
    Sees::Matching,
];

/// The session of a world alone, listening with room for one peer.
fn alone() -> World {
    World::listening(
        AT,
        1,
        client_config().limits,
        SessionPolicy::defaults(),
        true,
        None,
        READ_MS,
    )
}

/// What came of the put the program of a session made as it saw its link: what the program was shown
/// each time it saw one, its peers and its links, and whether the put is on the link.
type Went = (Vec<(usize, usize)>, bool);

/// What comes of the put the program of `session` makes as it sees its `link`, `shown` what that
/// program reads beside it.
fn put_went(
    world: &World,
    (session, link): (usize, LinkHandle),
    shown: &Mutex<Vec<(usize, usize)>>,
) -> Went {
    world.settles("the program to see the link", |_| {
        !shown.lock().unwrap().is_empty()
    });
    let went = holds(&world.net.by_hand(session, link), FIRST);
    let shown = shown.lock().unwrap().clone();
    (shown, went)
}

/// The put of each way of [`Sees`] went, made beside one peer and one link: `went` is what came of
/// each.
fn each_went(went: &[(Sees, Went)]) {
    let all: Vec<(Sees, Went)> = EACH
        .iter()
        .map(|sees| (*sees, (vec![(1, 1)], true)))
        .collect();
    assert_eq!(
        went, all,
        "the peers and the links the program is shown, and whether its put is on the link"
    );
}

/// Whichever way the program of a session that listens comes to see a peer's link first, the put it
/// makes there and then is written to that link, and the peers and the links it asks for beside the
/// put are that one. The peer's put, or its subscription, lies right behind its OpenSyn. The CONTROL
/// is that the program saw the link once. Turned red by a read that hands out what lies behind the
/// OpenSyn before the link came up.
#[test]
fn a_put_made_as_a_taken_link_is_first_seen_is_written_to_it() {
    let mut went = Vec::new();
    for sees in EACH.iter().copied() {
        let world = alone();
        let shown = puts_as_it_sees(&world.subject.engine, sees);
        let link = world.net.dials_by_hand("tcp/198.51.100.3:50000");
        let transport = world.net.transport(SUBJECT);
        transport
            .received(link, INIT_SYN, None)
            .expect("the link takes the InitSyn");
        world.settles("the InitAck", |world| {
            !world.net.by_hand(SUBJECT, link).is_empty()
        });
        let mut behind = open_syn(&world.net.by_hand(SUBJECT, link));
        behind.extend(sent_behind(sees));
        transport
            .received(link, &behind, None)
            .expect("the link takes the OpenSyn and what follows it");
        went.push((sees, put_went(&world, (SUBJECT, link), &shown)));
    }
    each_went(&went);
}

/// As [`a_put_made_as_a_taken_link_is_first_seen_is_written_to_it`], of a link the session dialled:
/// what the peer sent lies right behind the OpenAck that ends the handshake there. Turned red by a
/// read that hands out what lies behind the OpenAck before the link came up.
#[test]
fn a_put_made_as_a_dialled_link_is_first_seen_is_written_to_it() {
    /// The session that dials, the first peer of the world.
    const DIALLER: usize = SUBJECT + 1;
    let mut went = Vec::new();
    for sees in EACH.iter().copied() {
        let mut world = alone();
        world.net.answers_by_hand();
        world.dials(None);
        let shown = puts_as_it_sees(&world.peers[0].engine, sees);
        let link = world.net.link_by_hand(DIALLER);
        let transport = world.net.transport(DIALLER);
        let written = |world: &World| world.net.by_hand(DIALLER, link).len();
        world.settles("the InitSyn", |world| written(world) > 0);
        let asked = written(&world);
        transport
            .received(link, INIT_ACK, None)
            .expect("the link takes the InitAck");
        world.settles("the OpenSyn", |world| written(world) > asked);
        let mut behind = OPEN_ACK.to_vec();
        behind.extend(sent_behind(sees));
        transport
            .received(link, &behind, None)
            .expect("the link takes the OpenAck and what follows it");
        went.push((sees, put_went(&world, (DIALLER, link), &shown)));
    }
    each_went(&went);
}

/// A put made while the OpenAck of a taken link is written, by a program that is shown the link by
/// then, is on that link or refused, and never answered as sent with nothing of it anywhere: the
/// peer's open returns by that message, so the link is one of the session's from before it goes. The
/// CONTROL is that the program is shown the one peer and the one link there. Turned red by a link
/// shown ahead of the put that goes to it (`DirectSink::opens`).
#[cfg(all(feature = "query", feature = "queryable"))]
#[test]
fn a_put_made_inside_the_write_of_an_open_ack_is_sent_or_refused() {
    let world = alone();
    let link = world.net.dials_by_hand("tcp/198.51.100.3:50000");
    let transport = world.net.transport(SUBJECT);
    transport
        .received(link, INIT_SYN, None)
        .expect("the link takes the InitSyn");
    world.settles("the InitAck", |world| {
        !world.net.by_hand(SUBJECT, link).is_empty()
    });
    let open_syn = open_syn(&world.net.by_hand(SUBJECT, link));
    // The next write of the session's is the OpenAck.
    let seen: Arc<Mutex<Vec<((usize, usize), bool)>>> = Arc::default();
    let into = Arc::clone(&seen);
    let session = EngineHold::downgrade(&world.subject.engine);
    world.net.calls_inside(SUBJECT, move || {
        let engine = session.upgrade().expect("the session that writes");
        let shown = shown_by(&engine);
        let remote = PublishOptions::put().with_locality(Locality::Remote);
        let sent = engine.publish_on_wire_all(TO_PEER, &WireKey::literal(), FIRST, &remote);
        into.lock().unwrap().push((shown, sent.is_ok()));
    });
    transport
        .received(link, &open_syn, None)
        .expect("the link takes the OpenSyn");
    world.settles("the put inside the write", |_| {
        !seen.lock().unwrap().is_empty()
    });
    let seen = seen.lock().unwrap().clone();
    let on_link = holds(&world.net.by_hand(SUBJECT, link), FIRST);
    let [(shown, told_sent)] = seen[..] else {
        panic!("one put is made: {seen:?}");
    };
    assert_eq!(shown, (1, 1), "CONTROL: the peers and the links shown");
    assert_eq!(
        told_sent, on_link,
        "whether the put is told sent, and whether it is on the link"
    );
}
