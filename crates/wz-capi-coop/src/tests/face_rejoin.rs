// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A link's fragmented messages rejoined in the link's own buffers, one for each reliability, as
//! zenoh-pico rejoins a peer's (`reassembly-router` off): each buffer claimed of the session's
//! chain buffers at a message's first fragment and given back once the message is handed on, and a
//! first fragment that finds none free closes the session.

use std::sync::{Arc, Mutex};

use super::sim::{each_seed, Sim, SimEngine, StandIn};
use super::{CatchAll, Command};
use crate::{CoopConfig, EngineHold};

/// The simulation's seed of the tests that read one face, whose session draws nothing it reads.
const SEED: u64 = 0xd1;

/// Messages each longer than a stand-in's batch, so each crosses as a chain of fragments, within
/// the session's bound on a rejoined message, and each told apart by its bytes.
static FIRST_ONE: [u8; 2_500] = [0x11; 2_500];
static FIRST_TWO: [u8; 2_500] = [0x12; 2_500];
static SECOND_ONE: [u8; 2_500] = [0x21; 2_500];
static SECOND_TWO: [u8; 2_500] = [0x22; 2_500];

/// Where the second stand-in listens, which the session attaches a face to.
const SECOND_AT: std::net::SocketAddr = std::net::SocketAddr::new(
    std::net::IpAddr::V4(std::net::Ipv4Addr::new(10, 0, 0, 4)),
    7447,
);

/// What a subscriber was handed: the first byte of each sample whose payload is one message
/// whole, in the order handed, and how many were handed torn.
#[derive(Default)]
struct Rejoined {
    whole: Vec<u8>,
    torn: usize,
}

/// A session of `sim` under `limits` with a face to each stand-in of `stand_ins`, the dial
/// role's to the first and one attached to each other, and a subscriber on `demo/in` every
/// stand-in has seen declared: the session and what the subscriber was handed.
fn subscribed(
    sim: &Sim,
    limits: wz_session_core::limits::SessionLimits,
    stand_ins: &[&StandIn],
    attached: &[std::net::SocketAddr],
) -> (EngineHold<SimEngine>, Arc<Mutex<Rejoined>>) {
    use wz_capi_port::{SubscriberSink, WireKey};
    use wz_session_core::locality::Locality;
    use wz_session_core::sink::SampleRef;

    let engine = sim.open(
        sim.config()
            .with(|config| CoopConfig {
                max_faces: 2,
                ..config
            })
            .under(limits),
    );
    for at in attached {
        engine
            .attach_face(&format!("udp/{at}"))
            .expect("the stand-in is dialled");
    }
    let faces = 1 + attached.len();
    sim.steps_until(&engine, 0, "every face to be up", || {
        engine.faces_up() == faces
    });
    let rejoined = Arc::new(Mutex::new(Rejoined::default()));
    let declares = || -> Vec<usize> {
        stand_ins
            .iter()
            .map(|stand_in| stand_in.seen(|s| s.declares))
            .collect()
    };
    let before = declares();
    engine
        .declare_entity_on_wire(
            "demo/in",
            WireKey::literal(),
            None,
            wz_capi_port::ListenerAsk::subscriber(Locality::Any, {
                let rejoined = rejoined.clone();
                SubscriberSink::shared(move |sample: &SampleRef<'_>| {
                    let payload = sample.payload;
                    let mut rejoined = rejoined.lock().unwrap();
                    match payload.first() {
                        Some(&byte)
                            if payload.len() == FIRST_ONE.len()
                                && payload.iter().all(|b| *b == byte) =>
                        {
                            rejoined.whole.push(byte)
                        }
                        _ => rejoined.torn += 1,
                    }
                })
            }),
        )
        .expect("the session declares the subscriber");
    sim.reads_until(&engine, "every stand-in to see the subscriber", || {
        declares().iter().zip(&before).all(|(now, was)| now > was)
    });
    (engine, rejoined)
}

/// The units the link of the face at `row` took each path of so far.
fn paths(engine: &SimEngine, row: usize) -> wz_session_core::unicast_rx::RxPathCounts {
    engine
        .face_rx_paths(row)
        .expect("the face at the row holds a link")
}

