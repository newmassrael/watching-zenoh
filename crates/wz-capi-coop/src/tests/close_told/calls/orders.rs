// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The orders of a call and a close that are named one by one: a thread stands after so many of its
//! steps while the others go on, once for each step it has. They reach what a search of one
//! preemption does not, three threads that each stand once, and are walked over each form a session
//! is run in: dialled, listening, read by its own task, and over the program's links.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use wz_capi_port::{ReadTaskStartRefused, SessionDrive};
use wz_host_sync::model::scope;
use wz_host_sync::{Mutex, Parker};
use wz_platform::os;

use super::super::super::sim::{in_one_order, SetClock, Sim};
use super::{on_scene, Act, Call, Names, Over, Scene, Told, CALLS};
use crate::engine::ReaderBody;
use crate::{CoopLinks, Session};

/// The read task of a session, started and to be run where the test says.
struct ReadTask<L: CoopLinks + 'static> {
    body: ReaderBody<L, SetClock>,
    /// The thread the session joins for the task's, which ends as the run does.
    ended: Arc<Parker>,
}

impl<L: CoopLinks + 'static> ReadTask<L> {
    /// Start the read task of `engine`, its run left to [`Self::run`].
    fn started(engine: &Session<L, SetClock>) -> Self {
        let made = Mutex::new(None);
        let ended = Arc::<Parker>::default();
        engine
            .start_reader(false, |body| {
                let mut first = made.lock();
                if first.is_some() {
                    // A team's other threads read nothing: the world is not theirs.
                    return os::spawn(move || drop(body))
                        .map_err(|_| ReadTaskStartRefused::NoThread);
                }
                *first = Some(body);
                let ended = Arc::clone(&ended);
                os::spawn(move || ended.park()).map_err(|_| ReadTaskStartRefused::NoThread)
            })
            .expect("the read task starts");
        let body = made.lock().take().expect("the start gave its body");
        Self { body, ended }
    }

    /// Run the task until it is stopped.
    fn run(self) {
        self.body.run();
        self.ended.unpark();
    }
}

/// `call` as its door makes it.
fn by_door<L: CoopLinks + 'static>(
    engine: &Session<L, SetClock>,
    call: Call,
    names: Names,
) -> Told {
    if engine.life().is_closed() {
        return Told::Closed;
    }
    call.make(engine, names)
}

/// [`by_door`], and where it was told of the close, every call of its thread after it, each told so.
fn by_door_and_after<L: CoopLinks + 'static>(
    engine: &Session<L, SetClock>,
    call: Call,
    names: Names,
) -> Told {
    let told = by_door(engine, call, names);
    if told == Told::Closed {
        for &after in CALLS {
            assert_eq!(
                by_door(engine, after, names),
                Told::Closed,
                "{after:?} behind {call:?}, which was told of the close"
            );
        }
    }
    told
}

/// Where a named order of a call and a close has its threads stand (`stand_back_after`).
#[derive(Debug, Clone, Copy)]
enum Stands {
    /// The call stands after so many steps while a put of another thread is made and answered, and
    /// the close is called behind that answer.
    BesideAPut(usize),
    /// The call stands after so many steps, the close after so many of its own, and the call goes
    /// on to its end before the close does.
    AmidTheClose(usize, usize),
    /// A put of another thread stands after so many steps, the call is made behind it, the close is
    /// called once the call ended or waits, and the put goes on once the close waits too.
    BehindAPut(usize),
    /// The call stands after so many steps while the close goes on to its mark of the session, goes
    /// on for so many more, stands again as the close tells the links their end, and goes on once the
    /// close waits for it.
    AcrossTheMark(usize, usize),
}

/// How long a call that stands beside a put does not go on at all: past every wait of the close
/// for it that has a bound.
const STILL_NS: u64 = 3_600_000_000_000;

/// How long a put a call is made behind does not go on: until the close waits, and short of any
/// bound of its wait.
const HOLDS_NS: u64 = 10_000_000;

/// The calling thread stands here behind each that goes on or stood before it.
fn stands_behind() {
    wz_host_sync::model::stand_back_after(0, 0);
    wz_host_sync::model::switch_point();
}

/// Whether `call` calls its program's callback as it is made: a listener told that it matches.
fn calls_back(call: Call) -> bool {
    #[cfg(feature = "key-matching-listener")]
    return matches!(call, Call::MatchingListener);
    #[cfg(not(feature = "key-matching-listener"))]
    {
        let _ = call;
        false
    }
}

/// `call` and a close in the order `stands` names: whether the thread that stands first did, and
/// whether the close stood, or, behind a put, began before the call was answered.
fn made_in_order(over: Over, call: Call, stands: Stands) -> (bool, bool) {
    in_one_order(move |sim| on_scene(sim, over, InOrder { call, stands }))
}

/// A call and a close in the order [`Stands`] names, as [`made_in_order`] says.
struct InOrder {
    call: Call,
    stands: Stands,
}

impl Act for InOrder {
    type Out = (bool, bool);

    fn on<L: CoopLinks + 'static>(self, sim: &Sim, scene: Scene<L>, over: Over) -> (bool, bool) {
        use wz_host_sync::model::{stand_back_after, stand_back_again_after, stood_back};

