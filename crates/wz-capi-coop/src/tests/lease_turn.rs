// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The keep-alives of a session sent beside its read (`CoopEngine::lease_turn`): a turn with no
//! read at all sends the KeepAlive of each tick the line was silent in, once, and a session whose
//! config leaves its keep-alives to the read, or that is closed, refuses the turn. Where the sends
//! are paced (`tx-paced-batching`), the turn writes what a face held at the batching time limit.

use wz_capi_port::SessionDrive;

use super::sim::{each_seed, Sim, STAND_IN_AT};
use super::CatchAll;
use crate::{CoopConfig, LeaseBesideRead, LeaseTurnRefused};

/// The lease the session advertises, short so the ticks pass in a few moves of the clock.
const LEASE_MS: u64 = 600;

/// Turns of the keep-alives, each where the last said the next is owed, with no read between them:
/// a KeepAlive leaves for each silent tick, each turn reaches the face, and a second turn at the
/// same instant ends no tick again. The first tick may have spoken in the bring-up; the three after
/// it are silent. Turned red by a turn that leaves the keep-alive to the read, one that owes its
/// next turn past the tick, or one that answers a tick it did not end.
#[test]
fn a_lease_turn_sends_the_keep_alive_of_each_silent_tick_with_no_read() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let _router = sim.stand_in(CatchAll::None);
        let engine = sim.open(CoopConfig {
            lease_ms: LEASE_MS,
            lease_beside_read: Some(LeaseBesideRead),
            ..sim.config()
        });
        let mut turn = engine
            .lease_turn()
            .expect("a session that sends them beside its read");
        let (mut sent, mut left) = (0, 0);
        for _ in 0..4 {
            assert!(
                (1..=LEASE_MS).contains(&turn.next_in_ms),
                "the next turn is owed within the tick: {}",
                turn.next_in_ms
            );
            sim.advance_ms(turn.next_in_ms);
            let before = sim.addressed_to(STAND_IN_AT);
            turn = engine.lease_turn().expect("the session is open");
            left += sim.addressed_to(STAND_IN_AT) - before;
            sent += turn.sent;
            let again = engine.lease_turn().expect("the session is open");
            assert_eq!(again.sent, 0, "a tick is ended once");
        }
        assert!(sent >= 3, "{sent} KeepAlives for four ticks with no read");
        assert!(
            left >= sent,
            "{sent} KeepAlives sent, {left} datagrams left"
        );
        SessionDrive::close(&*engine);
        assert_eq!(engine.lease_turn(), Err(LeaseTurnRefused::Closed));
    });
}

/// A session whose config leaves its keep-alives to its read refuses a turn beside it, and sends
/// nothing. Turned red by a turn that sends what the session's contract does not.
#[test]
fn a_session_whose_read_sends_its_keep_alives_refuses_a_lease_turn() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let _router = sim.stand_in(CatchAll::None);
        let engine = sim.open(CoopConfig {
            lease_ms: LEASE_MS,
            ..sim.config()
        });
        sim.advance_ms(LEASE_MS);
        let before = sim.addressed_to(STAND_IN_AT);
        assert_eq!(engine.lease_turn(), Err(LeaseTurnRefused::InRead));
        assert_eq!(sim.addressed_to(STAND_IN_AT), before, "nothing was sent");
    });
}

