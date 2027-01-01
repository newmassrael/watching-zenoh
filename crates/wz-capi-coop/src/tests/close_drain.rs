// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a session's close does with the reliable puts it accepted and its link has not written:
//! each link writes what it holds before its stream ends, whether or not the close is told to its
//! peer (`TxQueueConf::tells_its_end`), which decides only whether a Close goes behind it. The
//! close waits for the stream's room for as long as it lets its peer be silent, the lease the peer
//! said, and for its linger in all, so a peer that reads slowly still has it all and
//! one that reads nothing holds the close no longer than that. The tests run in the
//! simulated world (`tests::sim`) under each seed of its list, the session dialling the world's
//! stand-in over a stream whose room the test withholds and gives.

use wz_capi_port::{FanoutError, SessionDrive, WireKey};
use wz_runtime_coop::ClockSource;
use wz_session_core::locality::Locality;
use wz_session_core::publish_options::PublishOptions;
use wz_session_core::qos::CongestionControl;
use wz_session_core::reliability::Reliability;
use wz_session_core::session_init_params::TxQueueConf;
use wz_session_core::WhatAmI;

use super::sim::{
    each_seed, room_again, room_for_one_write, speak_beside, IpEngine, Sim, StandIn, STAND_IN_AT,
};
use super::{CatchAll, ROUTER_ZID};
use crate::{CoopConfig, EngineHold};

/// The puts a slow peer is sent before the close.
const PUTS: usize = 4;

const KEY: &str = "demo/close";

const LINGER_US: u64 = wz_session_core::caps::LINK_CLOSE_LINGER_US as u64;

/// The cases of a close: told to its peer or not, as a client and as a peer that dialled the
/// stand-in.
const CASES: [(bool, WhatAmI); 4] = [
    (true, WhatAmI::Client),
    (true, WhatAmI::Peer),
    (false, WhatAmI::Client),
    (false, WhatAmI::Peer),
];

/// Whether a link keeps what its stream did not take of a put and writes it at a later step, or at
/// its close. Where none does a put is written whole in its own call, or refused there.
const KEEPS_REST: bool = cfg!(wz_runtime_link_owes);

/// The reliable, blocking put of the `n`th value to the session's remote faces.
fn put(engine: &IpEngine, n: usize) -> Result<usize, FanoutError> {
    let value = [u8::try_from(n).expect("a few puts")];
    let opts = PublishOptions::put()
        .with_locality(Locality::Remote)
        .with_reliability(Reliability::Reliable)
        .with_congestion_control(CongestionControl::Block);
    engine.publish_on_wire_all(KEY, &WireKey::literal(), &value, &opts)
}

/// A session whose close is told where `tells`, as `whatami`, dialling the world's stand-in over TCP, at rest after
/// its open, and the stand-in, which keeps what it is sent. A lane of its links holds one batch, as
/// a link of the arena does whatever its queue says, so each put waits for the one before it where a
/// link has lanes of its own (`link-pipeline`) too.
fn opened(sim: &Sim, tells: bool, whatami: WhatAmI) -> (StandIn, EngineHold<IpEngine>) {
    let router = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::Held);
    let base = sim.config();
    let engine = sim.open_ip(
        base.with(|config| CoopConfig {
            whatami,
            tx_queue: TxQueueConf {
                sizes: [1; wz_session_core::qos::Priority::NUM],
                ..config.tx_queue
            },
            ..config
        })
        .dial(vec![format!("tcp/{STAND_IN_AT}")])
        .telling(tells),
    );
    sim.rest(&engine);
    (router, engine)
}

/// The puts of [`KEY`] the stand-in read.
fn heard(router: &StandIn) -> usize {
    router.seen(|s| s.samples.iter().filter(|(key, _)| key == KEY).count())
}

