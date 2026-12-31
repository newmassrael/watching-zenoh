// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The keep-alives of a session sent beside its read (`Session::lease_turn`): a turn with no
//! read at all sends the KeepAlive of each tick the line was silent in, once, and a session whose
//! config leaves its keep-alives to the read, or that is closed, refuses the turn. And the windows
//! the session's senders pace for the thread that makes those turns (`Session::pace_batches`):
//! a burst made at one instant leaves in two datagrams, the first put and then the rest by the
//! thread's turn, where the same session's burst before it paced them was a datagram a put.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use wz_capi_port::{SessionDrive, WireKey};
use wz_session_core::locality::Locality;
use wz_session_core::publish_options::PublishOptions;

#[cfg(feature = "query")]
use super::get::{ask, remote_get, settle};
#[cfg(feature = "model")]
use super::sim::addressed_beside;
use super::sim::{each_seed, Sim, SimEngine, StandIn, STAND_IN_AT};
#[cfg(feature = "query")]
use super::Command;
use super::{CatchAll, ROUTER_ZID};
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
        let engine = sim.open(sim.config().with(|config| CoopConfig {
            lease_ms: LEASE_MS,
            lease_beside_read: Some(LeaseBesideRead),
            ..config
        }));
        let mut turn = engine
            .lease_turn()
            .expect("a session that sends them beside its read");
        let (mut sent, mut left) = (0, 0);
        for _ in 0..4 {
            assert!(
                (1..=LEASE_MS * 1000).contains(&turn.next_in_us),
                "the next turn is owed within the tick: {} us",
                turn.next_in_us
            );
            sim.advance_us(turn.next_in_us);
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

/// A turn that finds no link sends nothing and owes the next within the tick, so the turns it owes send
/// the KeepAlive of the link that comes up after it. Turned red by a turn that reached no link and
/// owes none (`OnLease::next_in_ms`).
#[test]
fn a_lease_turn_that_finds_no_link_is_owed_again_and_keeps_the_next_link() {
    /// Turns past the first tick of a new link, which may have spoken in its bring-up.
    const TURNS: usize = 6;
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let first = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::Held);
        let engine = sim.open_ip(
            sim.config()
                .with(|config| CoopConfig {
                    lease_ms: LEASE_MS,
                    lease_beside_read: Some(LeaseBesideRead),
                    redial_ms: core::num::NonZeroU64::new(50),
                    ..config
                })
                .dial(vec![format!("tcp/{STAND_IN_AT}")]),
        );
        sim.rest(&engine);
        drop(first);
        sim.reads_until(&engine, "the link to be lost", || engine.faces_up() == 0);
        let mut turn = engine.lease_turn().expect("the session is open");
        assert_eq!(turn.sent, 0, "no link to send on");
        assert!(
            (1..=LEASE_MS * 1000).contains(&turn.next_in_us),
            "the next turn is owed within the tick: {} us",
            turn.next_in_us
        );
        let _next = sim.tcp_stand_in(STAND_IN_AT, ROUTER_ZID, CatchAll::Held);
        sim.steps_with_time(&engine, 10, "the next link", || engine.faces_up() == 1);
        let mut sent = 0;
        for _ in 0..TURNS {
            sim.advance_us(turn.next_in_us);
            turn = engine.lease_turn().expect("the session is open");
            sent += turn.sent;
        }
        assert!(sent >= 1, "the turns owed keep the next link");
    });
}

/// A get nobody answers ends at its deadline with zenoh's timeout reply by the turns of the
/// keep-alives alone, with no read at all: what ends it while every read is inside a callback that
/// waits, as upstream times a query out apart from its receive. The turn after the get owes the
/// next by the deadline, within the keep-alives' tick, and the get is open until a turn at it. The
/// CONTROL is the same get of a session whose keep-alives are the read's: with no read it is still
/// open past its deadline, so nothing but the turn ends it. Turned red by a turn that leaves the
/// gets to the read, or one that owes its next turn by the tick alone.
#[cfg(feature = "query")]
#[test]
fn a_lease_turn_ends_a_get_at_its_deadline_with_no_read() {
    use wz_session_core::reply_sink::ReplyKind;

    const DEADLINE_MS: u64 = 40;
    each_seed(|seed| {
        for beside in [true, false] {
            let sim = Sim::new(seed);
            let router = sim.stand_in(CatchAll::None);
            let engine = sim.open(sim.config().with(|config| CoopConfig {
                lease_ms: LEASE_MS,
                lease_beside_read: beside.then_some(LeaseBesideRead),
                ..config
            }));
            settle(&sim, &router, &engine, Command::Silence);
            let mut opts = remote_get();
            opts.timeout_ms = 40;
            let (issued, leg) = ask(&engine, "demo/lease/get", &opts, None);
            assert_eq!(issued, Ok(1));
            if !beside {
                sim.advance_ms(2 * DEADLINE_MS);
                assert_eq!(engine.lease_turn(), Err(LeaseTurnRefused::InRead));
                assert!(
                    !leg.lock().unwrap().ended,
                    "CONTROL: with no read and no turn, the get is open past its deadline"
                );
                continue;
            }
            let mut turn = engine
                .lease_turn()
                .expect("a session that sends them beside its read");
            let mut waited = 0;
            while !leg.lock().unwrap().ended {
                assert!(
                    (1..=DEADLINE_MS * 1000).contains(&turn.next_in_us),
                    "the next turn is owed by the deadline: {} us",
                    turn.next_in_us
                );
                assert!(
                    waited <= DEADLINE_MS * 1000,
                    "open {waited} us past the ask"
                );
                sim.advance_us(turn.next_in_us);
                waited += turn.next_in_us;
                turn = engine.lease_turn().expect("the session is open");
            }
            assert!(
                waited >= DEADLINE_MS * 1000,
                "ended {waited} us after the ask"
            );
            let replies = leg.lock().unwrap().replies.clone();
            assert_eq!(replies.len(), 1, "{replies:?}");
            assert_eq!(replies[0].0, ReplyKind::Err);
            assert_eq!(replies[0].2, b"Timeout");
        }
    });
}

