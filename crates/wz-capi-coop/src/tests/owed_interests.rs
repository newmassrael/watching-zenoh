// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A peer's Interests a session's face reads while the answer to an earlier one is owed: another
//! send holds the face's send place, so the read writes nothing, keeps what it is asked in the
//! rows of the peer's side and goes on to the peer's data, and answers once the place is let go
//! of. The test holds the place, as a send of the program's does while it writes its burst.
//!
//! The tests run in the simulated world (`tests::sim`) under each seed of its list: which of the
//! peer's datagrams a face is brought, and in what order, decides how many rows its Interests
//! take, and a host's UDP promises neither.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use wz_capi_port::SessionDrive;
use wz_runtime_coop::time::ClockSource;
use wz_session_core::driver_loop::RecordKind;
use wz_session_core::limit_binding::Quota;
use wz_session_core::WhatAmI;

use super::peer_interests::{answering, answers_to, counted_subscriber, fenced};
use super::sim::{each_seed, Sim, SimEngine, StandIn, STAND_IN_AT};
use super::{current_only, CatchAll, Command, Stated, ROUTER_ZID};
use crate::EngineHold;

/// A session of `sim` whose links answer their peers' Interests, dialled to a client,
/// and the count of what its subscriber on `demo/data` is handed.
fn answering_session(sim: &Sim) -> (StandIn, EngineHold<SimEngine>, Arc<AtomicUsize>) {
    answering_session_of(sim, |_| {})
}

/// [`answering_session`], `tune` stating what a test changes of its config.
fn answering_session_of(
    sim: &Sim,
    tune: impl FnOnce(&mut Stated),
) -> (StandIn, EngineHold<SimEngine>, Arc<AtomicUsize>) {
    let peer = sim.stand_in_announcing(STAND_IN_AT, ROUTER_ZID, WhatAmI::Client, CatchAll::None);
    let (mut config, policy) = answering(sim);
    tune(&mut config);
    let engine = sim.open_under(config, policy);
    let received = counted_subscriber(&engine, "demo/data");
    (peer, engine, received)
}

/// The answer to a peer's Interest, asked while the link keeps the rest of a long put for its sender,
/// waits for that put as a reply there does: the read sleeps, and the put's end has the peer answered
/// at once, whole. CONTROL: the Interest was read, as the Push behind it was handed on, and nothing
/// of its answer left while the put waited. Turned red by an answer waited for as one refused for the
/// link's room, at which every read ends at once and none sleeps (`Session::note_chain_ahead`). Run
/// under each seed of `SEEDS`.
#[cfg(all(feature = "listen", wz_owes_answers))]
#[test]
fn an_answer_behind_a_put_its_link_keeps_is_waited_for_asleep_and_leaves_as_the_put_ends() {
    use super::queryable::{reads_sleep_for, LEASE_MS, LONG, READS};
    use std::cell::Cell;
    use std::rc::Rc;
    use wz_capi_port::WireKey;
    use wz_session_core::locality::Locality;
    use wz_session_core::publish_options::PublishOptions;
    use wz_session_core::qos::CongestionControl;

    const ASKED: u64 = 47;
    each_seed(|seed| {
        let sim = Sim::new(seed);
        // On a stream: a datagram link keeps no put's rest for its sender.
        let peer = Rc::new(sim.tcp_stand_in_announcing(
            STAND_IN_AT,
            ROUTER_ZID,
            WhatAmI::Client,
            CatchAll::None,
        ));
        let (mut config, policy) = answering(&sim);
        config.lease_ms = LEASE_MS;
        let engine = sim.open_ip_under(config.dial(vec![format!("tcp/{STAND_IN_AT}")]), policy);
        let received = counted_subscriber(&engine, "demo/data");
        sim.rest(&engine);
        sim.spend_idle_waits();
        sim.withhold_room(STAND_IN_AT);
        let slept_us = Rc::new(Cell::new(None));
        {
            let (slept_us, peer) = (Rc::clone(&slept_us), Rc::clone(&peer));
            let (session, clock) = (EngineHold::downgrade(&engine), sim.clock());
            sim.beside_withheld_room(move || {
                let engine = session.upgrade().expect("the session, in its put's wait");
                super::sim::room_again(STAND_IN_AT);
                peer.send(Command::AskSubscribers(ASKED, "demo/**"));
                peer.send(Command::Push("demo/data", b"behind"));
                for _ in 0..READS {
                    if received.load(Ordering::SeqCst) == 1 {
                        break;
                    }
                    let _ = SessionDrive::read(&*engine, false);
                }
                assert_eq!(
                    received.load(Ordering::SeqCst),
                    1,
                    "CONTROL: the Interest was read"
                );
                let slept = reads_sleep_for(&*engine, &clock);
                assert_eq!(
                    answers_to(&peer, ASKED),
                    (0, 0),
                    "CONTROL: the answer stands behind the put"
                );
                slept_us.set(Some(slept));
            });
        }
        let put = engine.publish_on_wire_all(
            "demo/long",
            &WireKey::literal(),
            &LONG,
            &PublishOptions::put()
                .with_locality(Locality::Remote)
                .with_congestion_control(CongestionControl::Block),
        );
        assert!(put.is_ok(), "CONTROL: {put:?} (seed {seed:#x})");
        let slept_us = slept_us.get().expect("CONTROL: the put waited for room");
        assert!(
            slept_us > 0,
            "{READS} reads turned without sleeping while the put stood ahead of the answer \
             (seed {seed:#x})"
        );
        let ended_us = sim.clock().now_us();
        sim.reads_until(&engine, "the answer and its Final", || {
            answers_to(&peer, ASKED) == (1, 1)
        });
        assert_eq!(
            sim.clock().now_us(),
            ended_us,
            "the put's end woke the read that owed the answer (seed {seed:#x})"
        );
    });
}