/// Reliable puts made to a peer that reads one message each time a sender waits for its room all
/// reach it, the last of them, which a link that keeps a rest still owes when the session closes,
/// written by the close once the peer reads again: where the close writes no Close as where it
/// writes one. The CONTROL is the peer before the close, which read every put but the
/// owed one.
/// Turned red by a close that lets a link go without writing what it holds where its peer is told
/// nothing (`LinkSupervisor::end_faces` in `wz-runtime-coop`), which loses the last put.
#[test]
fn a_close_writes_the_puts_it_accepted_told_or_not() {
    each_seed(|seed| {
        for (tells, whatami) in CASES {
            let sim = Sim::new(seed);
            let (router, engine) = opened(&sim, tells, whatami);
            sim.withhold_room(STAND_IN_AT);
            for n in 0..PUTS {
                // The peer reads the message owed before this put once the put waits for room.
                sim.beside_withheld_room(|| room_for_one_write(STAND_IN_AT));
                assert!(
                    put(&engine, n).is_ok(),
                    "CONTROL told {tells} as {whatami:?}: put {n} accepted"
                );
            }
            assert_eq!(
                engine.owes_write(),
                KEEPS_REST,
                "CONTROL told {tells} as {whatami:?}: whether the stream owes the last put"
            );
            sim.turns_to_rest();
            assert_eq!(
                heard(&router),
                PUTS - usize::from(KEEPS_REST),
                "CONTROL told {tells} as {whatami:?}: the peer read every put but the owed one"
            );
            // The peer reads again while the close waits for the stream's room.
            sim.beside_withheld_room(|| room_again(STAND_IN_AT));
            SessionDrive::close(&*engine);
            sim.turns_to_rest();
            assert_eq!(
                heard(&router),
                PUTS,
                "told {tells} as {whatami:?}: every put the session sent reached the peer"
            );
        }
    });
}

/// A close reads out a peer that speaks without pause, and so ends each wait for its input early,
/// for the whole linger of the session's clock, whether the session may have one link or many.
/// Turned red by a close that counts such a wait as what it asked for: the close of a session of one
/// link does so where it leaves the peer to the link's drop, which reads no clock
/// (`Session::let_go_links`).
#[test]
fn a_close_beside_a_peer_that_speaks_without_pause_lasts_its_linger() {
    const SPOKEN_US: u64 = 100;
    let sim = Sim::new(wz_host_test_support::seeds::SEEDS[0]);
    let (router, engine) = opened(&sim, true, WhatAmI::Client);
    sim.reset_takes_unread();
    router.freeze();
    // A peer sent nothing of the program's is not waited for.
    assert!(put(&engine, 0).is_ok(), "CONTROL: a put is accepted");
    let clock = sim.clock();
    let from_us = clock.now_us();
    let beside = clock.clone();
    sim.beside_stream_waits(move || {
        beside.advance_us(SPOKEN_US);
        speak_beside(STAND_IN_AT);
    });
    SessionDrive::close(&*engine);
    assert_eq!(clock.now_us() - from_us, LINGER_US);
}