        let Self { call, stands } = self;
        let Scene {
            router,
            engine,
            names,
        } = scene;
        let read = matches!(over, Over::TcpRead).then(|| ReadTask::started(&engine));
        let before = router.seen(|seen| (call.heard(seen), seen.pushes));
        // The close's own sleeps pass the time a thread stands for.
        sim.waits_sleep();
        // A call the close goes on past stands until the close waits for it alone.
        let (first, steps, still_ns) = match stands {
            // A read task reads on through that time, wait after wait, and a close waits as long for
            // a call of the program's callback.
            Stands::BesideAPut(steps) if matches!(over, Over::TcpRead) || calls_back(call) => {
                (call, steps, HOLDS_NS)
            }
            Stands::BesideAPut(steps) => (call, steps, STILL_NS),
            Stands::AmidTheClose(steps, _) | Stands::AcrossTheMark(steps, _) => (call, steps, 0),
            Stands::BehindAPut(steps) => (Call::Put, steps, HOLDS_NS),
        };
        let began = AtomicBool::new(false);
        let play = || {
            scope(|threads| {
                let beside = threads.spawn(|| {
                    stand_back_after(steps, still_ns);
                    if let Stands::AcrossTheMark(_, more) = stands {
                        stand_back_again_after(more, 0);
                    }
                    let told = by_door_and_after(&engine, first, names);
                    (told, stood_back())
                });
                let (other, closed) = match stands {
                    Stands::BesideAPut(_) => {
                        let other = threads.spawn(|| by_door(&engine, Call::Put, names));
                        let other = other.join();
                        assert_ne!(other, Told::Closed, "CONTROL: the session stands");
                        SessionDrive::close(&*engine);
                        (Some(other), stood_back())
                    }
                    Stands::AmidTheClose(_, steps) => {
                        stands_behind();
                        stand_back_after(steps, 0);
                        SessionDrive::close(&*engine);
                        (None, stood_back())
                    }
                    Stands::AcrossTheMark(..) => {
                        (engine.takes.close_marked).set(Box::new(|_| stands_behind()));
                        stands_behind();
                        SessionDrive::close(&*engine);
                        (None, stood_back())
                    }
                    Stands::BehindAPut(_) => {
                        let other = threads.spawn(|| {
                            let told = by_door_and_after(&engine, call, names);
                            (told, began.load(Ordering::Relaxed))
                        });
                        stands_behind();
                        began.store(true, Ordering::Relaxed);
                        SessionDrive::close(&*engine);
                        let (told, crossed) = other.join();
                        (Some(told), crossed)
                    }
                };
                let (told, called) = beside.join();
                match stands {
                    Stands::BehindAPut(_) => (other.unwrap_or(told), Some(told), called, closed),
                    _ => (told, other, called, closed),
                }
            })
        };
        // The world is this thread's, so the task's run is too, and the close is another's.
        let (told, put, called, closed) = match read {
            Some(read) => scope(|threads| {
                let played = threads.spawn(play);
                read.run();
                played.join()
            }),
            None => play(),
        };
        sim.turns_to_rest();
        let after = router.seen(|seen| (call.heard(seen), seen.pushes));
        call.judge_room(over, told, put.unwrap_or(Told::Taken));
        let taken = |told| usize::from(told == Told::Taken);
        let puts = put.map_or(0, taken);
        let expected = if matches!(call, Call::Put | Call::Delete | Call::PublishersPut) {
            (taken(told) + puts, taken(told) + puts)
        } else {
            (taken(told), puts)
        };
        assert_eq!(
            (after.0 - before.0, after.1 - before.1),
            expected,
            "{call:?} over {over:?} standing as {stands:?} says, told {told:?}, a put {put:?}"
        );
        (called, closed)
    }
}

/// The forms of a session the named orders are walked over.
const FORMS: &[Over] = &[
    Over::Tcp,
    #[cfg(feature = "listen")]
    Over::TcpListened,
    Over::TcpRead,
    Over::Program,
    Over::ProgramDatagrams,
];

/// `walk` of each call over each form.
fn each_form(walk: impl Fn(Over, Call)) {
    for over in FORMS {
        CALLS.iter().for_each(|&call| walk(*over, call));
    }
}

/// Every put answered before the close began reaches the peer, wherever a call of another thread
/// stands meanwhile: each step of the call is one it stands at. Turned red by a close that ends the
/// link behind what a call left to another's.
#[test]
fn a_put_answered_before_the_close_is_heard_wherever_another_call_stands() {
    each_form(|over, call| {
        let steps = (0..).take_while(|at| made_in_order(over, call, Stands::BesideAPut(*at)).0);
        assert!(steps.count() > 0, "CONTROL: {call:?} over {over:?} stood");
    });
}

/// How many steps of a close lie between two at which it stands for one step of a call.
const CLOSE_STRIDE: usize = 61;

/// [`CLOSE_STRIDE`] over the forms whose close is walked once more, each run in turn with every other
/// simulation of the process: the steps it passes over at one step of the call it stands at beside
/// another.
const FORM_STRIDE: usize = 997;

/// A call that goes on to its end amid the close is heard or told of the close, wherever each stands
/// as the other goes on. Turned red by a close that marks the session and looks at its links in two
/// steps a call ends between.
#[test]
fn a_call_that_ends_amid_the_close_is_heard_or_told_of_it() {
    amid_its_close(Over::Tcp, CLOSE_STRIDE);
}

/// [`a_call_that_ends_amid_the_close_is_heard_or_told_of_it`] of a session its peer dialled.
#[cfg(feature = "listen")]
#[test]
fn a_call_that_ends_amid_a_listeners_close_is_heard_or_told_of_it() {
    amid_its_close(Over::TcpListened, FORM_STRIDE);
}

/// [`a_call_that_ends_amid_the_close_is_heard_or_told_of_it`] of a session its read task reads.
#[test]
fn a_call_that_ends_amid_the_close_of_a_read_task_is_heard_or_told_of_it() {
    amid_its_close(Over::TcpRead, FORM_STRIDE);
}

