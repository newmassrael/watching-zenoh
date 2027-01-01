// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A put past one frame made amid the declarations a link is told as it comes up is kept in the
//! link's store until their end left (`Session::keep_put`): its caller is answered at once and waits
//! for nothing, whether the program's steps drive the session or not and whether the put may be
//! dropped or not, and every put after it stands behind it. What the store has no room for is as a put
//! the link has none for. What is kept as the link ends, or as a close finds no room for it, is
//! counted lost.

use super::*;

/// A payload past one frame that a stand-in rejoins.
const BIG: usize = LONG;

/// Every way a put is made: whether the program's steps drive the session, and its congestion control.
const WAYS: [(bool, CongestionControl); 4] = [
    (cfg!(feature = "app-transport"), CongestionControl::Block),
    (cfg!(feature = "app-transport"), CongestionControl::Drop),
    (false, CongestionControl::Block),
    (false, CongestionControl::Drop),
];

/// The scene, whose session the program's steps drive where `driven`.
fn world(seed: u64, scheme: &str, driven: bool, scene: Scene) -> Late<SimIpLinks> {
    let world = Late::over(scheme, seed, scene, |sim, config| sim.open_ip(config));
    if driven {
        world.engine.driven_by_program();
    }
    world
}

/// The payload of put `n`, `len` bytes that no other put's are.
fn numbered(n: usize, len: usize) -> Vec<u8> {
    let mut bytes = payload(len);
    bytes[0] = n as u8;
    bytes
}

/// How many messages the session counts lost.
#[cfg(feature = "link-facts")]
fn lost_of(engine: &Session<SimIpLinks, SetClock>) -> u64 {
    wz_capi_port::SessionApi::session_link_counts(engine).messages_lost_this_life
}

/// A put of some frames amid the declarations, twenty-five or a hundred of them, is answered as sent
/// with no time passed and leaves whole behind their end, over a stream and over datagrams, whoever
/// drives the session; the puts made after it, one of one frame among them, reach the peer after it,
/// and the peer told whole hears each at once. None is counted lost. Turned red by a put refused or
/// waited with amid the declarations (`Session::leg_on_link`), by a small one that leaves at once
/// (`Session::leg_behind_kept`), or by a fragment before the end.
#[test]
fn a_long_put_amid_the_declarations_is_kept_for_their_end() {
    each_seed(|seed| {
        for (driven, congestion) in WAYS {
            for (scheme, subscribers) in [("tcp", 25), ("tcp", 100), ("udp", 25)] {
                let case = format!(
                    "seed {seed:#x}: {scheme}, {subscribers}, driven {driven}, {congestion:?}"
                );
                let world = world(seed, scheme, driven, scene(subscribers));
                let puts = [numbered(0, BIG), b"next".to_vec(), numbered(2, BIG)];
                let started = world.sim.clock().now_us();
                for put in &puts {
                    assert_eq!(world.put(put, congestion), Ok(0), "{case}");
                }
                assert_eq!(world.sim.clock().now_us(), started, "{case}: no wait");
                world.sim.rest(&world.engine);
                assert!(!world.ended(), "CONTROL: {case}");
                assert!(world.heard(&[], &puts), "{case}: before the end");
                world.to_the_end();
                assert!(world.heard(&puts, &puts), "{case}");
                if scheme == "tcp" {
                    world.judged();
                    assert!(
                        world.batches().contains(&Batch::Fragment),
                        "CONTROL: {case}"
                    );
                }
                #[cfg(feature = "link-facts")]
                assert_eq!(lost_of(&world.engine), 0, "{case}");
                // Past the end a put leaves as any other.
                let after = numbered(3, BIG);
                assert_eq!(world.put(&after, congestion), Ok(0), "{case}");
                world.sim.rest(&world.engine);
                let puts = [&puts[..], &[after]].concat();
                assert!(world.heard(&puts, &puts), "{case}: after the end");
            }
        }
    });
}