/// A session closed from inside a callback of its read leaves its peers to that read, which reads
/// one that speaks without pause for the whole linger of the session's clock too. The CONTROL is the
/// call that closed it. What the close left is not known in that call, and is once the read returned.
/// Turned red by a read that lets a closed link go with its peer unread, whose
/// drop counts each wait as what it asked for (`Session::read_ends`): it lets go in a tenth of the
/// linger; and by a report that takes a link not let go of for none (`Session::close_report`), or counts
/// the subscriber let go of before its link as a message the peer was owed
/// (`Session::count_untold_links`).
#[test]
fn a_read_whose_callback_closed_the_session_reads_its_peer_for_the_linger() {
    use std::sync::{Arc, Mutex};
    use wz_session_core::sink::SampleRef;
    const SPOKEN_US: u64 = 100;
    let sim = Sim::new(wz_host_test_support::seeds::SEEDS[0]);
    let (router, engine) = opened(&sim, true, WhatAmI::Client);
    let clock = sim.clock();
    let closed_at = Arc::new(Mutex::new(Vec::new()));
    let (session, now, at) = (
        EngineHold::downgrade(&engine),
        clock.clone(),
        closed_at.clone(),
    );
    engine
        .declare_entity_on_wire(
            KEY,
            WireKey::literal(),
            None,
            wz_capi_port::ListenerAsk::subscriber(
                Locality::Any,
                wz_capi_port::SubscriberSink::shared(move |_: &SampleRef<'_>| {
                    at.lock().unwrap().push(now.now_us());
                    let engine = session.upgrade().expect("the session calling back");
                    SessionDrive::close(&*engine);
                    #[cfg(feature = "link-facts")]
                    assert_eq!(engine.close_report(), crate::CloseReport::Pending);
                }),
            ),
        )
        .expect("an open session declares a subscriber");
    sim.rest(&engine);
    sim.reset_takes_unread();
    router.push(KEY, b"last");
    sim.turn();
    router.freeze();
    let beside = clock.clone();
    sim.beside_stream_waits(move || {
        beside.advance_us(SPOKEN_US);
        speak_beside(STAND_IN_AT);
    });
    assert!(
        SessionDrive::step_once(&*engine, 0).is_err(),
        "the read finds the session closed"
    );
    let closed_at = closed_at.lock().unwrap().clone();
    assert_eq!(closed_at.len(), 1, "CONTROL: closed there");
    assert_eq!(clock.now_us() - closed_at[0], LINGER_US);
    #[cfg(feature = "link-facts")]
    assert_eq!(
        engine.close_report(),
        crate::CloseReport::Over(Default::default())
    );
}

/// A close whose stream never has room again ends within the link's linger, told or not: the close waits for a slow peer and not for one that
/// reads nothing, and what the stream did not take is not written. A close with nothing to write, no
/// put owed and no Close to tell, waits for no room. The CONTROL is the put the stream owes
/// before the close, where a link keeps a rest. Turned red by a close that waits without bound on a stream that
/// takes nothing, or by one that does not wait at all where its peer is told nothing
/// (`LinkSupervisor::end_faces`).
#[test]
fn a_close_on_a_stream_that_takes_nothing_ends_within_its_window() {
    each_seed(|seed| {
        for (tells, whatami) in CASES {
            let sim = Sim::new(seed);
            let (router, engine) = opened(&sim, tells, whatami);
            sim.withhold_room(STAND_IN_AT);
            if KEEPS_REST {
                assert!(put(&engine, 0).is_ok(), "CONTROL: the put accepted");
            }
            assert_eq!(
                engine.owes_write(),
                KEEPS_REST,
                "CONTROL told {tells} as {whatami:?}: whether the stream owes the put"
            );
            let before_us = sim.clock().now_us();
            SessionDrive::close(&*engine);
            let waited_us = sim.clock().now_us() - before_us;
            assert_eq!(
                waited_us > 0,
                KEEPS_REST || tells,
                "told {tells} as {whatami:?}: whether the close waited for the stream's room"
            );
            assert!(
                waited_us <= LINGER_US,
                "told {tells} as {whatami:?}: within its linger, {waited_us} us"
            );
            assert!(
                SessionDrive::is_closed(&*engine),
                "told {tells} as {whatami:?}: closed"
            );
            sim.turns_to_rest();
            assert_eq!(
                heard(&router),
                0,
                "told {tells} as {whatami:?}: the peer read none"
            );
        }
    });
}