/// Have `peer` send what `command` says now: it waits at the session's end to be read.
fn sent(sim: &Sim, peer: &StandIn, command: Command) {
    peer.send(command);
    sim.turn();
}

/// Read `engine` for each datagram that waits, `datagrams` of them, and for as many times again,
/// while its dial role's send place is held, and run `then` before it is let go of.
fn read_while_its_place_is_held(engine: &SimEngine, datagrams: usize, then: impl FnOnce()) {
    while_its_place_is_held(engine, || {
        for _ in 0..datagrams.saturating_mul(2) {
            let _ = SessionDrive::read(engine, false);
        }
        then();
    });
}

/// Run `run` while this thread holds the send place of `engine`'s dial role, as a send of the
/// program's does: a read tries the place, and one that would wait for it fails at once.
fn while_its_place_is_held(engine: &SimEngine, run: impl FnOnce()) {
    #[cfg(wz_dial_alone)]
    let ran = engine.holding_the_dial_send_place(run);
    #[cfg(not(wz_dial_alone))]
    let ran = engine.holding_the_send_place_of(0, run);
    ran.expect("the dial role's face holds its link");
}

/// Two Interests of a peer read while the answer to the first waits for its face's send place
/// hold back none of the data the face reads after them: a Push the peer sends after them is
/// handed to the session's subscriber while the place is held, and once it is let go each is
/// answered whole, the second with the same body as the first, as asked on the same key.
/// CONTROL: no Final reaches the peer while the place is held. Turned red by a read that stops
/// at an Interest while an answer is owed (`DirectSink::takes_another` reading
/// `OwedAnswers::owes` rather than `OwedAnswers::stops`), which hands the Push only once the place
/// is let go of. Run under each seed of `SEEDS`.
#[test]
fn a_peers_interests_read_while_an_answer_is_owed_hold_back_none_of_its_data() {
    const FIRST: u64 = 44;
    const SECOND: u64 = 45;
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (peer, engine, received) = answering_session(&sim);
        let _other = counted_subscriber(&engine, "demo/other");
        sent(&sim, &peer, Command::AskSubscribers(FIRST, "demo/**"));
        sent(&sim, &peer, current_only(SECOND, "demo/**"));
        sent(&sim, &peer, Command::Push("demo/data", b"after"));
        read_while_its_place_is_held(&engine, 3, || {
            assert_eq!(
                received.load(Ordering::SeqCst),
                1,
                "seed {seed:#x}: the Push after the two Interests is handed while the first's \
                 answer is owed"
            );
            sim.turn();
            assert_eq!(
                (answers_to(&peer, FIRST).1, answers_to(&peer, SECOND).1),
                (0, 0),
                "CONTROL: seed {seed:#x}: no answer reaches the peer while the place is held"
            );
        });
        fenced(&sim, &engine, &peer);
        assert_eq!(
            (answers_to(&peer, FIRST), answers_to(&peer, SECOND)),
            ((2, 1), (2, 1)),
            "seed {seed:#x}: each answered whole, the second with the first's body"
        );
    });
}