/// Paced sends (`CoopEngine::pace_all`) on a client of a datagram stand-in, the session's clock
/// standing still between the puts of a burst, so every put after the first is inside the quiet
/// floor. The datagrams the session addresses to the stand-in are its writes.
#[cfg(feature = "tx-paced-batching")]
mod paced {
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::SeqCst};
    use std::sync::{mpsc, Arc};
    use std::task::{Wake, Waker};
    use std::time::Duration;

    use wz_capi_port::{FanoutError, WireKey};
    use wz_session_core::locality::Locality;
    use wz_session_core::publish_options::PublishOptions;
    use wz_session_core::qos::CongestionControl;
    use wz_session_core::session_init_params::{HeldDrop, TxQueueConf};

    use super::super::sim::{each_seed, Sim, SimEngine, StandIn, STAND_IN_AT};
    use super::super::CatchAll;
    use super::LEASE_MS;
    use crate::{CoopConfig, EngineHold, LeaseBesideRead};

    /// The key every put of these tests is on.
    const KEY: &str = "demo/paced";

    /// The wakes of the thread beside the read, counted.
    struct Wakes(AtomicUsize);

    impl Wake for Wakes {
        fn wake(self: Arc<Self>) {
            self.wake_by_ref();
        }

        fn wake_by_ref(self: &Arc<Self>) {
            self.0.fetch_add(1, SeqCst);
        }
    }

    /// A client that sends its keep-alives beside its read, brought up with the stand-in, and the
    /// batching time limit of its queue.
    fn open(sim: &Sim) -> (EngineHold<SimEngine>, u64) {
        open_as(sim, sim.config().tx_queue.held_drop)
    }

    /// [`open`]'s client, whose queue answers a put that may be dropped and finds its face held
    /// as `held_drop` says.
    fn open_as(sim: &Sim, held_drop: HeldDrop) -> (EngineHold<SimEngine>, u64) {
        let config = sim.config();
        let config = CoopConfig {
            lease_ms: LEASE_MS,
            lease_beside_read: Some(LeaseBesideRead),
            tx_queue: TxQueueConf {
                held_drop,
                ..config.tx_queue
            },
            ..config
        };
        let limit_us = config.tx_queue.batching_time_limit_us;
        let engine = sim.open(config);
        sim.rest(&engine);
        (engine, limit_us)
    }

    /// Pace `engine`'s sends, woken through a new count of wakes: the count.
    fn pace(engine: &EngineHold<SimEngine>) -> Arc<Wakes> {
        let wakes = Arc::new(Wakes(AtomicUsize::new(0)));
        assert_eq!(
            engine.pace_all(Some(Waker::from(wakes.clone()))),
            1,
            "the one face is paced"
        );
        wakes
    }

    /// The payload of the `n`th put.
    fn payload(n: usize) -> Vec<u8> {
        format!("paced {n}").into_bytes()
    }

    /// The `n`th put on [`KEY`], which the session sends.
    fn put(engine: &EngineHold<SimEngine>, n: usize) {
        let remote = PublishOptions::put().with_locality(Locality::Remote);
        engine
            .publish_on_wire_all(KEY, &WireKey::literal(), &payload(n), &remote)
            .expect("the put is sent");
    }

    /// The `n`th put on [`KEY`], one the session may drop: what the session answered.
    fn drop_put(engine: &SimEngine, n: usize) -> Result<usize, FanoutError> {
        engine.publish_on_wire_all(
            KEY,
            &WireKey::literal(),
            &payload(n),
            &PublishOptions::put()
                .with_locality(Locality::Remote)
                .with_congestion_control(CongestionControl::Drop),
        )
    }

    /// The payloads of the puts on [`KEY`] `router` received, in order.
    fn received(router: &StandIn) -> Vec<Vec<u8>> {
        router.seen(|seen| {
            seen.samples
                .iter()
                .filter(|(key, _)| key == KEY)
                .map(|(_, value)| value.clone())
                .collect()
        })
    }

    /// CONTROL first: before the session is paced, each put of a burst made at one instant is a
    /// datagram of its own. Paced, the first put of the next burst leaves at once and the rest
    /// stay in its frame, the thread beside the read woken once; a turn before the batching time
    /// limit writes none of them and owes the next turn within it, the turn past it writes them
    /// in one datagram, and the stand-in receives every put once, in order. Stopping the pacing
    /// leaves each put a datagram again. Turned red by a paced put written inside the floor, by a
    /// face the pacing does not reach, by a turn that leaves the held tail, or by a put lost or
    /// reordered in the hold.
    #[test]
    fn a_paced_burst_leaves_in_two_writes_and_arrives_whole() {
        each_seed(|seed| {
            let sim = Sim::new(seed);
            let router = sim.stand_in(CatchAll::Held);
            let (engine, limit_us) = open(&sim);
            let before = sim.addressed_to(STAND_IN_AT);
            for n in 0..3 {
                put(&engine, n);
            }
            assert_eq!(
                sim.addressed_to(STAND_IN_AT) - before,
                3,
                "CONTROL: a datagram a put"
            );
            let wakes = pace(&engine);
            sim.advance_ms(1);
            let before = sim.addressed_to(STAND_IN_AT);
            for n in 3..8 {
                put(&engine, n);
            }
            assert_eq!(
                sim.addressed_to(STAND_IN_AT) - before,
                1,
                "the first put of the burst leaves, the four after it are held"
            );
            assert_eq!(wakes.0.load(SeqCst), 1, "woken once, where the hold began");
            let turn = engine.lease_turn().expect("the session is open");
            let mut keep_alives = turn.sent;
            assert!(
                (1..=limit_us).contains(&turn.next_in_us),
                "the next turn is owed within the limit: {}",
                turn.next_in_us
            );
            assert_eq!(
                sim.addressed_to(STAND_IN_AT) - before - keep_alives,
                1,
                "nothing is written before the limit"
            );
            sim.advance_ms(limit_us.div_ceil(1_000));
            let turn = engine.lease_turn().expect("the session is open");
            keep_alives += turn.sent;
            assert_eq!(
                sim.addressed_to(STAND_IN_AT) - before - keep_alives,
                2,
                "the turn past the limit wrote the four in one datagram"
            );
            sim.rest(&engine);
            let received: Vec<Vec<u8>> = router.seen(|seen| {
                seen.samples
                    .iter()
                    .filter(|(key, _)| key == KEY)
                    .map(|(_, value)| value.clone())
                    .collect()
            });
            assert_eq!(received, (0..8).map(payload).collect::<Vec<_>>());
            assert_eq!(engine.pace_all(None), 0, "no face is paced");
            let before = sim.addressed_to(STAND_IN_AT);
            put(&engine, 8);
            put(&engine, 9);
            assert_eq!(
                sim.addressed_to(STAND_IN_AT) - before,
                2,
                "unpaced again: a datagram a put"
            );
        });
    }

    /// A put after the peer spoke leaves at once, inside the quiet floor, with what was held: a
    /// turn of a conversation, which pacing never holds back, so a round trip is not slowed by
    /// it. CONTROL: the put before the peer spoke is held. Turned red by a pacing that reads the
    /// floor alone.
    #[test]
    fn a_paced_put_after_the_peer_spoke_leaves_at_once() {
        each_seed(|seed| {
            let sim = Sim::new(seed);
            let router = sim.stand_in(CatchAll::Held);
            let (engine, _) = open(&sim);
            let _wakes = pace(&engine);
            sim.advance_ms(1);
            let before = sim.addressed_to(STAND_IN_AT);
            put(&engine, 0);
            put(&engine, 1);
            assert_eq!(
                sim.addressed_to(STAND_IN_AT) - before,
                1,
                "CONTROL: nothing heard, the second put is held"
            );
            router.push("demo/answer", b"answer");
            sim.rest(&engine);
            let before = sim.addressed_to(STAND_IN_AT);
            put(&engine, 2);
            assert_eq!(
                sim.addressed_to(STAND_IN_AT) - before,
                1,
                "heard since the write: the held put and this one leave at once"
            );
            sim.rest(&engine);
            let received =
                router.seen(|seen| seen.samples.iter().filter(|(key, _)| key == KEY).count());
            assert_eq!(received, 3, "every put arrived");
        });
    }

    /// Under zenoh's queue profile (`HeldDrop::WaitForRoom`, the profile of the sessions the C
    /// ABI's host build and the zenoh API open), a put that may be dropped, made while a turn of
    /// the keep-alives holds the face to write what the pacing held, waits for the turn to let go
    /// of the face and is sent, as upstream's put waits for its stage's lock behind the transmit
    /// task (`io/zenoh-transport/src/common/pipeline.rs` @
    /// `let mut queue = zlock!(self.stage_in[idx]);`). The turn runs on a thread of its own and is
    /// held inside its write until a third thread lets it go. CONTROL: unpaced, a turn at the same
    /// moment writes nothing, so no put can meet it. Turned red by a put dropped behind the turn's
    /// write, by one written past it, or by a put lost.
    #[test]
    fn a_put_beside_a_paced_turns_write_waits_for_it_where_the_queue_waits_for_room() {
        each_seed(|seed| {
            let sim = Sim::new(seed);
            let router = sim.stand_in(CatchAll::Held);
            let (engine, limit_us) = open_as(&sim, HeldDrop::WaitForRoom);
            sim.advance_ms(1);
            put(&engine, 0);
            put(&engine, 1);
            sim.advance_ms(limit_us.div_ceil(1_000));
            sim.beside_next_send_to(STAND_IN_AT, || {});
            engine.lease_turn().expect("the session is open");
            assert!(
                sim.take_beside_send(),
                "CONTROL: unpaced, the turn writes nothing"
            );
            let _wakes = pace(&engine);
            sim.advance_ms(1);
            put(&engine, 2);
            put(&engine, 3);
            sim.advance_ms(limit_us.div_ceil(1_000));
            let (inside_tx, inside) = mpsc::channel();
            let (go, gone) = mpsc::channel::<()>();
            sim.beside_next_send_to(STAND_IN_AT, move || {
                inside_tx.send(()).expect("the test waits for the write");
                gone.recv().expect("the test lets the write go");
            });
            let released = AtomicBool::new(false);
            let session: &SimEngine = &engine;
            let (answer, after, turned) = std::thread::scope(|scope| {
                let turn = scope.spawn(move || session.lease_turn());
                inside
                    .recv_timeout(Duration::from_secs(10))
                    .expect("the turn writes what the pacing held");
                let released = &released;
                scope.spawn(move || {
                    std::thread::sleep(Duration::from_millis(20));
                    released.store(true, SeqCst);
                    go.send(()).expect("the turn waits inside its write");
                });
                let answer = drop_put(session, 4);
                let after = released.load(SeqCst);
                (answer, after, turn.join().expect("the turn ends"))
            });
            assert!(turned.is_ok(), "the turn was made");
            assert!(answer.is_ok(), "the put was sent: {answer:?}");
            assert!(after, "the put waited for the turn to let go of the face");
            sim.advance_ms(limit_us.div_ceil(1_000));
            engine.lease_turn().expect("the session is open");
            sim.rest(&engine);
            assert_eq!(received(&router), (0..5).map(payload).collect::<Vec<_>>());
        });
    }

    /// Under pico's queue profile (`HeldDrop::DropAtOnce`, the tests' sessions), a put that may be
    /// dropped and finds its face held by a send is dropped at once and told, as pico's try of a
    /// held transmit lock fails. CONTROL: unpaced, a turn past the batching time limit writes
    /// nothing, so no put can meet it, and the put after it is sent. Paced, the turn writes what
    /// was held, holding the face, and a put made inside that write (on the turn's own thread,
    /// where another thread's would find the face held the same way) is dropped, as zenoh-pico's
    /// put is behind its lease task's keep-alive, which writes the held batch first under the
    /// transmit lock (`vendor/zenoh-pico/src/transport/common/tx.c` @ `// Send batch if needed`).
    /// Turned red by a turn that writes nothing it held, or by a put sent behind a write that
    /// holds its face.
    #[test]
    fn under_picos_profile_a_put_inside_a_paced_turns_write_is_dropped() {
        each_seed(|seed| {
            let sim = Sim::new(seed);
            let router = sim.stand_in(CatchAll::Held);
            let (engine, limit_us) = open_as(&sim, HeldDrop::DropAtOnce);
            let (told, answers) = mpsc::channel();
            let beside = |n: usize| {
                let (engine, told) = (engine.clone(), told.clone());
                move || {
                    let _ = told.send(drop_put(&engine, n));
                }
            };
            sim.advance_ms(1);
            put(&engine, 0);
            put(&engine, 1);
            sim.advance_ms(limit_us.div_ceil(1_000));
            sim.beside_next_send_to(STAND_IN_AT, beside(2));
            engine.lease_turn().expect("the session is open");
            assert!(
                sim.take_beside_send(),
                "CONTROL: unpaced, the turn writes nothing"
            );
            assert!(drop_put(&engine, 2).is_ok(), "CONTROL: the put is sent");
            let _wakes = pace(&engine);
            sim.advance_ms(1);
            put(&engine, 3);
            put(&engine, 4);
            sim.advance_ms(limit_us.div_ceil(1_000));
            sim.beside_next_send_to(STAND_IN_AT, beside(5));
            engine.lease_turn().expect("the session is open");
            assert!(!sim.take_beside_send(), "the turn wrote what was held");
            assert_eq!(
                answers.try_recv(),
                Ok(Err(FanoutError::HeldConduit)),
                "the put inside the turn's write was dropped"
            );
            sim.rest(&engine);
            assert_eq!(received(&router), (0..5).map(payload).collect::<Vec<_>>());
        });
    }
}