/// A get that stands as its session closes is let go of before the close waits for the room of a link
/// that owes its peer a write, in a session of one link as in one of several. The CONTROL is the
/// close, which waited for that room.
/// Turned red by a close that ends its link, or drains it, before it ends the gets
/// (`Session::close`).
#[cfg(feature = "query")]
#[test]
fn a_get_is_let_go_of_before_the_close_waits_for_its_links_room() {
    use super::sim::SetClock;
    use std::sync::{Arc, Mutex};
    use wz_capi_port::{GetOf, GetOrder, ReplyCallback};
    use wz_session_core::reply_sink::ReplyRef;

    /// Notes the world's clock as the get's callback is let go of.
    struct LetGo(SetClock, Arc<Mutex<Option<u64>>>);
    impl Drop for LetGo {
        fn drop(&mut self) {
            *self.1.lock().unwrap() = Some(self.0.now_us());
        }
    }

    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (_router, engine) = opened(&sim, true, WhatAmI::Client);
        let ended = Arc::<Mutex<Option<u64>>>::default();
        let held = LetGo(sim.clock(), Arc::clone(&ended));
        let opts = super::get::remote_get();
        let issued = engine.issue_get(
            &GetOrder::plain("demo/ask", &WireKey::literal(), GetOf::Query(opts.ask())),
            None,
            ReplyCallback::shared(move |_: &ReplyRef<'_>| {
                let _ = &held;
            }),
        );
        assert_eq!(issued, Ok(1), "CONTROL: seed {seed:#x}");
        sim.withhold_room(STAND_IN_AT);
        assert_eq!(
            *ended.lock().unwrap(),
            None,
            "CONTROL: seed {seed:#x}: the get stands"
        );
        let before_us = sim.clock().now_us();
        SessionDrive::close(&*engine);
        assert!(
            sim.clock().now_us() > before_us,
            "CONTROL: seed {seed:#x}: the close waited for the stream's room"
        );
        assert_eq!(
            *ended.lock().unwrap(),
            Some(before_us),
            "seed {seed:#x}: the get went before that wait"
        );
    });
}

/// A get's callback that closes the session as the close lets go of it: both closes return, the
/// callback goes once, and the peer is told the session's end. Turned red by a close that waits for
/// the drop it is made in, or whose nested close ends nothing and leaves the outer one nothing to do.
#[cfg(feature = "query")]
#[test]
fn a_close_from_a_gets_drop_in_the_close_ends_the_session_once() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;
    use wz_capi_port::{GetOf, GetOrder, ReplyCallback};
    use wz_session_core::reply_sink::ReplyRef;

    /// Closes the session as the get's callback is let go of.
    struct Closes(EngineHold<IpEngine>, Arc<AtomicUsize>);
    impl Drop for Closes {
        fn drop(&mut self) {
            self.1.fetch_add(1, Ordering::SeqCst);
            SessionDrive::close(&*self.0);
        }
    }

    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (router, engine) = opened(&sim, true, WhatAmI::Client);
        let dropped = Arc::<AtomicUsize>::default();
        let held = Closes(engine.clone(), Arc::clone(&dropped));
        let opts = super::get::remote_get();
        let issued = engine.issue_get(
            &GetOrder::plain("demo/ask", &WireKey::literal(), GetOf::Query(opts.ask())),
            None,
            ReplyCallback::shared(move |_: &ReplyRef<'_>| {
                let _ = &held;
            }),
        );
        assert_eq!(issued, Ok(1), "CONTROL: seed {seed:#x}");
        SessionDrive::close(&*engine);
        assert_eq!(dropped.load(Ordering::SeqCst), 1, "seed {seed:#x}: once");
        assert!(SessionDrive::is_closed(&*engine), "seed {seed:#x}");
        sim.turns_to_rest();
        assert!(router.ended(), "seed {seed:#x}: the peer was told");
    });
}

/// A put whose door read the session open, the program's close beginning only after that reading,
/// as it would on another thread, is taken as any put made before the close: the engine sends it
/// on the link the close has not ended yet, so its answer is the send's and nothing of the session
/// stalls. The door's one reading (`Session::life`) is where a write and a close are ordered, as
/// zenoh-pico's session check is read once at its door (`vendor/zenoh-pico/src/api/api.c` @
/// `_z_session_weak_upgrade_if_open(&pub->_zn);`). The CONTROL is the door's reading once the
/// close began, closed. Turned red by a put body that reads the close's mark again and refuses a
/// put its door took.
#[test]
fn a_put_its_door_took_before_the_close_began_is_sent() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (router, engine) = opened(&sim, false, WhatAmI::Peer);
        assert!(
            !engine.life().is_closed(),
            "seed {seed:#x}: the door reads the session open"
        );
        engine.mark_closing();
        assert!(
            engine.life().is_closed(),
            "CONTROL: seed {seed:#x}: a door once the close began"
        );
        let sent = put(&engine, 0);
        assert!(
            sent.is_ok(),
            "seed {seed:#x}: the put its door took: {sent:?}"
        );
        sim.turns_to_rest();
        assert_eq!(
            heard(&router),
            1,
            "seed {seed:#x}: the peer read the put on the link the close has not ended"
        );
        SessionDrive::close(&*engine);
    });
}