/// A link's fragmented messages, reliable and best-effort, each reach the subscriber once, whole
/// and in the order sent, over the session's chain buffers at the build's count, and no session
/// is closed for want of a buffer: each message's buffer is given back once it is handed on. The
/// CONTROL is the fragments read in place, which shows the messages crossed in fragments. Turned
/// red by a fragment staged into the other reliability's buffer, by a buffer kept past its message
/// (`FaceRejoin::fragment` without its release), which closes the session at the next message's
/// first fragment, or by a message walked twice.
#[test]
fn a_links_messages_rejoin_in_its_own_buffers_each_whole_once() {
    let sim = Sim::new(SEED);
    let first = sim.stand_in(CatchAll::None);
    let (engine, rejoined) = subscribed(
        &sim,
        wz_session_core::limits::SessionLimits::defaults(),
        &[&first],
        &[],
    );
    first.send(Command::Push("demo/in", &FIRST_ONE));
    first.send(Command::PushBestEffort("demo/in", &SECOND_ONE));
    first.send(Command::Push("demo/in", &FIRST_TWO));
    sim.reads_until(&engine, "the three messages", || {
        let rejoined = rejoined.lock().unwrap();
        rejoined.whole.len() + rejoined.torn >= 3
    });
    sim.rest(&engine);
    let rejoined = rejoined.lock().unwrap();
    assert_eq!(rejoined.torn, 0, "a message reached the subscriber torn");
    assert_eq!(
        rejoined.whole,
        [0x11, 0x21, 0x12],
        "each message whole, once, in the order sent"
    );
    let paths = paths(&engine, 0);
    assert!(
        paths.fragment_in_place > 3,
        "CONTROL: the messages crossed in fragments"
    );
    assert_eq!(paths.fragment_closed, 0, "no session closed for a buffer");
    assert_eq!(
        paths.fragment_held, 0,
        "no fragment left unread for a buffer"
    );
    assert_eq!(engine.faces_up(), 1, "the link stays up");
}

/// A first fragment that finds none of the session's chain buffers free closes the session of its
/// link, as zenoh-pico drops the peer whose buffer it cannot allocate, and hands the subscriber
/// nothing of its message: no partial message is walked and no fragment is left unread waiting for
/// a buffer. The other face is left up. Turned red by a start that is dropped and the link kept
/// (`Rejoin::NoBuffer` read as a drop in `drive::fragment_in_face`), or left unread as the
/// Router leaves a reliable one. A build whose chains grow with its peers lends none at open, so
/// the session's count lowered to none bounds nothing there.
#[cfg(not(feature = "grow-with-peers"))]
#[test]
fn a_first_fragment_that_finds_no_buffer_closes_the_session() {
    let sim = Sim::new(SEED);
    let first = sim.stand_in(CatchAll::None);
    let second = sim.stand_in_as(SECOND_AT, 0xc6, CatchAll::None);
    let (engine, rejoined) = subscribed(
        &sim,
        super::entity_tables::lowered(|l| {
            l.select_reassembly_chains(wz_session_core::limit_binding::Quota::at_most(0))
        }),
        &[&first, &second],
        &[SECOND_AT],
    );
    second.send(Command::Push("demo/in", &SECOND_ONE));
    let closed = || {
        [0, 1]
            .map(|row| {
                engine
                    .face_rx_paths(row)
                    .map_or(0, |paths| paths.fragment_closed)
            })
            .iter()
            .sum::<u32>()
    };
    sim.reads_until(
        &engine,
        "the session to close at the first fragment",
        || closed() > 0,
    );
    assert_eq!(closed(), 1, "one close, at the message's first fragment");
    sim.steps_with_time(&engine, 10, "the closed face's link to end", || {
        engine.faces_up() < 2
    });
    let rejoined = rejoined.lock().unwrap();
    assert_eq!(
        (rejoined.whole.len(), rejoined.torn),
        (0, 0),
        "nothing of the message reached the subscriber"
    );
}