/// A droppable put made while a turn of the keep-alives holds the face it would be sent on, from
/// another thread than the turn's, which is held inside the hold until a third thread lets it go,
/// under pico's queue profile (`HeldDrop::DropAtOnce`, the tests' sessions). zenoh-pico's keep-alive
/// task reads whether the transport transmitted with no lock and takes the transmit lock only to
/// write a KeepAlive (`vendor/zenoh-pico/src/transport/unicast/lease.c` @
/// `if (!ztu->_common._transmitted) {`), so its put is dropped behind that write and behind
/// nothing else of the task's.
#[cfg(feature = "std")]
mod beside_the_turn {
    use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
    use std::sync::mpsc;
    use std::time::Duration;

    use wz_capi_port::{FanoutError, WireKey};
    use wz_session_core::locality::Locality;
    use wz_session_core::publish_options::PublishOptions;
    use wz_session_core::qos::CongestionControl;
    use wz_session_core::session_init_params::HeldDrop;

    use super::super::sim::{Sim, SimEngine, StandIn, STAND_IN_AT};
    use super::super::CatchAll;
    use super::LEASE_MS;
    use crate::{CoopConfig, EngineHold, LeaseBesideRead, LeaseTurn};

    /// The key every put of these tests is on.
    const KEY: &str = "demo/beside";

