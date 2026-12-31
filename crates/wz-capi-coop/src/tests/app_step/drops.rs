// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a put of a session its program drives answers, and what its links count, where the
//! program's stack of a link is full: a put that may be dropped is sent where a link took it and told
//! dropped where none did, whatever the session's mode, as the program is the one to make it again,
//! and each link that did not take it counts it. The clock stands still under a session its program drives, so a put that waited
//! would end no test here.

use wz_capi_port::FanoutError;
use wz_session_core::policy::HeldPublishDrop;
use wz_session_core::qos::CongestionControl;

use super::*;

/// More puts than a full link keeps, each told by its first byte.
const PUTS: u8 = 200;

/// The bytes of each put, which one frame carries.
const PUT: usize = 1_000;

/// The session reported on under `value` of `held-publish-drop` and `peers` peers that dialled it,
/// with what each of them hears.
fn world(value: HeldPublishDrop, peers: usize) -> (World, Vec<Arc<Mutex<Vec<u8>>>>) {
    let mut policy = SessionPolicy::defaults();
    policy
        .select_held_publish_drop(value)
        .expect("the test build's domain holds every value");
    hearing(World::new(peers, client_config().limits, policy, true))
}

/// `world`, with what each of its peers hears.
fn hearing(world: World) -> (World, Vec<Arc<Mutex<Vec<u8>>>>) {
    let heard = world.peers.iter().map(|peer| hears(&peer.engine)).collect();
    world.settles("the declarations to cross", |_| true);
    (world, heard)
}

/// The link of the session reported on to the peer `at`.
fn link_to(world: &World, at: usize) -> LinkHandle {
    let far = world.net.far.lock().unwrap();
    far.iter()
        .find(|((of, _), (to, _))| *of == SUBJECT && *to == SUBJECT + 1 + at)
        .map(|((_, link), _)| *link)
        .expect("the peer's link")
}

/// Have the program's stack take no write of the links to `peers`.
fn fill(world: &World, peers: &[usize]) {
    let links = peers.iter().map(|at| (SUBJECT, link_to(world, *at)));
    world.net.full.lock().unwrap().extend(links);
}

/// Have the program's stack take the writes of every link again, and say so.
fn empty(world: &World) {
    let full = core::mem::take(&mut *world.net.full.lock().unwrap());
    for (session, link) in full {
        let _ = world
            .net
            .transport(session)
            .event(link, ProgramEvent::Writable);
    }
}

/// How a put of the scene below is made.
#[cfg(all(
    feature = "group",
    feature = "multicast-beside-unicast",
    wz_face_places
))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Way {
    /// By a program that steps the session.
    Stepped,
    /// By a program whose session the library drives, which waits for the room.
    Waited,
    /// In a callback of such a session, on its reader, which waits for none.
    InACallback,
}

/// [`PUTS`] puts under `congestion` made in a callback of the session reported on, each on hearing a
/// put of the first peer, every session stepped after each: what each answered.
#[cfg(all(
    feature = "group",
    feature = "multicast-beside-unicast",
    wz_face_places
))]
fn puts_in_a_callback(
    world: &World,
    congestion: CongestionControl,
) -> Vec<Result<usize, FanoutError>> {
    const ASKED_ON: &str = "demo/ask";
    let said: Arc<Mutex<Vec<Result<usize, FanoutError>>>> = Arc::default();
    let into = Arc::clone(&said);
    let engine = &world.subject.engine;
    let session = core::ptr::from_ref(&**engine) as usize;
    engine
        .declare_entity_on_wire(
            ASKED_ON,
            WireKey::literal(),
            None,
            wz_capi_port::ListenerAsk::subscriber(
                Locality::Any,
                SubscriberSink::shared(move |sample: &SampleRef<'_>| {
                    // SAFETY: the session outlives its callbacks, and is stepped by this test alone.
                    let session = unsafe { &*(session as *const Engine) };
                    let at = sample.payload.first().copied().unwrap_or(0);
                    into.lock().unwrap().push(
                        session.publish_on_wire_all(
                            KEY,
                            &WireKey::literal(),
                            &[at; PUT],
                            &PublishOptions::put()
                                .with_locality(Locality::Remote)
                                .with_congestion_control(congestion),
                        ),
                    );
                }),
            ),
        )
        .expect("the session declares the subscriber");
    let remote = PublishOptions::put().with_locality(Locality::Remote);
    for at in 0..PUTS {
        world.peers[0]
            .engine
            .publish_on_wire_all(ASKED_ON, &WireKey::literal(), &[at], &remote)
            .expect("the peer's put");
        world.settles("the put in the callback", |_| {
            said.lock().unwrap().len() > usize::from(at)
        });
    }
    let said = said.lock().unwrap();
    said.clone()
}