/// A session whose config leaves its keep-alives to its read refuses a turn beside it, and sends
/// nothing. Turned red by a turn that sends what the session's contract does not.
#[test]
fn a_session_whose_read_sends_its_keep_alives_refuses_a_lease_turn() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let _router = sim.stand_in(CatchAll::None);
        let engine = sim.open(sim.config().with(|config| CoopConfig {
            lease_ms: LEASE_MS,
            ..config
        }));
        sim.advance_ms(LEASE_MS);
        let before = sim.addressed_to(STAND_IN_AT);
        assert_eq!(engine.lease_turn(), Err(LeaseTurnRefused::InRead));
        assert_eq!(sim.addressed_to(STAND_IN_AT), before, "nothing was sent");
    });
}

/// A subscriber's callback that blocks for two leases leaves the peer hearing the session: the turns
/// of the keep-alives made while it has not returned each reach the link, and never does a lease
/// pass between two, as upstream's transmit task writes while its receive task is in a callback.
/// The callback is entered in the session's one read, which is the thread that then makes the
/// turns, so a turn that took anything the read holds over a callback would wait for itself: the
/// model says so. The control, a session whose keep-alives are its read's, is
/// [`a_session_whose_read_sends_its_keep_alives_refuses_a_lease_turn`]. Turned red by a face's step
/// that keeps the session's lock or the face's send place over its callbacks, or by turns that owe
/// the next past the tick.
#[cfg(feature = "model")]
#[test]
fn a_callback_that_blocks_past_the_lease_leaves_the_peer_hearing_the_session() {
    use crate::ClockSource;
    use wz_capi_port::SubscriberSink;
    use wz_session_core::sink::SampleRef;

    const KEY: &str = "demo/lease/blocking";

    wz_host_sync::model::simulate(|| {
        each_seed(|seed| {
            let sim = Sim::new(seed);
            let router = sim.stand_in(CatchAll::None);
            let engine = sim.open(sim.config().with(|config| CoopConfig {
                lease_ms: LEASE_MS,
                lease_beside_read: Some(LeaseBesideRead),
                ..config
            }));
            let returned = Arc::new(AtomicUsize::new(0));
            let (session, clock) = (crate::EngineHold::downgrade(&engine), sim.clock());
            let into = Arc::clone(&returned);
            let block = move |_: &SampleRef<'_>| {
                let session = session.upgrade().expect("the session that calls back");
                let entered = clock.now_us();
                let mut heard = entered;
                while clock.now_us() < entered + 2 * LEASE_MS * 1000 {
                    let before = addressed_beside(STAND_IN_AT);
                    let turn = session.lease_turn().expect("the session is open");
                    if addressed_beside(STAND_IN_AT) > before {
                        heard = clock.now_us();
                    }
                    let silent_us = clock.now_us() - heard;
                    assert!(silent_us < LEASE_MS * 1000, "silent for {silent_us} us");
                    clock.advance_ms(turn.next_in_us.div_ceil(1000));
                }
                into.fetch_add(1, Ordering::SeqCst);
            };
            engine
                .declare_entity_on_wire(
                    KEY,
                    WireKey::literal(),
                    None,
                    wz_capi_port::ListenerAsk::subscriber(
                        Locality::Any,
                        SubscriberSink::shared(block),
                    ),
                )
                .expect("the session declares the subscriber");
            sim.rest(&engine);
            router.push(KEY, b"1");
            sim.steps_until(&engine, 0, "the callback to return", || {
                returned.load(Ordering::SeqCst) == 1
            });
        });
    });
}

