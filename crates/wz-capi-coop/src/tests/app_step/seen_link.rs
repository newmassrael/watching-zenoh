// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! From the moment a session that listens shows a link to its program, a put goes to that link. The
//! program reads that a link stands in more ways than one, each of them here: the lists and the
//! counts it asks for in a callback of what the peer sent right behind its OpenSyn, the event of the
//! link, and a matching listener that answers a declaration sent there.
//!
//! The peer is the test's own bytes, so what it sends behind its OpenSyn lies in the link's queue
//! before the session reads the OpenSyn, and the read that answers it hands out the rest.

use wz_capi_port::{FilterPlane, MatchingSink};

use super::*;

/// The key the peer puts on, one the session subscribes to.
const FROM_PEER: &str = "seq/sub";
/// The key the session puts on once it sees the link, and the peer subscribes to.
const TO_PEER: &str = "seq/out";
/// What the session puts there.
const FIRST: &[u8] = b"the first value";
/// The InitSyn of a client, behind the stream's two bytes of length.
const INIT_SYN: &[u8] = &[7, 0, 0x01, 0x09, 0x32, 0xc1, 0xc1, 0xc1, 0xc1];
/// The number the peer's OpenSyn states for its first frame.
const FIRST_SN: u8 = 0;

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

/// Put [`FIRST`] to every link of `engine`'s.
fn puts_first(engine: &Engine) {
    let remote = PublishOptions::put().with_locality(Locality::Remote);
    let sent = engine.publish_on_wire_all(TO_PEER, &WireKey::literal(), FIRST, &remote);
    assert!(sent.is_ok(), "a put to a link the session shows: {sent:?}");
}

/// Have the program of `world`'s session put once as it `sees` its link, and read how many peers and
/// links it is shown then.
fn puts_as_it_sees(world: &World, sees: Sees) -> Arc<Mutex<Vec<(usize, usize)>>> {
    let shown: Arc<Mutex<Vec<(usize, usize)>>> = Arc::default();
    let into = Arc::clone(&shown);
    let session = EngineHold::downgrade(&world.subject.engine);
    let puts = move || {
        let engine = session.upgrade().expect("the session that calls");
        let mut from = 0;
        let mut peers = 0;
        while let Some((at, _)) = engine.next_peer(from) {
            peers += 1;
            from = at + 1;
        }
        #[cfg(feature = "link-facts")]
        let links = engine.session_link_counts().accepted;
        #[cfg(not(feature = "link-facts"))]
        let links = peers;
        into.lock().unwrap().push((peers, links));
        puts_first(&engine);
    };
    let engine = &world.subject.engine;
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
            engine
                .declare_matching_listener(
                    FilterPlane::Subscribers,
                    TO_PEER,
                    MatchingSink::shared(move |matching| {
                        if matching {
                            puts();
                        }
                    }),
                    false,
                )
                .expect("the session declares the listener");
        }
    }
    shown
}

/// Whichever way the program of a session that listens comes to see a peer's link first, the put it
/// makes there and then is written to that link, and the peers and the links it asks for beside the
/// put are that one. The peer's put and its subscription lie right behind its OpenSyn. The CONTROL is
/// that the program saw the link once. Turned red by a link shown, or its input handed out, before a
/// put goes to it (`DirectSink::opens`).
#[test]
fn a_put_made_as_a_link_is_first_seen_is_written_to_it() {
    for sees in [
        Sees::Listed,
        #[cfg(feature = "connectivity")]
        Sees::Event,
        Sees::Matching,
    ] {
        let world = World::listening(
            AT,
            1,
            client_config().limits,
            SessionPolicy::defaults(),
            true,
            None,
            READ_MS,
        );
        let shown = puts_as_it_sees(&world, sees);
        let link = world.net.dials_by_hand("tcp/198.51.100.3:50000");
        let transport = world.net.transport(SUBJECT);
        transport
            .received(link, INIT_SYN, None)
            .expect("the link takes the InitSyn");
        world.settles("the InitAck", |world| !world.net.by_hand(link).is_empty());
        let mut behind = open_syn(&world.net.by_hand(link));
        behind.extend(match sees {
            // A subscriber of the peer's, its first.
            Sees::Matching => frame(&[0x3e, 0x00, 0x22, 0x01, 0x00], TO_PEER, &[]),
            _ => frame(&[0x7d, 0x00], FROM_PEER, &[0x01, 0x02, b'p', b'1']),
        });
        transport
            .received(link, &behind, None)
            .expect("the link takes the OpenSyn and what follows it");
        world.settles("the program to see the link", |_| {
            !shown.lock().unwrap().is_empty()
        });
        assert_eq!(
            *shown.lock().unwrap(),
            [(1, 1)],
            "{sees:?}: what it is shown"
        );
        assert!(
            holds(&world.net.by_hand(link), FIRST),
            "{sees:?}: the put made as the link was seen is not on it"
        );
    }
}