/// [`PUTS`] puts under `congestion`, every session stepped after each: what each answered.
fn puts(world: &World, congestion: CongestionControl) -> Vec<Result<usize, FanoutError>> {
    let options = PublishOptions::put()
        .with_locality(Locality::Remote)
        .with_congestion_control(congestion);
    (0..PUTS)
        .map(|at| {
            let sent = world.subject.engine.publish_on_wire_all(
                KEY,
                &WireKey::literal(),
                &[at; PUT],
                &options,
            );
            world.settles("the put to be read", |_| true);
            sent
        })
        .collect()
}

fn lost(world: &World) -> usize {
    let counts = world.subject.engine.session_link_counts();
    usize::try_from(counts.messages_lost_this_life).expect("a count of these puts")
}

/// Beside a peer whose link is full, each droppable put another peer took answers as sent, reaches
/// that one, and is counted lost where the full link kept none of it, under either value of
/// `held-publish-drop`: no send of the session waits for the room that `every-face` drops a put
/// behind. What the full link kept its peer hears once the link takes writes again. Turned red by a
/// put answered as dropped that a peer hears, or by one a link lost and does not count.
#[test]
fn a_droppable_put_a_peer_took_is_sent_and_lost_on_the_full_link_alone() {
    for value in [HeldPublishDrop::HeldFaces, HeldPublishDrop::EveryFace] {
        is_sent_where_one_link_took_it(world(value, 2), &format!("{value:?}"));
    }
}

/// Every droppable put of `world`, whose second link is full, is answered as sent, heard by the first
/// peer, and counted lost where the second link kept none of it.
fn is_sent_where_one_link_took_it((world, heard): (World, Vec<Arc<Mutex<Vec<u8>>>>), case: &str) {
    fill(&world, &[1]);
    let said = puts(&world, CongestionControl::Drop);
    assert!(said.iter().all(Result::is_ok), "{case}: {said:?}");
    let every: Vec<u8> = (0..PUTS).collect();
    assert_eq!(*heard[0].lock().unwrap(), every, "{case}");
    let lost_there = lost(&world);
    assert_ne!(lost_there, 0, "CONTROL: {case}: the link is full");
    empty(&world);
    world.settles("what the full link kept", |_| true);
    let kept = every.len() - lost_there;
    assert_eq!(*heard[1].lock().unwrap(), every[..kept], "{case}");
    assert_eq!(lost(&world), lost_there, "{case}");
}

/// A put of a node its program drives, which its router sends, is answered and counted as one of a
/// session that is none: told dropped where no link took it, whatever `peer-drop-told` says, and sent
/// where one did. Turned red by a droppable put the node's router offers to no face apart, which is
/// answered as sent whatever became of it (`Session::route_own_put`).
#[cfg(feature = "router")]
#[test]
fn a_droppable_put_of_a_node_its_program_drives_is_told_as_any_other() {
    let node = |peers| hearing(World::of_a_node(peers, SessionPolicy::defaults()));
    is_sent_where_one_link_took_it(node(2), "a node");
    for peers in [1, 2] {
        is_told_where_no_link_took_it(node(peers), &format!("a node, {peers} links"));
    }
}

/// A droppable put no link took is told dropped at once to the program, a peer as this one is or not,
/// and heard by no peer, and each link counts it, one link or two. Turned red by a refusal no link
/// counts, by one answered as sent as a peer's the library drives is
/// (`Session::goes_on_past_a_drop`), or by one a peer hears.
#[test]
fn a_droppable_put_no_link_took_is_told_and_counted_on_each() {
    for (value, peers) in [
        (HeldPublishDrop::HeldFaces, 1),
        (HeldPublishDrop::HeldFaces, 2),
        (HeldPublishDrop::EveryFace, 2),
    ] {
        let case = format!("{value:?}, {peers} links");
        is_told_where_no_link_took_it(world(value, peers), &case);
    }
}