/// What a peer sends while the answer to its Interest waits for its face's send place is handed on
/// at once, each message by the read that finds it, with no wait's bound spent: the read waits on
/// the link's input though the answer waits for the place's holder. CONTROL: a read made there
/// with nothing to take waits out its bound, though the link has room for the answer: it does not
/// turn on that room without end. Turned red by a wait that leaves out the input of a link whose
/// reader waits for its place (`ReadFacts::waits_for_place` read as a wait for a buffer), which
/// takes one datagram each time a read's bound is spent. Run under each seed of `SEEDS`.
#[test]
fn what_a_peer_sends_while_an_answer_waits_for_its_place_is_read_at_once() {
    const ASKED: u64 = 43;
    /// The messages the peer sends after its Interest, each a datagram of its own.
    const PUSHES: usize = 4;
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (peer, engine, received) = answering_session(&sim);
        sim.spend_idle_waits();
        sent(&sim, &peer, Command::AskSubscribers(ASKED, "demo/**"));
        for _ in 0..PUSHES {
            sent(&sim, &peer, Command::Push("demo/data", b"after"));
        }
        while_its_place_is_held(&engine, || {
            let sent_us = sim.clock().now_us();
            // One more for the Interest, and as many again for the turns the schedule defers.
            for _ in 0..2 * (PUSHES + 1) {
                if received.load(Ordering::SeqCst) == PUSHES {
                    break;
                }
                let _ = SessionDrive::read(&*engine, false);
            }
            let read_us = sim.clock().now_us();
            assert_eq!(
                (received.load(Ordering::SeqCst), read_us - sent_us),
                (PUSHES, 0),
                "seed {seed:#x}: the messages handed on, and the microseconds spent on them"
            );
            for _ in 0..PUSHES {
                let _ = SessionDrive::read(&*engine, false);
            }
            assert!(
                sim.clock().now_us() > read_us,
                "CONTROL: seed {seed:#x}: a read with nothing to take waits"
            );
        });
        fenced(&sim, &engine, &peer);
        assert_eq!(
            answers_to(&peer, ASKED),
            (1, 1),
            "CONTROL: seed {seed:#x}: the answer once the place is let go of"
        );
    });
}

/// A peer's Interest asked again under its id while its answer waits behind another's is answered
/// as asked last, once: the declarations of the key it asks last, and one Final. CONTROL: the
/// answer to the Interest it waited behind ends. Turned red by an Interest asked again that is
/// kept owed beside the one it replaces (`InterestSide::forget_owed` not called), whose two
/// answers then reach the peer. Run under each seed of `SEEDS`.
#[test]
fn a_peers_interest_asked_again_while_owed_is_answered_as_asked_last() {
    const FIRST: u64 = 46;
    const AGAIN: u64 = 47;
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (peer, engine, received) = answering_session(&sim);
        let _asked_first = counted_subscriber(&engine, "demo/a/x");
        let _asked_last = counted_subscriber(&engine, "demo/c/x");
        sent(&sim, &peer, Command::AskSubscribers(FIRST, "demo/**"));
        sent(&sim, &peer, current_only(AGAIN, "demo/a/**"));
        sent(&sim, &peer, current_only(AGAIN, "demo/c/**"));
        sent(&sim, &peer, Command::Push("demo/data", b"after"));
        read_while_its_place_is_held(&engine, 4, || {
            assert_eq!(
                received.load(Ordering::SeqCst),
                1,
                "seed {seed:#x}: the Push after the Interests is handed"
            );
        });
        fenced(&sim, &engine, &peer);
        assert_eq!(
            answers_to(&peer, FIRST).1,
            1,
            "CONTROL: seed {seed:#x}: the first answer ends"
        );
        assert_eq!(
            answers_to(&peer, AGAIN),
            (1, 1),
            "seed {seed:#x}: the Interest asked again is answered once, on the key asked last"
        );
    });
}