/// A link whose lease ran out, its peer silent and reading nothing, is closed by the read that
/// finds the lease's end with one attempt at what it owes and its Close, waiting for nothing, in
/// either case: a peer that is gone holds no read of the session, and so none of the session's
/// other faces, for the close's window, which a live peer's close is given. The clock moves past
/// the lease at once, as on a host that slept, and the next read finds the end. The CONTROL is the
/// put the stream owes when the lease runs out, where a link keeps a rest; where none does the Close
/// alone finds the stream full. Turned red by a close of a link lost to its lease
/// that waits for its stream's room (`SessionLinkActions::note_end`).
#[test]
fn a_link_whose_lease_ran_out_is_closed_waiting_for_nothing() {
    /// What the read may spend on the lease's end: under the finest wait of the close's clock.
    const AT_ONCE_US: u64 = 1_000;
    /// The most steps of the read, none of which waits, until it tells the face lost.
    const STEPS: usize = 16;
    each_seed(|seed| {
        for (tells, whatami) in CASES {
            let sim = Sim::new(seed);
            let lease_ms = sim.config().lease_ms;
            let (router, engine) = opened(&sim, tells, whatami);
            sim.withhold_room(STAND_IN_AT);
            if KEEPS_REST {
                assert!(put(&engine, 0).is_ok(), "CONTROL: the put accepted");
            }
            assert_eq!(
                engine.owes_write(),
                KEEPS_REST,
                "CONTROL told {tells} as {whatami:?}: whether the stream owes the put"
            );
            router.freeze();
            sim.advance_ms(lease_ms + 1);
            let from = sim.clock().now_us();
            for _ in 0..STEPS {
                if engine.faces_up() == 0 {
                    break;
                }
                let _ = SessionDrive::step_once(&*engine, 0);
            }
            let spent = sim.clock().now_us() - from;
            assert_eq!(
                engine.faces_up(),
                0,
                "told {tells} as {whatami:?}: the read after the lease's end lost the face \
                 (seed {seed:#x})"
            );
            assert!(
                spent < AT_ONCE_US,
                "told {tells} as {whatami:?}: the read spent {spent} us closing a link whose peer \
                 is gone (seed {seed:#x})"
            );
        }
    });
}