/// Two links each send two reliable fragmented messages at once over a session with two chain
/// buffers: each link rejoins its messages in a buffer of its own, so the two chains, however
/// their fragments interleave in the reads, never meet, and every message reaches the subscriber
/// whole, each link's in the order it was sent, with no session closed. Turned red by links that
/// share one pair of buffers, where a fragment of the other link is not the next of the chain and
/// drops it, or by a buffer claimed for each fragment rather than each message, which closes a
/// session.
#[test]
fn each_link_rejoins_its_messages_apart_over_the_sessions_buffers() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let first = sim.stand_in(CatchAll::None);
        let second = sim.stand_in_as(SECOND_AT, 0xc6, CatchAll::None);
        let (engine, rejoined) = subscribed(
            &sim,
            super::entity_tables::lowered(|l| {
                l.select_reassembly_chains(wz_session_core::limit_binding::Quota::at_most(2))
            }),
            &[&first, &second],
            &[SECOND_AT],
        );
        first.send(Command::Push("demo/in", &FIRST_ONE));
        second.send(Command::Push("demo/in", &SECOND_ONE));
        first.send(Command::Push("demo/in", &FIRST_TWO));
        second.send(Command::Push("demo/in", &SECOND_TWO));
        sim.reads_until(&engine, "the four messages, or a close", || {
            let rejoined = rejoined.lock().unwrap();
            rejoined.whole.len() + rejoined.torn >= 4
                || paths(&engine, 0).fragment_closed + paths(&engine, 1).fragment_closed > 0
        });
        let rejoined = rejoined.lock().unwrap();
        assert_eq!(rejoined.torn, 0, "a message reached the subscriber torn");
        let of = |face: u8| -> Vec<u8> {
            rejoined
                .whole
                .iter()
                .copied()
                .filter(|byte| byte >> 4 == face)
                .collect()
        };
        assert_eq!(of(1), [0x11, 0x12], "the first link's, whole and in order");
        assert_eq!(of(2), [0x21, 0x22], "the second link's, whole and in order");
        assert_eq!(
            [0, 1].map(|row| paths(&engine, row).fragment_closed),
            [0, 0],
            "no session closed for a buffer"
        );
    });
}

/// A session whose chains grow with its peers (`grow-with-peers`) rejoins a message of each of
/// its faces at once, however many more faces they are than the session's `REASSEMBLY_CHAINS`, as
/// zenoh keeps a defragmentation buffer for each link and zenoh-pico two for each peer: each
/// face's first fragment is staged, and none finds no buffer, which would close its session. The
/// CONTROL is that the faces outnumber the session's count. Turned red by a table of the
/// allocator's chains counted by the session's count (`TransportRows::growing_chains`).
#[cfg(feature = "grow-with-peers")]
#[test]
fn a_growing_session_rejoins_a_first_fragment_of_each_of_four_faces() {
    use wz_runtime_coop::reassembly_rx::{ChainStore, SessionFaceRejoin};
    use wz_session_core::face_rejoin::{FaceFragment, Rejoin};
    use wz_session_core::qos::Priority;
    use wz_session_core::reassembly_dispatch::FirstAfterGap;

    type Chains = <crate::ChainPolicy as ChainStore<crate::arena::LinkCellFlag>>::Chains;
    const FACES: usize = 4;
    let config = super::client_config()
        .with(|config| CoopConfig {
            max_faces: FACES,
            ..config
        })
        .listen(["tcp/127.0.0.1:0"]);
    let plan = config
        .plan(&config.limits)
        .expect("the listener's limits lay a plan out");
    let (_, stated) = plan.reassembly();
    assert!(
        stated < FACES,
        "CONTROL: more faces than the session's count"
    );
    let source = plan
        .transport()
        .growing_chains()
        .expect("the allocator has the table's count");
    let mut faces: Vec<SessionFaceRejoin<Chains>> = (0..FACES)
        .map(|_| {
            SessionFaceRejoin::new(<crate::ChainPolicy as ChainStore<
                crate::arena::LinkCellFlag,
            >>::chains(&source))
        })
        .collect();
    let first = FaceFragment {
        reliable: true,
        follows: true,
        more: true,
        priority: Priority::DEFAULT,
        markers: None,
        first_after_gap: FirstAfterGap::Drop,
        payload: &FIRST_ONE[..1_000],
    };
    let answers: Vec<Rejoin> = faces
        .iter_mut()
        .map(|face| face.fragment(first, usize::MAX, |_| {}).rejoin)
        .collect();
    assert_eq!(
        answers,
        [Rejoin::Staged; FACES],
        "each face's first fragment is staged"
    );
    assert!(
        faces.iter().all(|face| face.holds(true)),
        "each face holds its message's buffer"
    );
}
