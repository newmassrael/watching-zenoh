// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A link's fragmented messages rejoined in the link's own buffers, one for each reliability, as
//! zenoh-pico rejoins a peer's (`reassembly-router` off): each buffer claimed of the session's
//! table of chain buffers at a message's first fragment and given back once the message is handed
//! on, the table holding a pair for every link, so a first fragment always finds its buffer.

use std::sync::{Arc, Mutex};

use super::sim::{each_seed, FragmentFault, Sim, SimEngine, StandIn, STAND_IN_AT};
use super::{CatchAll, Command};
use crate::{CoopConfig, EngineHold};
use wz_session_core::policy::{FragmentFirstAfterGap, SessionPolicy, StaleSnChain};

/// The simulation's seed of the tests that read one face, whose session draws nothing it reads.
const SEED: u64 = 0xd1;

/// Messages each longer than a stand-in's batch, so each crosses as a chain of fragments, within
/// the session's bound on a rejoined message, and each told apart by its bytes.
static FIRST_ONE: [u8; 2_500] = [0x11; 2_500];
static FIRST_TWO: [u8; 2_500] = [0x12; 2_500];
static FIRST_THREE: [u8; 2_500] = [0x13; 2_500];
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
    let policy = crate::engine::resolve_policy(&sim.config());
    subscribed_under(sim, policy, limits, stand_ins, attached)
}

/// [`subscribed`] under `policy`, the snapshot of the session's policies a test selected.
fn subscribed_under(
    sim: &Sim,
    policy: SessionPolicy,
    limits: wz_session_core::limits::SessionLimits,
    stand_ins: &[&StandIn],
    attached: &[std::net::SocketAddr],
) -> (EngineHold<SimEngine>, Arc<Mutex<Rejoined>>) {
    use wz_capi_port::{SubscriberSink, WireKey};
    use wz_session_core::locality::Locality;
    use wz_session_core::sink::SampleRef;

    let engine = sim.open_under(
        sim.config()
            .with(|config| CoopConfig {
                max_faces: attached.len().max(2),
                ..config
            })
            .under(limits),
        policy,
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

/// The bound a session states on a rejoined message (`LinkRxConf::max_message_size`) is its own
/// receive's: of two linked sessions, the one of the smaller bound sends a message past it, which
/// the other rejoins, and ends the same message sent to it, hearing the next. Neither closes.
/// CONTROL: the message is longer than the links' batch, and lies between the two bounds. Turned red
/// by a send refused by its session's receive bound, or a rejoin that reads no bound or the
/// build's.
#[cfg(feature = "connectivity")]
#[test]
fn two_sessions_answer_one_message_each_by_its_own_receive_bound() {
    use super::transport_mode::{dialler, hear, listener};
    use wz_capi_port::WireKey;
    use wz_session_core::locality::Locality;
    use wz_session_core::publish_options::PublishOptions;
    use wz_session_core::session_init_params::LinkRxConf;

    const BATCH: u16 = 64;
    const SMALL: usize = 100;
    const LARGE: usize = 4_096;
    let long = [0x5a; 200];
    const { assert!(200 > BATCH as usize && SMALL < 200 && 200 < LARGE) };
    let bounded = |max_message_size| {
        super::client_config().with(|config| CoopConfig {
            batch_size: BATCH,
            link_rx: LinkRxConf {
                max_message_size,
                ..config.link_rx
            },
            ..config
        })
    };
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (small, endpoint) = listener(&sim, bounded(SMALL));
        let large = dialler(&sim, &small, &endpoint, bounded(LARGE));
        let by_small = hear(&small, "demo/**");
        let by_large = hear(&large, "demo/**");
        sim.turns_to_rest();
        for (from, payload) in [
            (&small, long.as_slice()),
            (&large, long.as_slice()),
            (&large, b"short".as_slice()),
        ] {
            from.publish_on_wire_all(
                "demo/bound",
                &WireKey::literal(),
                payload,
                &PublishOptions::put().with_locality(Locality::Remote),
            )
            .expect("a put the link carries");
        }
        sim.turns_to_rest();
        let heard = |by: &super::transport_mode::Heard| -> Vec<Vec<u8>> {
            let by = by.lock().unwrap();
            by.iter().map(|(_, payload)| payload.clone()).collect()
        };
        assert_eq!(heard(&by_large), [long.to_vec()], "within the larger bound");
        assert_eq!(
            heard(&by_small),
            [b"short".to_vec()],
            "past the smaller, and the message after it"
        );
        assert_eq!((small.faces_up(), large.faces_up()), (1, 1));
    });
}

