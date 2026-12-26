// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A session's read made by tasks of a tokio runtime (driver form C,
//! docs/design/tokio-engine-exit.md sections 2.3 and 2.5), in place of a read task of the engine's.
//!
//! [`read_turns`] is the read: it calls the session's turn ([`DrivenSession::turn`]), which steps
//! the session with no wait and names the handles its read would wait on next, waits until one of
//! them is ready by the reactor's readiness ([`AsyncFd`]) or the turn's bound has passed, and turns
//! again, until a turn says the run is over. [`lease_turns`] makes the turns beside the read of a
//! session that sends its keep-alives there: those keep-alives, the write of what its senders left
//! in the windows they pace, and a get's deadline, as the engine's own thread makes them. [`owner_turns`] turns an owner
//! of faces of the engine's read team ([`DrivenOwner`]) the same way, waiting on its readiness set
//! ([`DriveHandle::Set`]). None holds a rule of the protocol nor wakes a future of the API's: the
//! session core's wakers do.
//!
//! The run is ended ([`DrivenSession::end`]) once, whether the read ran to its end or its future
//! was dropped, polled or not, since a stop or a close of the session waits for that end.
//!
//! The runtime the futures run on has its IO and its time enabled (`enable_io`, `enable_time`),
//! as the reactor's readiness and the bounds need them. Each wait registers the descriptors it
//! waits on with the reactor and deregisters them when it ends, before the next turn: a session
//! holds each descriptor a turn named open until its next turn or the run's end, its turns being
//! its only read ([`DrivenSession::turn`]), so a descriptor waited on is never one closed, or one
//! whose number names another file by then.

#![cfg(unix)]

#[cfg(test)]
use wz_test_panics as _;

use std::future::{poll_fn, Future};
use std::os::fd::{AsRawFd, RawFd};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::task::{Poll, Wake, Waker};
use std::time::Duration;

use tokio::io::unix::AsyncFd;
use tokio::io::Interest;
use tokio::sync::Notify;
use tokio::time::Instant;
use wz_capi_port::{
    BesideNext, BesideTurns, DriveHandle, DrivenOwner, DrivenRun, DrivenSession, DrivenTurn,
};

/// The milliseconds a wait beside a handle the reactor cannot wait on is bounded at, after which
/// the driver turns and looks again: the engine's own bound of a wait beside one.
const LOOK_AGAIN_MS: u32 = 1;

/// The read of `session`'s run `run`, armed by the engine for a driver: its turns, each bounded
/// at `most_ms` milliseconds, until one says the run is over. The run is ended when the future
/// completes or is dropped, whichever comes first, polled or not.
pub fn read_turns<S: DrivenSession>(
    session: S,
    run: DrivenRun,
    most_ms: u32,
) -> impl Future<Output = ()> + Send + 'static {
    // Made before the future, so a future dropped before its first poll still ends the run.
    let reader = RunEnd { session, run };
    async move { reader.turns(most_ms).await }
}

/// The turns beside `session`'s read, until the session answers none of its keep-alives (one
/// that sends them in its read, or is closed): the keep-alives at the time each turn names; where
/// its senders pace their links' windows, the write of what they left the batching time limit after
/// the first was left, as upstream's transmit task writes the batches its producers stage; and a
/// turn of the keep-alives at once where a get falls due before the next. The engine's own thread
/// makes the same turns (`BesideTurns` decides for both), so a session this driver turns batches a
/// stream as one its thread turns does. The paced windows are closed, what they hold written, when
/// the turns end or their future is dropped.
pub async fn lease_turns<S: DrivenSession>(session: S) {
    let beside = Beside {
        session,
        told: Arc::new(Told::default()),
    };
    let started = Instant::now();
    let now_us = || u64::try_from(started.elapsed().as_micros()).unwrap_or(u64::MAX);
    let limit_us = beside.session.pace_batches(beside.told.batch_wake());
    beside
        .session
        .watch_lease(Waker::from(Arc::clone(&beside.told)));
    let mut turns = BesideTurns::new(now_us(), limit_us);
    loop {
        let now = now_us();
        if beside.told.lease_owed.swap(false, Ordering::AcqRel) {
            turns.owe_lease(now);
        }
        let owed = beside.told.batch_owed.load(Ordering::Acquire);
        // The turns' stop is the drop of this future, so they are never told to stop here.
        match turns.next(now, owed, false) {
            BesideNext::End => break,
            BesideNext::LeaseTurn => match beside.session.lease_turn() {
                Some(next_us) => turns.leased(now_us(), next_us),
                None => break,
            },
            BesideNext::BatchTurn => {
                beside.told.batch_owed.store(false, Ordering::Release);
                if !beside.session.batch_turn() {
                    break;
                }
            }
            BesideNext::Wait { at_us, wakes } => beside.told.wait(started, at_us, wakes).await,
        }
    }
}