/// Every droppable put of `world` that its links, all full, took none of is told dropped, heard by no
/// peer and counted on each.
fn is_told_where_no_link_took_it((world, heard): (World, Vec<Arc<Mutex<Vec<u8>>>>), case: &str) {
    fill(&world, &(0..heard.len()).collect::<Vec<_>>());
    let said = puts(&world, CongestionControl::Drop);
    let told: Vec<u8> = (0..PUTS)
        .zip(&said)
        .filter(|(_, said)| said.is_err())
        .map(|(at, said)| {
            assert_eq!(*said, Err(FanoutError::HeldConduit), "{case}");
            at
        })
        .collect();
    assert!(!told.is_empty(), "CONTROL: {case}: no link has room");
    let lost_there = lost(&world);
    empty(&world);
    world.settles("what the links kept", |_| true);
    let mut unheard = 0;
    for heard in &heard {
        let heard = heard.lock().unwrap();
        assert!(told.iter().all(|at| !heard.contains(at)), "{case}");
        unheard += usize::from(PUTS) - heard.len();
    }
    assert_eq!(lost_there, unheard, "{case}");
}

/// A blocking put that found a link full is refused at once: beside another peer that took it each
/// full link counts it lost, as it does in a session the library drives, and where no link took it
/// none counts it, as its program is the one to make it again. Turned red by a put its caller is told
/// some peer took and that the full link does not count, or by one no link took that is counted.
#[test]
fn a_blocking_put_is_refused_and_counted_where_another_link_took_it() {
    for (full, told) in [
        (&[1][..], FanoutError::TookInPart),
        (&[0, 1][..], FanoutError::NoRoom),
    ] {
        let (world, heard) = world(HeldPublishDrop::HeldFaces, 2);
        fill(&world, full);
        let said = puts(&world, CongestionControl::Block);
        let refused = said.iter().filter(|said| said.is_err()).count();
        assert_ne!(refused, 0, "CONTROL: {full:?}: a link is full");
        assert!(
            said.iter().all(|said| said.is_ok() || *said == Err(told)),
            "{full:?}: {said:?}"
        );
        let lost_there = lost(&world);
        empty(&world);
        world.settles("what the full links kept", |_| true);
        let unheard = |at: usize| usize::from(PUTS) - heard[at].lock().unwrap().len();
        assert_eq!(unheard(1), refused, "{full:?}");
        if told == FanoutError::TookInPart {
            assert_eq!(unheard(0), 0, "{full:?}");
            assert_eq!(lost_there, refused, "{full:?}");
        } else {
            assert_eq!(unheard(0), refused, "{full:?}");
            assert_eq!(lost_there, 0, "{full:?}");
        }
    }
}

/// The close of a session its program drives offers each link what it holds once and waits for
/// nothing, whether the program's stack has room or takes no write: neither for room nor for the
/// peer's end, which come of the program's own calls after the close alone. Each put a full link kept
/// is counted lost there. The CONTROL is that the full link kept one. Turned red by a close that waits
/// out its links' time (`Session::drain_links`), or by a kept put it lets go of uncounted.
#[test]
fn a_close_waits_for_nothing_of_the_transport_and_counts_what_it_leaves() {
    for full in [false, true] {
        let (world, _heard) = world(HeldPublishDrop::HeldFaces, 1);
        if full {
            fill(&world, &[0]);
        }
        let said = puts(&world, CongestionControl::Drop);
        let took = said.iter().filter(|said| said.is_ok()).count();
        assert_ne!(took, 0, "CONTROL: full {full}: the link holds a put");
        let before = lost(&world);
        // On one thread a peer open beside the session has its link left to its own steps.
        #[cfg(not(feature = "threads"))]
        wz_capi_port::SessionDrive::close(&*world.peers[0].engine);
        let engine = &world.subject.engine;
        let counted = Arc::new(std::sync::OnceLock::new());
        let into = Arc::clone(&counted);
        let count = move |session: &dyn std::any::Any| {
            let session = session.downcast_ref::<Engine>().expect("the session");
            let _ = into.set(session.link_counts_as_closed().messages_lost_this_life);
        };
        engine.takes.close_window.set(Box::new(count));
        wz_capi_port::SessionDrive::close(&**engine);
        let waits = [&engine.takes.drain_waits, &engine.takes.read_out_waits]
            .map(|waits| waits.load(Ordering::Relaxed));
        assert_eq!(waits, [0; 2], "full {full}: waits for room, for the peer");
        let left = if full { took } else { 0 };
        let after = *counted.get().expect("the close drained the links");
        assert_eq!(after, (before + left) as u64, "full {full}");
    }
}