/// The thread of the turns, on a session whose program supplies its time, sends the keep-alives as
/// that time passes and not as the host's does: the program moves its time some leases on while the
/// host's moves a few milliseconds, and the peer hears the session in each tick of it, so its lease
/// of the session never runs out. Every schedule of the program's words beside the thread's reads
/// of the time and its waits is searched. Turned red by a thread that waits on the host's clock
/// (`LeaseTask::start` with `HostTime` for every session), or a wait that reads the time before it
/// lowers the word (`ProgramTime::wait`).
#[cfg(all(feature = "time-base", feature = "model"))]
#[test]
fn the_threads_turns_keep_the_programs_time() {
    super::sim::every_schedule(|sim| {
        let _router = sim.stand_in(CatchAll::None);
        let time = sim.program_time();
        let engine = sim.open(
            sim.config()
                .with(|config| CoopConfig {
                    lease_ms: LEASE_MS,
                    lease_beside_read: Some(LeaseBesideRead),
                    ..config
                })
                .asking(|asks| crate::OpenAsks {
                    clock_moves: Some(time.clone()),
                    ..asks
                }),
        );
        let first = engine.lease_turn().expect("the session is open");
        let drive = SimEngine::into_drive(engine);
        let task = drive.start_lease_task().expect("the host gives a thread");
        sim.heard_in_program_time(&time, first.next_in_us / 1000);
        task.stop();
    });
}

/// A turn of the keep-alives, put by the world's schedule between the read that told a face the
/// listener's declarations and the program's next declaration, reaches what the read recorded, and
/// the declaration after it still reaches the peer: in a build that keeps them for a reopen
/// (`wz-session-core/session-reconnect`) the turn takes the retractions owed from them
/// (`send_owed_retractions`) on a path that holds neither the session's lock nor the face's place,
/// so they keep a lock of their own (`OwnLocked`), which the bound in `wz-session-core`'s
/// `link` tests holds. Red where the turn leaves the face's declarations unreachable to the read
/// after it, and stopped by a take of them nested inside another.
#[cfg(all(feature = "listen", feature = "connectivity"))]
#[test]
fn a_lease_turn_between_two_reads_reaches_the_declarations_the_read_told_a_face() {
    use super::client_config;
    use super::transport_mode::{dialler, hear, listener};

    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (listener, endpoint) = listener(
            &sim,
            client_config().with(|config| CoopConfig {
                lease_ms: LEASE_MS,
                lease_beside_read: Some(LeaseBesideRead),
                ..config
            }),
        );
        let first = hear(&listener, "lab/first/**");
        let client = dialler(&sim, &listener, &endpoint, client_config());
        let remote = PublishOptions::put().with_locality(Locality::Remote);
        sim.turns_until(
            "the client's put to reach the listener's declaration",
            || {
                let _ =
                    client.publish_on_wire_all("lab/first/a", &WireKey::literal(), b"1", &remote);
                !first.lock().unwrap().is_empty()
            },
        );
        let turned = listener.lease_turn().map(|turn| turn.next_in_us);
        assert!(turned.is_ok(), "a turn between two reads: {turned:?}");
        let second = hear(&listener, "lab/second/**");
        sim.turns_until("the client's put to reach the second declaration", || {
            let _ = client.publish_on_wire_all("lab/second/b", &WireKey::literal(), b"2", &remote);
            !second.lock().unwrap().is_empty()
        });
        assert_eq!(listener.faces_up(), 1, "the client's face stays up");
    });
}

/// The key the paced windows' tests put on.
const PACED: &str = "demo/paced";

/// The puts of a burst, more than one so a batch is told apart from a datagram of one put.
const BURST: u8 = 5;

/// A wake that counts its calls in `woken`, as the thread's wake rings it.
fn counting(woken: &Arc<AtomicUsize>) -> Arc<dyn Fn() + Send + Sync> {
    let woken = Arc::clone(woken);
    Arc::new(move || {
        woken.fetch_add(1, Ordering::SeqCst);
    })
}

/// Put each of `puts` on [`PACED`] at the session's one face, the clock standing still: how many
/// datagrams left for the stand-in meanwhile.
fn burst(sim: &Sim, engine: &SimEngine, puts: core::ops::Range<u8>) -> usize {
    let before = sim.addressed_to(STAND_IN_AT);
    for n in puts {
        engine
            .publish_on_wire_all(
                PACED,
                &WireKey::literal(),
                &[n],
                &PublishOptions::put().with_locality(Locality::Remote),
            )
            .expect("a put the link carries");
    }
    sim.addressed_to(STAND_IN_AT) - before
}

/// How many puts on [`PACED`] reached `router`.
fn reached(router: &StandIn) -> usize {
    router.seen(|s| s.samples.iter().filter(|(key, _)| key == PACED).count())
}

/// A session that sends its keep-alives beside its read and batches its queue, its link to the
/// stand-in up and the world at rest.
fn paced_session(sim: &Sim) -> crate::EngineHold<SimEngine> {
    let engine = sim.open(sim.config().with(|config| CoopConfig {
        lease_ms: LEASE_MS,
        lease_beside_read: Some(LeaseBesideRead),
        ..config
    }));
    sim.rest(&engine);
    engine
}