    /// A client that sends its keep-alives beside its read, brought up with the stand-in, its
    /// next turn owing a KeepAlive: two turns made, each where the last said, with nothing sent
    /// between them, so the tick that ends at the third is silent.
    fn owing_a_keep_alive(sim: &Sim) -> EngineHold<SimEngine> {
        let config = sim.config();
        assert_eq!(
            config.tx_queue.held_drop,
            HeldDrop::DropAtOnce,
            "CONTROL: the tests' sessions drop at once"
        );
        let engine = sim.open(CoopConfig {
            lease_ms: LEASE_MS,
            lease_beside_read: Some(LeaseBesideRead),
            ..config
        });
        sim.rest(&engine);
        for _ in 0..2 {
            let turn = engine.lease_turn().expect("the session is open");
            sim.advance_ms(turn.next_in_ms);
        }
        engine
    }

    /// The payload of the `n`th put.
    fn payload(n: usize) -> Vec<u8> {
        format!("beside {n}").into_bytes()
    }

    /// The payloads of the puts on [`KEY`] `router` received, in order.
    fn received(router: &StandIn) -> Vec<Vec<u8>> {
        router.seen(|seen| {
            seen.samples
                .iter()
                .filter(|(key, _)| key == KEY)
                .map(|(_, value)| value.clone())
                .collect()
        })
    }