/// [`a_call_that_ends_amid_the_close_is_heard_or_told_of_it`] over a stream of the program's.
#[test]
fn a_call_that_ends_amid_the_close_of_the_programs_stream_is_heard_or_told_of_it() {
    amid_its_close(Over::Program, FORM_STRIDE);
}

/// [`a_call_that_ends_amid_the_close_is_heard_or_told_of_it`] over the program's datagrams.
#[test]
fn a_call_that_ends_amid_the_close_of_the_programs_datagrams_is_heard_or_told_of_it() {
    amid_its_close(Over::ProgramDatagrams, FORM_STRIDE);
}

/// Each call of a session over `over` that goes on to its end amid the close, wherever it stands and
/// at every `stride`th step of the close.
fn amid_its_close(over: Over, stride: usize) {
    for &call in CALLS {
        for at in 0.. {
            let mut stood = false;
            for close_at in (at % stride..).step_by(stride) {
                let (called, closed) =
                    made_in_order(over, call, Stands::AmidTheClose(at, close_at));
                stood |= called;
                if !closed {
                    break;
                }
            }
            if !stood {
                break;
            }
        }
    }
}

/// A call that waits behind a put of another thread as the close begins is heard or told of the
/// close, wherever that put stands. Turned red by a call answered taken whose link the close ended
/// before it had its turn there.
#[test]
fn a_call_behind_a_put_the_close_overtakes_is_heard_or_told_of_it() {
    each_form(|over, call| {
        let mut waited = 0;
        for at in 0.. {
            let (stood, crossed) = made_in_order(over, call, Stands::BehindAPut(at));
            waited += usize::from(crossed);
            if !stood {
                break;
            }
        }
        assert!(
            waited > 0,
            "CONTROL: {call:?} over {over:?} waited behind the put"
        );
    });
}

/// A message that may be dropped beside a close that waits for a stopped thread no longer than its time.
#[cfg(wz_close_hands_on)]
mod refused {
    use wz_capi_port::{FanoutError, WireKey};
    use wz_session_core::locality::Locality;
    use wz_session_core::publish_options::PublishOptions;
    use wz_session_core::qos::CongestionControl;

    use super::super::{States, KEY};
    use super::*;

    /// Which thread of [`BesideAStop`] stands.
    #[derive(Debug, Clone, Copy)]
    enum Stops {
        /// One that makes a message of its own, which the message judged is made behind and the close
        /// called behind that: where the message judged waits for what the one that stands holds, the close
        /// begins amid its wait.
        Ahead,
        /// The one that makes the message judged, the close called behind another's message.
        Sender,
        /// The one that closes the session, the message judged made as it stands.
        Closer,
    }

    /// A message that may be dropped, beside the session's close, where a thread stands after `at` of its
    /// steps for longer than such a message waits.
    struct BesideAStop {
        call: Call,
        payload: &'static [u8],
        stops: Stops,
        at: usize,
    }

    /// What a put carries that is more than a link keeps laid of those another thread's hold kept out.
    const LONG: &[u8] = &[0xb5; 70_000];

    /// How long a message of [`BesideAStop`] waits before it is dropped, in microseconds.
    const DROP_US: u64 = 10_000;

    /// How long its thread stands: past that wait, and short of the close's.
    const PAST_A_DROP_NS: u64 = 4_000 * DROP_US;

    /// What a message that may be dropped came to, and whether the session's close had marked it by then.
    type Dropping = (Result<usize, FanoutError>, bool);

    impl Act for BesideAStop {
        /// What the message judged came to; `None` where no thread stood.
        type Out = Option<Dropping>;

        fn states(&self) -> States {
            States {
                wait_before_drop_us: Some(DROP_US),
                ..States::default()
            }
        }

        fn on<L: CoopLinks + 'static>(self, sim: &Sim, scene: Scene<L>, over: Over) -> Self::Out {
            use wz_host_sync::model::{stand_back_after, stood_back};

