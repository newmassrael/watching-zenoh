// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The reassembly Routers of a session whose read steps each face's pump itself: each face holds
//! one of its own and lends it where that face's pump alone looks for it, so the faces' chains
//! never meet, whichever threads read the faces. A build that joins groups keys each face's chains
//! by peer, as a group's face keys its members'; one that joins none keys them by channel alone.

use wz_session_core::WhatAmI;

#[cfg(not(feature = "grow-with-peers"))]
use super::sim::each_seed;
use super::sim::{Sim, SimEngine};
#[cfg(not(feature = "grow-with-peers"))]
use super::Command;
use super::{config_zid, CatchAll};
use crate::{CoopConfig, EngineHold};

/// The simulation's seed: the session here draws nothing it reads, so any seed is the run.
const SEED: u64 = 0xa6;

/// The session `config` opens on `sim`, its links' fragments rejoined in its faces' Routers
/// (`reassembly-router` on), which these tests are about.
fn routed(sim: &Sim, config: crate::tests::Stated) -> EngineHold<SimEngine> {
    let policy = super::in_routers(crate::engine::resolve_policy(&config));
    sim.open_under(config, policy)
}

/// A peer that dials the router stand-in, opened in the simulated world and not stepped past its
/// open: a build that takes faces beside the dial role's lays its face table out for the faces
/// its config allows, so the table holds the dial role's row and one row for each face it may
/// take beside it, each row's read slot made, as where the tables take their memory on use each
/// is at its first face.
fn peer(sim: &Sim) -> EngineHold<SimEngine> {
    let engine = routed(
        sim,
        sim.config().with(|config| CoopConfig {
            whatami: WhatAmI::Peer,
            zid: config_zid(0xa6),
            max_faces: 2,
            ..config
        }),
    );
    #[cfg(any(wz_on_use, wz_face_spans))]
    engine.make_every_face();
    engine
}

/// While a face lends its Router for a step, no other face's pump finds a Router lent where it
/// looks: a read that steps another face's pump on another thread meanwhile is lent that face's
/// Router, never this one. Turned red by a place the faces share (`DirectFace::init_at` handed the
/// session's place, as each face was before it had a cell of its own).
#[test]
fn a_faces_router_is_lent_where_its_own_pump_alone_looks() {
    let sim = Sim::new(SEED);
    let _router = sim.stand_in(CatchAll::None);
    let engine = peer(&sim);
    let rows = engine.direct_faces().0;
    assert!(
        rows >= 2,
        "CONTROL: the face table holds a row beside the dial role's"
    );
    for row in 0..rows {
        assert_eq!(
            engine.faces_lent_beside(row),
            Some(0),
            "another face's pump finds row {row}'s Router"
        );
    }
    assert_eq!(
        engine.faces_lent_beside(rows),
        None,
        "a row past the table lends nothing"
    );
}

/// Each face of the table answers the row it lies at, the row the open made it for, read with
/// nothing of the face held: the dial role's first, then each row beside it. Turned red by a face
/// that keeps no row of its own (`DirectFace::init_at` writing one row for every face).
#[test]
fn each_face_answers_the_row_it_lies_at() {
    let sim = Sim::new(SEED);
    let _router = sim.stand_in(CatchAll::None);
    let engine = peer(&sim);
    let rows = engine.direct_faces().0;
    assert!(
        rows >= 2,
        "CONTROL: the face table holds a row beside the dial role's"
    );
    assert_eq!(
        engine.face_rows(),
        (0..rows).map(Some).collect::<Vec<_>>(),
        "each face answers its own row"
    );
}