/// Peers' Interests ended while their answers are owed are answered with nothing, the one under
/// way and one waiting behind it alike, and the Interest the peer did not end is answered whole.
/// CONTROL: the Push after them is handed while the place is held. Turned red by an end that
/// reaches no Interest kept owed (`InterestSide::retire` keeping a row that keeps a CURRENT half
/// alone), or by an end of the answer under way that leaves it owed. Run under each seed of
/// `SEEDS`.
#[test]
fn a_peers_interests_ended_while_owed_are_answered_with_nothing() {
    const HEAD: u64 = 48;
    const ENDED: u64 = 49;
    const KEPT: u64 = 50;
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (peer, engine, received) = answering_session(&sim);
        sent(&sim, &peer, Command::AskSubscribers(HEAD, "demo/**"));
        sent(&sim, &peer, current_only(ENDED, "demo/**"));
        sent(&sim, &peer, current_only(KEPT, "demo/**"));
        sent(&sim, &peer, Command::EndInterest(ENDED));
        sent(&sim, &peer, Command::EndInterest(HEAD));
        sent(&sim, &peer, Command::Push("demo/data", b"after"));
        read_while_its_place_is_held(&engine, 6, || {
            assert_eq!(
                received.load(Ordering::SeqCst),
                1,
                "CONTROL: seed {seed:#x}: the Push after the Interests is handed"
            );
        });
        fenced(&sim, &engine, &peer);
        assert_eq!(
            [HEAD, ENDED, KEPT].map(|id| answers_to(&peer, id)),
            [(0, 0), (0, 0), (1, 1)],
            "seed {seed:#x}: the answer under way and the one waiting end with nothing, and the \
             one not ended is answered whole"
        );
    });
}

/// A peer's Interest whose key finds no room while the answer to another is owed is answered once that
/// one left: the read stops before it, so the Push after it is handed with it, and the peer hears the
/// subscriber its key meets and its end. The session's key arena holds the two subscribers' keys and
/// not one more of the length the Interest names. CONTROL: the first Interest is answered whole. Turned
/// red by a read that goes on past an Interest whatever room the keys have (`InterestSide::full` of
/// the rows alone), whose key is kept nowhere and which is answered by nothing. Run under each seed of
/// `SEEDS`.
#[test]
fn a_peers_interest_whose_key_finds_no_room_is_answered_once_the_answer_before_it_left() {
    const FIRST: u64 = 53;
    const SECOND: u64 = 54;
    let long: &'static str = std::format!("demo/{}", "k".repeat(100)).leak();
    let under_it: &'static str = std::format!("{long}/**").leak();
    let room = ["demo/data", long]
        .map(|key| wz_session_core::key_arena::block_bytes(key.len()).expect("a short key"))
        .iter()
        .sum::<usize>()
        + under_it.len() / 2;
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (peer, engine, received) = answering_session_of(&sim, |config| {
            config
                .limits
                .select_key_arena_bytes(room)
                .expect("a session may state an arena under its build's");
        });
        let _long = counted_subscriber(&engine, long);
        sent(&sim, &peer, current_only(FIRST, "demo/**"));
        sent(&sim, &peer, current_only(SECOND, under_it));
        sent(&sim, &peer, Command::Push("demo/data", b"after"));
        read_while_its_place_is_held(&engine, 3, || {
            assert_eq!(
                received.load(Ordering::SeqCst),
                0,
                "seed {seed:#x}: the read stops before what it could keep nothing of"
            );
        });
        sim.reads_until(&engine, "the Push once the place is let go of", || {
            received.load(Ordering::SeqCst) == 1
        });
        fenced(&sim, &engine, &peer);
        assert_eq!(
            answers_to(&peer, FIRST),
            (2, 1),
            "CONTROL: seed {seed:#x}: the first answered whole"
        );
        assert_eq!(
            answers_to(&peer, SECOND),
            (1, 1),
            "seed {seed:#x}: the second answered as its key asks"
        );
    });
}