/// A put made amid the declarations comes to each peer whole once they ended, in its order, whatever its
/// caller was answered and however long it waited: none is lost for the time it was made at. The CONTROL
/// is that the declarations were not yet ended as it was made. Turned red by a put that is dropped or
/// refused amid them (`Session::leg_on_link`).
#[test]
fn a_put_amid_the_declarations_is_heard_whole_whatever_it_was_answered() {
    each_seed(|seed| {
        for (driven, congestion) in WAYS {
            let case = format!("seed {seed:#x}: driven {driven}, {congestion:?}");
            let world = world(seed, "tcp", driven, scene(25));
            assert!(!world.ended(), "CONTROL: {case}");
            let puts = [numbered(0, BIG), numbered(1, BIG)];
            for put in &puts {
                let _answer = world.put(put, congestion);
            }
            world.to_the_end();
            world.judged();
            assert!(world.heard(&puts, &puts), "{case}");
        }
    });
}

/// Puts of five thousand bytes one after another as the declarations are told, a put each
/// declaration's turn or all at once, are each answered as sent with no time passed, the first and the
/// last of six alike, none counted lost, and each crosses whole behind the end. Turned red by a put
/// that waits for the end or is dropped amid the declarations (`Session::leg_on_link`).
#[test]
fn every_long_put_of_a_run_amid_the_declarations_goes() {
    /// What each put carries, more than a stand-in rejoins: read off the stream.
    const EACH: usize = 5_000;
    /// How many are made one after another.
    const RUN: usize = 6;
    each_seed(|seed| {
        for (driven, congestion) in WAYS {
            for (subscribers, every_ms) in [(25, 0), (100, 0), (100, INTERVAL_MS)] {
                let case = format!(
                    "seed {seed:#x}: {subscribers}, {every_ms} ms, driven {driven}, {congestion:?}"
                );
                let world = world(seed, "tcp", driven, scene(subscribers));
                let puts: Vec<_> = (1..=RUN).map(|n| numbered(n, EACH)).collect();
                for put in &puts {
                    let started = world.sim.clock().now_us();
                    assert_eq!(world.put(put, congestion), Ok(0), "{case}");
                    assert_eq!(world.sim.clock().now_us(), started, "{case}: no wait");
                    world.sim.clock().advance_ms(every_ms);
                    world.sim.rest(&world.engine);
                }
                assert!(!world.ended(), "CONTROL: {case}");
                let each = |late| puts.iter().all(|put| world.carries(put, late, true));
                assert!(each(false), "{case}: before the end");
                world.to_the_end();
                world.judged();
                assert!(each(true), "{case}");
                #[cfg(feature = "link-facts")]
                assert_eq!(lost_of(&world.engine), 0, "{case}");
            }
        }
    });
}

/// A put made as the end left, before the link had room for those kept, does not overtake them: the
/// link's room is given back a write at a time, and each put, those made meanwhile too, is heard in
/// the order it was made. Turned red by a put sent past what the store still holds
/// (`Session::send_laid`).
#[test]
fn a_put_made_after_the_end_goes_behind_the_puts_still_kept() {
    each_seed(|seed| {
        for congestion in [CongestionControl::Block, CongestionControl::Drop] {
            let case = format!("seed {seed:#x}: {congestion:?}");
            let world = world(
                seed,
                "tcp",
                false,
                Scene {
                    drop_wait_us: CLOSE_WAIT_US,
                    ..scene(2)
                },
            );
            let puts = [numbered(0, BIG), numbered(1, BIG), b"next".to_vec()];
            for put in &puts[..2] {
                assert_eq!(world.put(put, congestion), Ok(0), "{case}");
            }
            // The end leaves in the last write given, and the puts find no room behind it.
            let started = world.sim.clock().now_us();
            world.sim.withhold_room(LATE_AT);
            for write in 1..=200 {
                let at_us = started + write * INTERVAL_MS * 1_000;
                world.sim.room_for_one_write_at(LATE_AT, at_us);
            }
            let what = "the end of the declarations";
            world
                .sim
                .steps_with_time(&world.engine, 1, what, || world.ended());
            assert!(!world.heard(&puts[..2], &puts[..2]), "CONTROL: {case}");
            assert_eq!(world.put(&puts[2], congestion), Ok(0), "{case}");
            world.sim.give_room(LATE_AT);
            world.sim.rest(&world.engine);
            world.judged();
            assert!(world.heard(&puts, &puts), "{case}");
            #[cfg(feature = "link-facts")]
            assert_eq!(lost_of(&world.engine), 0, "{case}");
        }
    });
}