/// A close that waits for its stream's room holds nothing of the session at the wait, so a peer
/// whose reader needs the session first is read: the hold is the thread's mark of a session's lock.
/// A read made meanwhile leaves the link to the close, which writes the put it owes. CONTROL: the
/// close waited for the room. Turned red by a drain made under the session's lock
/// (`Session::drain_links`), and by a read that lets go of a link the close still writes
/// (`Session::close_row`).
#[cfg(all(wz_runtime_link_owes, feature = "listen", feature = "threads"))]
#[test]
fn a_close_waits_for_room_with_nothing_held_and_a_read_beside_it_lets_go_of_no_link() {
    use std::cell::Cell;
    use std::rc::Rc;

    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (router, engine) = opened(&sim, true, WhatAmI::Peer);
        sim.withhold_room(STAND_IN_AT);
        assert!(put(&engine, 0).is_ok(), "CONTROL: the put accepted");
        assert!(engine.owes_write(), "CONTROL: the stream owes the put");
        let held = Rc::new(Cell::new(None));
        let beside_read = Rc::new(Cell::new((false, 0)));
        let left = beside_read.clone();
        let (finds, reads) = (held.clone(), engine.clone());
        sim.beside_withheld_room(move || {
            let any_held = wz_platform::sync::SessionHeld::any_here();
            finds.set(Some(any_held));
            if !any_held {
                // A read beside the wait finds the session closed, and one past that look, at its
                // rows as the close began, leaves the link to the close.
                let read = SessionDrive::step_once(&*reads, 0);
                let let_go = reads.let_go_links(u64::MAX, &mut crate::engine::HoldersWait::new());
                left.set((read.is_err() && !let_go, reads.links_held()));
            }
            room_again(STAND_IN_AT);
        });
        SessionDrive::close(&*engine);
        assert_eq!(
            held.get(),
            Some(false),
            "seed {seed:#x}: whether the session is held at the close's wait"
        );
        assert_eq!(
            beside_read.get(),
            (true, 1),
            "seed {seed:#x}: a read beside the wait refused, and the links left to the close"
        );
        sim.turns_to_rest();
        assert_eq!(heard(&router), 1, "seed {seed:#x}: the put owed written");
    });
}

/// The lines of the links' log that say what never left, of those this thread wrote since the last
/// ask.
#[cfg(all(wz_runtime_link_owes, feature = "link-facts"))]
fn said_unwritten() -> Vec<String> {
    let mut said = super::warnings::take_of_links();
    said.retain(|line| line.contains("never left"));
    said
}

/// How the link of a put that is answered as sent, and that its stream never took, comes to end.
#[cfg(all(wz_runtime_link_owes, feature = "link-facts"))]
#[derive(Clone, Copy, Debug, PartialEq)]
enum Ends {
    /// By the session's close, so many puts having waited for the link's room and been refused.
    Closed { waited: usize },
    /// By its peer's silence past the lease, read by a session that stands and closes after.
    Lease,
    /// As its peer leaves the stream, read by a session that stands and closes after.
    Left(super::sim::Leaves),
}