/// A face's read stops at a peer's Interest only where none could be kept owed: once the rows of
/// the peer's side hold the quota its session states for a face, which a session that states none
/// has only where its build holds one, the Push after them is not handed while the
/// answer is owed, and a FUTURE Interest among them is kept, not refused, once the place is let go
/// of: a subscriber declared later is told the peer by its own declaration. The rows are counted
/// of the Interests the face was brought: one that an Interest sent after it overtook on the way
/// comes under a number the link has passed and is dropped, so with one overtaken the rows
/// still hold their quota, and with two a row is free, the read goes on and the Push is handed
/// while the place is held. CONTROL: with the place let go of, the Push is handed whichever came,
/// and each Interest the face took is answered once. Turned red by a read that goes on past an
/// Interest whatever the rows hold (`OwedAnswers::stops` never set), which refuses that FUTURE
/// Interest a row and hands the Push while the place is held, and by one that stops short of the
/// quota. Run under each seed of `SEEDS`.
#[test]
fn a_faces_read_stops_at_an_interest_only_where_none_could_be_kept_owed() {
    const HEAD: u64 = 51;
    const LATE: u64 = 52;
    /// The ids of the CURRENT Interests that fill the rows.
    const FILLED_FROM: u64 = 200;
    let quota = wz_session_core::caps::MAX_INBOUND_SUB_INTERESTS.min(16);
    let filled = FILLED_FROM..FILLED_FROM + u64::try_from(quota).expect("a quota a u64 counts");
    each_seed(|seed| {
        for (overtaken, read, handed) in [(0_usize, quota + 1, 0), (1, quota + 1, 0), (2, quota, 1)]
        {
            let sim = Sim::new(seed);
            let (peer, engine, received) = answering_session_of(&sim, |config| {
                config
                    .limits
                    .select_max_inbound_sub_interests(Quota::at_most(quota))
                    .expect("a session may state a quota under its build's");
            });
            sent(&sim, &peer, current_only(HEAD, "demo/**"));
            for id in filled.clone() {
                sent(&sim, &peer, current_only(id, "demo/**"));
            }
            sent(&sim, &peer, Command::AskSubscribers(LATE, "demo/late/**"));
            sim.overtake(STAND_IN_AT, overtaken);
            sent(&sim, &peer, Command::Push("demo/data", b"after"));
            let entries = || {
                engine.takes.record_entries[RecordKind::Interest as usize].load(Ordering::SeqCst)
            };
            let before = entries();
            read_while_its_place_is_held(&engine, quota + 3, || {
                assert_eq!(
                    (entries() - before, received.load(Ordering::SeqCst)),
                    (read, handed),
                    "seed {seed:#x}, {overtaken} overtaken: the read stops where the rows hold \
                     their quota and an answer is owed, and only there"
                );
            });
            sim.reads_until(
                &engine,
                "CONTROL: the Push once the place is let go of",
                || received.load(Ordering::SeqCst) == 1,
            );
            fenced(&sim, &engine, &peer);
            let taken = quota - overtaken;
            for (at, id) in filled.clone().enumerate() {
                assert_eq!(
                    answers_to(&peer, id).1,
                    usize::from(at < taken),
                    "seed {seed:#x}, {overtaken} overtaken: Interest {id}"
                );
            }
            for id in [HEAD, LATE] {
                assert_eq!(
                    answers_to(&peer, id).1,
                    1,
                    "seed {seed:#x}, {overtaken} overtaken: Interest {id} answered"
                );
            }
            let told_before = peer.seen(|s| s.subscribers_told.len());
            let _late = counted_subscriber(&engine, "demo/late/x");
            sim.turns_until("the later subscriber told the peer", || {
                peer.seen(|s| {
                    s.subscribers_told[told_before..]
                        .iter()
                        .any(|(answers, ..)| answers.is_none())
                })
            });
        }
    });
}