/// Each face's Router holds that face's chains alone, keyed by their channel: a fragment that
/// names another peer continues the chain open on its channel in the face's Router, while the chain
/// of the same channel in another face's Router stands apart; and a face's lost link ends every
/// chain of the face's Router, whatever peer it names, and none of another face's. Turned red by a
/// Router keyed by peer where each face holds its own in a build that joins no group
/// (`RouterPeers` chosen by `listen` again), or by Routers the faces share.
#[cfg(not(feature = "group"))]
#[test]
fn each_faces_router_keys_its_chains_by_channel_and_ends_them_alone() {
    use wz_session_core::extfragment::FragmentMarkers;
    use wz_session_core::qos::Priority;
    use wz_session_core::reassembly_dispatch::{Fragment, IngestOutcome};

    const DIAL_PEER: &[u8] = &[0x5a; 16];
    const TAKEN_PEER: &[u8] = &[0x5b; 16];
    let sim = Sim::new(SEED);
    let _router = sim.stand_in(CatchAll::None);
    let engine = peer(&sim);
    assert!(
        engine.direct_faces().0 >= 2,
        "CONTROL: the face table holds a row beside the dial role's"
    );
    // One fragment of the reliable channel's chain at `sn`, the last of it where `more` is 0,
    // naming `peer`, rejoined by the Router of the face at `row`.
    let ingest = |row: usize, peer: &'static [u8], sn: u64, more: u8, payload: &'static [u8]| {
        engine
            .with_face_chain_router(row, |router, now_ms| {
                let mut got = None;
                let outcome = router.ingest(
                    Fragment {
                        peer_key: peer,
                        reliable: true,
                        sn,
                        more,
                        payload,
                        priority: Priority::DEFAULT,
                        markers: FragmentMarkers::NONE,
                    },
                    wz_session_core::sn::mask_from_res(0x02),
                    now_ms,
                    |message| got = Some(message.to_vec()),
                );
                (outcome, got)
            })
            .expect("the row holds a face")
    };
    assert_eq!(ingest(0, DIAL_PEER, 1, 1, b"dial ").0, IngestOutcome::Begun);
    assert_eq!(
        ingest(1, TAKEN_PEER, 1, 1, b"taken ").0,
        IngestOutcome::Begun,
        "the same channel's chain begins in the other face's Router"
    );
    assert_eq!(
        ingest(1, DIAL_PEER, 2, 0, b"whole"),
        (IngestOutcome::Reassembled, Some(b"taken whole".to_vec())),
        "a fragment naming another peer continues the face's chain on its channel"
    );
    assert_eq!(
        ingest(1, TAKEN_PEER, 3, 1, b"again").0,
        IngestOutcome::Begun
    );
    assert_eq!(
        engine.with_face_chain_router(0, |router, _| router.abort_peer(DIAL_PEER)),
        Some(1),
        "the dial role's lost link ends its face's one chain"
    );
    assert_eq!(
        engine.with_face_chain_router(1, |router, _| router.active_chains()),
        Some(1),
        "the other face's chain stands"
    );
    assert_eq!(
        engine.with_face_chain_router(1, |router, _| router.abort_peer(DIAL_PEER)),
        Some(1),
        "a lost link ends every chain of its face's Router, whatever peer it names"
    );
}

