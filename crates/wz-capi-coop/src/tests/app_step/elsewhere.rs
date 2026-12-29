// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a thread that does not drive a session sends on its links over the program's transport: it
//! may not call the program, so the link holds the frame, as much as a batch takes of them, and the
//! drive thread's next step writes them, whether it read something of the link's or not.

use wz_session_core::qos::CongestionControl;

use super::*;

/// Where a peer's links are of streams and of datagrams.
const STREAM_AT: &str = AT;
#[cfg(feature = "udp-listen")]
const DATAGRAMS_AT: &str = "udp/192.0.2.9:7447";

/// Where the sessions meet, each way of this build.
const EACH: &[&str] = &[
    STREAM_AT,
    #[cfg(feature = "udp-listen")]
    DATAGRAMS_AT,
];

const BOTH: [CongestionControl; 2] = [CongestionControl::Block, CongestionControl::Drop];

/// The session reported on at `at`, `peers` peers beside it, and what each of the sessions hears,
/// that one first.
fn world(at: &'static str, peers: usize) -> (World, Vec<Arc<Mutex<Vec<u8>>>>) {
    let mut world = World::listening(
        at,
        peers,
        client_config().limits,
        SessionPolicy::defaults(),
        true,
        None,
        READ_MS,
    );
    for _ in 0..peers {
        world.joins(None);
    }
    let engines = core::iter::once(&world.subject).chain(&world.peers);
    let heard = engines.map(|session| hears(&session.engine)).collect();
    world.settles("the declarations to cross", |_| true);
    (world, heard)
}

/// Put `payload` under `congestion` from a thread that does not drive the session reported on:
/// whether a link took it.
fn puts(world: &World, congestion: CongestionControl, payload: &[u8]) -> bool {
    let options = PublishOptions::put()
        .with_locality(Locality::Remote)
        .with_congestion_control(congestion);
    let engine = &world.subject.engine;
    elsewhere(|| engine.publish_on_wire_all(KEY, &WireKey::literal(), payload, &options)).is_ok()
}

fn lost(world: &World) -> usize {
    let counts = world.subject.engine.session_link_counts();
    usize::try_from(counts.messages_lost_this_life).expect("a count of these puts")
}

/// A put another thread makes leaves in the session's next step though the peer sent something
/// before every step, over a stream and over datagrams. CONTROL: nothing is written before that
/// step, and the step hands out what the peer sent. Turned red by a step that writes what its link
/// owes only where it read nothing (`Session::step_front`).
#[test]
fn a_put_held_for_the_drive_thread_leaves_in_a_step_that_reads() {
    for at in EACH {
        for congestion in BOTH {
            let (world, heard) = world(at, 1);
            for round in 0..12_u8 {
                let case = format!("{at}, {congestion:?}, put {round}");
                world.peers[0].put(&[round]);
                let _ = world.peers[0].step();
                assert!(puts(&world, congestion, &[round]), "{case}");
                let _ = world.peers[0].step();
                assert_eq!(heard[1].lock().unwrap().len(), usize::from(round), "{case}");
                let _ = world.subject.step();
                assert_eq!(heard[0].lock().unwrap().last(), Some(&round), "{case}");
                let _ = world.peers[0].step();
                assert_eq!(heard[1].lock().unwrap().last(), Some(&round), "{case}");
            }
            assert_eq!(lost(&world), 0, "{at}, {congestion:?}");
        }
    }
}

/// Puts another thread makes between two steps are held one behind another while the link's ring has
/// room for them, a batch of it, and leave whole and in their order in the next step; those past it
/// are refused and counted, and none of them is heard. CONTROL: the ring does fill. Turned red by a
/// link that holds one frame whatever its length (`Book::place`).
#[test]
fn puts_held_for_the_drive_thread_fill_a_batch_and_leave_in_their_order() {
    for congestion in BOTH {
        let (world, heard) = world(STREAM_AT, 1);
        for round in 0..3 {
            let case = format!("{congestion:?}, round {round}");
            heard[1].lock().unwrap().clear();
            let before = lost(&world);
            let took: Vec<bool> = (0..100_u8)
                .map(|nth| puts(&world, congestion, &[nth; 100]))
                .collect();
            let held = took.iter().take_while(|took| **took).count();
            assert!(held >= 10, "{case}: {held} held of a batch");
            assert!(held < took.len(), "CONTROL: {case}: the ring fills");
            assert!(!took[held..].contains(&true), "{case}: {took:?}");
            world.settles("what the link held", |_| true);
            let whole: Vec<u8> = (0..100).take(held).collect();
            assert_eq!(*heard[1].lock().unwrap(), whole, "{case}");
            let refused = if congestion == CongestionControl::Drop {
                took.len() - held
            } else {
                0
            };
            assert_eq!(lost(&world) - before, refused, "{case}");
        }
    }
}

/// A put a millisecond from another thread, a thousand of them, with a step every five milliseconds
/// and something from the peer in each: every one is taken and heard, in order. Turned red as either
/// of the tests above is.
#[test]
fn a_thousand_puts_a_millisecond_apart_all_leave() {
    for congestion in BOTH {
        let (world, heard) = world(STREAM_AT, 1);
        for nth in 0..1_000_u32 {
            world.clock.advance_ms(1);
            let mark = (nth % 251) as u8;
            assert!(
                puts(&world, congestion, &[mark; 40]),
                "{congestion:?} {nth}"
            );
            if nth % 5 == 4 {
                world.peers[0].put(&[mark]);
                let _ = world.peers[0].step();
                let _ = world.subject.step();
                let _ = world.peers[0].step();
            }
        }
        world.settles("the last of them", |_| true);
        let whole: Vec<u8> = (0..1_000_u32).map(|nth| (nth % 251) as u8).collect();
        assert_eq!(*heard[1].lock().unwrap(), whole, "{congestion:?}");
        assert_eq!(heard[0].lock().unwrap().len(), 200, "CONTROL: the peer's");
        assert_eq!(lost(&world), 0, "{congestion:?}");
    }
}

/// Beside another peer, each link holds the puts of another thread and both leave in the one step.
#[test]
fn puts_held_for_the_drive_thread_leave_on_every_link() {
    for congestion in BOTH {
        let (world, heard) = world(STREAM_AT, 2);
        for round in 0..12_u8 {
            for peer in &world.peers {
                peer.put(&[round]);
                let _ = peer.step();
            }
            for nth in 0..3 {
                let case = format!("{congestion:?}, put {round}.{nth}");
                assert!(puts(&world, congestion, &[round; 100]), "{case}");
            }
            let _ = world.subject.step();
            for (peer, heard) in world.peers.iter().zip(&heard[1..]) {
                let _ = peer.step();
                let heard = heard.lock().unwrap();
                assert_eq!(heard.len(), 3 * usize::from(round + 1), "{congestion:?}");
                assert_eq!(heard.last(), Some(&round), "{congestion:?}");
            }
        }
        assert_eq!(lost(&world), 0, "{congestion:?}");
    }
}