/// A key a peer may name that meets a subscriber on `demo/*`, longer than a session's own are kept
/// where the build reads such a one, with `last` its last byte.
fn long_key(last: &str) -> &'static str {
    use wz_session_core::caps::{MAX_KEYEXPR_BYTES, PEER_KEYS_RUN_LONGER};
    let len = if PEER_KEYS_RUN_LONGER {
        3_000
    } else {
        MAX_KEYEXPR_BYTES
    };
    let filled = len - "demo/".len() - last.len();
    std::format!("demo/{}{last}", "k".repeat(filled)).leak()
}

/// A peer's CURRENT Interests in keys longer than a session's own are answered whole though another
/// send holds the face's place as they are read: the one whose answer is owed first, one read while
/// that is owed, and one under a short key read after both. CONTROL: no answer reaches the peer while
/// the place is held. Turned red by an answer under way that is let go of with its Interest where its
/// key is longer than its place (`OwedAnswer::keep_link`), whose asker waits for an end that never
/// comes, or by a row that keeps such a key under the bound of the session's own
/// (`InterestSide::owe`), which is answered by its end alone. Run under each seed of `SEEDS`.
#[test]
fn a_peers_interests_in_long_keys_are_answered_whole_once_the_place_is_let_go_of() {
    const IDS: [u64; 3] = [55, 56, 57];
    let keys = [long_key("a"), long_key("b"), "demo/data"];
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (peer, engine, received) = answering_session(&sim);
        let _met = counted_subscriber(&engine, "demo/*");
        for (id, key) in IDS.into_iter().zip(keys) {
            sent(&sim, &peer, current_only(id, key));
        }
        sent(&sim, &peer, Command::Push("demo/data", b"after"));
        read_while_its_place_is_held(&engine, 4, || {
            assert_eq!(
                (
                    received.load(Ordering::SeqCst),
                    IDS.map(|id| answers_to(&peer, id))
                ),
                (1, [(0, 0); 3]),
                "CONTROL: seed {seed:#x}: the read goes on and nothing is answered"
            );
        });
        fenced(&sim, &engine, &peer);
        assert_eq!(
            IDS.map(|id| answers_to(&peer, id)),
            [(1, 1), (1, 1), (2, 1)],
            "seed {seed:#x}: each answered as its key asks"
        );
    });
}

/// An Interest in a long key whose answer is under way is let go of by the peer's end of it, and by its
/// asking again under a short one, which is answered as asked last, once. CONTROL: one read after
/// them is answered whole. Turned red by a row that keeps the key of an answer that was let go of
/// (`TableViewMut::end_under_way` not asked), which the next answer of that id would then read, or by
/// one that goes on with it. Run under each seed of `SEEDS`.
#[test]
fn a_long_keys_answer_under_way_is_let_go_of_with_its_interest() {
    const HEAD: u64 = 58;
    const LAST: u64 = 59;
    let long = long_key("a");
    each_seed(|seed| {
        for (again, expected) in [
            (Command::EndInterest(HEAD), (0, 0)),
            (current_only(HEAD, "demo/data"), (2, 1)),
        ] {
            let sim = Sim::new(seed);
            let (peer, engine, _received) = answering_session(&sim);
            let _met = counted_subscriber(&engine, "demo/*");
            sent(&sim, &peer, current_only(HEAD, long));
            sent(&sim, &peer, again);
            sent(&sim, &peer, current_only(LAST, long));
            read_while_its_place_is_held(&engine, 3, || {});
            fenced(&sim, &engine, &peer);
            assert_eq!(
                (answers_to(&peer, HEAD), answers_to(&peer, LAST)),
                (expected, (1, 1)),
                "seed {seed:#x}"
            );
        }
    });
}