/// In a build that joins groups each face's Router keys its chains by peer, as a group's face
/// keys its members': a fragment that names another peer begins a chain of its own on the same
/// channel in the face's Router, and a lost peer's chains end alone, while the chain of the same
/// channel in another face's Router stands apart. The CONTROL is the same channel's chain in the
/// other face's Router, which neither the dial role's peer nor its end reaches. Turned red by a
/// face's Router keyed by channel alone where a face may be a group's (`RouterPeers`), or by
/// Routers the faces share.
#[cfg(feature = "group")]
#[test]
fn each_faces_router_keys_its_chains_by_peer_where_a_face_may_be_a_groups() {
    use wz_session_core::extfragment::FragmentMarkers;
    use wz_session_core::qos::Priority;
    use wz_session_core::reassembly_dispatch::{Fragment, IngestOutcome};

    const DIAL_PEER: &[u8] = &[0x5a; 16];
    const TAKEN_PEER: &[u8] = &[0x5b; 16];
    let sim = Sim::new(SEED);
    let _router = sim.stand_in(CatchAll::None);
    let engine = peer(&sim);
    assert!(
        engine.direct_faces().0 >= 2,
        "CONTROL: the face table holds a row beside the dial role's"
    );
    // One fragment of the reliable channel's chain at `sn`, the last of it where `more` is 0,
    // naming `peer`, rejoined by the Router of the face at `row`.
    let ingest = |row: usize, peer: &'static [u8], sn: u64, more: u8, payload: &'static [u8]| {
        engine
            .with_face_chain_router(row, |router, now_ms| {
                let mut got = None;
                let outcome = router.ingest(
                    Fragment {
                        peer_key: peer,
                        reliable: true,
                        sn,
                        more,
                        payload,
                        priority: Priority::DEFAULT,
                        markers: FragmentMarkers::NONE,
                    },
                    wz_session_core::sn::mask_from_res(0x02),
                    now_ms,
                    |message| got = Some(message.to_vec()),
                );
                (outcome, got)
            })
            .expect("the row holds a face")
    };
    // At most two chains are open at once: the session's chain buffers, which its faces share,
    // are one for each channel of one peer.
    assert_eq!(
        ingest(1, TAKEN_PEER, 1, 1, b"taken ").0,
        IngestOutcome::Begun
    );
    assert_eq!(
        ingest(1, DIAL_PEER, 1, 1, b"other ").0,
        IngestOutcome::Begun,
        "a fragment naming another peer begins its own chain on the channel"
    );
    assert_eq!(
        ingest(1, TAKEN_PEER, 2, 0, b"whole"),
        (IngestOutcome::Reassembled, Some(b"taken whole".to_vec())),
        "each peer's chain continues apart"
    );
    assert_eq!(
        ingest(0, DIAL_PEER, 1, 1, b"dial ").0,
        IngestOutcome::Begun,
        "CONTROL: the same channel's chain begins in the dial role's Router"
    );
    assert_eq!(
        engine.with_face_chain_router(1, |router, _| router.abort_peer(DIAL_PEER)),
        Some(1),
        "a lost peer ends its own chain in the face's Router"
    );
    assert_eq!(
        engine.with_face_chain_router(0, |router, _| router.active_chains()),
        Some(1),
        "CONTROL: the dial role's chain stands"
    );
}

// The tests below hold the faces' chains to a pool the session counts, of one buffer. Where
// chains grow (`grow-with-peers`) no count of the session's bounds them
// (`TransportRows::growing_chains`), so a pool of one is a form those builds do not have; theirs
// is held by `face_rejoin::a_growing_session_rejoins_a_first_fragment_of_each_of_four_faces`.

/// The first stand-in's two messages and the second's: each longer than a stand-in's batch, so
/// each crosses as a chain of fragments, within the session's bound on a rejoined message, and each
/// told apart by its bytes.
#[cfg(not(feature = "grow-with-peers"))]
static FIRST_ONE: [u8; 2_500] = [0x11; 2_500];
#[cfg(not(feature = "grow-with-peers"))]
static FIRST_TWO: [u8; 2_500] = [0x12; 2_500];
#[cfg(not(feature = "grow-with-peers"))]
static SECOND_ONE: [u8; 2_500] = [0x21; 2_500];
#[cfg(not(feature = "grow-with-peers"))]
static SECOND_TWO: [u8; 2_500] = [0x22; 2_500];

/// Where the second stand-in listens, which the session attaches a face to.
#[cfg(not(feature = "grow-with-peers"))]
const SECOND_AT: std::net::SocketAddr = std::net::SocketAddr::new(
    std::net::IpAddr::V4(std::net::Ipv4Addr::new(10, 0, 0, 4)),
    7447,
);

/// What a subscriber of the two faces' messages was handed: the first byte of each sample whose
/// payload is one message whole, in the order handed, and how many were handed torn.
#[cfg(not(feature = "grow-with-peers"))]
#[derive(Default)]
struct Rejoined {
    whole: Vec<u8>,
    torn: usize,
}