    /// What a put on [`KEY`] the session may drop came to, the `n`th, made while a turn of
    /// `session`'s keep-alives on another thread is held where `arm`, run on that thread first,
    /// holds it, telling `inside` it is there and waiting on `gone`, which a third thread lets go
    /// of a moment after: the put's answer, whether the put returned only after the turn was let
    /// go, and the turn.
    fn put_beside(
        session: &SimEngine,
        arm: impl FnOnce() + Send,
        inside: &mpsc::Receiver<()>,
        go: mpsc::Sender<()>,
        n: usize,
    ) -> (Result<usize, FanoutError>, bool, LeaseTurn) {
        let released = AtomicBool::new(false);
        std::thread::scope(|scope| {
            let turn = scope.spawn(move || {
                arm();
                session.lease_turn()
            });
            inside
                .recv_timeout(Duration::from_secs(10))
                .expect("the turn holds the face");
            let released = &released;
            scope.spawn(move || {
                std::thread::sleep(Duration::from_millis(20));
                released.store(true, SeqCst);
                go.send(()).expect("the turn waits where it is held");
            });
            let answer = session.publish_on_wire_all(
                KEY,
                &WireKey::literal(),
                &payload(n),
                &PublishOptions::put()
                    .with_locality(Locality::Remote)
                    .with_congestion_control(CongestionControl::Drop),
            );
            let after = released.load(SeqCst);
            let turn = turn
                .join()
                .expect("the turn ends")
                .expect("the session is open");
            (answer, after, turn)
        })
    }