/// A fragment lost, doubled or overtaken by the next takes with it what the session's rules say
/// and nothing more: the link stays up, no message is handed on torn, and the message after the
/// next is always whole. Under zenoh-pico's rules (`drop`, `end`) the message it befell goes, but
/// for its last fragment doubled, and so does the next one where that last fragment did not
/// arrive in its place: a start marker past a gap goes with the message it ends
/// (`vendor/zenoh-pico/src/transport/unicast/rx.c` @
/// `if (!consecutive && _z_wbuf_len(dbuf) > 0) {`). Under zenoh's (`restart`, `keep`) the next
/// message is always whole, and a doubled fragment takes nothing
/// (`io/zenoh-transport/src/unicast/universal/rx.rs` @ `if ext_first.is_some() {`). Under a
/// session's own, that states neither (`restart`, `end`), the next message goes only where the
/// last fragment of the one before arrives in the midst of it. The CONTROL is that the fault
/// befell a fragment. Turned red by a chain left open past the fragment that
/// broke it, by a stranded last fragment that opens one, or by either rule read for the other.
#[test]
fn a_fault_on_any_fragment_of_a_message_takes_no_more_than_the_rules_say() {
    let pico = (FragmentFirstAfterGap::Drop, StaleSnChain::End);
    let zenoh = (FragmentFirstAfterGap::Restart, StaleSnChain::Keep);
    let own = (FragmentFirstAfterGap::Restart, StaleSnChain::End);
    each_seed(|seed| {
        for (rules, fault, before) in [pico, zenoh, own].into_iter().flat_map(|rules| {
            [
                FragmentFault::Lost,
                FragmentFault::Twice,
                FragmentFault::AfterTheNext,
            ]
            .into_iter()
            .flat_map(move |fault| (0..3).map(move |before| (rules, fault, before)))
        }) {
            let sim = Sim::new(seed);
            let first = sim.stand_in(CatchAll::None);
            let mut policy = crate::engine::resolve_policy(&sim.config());
            policy
                .select_fragment_first_after_gap(rules.0)
                .expect("a test's build carries every value");
            policy
                .select_stale_sn_chain(rules.1)
                .expect("a test's build carries every value");
            let (engine, rejoined) = subscribed_under(
                &sim,
                policy,
                wz_session_core::limits::SessionLimits::defaults(),
                &[&first],
                &[],
            );
            sim.fault_fragment(STAND_IN_AT, before, fault);
            first.send(Command::Push("demo/in", &FIRST_ONE));
            first.send(Command::Push("demo/in", &FIRST_TWO));
            first.send(Command::Push("demo/in", &FIRST_THREE));
            sim.rest(&engine);
            let at = format!("seed {seed:#x}, {rules:?}, {fault:?} after {before} fragments");
            assert!(sim.fragment_faulted(), "CONTROL {at}: no fragment met it");
            let handed: &[u8] = match (fault, before) {
                (FragmentFault::Twice, 2) => &[0x11, 0x12, 0x13],
                (FragmentFault::Twice, _) if rules == zenoh => &[0x11, 0x12, 0x13],
                (FragmentFault::Lost, 2) if rules == pico => &[0x13],
                (FragmentFault::AfterTheNext, 2) if rules != zenoh => &[0x13],
                _ => &[0x12, 0x13],
            };
            let rejoined = rejoined.lock().unwrap();
            assert_eq!(
                (rejoined.whole.as_slice(), rejoined.torn),
                (handed, 0),
                "{at}: the messages handed on, and the torn ones"
            );
            assert_eq!(engine.faces_up(), 1, "{at}: the link stays up");
        }
    });
}

/// A session that states no chain buffer still rejoins each link's messages in the link's own
/// buffers: the session's table holds one for each reliability of every link whatever its
/// `REASSEMBLY_CHAINS` says, as zenoh-pico allocates each peer's at a message's first fragment,
/// so the message reaches the subscriber whole, no first fragment finds the table empty and no
/// session is closed. The CONTROL is the fragments read in place: the message crossed in
/// fragments. Turned red by a table laid out at the stated count (`arena::chain_table`),
/// where the first fragment finds no buffer and its session is closed
/// (`Rejoin::NoBuffer` in `drive::fragment_in_face`). A build whose chains grow with its peers
/// lends none at open, and the count bounds nothing there either.
#[cfg(not(feature = "grow-with-peers"))]
#[test]
fn a_session_that_states_no_chain_buffer_still_rejoins_in_each_links_own() {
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
    sim.reads_until(&engine, "the message, or a close", || {
        let rejoined = rejoined.lock().unwrap();
        rejoined.whole.len() + rejoined.torn >= 1
            || paths(&engine, 0).fragment_closed + paths(&engine, 1).fragment_closed > 0
    });
    let rejoined = rejoined.lock().unwrap();
    assert_eq!(
        (rejoined.whole.as_slice(), rejoined.torn),
        (&[0x21][..], 0),
        "the message whole, once"
    );
    assert!(
        paths(&engine, 1).fragment_in_place > 1,
        "CONTROL: the message crossed in fragments"
    );
    assert_eq!(
        [0, 1].map(|row| paths(&engine, row).fragment_closed),
        [0, 0],
        "no session closed for a buffer"
    );
    assert_eq!(engine.faces_up(), 2, "both links stay up");
}