/// A session of `sim` under `limits` with two faces, the dial role's to the first stand-in and
/// one attached to the second, and a subscriber on `demo/in` both stand-ins have seen declared:
/// the stand-ins, the session and what the subscriber was handed.
#[cfg(not(feature = "grow-with-peers"))]
fn two_faces(
    sim: &Sim,
    limits: wz_session_core::limits::SessionLimits,
) -> (
    super::sim::StandIn,
    super::sim::StandIn,
    EngineHold<SimEngine>,
    std::sync::Arc<std::sync::Mutex<Rejoined>>,
) {
    use std::sync::{Arc, Mutex};
    use wz_capi_port::{SubscriberSink, WireKey};
    use wz_session_core::locality::Locality;
    use wz_session_core::sink::SampleRef;

    let first = sim.stand_in(CatchAll::None);
    let second = sim.stand_in_as(SECOND_AT, 0xc6, CatchAll::None);
    let engine = routed(
        sim,
        sim.config()
            .with(|config| CoopConfig {
                max_faces: 2,
                ..config
            })
            .under(limits),
    );
    engine
        .attach_face(&format!("udp/{SECOND_AT}"))
        .expect("the second stand-in is dialled");
    sim.steps_until(&engine, 0, "both faces to be up", || engine.faces_up() == 2);
    let rejoined = Arc::new(Mutex::new(Rejoined::default()));
    let declares = |router: &super::sim::StandIn| router.seen(|s| s.declares);
    let before = (declares(&first), declares(&second));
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
    sim.reads_until(&engine, "both stand-ins to see the subscriber", || {
        declares(&first) > before.0 && declares(&second) > before.1
    });
    (first, second, engine, rejoined)
}

/// The chains each face's Router refused a buffer to, the dial role's and the attached face's.
#[cfg(not(feature = "grow-with-peers"))]
fn refused(engine: &SimEngine) -> (Option<u64>, Option<u64>) {
    let of = |row| engine.with_face_chain_router(row, |router, _| router.staging().refused());
    (of(0), of(1))
}

/// Two faces each send two reliable fragmented messages at once over a session whose pool holds
/// one chain buffer: every message reaches the subscriber whole, each face's in the order it was
/// sent, and no chain is refused a buffer. A reliable fragment that finds the pool empty is left
/// unread where its link keeps it, and read once the other face's chain gives the buffer back.
/// The CONTROL is a fragment held for that (`RxPathCounts::fragment_held`): the pool of one is
/// contended. Turned red by a reliable
/// start that is refused rather than left unread (`reliable_start_waits` of the drive), which
/// loses a message and counts the refusal; and, where the session keeps its own entries in the
/// reader's seat, by a wait that names no entry of a face waiting for the pool's buffer
/// (`row_wait` passing over a link that `waits_for_buffer`), which never finds the rest of its
/// message.
#[cfg(not(feature = "grow-with-peers"))]
#[test]
fn two_faces_rejoin_every_reliable_message_over_a_pool_of_one() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (first, second, engine, rejoined) = two_faces(
            &sim,
            super::entity_tables::lowered(|l| {
                l.select_reassembly_chains(wz_session_core::limit_binding::Quota::at_most(1))
            }),
        );
        assert_eq!(
            engine.with_face_chain_router(0, |router, _| router.staging_available()),
            Some(1),
            "CONTROL: a pool of one"
        );
        first.send(Command::Push("demo/in", &FIRST_ONE));
        second.send(Command::Push("demo/in", &SECOND_ONE));
        first.send(Command::Push("demo/in", &FIRST_TWO));
        second.send(Command::Push("demo/in", &SECOND_TWO));
        sim.reads_until(&engine, "the four messages", || {
            let rejoined = rejoined.lock().unwrap();
            rejoined.whole.len() + rejoined.torn >= 4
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
        assert_eq!(of(1), [0x11, 0x12], "the first face's, whole and in order");
        assert_eq!(of(2), [0x21, 0x22], "the second face's, whole and in order");
        assert_eq!(refused(&engine), (Some(0), Some(0)), "no chain was refused");
        let held = |row| {
            engine
                .face_rx_paths(row)
                .map_or(0, |paths| paths.fragment_held)
        };
        assert!(
            held(0) + held(1) > 0,
            "CONTROL: a face was held for the pool's buffer"
        );
    });
}