/// The turns beside a session's read as they run: the session, and what its senders' wake and its
/// gets' waker raise. Its drop closes the paced windows, whether the turns ended or their future
/// was dropped, so no message stays in a window nobody writes any more.
struct Beside<S: DrivenSession> {
    session: S,
    told: Arc<Told>,
}

impl<S: DrivenSession> Drop for Beside<S> {
    fn drop(&mut self) {
        self.session.end_paced_batches();
    }
}

/// What ends a wait of the turns beside the read early: a batch a sender left in a paced window,
/// and a get that falls due before the next turn of the keep-alives.
#[derive(Default)]
struct Told {
    notify: Notify,
    /// Raised by the wake the windows are given, lowered before the windows are written.
    batch_owed: AtomicBool,
    /// Raised by the waker the session's gets are given, lowered before the turn it owes.
    lease_owed: AtomicBool,
}

impl Told {
    /// The wake the paced windows call: the first since the windows were last written rings.
    fn batch_wake(self: &Arc<Self>) -> Arc<dyn Fn() + Send + Sync> {
        let told = Arc::clone(self);
        Arc::new(move || {
            if !told.batch_owed.swap(true, Ordering::AcqRel) {
                told.notify.notify_one();
            }
        })
    }

    /// Wait until `at_us` on the clock started at `started`, a turn of the keep-alives owed early,
    /// or, where `wakes`, a batch owed. A ring between the look at the flags and the wait is kept
    /// by `Notify` as a permit, so the wait ends at once rather than at its bound.
    async fn wait(&self, started: Instant, at_us: u64, wakes: bool) {
        if self.lease_owed.load(Ordering::Acquire)
            || (wakes && self.batch_owed.load(Ordering::Acquire))
        {
            return;
        }
        let rung = self.notify.notified();
        match started.checked_add(Duration::from_micros(at_us)) {
            Some(at) => {
                let _ = tokio::time::timeout_at(at, rung).await;
            }
            // An instant past the clock's reach is never come to: the wait is rung.
            None => rung.await,
        }
    }
}

impl Wake for Told {
    fn wake(self: Arc<Self>) {
        self.wake_by_ref();
    }

    fn wake_by_ref(self: &Arc<Self>) {
        if !self.lease_owed.swap(true, Ordering::AcqRel) {
            self.notify.notify_one();
        }
    }
}

/// The turns of `owner`, an owner of faces of the engine's read team, until a turn says it
/// ended: each turn, then a wait on what it named for at most its bound, as upstream's receive task
/// of a link awaits its link on a worker of the receive runtime. The owner is dropped when the
/// future completes or is dropped, which gives back whatever faces it still holds.
pub async fn owner_turns(mut owner: Box<dyn DrivenOwner>) {
    let mut waits = Vec::new();
    while let DrivenTurn::Wait { ms } = owner.turn(&mut waits) {
        if ms == 0 {
            tokio::task::yield_now().await;
        } else {
            wait_any(&waits, ms).await;
        }
    }
}