/// A put answered as sent that never leaves is told to the log in one line, by its number and its
/// bytes, and counted among the messages the session's links lost, however its link ends: by a close
/// that gives up on the peer's room, whether or not the lease ran out in it, by the lease of a session
/// that stands, and by the stream's end. The CONTROL is a peer that reads again, whose put arrives and
/// is told of by no line. Turned red by a link that lets go of what it holds and says so for one of
/// its ends alone (`EngineState::say_never_left`), or that counts a put its caller was told was refused.
#[cfg(all(wz_runtime_link_owes, feature = "link-facts"))]
#[test]
fn a_put_answered_as_sent_that_never_leaves_is_told_however_its_link_ends() {
    super::warnings::keep();
    let mut wrong = Vec::new();
    for (tells, whatami) in CASES {
        for ends in [
            Ends::Closed { waited: 0 },
            Ends::Closed { waited: 1 },
            Ends::Closed { waited: 2 },
            Ends::Lease,
            Ends::Left(super::sim::Leaves::CloseThenEnd),
            Ends::Left(super::sim::Leaves::End),
            Ends::Left(super::sim::Leaves::Reset),
        ] {
            let sim = Sim::new(wz_host_test_support::seeds::SEEDS[0]);
            let (router, engine) = opened(&sim, tells, whatami);
            let _ = said_unwritten();
            sim.withhold_room(STAND_IN_AT);
            assert!(put(&engine, 0).is_ok(), "CONTROL: the put accepted");
            assert!(engine.owes_write(), "CONTROL: the stream owes the put");
            match ends {
                Ends::Closed { waited } => {
                    for n in 0..waited {
                        assert!(put(&engine, 1 + n).is_err(), "CONTROL: no room");
                    }
                }
                Ends::Lease => {
                    router.freeze();
                    sim.advance_ms(sim.config().lease_ms + 1);
                    sim.reads_until(&engine, "the lease's end", || engine.faces_up() == 0);
                }
                Ends::Left(leaves) => {
                    super::sim::leave_stream_beside(STAND_IN_AT, leaves);
                    sim.reads_until(&engine, "the stream's end", || engine.faces_up() == 0);
                }
            }
            SessionDrive::close(&*engine);
            sim.turns_to_rest();
            assert_eq!(heard(&router), 0, "CONTROL: {ends:?}");
            let (said, counted) = (said_unwritten(), engine.messages_lost_on_the_books());
            let once = said.len() == 1 && said[0].contains("1 messages of ");
            if !once || counted != 1 {
                wrong.push(format!(
                    "told {tells} as {whatami:?}, {ends:?}: counted {counted}, said {said:?}"
                ));
            }
        }
        let sim = Sim::new(wz_host_test_support::seeds::SEEDS[0]);
        let (router, engine) = opened(&sim, tells, whatami);
        sim.withhold_room(STAND_IN_AT);
        assert!(put(&engine, 0).is_ok(), "CONTROL: the put accepted");
        sim.beside_withheld_room(|| room_again(STAND_IN_AT));
        SessionDrive::close(&*engine);
        sim.turns_to_rest();
        assert_eq!(heard(&router), 1, "CONTROL: a peer that reads again");
        assert_eq!(said_unwritten(), Vec::<String>::new(), "CONTROL: it left");
        assert_eq!(engine.messages_lost_on_the_books(), 0, "CONTROL: it left");
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// Puts that wait unwritten in the program's open batch window are told in the one line of their link's
/// end as well, each by its number: where the stream ends under the session, and where the session closes
/// on a peer that reads nothing. The CONTROL is a peer that reads, which hears each as the session
/// closes, none told lost. Turned red by a window let go of with its link that says nothing
/// (`LinkTx::count_never_left`), or whose one frame is counted lost never or twice
/// (`LinkTx::count_lost_frame`).
#[cfg(all(wz_runtime_link_owes, feature = "link-facts"))]
#[test]
fn the_puts_of_an_open_window_are_told_with_their_links_end() {
    use wz_capi_port::BatchStep;
    #[derive(Clone, Copy, Debug, PartialEq)]
    enum Window {
        Reads,
        ReadsNothing,
        Ends,
    }
    super::warnings::keep();
    for (tells, whatami) in CASES {
        for peer in [Window::Reads, Window::ReadsNothing, Window::Ends] {
            let sim = Sim::new(wz_host_test_support::seeds::SEEDS[0]);
            let (router, engine) = opened(&sim, tells, whatami);
            let _ = said_unwritten();
            assert_eq!(engine.batch_all(BatchStep::Start), 1, "CONTROL: the window");
            for n in 0..PUTS {
                assert!(put(&engine, n).is_ok(), "CONTROL: the put accepted");
            }
            match peer {
                Window::Reads => {}
                Window::ReadsNothing => sim.withhold_room(STAND_IN_AT),
                Window::Ends => {
                    super::sim::leave_stream_beside(STAND_IN_AT, super::sim::Leaves::Reset);
                    sim.reads_until(&engine, "the stream's end", || engine.faces_up() == 0);
                }
            }
            SessionDrive::close(&*engine);
            sim.turns_to_rest();
            let of = format!("told {tells} as {whatami:?}, {peer:?}");
            let (said, counted) = (said_unwritten(), engine.messages_lost_on_the_books());
            if peer == Window::Reads {
                assert_eq!((heard(&router), counted), (PUTS, 0), "{of}: {said:?}");
                assert_eq!(said, Vec::<String>::new(), "{of}");
            } else {
                assert_eq!(
                    (heard(&router), counted),
                    (0, PUTS as u64),
                    "{of}: {said:?}"
                );
                let told = format!("{PUTS} messages of ");
                assert!(said.len() == 1 && said[0].contains(&told), "{of}: {said:?}");
                #[cfg(feature = "session-counts")]
                assert_eq!(
                    engine.frames_lost_on_the_books(),
                    1,
                    "{of}: the window's frame"
                );
            }
        }
    }
}