/// Over links that keep no datagram, a reliable fragment that finds the pool's one buffer held
/// cannot be left unread: the session of its face is closed before its SN is judged, and the
/// other face's message reaches the subscriber whole. Nothing is refused a buffer and nothing is
/// handed torn, so no reliable message is lost while its link goes on. Turned red by a reliable
/// start on such a link that is ingested and refused (`drive::fragment_in_place` without its
/// close), which counts a refusal and keeps both faces up.
#[cfg(not(feature = "grow-with-peers"))]
#[test]
fn a_reliable_start_on_a_link_that_keeps_nothing_closes_its_session_rather_than_lose_it() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (first, second, engine, rejoined) = two_faces(
            &sim,
            super::entity_tables::lowered(|l| {
                l.select_reassembly_chains(wz_session_core::limit_binding::Quota::at_most(1))
            }),
        );
        sim.links_keep_nothing();
        first.send(Command::Push("demo/in", &FIRST_ONE));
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
        sim.reads_until(&engine, "a face to close, or both messages", || {
            closed() > 0 || rejoined.lock().unwrap().whole.len() >= 2
        });
        assert_eq!(
            closed(),
            1,
            "one face's session closed at the start it could not hold"
        );
        sim.reads_until(&engine, "the other face's message", || {
            !rejoined.lock().unwrap().whole.is_empty()
        });
        sim.steps_with_time(&engine, 10, "the closed face's link to end", || {
            engine.faces_up() < 2
        });
        let rejoined = rejoined.lock().unwrap();
        assert_eq!(rejoined.torn, 0, "a message reached the subscriber torn");
        assert_eq!(rejoined.whole.len(), 1, "the other face's message, whole");
        assert_eq!(
            refused(&engine),
            (Some(0), Some(0)),
            "no reliable start was refused a buffer"
        );
    });
}

/// Two faces each send a best-effort fragmented message at once over a session whose pool holds
/// one chain buffer: the face whose first fragment finds the buffer held drops its message and its
/// staging counts the refusal, while the other's message reaches the subscriber whole. A
/// best-effort message is the channel's to lose, so nothing is held back for it. With
/// `transport-stats` the session counts the drop in its received drops, and the count stays once
/// the face that dropped it is gone. Turned red by a best-effort start held as a reliable one is,
/// a refusal its staging does not count, or a drop counted by the face alone
/// (`DirectSink::hand`).
#[cfg(not(feature = "grow-with-peers"))]
#[test]
fn a_best_effort_message_that_finds_the_pool_held_is_dropped_and_counted() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (first, second, engine, rejoined) = two_faces(
            &sim,
            super::entity_tables::lowered(|l| {
                l.select_reassembly_chains(wz_session_core::limit_binding::Quota::at_most(1))
            }),
        );
        first.send(Command::PushBestEffort("demo/in", &FIRST_ONE));
        second.send(Command::PushBestEffort("demo/in", &SECOND_ONE));
        sim.reads_until(&engine, "a refusal or both messages", || {
            let (one, two) = refused(&engine);
            one.unwrap_or(0) + two.unwrap_or(0) > 0 || rejoined.lock().unwrap().whole.len() >= 2
        });
        sim.rest(&engine);
        let (one, two) = refused(&engine);
        let refusals = one.unwrap_or(0) + two.unwrap_or(0);
        let rejoined = rejoined.lock().unwrap();
        assert_eq!(rejoined.torn, 0, "a message reached the subscriber torn");
        assert_eq!(
            (refusals, rejoined.whole.len()),
            (1, 1),
            "one message dropped and counted, the other whole"
        );
        drop(rejoined);
        #[cfg(feature = "transport-stats")]
        {
            assert_eq!(
                engine.transport_stats().rx.n_dropped,
                1,
                "the session counts the dropped message"
            );
            // The face whose message was dropped goes; what the session counted stays.
            let dropping = if one.unwrap_or(0) > 0 {
                &first
            } else {
                &second
            };
            dropping.send(Command::Close);
            sim.reads_until(&engine, "the dropping face to go", || engine.faces_up() < 2);
            assert_eq!(
                engine.transport_stats().rx.n_dropped,
                1,
                "the count outlives the face that dropped the message"
            );
        }
        #[cfg(not(feature = "transport-stats"))]
        let _ = (first, second);
    });
}