/// A run of a driven read, ended once when this is dropped.
struct RunEnd<S: DrivenSession> {
    session: S,
    run: DrivenRun,
}

impl<S: DrivenSession> RunEnd<S> {
    /// Turn until a turn says the run is over; the run is ended as `self` goes.
    async fn turns(self, most_ms: u32) {
        let mut waits = Vec::new();
        while let DrivenTurn::Wait { ms } = self.session.turn(self.run, most_ms, &mut waits) {
            if ms == 0 {
                // Input is held already: the next turn reads it, after the runtime's other tasks.
                tokio::task::yield_now().await;
            } else {
                wait_any(&waits, ms).await;
            }
        }
    }
}

impl<S: DrivenSession> Drop for RunEnd<S> {
    fn drop(&mut self) {
        self.session.end(self.run);
    }
}

/// A descriptor the session holds, named to the reactor for one wait: registered and deregistered
/// by the wait, never closed by it.
struct Borrowed(RawFd);

impl AsRawFd for Borrowed {
    fn as_raw_fd(&self) -> RawFd {
        self.0
    }
}

/// What a wait asks of each descriptor of `waits`, one entry a descriptor whatever the number of
/// times the turn named it (the reactor takes a descriptor once), and the bound `ms` lowered to
/// [`LOOK_AGAIN_MS`] where a handle is one the reactor cannot name.
fn asked_of(waits: &[DriveHandle], ms: u32) -> (Vec<(RawFd, Interest)>, u32) {
    let mut bound = ms;
    let mut asked: Vec<(RawFd, Interest)> = Vec::with_capacity(waits.len());
    for wait in waits {
        let (handle, interest) = match *wait {
            DriveHandle::Socket {
                handle,
                room: false,
            }
            | DriveHandle::Wake { handle }
            | DriveHandle::Set { handle } => (handle, Interest::READABLE),
            DriveHandle::Socket { handle, room: true } => {
                (handle, Interest::READABLE.add(Interest::WRITABLE))
            }
            DriveHandle::Room { handle } => (handle, Interest::WRITABLE),
            DriveHandle::Unnamed => {
                bound = bound.min(LOOK_AGAIN_MS);
                continue;
            }
        };
        let Ok(fd) = RawFd::try_from(handle) else {
            bound = bound.min(LOOK_AGAIN_MS);
            continue;
        };
        match asked.iter_mut().find(|(at, _)| *at == fd) {
            Some((_, both)) => *both = both.add(interest),
            None => asked.push((fd, interest)),
        }
    }
    (asked, bound)
}