/// The faces of a listener's dial role and four it attached each send two reliable fragmented
/// messages at once over a session that states one chain buffer: each link rejoins in a buffer of
/// its own, every message reaches the subscriber whole, each face's in the order it was sent, and
/// no first fragment finds the table empty, closes its session or is left unread. The CONTROL is
/// that the faces' messages outnumber the stated count, so a table held to it would have closed
/// a session: the faces rejoin at once, as zenoh-pico's peers each rejoin in their own buffers.
/// Turned red by a table laid out at the stated count, or at fewer than every link's pair
/// (`arena::chain_table`, `arena::chains_claimed`).
#[test]
fn five_faces_each_rejoin_their_messages_at_once_and_none_is_closed() {
    /// The faces: the dial role's and those attached beside it.
    const FACES: u8 = 5;
    /// Two messages of each face, each told apart by its bytes: the face in the high nibble.
    fn message(face: u8, nth: u8) -> &'static [u8] {
        Box::leak(vec![((face + 1) << 4) | nth; FIRST_ONE.len()].into_boxed_slice())
    }
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let attached: Vec<std::net::SocketAddr> = (1..FACES)
            .map(|face| {
                std::net::SocketAddr::new(
                    std::net::IpAddr::V4(std::net::Ipv4Addr::new(10, 0, 0, 3 + face)),
                    7447,
                )
            })
            .collect();
        let mut stand_ins = vec![sim.stand_in(CatchAll::None)];
        for (face, at) in (1..FACES).zip(&attached) {
            stand_ins.push(sim.stand_in_as(*at, 0xc5 + face, CatchAll::None));
        }
        let stated = 1;
        assert!(
            usize::from(FACES) * 2 > stated,
            "CONTROL: the faces' messages outnumber the stated buffers"
        );
        let (engine, rejoined) = subscribed(
            &sim,
            super::entity_tables::lowered(|l| {
                l.select_reassembly_chains(wz_session_core::limit_binding::Quota::at_most(stated))
            }),
            &stand_ins.iter().collect::<Vec<_>>(),
            &attached,
        );
        for nth in 1..=2 {
            for (face, stand_in) in (0..FACES).zip(&stand_ins) {
                stand_in.send(Command::Push("demo/in", message(face, nth)));
            }
        }
        let rows = 0..usize::from(FACES);
        let closed = || {
            rows.clone()
                .map(|row| paths(&engine, row).fragment_closed)
                .sum::<u32>()
        };
        sim.reads_until(&engine, "every message, or a close", || {
            let rejoined = rejoined.lock().unwrap();
            rejoined.whole.len() + rejoined.torn >= usize::from(FACES) * 2 || closed() > 0
        });
        let rejoined = rejoined.lock().unwrap();
        assert_eq!(rejoined.torn, 0, "a message reached the subscriber torn");
        for face in 0..FACES {
            let of: Vec<u8> = rejoined
                .whole
                .iter()
                .copied()
                .filter(|byte| byte >> 4 == face + 1)
                .collect();
            let sent = [message(face, 1)[0], message(face, 2)[0]];
            assert_eq!(of, sent, "face {face}'s, whole and in order");
        }
        for row in rows.clone() {
            let paths = paths(&engine, row);
            assert!(
                paths.fragment_in_place > 1,
                "CONTROL: face {row}'s messages crossed in fragments"
            );
            assert_eq!(
                (paths.fragment_closed, paths.fragment_held),
                (0, 0),
                "face {row}: no session closed and no fragment left unread for a buffer"
            );
        }
        assert_eq!(engine.faces_up(), usize::from(FACES), "every link stays up");
    });
}

/// Two links each send two reliable fragmented messages at once over a session that states two
/// chain buffers: each link rejoins its messages in a buffer of its own, so the two chains, however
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

    type Chains = <crate::ChainPolicy as ChainStore<crate::arena::LinkCellFlag>>::OwnChains;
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
        .growing_chains(
            #[cfg(feature = "reassembly-router")]
            false,
        )
        .expect("the allocator has the table's count");
    let mut faces: Vec<SessionFaceRejoin<Chains>> = (0..FACES)
        .map(|_| {
            SessionFaceRejoin::new(<crate::ChainPolicy as ChainStore<
                crate::arena::LinkCellFlag,
            >>::own_chains(&source))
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
        faces.iter().all(|face| face.holds(true, Priority::DEFAULT)),
        "each face holds its message's buffer"
    );
}