/// A put its peer's Push has the session's own reader make behind one kept leaves behind it: the
/// callback's put is one frame, which would leave amid the declarations. Turned red by a send that
/// passes what waits for the link because its caller is the reader.
#[test]
fn a_callbacks_put_goes_behind_the_one_kept() {
    const ASKED: &str = "demo/asked";
    each_seed(|seed| {
        for driven in [false, cfg!(feature = "app-transport")] {
            let case = format!("seed {seed:#x}: driven {driven}");
            let world = world(seed, "tcp", driven, scene(25));
            let back = EngineHold::downgrade(&world.engine);
            let _ = world
                .engine
                .declare_entity_on_wire(
                    ASKED,
                    WireKey::literal(),
                    None,
                    wz_capi_port::ListenerAsk::subscriber(
                        Locality::Any,
                        SubscriberSink::shared(move |_: &SampleRef<'_>| {
                            let engine = back.upgrade().expect("the session handing its sample");
                            let options = PublishOptions::put().with_locality(Locality::Remote);
                            engine
                                .publish_on_wire_all(LIVE, &WireKey::literal(), b"back", &options)
                                .expect("a put kept");
                        }),
                    ),
                )
                .expect("a session with ids left declares");
            let puts = [numbered(0, BIG), b"back".to_vec()];
            assert_eq!(
                world.put(&puts[0], CongestionControl::Block),
                Ok(0),
                "{case}"
            );
            world.late.push(ASKED, b"ask");
            world.sim.rest(&world.engine);
            assert!(!world.ended(), "CONTROL: {case}");
            assert!(world.heard(&[], &puts), "{case}: before the end");
            world.to_the_end();
            world.judged();
            assert!(world.heard(&puts, &puts), "{case}");
        }
    });
}

/// What the store has no room for is as a put the link has none for: in a session its program steps
/// it is refused at once; elsewhere a blocking one waits for the end and leaves behind those kept, and
/// one that may be dropped is dropped past its own wait, counted lost, once, and answered as sent. Those kept leave whole
/// and in order. The CONTROL is that the store filled. Turned red by a store that takes what it has no
/// place for, by a refused put that leaves, or by a drop no link counts (`Session::leg_behind_kept`).
#[test]
fn a_put_the_store_has_no_room_for_is_as_one_the_link_has_none_for() {
    /// More puts of [`BIG`] bytes than any store of the build holds.
    const MOST: usize = 65_535 / BIG + 2;
    each_seed(|seed| {
        for (driven, congestion) in WAYS {
            let case = format!("seed {seed:#x}: driven {driven}, {congestion:?}");
            let alone = Scene {
                alone: true,
                ..scene(25)
            };
            let world = world(seed, "tcp", driven, alone);
            let blocks = congestion == CongestionControl::Block;
            let mut puts = Vec::new();
            let mut over = None;
            for n in 0..MOST {
                let put = numbered(n, BIG);
                let started = world.sim.clock().now_us();
                let answer = world.put(&put, congestion);
                let took_us = world.sim.clock().now_us() - started;
                if answer.is_err() || took_us != 0 {
                    over = Some((put, answer, took_us));
                    break;
                }
                puts.push(put);
            }
            let kept = puts.len();
            assert!(kept > 2, "CONTROL: {case}: {kept}");
            let (put, answer, took_us) = over.expect("CONTROL: the store fills");
            if driven {
                assert!(answer.is_err(), "{case}: {answer:?}");
                assert_eq!(took_us, 0, "{case}");
            } else if blocks {
                assert_eq!(answer, Ok(0), "{case}");
                // The peer reads what was sent it with no time passed.
                world.sim.rest(&world.engine);
                assert!(world.ended(), "{case}: behind the end");
                puts.push(put);
            } else {
                assert_eq!(
                    answer.is_ok(),
                    cfg!(wz_peer_puts_go_on),
                    "{case}: {answer:?}"
                );
                assert!(
                    (DROP_WAIT_US..=DROP_WAIT_US + LOOK_US).contains(&took_us),
                    "{case}: {took_us} us"
                );
                assert!(!world.ended(), "CONTROL: {case}");
            }
            if !world.ended() {
                world.to_the_end();
            }
            world.sim.rest(&world.engine);
            world.judged();
            assert!(world.heard(&puts, &[]), "{case}: {kept} kept");
            // A put refused to a program that puts it again is none the link lost.
            #[cfg(feature = "link-facts")]
            assert_eq!(
                lost_of(&world.engine),
                u64::from(!blocks),
                "{case}: {kept} kept"
            );
        }
    });
}