            let Self {
                call,
                payload,
                stops,
                at,
            } = self;
            let (router, engine) = (scene.router, scene.engine);
            sim.waits_sleep();
            let before = router.seen(|seen| seen.pushes);
            let droppable = |call| -> Dropping {
                let options = match call {
                    Call::Delete => PublishOptions::del(),
                    _ => PublishOptions::put(),
                };
                let sent = engine.publish_on_wire_all(
                    KEY,
                    &WireKey::literal(),
                    payload,
                    &options
                        .with_locality(Locality::Remote)
                        .with_congestion_control(CongestionControl::Drop),
                );
                (sent, engine.life().is_closed())
            };
            let stands = |call| {
                stand_back_after(at, PAST_A_DROP_NS);
                (droppable(call), stood_back())
            };
            let (judged, other, stood) = scope(|threads| match stops {
                Stops::Ahead => {
                    let ahead = threads.spawn(|| stands(Call::Put));
                    let judged = threads.spawn(|| droppable(call));
                    stands_behind();
                    SessionDrive::close(&*engine);
                    let (other, stood) = ahead.join();
                    (judged.join(), Some(other), stood)
                }
                Stops::Sender => {
                    let sender = threads.spawn(|| stands(call));
                    let other = threads.spawn(|| droppable(Call::Put)).join();
                    SessionDrive::close(&*engine);
                    let (judged, stood) = sender.join();
                    (judged, Some(other), stood)
                }
                Stops::Closer => {
                    let closer = threads.spawn(|| {
                        stand_back_after(at, PAST_A_DROP_NS);
                        SessionDrive::close(&*engine);
                        stood_back()
                    });
                    stands_behind();
                    (droppable(call), None, closer.join())
                }
            });
            sim.turns_to_rest();
            let heard = router.seen(|seen| seen.pushes) - before;
            let answers = [Some(judged), other].into_iter().flatten();
            let taken = answers.filter(|(sent, _)| sent.is_ok()).count();
            // The peer counts no chain of fragments.
            let heard = if payload == LONG { taken } else { heard };
            assert_eq!(
                heard, taken,
                "{call:?} over {over:?}, {stops:?} standing after {at} steps: {judged:?}, another {other:?}"
            );
            stood.then_some(judged)
        }
    }

    /// A message that may be dropped, answered once the session's close has marked it, is heard or told of
    /// that close, wherever a thread ahead of it, the one that makes it or the closing one stands past the
    /// message's wait: none is told that it was dropped for want of its turn, which its program would
    /// make again. Turned red by a turn on the session that did not come answered as a drop with the
    /// close's mark not asked for (`Session::live_in_turn`).
    #[test]
    fn a_droppable_message_refused_beside_the_close_is_told_the_close() {
        const SHORT: &[u8] = b"beside";
        // No laying of a long one beside the others: they end before it is asked for.
        const CASES: [(Call, &[u8], &[Stops]); 3] = [
            (
                Call::Put,
                SHORT,
                &[Stops::Ahead, Stops::Sender, Stops::Closer],
            ),
            (Call::Delete, b"", &[Stops::Ahead]),
            (Call::Put, LONG, &[Stops::Ahead]),
        ];
        for (call, payload, stands) in CASES {
            for &stops in stands {
                let (mut told_closed, mut dropped) = (0, Vec::new());
                for at in 0.. {
                    let came_to = in_one_order(move |sim| {
                        on_scene(
                            sim,
                            Over::Tcp,
                            BesideAStop {
                                call,
                                payload,
                                stops,
                                at,
                            },
                        )
                    });
                    let Some((sent, closed)) = came_to else {
                        break;
                    };
                    match sent {
                        Err(FanoutError::SessionClosed) => told_closed += 1,
                        Err(other) if closed => dropped.push((at, other)),
                        _ => {}
                    }
                }
                assert!(dropped.is_empty(), "{call:?}, {stops:?}: {dropped:?}");
                assert!(
                    told_closed > 0,
                    "CONTROL: {call:?}, {stops:?} met the close"
                );
            }
        }
    }
}

/// How many steps of a put lie between two at which it stands across the close's mark: fewer than one
/// hold of its link's place takes.
const HOLD_STRIDE: usize = 3;

/// The program's links, whose place a put may hold as the close ends them.
const PROGRAMS: [Over; 2] = [Over::ProgramDatagrams, Over::Program];

/// A put that holds its link's place as the close ends the link is heard or told of the close,
/// wherever it stands as the close marks the session and wherever as the link ends: what it writes
/// there waits for the drive thread's step, and the close makes the last. Turned red by an end the
/// holder of the place writes on its own thread, where the program takes nothing
/// (`wz_runtime_coop::faces`, `close_held`), in a build whose links keep no batch the program did not
/// take (`tx-lend-only`).
#[test]
fn a_put_that_holds_its_link_as_the_close_ends_it_is_heard_or_told_of_the_close() {
    for over in PROGRAMS {
        let mut stood = 0;
        // Each of the two is walked a stride at a time, the second from another step for each first.
        for (nth, at) in (0..).step_by(HOLD_STRIDE).enumerate() {
            let across = |more| made_in_order(over, Call::Put, Stands::AcrossTheMark(at, more)).0;
            let steps = (nth % HOLD_STRIDE..).step_by(HOLD_STRIDE);
            let stands = steps.take_while(|more| across(*more)).count();
            stood += stands;
            if stands == 0 && !across(0) {
                break;
            }
        }
        assert!(stood > 0, "CONTROL: a put over {over:?} stood");
    }
}

// A close beside a put whose thread stands still inside its send. Only a close that leaves what is
// left of it to that thread ends within its time, so the other builds have nothing to hold it to. What
// each link did not take is read from the log, which counts it where the links keep their facts.
#[cfg(all(feature = "link-facts", wz_close_hands_on))]
mod stands {
    use wz_capi_port::{BatchStep, FanoutError};

    use super::super::super::super::sim::{SESSION_HOST, STAND_IN_AT};
    use super::super::super::super::warnings;
    use super::super::{CongestionControl, Locality, PublishOptions, States, WireKey, KEY};
    use super::*;

