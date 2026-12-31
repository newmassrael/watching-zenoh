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
}

/// How long a call that stands beside a put does not go on at all: past every wait of the close
/// for it that has a bound.
const STILL_NS: u64 = 3_600_000_000_000;

/// How long a put a call is made behind does not go on: until the close waits, and short of any
/// bound of its wait.
const HOLDS_NS: u64 = 10_000_000;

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
        use wz_host_sync::model::{stand_back_after, stood_back};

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
            Stands::AmidTheClose(steps, _) => (call, steps, 0),
            Stands::BehindAPut(steps) => (Call::Put, steps, HOLDS_NS),
        };
        let began = AtomicBool::new(false);
        let play = || {
            scope(|threads| {
                let beside = threads.spawn(|| {
                    stand_back_after(steps, still_ns);
                    let told = by_door_and_after(&engine, first, names);
                    (told, stood_back())
                });
                let stands_behind = || {
                    stand_back_after(0, 0);
                    wz_host_sync::model::switch_point();
                };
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