    /// Hold the turn inside the write of its next datagram to the stand-in.
    fn held_in_its_write(sim: &Sim) -> (mpsc::Receiver<()>, mpsc::Sender<()>) {
        let (inside_tx, inside) = mpsc::channel();
        let (go, gone) = mpsc::channel::<()>();
        sim.beside_next_send_to(STAND_IN_AT, move || {
            inside_tx.send(()).expect("the test waits for the write");
            gone.recv().expect("the test lets the write go");
        });
        (inside, go)
    }

    /// What holds the turn inside its next look at the face's link, set on the turn's thread.
    fn held_in_its_look() -> (impl FnOnce() + Send, mpsc::Receiver<()>, mpsc::Sender<()>) {
        let (inside_tx, inside) = mpsc::channel();
        let (go, gone) = mpsc::channel::<()>();
        let arm = move || {
            crate::engine::beside_next_look(move || {
                inside_tx.send(()).expect("the test waits for the look");
                gone.recv().expect("the test lets the look go");
            });
        };
        (arm, inside, go)
    }

    /// What holds the turn once it holds the face's send place and before it looks at the face's
    /// link, set on the turn's thread.
    #[cfg(wz_plans)]
    fn held_before_its_look() -> (impl FnOnce() + Send, mpsc::Receiver<()>, mpsc::Sender<()>) {
        let (inside_tx, inside) = mpsc::channel();
        let (go, gone) = mpsc::channel::<()>();
        let arm = move || {
            crate::engine::beside_next_hold(move || {
                inside_tx.send(()).expect("the test waits for the hold");
                gone.recv().expect("the test lets the hold go");
            });
        };
        (arm, inside, go)
    }

    /// Where each face's send place is held apart from the session's lock: CONTROL first, a put
    /// made inside a turn's write of the KeepAlive it owes is dropped and told. Then a turn at the
    /// same instant holds the face and has not looked at its link yet: the put made in that
    /// moment is not dropped, is sent once the turn lets go of the face, and arrives. Turned red
    /// by a turn that marks its look only once it holds the place (`HolderLook::new` beginning
    /// nothing, or `SendTo::looks_first` left false for the turn).
    #[cfg(wz_plans)]
    #[test]
    fn under_picos_profile_a_put_beside_a_turn_that_holds_the_face_before_it_looks_is_sent() {
        super::super::sim::each_seed(|seed| {
            let sim = Sim::new(seed);
            let router = sim.stand_in(CatchAll::Held);
            let engine = owing_a_keep_alive(&sim);
            let (inside, go) = held_in_its_write(&sim);
            let (answer, _, turn) = put_beside(&engine, || {}, &inside, go, 0);
            assert_eq!(
                turn.sent, 1,
                "CONTROL: the turn wrote the KeepAlive it owed"
            );
            assert_eq!(
                answer,
                Err(FanoutError::HeldConduit),
                "CONTROL: the put inside the write was dropped and told"
            );
            let (arm, inside, go) = held_before_its_look();
            let (answer, after, turn) = put_beside(&engine, arm, &inside, go, 1);
            assert_eq!(turn.sent, 0, "a tick is ended once");
            assert!(
                answer.is_ok(),
                "the put beside the turn's hold was sent: {answer:?}"
            );
            assert!(after, "the put went once the turn let go of the face");
            sim.rest(&engine);
            assert_eq!(received(&router), vec![payload(1)]);
        });
    }