/// A put that finds a link of the session's, or the group beside it, full is counted as one that finds
/// one of two links full is, whichever of the two had no room: one that may be dropped by each that did
/// not take it, and one that may not by the one that did not where the other did, and by none where
/// neither did, whoever drives the session and in a callback of it. CONTROL: the full ones kept some of the puts and refused others, and where both are full
/// some no one took. Turned red by a group or a link that counts a blocking put no link took, or that counts
/// none another beside it took (`Session::count_groups_refused`, `Session::legs_until_room`).
#[cfg(all(
    feature = "group",
    feature = "multicast-beside-unicast",
    wz_face_places
))]
#[test]
fn a_put_beside_a_full_group_is_counted_there_as_on_a_full_link() {
    use wz_capi_port::group::{GroupDeclarations, GroupJoin};

    use crate::tests::group_stack::{profile, GROUP};

    let join = || GroupJoin {
        endpoint: GROUP.to_owned(),
        profile: profile(),
        is_shm: false,
        declarations: GroupDeclarations::Entities,
        slot: wz_session_core::link_restriction::LinkSlot::group(0),
        loopback: None,
    };
    let ways = [Way::Stepped, Way::Waited, Way::InACallback];
    let classes = [CongestionControl::Drop, CongestionControl::Block];
    for (way, congestion) in ways
        .into_iter()
        .flat_map(|way| classes.map(|class| (way, class)))
    {
        for [group_full, link_full] in [[true, false], [false, true], [true, true]] {
            let case = format!("{way:?}, {congestion:?}, group {group_full}, link {link_full}");
            let sim = Sim::new(SEED);
            let net = Arc::new(Net::default());
            let config = client_config()
                .with(|config| CoopConfig {
                    whatami: WhatAmI::Peer,
                    max_faces: 2,
                    // Every put's whole wait on a full link passes under the lease the peer reads.
                    lease_ms: 600_000,
                    tx_queue: wz_session_core::session_init_params::TxQueueConf {
                        wait_before_drop_us: 100,
                        wait_before_close_us: 1_000,
                        ..config.tx_queue
                    },
                    ..config
                })
                .asking(|asks| crate::OpenAsks {
                    zid: config_zid(0xa0),
                    ..asks
                })
                .joining(vec![join()])
                .listen([AT]);
            // A wait for room on a full link ends as its looks find the time gone: the program's
            // transport waits on the host's clock and not on the world's.
            if way != Way::Stepped {
                sim.move_clock_as_read();
            }
            let word: fn() -> usize = this_thread;
            let program = (way == Way::Stepped).then_some(word);
            let policy = SessionPolicy::defaults();
            let subject = Driven::driven_by(&net, &sim, config, policy, true, program);
            let mut world = World {
                at: AT,
                net,
                subject,
                peers: Vec::new(),
                peer_limits: client_config().limits,
                clock: sim.clock(),
                sim,
            };
            world.joins(None);
            let heard = hears(&world.peers[0].engine);
            world.settles("the declaration to cross", |_| true);
            let group = world.net.link_by_hand(SUBJECT);
            let first = world.net.by_hand(SUBJECT, group).len();
            let before = lost(&world);
            if group_full {
                world.net.full.lock().unwrap().push((SUBJECT, group));
            }
            if link_full {
                fill(&world, &[0]);
            }
            let said = match way {
                Way::InACallback => puts_in_a_callback(&world, congestion),
                _ => puts(&world, congestion),
            };
            let counted = lost(&world) - before;
            empty(&world);
            world.settles("what the full ones kept", |_| true);
            let mut bytes = [0; 256];
            for byte in &world.net.by_hand(SUBJECT, group)[first..] {
                bytes[usize::from(*byte)] += 1;
            }
            let group_took = (0..PUTS).filter(|at| bytes[usize::from(*at)] >= PUT);
            let took = [group_took.count(), heard.lock().unwrap().len()];
            let missed = took.map(|took| usize::from(PUTS) - took);
            assert_eq!(
                missed.map(|missed| missed != 0),
                [group_full, link_full],
                "CONTROL: {case}: {missed:?}"
            );
            let missed: usize = missed.iter().sum();
            if congestion == CongestionControl::Block {
                let in_part = Err(FanoutError::TookInPart);
                let told = said.iter().filter(|said| **said == in_part).count();
                let neither = said.iter().filter(|said| said.is_err()).count() - told;
                assert_eq!(neither != 0, group_full && link_full, "CONTROL: {case}");
                assert_eq!(told, counted, "{case}");
                assert_eq!(counted, missed - 2 * neither, "{case}");
            } else {
                assert_eq!(counted, missed, "{case}");
            }
        }
    }
}