/// The report of a put that may be dropped, made once the store is full, names the link as one that
/// dropped it past its wait, whether or not the session's queue tells its caller, and each put kept
/// before it as one the link took. The CONTROL is the answer, a drop told or not, and told to no peer
/// whose puts go on past their drops (`Session::past_its_drop`). Turned red by a drop
/// behind those kept that is noted as a send no link was there for (`Session::spent_behind_kept`).
#[cfg(wz_write_reports)]
#[test]
fn a_put_dropped_behind_those_kept_is_named_dropped_in_its_report() {
    use wz_session_core::link_report::LinkOutcome;
    /// More puts of [`BIG`] bytes than any store of the build holds.
    const MOST: usize = 65_535 / BIG + 2;
    each_seed(|seed| {
        for held_drop in [HeldDrop::WaitThenTell, HeldDrop::WaitForRoom] {
            let case = format!("seed {seed:#x}: {held_drop:?}");
            let full = Scene {
                alone: true,
                held_drop,
                ..scene(25)
            };
            let world = world(seed, "tcp", false, full);
            let mut over = None;
            for n in 0..MOST {
                let report = crate::tests::Reported::with_room(2);
                let started = world.sim.clock().now_us();
                world.sim.spend_idle_waits();
                let answer = world.engine.publish_on_wire_all(
                    LIVE,
                    &WireKey::literal(),
                    &numbered(n, BIG),
                    &PublishOptions::put()
                        .with_locality(Locality::Remote)
                        .with_congestion_control(CongestionControl::Drop)
                        .with_link_report(&report),
                );
                let noted: Vec<_> = report.entries().iter().map(|entry| entry.2).collect();
                if world.sim.clock().now_us() != started {
                    over = Some((answer, noted));
                    break;
                }
                assert_eq!((answer, noted), (Ok(0), vec![LinkOutcome::Sent]), "{case}");
            }
            let told = if held_drop.tells() && !cfg!(wz_peer_puts_go_on) {
                Err(FanoutError::HeldConduit)
            } else {
                Ok(0)
            };
            assert_eq!(over, Some((told, vec![LinkOutcome::Dropped])), "{case}");
            assert!(!world.ended(), "CONTROL: {case}");
        }
    });
}