/// A burst at one instant on a session whose windows are paced leaves in two datagrams: the first
/// put at once, its link quiet, and the rest together by the one turn their wake owes, rung once.
/// The same session's burst before it paced them is a datagram a put, and after it ended them
/// is again. Every put reaches the stand-in. Turned red by a pace that reaches no face that is up
/// (`Session::pace_batches`'s walk), a turn that writes no window, or an end that leaves the
/// window paced.
#[test]
fn a_burst_on_a_paced_session_leaves_in_two_datagrams() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::Held);
        let engine = paced_session(&sim);
        assert_eq!(
            burst(&sim, &engine, 0..BURST),
            usize::from(BURST),
            "CONTROL: a session nobody paces sends a datagram a put"
        );

        let woken = Arc::new(AtomicUsize::new(0));
        let limit = engine
            .pace_batches(counting(&woken))
            .expect("a session that sends its keep-alives beside its read");
        assert_eq!(limit, Some(sim.config().tx_queue.batching_time_limit_us));
        assert_eq!(
            burst(&sim, &engine, BURST..2 * BURST),
            1,
            "the first put leaves at once, the rest join its batch"
        );
        assert_eq!(woken.load(Ordering::SeqCst), 1, "the burst rings once");
        let before = sim.addressed_to(STAND_IN_AT);
        assert_eq!(engine.batch_turn(), Ok(1), "one face held what was owed");
        assert_eq!(
            sim.addressed_to(STAND_IN_AT) - before,
            1,
            "the rest leave together"
        );
        assert_eq!(engine.batch_turn(), Ok(0), "nothing is owed after it");

        engine.end_paced_batches().expect("the session is open");
        assert_eq!(
            burst(&sim, &engine, 2 * BURST..3 * BURST),
            usize::from(BURST),
            "a datagram a put once the windows are closed"
        );
        sim.turns_until("the stand-in to receive every put", || {
            reached(&router) == 3 * usize::from(BURST)
        });
        assert_eq!(woken.load(Ordering::SeqCst), 1);
    });
}

/// A link that comes up after the windows were paced is paced from its first send: the pace is
/// asked before the session's one face is up, and a burst once it is up leaves as on a face paced
/// when it was up. Turned red by a bring-up that does not give the new link the session's wake
/// (`DirectIo::bring_up`).
#[test]
fn a_link_that_comes_up_after_the_pace_is_paced() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let router = sim.stand_in(CatchAll::Held);
        let engine = sim.open_begun(sim.config().with(|config| CoopConfig {
            lease_ms: LEASE_MS,
            lease_beside_read: Some(LeaseBesideRead),
            ..config
        }));
        assert_eq!(engine.faces_up(), 0, "CONTROL: no face is up yet");
        let woken = Arc::new(AtomicUsize::new(0));
        assert!(engine
            .pace_batches(counting(&woken))
            .expect("a session that sends its keep-alives beside its read")
            .is_some());
        sim.steps_until(&engine, 0, "the link to come up", || engine.faces_up() == 1);
        sim.rest(&engine);
        // What the bring-up's own sends left owed is written, and the burst below is on a link
        // the floor has passed since.
        engine.batch_turn().expect("the session is open");
        sim.advance_ms(1);
        let rung = woken.load(Ordering::SeqCst);

        assert_eq!(
            burst(&sim, &engine, 0..BURST),
            1,
            "the first put leaves at once, the rest join its batch"
        );
        assert_eq!(
            woken.load(Ordering::SeqCst),
            rung + 1,
            "the burst rings once"
        );
        assert_eq!(engine.batch_turn(), Ok(1));
        sim.turns_until("the stand-in to receive every put", || {
            reached(&router) == usize::from(BURST)
        });
    });
}

/// A session whose read sends its keep-alives refuses to pace its windows, which no thread beside
/// it would write, and its puts leave a datagram each; a session whose queue does not batch paces
/// none, answered as such, and nothing rings; a closed session refuses. Turned red by a pace
/// that takes a window no thread writes, or one that holds puts back on a queue that does not
/// batch.
#[test]
fn a_session_that_cannot_be_paced_refuses_the_pace() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let _router = sim.stand_in(CatchAll::Held);
        let woken = Arc::new(AtomicUsize::new(0));
        let in_read = sim.open(sim.config().with(|config| CoopConfig {
            lease_ms: LEASE_MS,
            ..config
        }));
        sim.rest(&in_read);
        assert_eq!(
            in_read.pace_batches(counting(&woken)).map(|_| ()),
            Err(LeaseTurnRefused::InRead)
        );
        assert_eq!(burst(&sim, &in_read, 0..BURST), usize::from(BURST));
        SessionDrive::close(&*in_read);
    });
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let _router = sim.stand_in(CatchAll::Held);
        let woken = Arc::new(AtomicUsize::new(0));
        let mut config = sim.config().with(|config| CoopConfig {
            lease_ms: LEASE_MS,
            lease_beside_read: Some(LeaseBesideRead),
            ..config
        });
        config.tx_queue.batching = false;
        let unbatched = sim.open(config);
        sim.rest(&unbatched);
        assert_eq!(unbatched.pace_batches(counting(&woken)), Ok(None));
        assert_eq!(burst(&sim, &unbatched, 0..BURST), usize::from(BURST));
        assert_eq!(woken.load(Ordering::SeqCst), 0, "nothing rings");
        SessionDrive::close(&*unbatched);
        assert_eq!(
            unbatched.pace_batches(counting(&woken)),
            Err(LeaseTurnRefused::Closed)
        );
        assert_eq!(unbatched.batch_turn(), Err(LeaseTurnRefused::Closed));
    });
}