    /// What a thread makes beside a put whose thread stands still, before it closes the session.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    enum Meanwhile {
        Nothing,
        /// A droppable put.
        Put,
        /// A put that waits, of a thread of its own.
        Waits,
        /// [`Self::Waits`], whose thread stands too, after so many of its steps and until the first went on.
        WaitsAndStands(usize),
        /// The declaration of a token.
        Token,
        /// A put that waits, which the program's batch window holds before the one that stands is made.
        Window,
    }

    /// When the peer of the link ends its stream, which the session's read finds.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    enum PeerEnds {
        Never,
        /// As the put stands, its read past the end before the session closes.
        Before,
        /// As the close waits for what the thread that stands holds.
        Amid,
        /// Before the put, the read that found the end looking at it once the close began.
        Ahead,
    }

    /// What a close beside a put whose thread stands still came to.
    #[derive(Debug)]
    struct CameTo {
        /// How long the close took in all, in the microseconds of its clock.
        took_us: u64,
        /// The puts behind the one that stands, answered once the close gave up, and that one where the close
        /// gave up on its take of the session, which no stream had taken by then, by what each was told, but
        /// for those told that the session closed.
        untold_of_the_close: Vec<String>,
        /// The puts and the declarations answered as taken.
        answered: usize,
        /// Those of them the peer heard.
        heard: usize,
        /// The messages the log says never left, and the bytes it says no host acknowledged.
        said: (usize, usize),
        /// Whether the read found the end of the link before the session closed.
        found_ahead: bool,
    }

    impl CameTo {
        /// Whether all that was answered as taken was heard or said: what a stream took and no host is known to
        /// have has its bytes said.
        fn is_told(&self) -> bool {
            let (never_left, unacknowledged) = self.said;
            let taken = self.answered.checked_sub(self.heard + never_left);
            taken.is_some_and(|taken| taken * STANDS.len() <= unacknowledged)
        }

        /// Whether the close ended within its time and all of it was told.
        fn is_whole(&self) -> bool {
            self.took_us <= CLOSE_US && self.untold_of_the_close.is_empty() && self.is_told()
        }
    }

    /// A close of a session over `over` beside a put of `congestion` whose thread stands still after `at` of
    /// its steps for twice as long as a close may take, and behind what the closing thread made
    /// `meanwhile`: `None` where the first has no such step.
    fn close_beside_a_thread_that_stands(
        over: Over,
        congestion: CongestionControl,
        meanwhile: Meanwhile,
        (ends, lease_ms): (PeerEnds, Option<u64>),
        at: usize,
    ) -> Option<CameTo> {
        in_one_order(move |sim| {
            // Written here: the gate that reads test sources takes a type named outside the
            // checker's closure to run its threads on the host.
            let stood = Stood {
                congestion,
                meanwhile,
                ends,
                lease_ms,
                at,
            };
            on_scene(sim, over, stood)
        })
    }

    /// All a close waits for, in microseconds.
    const CLOSE_US: u64 = wz_session_core::caps::LINK_CLOSE_LINGER_US as u64;

    /// The scene of [`close_beside_a_thread_that_stands`].
    struct Stood {
        congestion: CongestionControl,
        meanwhile: Meanwhile,
        ends: PeerEnds,
        lease_ms: Option<u64>,
        at: usize,
    }

    /// What the put whose thread stands carries, and the one made behind it: no other message of the scene does.
    const STANDS: &[u8] = b"stands";
    const BESIDE: &[u8] = b"behind";
    const PAYLOADS: [&[u8]; 2] = [STANDS, BESIDE];

    /// What a put of [`Stood`] came to.
    struct Answered {
        payload: &'static [u8],
        told: Result<usize, FanoutError>,
        /// Whether the close had returned.
        late: bool,
    }

    impl Act for Stood {
        type Out = Option<CameTo>;

        fn states(&self) -> States {
            States {
                lease_ms: self.lease_ms,
                ..States::default()
            }
        }

        fn on<L: CoopLinks + 'static>(
            self,
            sim: &Sim,
            scene: Scene<L>,
            over: Over,
        ) -> Option<CameTo> {
            use wz_host_sync::model::{now_ns, stand_back_after, stood_back};

            let Self {
                congestion,
                meanwhile,
                ends,
                lease_ms: _,
                at,
            } = self;
            let Scene { router, engine, .. } = scene;
            let read = matches!(over, Over::TcpRead).then(|| ReadTask::started(&engine));
            // The bytes of a declaration are counted by who may write it alone.
            let least = match meanwhile {
                Meanwhile::Token => 0,
                _ => STANDS.len(),
            };
            let left = || warnings::left(least, ends != PeerEnds::Never);
            let both = |one: (usize, usize), more: (usize, usize)| (one.0 + more.0, one.1 + more.1);
            // How many puts of a payload the peer heard.
            let heard_of = |payload: &[u8]| {
                router.seen(|seen| {
                    seen.samples
                        .iter()
                        .filter(|(_, got)| got == payload)
                        .count()
                })
            };
            let tokens = || router.seen(|seen| Call::Token.heard(seen));
            let before = tokens();
            sim.record_writes_from(SESSION_HOST);
            // Whether a stream of the session's took a put of the payload.
            let taken = |payload: &[u8]| {
                let streams = sim.recorded_writes();
                let holds = |bytes: &Vec<u8>| bytes.windows(payload.len()).any(|at| at == payload);
                streams.iter().any(holds)
            };
            sim.waits_sleep();
            sim.takes_a_write_past_an_end();
            // A thread that waits for the session, the put behind or the read, has it first.
            let handed_on = Arc::new(AtomicBool::new(false));
            // Only a close left to another thread is taken up again, which the other builds have not.
            #[cfg(wz_close_hands_on)]
            (engine.takes.before_close_goes_on).set(Box::new({
                let handed_on = Arc::clone(&handed_on);
                move || {
                    handed_on.store(true, Ordering::Relaxed);
                    if ends != PeerEnds::Never {
                        stands_behind();
                    }
                }
            }));
            let returned = AtomicBool::new(false);
            // The session's own subscribers are asked as well: none of them is for this key.
            let put = |payload: &'static [u8], congestion| {
                let options = PublishOptions::put()
                    .with_locality(Locality::Any)
                    .with_congestion_control(congestion);
                let told = engine.publish_on_wire_all(KEY, &WireKey::literal(), payload, &options);
                let late = returned.load(Ordering::Relaxed);
                Answered {
                    payload,
                    told,
                    late,
                }
            };
            warnings::keep();
            let peer_ends = || {
                Parker::new().park_timeout_ns(1_000_000);
                sim.end_stream_at(STAND_IN_AT);
            };
            let ends_and_is_read = || {
                let looks = Arc::<Parker>::default();
                let looked = Arc::clone(&looks);
                (engine.takes.before_ended_look).set(Box::new(move || {
                    looked.unpark();
                    if ends == PeerEnds::Ahead {
                        Parker::new().park_timeout_ns(5_000_000);
                    }
                }));
                peer_ends();
                // A read of the world waits its bound out.
                looks.park_timeout_ns(1_000 * CLOSE_US)
            };
            let play = || {
                warnings::keep();
                let mut found_ahead = ends == PeerEnds::Ahead && ends_and_is_read();
                let batched = (meanwhile == Meanwhile::Window).then(|| {
                    assert_eq!(engine.batch_all(BatchStep::Start), 1, "CONTROL: a window");
                    put(BESIDE, CongestionControl::Block)
                });
                scope(|threads| {
                    let first = threads.spawn(|| {
                        warnings::keep();
                        stand_back_after(at, 2_000 * CLOSE_US);
                        let put = put(STANDS, congestion);
                        let stood = stood_back();
                        (put, left(), stood)
                    });
                    // Until the put stands or is done.
                    Parker::new().park_timeout_ns(1);
                    let (mut beside, mut waits, mut declared) = (batched, None, 0);
                    match meanwhile {
                        Meanwhile::Nothing | Meanwhile::Window => {}
                        Meanwhile::Put => beside = Some(put(BESIDE, CongestionControl::Drop)),
                        Meanwhile::Waits | Meanwhile::WaitsAndStands(_) => {
                            waits = Some(threads.spawn(|| {
                                warnings::keep();
                                if let Meanwhile::WaitsAndStands(at) = meanwhile {
                                    stand_back_after(at, 0);
                                }
                                let put = put(BESIDE, CongestionControl::Block);
                                let stood = stood_back();
                                (put, left(), stood)
                            }));
                            Parker::new().park_timeout_ns(1_000_000);
                        }
                        // One the link has no room for is refused to a client, which then holds none.
                        Meanwhile::Token => {
                            declared = usize::from(
                                engine
                                    .declare_entity_on_wire(
                                        KEY,
                                        WireKey::literal(),
                                        None,
                                        wz_capi_port::ListenerAsk::token(()),
                                    )
                                    .is_ok(),
                            );
                        }
                    }
                    if ends == PeerEnds::Before {
                        found_ahead = ends_and_is_read();
                        Parker::new().park_timeout_ns(1_000_000);
                    }
                    let amid = (ends == PeerEnds::Amid).then(|| threads.spawn(peer_ends));
                    let began = now_ns();
                    SessionDrive::close(&*engine);
                    let took_us = (now_ns() - began) / 1_000;
                    let taken_by_then = PAYLOADS.map(taken);
                    returned.store(true, Ordering::Relaxed);
                    if let Some(amid) = amid {
                        amid.join();
                    }
                    let (first, mut said, mut stood) = first.join();
                    let waited = waits.map(|waits| {
                        let (put, more, stood_too) = waits.join();
                        said = both(said, more);
                        stood &= stood_too;
                        put
                    });
                    said = both(said, left());
                    let puts: Vec<Answered> = [Some(first), beside, waited]
                        .into_iter()
                        .flatten()
                        .collect();
                    let untold = |put: &&Answered| {
                        let taken = PAYLOADS.iter().zip(taken_by_then);
                        let given_up = put.payload != STANDS || handed_on.load(Ordering::Relaxed);
                        // One that waited on a link its peer ended is told that one's end.
                        let refused = matches!(put.told, Err(FanoutError::SessionClosed))
                            || (ends != PeerEnds::Never && put.told == Err(FanoutError::LinkLost));
                        (put.late && given_up)
                            && !refused
                            && !taken
                                .into_iter()
                                .any(|(of, taken)| *of == put.payload && taken)
                    };
                    let untold_of_the_close = puts
                        .iter()
                        .filter(untold)
                        .map(|put| format!("{}: {:?}", put.payload.escape_ascii(), put.told))
                        .collect();
                    stood.then(|| {
                        let sent = puts.iter().filter(|put| put.told.is_ok());
                        let sent: Vec<_> = sent.map(|put| put.payload).collect();
                        let came_to = CameTo {
                            took_us,
                            untold_of_the_close,
                            answered: sent.len() + declared,
                            heard: 0,
                            said,
                            found_ahead,
                        };
                        (came_to, sent)
                    })
                })
            };
            let came_to = match read {
                Some(read) => scope(|threads| {
                    let played = threads.spawn(play);
                    read.run();
                    played.join()
                }),
                None => play(),
            };
            sim.turns_to_rest();
            came_to.map(|(came_to, sent)| CameTo {
                heard: sent.into_iter().map(heard_of).sum::<usize>() + tokens() - before,
                said: both(came_to.said, left()),
                ..came_to
            })
        }
    }

    /// A close ends within its one time wherever a thread stands still inside a put of its session: with a
    /// link's place in its hands, a lock of the session's, or none, and whatever of the session's own waits
    /// for what it holds. Each put answered as taken, that one and one made meanwhile by another thread, is
    /// heard or said in the log to have never left, once, by whichever thread is the last to hold what the
    /// close needs, and one that no link took by the close's return is told that the session closed. Turned
    /// red by a wait of the close that reads no time of its own, by a close that goes with what another thread
    /// holds left to nobody, and by a put whose answer reads no close that gave up on it.
    #[test]
    fn a_close_ends_within_its_time_wherever_a_put_stands() {
        closes_wherever_a_put_stands(
            FORMS,
            &[CongestionControl::Block, CongestionControl::Drop],
            &[Meanwhile::Nothing, Meanwhile::Put, Meanwhile::Waits],
            (PeerEnds::Never, None),
        );
    }

    /// [`a_close_ends_within_its_time_wherever_a_put_stands`] of a session whose lease is longer than its
    /// close, which ends its links then and no silence of theirs before it. Turned red by a turn of the close
    /// that waits for the send half of a link another thread writes on.
    #[test]
    fn a_close_shorter_than_its_lease_ends_within_its_time_wherever_a_put_stands() {
        closes_wherever_a_put_stands(
            FORMS,
            &[CongestionControl::Block, CongestionControl::Drop],
            &[Meanwhile::Nothing, Meanwhile::Put, Meanwhile::Waits],
            (PeerEnds::Never, Some(6 * CLOSE_US / 1_000)),
        );
    }

    /// The scene of [`a_close_tells_of_no_silence_by_waiting_for_a_thread_in_a_send`].
    struct BehindARefused {
        at: usize,
    }

    impl Act for BehindARefused {
        /// How long the close took, in the microseconds of its clock, where the put stood.
        type Out = Option<u64>;

        fn states(&self) -> States {
            States {
                lease_ms: Some(6 * CLOSE_US / 1_000),
                ..States::default()
            }
        }

        fn on<L: CoopLinks + 'static>(self, sim: &Sim, scene: Scene<L>, _over: Over) -> Self::Out {
            use wz_host_sync::model::{now_ns, stand_back_after, stood_back};

            const MESSAGE: usize = 700;
            const WINDOW: usize = 2 * MESSAGE;
            let Scene { router, engine, .. } = scene;
            let blocks = || {
                PublishOptions::put()
                    .with_locality(Locality::Remote)
                    .with_congestion_control(CongestionControl::Block)
            };
            let put = |payload: &[u8]| {
                engine.publish_on_wire_all(KEY, &WireKey::literal(), payload, &blocks())
            };
            sim.waits_sleep();
            sim.bound_streams(WINDOW);
            router.freeze();
            while put(&[0; MESSAGE]).is_ok() {}
            assert_eq!(engine.faces_up(), 1, "CONTROL: the link stands");
            scope(|threads| {
                let stands = threads.spawn(|| {
                    stand_back_after(self.at, 2_000 * CLOSE_US);
                    let _ = put(STANDS);
                    stood_back()
                });
                // Until the put stands, waits for room or is done.
                Parker::new().park_timeout_ns(1);
                let began = now_ns();
                SessionDrive::close(&*engine);
                let took_us = (now_ns() - began) / 1_000;
                stands.join().then_some(took_us)
            })
        }
    }

    /// A close of a session whose peer stopped reading, which a put found before, tells its link how long
    /// the peer was silent, and waits for no thread that stands still inside a send on that link to tell it.
    /// Turned red by a teller that waits for the send half of the link, which it reaches with no hold of the
    /// place the link's sends are made under (`StreamFlow::silent_for`).
    #[test]
    fn a_close_tells_of_no_silence_by_waiting_for_a_thread_in_a_send() {
        let mut late = Vec::new();
        let mut stood = 0;
        for at in 0.. {
            let closed = in_one_order(move |sim| on_scene(sim, Over::Tcp, BehindARefused { at }));
            let Some(took_us) = closed else {
                break;
            };
            stood += 1;
            if took_us > CLOSE_US {
                late.push((at, took_us));
            }
        }
        assert!(stood > 0, "CONTROL: a put stood");
        assert!(late.is_empty(), "{late:?}");
    }

    /// The scene of [`a_close_that_refuses_what_is_owed_ends_within_its_time_wherever_a_put_stands`].
    #[derive(Clone, Copy)]
    struct ClosedIfSettled {
        at: usize,
    }

    impl Act for ClosedIfSettled {
        /// How long the close and its report took, in the microseconds of their clock, and whether the
        /// session closed, where the put stood.
        type Out = Option<(u64, bool)>;

        fn on<L: CoopLinks + 'static>(self, sim: &Sim, scene: Scene<L>, _over: Over) -> Self::Out {
            use wz_host_sync::model::{now_ns, stand_back_after, stood_back};

            let Scene { engine, names, .. } = scene;
            engine.release_query(names.query);
            sim.rest(&engine);
            assert!(engine.is_settled(), "CONTROL: nothing owed");
            let options = PublishOptions::put()
                .with_locality(Locality::Any)
                .with_congestion_control(CongestionControl::Block);
            scope(|threads| {
                let stands = threads.spawn(|| {
                    stand_back_after(self.at, 2_000 * CLOSE_US);
                    let _ = engine.publish_on_wire_all(KEY, &WireKey::literal(), STANDS, &options);
                    stood_back()
                });
                // Until the put stands or is done.
                Parker::new().park_timeout_ns(1);
                let began = now_ns();
                let closed = engine.close_if_settled().is_ok();
                #[cfg(feature = "link-facts")]
                let report = engine.close_report();
                let took_us = (now_ns() - began) / 1_000;
                #[cfg(feature = "link-facts")]
                assert_eq!(
                    report == crate::CloseReport::Stands,
                    !closed,
                    "told of the close made"
                );
                stands.join().then_some((took_us, closed))
            })
        }
    }

    /// A close that refuses what the session owes its program, and the report after it, end within the one
    /// time of a close wherever a thread stands still inside a put of the session: closed where nothing is
    /// owed, and refused, the session left open, where that thread keeps it from being read. CONTROL: some
    /// put stood with the session in its hands and some without. Turned red by a take of the session ahead
    /// of the close that reads no time, and by one of the report's.
    #[test]
    fn a_close_that_refuses_what_is_owed_ends_within_its_time_wherever_a_put_stands() {
        for &over in FORMS {
            let (mut late, mut closes) = (Vec::new(), [0; 2]);
            for at in 0.. {
                let closed = in_one_order(move |sim| on_scene(sim, over, ClosedIfSettled { at }));
                let Some((took_us, closed)) = closed else {
                    break;
                };
                closes[usize::from(closed)] += 1;
                if took_us > CLOSE_US {
                    late.push((at, took_us, closed));
                }
            }
            assert!(late.is_empty(), "{over:?}: {late:?}");
            assert!(closes[0] > 0 && closes[1] > 0, "CONTROL: {closes:?}");
        }
    }

    /// [`a_close_ends_within_its_time_wherever_a_put_stands`] where the peer ends the stream before the close
    /// began, and while it waits for the thread that stands. CONTROL: the read found the end of some before
    /// the close. Turned red by a put that goes with the link its read lost and is answered as sent.
    #[test]
    fn a_put_that_stands_as_its_link_ends_beside_a_close_is_heard_or_said() {
        let ahead = [PeerEnds::Before, PeerEnds::Amid, PeerEnds::Ahead].map(|ends| {
            closes_wherever_a_put_stands(
                &[Over::TcpRead],
                &[CongestionControl::Block, CongestionControl::Drop],
                &[Meanwhile::Nothing, Meanwhile::Put, Meanwhile::Waits],
                (ends, None),
            )
        });
        assert!(ahead[0] > 0 && ahead[2] > 0, "CONTROL: {ahead:?}");
    }

    /// [`a_close_ends_within_its_time_wherever_a_put_stands`] of a declaration made meanwhile, whose row goes
    /// with the close while the link it was never told on stands still in another thread's hands. Turned red by
    /// a close that lets the row go uncounted, and by one that counts the row's own going as told to a peer.
    #[test]
    fn a_declaration_beside_a_put_that_stands_is_heard_or_said() {
        closes_wherever_a_put_stands(
            FORMS,
            &[CongestionControl::Drop],
            &[Meanwhile::Token],
            (PeerEnds::Never, None),
        );
    }

    /// [`a_close_ends_within_its_time_wherever_a_put_stands`] of a session whose program has a batch window
    /// open, which the close ends: a put the window holds was answered as sent, and lies on the link the
    /// thread that stands has. Turned red by an end of the window that waits for a link's place or for the
    /// session past the close's time, and by a window that goes with its link unsaid.
    #[test]
    fn a_window_open_beside_a_put_that_stands_is_heard_or_said() {
        closes_wherever_a_put_stands(
            FORMS,
            &[CongestionControl::Block, CongestionControl::Drop],
            &[Meanwhile::Window],
            (PeerEnds::Never, None),
        );
    }

    /// How many steps of a put lie between two at which it stands behind another that stands.
    const BEHIND_STRIDE: usize = 2;

    /// [`a_close_ends_within_its_time_wherever_a_put_stands`] where a put behind the one that stands has the
    /// session from it, the close left to it in turn, and stands there as the first goes on to its links.
    /// CONTROL: the two stood. Turned red by a put that is sent once its session's close gave up on it.
    #[test]
    fn a_put_whose_close_went_to_another_is_told_of_it() {
        let behind = |at| Meanwhile::WaitsAndStands(at);
        for ends in [PeerEnds::Never, PeerEnds::Before] {
            let (mut stood, mut wrong) = (0, Vec::new());
            for at in (0..).step_by(HOLD_STRIDE) {
                let one = |meanwhile| {
                    let drop = CongestionControl::Drop;
                    close_beside_a_thread_that_stands(
                        Over::TcpRead,
                        drop,
                        meanwhile,
                        (ends, None),
                        at,
                    )
                };
                if one(Meanwhile::Nothing).is_none() {
                    break;
                }
                for step in (0..).step_by(BEHIND_STRIDE) {
                    let Some(came_to) = one(behind(step)) else {
                        break;
                    };
                    stood += 1;
                    if !came_to.is_whole() {
                        wrong.push(format!("{ends:?} {at} {step}: {came_to:?}"));
                    }
                }
            }
            assert!(stood > 0, "CONTROL: the two stood");
            assert!(wrong.is_empty(), "{wrong:#?}");
        }
    }

    /// A close over each of `forms` beside a put of each of `congestions`, behind each of `meanwhiles`, its
    /// peer ending the stream as the first of `link` says and its session stating the lease of the other,
    /// wherever the put stands: how many links a read found ended before the session closed.
    fn closes_wherever_a_put_stands(
        forms: &[Over],
        congestions: &[CongestionControl],
        meanwhiles: &[Meanwhile],
        link: (PeerEnds, Option<u64>),
    ) -> usize {
        let mut wrong = Vec::new();
        let mut ahead = 0;
        for over in forms {
            for &congestion in congestions {
                for &meanwhile in meanwhiles {
                    let case = format!(
                        "{over:?} {congestion:?}, its link {link:?}, meanwhile {meanwhile:?}"
                    );
                    let mut stood = 0;
                    while let Some(came_to) =
                        close_beside_a_thread_that_stands(*over, congestion, meanwhile, link, stood)
                    {
                        ahead += usize::from(came_to.found_ahead);
                        if !came_to.is_whole() {
                            wrong.push(format!("{case} {stood}: {came_to:?}"));
                        }
                        stood += 1;
                    }
                    assert!(stood > 0, "CONTROL: {case}: the put stood");
                }
            }
        }
        assert!(wrong.is_empty(), "{wrong:#?}");
        ahead
    }
}