/// Wait until one of `waits` is ready or `ms` milliseconds have passed. A descriptor the reactor
/// refuses (one that is no socket, pipe or other pollable file) bounds the wait at
/// [`LOOK_AGAIN_MS`], as a handle it cannot name does, so the session is looked at again soon
/// rather than waited for past its input.
async fn wait_any(waits: &[DriveHandle], ms: u32) {
    let (asked, mut bound) = asked_of(waits, ms);
    let mut watched = Vec::with_capacity(asked.len());
    for (fd, interest) in asked {
        // SAFETY: the descriptor is one a turn of the run named, which the session holds open and
        // naming the same file until its next turn or the run's end, its turns being its only read
        // (`DrivenSession::turn`); the registration is dropped at the end of this wait, before
        // either.
        match unsafe { AsyncFd::register_with_interest(Borrowed(fd), interest) } {
            Ok(watch) => watched.push((watch, interest)),
            Err(_) => bound = bound.min(LOOK_AGAIN_MS),
        }
    }
    let ready = poll_fn(|cx| {
        for (watch, interest) in &watched {
            if interest.is_readable() && watch.poll_read_ready(cx).is_ready() {
                return Poll::Ready(());
            }
            if interest.is_writable() && watch.poll_write_ready(cx).is_ready() {
                return Poll::Ready(());
            }
        }
        Poll::Pending
    });
    // Past the bound the turn is owed whatever was ready: the session's time has come.
    let _ = tokio::time::timeout(Duration::from_millis(u64::from(bound)), ready).await;
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::VecDeque;
    use std::io::Write;
    use std::os::unix::net::UnixStream;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::sync::{Arc, Mutex};
    use std::task::Waker;
    use std::time::Instant;

    /// How long a test waits for a driver before calling the run stalled: a guard against a hang,
    /// never a verdict.
    const STALL: Duration = Duration::from_secs(5);

    /// A wait's bound far past [`STALL`]: a turn that comes before the stall came by readiness.
    const LONG_MS: u32 = 60_000;

    /// A session that leaves its driver `waits` for at most `ms` at each turn, until its
    /// `stop_after` turns are made or the test says it wrote what the wait is for; and that answers
    /// the keep-alives' turns from `leases`.
    struct Fake {
        waits: Vec<DriveHandle>,
        ms: u32,
        stop_after: usize,
        written: AtomicBool,
        /// The turns that left a wait.
        waited: AtomicUsize,
        ended: Mutex<Vec<DrivenRun>>,
        leases: Mutex<VecDeque<u64>>,
        lease_calls: AtomicUsize,
        /// The batching time limit the session answers a pace with, `None` for one that paces
        /// nothing.
        limit_us: Option<u64>,
        /// The wake the turns gave the senders, once they asked the pace.
        wake: Mutex<Option<Arc<dyn Fn() + Send + Sync>>>,
        batch_turns: AtomicUsize,
        paced_ends: AtomicUsize,
        /// The waker the turns gave the session's gets.
        lease_waker: Mutex<Option<Waker>>,
    }

    #[derive(Clone)]
    struct Session(Arc<Fake>);

    impl DrivenSession for Session {
        fn turn(&self, _run: DrivenRun, most_ms: u32, waits: &mut Vec<DriveHandle>) -> DrivenTurn {
            waits.clear();
            let fake = &self.0;
            if fake.written.load(Ordering::SeqCst)
                || fake.waited.load(Ordering::SeqCst) >= fake.stop_after
            {
                return DrivenTurn::Stopped;
            }
            fake.waited.fetch_add(1, Ordering::SeqCst);
            waits.extend_from_slice(&fake.waits);
            DrivenTurn::Wait {
                ms: fake.ms.min(most_ms),
            }
        }

        fn lease_turn(&self) -> Option<u64> {
            self.0.lease_calls.fetch_add(1, Ordering::SeqCst);
            self.0.leases.lock().expect("unpoisoned").pop_front()
        }

        fn pace_batches(&self, wake: Arc<dyn Fn() + Send + Sync>) -> Option<u64> {
            *self.0.wake.lock().expect("unpoisoned") = Some(wake);
            self.0.limit_us
        }

        fn batch_turn(&self) -> bool {
            self.0.batch_turns.fetch_add(1, Ordering::SeqCst);
            true
        }

        fn end_paced_batches(&self) {
            self.0.paced_ends.fetch_add(1, Ordering::SeqCst);
        }

        fn watch_lease(&self, lease: Waker) {
            *self.0.lease_waker.lock().expect("unpoisoned") = Some(lease);
        }

        fn end(&self, run: DrivenRun) {
            self.0.ended.lock().expect("unpoisoned").push(run);
        }
    }

    fn session(waits: Vec<DriveHandle>, ms: u32, stop_after: usize) -> Session {
        made(waits, ms, stop_after, None)
    }

    /// A session whose senders pace their windows under `limit_us`, answering the keep-alives'
    /// turns from `leases` and none after.
    fn paced(limit_us: u64, leases: &[u64]) -> Session {
        let fake = made(Vec::new(), 0, 0, Some(limit_us));
        fake.0.leases.lock().expect("unpoisoned").extend(leases);
        fake
    }

    fn made(waits: Vec<DriveHandle>, ms: u32, stop_after: usize, limit_us: Option<u64>) -> Session {
        Session(Arc::new(Fake {
            waits,
            ms,
            stop_after,
            written: AtomicBool::new(false),
            waited: AtomicUsize::new(0),
            ended: Mutex::new(Vec::new()),
            leases: Mutex::new(VecDeque::new()),
            lease_calls: AtomicUsize::new(0),
            limit_us,
            wake: Mutex::new(None),
            batch_turns: AtomicUsize::new(0),
            paced_ends: AtomicUsize::new(0),
            lease_waker: Mutex::new(None),
        }))
    }

    /// Sleep a millisecond at a time until `done`, past [`STALL`] the turns stalled.
    async fn until(what: &str, done: impl Fn() -> bool) {
        let began = Instant::now();
        while !done() {
            assert!(began.elapsed() < STALL, "STALL: {what}");
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
    }

    const RUN: DrivenRun = DrivenRun::of(3);

    fn on_tokio<F: Future>(future: F) -> F::Output {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("a runtime")
            .block_on(future)
    }

    fn handle(stream: &UnixStream) -> usize {
        usize::try_from(stream.as_raw_fd()).expect("a descriptor")
    }

    /// Drive `session` until it stops, past [`STALL`] the run stalled.
    async fn drive_to_end(session: &Session) {
        let driving = tokio::spawn(read_turns(session.clone(), RUN, LONG_MS));
        tokio::time::timeout(STALL, driving)
            .await
            .expect("STALL: the driver did not end")
            .expect("the driver ran to its end");
    }

    /// A socket pair whose peer the test writes as a file, by `write(2)` on its descriptor: a
    /// `UnixStream` writes with `send(2)`, which the interpreter has not for a socket of a pair,
    /// and the input the reactor sees is the same.
    fn pair_written_as_a_file() -> (UnixStream, std::fs::File) {
        let (mine, peer) = UnixStream::pair().expect("a pair");
        (mine, std::fs::File::from(std::os::fd::OwnedFd::from(peer)))
    }

    /// Drive `session` while the test writes on `peer` once the first wait is under way: the turn
    /// after it comes by the readiness the write makes, before the long bound, and no turn came
    /// before the write but the first.
    fn wait_ends_by_a_write(session: Session, mut peer: std::fs::File) {
        on_tokio(async {
            let driving = tokio::spawn(read_turns(session.clone(), RUN, LONG_MS));
            tokio::time::sleep(Duration::from_millis(50)).await;
            assert_eq!(
                session.0.waited.load(Ordering::SeqCst),
                1,
                "a turn came with nothing ready"
            );
            session.0.written.store(true, Ordering::SeqCst);
            peer.write_all(b"x").expect("a write on the pair");
            tokio::time::timeout(STALL, driving)
                .await
                .expect("STALL: the write did not end the wait")
                .expect("the driver ran to its end");
        });
        assert_eq!(*session.0.ended.lock().expect("unpoisoned"), vec![RUN]);
    }

    /// A wait on a socket ends once the socket holds input, long before its bound, and not
    /// before. Turned red by a socket not registered with the reactor (`wait_any`), or registered
    /// for room alone.
    #[test]
    fn a_wait_ends_once_its_socket_holds_input() {
        let (mine, peer) = pair_written_as_a_file();
        let waits = vec![DriveHandle::Socket {
            handle: handle(&mine),
            room: false,
        }];
        wait_ends_by_a_write(session(waits, LONG_MS, usize::MAX), peer);
    }

    /// The session's wake ends a wait as a socket's input does. Turned red by a wake left out of
    /// what a wait registers (`asked_of`).
    #[test]
    fn a_wait_ends_once_the_wake_is_made_ready() {
        let (mine, peer) = pair_written_as_a_file();
        let waits = vec![DriveHandle::Wake {
            handle: handle(&mine),
        }];
        wait_ends_by_a_write(session(waits, LONG_MS, usize::MAX), peer);
    }

    /// A descriptor named twice by one turn, as its input and as the wake, is waited on once and
    /// the wait still lasts until its input: no second registration is refused into a look every
    /// millisecond. Turned red by a wait that registers each entry (`asked_of`'s merge).
    #[test]
    fn a_descriptor_named_twice_is_waited_on_once() {
        let (mine, peer) = pair_written_as_a_file();
        let waits = vec![
            DriveHandle::Socket {
                handle: handle(&mine),
                room: false,
            },
            DriveHandle::Wake {
                handle: handle(&mine),
            },
        ];
        wait_ends_by_a_write(session(waits, LONG_MS, usize::MAX), peer);
    }

    /// Room on a socket ends a wait that asks for room, at once on a socket with room. Turned red
    /// by a wait that asks the reactor for input alone.
    #[test]
    fn room_on_a_socket_ends_a_wait_that_asks_for_it() {
        let (mine, _peer) = UnixStream::pair().expect("a pair");
        let fake = session(
            vec![DriveHandle::Socket {
                handle: handle(&mine),
                room: true,
            }],
            LONG_MS,
            3,
        );
        on_tokio(drive_to_end(&fake));
        assert_eq!(fake.0.waited.load(Ordering::SeqCst), 3);
        assert_eq!(*fake.0.ended.lock().expect("unpoisoned"), vec![RUN]);
    }

    /// A handle the reactor cannot wait on (one the host names no readiness of, a number no
    /// descriptor has, a regular file the reactor refuses) bounds the wait at a millisecond, so
    /// the session is turned again soon. Turned red by a wait that keeps the turn's bound beside
    /// one (`LOOK_AGAIN_MS` in `asked_of` or `wait_any`).
    #[test]
    #[cfg_attr(
        miri,
        ignore = "the interpreter opens no host file, as the test's executable is"
    )]
    fn a_handle_the_reactor_cannot_wait_on_is_looked_at_again_after_a_millisecond() {
        let file = std::fs::File::open(std::env::current_exe().expect("the test's path"))
            .expect("the test's executable opens");
        let regular = usize::try_from(file.as_raw_fd()).expect("a descriptor");
        for unwaitable in [
            DriveHandle::Unnamed,
            DriveHandle::Socket {
                handle: usize::MAX,
                room: false,
            },
            DriveHandle::Socket {
                handle: regular,
                room: false,
            },
        ] {
            let fake = session(vec![unwaitable], LONG_MS, 3);
            on_tokio(drive_to_end(&fake));
            assert_eq!(fake.0.waited.load(Ordering::SeqCst), 3, "{unwaitable:?}");
        }
    }

    /// With nothing ready the next turn comes at the turn's bound, not before; a bound of nothing
    /// turns again at once. Turned red by a wait that ends before its bound with nothing ready, or
    /// one that waits on a turn of no bound.
    #[test]
    fn a_turn_comes_at_its_bound_when_nothing_is_ready() {
        const BOUND_MS: u32 = 20;
        let (mine, _peer) = UnixStream::pair().expect("a pair");
        let fake = session(
            vec![DriveHandle::Socket {
                handle: handle(&mine),
                room: false,
            }],
            BOUND_MS,
            2,
        );
        let began = Instant::now();
        on_tokio(drive_to_end(&fake));
        assert!(
            began.elapsed() >= Duration::from_millis(u64::from(2 * BOUND_MS)),
            "two waits of {BOUND_MS} ms took {:?}",
            began.elapsed()
        );
        let at_once = session(Vec::new(), 0, 3);
        on_tokio(drive_to_end(&at_once));
        assert_eq!(at_once.0.waited.load(Ordering::SeqCst), 3);
    }

    /// The run is ended once whether its read ran to its end or its future was dropped before its
    /// first poll, since a stop of the session waits for that end. Turned red by an end made in the
    /// future's body alone, or made twice.
    #[test]
    fn the_run_is_ended_once_whether_the_read_ended_or_was_dropped() {
        let dropped = session(Vec::new(), 0, usize::MAX);
        drop(read_turns(dropped.clone(), RUN, LONG_MS));
        assert_eq!(*dropped.0.ended.lock().expect("unpoisoned"), vec![RUN]);
        let ended = session(Vec::new(), 0, 1);
        on_tokio(drive_to_end(&ended));
        assert_eq!(*ended.0.ended.lock().expect("unpoisoned"), vec![RUN]);
    }

    /// The keep-alives' turns come one after another while the session names the next, and end at
    /// the first it does not. Turned red by turns that end before the session says so, or go on
    /// past it.
    #[test]
    fn the_keep_alives_turn_until_the_session_names_no_next() {
        let fake = session(Vec::new(), 0, 0);
        fake.0.leases.lock().expect("unpoisoned").extend([1, 0, 2]);
        on_tokio(async {
            tokio::time::timeout(STALL, lease_turns(fake.clone()))
                .await
                .expect("STALL: the keep-alives' turns did not end");
        });
        assert_eq!(fake.0.lease_calls.load(Ordering::SeqCst), 4);
    }

    /// A sender's wake owes one batch turn, made the batching time limit after it rang and not
    /// before, however often the burst rang; dropping the turns closes the windows once. Turned
    /// red by turns that never pace the windows (the senders are given no wake), a batch turn made
    /// before its limit or once a ring, or windows left paced when the turns go.
    #[test]
    fn a_senders_wake_owes_one_batch_turn_at_the_limit() {
        const LIMIT_MS: u64 = 30;
        let fake = paced(LIMIT_MS * 1000, &[60_000_000]);
        on_tokio(async {
            let turning = tokio::spawn(lease_turns(fake.clone()));
            until("the turns to pace the windows", || {
                fake.0.wake.lock().expect("unpoisoned").is_some()
            })
            .await;
            let wake = fake.0.wake.lock().expect("unpoisoned").clone();
            let wake = wake.expect("the senders were given a wake");
            let rang = Instant::now();
            wake();
            wake();
            tokio::time::sleep(Duration::from_millis(LIMIT_MS / 3)).await;
            assert_eq!(
                fake.0.batch_turns.load(Ordering::SeqCst),
                0,
                "no batch turn before its limit"
            );
            until("the batch turn", || {
                fake.0.batch_turns.load(Ordering::SeqCst) == 1
            })
            .await;
            assert!(
                rang.elapsed() >= Duration::from_millis(LIMIT_MS),
                "the batch turn came {:?} after the ring",
                rang.elapsed()
            );
            tokio::time::sleep(Duration::from_millis(2 * LIMIT_MS)).await;
            assert_eq!(
                fake.0.batch_turns.load(Ordering::SeqCst),
                1,
                "one batch turn for the burst"
            );
            assert_eq!(fake.0.paced_ends.load(Ordering::SeqCst), 0);
            turning.abort();
            let _ = turning.await;
        });
        assert_eq!(
            fake.0.paced_ends.load(Ordering::SeqCst),
            1,
            "the dropped turns closed the windows once"
        );
        assert_eq!(fake.0.lease_calls.load(Ordering::SeqCst), 1);
    }

    /// A get that falls due before the next keep-alive turn owes that turn at once: the waker the
    /// turns gave the session's gets ends a wait whose bound is a minute away. Turned red by turns
    /// that give the gets no waker, or a wait that the waker does not end.
    #[test]
    fn a_get_due_early_owes_a_keep_alive_turn_at_once() {
        let fake = paced(1_000, &[60_000_000, 60_000_000]);
        on_tokio(async {
            let turning = tokio::spawn(lease_turns(fake.clone()));
            until("the first keep-alive turn", || {
                fake.0.lease_calls.load(Ordering::SeqCst) == 1
            })
            .await;
            let waker = fake.0.lease_waker.lock().expect("unpoisoned").clone();
            waker.expect("the gets were given a waker").wake();
            until("the keep-alive turn the get owes", || {
                fake.0.lease_calls.load(Ordering::SeqCst) == 2
            })
            .await;
            turning.abort();
            let _ = turning.await;
        });
    }

    /// Turns that end, the session naming no next keep-alive turn, close the windows as they end,
    /// as dropped ones do; turns dropped before their first poll paced nothing and close nothing.
    /// Turned red by windows left paced when the turns end by themselves.
    #[test]
    fn turns_that_end_close_the_windows() {
        let fake = paced(1_000, &[1]);
        on_tokio(async {
            tokio::time::timeout(STALL, lease_turns(fake.clone()))
                .await
                .expect("STALL: the turns did not end");
        });
        assert_eq!(fake.0.lease_calls.load(Ordering::SeqCst), 2);
        assert_eq!(fake.0.paced_ends.load(Ordering::SeqCst), 1);
        let unpolled = paced(1_000, &[1]);
        drop(lease_turns(unpolled.clone()));
        assert_eq!(unpolled.0.paced_ends.load(Ordering::SeqCst), 0);
    }

    /// An owner that names its set until the test wrote to it, then says it ended; what it saw is
    /// shared with the test, and its drop is counted.
    struct Owner {
        set: usize,
        written: Arc<AtomicBool>,
        turns: Arc<AtomicUsize>,
        dropped: Arc<AtomicUsize>,
    }

    impl DrivenOwner for Owner {
        fn turn(&mut self, waits: &mut Vec<DriveHandle>) -> DrivenTurn {
            waits.clear();
            self.turns.fetch_add(1, Ordering::SeqCst);
            if self.written.load(Ordering::SeqCst) {
                return DrivenTurn::Stopped;
            }
            waits.push(DriveHandle::Set { handle: self.set });
            DrivenTurn::Wait { ms: LONG_MS }
        }
    }

    impl Drop for Owner {
        fn drop(&mut self) {
            self.dropped.fetch_add(1, Ordering::SeqCst);
        }
    }

    /// An owner's wait on its set ends once the set holds input, long before its bound, and its
    /// turns end at the first that says it ended, the owner dropped once; one dropped before its
    /// first poll is dropped once as well. CONTROL: one turn with nothing written. Turned red by a
    /// set left out of what a wait registers (`asked_of`), or an owner kept past its end.
    #[test]
    fn an_owners_turns_wait_on_its_set_and_end_when_it_ends() {
        let (mine, mut peer) = pair_written_as_a_file();
        let (written, turns, dropped) = (
            Arc::new(AtomicBool::new(false)),
            Arc::new(AtomicUsize::new(0)),
            Arc::new(AtomicUsize::new(0)),
        );
        let owner = Owner {
            set: handle(&mine),
            written: written.clone(),
            turns: turns.clone(),
            dropped: dropped.clone(),
        };
        on_tokio(async {
            let turning = tokio::spawn(owner_turns(Box::new(owner)));
            tokio::time::sleep(Duration::from_millis(50)).await;
            assert_eq!(
                turns.load(Ordering::SeqCst),
                1,
                "CONTROL: a turn with nothing ready"
            );
            written.store(true, Ordering::SeqCst);
            peer.write_all(b"x").expect("a write on the pair");
            tokio::time::timeout(STALL, turning)
                .await
                .expect("STALL: the write did not end the owner's wait")
                .expect("the owner's turns ran to their end");
        });
        assert_eq!(turns.load(Ordering::SeqCst), 2);
        assert_eq!(dropped.load(Ordering::SeqCst), 1, "the owner dropped once");
        let unpolled = Owner {
            set: handle(&mine),
            written: Arc::new(AtomicBool::new(false)),
            turns: Arc::new(AtomicUsize::new(0)),
            dropped: dropped.clone(),
        };
        drop(owner_turns(Box::new(unpolled)));
        assert_eq!(
            dropped.load(Ordering::SeqCst),
            2,
            "dropped before its first poll"
        );
    }
}