/// The report of a put that may not be dropped, made once the store is full to a peer that takes no
/// more of the declarations, names the link as one that dropped it past its wait, and each put kept
/// before it as one the link took, whether the session keeps a link that took nothing for that long
/// (the CONTROL) or ends it. Turned red by an expiry behind those kept that is noted as a send its
/// link's end cut off (`Session::spent_behind_kept`).
#[cfg(wz_write_reports)]
#[test]
fn a_blocking_put_spent_behind_those_kept_is_named_dropped_in_its_report() {
    use wz_session_core::link_report::LinkOutcome;
    /// More puts of [`BIG`] bytes than any store of the build holds.
    const MOST: usize = 65_535 / BIG + 2;
    each_seed(|seed| {
        for expiry_keeps in [true, false] {
            let case = format!("seed {seed:#x}: keeps {expiry_keeps}");
            let full = Scene {
                alone: true,
                expiry_keeps,
                ..scene(100)
            };
            let world = world(seed, "tcp", false, full);
            world.sim.withhold_room(LATE_AT);
            let mut over = None;
            for n in 0..MOST {
                let report = crate::tests::Reported::with_room(2);
                let started = world.sim.clock().now_us();
                world.sim.spend_idle_waits();
                let answer = world.engine.publish_on_wire_all(
                    LIVE,
                    &WireKey::literal(),
                    &numbered(n, BIG),
                    &PublishOptions::put()
                        .with_locality(Locality::Remote)
                        .with_congestion_control(CongestionControl::Block)
                        .with_link_report(&report),
                );
                let noted: Vec<_> = report.entries().iter().map(|entry| entry.2).collect();
                if world.sim.clock().now_us() != started {
                    over = Some(noted);
                    break;
                }
                assert_eq!((answer, noted), (Ok(0), vec![LinkOutcome::Sent]), "{case}");
            }
            assert_eq!(over, Some(vec![LinkOutcome::Dropped]), "{case}");
            assert!(!world.ended(), "CONTROL: {case}: the end did not leave");
        }
    });
}

/// A put longer than any store waits for the end in a session the library drives, and in one its
/// program steps it is refused at once with nothing of it sent; the same put after the end leaves.
/// Turned red by a part of it kept.
#[cfg(feature = "app-transport")]
#[test]
fn a_put_longer_than_a_store_is_refused_where_the_program_steps_until_the_end() {
    each_seed(|seed| {
        for congestion in [CongestionControl::Block, CongestionControl::Drop] {
            let case = format!("seed {seed:#x}: {congestion:?}");
            let alone = Scene {
                alone: true,
                ..scene(25)
            };
            let world = world(seed, "tcp", true, alone);
            let long = payload(WAITS);
            let answer = world.put(&long, congestion);
            assert!(answer.is_err(), "{case}: {answer:?}");
            world.to_the_end();
            world.judged();
            assert!(world.carries(&long, false, false), "{case}");
            assert_eq!(world.put(&long, congestion), Ok(0), "{case}: after the end");
            world.sim.rest(&world.engine);
            assert!(world.carries(&long, true, false), "{case}");
        }
    });
}

/// What is kept as its link ends is counted lost, a message each, and the link that comes up after it
/// is sent nothing of it. The CONTROL is that a put made on the new link reaches it. Turned red by a
/// kept put sent to a peer it was not made for, or by a loss no one counts.
#[test]
fn a_put_kept_as_its_link_ends_is_counted_lost() {
    each_seed(|seed| {
        for (driven, congestion) in WAYS {
            let case = format!("seed {seed:#x}: driven {driven}, {congestion:?}");
            let world = world(seed, "tcp", driven, scene(25));
            world.to_the_end();
            // The link lost next is the one the session dials again.
            let world = world.link_back(26);
            assert!(!world.ended(), "CONTROL: {case}: amid the declarations");
            let puts = [numbered(0, BIG), b"next".to_vec()];
            for put in &puts {
                assert_eq!(world.put(put, congestion), Ok(0), "{case}");
            }
            world.sim.rest(&world.engine);
            let Late {
                sim,
                told,
                late,
                engine,
                declared,
                ..
            } = world;
            sim.end_stream_at(STAND_IN_AT);
            drop(late);
            sim.steps_with_time(&engine, 1, "the link to be lost", || engine.faces_up() == 1);
            sim.rest(&engine);
            let back =
                sim.tcp_stand_in_announcing(STAND_IN_AT, ROUTER_ZID, WhatAmI::Peer, CatchAll::Held);
            sim.steps_with_time(&engine, 1, "the end of the declarations", || {
                back.seen(|seen| seen.initial_finals.len()) == 1
            });
            let world = Late {
                sim,
                told,
                late: Rc::new(back),
                #[cfg(feature = "link-facts")]
                late_place: 0,
                engine,
                declared,
            };
            let after = numbered(3, BIG);
            assert_eq!(world.put(&after, congestion), Ok(0), "{case}");
            world.sim.rest(&world.engine);
            world.judged();
            let told = [&puts[..], std::slice::from_ref(&after)].concat();
            assert!(world.heard(&[after], &told), "{case}");
            #[cfg(feature = "link-facts")]
            {
                let (_, _, facts) = (world.engine)
                    .face_link_facts_at(world.late_place)
                    .expect("the link's facts");
                let lost = (
                    facts.messages_lost_this_life,
                    facts.messages_lost_every_life,
                );
                assert_eq!(lost, (Some(0), Some(2)), "{case}: once each");
            }
        }
    });
}