/// The thread's turns (`engine::lease_task::run_turns`) driven on the simulated world's clock:
/// each wait the turns ask is a step of the test's script, which reads what it asked, does what
/// the world does meanwhile and moves the clock, so what the thread decides at each instant is
/// read with no thread and no real time. The thread's own host, a condition variable on `std`'s
/// clock, and the race between a sender's wake and its wait are left out of these tests.
#[cfg(feature = "std")]
mod thread_turns {
    use std::cell::{Cell, RefCell};
    use std::collections::VecDeque;
    use std::sync::atomic::AtomicBool;
    use std::task::{Wake, Waker};

    use super::*;
    use crate::engine::{run_turns, TurnsHost};
    use crate::tests::sim::SetClock;
    use crate::ClockSource;

    /// What a wait of the turns asked: the instant it was asked at, the one it ends at, and whether
    /// a batch owed ends it.
    #[derive(Debug, Clone, Copy)]
    struct Asked {
        now_us: u64,
        at_us: u64,
        wakes: bool,
    }

    /// A step of the script: what the world does during one wait, and whether the task is stopped
    /// at its end.
    type Step<'a> = Box<dyn FnOnce(Asked) -> bool + 'a>;

    /// The turns' host on the simulated world: its clock, the flag the paced windows' wake raises,
    /// how often the wake rang, the waker the session's ledger is given, and the script of the
    /// waits.
    struct Scripted<'a> {
        clock: SetClock,
        owed: Arc<AtomicBool>,
        rung: Arc<AtomicUsize>,
        lease: Arc<LeaseRung>,
        steps: RefCell<VecDeque<Step<'a>>>,
    }

    /// The waker a script gives the session's ledger: the flag it raises, and how often it rang.
    #[derive(Default)]
    struct LeaseRung {
        raised: AtomicBool,
        rung: AtomicUsize,
    }

    impl Wake for LeaseRung {
        fn wake(self: Arc<Self>) {
            self.wake_by_ref();
        }

        fn wake_by_ref(self: &Arc<Self>) {
            self.raised.store(true, Ordering::SeqCst);
            self.rung.fetch_add(1, Ordering::SeqCst);
        }
    }

    impl<'a> Scripted<'a> {
        fn new(
            sim: &Sim,
            owed: &Arc<AtomicBool>,
            rung: &Arc<AtomicUsize>,
            steps: Vec<Step<'a>>,
        ) -> Self {
            Self {
                clock: sim.clock(),
                owed: Arc::clone(owed),
                rung: Arc::clone(rung),
                lease: Arc::default(),
                steps: RefCell::new(steps.into()),
            }
        }

        /// This host, its ledger's waker `lease`, which the script reads.
        #[cfg(feature = "query")]
        fn with_lease(self, lease: &Arc<LeaseRung>) -> Self {
            Self {
                lease: Arc::clone(lease),
                ..self
            }
        }
    }

    impl TurnsHost for Scripted<'_> {
        fn now_us(&self) -> u64 {
            self.clock.now_us()
        }

        fn wait(&self, at_us: u64, wakes: bool) -> bool {
            let asked = Asked {
                now_us: self.now_us(),
                at_us,
                wakes,
            };
            let step = self.steps.borrow_mut().pop_front();
            match step {
                Some(step) => step(asked),
                None => panic!("a wait the script did not plan: {asked:?}"),
            }
        }

        fn wake(&self) -> Arc<dyn Fn() + Send + Sync> {
            let (owed, rung) = (Arc::clone(&self.owed), Arc::clone(&self.rung));
            Arc::new(move || {
                owed.store(true, Ordering::SeqCst);
                rung.fetch_add(1, Ordering::SeqCst);
            })
        }

        fn batch_owed(&self) -> bool {
            self.owed.load(Ordering::SeqCst)
        }

        fn lower_batch(&self) {
            self.owed.store(false, Ordering::SeqCst);
        }

        fn lease_waker(&self) -> Waker {
            Waker::from(Arc::clone(&self.lease))
        }

        fn lower_lease(&self) -> bool {
            self.lease.raised.swap(false, Ordering::SeqCst)
        }
    }

    /// [`paced_session`] whose queue's batching time limit is `limit_us`.
    fn paced_session_limited(sim: &Sim, limit_us: u64) -> crate::EngineHold<SimEngine> {
        let mut config = sim.config().with(|config| CoopConfig {
            lease_ms: LEASE_MS,
            lease_beside_read: Some(LeaseBesideRead),
            ..config
        });
        config.tx_queue.batching_time_limit_us = limit_us;
        let engine = sim.open(config);
        sim.rest(&engine);
        engine
    }

    /// A batch a burst left is written by the turns once the batching time limit has passed since
    /// it was first owed, and not a microsecond before; the wait for it ends at that instant and
    /// no batch owed ends it, and the wait before it, with nothing owed, ends at one. Turned red
    /// by a batch owed at once rather than the limit after (`Turns::next`'s
    /// `now_us.saturating_add(limit_us)`), or one written only past the limit
    /// (`now_us >= at_us` read as `>`).
    #[test]
    fn an_owed_batch_is_written_once_the_limit_has_passed() {
        each_seed(|seed| {
            let sim = Sim::new(seed);
            let router = sim.stand_in(CatchAll::Held);
            let engine = paced_session(&sim);
            let limit_us = sim.config().tx_queue.batching_time_limit_us;
            let (owed, rung) = (
                Arc::new(AtomicBool::new(false)),
                Arc::new(AtomicUsize::new(0)),
            );
            let before = Cell::new(0);
            let steps: Vec<Step<'_>> = vec![
                Box::new(|asked| {
                    assert!(asked.wakes, "with nothing owed, a batch owed ends the wait");
                    assert_eq!(
                        burst(&sim, &engine, 0..BURST),
                        1,
                        "the first put leaves at once"
                    );
                    false
                }),
                Box::new(|asked| {
                    assert_eq!(asked.at_us, asked.now_us + limit_us, "owed the limit after");
                    assert!(!asked.wakes, "a batch already owed ends no wait");
                    sim.advance_us(limit_us - 1);
                    before.set(sim.addressed_to(STAND_IN_AT));
                    false
                }),
                Box::new(|asked| {
                    assert_eq!(
                        asked.at_us,
                        asked.now_us + 1,
                        "the same instant is waited for"
                    );
                    assert_eq!(
                        sim.addressed_to(STAND_IN_AT),
                        before.get(),
                        "nothing before it"
                    );
                    sim.advance_us(1);
                    false
                }),
                Box::new(|asked| {
                    assert_eq!(
                        sim.addressed_to(STAND_IN_AT) - before.get(),
                        1,
                        "at the limit the rest leave together"
                    );
                    assert!(!owed.load(Ordering::SeqCst), "lowered before the write");
                    assert!(asked.wakes, "nothing is owed after it");
                    true
                }),
            ];
            let host = Scripted::new(&sim, &owed, &rung, steps);
            run_turns(&engine, &host);
            assert!(
                host.steps.borrow().is_empty(),
                "every planned wait was asked"
            );
            assert_eq!(rung.load(Ordering::SeqCst), 1, "the burst rang once");
            sim.turns_until("the stand-in to receive every put", || {
                reached(&router) == usize::from(BURST)
            });
        });
    }

    /// Puts made while a batch is owed join it and move its write no later: the turns write once,
    /// at the limit after the first was owed, every put the two bursts held back in one datagram,
    /// and the wake rang once. Turned red by a write owed again at each batch owed
    /// (`Turns::next`'s `None if owed` guard), which moves it on past the limit.
    #[test]
    fn puts_within_the_limit_make_one_batch_turn() {
        each_seed(|seed| {
            let sim = Sim::new(seed);
            let router = sim.stand_in(CatchAll::Held);
            let engine = paced_session(&sim);
            let (owed, rung) = (
                Arc::new(AtomicBool::new(false)),
                Arc::new(AtomicUsize::new(0)),
            );
            let before = Cell::new(0);
            let steps: Vec<Step<'_>> = vec![
                Box::new(|_| {
                    assert_eq!(burst(&sim, &engine, 0..BURST), 1);
                    false
                }),
                Box::new(|asked| {
                    assert_eq!(
                        burst(&sim, &engine, BURST..2 * BURST),
                        0,
                        "a burst while one is owed joins it"
                    );
                    before.set(sim.addressed_to(STAND_IN_AT));
                    sim.advance_us(asked.at_us - asked.now_us);
                    false
                }),
                Box::new(|_| {
                    assert_eq!(
                        sim.addressed_to(STAND_IN_AT) - before.get(),
                        1,
                        "one write at the limit carries both bursts' rest"
                    );
                    true
                }),
            ];
            let host = Scripted::new(&sim, &owed, &rung, steps);
            run_turns(&engine, &host);
            assert!(
                host.steps.borrow().is_empty(),
                "every planned wait was asked"
            );
            assert_eq!(rung.load(Ordering::SeqCst), 1, "the two bursts rang once");
            sim.turns_until("the stand-in to receive every put", || {
                reached(&router) == 2 * usize::from(BURST)
            });
        });
    }

    /// A stop ends the turns at once, the batch owed not waited for, and the windows are closed as
    /// they end: what they held is written, and each put after is a datagram of its own. Turned
    /// red by turns that end without closing the windows (`run_turns`'s `end_paced_batches`), or
    /// a stop read only once the batch is written (`Turns::next`'s `if stopped`).
    #[test]
    fn a_stop_ends_the_turns_and_closes_the_windows() {
        each_seed(|seed| {
            let sim = Sim::new(seed);
            let router = sim.stand_in(CatchAll::Held);
            let engine = paced_session(&sim);
            let (owed, rung) = (
                Arc::new(AtomicBool::new(false)),
                Arc::new(AtomicUsize::new(0)),
            );
            let before = Cell::new(0);
            let steps: Vec<Step<'_>> = vec![
                Box::new(|_| {
                    assert_eq!(burst(&sim, &engine, 0..BURST), 1);
                    false
                }),
                Box::new(|_| {
                    before.set(sim.addressed_to(STAND_IN_AT));
                    true
                }),
            ];
            let host = Scripted::new(&sim, &owed, &rung, steps);
            run_turns(&engine, &host);
            assert!(
                host.steps.borrow().is_empty(),
                "every planned wait was asked"
            );
            assert_eq!(
                sim.addressed_to(STAND_IN_AT) - before.get(),
                1,
                "the windows' close wrote what they held"
            );
            assert_eq!(
                burst(&sim, &engine, BURST..2 * BURST),
                usize::from(BURST),
                "a datagram a put once the windows are closed"
            );
            sim.turns_until("the stand-in to receive every put", || {
                reached(&router) == 2 * usize::from(BURST)
            });
        });
    }

    /// Where the next keep-alive turn comes before the owed batch's write, the wait ends at the
    /// keep-alive's, which is made with the batch still owed, and the next wait is for the later
    /// of the two again. The other order is [`an_owed_batch_is_written_once_the_limit_has_passed`].
    /// Turned red by a wait that ends at the batch's write whatever comes first (`Turns::next`'s
    /// `at_us.min(self.lease_at_us)`).
    #[test]
    fn the_wait_ends_at_the_earlier_of_the_lease_and_the_batch() {
        /// Far past every keep-alive tick of [`LEASE_MS`].
        const LONG_LIMIT_US: u64 = 60_000_000;
        each_seed(|seed| {
            let sim = Sim::new(seed);
            let _router = sim.stand_in(CatchAll::Held);
            let engine = paced_session_limited(&sim, LONG_LIMIT_US);
            let (owed, rung) = (
                Arc::new(AtomicBool::new(false)),
                Arc::new(AtomicUsize::new(0)),
            );
            let lease_at = Cell::new(0);
            let steps: Vec<Step<'_>> = vec![
                Box::new(|asked| {
                    lease_at.set(asked.at_us);
                    assert!(
                        asked.at_us > asked.now_us,
                        "the next keep-alive turn is ahead"
                    );
                    assert_eq!(burst(&sim, &engine, 0..BURST), 1);
                    false
                }),
                Box::new(|asked| {
                    assert_eq!(
                        asked.at_us,
                        lease_at.get(),
                        "the keep-alive's turn comes first"
                    );
                    assert!(asked.at_us < asked.now_us + LONG_LIMIT_US);
                    sim.advance_us(asked.at_us - asked.now_us);
                    false
                }),
                Box::new(|asked| {
                    assert!(
                        asked.at_us > lease_at.get(),
                        "the next keep-alive turn: {asked:?}"
                    );
                    assert!(asked.at_us < asked.now_us + LONG_LIMIT_US);
                    assert!(owed.load(Ordering::SeqCst), "the batch is still owed");
                    true
                }),
            ];
            let host = Scripted::new(&sim, &owed, &rung, steps);
            run_turns(&engine, &host);
            assert!(
                host.steps.borrow().is_empty(),
                "every planned wait was asked"
            );
        });
    }

    /// A get asked during a wait that falls due before the next keep-alive turn rings the waker
    /// the session's ledger was given, which ends the wait, and the turn owed at once owes the
    /// next by the get's deadline: the get ends at its deadline with no read at all, where the
    /// keep-alives alone would wait a tick past it. The CONTROL is the first wait, which ends past
    /// the deadline. Turned red by turns that give the ledger no waker (`run_turns`'s
    /// `watch_lease`), a ring that owes no turn (`Turns::owe_lease`), or a wait for the tick.
    #[cfg(feature = "query")]
    #[test]
    fn a_get_due_before_the_next_turn_is_ended_at_its_deadline_by_the_turns() {
        use wz_session_core::reply_sink::ReplyKind;

        const DEADLINE_MS: u32 = 40;
        const DEADLINE_US: u64 = DEADLINE_MS as u64 * 1000;
        each_seed(|seed| {
            let sim = Sim::new(seed);
            let router = sim.stand_in(CatchAll::None);
            let engine = sim.open(sim.config().with(|config| CoopConfig {
                lease_ms: LEASE_MS,
                lease_beside_read: Some(LeaseBesideRead),
                ..config
            }));
            settle(&sim, &router, &engine, Command::Silence);
            let (owed, rung) = (
                Arc::new(AtomicBool::new(false)),
                Arc::new(AtomicUsize::new(0)),
            );
            let lease = Arc::new(LeaseRung::default());
            let leg = RefCell::new(None);
            let asked_at = Cell::new(0);
            let ended = Cell::new(false);
            let mut steps: Vec<Step<'_>> = vec![Box::new(|asked| {
                assert!(
                    asked.at_us - asked.now_us > DEADLINE_US,
                    "CONTROL: the next keep-alive turn is past the deadline: {asked:?}"
                );
                let mut opts = remote_get();
                opts.timeout_ms = DEADLINE_MS;
                let (issued, asked_leg) = ask(&engine, "demo/lease/thread", &opts, None);
                assert_eq!(issued, Ok(1));
                leg.replace(Some(asked_leg));
                asked_at.set(asked.now_us);
                assert_eq!(
                    lease.rung.load(Ordering::SeqCst),
                    1,
                    "the get rang the ledger's waker"
                );
                false
            })];
            let follow = |asked: Asked| {
                let held = leg.borrow();
                let held = held.as_ref().expect("the get was asked");
                let waited = asked.now_us - asked_at.get();
                if held.lock().unwrap().ended {
                    assert!(waited >= DEADLINE_US, "ended {waited} us after the ask");
                    ended.set(true);
                    return true;
                }
                assert!(
                    asked.at_us > asked.now_us && asked.at_us - asked_at.get() <= DEADLINE_US,
                    "the next turn is owed by the deadline: {asked:?}"
                );
                sim.advance_us(asked.at_us - asked.now_us);
                false
            };
            for _ in 0..8 {
                steps.push(Box::new(follow));
            }
            let host = Scripted::new(&sim, &owed, &rung, steps).with_lease(&lease);
            run_turns(&engine, &host);
            assert!(ended.get(), "the get ended within the planned waits");
            let held = leg.borrow();
            let replies = held.as_ref().unwrap().lock().unwrap().replies.clone();
            assert_eq!(replies.len(), 1, "{replies:?}");
            assert_eq!(replies[0].0, ReplyKind::Err);
            assert_eq!(replies[0].2, b"Timeout");
        });
    }

    /// A get asked half a millisecond off the clock's millisecond owes the turn that ends it at its
    /// deadline to the microsecond: the turn its ring owes names the next by the deadline itself,
    /// and the wait after it ends there. The CONTROL is the first wait, which ends past the
    /// deadline. Turned red by turns whose next is counted in whole milliseconds of the session's
    /// clock (`Session::lease_turn`'s gets' due, `Ledger::lease_turn_by`), which end that wait a
    /// millisecond past the deadline.
    #[cfg(feature = "query")]
    #[test]
    fn a_get_asked_off_a_millisecond_is_owed_its_turn_at_its_deadline() {
        const DEADLINE_MS: u32 = 40;
        const DEADLINE_US: u64 = DEADLINE_MS as u64 * 1000;
        each_seed(|seed| {
            let sim = Sim::new(seed);
            let router = sim.stand_in(CatchAll::None);
            let engine = sim.open(sim.config().with(|config| CoopConfig {
                lease_ms: LEASE_MS,
                lease_beside_read: Some(LeaseBesideRead),
                ..config
            }));
            settle(&sim, &router, &engine, Command::Silence);
            let (owed, rung) = (
                Arc::new(AtomicBool::new(false)),
                Arc::new(AtomicUsize::new(0)),
            );
            let lease = Arc::new(LeaseRung::default());
            let deadline_us = Cell::new(0);
            let steps: Vec<Step<'_>> = vec![
                Box::new(|asked| {
                    assert!(
                        asked.at_us - asked.now_us > DEADLINE_US + 2_000,
                        "CONTROL: the next keep-alive turn is past the deadline: {asked:?}"
                    );
                    sim.advance_us(1_500 - asked.now_us % 1_000);
                    let now_us = sim.clock().now_us();
                    assert_eq!(now_us % 1_000, 500, "half a millisecond off");
                    let mut opts = remote_get();
                    opts.timeout_ms = DEADLINE_MS;
                    let (issued, _leg) = ask(&engine, "demo/lease/offset", &opts, None);
                    assert_eq!(issued, Ok(1));
                    deadline_us.set(now_us + DEADLINE_US);
                    false
                }),
                Box::new(|asked| {
                    assert_eq!(
                        asked.at_us,
                        deadline_us.get(),
                        "the turn after the ask is owed at the get's deadline: {asked:?}"
                    );
                    true
                }),
            ];
            let host = Scripted::new(&sim, &owed, &rung, steps).with_lease(&lease);
            run_turns(&engine, &host);
            assert!(
                host.steps.borrow().is_empty(),
                "every planned wait was asked"
            );
        });
    }
}