    /// Where each face's send place is held apart from the session's lock: CONTROL first, a turn
    /// that owes a KeepAlive holds the face to write it, and the put made inside that write is
    /// dropped and told. Then a turn at the same instant owes nothing and holds the face only to
    /// look at its link: the put made inside that look is not dropped, is sent once the look lets
    /// go of the face, and arrives. Turned red by a look marked as a send (the second put dropped),
    /// by a turn that writes where nothing is owed, or by a KeepAlive left unsent.
    #[cfg(wz_plans)]
    #[test]
    fn under_picos_profile_a_put_beside_a_turns_look_is_sent_and_one_beside_its_write_dropped() {
        super::super::sim::each_seed(|seed| {
            let sim = Sim::new(seed);
            let router = sim.stand_in(CatchAll::Held);
            let engine = owing_a_keep_alive(&sim);
            let (inside, go) = held_in_its_write(&sim);
            let (answer, _, turn) = put_beside(&engine, || {}, &inside, go, 0);
            assert_eq!(
                turn.sent, 1,
                "CONTROL: the turn wrote the KeepAlive it owed"
            );
            assert_eq!(
                answer,
                Err(FanoutError::HeldConduit),
                "CONTROL: the put inside the write was dropped and told"
            );
            let (arm, inside, go) = held_in_its_look();
            let (answer, after, turn) = put_beside(&engine, arm, &inside, go, 1);
            assert_eq!(turn.sent, 0, "a tick is ended once");
            assert!(
                answer.is_ok(),
                "the put beside the look was sent: {answer:?}"
            );
            assert!(after, "the put went once the look let go of the face");
            sim.rest(&engine);
            assert_eq!(received(&router), vec![payload(1)]);
        });
    }

    /// In the one-lock form, where the turn holds the session's lock: CONTROL first, a turn at the
    /// instant the last ended owes nothing and only looks at the face's link, and a put made
    /// while it looks waits for the session, as behind a step, and is sent. Then a turn that owes
    /// a KeepAlive writes it marked as a send on the face (`replay::SendMarks`), and a put made
    /// inside that write is dropped and told, as pico's put is behind any send that holds the
    /// transmit lock. Turned red by an own send left marked as a step (the second put waits and
    /// is sent), or by a look marked as a send (the first put dropped).
    #[cfg(wz_one_lock)]
    #[test]
    fn in_the_one_lock_form_a_put_beside_the_turns_write_is_dropped_and_one_beside_its_look_waits()
    {
        super::super::sim::each_seed(|seed| {
            let sim = Sim::new(seed);
            let router = sim.stand_in(CatchAll::Held);
            let engine = owing_a_keep_alive(&sim);
            let turn = engine.lease_turn().expect("the session is open");
            assert_eq!(turn.sent, 1, "CONTROL: the tick was silent");
            let (arm, inside, go) = held_in_its_look();
            let (answer, after, turn) = put_beside(&engine, arm, &inside, go, 0);
            assert_eq!(turn.sent, 0, "CONTROL: a tick is ended once");
            assert!(
                answer.is_ok(),
                "CONTROL: the put beside the look was sent: {answer:?}"
            );
            assert!(after, "CONTROL: the put waited for the session");
            sim.advance_ms(turn.next_in_ms);
            let turn = engine.lease_turn().expect("the session is open");
            assert_eq!(turn.sent, 0, "the put spoke in the tick");
            sim.advance_ms(turn.next_in_ms);
            let (inside, go) = held_in_its_write(&sim);
            let (answer, _, turn) = put_beside(&engine, || {}, &inside, go, 1);
            assert_eq!(turn.sent, 1, "the turn wrote the KeepAlive it owed");
            assert_eq!(
                answer,
                Err(FanoutError::HeldConduit),
                "the put inside the write was dropped and told"
            );
            sim.rest(&engine);
            assert_eq!(received(&router), vec![payload(0)]);
        });
    }
}