/// A close sends what is kept, with no end of the declarations before it, as the link is told nothing
/// more: the peer hears each put whole and in order, then the close. Turned red by a close that lets
/// go of what its caller was told went (`Session::end_kept_puts`).
#[test]
fn a_close_sends_the_puts_kept() {
    each_seed(|seed| {
        for (driven, congestion) in WAYS {
            let case = format!("seed {seed:#x}: driven {driven}, {congestion:?}");
            let world = world(seed, "tcp", driven, scene(25));
            let puts = [numbered(0, BIG), b"next".to_vec()];
            for put in &puts {
                assert_eq!(world.put(put, congestion), Ok(0), "{case}");
            }
            assert!(!world.ended(), "CONTROL: {case}");
            SessionDrive::close(&*world.engine);
            world.sim.turns_to_rest();
            assert!(world.heard(&puts, &puts), "{case}");
        }
    });
}

/// The answers of a question asked amid the declarations and the puts kept for their end leave behind
/// it on a link that gives room for one write at a time, each whole and in the order it was made: a put
/// stands before the answers for its own writes alone. The CONTROL is that the question came first.
/// Turned red by a put kept that no answer passes for good, by an answer that finds the store's room
/// taken by puts, or by one sent into a put's chain.
#[test]
fn an_answer_and_the_puts_kept_leave_behind_the_end() {
    const ASKED: &str = "demo/short";
    each_seed(|seed| {
        for driven in [false, cfg!(feature = "app-transport")] {
            let case = format!("seed {seed:#x}: driven {driven}");
            let world = world(seed, "tcp", driven, scene(4));
            declare(&world.engine, ASKED, |engine, query, row| {
                reply_own(engine, query, row, b"answer").expect("an answer taken, sent or held");
            });
            world.late.send(Command::Query(7, ASKED));
            world.sim.rest(&world.engine);
            let puts = [numbered(0, BIG), numbered(1, BIG)];
            for put in &puts {
                assert_eq!(world.put(put, CongestionControl::Block), Ok(0), "{case}");
            }
            assert!(!world.ended(), "CONTROL: {case}");
            assert_eq!(world.answers(), [""; 0], "CONTROL: {case}");
            let started = world.sim.clock().now_us();
            world.sim.withhold_room(LATE_AT);
            for write in 1..=60 {
                let at_us = started + write * INTERVAL_MS * 1_000;
                world.sim.room_for_one_write_at(LATE_AT, at_us);
            }
            let what = "the answers and the puts";
            world.sim.steps_with_time(&world.engine, 1, what, || {
                world.answers().len() == 2 && world.heard(&puts, &puts)
            });
            world.judged();
            assert_eq!(world.answers(), ["reply", "final"], "{case}");
            assert_eq!(world.engine.queries_refused(), 0, "{case}");
            #[cfg(feature = "link-facts")]
            assert_eq!(lost_of(&world.engine), 0, "{case}");
        }
    });
}
